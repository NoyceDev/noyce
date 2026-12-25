//! Cross-worktree merge-conflict prediction (ADR 0067).
//!
//! For every active managed worktree, `git merge-tree --write-tree` is run against the base
//! branch and pairwise against the other worktrees of the same repository. It never checks
//! anything out and never touches a working tree or the real index. Uncommitted work is
//! included by building a temporary tree from a copy of the index plus the working files;
//! when that is not possible the committed state is used and the entry says so.

use crate::worktree_session::{self as wt, WorktreeRecord};
use noyce_store::Database;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::sync::Arc;
use std::sync::{LazyLock, Mutex as StdMutex};
use tokio::sync::Mutex;

/// Files listed per collision in a message to an agent.
const MESSAGE_FILES: usize = 8;
const CACHE_LIMIT: usize = 2000;

type PairResult = Vec<ConflictFile>;
static CACHE: LazyLock<StdMutex<HashMap<String, PairResult>>> =
    LazyLock::new(|| StdMutex::new(HashMap::new()));
static LATEST: LazyLock<Mutex<Option<Report>>> = LazyLock::new(|| Mutex::new(None));
static SCAN: Mutex<()> = Mutex::const_new(());

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct ConflictFile {
    pub(crate) path: String,
    /// `content`, `add/add`, `modify/delete`, `rename` or `other`.
    pub(crate) kind: String,
}

/// What happened, why, and what to do about it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Explained {
    pub(crate) what: String,
    pub(crate) why: String,
    pub(crate) recovery: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Collision {
    /// `base` or `worktree`.
    pub(crate) with: String,
    pub(crate) session_id: Option<String>,
    pub(crate) branch: String,
    pub(crate) files: Vec<ConflictFile>,
    pub(crate) hint: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Entry {
    pub(crate) session_id: String,
    pub(crate) branch: String,
    pub(crate) base_branch: String,
    /// `included`, `none` or `not_included`.
    pub(crate) uncommitted: String,
    pub(crate) uncommitted_note: Option<String>,
    /// `clean`, `conflicts` or `error`.
    pub(crate) status: String,
    pub(crate) conflict_files: usize,
    pub(crate) collisions: Vec<Collision>,
    pub(crate) error: Option<Explained>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Report {
    pub(crate) generated_at: String,
    pub(crate) items: Vec<Entry>,
}

struct Snapshot {
    record: WorktreeRecord,
    /// Commit to merge: HEAD, or a temporary commit holding uncommitted work.
    commit: String,
    key: String,
    uncommitted: &'static str,
    note: Option<String>,
}

fn git_failure(stderr: &str) -> Explained {
    let old = stderr.contains("unknown option") || stderr.contains("usage: git merge-tree");
    if old {
        Explained {
            what: "Could not predict merge conflicts.".into(),
            why: "Your git is older than 2.38, which added `git merge-tree --write-tree`.".into(),
            recovery:
                "Update git to 2.38 or newer. Noyce changes none of your files to run this check."
                    .into(),
        }
    } else {
        Explained {
            what: "Could not predict merge conflicts for this worktree.".into(),
            why: stderr.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("git failed").chars().take(200).collect(),
            recovery: "Check that the worktree folder still exists and is a healthy git checkout, then press Check again.".into(),
        }
    }
}

async fn rev(dir: &Path, spec: &str) -> Option<String> {
    let out = wt::run("git", dir, &["rev-parse", "--verify", "--quiet", spec])
        .await
        .ok()?;
    (out.ok && !out.stdout.is_empty()).then_some(out.stdout)
}

/// Copies Git's index with its time. Git reads a file again only when it is not older than the
/// index: with a new time, an edit of the same length right after a checkout would be missed.
pub(crate) fn copy_index(real: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::copy(real, to)?;
    let at = std::fs::metadata(real)?.modified()?;
    std::fs::OpenOptions::new()
        .write(true)
        .open(to)?
        .set_modified(at)
}

/// Builds a temporary tree of the working state without touching the real index or files.
async fn working_tree(dir: &Path) -> Option<String> {
    if let Some(tree) = crate::ssh_host::scoped_working_tree(dir).await {
        return tree;
    }
    let gitdir = wt::run("git", dir, &["rev-parse", "--absolute-git-dir"])
        .await
        .ok()?;
    let index = wt::run("git", dir, &["rev-parse", "--git-path", "index"])
        .await
        .ok()?;
    if !gitdir.ok || !index.ok {
        return None;
    }
    let real = noyce_platform::executables::path_in_workspace(dir, &index.stdout);
    let temp =
        Path::new(&gitdir.stdout).join(format!("noyce-conflict-index-{}", std::process::id()));
    copy_index(&real, &temp).ok()?;
    let temp_str = temp.to_string_lossy().into_owned();
    let env = [("GIT_INDEX_FILE", temp_str.as_str())];
    let added = wt::run_env("git", dir, &["add", "-A"], &env).await;
    let tree = match added {
        Ok(out) if out.ok => wt::run_env("git", dir, &["write-tree"], &env).await.ok(),
        _ => None,
    };
    let _ = std::fs::remove_file(&temp);
    tree.filter(|t| t.ok && !t.stdout.is_empty())
        .map(|t| t.stdout)
}

async fn snapshot(record: &WorktreeRecord) -> Result<Snapshot, Explained> {
    let dir = Path::new(&record.path);
    let Some(head) = rev(dir, "HEAD^{commit}").await else {
        return Err(Explained {
            what: "Could not read this worktree.".into(),
            why: "Its HEAD commit could not be found.".into(),
            recovery:
                "Open the worktree in Git and check it, or discard it if it is no longer needed."
                    .into(),
        });
    };
    let dirty = wt::run(
        "git",
        dir,
        &["--no-optional-locks", "status", "--porcelain", "-uall"],
    )
    .await
    .map(|o| !o.stdout.is_empty())
    .unwrap_or(false);
    if !dirty {
        return Ok(Snapshot {
            record: record.clone(),
            key: head.clone(),
            commit: head,
            uncommitted: "none",
            note: None,
        });
    }
    let temp = match working_tree(dir).await {
        Some(tree) => {
            let args = [
                "-c",
                "user.name=Noyce",
                "-c",
                "user.email=noyce@localhost",
                "-c",
                "commit.gpgsign=false",
                "commit-tree",
                &tree,
                "-p",
                &head,
                "-m",
                "noyce conflict check",
            ];
            wt::run("git", dir, &args)
                .await
                .ok()
                .filter(|o| o.ok && !o.stdout.is_empty())
                .map(|o| (tree, o.stdout))
        }
        None => None,
    };
    Ok(match temp {
        Some((tree, commit)) => Snapshot { record: record.clone(), key: format!("{head}:{tree}"), commit, uncommitted: "included", note: None },
        None => Snapshot {
            record: record.clone(),
            key: head.clone(),
            commit: head,
            uncommitted: "not_included",
            note: Some("Uncommitted changes are not included: Noyce could not snapshot them, so only committed work was checked.".into()),
        },
    })
}

fn kind_of(line: &str) -> &'static str {
    if line.contains("(content)") {
        "content"
    } else if line.contains("(add/add)") {
        "add/add"
    } else if line.contains("(modify/delete)") || line.contains("(delete/modify)") {
        "modify/delete"
    } else if line.contains("rename") {
        "rename"
    } else {
        "other"
    }
}

/// Parses `merge-tree --write-tree --name-only` output: tree id, conflicted paths, a blank
/// line, then messages. Returns the conflicted files.
pub(crate) fn parse_merge_tree(stdout: &str) -> Vec<ConflictFile> {
    let mut lines = stdout.lines();
    lines.next();
    let mut paths: Vec<String> = Vec::new();
    let mut rest = Vec::new();
    let mut in_messages = false;
    for line in lines {
        if in_messages {
            rest.push(line);
        } else if line.is_empty() {
            in_messages = true;
        } else if !paths.iter().any(|p| p == line) {
            paths.push(line.to_owned());
        }
    }
    paths
        .into_iter()
        .map(|path| {
            let kind = rest
                .iter()
                .find(|m| m.starts_with("CONFLICT") && m.contains(path.as_str()))
                .map_or("other", |m| kind_of(m));
            ConflictFile {
                path,
                kind: kind.to_owned(),
            }
        })
        .collect()
}

/// Cached `git merge-tree` of two commits. Errors are not cached.
async fn predict(
    dir: &Path,
    a_key: &str,
    a: &str,
    b_key: &str,
    b: &str,
) -> Result<PairResult, Explained> {
    let mut keys = [a_key, b_key];
    keys.sort_unstable();
    let key = format!("{}|{}", keys[0], keys[1]);
    if let Ok(cache) = CACHE.lock()
        && let Some(hit) = cache.get(&key)
    {
        return Ok(hit.clone());
    }
    let out = wt::run(
        "git",
        dir,
        &["merge-tree", "--write-tree", "--name-only", a, b],
    )
    .await
    .map_err(|e| git_failure(&e.to_string()))?;
    let first = out.stdout.lines().next().unwrap_or_default();
    let tree_like = first.len() >= 40 && first.bytes().all(|c| c.is_ascii_hexdigit());
    let files = if out.ok {
        Vec::new()
    } else if tree_like {
        parse_merge_tree(&out.stdout)
    } else {
        return Err(git_failure(&out.stderr));
    };
    if let Ok(mut cache) = CACHE.lock() {
        if cache.len() >= CACHE_LIMIT {
            cache.clear();
        }
        cache.insert(key, files.clone());
    }
    Ok(files)
}

fn base_hint(branch: &str, base: &str) -> String {
    format!(
        "In the worktree, run `git rebase {base}` (or `git merge {base}`) and resolve the listed files. {branch} stays untouched until you do."
    )
}

fn pair_hint(branch: &str, other: &str) -> String {
    format!(
        "Merge one of {branch} and {other} first, then run `git rebase <base>` on the other so its conflicts are resolved once, against the merged result."
    )
}

fn entry(snap: &Snapshot, collisions: Vec<Collision>, error: Option<Explained>) -> Entry {
    let mut paths: Vec<&str> = collisions
        .iter()
        .flat_map(|c| c.files.iter().map(|f| f.path.as_str()))
        .collect();
    paths.sort_unstable();
    paths.dedup();
    let conflict_files = paths.len();
    let status = if error.is_some() {
        "error"
    } else if conflict_files > 0 {
        "conflicts"
    } else {
        "clean"
    };
    Entry {
        session_id: snap.record.session_id.clone(),
        branch: snap.record.branch.clone(),
        base_branch: snap.record.base_branch.clone(),
        uncommitted: snap.uncommitted.into(),
        uncommitted_note: snap.note.clone(),
        status: status.into(),
        conflict_files,
        collisions,
        error,
    }
}

/// The predicted conflicts of a worktree with its base branch.
async fn base_collision(snap: &Snapshot) -> Result<Option<Collision>, Explained> {
    let repo = Path::new(&snap.record.repo);
    let base_ref = format!("refs/heads/{}^{{commit}}", snap.record.base_branch);
    let Some(base) = rev(repo, &base_ref).await else {
        return Err(Explained {
            what: "Could not compare with the base branch.".into(),
            why: format!(
                "The branch {} no longer exists in the repository.",
                snap.record.base_branch
            ),
            recovery: format!(
                "Recreate {} (for example `git branch {} {}`), or merge this worktree by hand.",
                snap.record.base_branch,
                snap.record.base_branch,
                snap.record.base_commit.chars().take(12).collect::<String>()
            ),
        });
    };
    let files = predict(repo, &snap.key, &snap.commit, &base, &base).await?;
    Ok((!files.is_empty()).then(|| Collision {
        with: "base".into(),
        session_id: None,
        branch: snap.record.base_branch.clone(),
        files,
        hint: base_hint(&snap.record.branch, &snap.record.base_branch),
    }))
}

/// One worktree checked against its base branch. A chat on an SSH target is checked this way,
/// in its scope, so git runs on its host.
pub(crate) async fn check_against_base(record: &WorktreeRecord) -> Entry {
    let snap = match snapshot(record).await {
        Ok(snap) => snap,
        Err(error) => {
            let dead = Snapshot {
                record: record.clone(),
                commit: String::new(),
                key: String::new(),
                uncommitted: "none",
                note: None,
            };
            return entry(&dead, Vec::new(), Some(error));
        }
    };
    match base_collision(&snap).await {
        Ok(found) => entry(&snap, found.into_iter().collect(), None),
        Err(error) => entry(&snap, Vec::new(), Some(error)),
    }
}

/// Computes a fresh report for the managed worktrees under `root`.
pub(crate) async fn scan(root: &Path) -> Report {
    let mut records: Vec<WorktreeRecord> = wt::record_index(root)
        .into_values()
        .filter(|r| !r.archived && Path::new(&r.path).is_dir())
        .collect();
    records.sort_by(|a, b| a.session_id.cmp(&b.session_id));
    let mut snaps: Vec<Result<Snapshot, (WorktreeRecord, Explained)>> = Vec::new();
    for record in records {
        snaps.push(snapshot(&record).await.map_err(|e| (record, e)));
    }
    let mut items = Vec::new();
    for (i, current) in snaps.iter().enumerate() {
        let snap = match current {
            Ok(s) => s,
            Err((record, error)) => {
                let dead = Snapshot {
                    record: record.clone(),
                    commit: String::new(),
                    key: String::new(),
                    uncommitted: "none",
                    note: None,
                };
                items.push(entry(&dead, Vec::new(), Some(error.clone())));
                continue;
            }
        };
        let repo = Path::new(&snap.record.repo);
        let mut collisions = Vec::new();
        match base_collision(snap).await {
            Ok(found) => collisions.extend(found),
            Err(error) => {
                items.push(entry(snap, collisions, Some(error)));
                continue;
            }
        }
        for (j, other) in snaps.iter().enumerate() {
            let Ok(other) = other else { continue };
            if i == j || other.record.repo != snap.record.repo {
                continue;
            }
            if let Ok(files) =
                predict(repo, &snap.key, &snap.commit, &other.key, &other.commit).await
                && !files.is_empty()
            {
                collisions.push(Collision {
                    with: "worktree".into(),
                    session_id: Some(other.record.session_id.clone()),
                    branch: other.record.branch.clone(),
                    files,
                    hint: pair_hint(&snap.record.branch, &other.record.branch),
                });
            }
        }
        items.push(entry(snap, collisions, None));
    }
    Report {
        generated_at: chrono::Utc::now().to_rfc3339(),
        items,
    }
}

/// Scans and stores the result as the latest report. One scan runs at a time.
pub(crate) async fn refresh(root: &Path) -> Report {
    let _one = SCAN.lock().await;
    let report = scan(root).await;
    *LATEST.lock().await = Some(report.clone());
    report
}

/// Whether each worktree's branch no longer merges into its base, by the latest report; `None`
/// for a branch that could not be checked, and for all of them before the first report.
pub(crate) async fn base_conflicts() -> Option<Vec<(String, Option<bool>)>> {
    let latest = LATEST.lock().await;
    Some(latest.as_ref()?.items.iter().map(base_conflict).collect())
}

fn base_conflict(entry: &Entry) -> (String, Option<bool>) {
    let conflict = entry.collisions.iter().any(|it| it.with == "base");
    let known = entry.error.is_none().then_some(conflict);
    (entry.branch.clone(), known)
}

async fn latest_or_refresh(root: &Path, force: bool) -> Report {
    if !force && let Some(report) = LATEST.lock().await.clone() {
        return report;
    }
    refresh(root).await
}

fn clean_text(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(160).collect()
}

/// The message sent into an agent's chat. Built here so the wording is never made up by a client.
pub(crate) fn agent_message(entry: &Entry, with_session: Option<&str>) -> Option<String> {
    let collisions: Vec<&Collision> = entry
        .collisions
        .iter()
        .filter(|c| with_session.is_none_or(|w| c.session_id.as_deref() == Some(w)))
        .collect();
    if collisions.is_empty() {
        return None;
    }
    let mut text = format!(
        "Heads up from Noyce: your branch {} would conflict if merged.",
        clean_text(&entry.branch)
    );
    for c in collisions {
        let shown: Vec<String> = c
            .files
            .iter()
            .take(MESSAGE_FILES)
            .map(|f| clean_text(&f.path))
            .collect();
        let more = c.files.len().saturating_sub(MESSAGE_FILES);
        let target = if c.with == "base" {
            format!("the base branch {}", clean_text(&c.branch))
        } else {
            format!("branch {} (another agent)", clean_text(&c.branch))
        };
        text.push_str(&format!(" With {target}: {}", shown.join(", ")));
        if more > 0 {
            text.push_str(&format!(" and {more} more"));
        }
        text.push('.');
    }
    text.push_str(" Please keep edits in these files small, or rebase and resolve the overlap before finishing. Do not force push.");
    Some(text)
}

fn fingerprint_of(parts: &[String]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    parts.hash(&mut h);
    h.finish()
}

/// Cheap change detector: HEAD, status and the size and mtime of every listed file.
async fn fingerprint(root: &Path) -> Option<u64> {
    // File reads and checks run off the async workers, which also answer /health.
    let root = root.to_path_buf();
    let records: Vec<WorktreeRecord> = tokio::task::spawn_blocking(move || {
        wt::record_index(&root)
            .into_values()
            .filter(|r| !r.archived && Path::new(&r.path).is_dir())
            .collect()
    })
    .await
    .unwrap_or_default();
    if records.is_empty() {
        return None;
    }
    let mut parts = Vec::new();
    for r in &records {
        let dir = Path::new(&r.path);
        parts.push(rev(dir, "HEAD").await.unwrap_or_default());
        if let Ok(status) = wt::run(
            "git",
            dir,
            &["--no-optional-locks", "status", "--porcelain", "-uall"],
        )
        .await
        {
            let dir = dir.to_path_buf();
            let stamped = tokio::task::spawn_blocking(move || {
                status
                    .stdout
                    .lines()
                    .map(|line| {
                        let file = line.get(3..).unwrap_or_default();
                        let stamp = std::fs::metadata(dir.join(file))
                            .ok()
                            .map(|m| (m.len(), m.modified().ok()));
                        format!("{line}{stamp:?}")
                    })
                    .collect::<Vec<_>>()
            })
            .await
            .unwrap_or_default();
            parts.extend(stamped);
        }
        parts.push(
            rev(Path::new(&r.repo), &format!("refs/heads/{}", r.base_branch))
                .await
                .unwrap_or_default(),
        );
    }
    Some(fingerprint_of(&parts))
}

/// Background loop: re-checks after changes settle (the fingerprint must hold across two
/// polls, a debounce) and at least every minute.
pub(crate) fn spawn() -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let root = wt::managed_root();
        let mut last_scanned: Option<u64> = None;
        let mut pending: Option<u64> = None;
        let mut since = std::time::Instant::now();
        let mut ticker = tokio::time::interval(std::time::Duration::from_secs(5));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticker.tick().await;
            let Some(now) = fingerprint(&root).await else {
                last_scanned = None;
                pending = None;
                *LATEST.lock().await = Some(Report {
                    generated_at: chrono::Utc::now().to_rfc3339(),
                    items: Vec::new(),
                });
                continue;
            };
            let stale = since.elapsed() >= std::time::Duration::from_secs(60);
            let settled = pending == Some(now);
            if (Some(now) != last_scanned && settled) || stale || LATEST.lock().await.is_none() {
                refresh(&root).await;
                last_scanned = Some(now);
                since = std::time::Instant::now();
            }
            pending = Some(now);
        }
    })
}

/// E2EE Remote and local `/api/v1/command` requests: `conflicts` and `conflict_notify`.
pub(crate) async fn remote_command(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let kind = request
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let root = wt::managed_root();
    if kind == "conflicts" {
        let force = request
            .get("refresh")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let mut report = latest_or_refresh(&root, force).await;
        // Worktrees of chats on SSH targets, checked on their hosts.
        report
            .items
            .extend(crate::ssh_host::conflict_entries(db, force).await);
        return json!({"type": "conflicts", "report": report});
    }
    let Some(id) = request.get("session_id").and_then(Value::as_str) else {
        return json!({"type": "error", "message": "Choose a worktree first."});
    };
    let with = request.get("with_session_id").and_then(Value::as_str);
    let text = if let Some(remote) = crate::ssh_host::conflict_entry(db, id).await {
        agent_message(&remote, with)
    } else {
        let record = match crate::worktree_api::find(db, &root, id).await {
            Ok(record) => record,
            Err(error) => return json!({"type": "error", "message": error.to_string()}),
        };
        let report = latest_or_refresh(&root, false).await;
        report
            .items
            .iter()
            .find(|e| e.session_id == record.session_id)
            .and_then(|e| agent_message(e, with))
    };
    let Some(text) = text else {
        return json!({"type": "error", "message": "There is no conflict to report for this worktree any more. Press Check again to refresh."});
    };
    let nanos = crate::unique_id::unique_nanos();
    let reply = Box::pin(crate::remote::dispatch(
        db,
        json!({"type": "prompt", "session_id": id, "text": text, "queue_if_busy": true, "id": format!("cf-{nanos}")}),
    ))
    .await;
    if reply.get("type").and_then(Value::as_str) == Some("prompt_ack") {
        json!({"type": "conflict_notify_ack", "session_id": id, "status": reply["status"], "message": text})
    } else {
        let why = reply
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("The agent could not take the message.");
        json!({"type": "error", "message": format!("Could not tell the agent: {why} Open the chat and paste the overlap yourself, or try again when it is idle.")})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sh(dir: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .expect("git");
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    fn repo() -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("repo");
        sh(dir.path(), &["init", "-q", "-b", "main"]);
        for (k, v) in [
            ("user.email", "t@example.com"),
            ("user.name", "T"),
            ("commit.gpgsign", "false"),
        ] {
            sh(dir.path(), &["config", k, v]);
        }
        std::fs::write(dir.path().join("a.txt"), "one\ntwo\nthree\n").expect("a");
        std::fs::write(dir.path().join("b.txt"), "b\n").expect("b");
        sh(dir.path(), &["add", "-A"]);
        sh(dir.path(), &["commit", "-q", "-m", "init"]);
        dir
    }

    /// A worktree record on its own branch, with the record file written under `root`.
    async fn add(repo: &Path, root: &Path, id: &str) -> WorktreeRecord {
        wt::create(root, repo, id, None).await.expect("create")
    }

    fn commit(record: &WorktreeRecord, file: &str, body: &str) {
        std::fs::write(Path::new(&record.path).join(file), body).expect("write");
        sh(Path::new(&record.path), &["add", "-A"]);
        sh(Path::new(&record.path), &["commit", "-q", "-m", "work"]);
    }

    #[test]
    fn parses_conflicted_paths_and_kinds() {
        let out = "abc123abc123abc123abc123abc123abc123abcd\na.txt\nb.txt\n\nAuto-merging a.txt\nCONFLICT (content): Merge conflict in a.txt\nCONFLICT (modify/delete): b.txt deleted in x and modified in y.";
        let files = parse_merge_tree(out);
        assert_eq!(
            files,
            vec![
                ConflictFile {
                    path: "a.txt".into(),
                    kind: "content".into()
                },
                ConflictFile {
                    path: "b.txt".into(),
                    kind: "modify/delete".into()
                },
            ]
        );
        assert!(parse_merge_tree("abc123abc123abc123abc123abc123abc123abcd").is_empty());
    }

    #[test]
    fn message_names_files_and_caps_the_list() {
        let files: Vec<ConflictFile> = (0..11)
            .map(|i| ConflictFile {
                path: format!("f{i}.rs"),
                kind: "content".into(),
            })
            .collect();
        let e = Entry {
            session_id: "s".into(),
            branch: "noyce/s".into(),
            base_branch: "main".into(),
            uncommitted: "none".into(),
            uncommitted_note: None,
            status: "conflicts".into(),
            conflict_files: 11,
            error: None,
            collisions: vec![Collision {
                with: "base".into(),
                session_id: None,
                branch: "main".into(),
                files,
                hint: String::new(),
            }],
        };
        let text = agent_message(&e, None).expect("text");
        assert!(
            text.contains("noyce/s")
                && text.contains("f7.rs")
                && !text.contains("f8.rs")
                && text.contains("and 3 more")
        );
        assert!(text.contains("Do not force push"));
        assert!(agent_message(&e, Some("nobody")).is_none());
    }

    #[tokio::test]
    async fn predicts_base_and_pairwise_conflicts_without_touching_worktrees() {
        if !merge_tree_writes_trees() {
            return;
        }
        let repo = repo();
        let home = tempfile::tempdir().expect("home");
        let a = add(repo.path(), home.path(), "sess-a").await;
        let b = add(repo.path(), home.path(), "sess-b").await;
        commit(&a, "a.txt", "one\nA\nthree\n");
        commit(&b, "a.txt", "one\nB\nthree\n");
        std::fs::write(repo.path().join("a.txt"), "one\nMAIN\nthree\n").expect("main edit");
        sh(repo.path(), &["commit", "-qam", "main moves"]);
        let before = sh(Path::new(&a.path), &["status", "--porcelain"]);
        let report = scan(home.path()).await;
        assert_eq!(sh(Path::new(&a.path), &["status", "--porcelain"]), before);
        let ea = report
            .items
            .iter()
            .find(|e| e.session_id == "sess-a")
            .expect("a");
        assert_eq!(ea.status, "conflicts");
        assert!(
            ea.collisions
                .iter()
                .any(|c| c.with == "base" && c.files[0].path == "a.txt")
        );
        let pair = ea
            .collisions
            .iter()
            .find(|c| c.with == "worktree")
            .expect("pair");
        assert_eq!(pair.session_id.as_deref(), Some("sess-b"));
        assert!(pair.hint.contains("rebase"));
        assert_eq!(ea.uncommitted, "none");
    }

    /// `git merge-tree --write-tree` arrived in git 2.38; older hosts (such as Ubuntu 22.04's 2.34)
    /// cannot run these checks, and Noyce explains that to the person instead.
    fn merge_tree_writes_trees() -> bool {
        let out = std::process::Command::new("git").arg("--version").output();
        let text = out
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();
        let mut parts = text
            .split_whitespace()
            .nth(2)
            .unwrap_or_default()
            .split('.')
            .map(|p| p.parse::<u32>().unwrap_or(0));
        let (major, minor) = (parts.next().unwrap_or(0), parts.next().unwrap_or(0));
        let ok = (major, minor) >= (2, 38);
        if !ok {
            eprintln!("skipped: git {major}.{minor} has no merge-tree --write-tree (needs 2.38)");
        }
        ok
    }

    #[tokio::test]
    async fn disjoint_work_is_clean() {
        if !merge_tree_writes_trees() {
            return;
        }
        let repo = repo();
        let home = tempfile::tempdir().expect("home");
        let a = add(repo.path(), home.path(), "sess-a").await;
        let b = add(repo.path(), home.path(), "sess-b").await;
        commit(&a, "a.txt", "one\ntwo\nthree\nmore\n");
        commit(&b, "b.txt", "other\n");
        let report = scan(home.path()).await;
        assert!(
            report
                .items
                .iter()
                .all(|e| e.status == "clean" && e.conflict_files == 0)
        );
    }

    #[tokio::test]
    async fn uncommitted_changes_are_included_and_the_index_is_untouched() {
        if !merge_tree_writes_trees() {
            return;
        }
        let repo = repo();
        let home = tempfile::tempdir().expect("home");
        let a = add(repo.path(), home.path(), "sess-a").await;
        std::fs::write(repo.path().join("a.txt"), "one\nMAIN\nthree\n").expect("main edit");
        sh(repo.path(), &["commit", "-qam", "main moves"]);
        std::fs::write(Path::new(&a.path).join("a.txt"), "one\nDIRTY\nthree\n").expect("dirty");
        std::fs::write(Path::new(&a.path).join("new.txt"), "untracked\n").expect("new");
        let staged_before = sh(Path::new(&a.path), &["diff", "--cached", "--name-only"]);
        let report = scan(home.path()).await;
        let e = &report.items[0];
        assert_eq!(e.uncommitted, "included");
        assert_eq!(e.status, "conflicts");
        assert_eq!(base_conflict(e), (e.branch.clone(), Some(true)));
        assert_eq!(
            sh(Path::new(&a.path), &["diff", "--cached", "--name-only"]),
            staged_before
        );
        assert!(Path::new(&a.path).join("new.txt").exists());
    }

    #[tokio::test]
    async fn missing_base_branch_is_explained() {
        let repo = repo();
        let home = tempfile::tempdir().expect("home");
        let a = add(repo.path(), home.path(), "sess-a").await;
        sh(repo.path(), &["branch", "-m", "main", "trunk"]);
        let _ = a;
        let report = scan(home.path()).await;
        let e = report.items[0].error.as_ref().expect("error");
        assert!(e.why.contains("main") && !e.recovery.is_empty());
        assert_eq!(report.items[0].status, "error");
        assert_eq!(base_conflict(&report.items[0]).1, None, "not known");
    }

    #[tokio::test]
    async fn archived_worktrees_are_skipped_and_results_are_cached() {
        let repo = repo();
        let home = tempfile::tempdir().expect("home");
        let a = add(repo.path(), home.path(), "sess-a").await;
        commit(&a, "a.txt", "one\nA\nthree\n");
        let first = scan(home.path()).await;
        let second = scan(home.path()).await;
        assert_eq!(first.items, second.items);
        wt::archive(home.path(), &a).expect("archive");
        assert!(scan(home.path()).await.items.is_empty());
    }
}

//! The work of a task, carried from one machine to another: its commits and what is not committed
//! yet, in one Git bundle. It is never pushed anywhere.

use super::engine::{new_name, worktree};
use crate::ssh_host::{HostRunner, in_scope, scoped_script};
use crate::worktree_session::{self as worktrees, WorktreeRecord};
use noyce_core::file_preview::encode_base64;
use noyce_store::{JakeStepRow, JakeTask};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Larger work stays where it is: the line takes 22 MB at once, and base64 needs a third more.
const MOST: u64 = 15 * 1024 * 1024;

/// One task's work.
#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Pack {
    pub(super) task: String,
    /// The machine that packed it last.
    by: String,
    /// The run that made the folder. The folder is filed under it.
    run: String,
    branch: String,
    base_branch: String,
    base_commit: String,
    head: String,
    /// Everything in the folder, as a commit on top of `head` that no branch has.
    work: String,
    bundle: String,
}

fn folder() -> PathBuf {
    noyce_platform::noyce_home().join("jake-work")
}

/// The packs that are here: the task's file name, and what tells one pack of it from the next.
pub(super) fn packs() -> Vec<(String, String)> {
    let entries = std::fs::read_dir(folder()).into_iter().flatten().flatten();
    let name = |it: std::fs::DirEntry| {
        let name = it.file_name().into_string().ok()?;
        let (task, print) = name.strip_suffix(".json")?.split_once('.')?;
        Some((task.to_owned(), print.to_owned()))
    };
    entries.filter_map(name).collect()
}

/// The file name of a task.
pub(super) fn slug(task: &str) -> String {
    super::accounts::print(task)[..16].to_owned()
}

pub(super) fn read(task: &str, print: &str) -> Option<Pack> {
    let bytes = std::fs::read(folder().join(format!("{task}.{print}.json"))).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Drops a task's pack.
pub(super) fn drop_task(task: &str) {
    for (other, print) in packs() {
        if other == task {
            drop_pack(&other, &print);
        }
    }
}

/// Drops the packs of all tasks but these.
pub(super) fn drop_all_but<'a>(tasks: impl Iterator<Item = &'a str>) {
    let kept: Vec<String> = tasks.map(slug).collect();
    for (task, print) in packs() {
        if !kept.contains(&task) {
            drop_pack(&task, &print);
        }
    }
}

/// Keeps a pack and drops the one before it.
pub(super) fn keep(pack: &Pack) -> Result<(), String> {
    let (task, print) = (slug(&pack.task), pack.print());
    let bytes = serde_json::to_vec(pack).map_err(|error| error.to_string())?;
    let file = folder().join(format!("{task}.{print}.json"));
    noyce_platform::write_private_file(&file, &bytes)
        .map_err(|_| "Noyce could not keep the work of a task.".to_owned())?;
    for (other, old) in packs() {
        if other == task && old != print {
            drop_pack(&other, &old);
        }
    }
    Ok(())
}

fn drop_pack(task: &str, print: &str) {
    let plain = |it: &str| it.bytes().all(|it| it.is_ascii_hexdigit());
    if plain(task) && plain(print) {
        let _ = std::fs::remove_file(folder().join(format!("{task}.{print}.json")));
    }
}

impl Pack {
    fn print(&self) -> String {
        super::accounts::print(&format!("{} {} {}", self.branch, self.head, self.work))[..16]
            .to_owned()
    }
}

pub(super) async fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    git_with(dir, args, &[]).await
}

async fn git_with(dir: &Path, args: &[&str], more: &[(&str, &str)]) -> Result<String, String> {
    // Nobody is there to sign in, and a save is nobody's commit.
    let mut env = vec![
        ("GIT_TERMINAL_PROMPT", "0"),
        ("GCM_INTERACTIVE", "never"),
        ("GIT_AUTHOR_NAME", "Noyce"),
        ("GIT_AUTHOR_EMAIL", "noreply@noyce.dev"),
        ("GIT_COMMITTER_NAME", "Noyce"),
        ("GIT_COMMITTER_EMAIL", "noreply@noyce.dev"),
    ];
    env.extend_from_slice(more);
    let run = worktrees::run_env("git", dir, args, &env);
    let out = tokio::time::timeout(Duration::from_secs(120), run).await;
    let out = out
        .map_err(|_| "Git took too long.".to_owned())?
        .map_err(|error| error.to_string())?;
    if out.ok {
        Ok(out.stdout)
    } else {
        Err(noyce_core::redact::redact_chat_content(&out.stderr))
    }
}

/// A file next to the repository's own, where Git of the same system can reach it.
struct Scratch {
    /// As Git calls it.
    name: String,
    file: PathBuf,
    /// The SSH machine it is on.
    there: Option<HostRunner>,
}

impl Scratch {
    async fn new(dir: &Path) -> Result<Self, String> {
        let place = ["rev-parse", "--path-format=absolute", "--git-common-dir"];
        let place = git(dir, &place).await?;
        let name = format!("{place}/noyce-{}", super::accounts::new_id());
        let there = crate::ssh_host::scoped();
        let file = noyce_platform::executables::path_in_workspace(dir, &name);
        Ok(Self { name, file, there })
    }

    /// Fills it with the index that Git named.
    async fn copy_of(&self, dir: &Path, real: &str) -> Result<(), String> {
        let copy = scoped_script(r#"cp -p -- "$1" "$2""#, &[real, &self.name], None).await;
        if let Some(copied) = copy {
            return copied.map(|_| ());
        }
        let real = noyce_platform::executables::path_in_workspace(dir, real);
        crate::conflicts::copy_index(&real, &self.file).map_err(|error| error.to_string())
    }

    async fn write(&self, bytes: Vec<u8>) -> Result<(), String> {
        let written = scoped_script(r#"cat > "$1""#, &[&self.name], Some(bytes.clone())).await;
        if let Some(written) = written {
            return written.map(|_| ());
        }
        std::fs::write(&self.file, bytes).map_err(|error| error.to_string())
    }

    /// What is in it, unless that is more than can be moved.
    async fn read(&self) -> Result<Vec<u8>, String> {
        const LARGE: &str = "The work of a task is too large to move: it is over 15 MB.";
        let most = MOST.to_string();
        let read = r#"[ "$(wc -c < "$1")" -le "$2" ] || { echo large >&2; exit 1; }; cat -- "$1""#;
        if let Some(read) = scoped_script(read, &[&self.name, &most], None).await {
            return read.map_err(|why| if why == "large" { LARGE.into() } else { why });
        }
        let size = std::fs::metadata(&self.file).map_or(u64::MAX, |it| it.len());
        if size > MOST {
            return Err(LARGE.to_owned());
        }
        std::fs::read(&self.file).map_err(|error| error.to_string())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let Some(there) = self.there.take() else {
            let _ = std::fs::remove_file(&self.file);
            return;
        };
        let name = std::mem::take(&mut self.name);
        tokio::spawn(in_scope(there, async move {
            scoped_script(r#"rm -f -- "$1""#, &[&name], None).await
        }));
    }
}

/// Files everything in `tree` as a commit under `name`, without touching its index or branch.
pub(super) async fn save(tree: &Path, name: &str) -> Result<(String, String), String> {
    let head = git(tree, &["rev-parse", "HEAD"]).await?;
    // A copy of the real index, so files that did not change are not read again.
    let index = Scratch::new(tree).await?;
    let real = ["rev-parse", "--path-format=absolute", "--git-path", "index"];
    let real = git(tree, &real).await?;
    index.copy_of(tree, &real).await?;
    let own = [("GIT_INDEX_FILE", index.name.as_str())];
    git_with(tree, &["add", "-A"], &own).await?;
    let files = git_with(tree, &["write-tree"], &own).await?;
    // The same files on the same commit give the same name, so nothing is sent twice.
    let at = git(tree, &["show", "-s", "--format=%ct", "HEAD"]).await?;
    let at = format!("{at} +0000");
    let when = [("GIT_AUTHOR_DATE", &*at), ("GIT_COMMITTER_DATE", &*at)];
    let commit = [
        "commit-tree",
        &files,
        "-p",
        "HEAD",
        "-m",
        "Work in progress",
    ];
    let work = git_with(tree, &commit, &when).await?;
    git(
        tree,
        &["update-ref", &format!("refs/noyce/jake/{name}"), &work],
    )
    .await?;
    Ok((head, work))
}

/// Packs what a task has now. `None` when it has no folder, or nothing changed since.
pub(super) async fn pack(
    task: &JakeTask,
    steps: &[JakeStepRow],
    me: &str,
) -> Result<Option<Pack>, String> {
    let Some(tree) = worktree(steps) else {
        return Ok(None);
    };
    let kept = packs();
    let known = |pack: &Pack| kept.contains(&(slug(&task.id), pack.print()));
    pack_tree(&task.id, tree, me, known).await
}

/// Packs the folder `tree` of a task. `None` when it is `known` as it is.
pub(super) async fn pack_tree(
    task: &str,
    tree: WorktreeRecord,
    me: &str,
    known: impl Fn(&Pack) -> bool,
) -> Result<Option<Pack>, String> {
    let path = Path::new(&tree.path);
    let name = slug(task);
    let (head, work) = save(path, &name).await?;
    let mut pack = Pack {
        task: task.to_owned(),
        by: me.to_owned(),
        run: tree.session_id,
        branch: tree.branch,
        base_branch: tree.base_branch,
        base_commit: tree.base_commit,
        head,
        work,
        bundle: String::new(),
    };
    if known(&pack) {
        return Ok(None);
    }
    let file = Scratch::new(path).await?;
    // The other clone has what the remotes have.
    let reference = format!("refs/noyce/jake/{name}");
    git(
        path,
        &[
            "bundle",
            "create",
            "--quiet",
            &file.name,
            &reference,
            "--not",
            "--remotes",
        ],
    )
    .await?;
    pack.bundle = encode_base64(&file.read().await?);
    Ok(Some(pack))
}

/// Puts carried work into `repo` on this machine, as the folder of its task. `mine` is the folder
/// the task has here already, from before it moved away. What is in there is saved first. Gives the
/// folder it is in.
pub(super) async fn unpack(
    pack: &Pack,
    repo: &Path,
    mine: Option<WorktreeRecord>,
) -> Result<WorktreeRecord, String> {
    let commit = |it: &str| it.len() >= 40 && it.bytes().all(|it| it.is_ascii_hexdigit());
    if ![&pack.head, &pack.work, &pack.base_commit]
        .into_iter()
        .all(|it| commit(it))
    {
        return Err("The work of a task arrived damaged.".to_owned());
    }
    let name = slug(&pack.task);
    let file = Scratch::new(repo).await?;
    file.write(crate::attachments::decode(&pack.bundle)?)
        .await?;
    // Offline, the clone may have what it needs all the same.
    let _ = git(repo, &["fetch", "--quiet", "--all"]).await;
    let reference = format!("refs/noyce/jake/{name}");
    git(
        repo,
        &[
            "fetch",
            "--quiet",
            "--no-tags",
            &file.name,
            &format!("+{reference}:{reference}"),
        ],
    )
    .await
    .map_err(|error| {
        if error.contains("prerequisite") {
            "The project there lacks commits this builds on, and they could not be fetched. Push them, or fetch them there.".to_owned()
        } else {
            error
        }
    })?;
    let brought = git(repo, &["rev-parse", &reference]).await?;
    let on = git(repo, &["rev-parse", &format!("{reference}^")]).await?;
    if (brought.as_str(), on.as_str()) != (pack.work.as_str(), pack.head.as_str()) {
        return Err("The work of a task arrived damaged.".to_owned());
    }
    let tree = match mine {
        Some(tree) => {
            save(Path::new(&tree.path), &format!("{name}-before")).await?;
            tree
        }
        None => {
            let base = worktrees::BaseRef {
                branch: &pack.base_branch,
                commit: &pack.base_commit,
            };
            new_name(repo, &pack.run, &pack.branch, Some(base)).await?
        }
    };
    let path = Path::new(&tree.path);
    git(path, &["reset", "--quiet", "--hard", &pack.head]).await?;
    git(path, &["clean", "--quiet", "-fd"]).await?;
    git(path, &["read-tree", "-u", "-m", "HEAD", &pack.work]).await?;
    git(path, &["reset", "--quiet"]).await?;
    Ok(tree)
}

impl Pack {
    /// The same work, for a folder that is filed under `run`.
    pub(super) fn filed_under(self, run: &str) -> Self {
        Self {
            run: run.to_owned(),
            ..self
        }
    }

    /// Whether this machine packed it: then its own folder is at least as new.
    pub(super) fn is_by(&self, me: &str) -> bool {
        self.by == me
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use noyce_core::jake::{EventSource, StepKind, TaskStatus, Template};
    use std::process::Command;

    fn sh(dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git").current_dir(dir).args(args).output();
        let out = out.unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    fn clone(origin: &Path, to: &Path) {
        sh(origin, &["clone", "-q", ".", &to.to_string_lossy()]);
        sh(to, &["config", "user.name", "T"]);
        sh(to, &["config", "user.email", "t@example.com"]);
    }

    #[tokio::test]
    async fn an_edit_of_the_same_length_right_after_a_checkout_is_saved() {
        let home = tempfile::tempdir().unwrap();
        let (tree, plan) = (home.path(), home.path().join("plan"));
        sh(tree, &["init", "-q", "-b", "main"]);
        // Changed times are all a test can set.
        sh(tree, &["config", "core.trustctime", "false"]);
        sh(tree, &["config", "user.name", "T"]);
        sh(tree, &["config", "user.email", "t@example.com"]);
        // An edit of the same length in the moment of a checkout: Git reads such a file again
        // only while the index is not newer than the file.
        let then = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
        let set = |at: &Path| {
            let file = std::fs::OpenOptions::new().write(true).open(at).unwrap();
            file.set_modified(then).unwrap();
        };
        std::fs::write(&plan, "one\n").unwrap();
        set(&plan);
        sh(tree, &["add", "-A"]);
        sh(tree, &["commit", "-qm", "first"]);
        std::fs::write(&plan, "two\n").unwrap();
        set(&plan);
        set(&tree.join(".git/index"));
        let (_, work) = save(tree, "t").await.unwrap();
        assert_eq!(sh(tree, &["show", &format!("{work}:plan")]), "two");
    }

    #[tokio::test]
    async fn work_arrives_with_its_commits_and_what_was_not_committed() {
        let home = tempfile::tempdir().unwrap();
        let at = |name: &str| home.path().join(name);
        std::fs::create_dir(at("origin")).unwrap();
        sh(&at("origin"), &["init", "-q", "-b", "main"]);
        std::fs::write(at("origin/.gitignore"), "secret\n").unwrap();
        std::fs::write(at("origin/a"), "one\n").unwrap();
        std::fs::write(at("origin/gone"), "x\n").unwrap();
        sh(&at("origin"), &["add", "-A"]);
        let who = ["-c", "user.name=T", "-c", "user.email=t@example.com"];
        sh(
            &at("origin"),
            &[&who[..], &["commit", "-qm", "first"]].concat(),
        );
        clone(&at("origin"), &at("here"));
        clone(&at("origin"), &at("there"));

        let run = format!("jake-pack-{}", std::process::id());
        let here = at("here");
        let tree = super::super::engine::new_worktree(&here, &run, "jake/noy-1");
        let tree = tree.await.unwrap();
        let folder = Path::new(&tree.path);
        std::fs::write(folder.join("a"), "two\n").unwrap();
        sh(folder, &["commit", "-qam", "second"]);
        std::fs::write(folder.join("a"), "three\n").unwrap();
        std::fs::write(folder.join("new"), "n\n").unwrap();
        std::fs::write(folder.join("secret"), "s\n").unwrap();
        std::fs::remove_file(folder.join("gone")).unwrap();
        let before = sh(folder, &["status", "--porcelain"]);

        let now = Utc::now();
        let task = JakeTask {
            id: run.clone(),
            source: EventSource::Linear,
            external_id: "1".into(),
            project_id: "p".into(),
            repo: None,
            ticket_key: "NOY-1".into(),
            title: "Fix".into(),
            body: String::new(),
            url: None,
            template: Template::Fix,
            status: TaskStatus::Queued,
            wait: None,
            branch: None,
            auto_started_at: None,
            started_at: None,
            wanted: None,
            created_at: now,
            updated_at: now,
        };
        let step = JakeStepRow {
            id: "s".into(),
            task_id: run.clone(),
            kind: StepKind::Implement,
            seq: 1,
            agent: None,
            model: None,
            run_id: Some(run.clone()),
            machine_id: None,
            started_at: now,
            ..JakeStepRow::default()
        };
        let steps = [step];
        let mut packed = pack(&task, &steps, "here").await.unwrap().unwrap();
        assert_eq!(
            sh(folder, &["status", "--porcelain"]),
            before,
            "nothing moved"
        );
        keep(&packed).unwrap();
        let mine = |it: &(String, String)| it.0 == slug(&run);
        assert!(
            pack(&task, &steps, "here").await.unwrap().is_none(),
            "kept once"
        );
        let kept = packs().into_iter().find(mine).unwrap();
        packed = read(&kept.0, &kept.1).unwrap();
        assert!(packed.is_by("here") && !packed.is_by("there"));

        // On the other machine.
        packed.run = format!("{run}-there");
        unpack(&packed, &at("there"), None).await.unwrap();
        let root = worktrees::managed_root();
        let tree = worktrees::load_record(&root, &packed.run).unwrap();
        let folder = PathBuf::from(&tree.path);
        assert_eq!(tree.branch, "jake/noy-1");
        // Git on Windows may write its own line endings.
        let text = || {
            let text = std::fs::read_to_string(folder.join("a")).unwrap();
            text.trim_end().to_owned()
        };
        assert_eq!(sh(&folder, &["log", "--format=%s"]), "second\nfirst");
        assert_eq!(sh(&folder, &["status", "--porcelain"]), before);
        assert_eq!(text(), "three");
        assert!(!folder.join("secret").exists(), "ignored files stay");

        // It comes back later over an older state of the same folder, which is saved first.
        std::fs::write(folder.join("a"), "mine\n").unwrap();
        unpack(&packed, &at("there"), Some(tree)).await.unwrap();
        assert_eq!(text(), "three");
        let saved = format!("refs/noyce/jake/{}-before:a", slug(&run));
        assert_eq!(sh(&folder, &["show", &saved]), "mine");

        let bad = Pack {
            head: "--upload-pack=x".into(),
            ..packed.clone()
        };
        assert!(unpack(&bad, &at("there"), None).await.is_err());
        drop_pack(&kept.0, &kept.1);
        assert!(!packs().iter().any(mine));
        drop_pack("..", "../x");
    }
}

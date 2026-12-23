//! Read-only per-session git status and diff for local API and E2EE Remote.

use crate::api::{AppState, validate_auth};
use crate::workspace_files::resolve_session_workspace;
use axum::Json;
use axum::extract::{Path as AxumPath, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use noyce_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;
use tokio::sync::Mutex;

const MAX_GIT_BYTES: u64 = 1_048_576;
const GIT_TIMEOUT_SECS: u64 = 10;

#[derive(Debug, Clone, Serialize)]
struct SessionChanges {
    repo: String,
    diff: String,
    status: String,
    lossy: bool,
    truncated: bool,
    /// One entry per changed file, as a git client lists them.
    files: Vec<Value>,
    /// The checked-out branch and how far it is from its upstream.
    git_branch: Option<noyce_core::gitchanges::BranchInfo>,
}

/// New files git does not track yet are shown in full, within these bounds.
const MAX_NEW_FILES: usize = 300;
const MAX_NEW_FILE_BYTES: u64 = 256 * 1024;
const MAX_NEW_FILES_TOTAL: usize = 768 * 1024;

/// A whole-file diff for a file git does not track, read from the workspace (text only, bounded).
fn untracked_diff(repo: &Path, path: &str) -> Option<String> {
    if !Path::new(path)
        .components()
        .all(|part| matches!(part, std::path::Component::Normal(_)))
    {
        return None;
    }
    let full = repo.join(path);
    let meta = std::fs::symlink_metadata(&full).ok()?;
    if !meta.is_file() || meta.len() > MAX_NEW_FILE_BYTES {
        return None;
    }
    noyce_core::gitchanges::new_file_diff(path, &std::fs::read(full).ok()?)
}

#[derive(Default, Deserialize)]
pub(crate) struct ChangesQuery {
    path: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChangesError {
    NotGitRepo,
    TooLarge,
    Timeout,
    Io,
    InvalidPath,
}

impl ChangesError {
    fn status_code(self) -> StatusCode {
        match self {
            Self::NotGitRepo => StatusCode::BAD_REQUEST,
            Self::TooLarge => StatusCode::PAYLOAD_TOO_LARGE,
            Self::Timeout => StatusCode::GATEWAY_TIMEOUT,
            Self::Io => StatusCode::INTERNAL_SERVER_ERROR,
            Self::InvalidPath => StatusCode::BAD_REQUEST,
        }
    }

    fn message(self) -> &'static str {
        match self {
            Self::NotGitRepo => "Workspace is not a git repository",
            Self::TooLarge => "Workspace diff exceeds 1 MiB limit",
            Self::Timeout => "Git status or diff timed out",
            Self::Io => "Could not inspect workspace changes",
            Self::InvalidPath => "Choose a relative file inside the workspace",
        }
    }
}

async fn run_git_readonly(repo: &Path, args: &[&str]) -> Result<(String, bool), ChangesError> {
    use tokio::io::AsyncReadExt as _;
    let mut arguments = vec![
        "--no-pager",
        "-c",
        "safe.directory=*",
        "-c",
        "core.quotepath=off",
        "-c",
        "core.fsmonitor=false",
    ];
    arguments.extend_from_slice(args);
    let native = noyce_platform::executables::workspace_command("git", repo, &arguments)
        .map_err(|_| ChangesError::Io)?;
    let mut command = tokio::process::Command::from(native);
    command
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_LITERAL_PATHSPECS", "1")
        .env("LC_ALL", "C")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);
    let mut child = command.spawn().map_err(|_| ChangesError::Io)?;
    let stdout = child.stdout.take().ok_or(ChangesError::Io)?;
    tokio::time::timeout(std::time::Duration::from_secs(GIT_TIMEOUT_SECS), async {
        let mut bytes = Vec::new();
        stdout
            .take(MAX_GIT_BYTES + 1)
            .read_to_end(&mut bytes)
            .await
            .map_err(|_| ChangesError::Io)?;
        if bytes.len() as u64 > MAX_GIT_BYTES {
            let _ = child.kill().await;
            return Err(ChangesError::TooLarge);
        }
        let status = child.wait().await.map_err(|_| ChangesError::Io)?;
        if !status.success() {
            return Err(ChangesError::NotGitRepo);
        }
        Ok(match String::from_utf8(bytes) {
            Ok(text) => (text, false),
            Err(error) => (String::from_utf8_lossy(error.as_bytes()).into_owned(), true),
        })
    })
    .await
    .map_err(|_| ChangesError::Timeout)?
}

/// The repository root containing `workspace`, and the workspace's folder inside it when it is
/// a subfolder: `git status` lists the whole repository, so a subfolder session would otherwise
/// show every change in the repo.
async fn repo_scope(workspace: &Path) -> (std::path::PathBuf, Option<String>) {
    let Ok((top, _)) = run_git_readonly(workspace, &["rev-parse", "--show-toplevel"]).await else {
        return (workspace.to_path_buf(), None);
    };
    let Ok(top) = Path::new(top.trim_end()).canonicalize() else {
        return (workspace.to_path_buf(), None);
    };
    match workspace.strip_prefix(&top) {
        Ok(rel) if !rel.as_os_str().is_empty() => {
            let prefix = rel
                .components()
                .map(|part| part.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            (top, Some(prefix))
        }
        _ => (top, None),
    }
}

/// Largest `context` a review may ask for; any file this long is over the output limit anyway.
const MAX_DIFF_CONTEXT: u64 = 1_000_000;

/// How one file's diff is read when the diff pane asks for more than the changed lines.
#[derive(Debug, Default, Clone, Copy)]
struct FileDiffOptions<'a> {
    /// Unchanged lines around each change (`git diff --unified`); a large number gives the whole file.
    context: Option<u32>,
    /// The file's name before a rename, so git pairs both names instead of showing an added file.
    old_path: Option<&'a str>,
}

impl<'a> FileDiffOptions<'a> {
    fn from_request(request: &'a Value) -> Self {
        Self {
            context: request
                .get("context")
                .and_then(Value::as_u64)
                .map(|lines| u32::try_from(lines.min(MAX_DIFF_CONTEXT)).unwrap_or(u32::MAX)),
            old_path: request.get("old_path").and_then(Value::as_str),
        }
    }
}

fn valid_relative_path(path: &str) -> bool {
    !path.is_empty()
        && Path::new(path)
            .components()
            .all(|part| matches!(part, std::path::Component::Normal(_)))
}

async fn collect_changes(
    workspace: &Path,
    path: Option<&str>,
) -> Result<SessionChanges, ChangesError> {
    collect_file_changes(workspace, path, FileDiffOptions::default()).await
}

async fn collect_file_changes(
    workspace: &Path,
    path: Option<&str>,
    options: FileDiffOptions<'_>,
) -> Result<SessionChanges, ChangesError> {
    if path.is_some_and(|path| !valid_relative_path(path))
        || options
            .old_path
            .is_some_and(|old| !valid_relative_path(old))
    {
        return Err(ChangesError::InvalidPath);
    }
    // Context and the old name only describe one file's diff.
    let options = if path.is_some() {
        options
    } else {
        FileDiffOptions::default()
    };
    let canonical = workspace
        .canonicalize()
        .map_err(|_| ChangesError::NotGitRepo)?;
    if !canonical.is_dir() {
        return Err(ChangesError::NotGitRepo);
    }
    // A managed worktree is reviewed against the commit it was cut from, so committed work shows.
    let base = match crate::worktree_session::diff_base(
        &crate::worktree_session::managed_root(),
        &canonical,
    ) {
        Some(base) => base,
        // A repository with no commits has no HEAD, which `git diff HEAD` rejects; a new
        // project is exactly where someone opens Changes first.
        None if run_git_readonly(&canonical, &["rev-parse", "--verify", "--quiet", "HEAD"])
            .await
            .is_err() =>
        {
            noyce_core::EMPTY_TREE_OBJECT.to_owned()
        }
        None => "HEAD".to_owned(),
    };
    let (root, prefix) = repo_scope(&canonical).await;
    let path = match (&prefix, path) {
        // Listed paths are repository-root-relative and are sent back as they were listed.
        (Some(prefix), Some(path)) if !path.starts_with(&format!("{prefix}/")) => {
            Some(format!("{prefix}/{path}"))
        }
        (Some(_), Some(path)) => Some(path.to_owned()),
        (Some(prefix), None) => Some(prefix.clone()),
        (None, path) => path.map(str::to_owned),
    };
    let old_path = match (&prefix, options.old_path) {
        (Some(prefix), Some(old)) if !old.starts_with(&format!("{prefix}/")) => {
            Some(format!("{prefix}/{old}"))
        }
        (_, old) => old.map(str::to_owned),
    };
    let path = path.as_deref();
    let whole_scope = prefix.is_some() && path == prefix.as_deref();
    let unified = options.context.map(|lines| format!("--unified={lines}"));
    let mut args = vec!["diff", "--no-ext-diff", "--no-textconv"];
    if let Some(unified) = &unified {
        args.push(unified);
    }
    args.push(&base);
    if let Some(path) = path {
        args.extend(["--", path]);
        if let Some(old) = old_path.as_deref().filter(|old| *old != path) {
            args.push(old);
        }
    }
    let (diff, diff_lossy, truncated) = match run_git_readonly(&root, &args).await {
        Ok((diff, lossy)) => (diff, lossy, false),
        // Keep the complete bounded status list so a large review remains navigable.
        Err(ChangesError::TooLarge) => (String::new(), false, true),
        Err(error) => return Err(error),
    };
    let mut status_args = vec!["status", "--porcelain=v1", "-z", "--branch", "-uall"];
    if let Some(path) = path {
        status_args.extend(["--", path]);
    }
    let (status_raw, status_lossy) = run_git_readonly(&root, &status_args).await?;
    let (git_branch, mut entries) = noyce_core::gitchanges::parse_status(&status_raw);
    if let Some(path) = path.filter(|_| !whole_scope) {
        entries.retain(|entry| entry.path == path || entry.old_path.as_deref() == Some(path));
    }
    // `git diff` leaves out files git does not track yet; a git client shows them as added.
    let mut diff = diff;
    let mut budget = MAX_NEW_FILES_TOTAL;
    let mut binary_new = std::collections::HashSet::new();
    if !truncated {
        for entry in entries.iter().filter(|e| e.untracked()).take(MAX_NEW_FILES) {
            match untracked_diff(&root, &entry.path) {
                Some(patch) if patch.len() <= budget => {
                    budget -= patch.len();
                    diff.push_str(&patch);
                }
                Some(_) => {}
                None => {
                    binary_new.insert(entry.path.clone());
                }
            }
        }
    }
    let mut counts: std::collections::HashMap<String, noyce_core::gitchanges::FileCount> =
        noyce_core::gitchanges::per_file_counts(&diff)
            .into_iter()
            .map(|count| (count.path.clone(), count))
            .collect();
    if truncated {
        let mut numstat_args = Vec::with_capacity(args.len() + 1);
        numstat_args.push("diff");
        numstat_args.push("--numstat");
        numstat_args.push("-z");
        numstat_args.extend_from_slice(&args[1..]);
        if let Ok((numstat_raw, _)) = run_git_readonly(&root, &numstat_args).await {
            let mut fields = numstat_raw.split('\0');
            while let Some(line) = fields.next() {
                let mut parts = line.splitn(3, '\t');
                let (Some(a), Some(d), Some(p)) = (parts.next(), parts.next(), parts.next()) else {
                    continue;
                };
                let path = if p.is_empty() {
                    // NUL numstat represents renames as counts, old path, new path.
                    let (Some(_old), Some(new)) = (fields.next(), fields.next()) else {
                        break;
                    };
                    new
                } else {
                    p
                };
                let added = a.parse::<u32>().unwrap_or(0);
                let removed = d.parse::<u32>().unwrap_or(0);
                let binary = a == "-" || d == "-";
                counts.insert(
                    path.to_string(),
                    noyce_core::gitchanges::FileCount {
                        path: path.to_string(),
                        added,
                        removed,
                        binary,
                    },
                );
            }
        }
    }
    let files = entries
        .iter()
        .map(|entry| {
            let count = counts.get(&entry.path);
            json!({
                "path": entry.path,
                "old_path": entry.old_path,
                "state": entry.state(),
                "staged": entry.staged(),
                "unstaged": entry.unstaged(),
                "added": count.map_or(0, |c| c.added),
                "removed": count.map_or(0, |c| c.removed),
                "binary": count.is_some_and(|c| c.binary) || binary_new.contains(&entry.path),
                "counted": count.is_some(),
            })
        })
        .collect();
    // The plain status lines stay for older apps, without the branch header.
    let status = entries
        .iter()
        .map(|entry| format!("{}{} {}", entry.index, entry.worktree, entry.path))
        .collect::<Vec<_>>()
        .join("\n");
    Ok(SessionChanges {
        repo: noyce_platform::workspaces::display_path(&canonical),
        diff,
        status,
        lossy: diff_lossy || status_lossy,
        truncated,
        files,
        git_branch,
    })
}

/// Returns read-only git status and diff for a session's resolved workspace.
pub(crate) async fn get_handler(
    headers: HeaderMap,
    AxumPath(session_id): AxumPath<String>,
    Query(query): Query<ChangesQuery>,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let workspace = crate::working_folder::shown(&state.db, &session_id)
        .await
        .map_err(|_| StatusCode::NOT_FOUND)?;
    let changes = collect_changes(&workspace, query.path.as_deref())
        .await
        .map_err(ChangesError::status_code)?;
    Ok(Json(json!({
        "session_id": session_id,
        "repo": changes.repo,
        "diff": changes.diff,
        "status": changes.status,
        "lossy": changes.lossy,
        "truncated": changes.truncated,
        "files": changes.files,
        "git_branch": changes.git_branch,
    })))
}

/// Handles E2EE Remote `changes` requests for a session's workspace.
pub(crate) async fn remote_command(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let Some(session_id) = request.get("session_id").and_then(Value::as_str) else {
        return json!({"type": "error", "message": "Missing session"});
    };
    // A chat whose agent runs on an SSH target: read git on that host.
    if let Some(reply) = crate::ssh_remote::changes_for(db, session_id, request).await {
        return reply;
    }
    let workspace = match crate::working_folder::shown(db, session_id).await {
        Ok(path) => path,
        Err(message) => return json!({"type": "error", "message": message}),
    };
    // Named when the agent works in another checkout than the one the chat was opened in.
    let opened = resolve_session_workspace(&*db.lock().await, session_id).ok();
    let works_in = (opened.as_ref() != Some(&workspace))
        .then(|| workspace.file_name())
        .flatten()
        .map(|name| name.to_string_lossy().into_owned());
    match collect_file_changes(
        &workspace,
        request.get("path").and_then(Value::as_str),
        FileDiffOptions::from_request(request),
    )
    .await
    {
        Ok(changes) => json!({
            "type": "changes",
            "session_id": session_id,
            "repo": changes.repo,
            "diff": changes.diff,
            "status": changes.status,
            "lossy": changes.lossy,
            "truncated": changes.truncated,
            "files": changes.files,
            "git_branch": changes.git_branch,
            "works_in": works_in,
        }),
        Err(err) => json!({"type": "error", "message": err.message()}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use noyce_core::{AgentId, Project, Session, SessionState, Surface};

    fn seeded_db_with_session(session_id: &str, repo: &Path) -> Arc<Mutex<Database>> {
        let mut db = Database::open_in_memory().expect("in-memory db");
        let project = Project::from_origin(None, &repo.to_string_lossy(), None);
        let now = chrono::Utc::now();
        let session = Session {
            id: session_id.to_owned(),
            agent: AgentId::Codex,
            surface: Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            pid: None,
            title: Some("Changes Test".to_owned()),
            model: None,
            state: SessionState::Idle,
            started_at: now,
            last_event_at: now,
        };
        let checkpoint = noyce_store::SourceCheckpoint {
            file_path: "fixture".into(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: "fixture".into(),
            last_ingested_at: now,
        };
        db.commit_batch(&[project], &[session], &[], &[], &[], &checkpoint)
            .expect("commit");
        db.record_session_cwd(session_id, &repo.to_string_lossy())
            .expect("cwd");
        Arc::new(Mutex::new(db))
    }

    #[tokio::test]
    async fn remote_changes_returns_git_status_and_diff_and_handles_non_utf8_lossily() {
        let repo = tempfile::tempdir().expect("repo");
        let git = |args: &[&str]| {
            assert!(
                std::process::Command::new("git")
                    .args(args)
                    .current_dir(repo.path())
                    .status()
                    .expect("git")
                    .success()
            );
        };
        git(&["init"]);
        git(&["config", "user.email", "test@example.com"]);
        git(&["config", "user.name", "Test"]);
        std::fs::write(repo.path().join("tracked.txt"), "one\n").expect("write");
        git(&["add", "tracked.txt"]);
        git(&["commit", "-m", "init"]);

        std::fs::write(repo.path().join("tracked.txt"), b"one\n\xff\xfe\n").expect("modify");
        std::fs::write(repo.path().join("untracked.txt"), "hello\n").expect("untracked");

        let db = seeded_db_with_session("codex:changes-test", repo.path());
        let response = remote_command(
            &db,
            &json!({"type": "changes", "session_id": "codex:changes-test"}),
        )
        .await;
        assert_eq!(response["type"], "changes");
        assert_eq!(response["lossy"], true);
        let status = response["status"].as_str().expect("status");
        assert!(status.contains("M tracked.txt"));
        assert!(status.contains("?? untracked.txt"));
        let diff = response["diff"].as_str().expect("diff");
        assert!(diff.contains("tracked.txt"));
    }

    #[tokio::test]
    async fn a_subfolder_workspace_lists_only_its_own_changes() {
        let repo = tempfile::tempdir().expect("repo");
        let git = |args: &[&str]| {
            assert!(
                std::process::Command::new("git")
                    .args(args)
                    .current_dir(repo.path())
                    .status()
                    .expect("git")
                    .success()
            );
        };
        git(&["init", "-b", "main"]);
        git(&["config", "user.email", "test@example.com"]);
        git(&["config", "user.name", "Test"]);
        std::fs::create_dir_all(repo.path().join("pkg")).expect("dir");
        std::fs::write(repo.path().join("pkg").join("a.rs"), "a\n").expect("write");
        std::fs::write(repo.path().join("outside.rs"), "a\n").expect("write");
        git(&["add", "."]);
        git(&["commit", "-m", "init"]);
        std::fs::write(repo.path().join("pkg").join("a.rs"), "b\n").expect("edit");
        std::fs::write(repo.path().join("pkg").join("new.rs"), "n\n").expect("new");
        std::fs::write(repo.path().join("outside.rs"), "b\n").expect("edit");
        std::fs::write(repo.path().join("elsewhere.rs"), "n\n").expect("new");

        let changes = collect_changes(&repo.path().join("pkg"), None)
            .await
            .expect("changes");
        let mut paths: Vec<_> = changes
            .files
            .iter()
            .map(|f| f["path"].as_str().expect("path").to_owned())
            .collect();
        paths.sort();
        assert_eq!(paths, ["pkg/a.rs", "pkg/new.rs"]);
        assert!(changes.diff.contains("+++ b/pkg/new.rs"));
        assert!(!changes.diff.contains("outside.rs"));

        let single = collect_changes(&repo.path().join("pkg"), Some("pkg/a.rs"))
            .await
            .expect("single");
        assert_eq!(single.files.len(), 1);
        assert_eq!(single.files[0]["path"], "pkg/a.rs");
        assert!(single.diff.contains("+++ b/pkg/a.rs"));
    }

    #[tokio::test]
    async fn changes_list_files_like_a_git_client_with_new_files_shown_in_full() {
        let repo = tempfile::tempdir().expect("repo");
        let git = |args: &[&str]| {
            assert!(
                std::process::Command::new("git")
                    .args(args)
                    .current_dir(repo.path())
                    .status()
                    .expect("git")
                    .success()
            );
        };
        git(&["init", "-b", "main"]);
        git(&["config", "user.email", "test@example.com"]);
        git(&["config", "user.name", "Test"]);
        std::fs::write(repo.path().join("staged.rs"), "a\n").expect("write");
        std::fs::write(repo.path().join("edited.rs"), "a\nb\n").expect("write");
        std::fs::write(repo.path().join("gone.rs"), "x\n").expect("write");
        git(&["add", "."]);
        git(&["commit", "-m", "init"]);
        std::fs::write(repo.path().join("staged.rs"), "a\nadded\n").expect("stage");
        git(&["add", "staged.rs"]);
        std::fs::write(repo.path().join("edited.rs"), "a\nchanged\n").expect("edit");
        std::fs::remove_file(repo.path().join("gone.rs")).expect("delete");
        std::fs::create_dir(repo.path().join("src")).expect("dir");
        std::fs::write(
            repo.path().join("src").join("new.rs"),
            "fn main() {}\n// two\n",
        )
        .expect("new");

        let db = seeded_db_with_session("codex:client-test", repo.path());
        let response = remote_command(
            &db,
            &json!({"type": "changes", "session_id": "codex:client-test"}),
        )
        .await;
        assert_eq!(response["type"], "changes", "{response}");
        assert_eq!(response["git_branch"]["name"], "main");
        let files = response["files"].as_array().expect("files");
        let file = |path: &str| {
            files
                .iter()
                .find(|f| f["path"] == path)
                .expect("file is listed")
        };
        assert_eq!(file("staged.rs")["state"], "modified");
        assert_eq!(file("staged.rs")["staged"], true);
        assert_eq!(file("staged.rs")["unstaged"], false);
        assert_eq!(
            (
                file("staged.rs")["added"].as_u64(),
                file("staged.rs")["removed"].as_u64()
            ),
            (Some(1), Some(0))
        );
        assert_eq!(file("edited.rs")["staged"], false);
        assert_eq!(
            (
                file("edited.rs")["added"].as_u64(),
                file("edited.rs")["removed"].as_u64()
            ),
            (Some(1), Some(1))
        );
        assert_eq!(file("gone.rs")["state"], "deleted");
        // A new file inside a new folder is listed by its own path, with its lines, and its diff is there.
        assert_eq!(file("src/new.rs")["state"], "untracked");
        assert_eq!(file("src/new.rs")["added"].as_u64(), Some(2));
        assert!(
            response["diff"]
                .as_str()
                .expect("diff")
                .contains("+++ b/src/new.rs")
        );

        let single = remote_command(
            &db,
            &json!({"type": "changes", "session_id": "codex:client-test", "path": "src/new.rs"}),
        )
        .await;
        let diff = single["diff"].as_str().expect("diff");
        assert!(diff.contains("+fn main() {}"), "{diff}");
        assert_eq!(single["files"].as_array().expect("files").len(), 1);
    }

    #[tokio::test]
    async fn remote_changes_rejects_non_git_workspace() {
        let dir = tempfile::tempdir().expect("non-git");
        let db = seeded_db_with_session("codex:nongit-test", dir.path());
        let response = remote_command(
            &db,
            &json!({"type": "changes", "session_id": "codex:nongit-test"}),
        )
        .await;
        assert_eq!(response["type"], "error");
    }

    #[tokio::test]
    async fn oversized_review_keeps_file_list_and_allows_a_single_file_diff() {
        let repo = tempfile::tempdir().expect("repo");
        for args in [
            vec!["init"],
            vec!["config", "user.email", "test@example.com"],
            vec!["config", "user.name", "Test"],
        ] {
            assert!(
                std::process::Command::new("git")
                    .args(args)
                    .current_dir(repo.path())
                    .output()
                    .expect("git")
                    .status
                    .success()
            );
        }
        std::fs::write(repo.path().join("large.txt"), "base\n").expect("base");
        std::fs::write(repo.path().join("small.txt"), "base\n".repeat(10)).expect("base");
        for args in [vec!["add", "."], vec!["commit", "-m", "base"]] {
            assert!(
                std::process::Command::new("git")
                    .args(args)
                    .current_dir(repo.path())
                    .output()
                    .expect("git")
                    .status
                    .success()
            );
        }
        assert!(
            std::process::Command::new("git")
                .args(["mv", "small.txt", "café.txt"])
                .current_dir(repo.path())
                .status()
                .expect("rename")
                .success()
        );
        std::fs::write(
            repo.path().join("large.txt"),
            "large change\n".repeat(100_000),
        )
        .expect("large change");
        std::fs::write(
            repo.path().join("café.txt"),
            format!("small change\n{}", "base\n".repeat(9)),
        )
        .expect("small change");
        let db = seeded_db_with_session("codex:large-review", repo.path());
        let response = remote_command(&db, &json!({"session_id": "codex:large-review"})).await;
        assert_eq!(response["type"], "changes", "{response}");
        assert_eq!(response["truncated"], true);
        let counts = response["files"]
            .as_array()
            .expect("files")
            .iter()
            .find(|f| f["path"] == "café.txt")
            .expect("unicode path");
        assert_eq!(counts["added"], 1);
        assert_eq!(counts["removed"], 1);
        assert!(
            response["status"]
                .as_str()
                .expect("status")
                .contains("café.txt")
        );
        let response = remote_command(
            &db,
            &json!({"session_id": "codex:large-review", "path": "café.txt"}),
        )
        .await;
        assert_eq!(response["truncated"], false);
        let diff = response["diff"].as_str().expect("diff");
        assert!(diff.contains("+small change"));
        assert!(!diff.contains("large.txt"));
        let rejected = remote_command(
            &db,
            &json!({"session_id": "codex:large-review", "path": "../outside.txt"}),
        )
        .await;
        assert_eq!(rejected["type"], "error");
    }

    #[tokio::test]
    async fn one_file_diff_can_carry_the_whole_file_and_both_names_of_a_rename() {
        let repo = tempfile::tempdir().expect("repo");
        let git = |args: &[&str]| {
            assert!(
                std::process::Command::new("git")
                    .args(args)
                    .current_dir(repo.path())
                    .output()
                    .expect("git")
                    .status
                    .success()
            );
        };
        git(&["init"]);
        git(&["config", "user.email", "test@example.com"]);
        git(&["config", "user.name", "Test"]);
        let lines: Vec<String> = (1..=40).map(|n| format!("line {n}")).collect();
        std::fs::write(repo.path().join("long.txt"), lines.join("\n") + "\n").expect("long");
        std::fs::write(repo.path().join("before.txt"), lines.join("\n") + "\n").expect("before");
        git(&["add", "."]);
        git(&["commit", "-m", "base"]);
        let mut edited = lines.clone();
        edited[19] = "line twenty".to_owned();
        std::fs::write(repo.path().join("long.txt"), edited.join("\n") + "\n").expect("edit");
        git(&["mv", "before.txt", "after.txt"]);
        std::fs::write(repo.path().join("after.txt"), edited.join("\n") + "\n").expect("edit");
        let db = seeded_db_with_session("codex:context", repo.path());

        let short = remote_command(
            &db,
            &json!({"session_id": "codex:context", "path": "long.txt"}),
        )
        .await;
        let short = short["diff"].as_str().expect("diff");
        assert!(short.contains("+line twenty"), "{short}");
        assert!(
            !short.contains(" line 1\n"),
            "the usual diff keeps three lines of context: {short}"
        );

        let full = remote_command(
            &db,
            &json!({"session_id": "codex:context", "path": "long.txt", "context": 5_000_000_u64}),
        )
        .await;
        assert_eq!(full["type"], "changes", "{full}");
        let full = full["diff"].as_str().expect("diff");
        assert!(full.contains("@@ -1,40 +1,40 @@"), "{full}");
        assert!(
            full.contains(" line 1\n") && full.contains(" line 40\n"),
            "{full}"
        );

        let renamed = remote_command(
            &db,
            &json!({"session_id": "codex:context", "path": "after.txt", "old_path": "before.txt", "context": 1_000_000_u64}),
        )
        .await;
        let renamed = renamed["diff"].as_str().expect("diff");
        assert!(renamed.contains("rename from before.txt"), "{renamed}");
        assert!(
            renamed.contains(" line 1\n") && renamed.contains("+line twenty"),
            "{renamed}"
        );

        let escaped = remote_command(
            &db,
            &json!({"session_id": "codex:context", "path": "after.txt", "old_path": "../before.txt"}),
        )
        .await;
        assert_eq!(escaped["type"], "error");
    }

    #[tokio::test]
    async fn remote_changes_resolves_switched_conversation_root_id() {
        let repo = tempfile::tempdir().expect("repo");
        let git = |args: &[&str]| {
            assert!(
                std::process::Command::new("git")
                    .args(args)
                    .current_dir(repo.path())
                    .status()
                    .expect("git")
                    .success()
            );
        };
        git(&["init"]);
        git(&["config", "user.email", "test@example.com"]);
        git(&["config", "user.name", "Test"]);
        std::fs::write(repo.path().join("README.md"), "base\n").expect("write");
        git(&["add", "README.md"]);
        git(&["commit", "-m", "init"]);
        std::fs::write(repo.path().join("README.md"), "edited\n").expect("edit");

        let db = Database::open_in_memory().expect("in-memory db");
        let repo_str = repo.path().to_string_lossy().into_owned();
        db.save_conversation_launch("claude-root-1", "claude", &repo_str, Some("sonnet"))
            .expect("launch");
        db.continue_conversation("claude-root-1", "switch-target-1")
            .expect("continue");
        let db = Arc::new(Mutex::new(db));

        let response = remote_command(
            &db,
            &json!({"type": "changes", "session_id": "claude-root-1"}),
        )
        .await;
        assert_eq!(response["type"], "changes", "got {response}");
        assert!(
            response["status"]
                .as_str()
                .is_some_and(|s| s.contains("M README.md")),
            "status={response}"
        );
    }
}

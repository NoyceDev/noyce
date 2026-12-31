//! Running a chat's tools where its agent runs (`24-ssh`).
//!
//! [`HostRunner`] runs a program in a chat's folder: on this computer, or over the shared ssh
//! connection on the SSH target a remote chat runs on. Files, the workspace terminal and
//! attached files for remote chats go through here, so the Files pane, the workspace
//! terminal and attachments work the same for an agent on another machine.

use crate::ssh::SshTarget;
use crate::ssh_remote::{
    RESOLVE_DIR, Ran, RemoteSession, RemoteWorktree, RunError, find_session, run_raw,
};
use crate::workspace_files::{
    FileAccessError, MAX_LIST_ENTRIES, MAX_SAVE_BYTES, editable_text, preview_from_bytes, revision,
    validate_relative_path,
};
use crate::worktree_session::{WorktreeError, WorktreeRecord};
use noyce_store::Database;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex as AsyncMutex;

type Db = Arc<AsyncMutex<Database>>;

const TIMEOUT: Duration = Duration::from_secs(60);
/// Largest file read from a host for a preview (the inline image cap).
const MAX_READ_BYTES: u64 = 1024 * 1024;

/// Runs a remote chat's commands in its folder on its SSH target (chats on this computer
/// keep their local paths).
#[derive(Debug, Clone)]
pub(crate) struct HostRunner {
    pub target: SshTarget,
    /// The chat's folder, absolute, as the host spells it.
    pub folder: String,
    /// The remote chat.
    pub session_id: String,
    /// The worktree Noyce made for the chat on the host, if any.
    pub worktree: Option<RemoteWorktree>,
    /// Whether the chat's agent is still running (or reconnecting).
    pub busy: bool,
}

impl HostRunner {
    /// Runs things on `target` for no chat in particular.
    pub(crate) fn on(target: &SshTarget) -> Self {
        Self {
            target: target.clone(),
            folder: String::new(),
            session_id: String::new(),
            worktree: None,
            busy: false,
        }
    }

    /// The runner of a remote chat; `None` for a chat on this computer. The error is the
    /// reply to send when the chat ran on an SSH target that is no longer saved.
    pub(crate) async fn remote_for(db: &Db, session_id: &str) -> Option<Result<Self, Value>> {
        let (session, target) = find_session(db, session_id).await?;
        Some(Self::from_session(&session, target))
    }

    pub(crate) fn from_session(
        session: &RemoteSession,
        target: Option<SshTarget>,
    ) -> Result<Self, Value> {
        match target {
            Some(target) => Ok(Self {
                target,
                folder: session.folder.clone(),
                session_id: session.session_id.clone(),
                worktree: session.worktree.clone(),
                busy: matches!(session.state.as_str(), "connected" | "reconnecting"),
            }),
            None => Err(json!({
                "type": "error",
                "code": "no_target",
                "message": "This chat ran on an SSH target that was removed from Devices. Add the machine again in Devices to use it.",
            })),
        }
    }

    /// Runs `program args` in the chat's folder and feeds it `stdin`. The program's own
    /// failure is in the returned exit code; `Err` is a reply for the person (no ssh,
    /// connection failed, folder gone).
    pub(crate) async fn run(
        &self,
        program: &str,
        args: &[&str],
        stdin: Option<Vec<u8>>,
    ) -> Result<Ran, Value> {
        if program.is_empty() || program.starts_with('-') {
            return Err(json!({"type": "error", "message": "No program to run."}));
        }
        let (target, folder) = (&self.target, &self.folder);
        let mut words = vec![folder.as_str(), program];
        words.extend_from_slice(args);
        let ran = run_raw(target, RUN_SCRIPT, &words, stdin, TIMEOUT)
            .await
            .map_err(|error| error.reply())?;
        if ran.code == 97 && ran.stderr.contains("NOYCE-NO-FOLDER") {
            return Err(json!({
                "type": "error",
                "code": "folder_missing",
                "message": format!("The folder {folder} is gone from {}. The chat cannot use it any more.", crate::ssh::label(target)),
            }));
        }
        Ok(ran)
    }

    /// Runs a script with `sh` in the chat's folder: `$1`... are `args`.
    pub(crate) async fn script(
        &self,
        script: &str,
        args: &[&str],
        stdin: Option<Vec<u8>>,
    ) -> Result<Ran, Value> {
        let mut words = vec!["-c", script, "sh"];
        words.extend_from_slice(args);
        self.run("sh", &words, stdin).await
    }
}

/// `$1` folder, `$2...` the program and its arguments, each its own quoted word.
const RUN_SCRIPT: &str = r#"cd "$1" 2>/dev/null || { echo NOYCE-NO-FOLDER >&2; exit 97; }
shift
exec "$@""#;

// ---------------------------------------------------------------------------------------
// Scope: the chat a request acts on runs on an SSH target.
// ---------------------------------------------------------------------------------------

tokio::task_local! {
    /// The SSH host of the remote chat a request acts on. While it is set, git runs on that
    /// host, files git names are read there, and gh runs here against that repository.
    static SCOPE: HostRunner;
}

/// Runs `work` for a remote chat: git, gh and file reads inside it act on the chat's host.
pub(crate) async fn in_scope<F: std::future::Future>(runner: HostRunner, work: F) -> F::Output {
    SCOPE.scope(runner, work).await
}

/// Runs `work` in the scope of `session_id` when that chat runs on an SSH target; the error
/// reply when its target was removed.
pub(crate) async fn scoped_for<F: std::future::Future<Output = Value>>(
    db: &Db,
    session_id: &str,
    work: F,
) -> Value {
    match HostRunner::remote_for(db, session_id).await {
        None => work.await,
        Some(Ok(runner)) => in_scope(runner, work).await,
        Some(Err(reply)) => reply,
    }
}

/// Runs `work` in the scope of `session_id` when that chat runs on a saved SSH target, and as
/// it is otherwise.
pub(crate) async fn scoped_session<F: std::future::Future>(
    db: &AsyncMutex<Database>,
    session_id: &str,
    work: F,
) -> F::Output {
    match find_session(db, session_id).await {
        Some((session, Some(target))) => match HostRunner::from_session(&session, Some(target)) {
            Ok(runner) => in_scope(runner, work).await,
            Err(_) => work.await,
        },
        _ => work.await,
    }
}

pub(crate) fn scoped() -> Option<HostRunner> {
    SCOPE.try_with(Clone::clone).ok()
}

/// Runs a script on the machine in scope and gives what it printed; `None` when none is.
pub(crate) async fn scoped_script(
    script: &str,
    args: &[&str],
    stdin: Option<Vec<u8>>,
) -> Option<Result<Vec<u8>, String>> {
    let target = scoped()?.target;
    let ran = run_raw(&target, script, args, stdin, Duration::from_secs(120)).await;
    Some(match ran {
        Ok(ran) if ran.code == 0 => Ok(ran.stdout),
        Ok(ran) => Err(ran.stderr.trim().to_owned()),
        Err(error) => Err(reply_text(&error)),
    })
}

/// Whether the machine in scope does not answer now.
pub(crate) async fn scoped_gone() -> bool {
    let Some(HostRunner { target, .. }) = scoped() else {
        return false;
    };
    run_raw(&target, "exit 0", &[], None, TIMEOUT)
        .await
        .is_err()
}

/// Makes a worktree on `branch` on the machine in scope, from `base` or what is checked out
/// there. `None` when no machine is.
pub(crate) async fn scoped_add_worktree(
    repo: &std::path::Path,
    id: &str,
    branch: &str,
    base: Option<crate::worktree_session::BaseRef<'_>>,
) -> Option<Result<WorktreeRecord, WorktreeError>> {
    let target = scoped()?.target;
    let base = base.map(|it| (it.commit, it.branch));
    let made =
        crate::ssh_remote::create_worktree(&target, &host_path(repo), id, branch, base).await;
    Some(match made {
        Ok((tree, cwd)) => Ok(remote_record(id, &cwd, &tree)),
        Err(reply) if reply["code"] == "branch_exists" => {
            Err(WorktreeError::BranchExists(branch.to_owned()))
        }
        Err(reply) => Err(WorktreeError::Remote(
            reply["message"].as_str().unwrap_or_default().to_owned(),
        )),
    })
}

/// The remote chat's folder, as the workspace path of the chat in scope.
pub(crate) fn scoped_folder() -> Option<PathBuf> {
    scoped().map(|runner| PathBuf::from(runner.folder))
}

/// A path as the host spells it (this computer may use `\`).
fn host_path(path: &std::path::Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// Runs `program` for the chat in scope; `None` when no remote chat is in scope, so the caller
/// runs it here as usual. git runs on the host in `dir` with `envs`. Any other program is a
/// forge CLI (gh): it runs on this computer, with the person's own sign-in, against the
/// host repository's `origin` (`GH_REPO`).
pub(crate) async fn scoped_run(
    program: &str,
    dir: &std::path::Path,
    args: &[&str],
    stdin: Option<Vec<u8>>,
    envs: &[(&str, &str)],
) -> Option<Result<Ran, String>> {
    let target = scoped()?.target;
    let dir = host_path(dir);
    let name = std::path::Path::new(program)
        .file_stem()
        .map_or_else(|| program.to_owned(), |s| s.to_string_lossy().into_owned());
    if name == "git" {
        let mut words: Vec<String> = vec![
            dir,
            "env".into(),
            "GIT_TERMINAL_PROMPT=0".into(),
            "GIT_MERGE_AUTOEDIT=no".into(),
            "LC_ALL=C".into(),
        ];
        for (key, value) in envs {
            if !key.is_empty() && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                words.push(format!("{key}={value}"));
            }
        }
        words.push("git".into());
        words.extend(args.iter().map(|a| (*a).to_owned()));
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        return Some(
            run_raw(&target, RUN_SCRIPT, &words, stdin, Duration::from_secs(120))
                .await
                .map_err(|error| reply_text(&error))
                .and_then(|ran| {
                    if ran.code == 97 && ran.stderr.contains("NOYCE-NO-FOLDER") {
                        Err(format!(
                            "The folder {} is gone from {}.",
                            words[0],
                            crate::ssh::label(&target)
                        ))
                    } else {
                        Ok(ran)
                    }
                }),
        );
    }
    Some(forge_here(&target, &dir, program, args, stdin).await)
}

/// `[HOST/]OWNER/REPO` of the host repository's origin, for `GH_REPO`.
pub(crate) fn gh_repo(origin: &str) -> Option<String> {
    let forge = crate::forge::detect_forge(origin, None);
    let path = forge.project_path.trim_end_matches(".git");
    if forge.host.is_empty() || path.split('/').count() < 2 {
        return None;
    }
    Some(if forge.host == "github.com" {
        path.to_owned()
    } else {
        format!("{}/{path}", forge.host)
    })
}

async fn forge_here(
    target: &SshTarget,
    dir: &str,
    program: &str,
    args: &[&str],
    _stdin: Option<Vec<u8>>,
) -> Result<Ran, String> {
    let git = |args: &'static [&'static str]| async move {
        run_raw(
            target,
            RUN_SCRIPT,
            &[&[dir, "git"][..], args].concat(),
            None,
            TIMEOUT,
        )
        .await
        .ok()
        .filter(|ran| ran.code == 0)
        .map(|ran| String::from_utf8_lossy(&ran.stdout).trim().to_owned())
    };
    let origin = git(&["remote", "get-url", "origin"])
        .await
        .unwrap_or_default();
    let Some(repo) = gh_repo(&origin) else {
        return Ok(Ran {
            code: 1,
            stdout: Vec::new(),
            stderr: "This repository has no origin remote on a known forge".into(),
        });
    };
    // `--fill` reads commits from a local clone; this computer has none, so fill from the host.
    let mut words: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    if let Some(at) = words.iter().position(|w| w == "--fill") {
        let subject = git(&["log", "-1", "--format=%s"]).await.unwrap_or_default();
        let body = git(&["log", "-1", "--format=%b"]).await.unwrap_or_default();
        words.splice(at..=at, ["--title".into(), subject, "--body".into(), body]);
    }
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    // A folder with no repository, so gh takes the repository from GH_REPO only.
    let folder = std::env::temp_dir();
    let mut command =
        tokio::process::Command::from(noyce_platform::executables::background_command(program));
    command
        .args(&words)
        .current_dir(&folder)
        .env("GH_REPO", &repo)
        .env("GH_PROMPT_DISABLED", "1")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    match tokio::time::timeout(TIMEOUT, command.output()).await {
        Ok(Ok(output)) => Ok(Ran {
            code: output.status.code().unwrap_or(-1),
            stdout: output.stdout,
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        }),
        Ok(Err(error)) if error.kind() == std::io::ErrorKind::NotFound => Err(format!(
            "{program} is not installed on this computer. Pull requests for a chat on another machine use the GitHub CLI here: install it and run `gh auth login`."
        )),
        Ok(Err(error)) => Err(format!("{program} could not run: {error}.")),
        Err(_) => Err(format!("{program} did not finish within a minute.")),
    }
}

/// Reads a file git named: on the host when a remote chat is in scope.
pub(crate) async fn read_file(path: &std::path::Path) -> std::io::Result<Vec<u8>> {
    let Some(HostRunner { target, .. }) = scoped() else {
        return std::fs::read(path);
    };
    let ran = run_raw(
        &target,
        r#"[ -e "$1" ] || exit 96; [ -f "$1" ] || exit 94; head -c 4194304 "$1""#,
        &[&host_path(path)],
        None,
        TIMEOUT,
    )
    .await
    .map_err(|error| std::io::Error::other(reply_text(&error)))?;
    match ran.code {
        0 => Ok(ran.stdout),
        96 => Err(std::io::ErrorKind::NotFound.into()),
        _ => Err(std::io::Error::other(ran.stderr)),
    }
}

/// Whether a path git named exists: on the host when a remote chat is in scope.
pub(crate) async fn path_exists(path: &std::path::Path) -> bool {
    match scoped() {
        Some(HostRunner { target, .. }) => run_raw(
            &target,
            r#"[ -e "$1" ]"#,
            &[&host_path(path)],
            None,
            TIMEOUT,
        )
        .await
        .is_ok_and(|ran| ran.code == 0),
        _ => path.exists(),
    }
}

/// Whether a folder git named is there: on the host when a remote chat is in scope.
pub(crate) async fn is_dir(path: &std::path::Path) -> bool {
    match scoped() {
        Some(HostRunner { target, .. }) => run_raw(
            &target,
            r#"[ -d "$1" ]"#,
            &[&host_path(path)],
            None,
            TIMEOUT,
        )
        .await
        .is_ok_and(|ran| ran.code == 0),
        _ => path.is_dir(),
    }
}

/// Whether the agent of the remote chat in scope still runs; `None` when none is in scope.
pub(crate) fn scoped_busy() -> Option<bool> {
    scoped().map(|runner| runner.busy)
}

/// The worktree record of the remote chat in scope, built from what Noyce saved when it made
/// the worktree on the host; `None` when no remote chat is in scope.
pub(crate) fn scoped_record(id: &str) -> Option<Result<WorktreeRecord, WorktreeError>> {
    let runner = scoped()?;
    if runner.session_id != id {
        return None;
    }
    Some(match runner.worktree {
        Some(worktree) => Ok(remote_record(&runner.session_id, &runner.folder, &worktree)),
        None => Err(WorktreeError::NotFound),
    })
}

pub(crate) fn remote_record(
    session_id: &str,
    folder: &str,
    worktree: &RemoteWorktree,
) -> WorktreeRecord {
    WorktreeRecord {
        session_id: session_id.to_owned(),
        repo: worktree.repo.clone(),
        path: worktree.path.clone(),
        cwd: folder.to_owned(),
        branch: worktree.branch.clone(),
        base_branch: worktree.base_branch.clone(),
        base_commit: worktree.base_commit.clone(),
        created_at: String::new(),
        owner_kind: None,
        archived: false,
    }
}

/// Removes the worktree of the remote chat in scope on its host: only a folder Noyce made
/// under `~/.noyce/worktrees/checkouts`, never the base branch. `None` when no remote chat is
/// in scope. `$1` repository, `$2` worktree, `$3` `-d` or `-D`, `$4` branch.
pub(crate) async fn scoped_remove_worktree(
    record: &WorktreeRecord,
    delete_branch_hard: bool,
) -> Option<Result<(), WorktreeError>> {
    let target = scoped()?.target;
    if record.branch == record.base_branch
        || record.path.split('/').any(|part| part == "..")
        || !record.path.contains("/.noyce/worktrees/checkouts/")
    {
        return Some(Err(WorktreeError::Io(
            "this worktree record points outside the Noyce worktree folder".into(),
        )));
    }
    let flag = if delete_branch_hard { "-D" } else { "-d" };
    let ran = run_raw(
        &target,
        REMOVE_WORKTREE_SCRIPT,
        &[&record.repo, &record.path, flag, &record.branch],
        None,
        Duration::from_secs(120),
    )
    .await;
    Some(match ran {
        Ok(ran) if ran.code == 0 => Ok(()),
        Ok(ran) if ran.code == 97 => Err(WorktreeError::Io(format!(
            "the repository {} is gone from {}",
            record.repo,
            crate::ssh::label(&target)
        ))),
        Ok(ran) => Err(WorktreeError::Io(format!(
            "could not delete {} on {}: {}",
            record.path,
            crate::ssh::label(&target),
            ran.stderr.trim()
        ))),
        Err(error) => Err(WorktreeError::Remote(reply_text(&error))),
    })
}

const REMOVE_WORKTREE_SCRIPT: &str = r#"case $2 in */.noyce/worktrees/checkouts/*) ;; *) exit 95;; esac
cd "$1" 2>/dev/null || exit 97
git worktree remove --force "$2" >/dev/null 2>&1
if [ -e "$2" ]; then rm -rf "$2" || exit 1; fi
git worktree remove --force "$2" >/dev/null 2>&1 ||
git worktree remove --force "$(basename "$(dirname "$2")")/$(basename "$2")" >/dev/null 2>&1
rmdir "$(dirname "$2")" 2>/dev/null
git branch "$3" "$4" >/dev/null 2>&1
exit 0"#;

/// After a merge or discard removed a remote chat's worktree: the chat now points at the
/// repository it was cut from, so Files, Git and changes keep working.
pub(crate) async fn forget_worktree(db: &AsyncMutex<Database>, id: &str) {
    crate::ssh_remote::update_session(db, id, |session| {
        if let Some(worktree) = session.worktree.take() {
            session.folder = worktree.repo;
        }
    })
    .await;
}

/// The uncommitted work of a folder as a tree, built with a copy of the index on the host so
/// the real index is never touched; `None` when no remote chat is in scope.
pub(crate) async fn scoped_working_tree(dir: &std::path::Path) -> Option<Option<String>> {
    let target = scoped()?.target;
    let ran = run_raw(
        &target,
        WORKING_TREE_SCRIPT,
        &[&host_path(dir)],
        None,
        Duration::from_secs(120),
    )
    .await;
    Some(
        ran.ok()
            .filter(|ran| ran.code == 0)
            .map(|ran| String::from_utf8_lossy(&ran.stdout).trim().to_owned())
            .filter(|tree| !tree.is_empty()),
    )
}

const WORKING_TREE_SCRIPT: &str = r#"cd "$1" 2>/dev/null || exit 97
idx=$(git rev-parse --git-path index) || exit 1
t=$(mktemp "${TMPDIR:-/tmp}/noyce-index.XXXXXX") || exit 1
trap 'rm -f "$t"' EXIT
cp -p "$idx" "$t" || exit 1
GIT_INDEX_FILE=$t git add -A >/dev/null 2>&1 || exit 1
GIT_INDEX_FILE=$t git write-tree"#;

/// Whether a hook file is there and runnable; `None` when no remote chat is in scope.
pub(crate) async fn scoped_runnable(path: &std::path::Path) -> Option<bool> {
    let target = scoped()?.target;
    Some(
        run_raw(
            &target,
            r#"[ -f "$1" ] && [ -x "$1" ]"#,
            &[&host_path(path)],
            None,
            TIMEOUT,
        )
        .await
        .is_ok_and(|ran| ran.code == 0),
    )
}

// ---------------------------------------------------------------------------------------
// Pull requests and merge conflicts.
// ---------------------------------------------------------------------------------------

/// PR loop and PR review requests of a remote chat: git runs on its host, the forge is called
/// from this computer with the person's own sign-in. `None` for a chat on this computer.
pub(crate) async fn pr_command(db: &Db, request: &Value) -> Option<Value> {
    let id = request.get("session_id").and_then(Value::as_str)?;
    let runner = match HostRunner::remote_for(db, id).await? {
        Ok(runner) => runner,
        Err(reply) => return Some(reply),
    };
    let mut request = request.clone();
    // The client names the chat's folder as it shows it; git needs the path on the host.
    if request.get("workspace").is_some() {
        request["workspace"] = json!(runner.folder);
    }
    let review = request
        .get("type")
        .and_then(Value::as_str)
        .is_some_and(|kind| kind.starts_with("pr_review_"));
    Some(
        in_scope(runner, async {
            if review {
                crate::pr_review::remote_command(db, &request).await
            } else {
                crate::pr_loop::remote_command(db, &request).await
            }
        })
        .await,
    )
}

type Checked = (std::time::Instant, crate::conflicts::Entry);

#[derive(Default)]
struct ConflictCache {
    entries: std::collections::HashMap<String, Checked>,
    running: bool,
}

static CONFLICTS: std::sync::LazyLock<std::sync::Mutex<ConflictCache>> =
    std::sync::LazyLock::new(Default::default);

/// How long a remote worktree's conflict check is reused before it is checked again.
const CONFLICTS_FOR: Duration = Duration::from_secs(60);

fn conflict_cache() -> std::sync::MutexGuard<'static, ConflictCache> {
    CONFLICTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Predicted merge conflicts of remote chats' worktrees, checked on their hosts. Answers
/// from the last check at once and checks again in the background when it is older than a
/// minute; `force` waits for a fresh check.
pub(crate) async fn conflict_entries(db: &Db, force: bool) -> Vec<crate::conflicts::Entry> {
    let sessions = crate::ssh_remote::worktree_sessions(db).await;
    let ids: Vec<String> = sessions.iter().map(|(s, _)| s.session_id.clone()).collect();
    let stale = {
        let mut cache = conflict_cache();
        cache.entries.retain(|id, _| ids.contains(id));
        let stale = ids.iter().any(|id| {
            cache
                .entries
                .get(id)
                .is_none_or(|(at, _)| at.elapsed() >= CONFLICTS_FOR)
        });
        let start = stale && !cache.running && !force;
        if start {
            cache.running = true;
        }
        start
    };
    if force {
        check_conflicts(sessions).await;
    } else if stale {
        tokio::spawn(async move {
            check_conflicts(sessions).await;
            conflict_cache().running = false;
        });
    }
    let cache = conflict_cache();
    ids.iter()
        .filter_map(|id| cache.entries.get(id).map(|(_, entry)| entry.clone()))
        .collect()
}

/// The conflict entry of one remote chat's worktree; `None` for any other chat.
pub(crate) async fn conflict_entry(db: &Db, id: &str) -> Option<crate::conflicts::Entry> {
    let (session, _) = find_session(db, id).await?;
    session.worktree.as_ref()?;
    conflict_entries(db, false)
        .await
        .into_iter()
        .find(|entry| entry.session_id == id)
}

async fn check_conflicts(sessions: Vec<(RemoteSession, Option<SshTarget>)>) {
    for (session, target) in sessions {
        let Some(worktree) = session.worktree.clone() else {
            continue;
        };
        let record = remote_record(&session.session_id, &session.folder, &worktree);
        let entry = match HostRunner::from_session(&session, target) {
            Err(reply) => unreachable_entry(&record, &reply),
            Ok(runner) => match runner
                .script("git rev-parse -q --verify HEAD >/dev/null", &[], None)
                .await
            {
                Err(reply) => unreachable_entry(&record, &reply),
                Ok(_) if record.base_branch.is_empty() => unreachable_entry(
                    &record,
                    &json!({"message": "Noyce did not save which branch this worktree was cut from (it was made by an older version)."}),
                ),
                Ok(_) => in_scope(runner, crate::conflicts::check_against_base(&record)).await,
            },
        };
        conflict_cache().entries.insert(
            session.session_id.clone(),
            (std::time::Instant::now(), entry),
        );
    }
}

fn unreachable_entry(record: &WorktreeRecord, reply: &Value) -> crate::conflicts::Entry {
    crate::conflicts::Entry {
        session_id: record.session_id.clone(),
        branch: record.branch.clone(),
        base_branch: record.base_branch.clone(),
        uncommitted: "none".into(),
        uncommitted_note: None,
        status: "error".into(),
        conflict_files: 0,
        collisions: Vec::new(),
        error: Some(crate::conflicts::Explained {
            what: "Could not check this worktree for conflicts.".into(),
            why: reply
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("The host did not answer.")
                .to_owned(),
            recovery: "Check the machine in Devices, then press Check again.".into(),
        }),
    }
}

// ---------------------------------------------------------------------------------------
// Workers of a remote lead chat.
// ---------------------------------------------------------------------------------------

/// Starts a worker agent on the host of the remote lead chat in scope, in its own worktree
/// there cut from the machine's project folder. `None` when no remote chat is in scope.
pub(crate) async fn scoped_launch(
    db: &Db,
    agent: &str,
    model: Option<&str>,
    effort: Option<&str>,
) -> Option<Result<(String, WorktreeRecord), String>> {
    let runner = scoped()?;
    let agent = if agent == "claude" {
        "claude-code"
    } else {
        agent
    };
    if crate::ssh_remote::remote_agent(agent).is_none() {
        let host = crate::ssh::label(&runner.target);
        let name = crate::workers::agent_label(&*db.lock().await, agent);
        let kind = if agent.starts_with("generic-cli:") || agent.starts_with("plugin:") {
            " (custom agent)"
        } else {
            ""
        };
        return Some(Err(format!(
            "{name}{kind} can't start on {host}: custom agents run only on this computer. Pick Claude Code, Codex, Antigravity or OpenCode for workers on {host}."
        )));
    }
    let reply = crate::ssh_remote::launch(
        db,
        &json!({
            "type": "ssh_launch",
            "model": model,
            "effort": effort,
            "target_id": runner.target.id,
            "agent": agent,
            "worktree": true,
            "persistent": true,
        }),
    )
    .await;
    let Some(id) = reply
        .get("session_id")
        .and_then(Value::as_str)
        .filter(|_| reply["type"] != "error")
    else {
        return Some(Err(reply["message"]
            .as_str()
            .unwrap_or("The remote agent did not start.")
            .to_owned()));
    };
    let Some((session, _)) = find_session(db, id).await else {
        return Some(Err("The worker started but Noyce lost its record. End it in Devices and start the worker again.".to_owned()));
    };
    let Some(worktree) = session.worktree.as_ref() else {
        return Some(Err(
            "The worker started without a worktree. End it in Devices and start the worker again."
                .to_owned(),
        ));
    };
    Some(Ok((
        id.to_owned(),
        remote_record(id, &session.folder, worktree),
    )))
}

/// Types a worker's task into its agent on the host once the agent is ready; `None` for a
/// chat on this computer.
pub(crate) async fn type_task(db: &Db, session_id: &str, text: &str) -> Option<Result<(), String>> {
    find_session(db, session_id).await?;
    Some(
        if crate::ssh_remote::type_first_message(db, session_id, text).await {
            Ok(())
        } else {
            Err("The task did not reach the agent on the machine: it was still starting or waiting on a question in its terminal. Open the agent terminal, answer any question there, then send the task again.".to_owned())
        },
    )
}

/// Ends a remote chat's agent and its tmux session; `None` for a chat on this computer.
pub(crate) async fn end_remote(
    db: &AsyncMutex<Database>,
    session_id: &str,
) -> Option<Result<(), String>> {
    find_session(db, session_id).await?;
    let reply = crate::ssh_remote::end(db, session_id).await;
    Some(if reply["type"] == "error" {
        Err(reply["message"]
            .as_str()
            .unwrap_or("The remote agent was not stopped.")
            .to_owned())
    } else {
        Ok(())
    })
}

/// Writes a worker's task file on the host and keeps `.noyce/` out of git status there, as
/// on this computer. `None` when no remote chat is in scope.
pub(crate) async fn scoped_write_task(
    cwd: &str,
    rel: &str,
    content: String,
) -> Option<std::io::Result<()>> {
    let target = scoped()?.target;
    let ran = run_raw(
        &target,
        WRITE_TASK_SCRIPT,
        &[cwd, rel],
        Some(content.into_bytes()),
        TIMEOUT,
    )
    .await;
    Some(match ran {
        Ok(ran) if ran.code == 0 => Ok(()),
        Ok(ran) => Err(std::io::Error::other(ran.stderr.trim().to_owned())),
        Err(error) => Err(std::io::Error::other(reply_text(&error))),
    })
}

const WRITE_TASK_SCRIPT: &str = r#"cd "$1" 2>/dev/null || exit 97
mkdir -p "$(dirname "$2")" && cat > "$2" || exit 1
ex=$(git rev-parse --git-path info/exclude 2>/dev/null) || exit 0
mkdir -p "$(dirname "$ex")"
grep -qxF '.noyce/' "$ex" 2>/dev/null || printf '%s\n' '.noyce/' >> "$ex"
exit 0"#;

/// Runs a worker's check command with `sh` in `dir` on the host; `(passed, stdout, stderr)`.
/// `None` when no remote chat is in scope.
pub(crate) async fn scoped_shell(
    command: &str,
    dir: &std::path::Path,
    timeout: Duration,
) -> Option<Result<(bool, Vec<u8>, String), String>> {
    let target = scoped()?.target;
    let dir = host_path(dir);
    let ran = run_raw(
        &target,
        RUN_SCRIPT,
        &[&dir, "sh", "-c", command],
        None,
        timeout,
    )
    .await;
    Some(match ran {
        Ok(ran) if ran.code == 97 && ran.stderr.contains("NOYCE-NO-FOLDER") => Err(format!(
            "the worktree {dir} is gone from {}.",
            crate::ssh::label(&target)
        )),
        Ok(ran) => Ok((ran.code == 0, ran.stdout, ran.stderr)),
        Err(error) => Err(reply_text(&error)),
    })
}

// ---------------------------------------------------------------------------------------
// Files.
// ---------------------------------------------------------------------------------------

/// Resolves the root (`$root`, symlinks resolved) and refuses a `$2` that leaves it. Exit
/// 97 the folder is gone, 96 not found, 95 outside the folder, 93 a symlink.
const CONFINE: &str = r#"cd "$1" 2>/dev/null || exit 97
root=$(pwd -P); [ "$root" = / ] && root=
"#;

fn list_script(recursive: bool) -> String {
    let body = if recursive {
        r#"find . \( -name .git -o -name node_modules -o -name target -o -name .next -o -name dist \) -prune -o -type f -print 2>/dev/null | head -n 2001 | while IFS= read -r f; do printf '%s %s\n' "$(wc -c < "$f" | tr -d ' ')" "${f#./}"; done"#
    } else {
        r#"for f in * .[!.]* ..?*; do
  [ -L "$f" ] && continue
  [ -e "$f" ] || continue
  [ "$f" = .git ] && continue
  if [ -d "$f" ]; then printf 'd %s\n' "$f"
  elif [ -f "$f" ]; then printf 'f %s %s\n' "$(wc -c < "$f" | tr -d ' ')" "$f"
  fi
done | head -n 2001"#
    };
    format!(
        r#"{CONFINE}if [ -n "$2" ]; then cd -- "$2" 2>/dev/null || exit 96; fi
here=$(pwd -P)
case $here/ in "$root"/*) ;; *) exit 95;; esac
{body}
exit 0"#
    )
}

/// Prints the size on the first line, then the first `$3` bytes of the file (1 MiB if not said).
const READ_SCRIPT: &str = r#"f=$2
[ -L "$f" ] && exit 93
[ -e "$f" ] || exit 96
[ -f "$f" ] || exit 94
d=$(dirname -- "$f"); real=$(cd -P -- "$d" 2>/dev/null && pwd -P) || exit 96
case $real/ in "$root"/*) ;; *) exit 95;; esac
wc -c < "$f" | tr -d ' '
head -c "${3:-1048576}" "$f""#;

/// Replaces the file with stdin when its SHA-256 is still `$3` (when the host can tell).
const SAVE_SCRIPT: &str = r#"f=$2
[ -L "$f" ] && exit 93
[ -f "$f" ] || exit 96
d=$(dirname -- "$f"); real=$(cd -P -- "$d" 2>/dev/null && pwd -P) || exit 96
case $real/ in "$root"/*) ;; *) exit 95;; esac
if [ -n "$3" ]; then
  cur=$( { sha256sum < "$f" || shasum -a 256 < "$f"; } 2>/dev/null | cut -d' ' -f1)
  [ -z "$cur" ] || [ "$cur" = "$3" ] || exit 92
fi
t=$(mktemp "$real/.noyce-save.XXXXXX") || exit 91
cat > "$t" || { rm -f "$t"; exit 91; }
cat "$t" > "$f" || { rm -f "$t"; exit 91; }
rm -f "$t"
exit 0"#;

/// One file of that exact name anywhere in the folder (`$2`), for links that name only a file.
const FIND_SCRIPT: &str = r#"find . \( -name .git -o -name node_modules -o -name target -o -name .next -o -name dist -o -name .venv \) -prune -o -type f -name "$2" -print 2>/dev/null | head -n 2"#;

fn file_error(code: i32, stderr: &str) -> FileAccessError {
    match code {
        96 => FileAccessError::NotFound,
        95 => FileAccessError::BadPath("Path escapes the session workspace"),
        94 => FileAccessError::BadPath("Target is not a file"),
        93 => FileAccessError::BadPath(
            "This is a link to another file. Open the file it points to instead.",
        ),
        92 => FileAccessError::Conflict,
        97 => FileAccessError::BadPath("Workspace folder is unavailable"),
        _ => {
            tracing::debug!(code, stderr, "remote file command failed");
            FileAccessError::Io
        }
    }
}

fn error_reply(error: &FileAccessError) -> Value {
    json!({"type": "error", "message": error.message()})
}

/// Answers the Files pane (`repo_files`, `repo_file`, `save_repo_file`) for a remote chat;
/// `None` for a chat on this computer. Diagnostics and Open in editor need the file on this
/// computer, so they say so.
pub(crate) async fn files_command(db: &Db, session_id: &str, request: &Value) -> Option<Value> {
    let runner = match HostRunner::remote_for(db, session_id).await? {
        Ok(runner) => runner,
        Err(reply) => return Some(reply),
    };
    let rel = request.get("path").and_then(Value::as_str).unwrap_or("");
    Some(
        match request.get("type").and_then(Value::as_str).unwrap_or("") {
            "repo_files" => {
                let recursive = request["recursive"].as_bool() == Some(true);
                match list(&runner, rel, recursive).await {
                    Ok((path, entries, truncated)) => json!({
                        "type": "repo_files",
                        "session_id": session_id,
                        "path": path,
                        "entries": entries,
                        "truncated": truncated,
                        "remote": true,
                    }),
                    Err(reply) => reply,
                }
            }
            "repo_file" => {
                let path = if request["lookup_by_name"].as_bool() == Some(true) {
                    match find_by_name(&runner, rel).await {
                        Ok(path) => path,
                        Err(reply) => return Some(reply),
                    }
                } else {
                    rel.to_owned()
                };
                match preview(&runner, session_id, &path).await {
                    Ok(mut preview) => {
                        preview["type"] = json!("repo_file");
                        preview["session_id"] = json!(session_id);
                        preview["remote"] = json!(true);
                        preview
                    }
                    Err(reply) => reply,
                }
            }
            "read_media" => match media(&runner, session_id, request).await {
                Ok(reply) | Err(reply) => reply,
            },
            "read_document" => match document(&runner, session_id, request).await {
                Ok(reply) | Err(reply) => reply,
            },
            "save_repo_file" => {
                let content = request.get("content").and_then(Value::as_str).unwrap_or("");
                let expected = request.get("expected_revision").and_then(Value::as_str);
                match save(&runner, rel, content, expected).await {
                    Ok(revision) => {
                        json!({"type": "save_repo_file_ack", "session_id": session_id, "path": rel, "revision": revision})
                    }
                    Err(FileReply::Conflict) => json!({
                        "type": "error",
                        "code": "file_conflict",
                        "session_id": session_id,
                        "path": rel,
                        "message": FileAccessError::Conflict.message(),
                    }),
                    Err(FileReply::Reply(reply)) => reply,
                }
            }
            "lsp_diagnostics" => {
                json!({"type": "error", "code": "remote", "message": "Diagnostics run language servers on this computer, and this file is on another machine."})
            }
            "lsp_cancel" => {
                json!({"type": "lsp_cancel_ack", "request_id": request["request_id"], "cancelled": false})
            }
            "open_file" | "reveal_file" => {
                json!({"type": "error", "code": "remote", "message": "This file is on another machine, so Noyce cannot open it with an app on this computer. Save it to your device from the viewer, or open it in the workspace terminal."})
            }
            "open_in_editor" => {
                json!({"type": "error", "code": "remote", "message": "This file is on another machine, so an app on this computer cannot open it. Edit it here in Files, or in the workspace terminal."})
            }
            _ => json!({"type": "error", "message": "Unsupported workspace file command"}),
        },
    )
}

/// A cleaned relative path (`""` for the folder itself), or the reply refusing it.
fn clean(rel: &str, allow_empty: bool) -> Result<String, Value> {
    validate_relative_path(rel, allow_empty)
        .map(|path| path.to_string_lossy().replace('\\', "/"))
        .map_err(|error| error_reply(&error))
}

async fn list(
    runner: &HostRunner,
    rel: &str,
    recursive: bool,
) -> Result<(String, Vec<Value>, bool), Value> {
    let rel = clean(rel, true)?;
    let folder = runner_folder(runner);
    let ran = runner
        .script(&list_script(recursive), &[&folder, &rel], None)
        .await?;
    if ran.code != 0 {
        return Err(error_reply(&match ran.code {
            96 => FileAccessError::BadPath("Target is not a directory"),
            code => file_error(code, &ran.stderr),
        }));
    }
    let (mut entries, more) = parse_listing(&String::from_utf8_lossy(&ran.stdout), &rel, recursive);
    let truncated = more || entries.len() > MAX_LIST_ENTRIES;
    entries.truncate(MAX_LIST_ENTRIES);
    Ok((rel, entries, truncated))
}

fn runner_folder(runner: &HostRunner) -> String {
    runner.folder.clone()
}

/// Parses the list script's lines into Files pane entries, sorted like a local folder
/// (folders first, then by name; by path when recursive). The flag says the host had more.
pub(crate) fn parse_listing(stdout: &str, rel: &str, recursive: bool) -> (Vec<Value>, bool) {
    let join = |name: &str| {
        if rel.is_empty() {
            name.to_owned()
        } else {
            format!("{rel}/{name}")
        }
    };
    let lines: Vec<&str> = stdout.lines().collect();
    let more = lines.len() > 2000;
    let mut entries: Vec<(bool, String, String, Option<u64>)> = lines
        .iter()
        .take(2000)
        .filter_map(|line| {
            let (dir, size, name) = if recursive {
                let (size, name) = line.split_once(' ')?;
                (false, size.parse().ok(), name)
            } else if let Some(name) = line.strip_prefix("d ") {
                (true, None, name)
            } else {
                let (size, name) = line.strip_prefix("f ")?.split_once(' ')?;
                (false, size.parse().ok(), name)
            };
            if name.is_empty() || name.chars().any(char::is_control) {
                return None;
            }
            let path = join(name);
            let shown = if recursive {
                name.rsplit('/').next().unwrap_or(name).to_owned()
            } else {
                name.to_owned()
            };
            Some((dir, shown, path, size))
        })
        .collect();
    if recursive {
        entries.sort_by_key(|(_, _, path, _)| path.to_ascii_lowercase());
    } else {
        entries.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| a.1.to_ascii_lowercase().cmp(&b.1.to_ascii_lowercase()))
        });
    }
    let entries = entries
        .into_iter()
        .map(|(dir, name, path, size)| {
            json!({"name": name, "path": path, "kind": if dir { "dir" } else { "file" }, "size": size})
        })
        .collect();
    (entries, more)
}

/// The first line (size) and the bytes after it.
fn split_read(stdout: &[u8]) -> Option<(u64, &[u8])> {
    let newline = stdout.iter().position(|b| *b == b'\n')?;
    let size = std::str::from_utf8(&stdout[..newline])
        .ok()?
        .trim()
        .parse()
        .ok()?;
    Some((size, &stdout[newline + 1..]))
}

async fn read(runner: &HostRunner, rel: &str) -> Result<(u64, Vec<u8>), FileAccessError> {
    read_in(runner, &runner_folder(runner), rel, MAX_READ_BYTES).await
}

async fn read_in(
    runner: &HostRunner,
    folder: &str,
    rel: &str,
    most: u64,
) -> Result<(u64, Vec<u8>), FileAccessError> {
    let args = [folder, rel, &most.to_string()];
    let ran = runner
        .script(&format!("{CONFINE}{READ_SCRIPT}"), &args, None)
        .await
        .map_err(|_| FileAccessError::Io)?;
    if ran.code != 0 {
        return Err(file_error(ran.code, &ran.stderr));
    }
    let (size, bytes) = split_read(&ran.stdout).ok_or(FileAccessError::Io)?;
    let keep = usize::try_from(most.min(size)).unwrap_or(usize::MAX);
    Ok((size, bytes[..bytes.len().min(keep)].to_vec()))
}

/// The folder of the file `named` and its path in it: a file attached to this chat is in the
/// attachments folder on the host, everything else in the chat's own folder.
fn place<'a>(runner: &HostRunner, chat: &str, named: &'a str) -> (String, &'a str) {
    for id in [chat, &runner.session_id] {
        let (folder, name) = named.rsplit_once('/').unwrap_or_default();
        if folder.starts_with('/') && folder.ends_with(&format!("/.noyce/attachments/{id}")) {
            return (folder.to_owned(), name);
        }
    }
    (runner_folder(runner), named)
}

async fn preview(runner: &HostRunner, chat: &str, named: &str) -> Result<Value, Value> {
    let (folder, rel) = place(runner, chat, named);
    let rel = clean(rel, false)?;
    let read = read_in(runner, &folder, &rel, MAX_READ_BYTES).await;
    let (size, bytes) = read.map_err(|e| error_reply(&e))?;
    let mut preview = preview_from_bytes(&rel, size, &bytes);
    if folder != runner.folder {
        preview["path"] = json!(named);
        preview["attachment"] = json!(true);
    }
    Ok(preview)
}

/// `read_document` for a file on the host: it is fetched and read here.
async fn document(runner: &HostRunner, chat: &str, request: &Value) -> Result<Value, Value> {
    let named = request["path"].as_str().unwrap_or_default();
    if request["text"] == true {
        let (folder, rel) = place(runner, chat, named);
        let ask = crate::documents::window_ask(request);
        return window(runner, &folder, &clean(rel, false)?, &ask).await;
    }
    let bytes = fetch(runner, chat, named).await?;
    let fail = |why: &str| json!({"type": "error", "message": why});
    let file = crate::documents::keep(bytes, named).await;
    let file = file.ok_or_else(|| fail(NO_ROOM))?;
    Ok(crate::documents::reply(file.path(), request).await)
}

const NO_ROOM: &str =
    "Noyce could not save the file to read it. Check that this computer's disk has free space.";

/// `read_media` for a file on the host: it is fetched once and read here.
async fn media(runner: &HostRunner, chat: &str, request: &Value) -> Result<Value, Value> {
    let named = request["path"].as_str().unwrap_or_default();
    let fail = |why: &str| json!({"type": "error", "message": why});
    if !crate::media::reads(named) {
        return Err(fail("That is not a video or a recording Noyce can read."));
    }
    let (folder, rel) = place(runner, chat, named);
    let path = format!("{}/{}", folder.trim_end_matches('/'), clean(rel, false)?);
    let target = &runner.target;
    if request["again"] == true {
        crate::media::forget_on_host(target, &path).await;
    }
    let job = match crate::media::read_on_host(target, &path) {
        Some(job) => job,
        None => {
            let bytes = fetch(runner, chat, named).await?;
            let attached = folder != runner_folder(runner);
            let job = crate::media::from_host(target, &path, bytes, attached).await;
            job.ok_or_else(|| fail(NO_ROOM))?
        }
    };
    Ok(crate::media::answer(&job, request).await)
}

/// All bytes of a file on the host, up to the size of an attachment.
async fn fetch(runner: &HostRunner, chat: &str, named: &str) -> Result<Vec<u8>, Value> {
    let (folder, rel) = place(runner, chat, named);
    let rel = clean(rel, false)?;
    let most = crate::attachments::MAX_FILE_BYTES as u64;
    let read = read_in(runner, &folder, &rel, most).await;
    let (size, bytes) = read.map_err(|e| error_reply(&e))?;
    let fail = |why: &str| json!({"type": "error", "message": why});
    if size > most {
        return Err(fail(
            "It is over 15 MiB, too large to fetch from that machine. Save a smaller copy there.",
        ));
    }
    Ok(bytes)
}

/// Prints how many lines the file has and then the first 1,000 from line `$3` on; with `$4` only
/// those with these words, the first 201 of them, with their numbers.
const WINDOW_SCRIPT: &str = r#"f=./$2
[ -L "$f" ] && exit 93
[ -f "$f" ] || exit 96
d=$(dirname -- "$f"); real=$(cd -P -- "$d" 2>/dev/null && pwd -P) || exit 96
case $real/ in "$root"/*) ;; *) exit 95;; esac
if [ -n "$4" ]; then
  tail -n +"$3" "$f" | LC_ALL=C grep -n -i -F -m 201 -e "$4" | cut -c 1-4000
else
  wc -l < "$f" | tr -d ' '
  tail -n +"$3" "$f" | head -n 1000 | cut -c 1-4000 | head -c 400000
fi
exit 0"#;

/// Some lines of a long text on the host. It is searched there, so its size does not matter.
async fn window(
    runner: &HostRunner,
    folder: &str,
    rel: &str,
    ask: &crate::documents::text::Ask,
) -> Result<Value, Value> {
    let from = ask.from.to_string();
    let args = [folder, rel, &from, &ask.find];
    let ran = runner
        .script(&format!("{CONFINE}{WINDOW_SCRIPT}"), &args, None)
        .await
        .map_err(|_| error_reply(&FileAccessError::Io))?;
    if ran.code != 0 {
        return Err(error_reply(&file_error(ran.code, &ran.stderr)));
    }
    Ok(json!({"type": "document", "window": window_of(&ran.stdout, ask)}))
}

fn window_of(printed: &[u8], ask: &crate::documents::text::Ask) -> Value {
    let printed = String::from_utf8_lossy(printed);
    let mut all = printed.lines();
    if ask.find.is_empty() {
        // The last line may have no end, so it is not counted.
        let count = all
            .next()
            .and_then(|it| it.parse::<u64>().ok())
            .unwrap_or(0);
        let lines: Vec<_> = (ask.from..).zip(all).collect();
        let next = lines.last().map_or(ask.from, |it| it.0 + 1);
        let more = next <= count;
        return json!({"lines": lines, "total": count.max(next - 1), "next": more.then_some(next)});
    }
    let found = all.filter_map(|it| {
        let (number, line) = it.split_once(':')?;
        Some((number.parse::<u64>().ok()? + ask.from - 1, line))
    });
    let mut lines: Vec<_> = found.collect();
    let next = lines.get(200).map(|it| it.0);
    lines.truncate(200);
    json!({"lines": lines, "total": null, "next": next})
}

async fn find_by_name(runner: &HostRunner, name: &str) -> Result<String, Value> {
    let rel = clean(name, false)?;
    if rel.contains('/') || rel.contains(['*', '?', '[', '\\']) {
        return Err(error_reply(&FileAccessError::BadPath(
            "A single filename is required",
        )));
    }
    let folder = runner_folder(runner);
    let ran = runner
        .script(&format!("{CONFINE}{FIND_SCRIPT}"), &[&folder, &rel], None)
        .await?;
    let out = String::from_utf8_lossy(&ran.stdout);
    let found: Vec<&str> = out.lines().filter(|l| !l.is_empty()).collect();
    match found.as_slice() {
        [one] => Ok(one.trim_start_matches("./").to_owned()),
        [] => Err(error_reply(&FileAccessError::NotFound)),
        _ => Err(error_reply(&FileAccessError::BadPath(
            "More than one file has this name. Use its workspace path.",
        ))),
    }
}

enum FileReply {
    Conflict,
    Reply(Value),
}

async fn save(
    runner: &HostRunner,
    rel: &str,
    content: &str,
    expected: Option<&str>,
) -> Result<String, FileReply> {
    if content.len() > MAX_SAVE_BYTES {
        return Err(FileReply::Reply(error_reply(&FileAccessError::BadPath(
            "File is too large to edit here",
        ))));
    }
    let rel = clean(rel, false).map_err(FileReply::Reply)?;
    let (size, current) = read(runner, &rel)
        .await
        .map_err(|e| FileReply::Reply(error_reply(&e)))?;
    if size > MAX_SAVE_BYTES as u64 {
        return Err(FileReply::Reply(error_reply(&FileAccessError::BadPath(
            "Only complete UTF-8 text files can be edited",
        ))));
    }
    let name = rel.rsplit('/').next().unwrap_or(&rel);
    editable_text(name, &current).map_err(|e| FileReply::Reply(error_reply(&e)))?;
    if expected.is_some_and(|expected| expected != revision(&current)) {
        return Err(FileReply::Conflict);
    }
    let folder = runner_folder(runner);
    let ran = runner
        .script(
            &format!("{CONFINE}{SAVE_SCRIPT}"),
            &[&folder, &rel, expected.unwrap_or("")],
            Some(content.as_bytes().to_vec()),
        )
        .await
        .map_err(FileReply::Reply)?;
    match ran.code {
        0 => Ok(revision(content.as_bytes())),
        92 => Err(FileReply::Conflict),
        code => Err(FileReply::Reply(error_reply(&file_error(
            code,
            &ran.stderr,
        )))),
    }
}

// ---------------------------------------------------------------------------------------
// Workspace terminal.
// ---------------------------------------------------------------------------------------

/// `$1` folder, `$2` tmux session name. A login shell in the folder, inside tmux when the
/// host has it, so reopening the terminal finds the same shell.
pub(crate) fn terminal_script() -> String {
    format!(
        r#"{RESOLVE_DIR}
cd "$d" 2>/dev/null || {{ echo "The folder $d is not on this machine any more."; sleep 5; exit 97; }}
if command -v tmux >/dev/null 2>&1; then exec tmux new-session -A -s "$2" -c "$d" \; set-option -t "$2" status off; fi
exec "${{SHELL:-/bin/sh}}" -l"#
    )
}

/// The tmux session of one workspace terminal (`workspace-terminal-<hash>[-n]`).
pub(crate) fn terminal_tmux(terminal_id: &str) -> String {
    let tail = terminal_id
        .strip_prefix("workspace-terminal-")
        .unwrap_or(terminal_id);
    let (hash, number) = tail.split_once('-').unwrap_or((tail, ""));
    let short: String = hash.chars().take(16).collect();
    if number.is_empty() {
        format!("noyce-term-{short}")
    } else {
        format!("noyce-term-{short}-{number}")
    }
}

fn terminal_base(session_id: &str, target: &SshTarget, folder: &str) -> String {
    use sha2::Digest as _;
    let key = format!(
        "{session_id}:ssh://{}{folder}",
        crate::ssh::destination(target)
    );
    let digest = sha2::Sha256::digest(key.as_bytes());
    let hash: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    format!("workspace-terminal-{hash}")
}

fn running_terminals(base: &str) -> Vec<noyce_pty::SessionRecord> {
    let mut list: Vec<_> = noyce_pty::list_active_sessions()
        .into_iter()
        .filter(|r| r.session_id == base || r.session_id.starts_with(&format!("{base}-")))
        .collect();
    list.sort_by(|a, b| a.started_at.cmp(&b.started_at));
    list
}

/// Workspace terminals of a remote chat (`workspace_terminal`, `workspace_terminals`,
/// `close_workspace_terminal`): shells in the chat's folder on the host. `None` for a chat
/// on this computer.
pub(crate) async fn terminal_command(db: &Db, session_id: &str, request: &Value) -> Option<Value> {
    let (session, target) = find_session(db, session_id).await?;
    let Some(target) = target else {
        return Some(
            HostRunner::from_session(&session, None)
                .err()
                .unwrap_or_default(),
        );
    };
    let base = terminal_base(session_id, &target, &session.folder);
    let running = running_terminals(&base);
    Some(match request["type"].as_str() {
        // The shell of the remote computer, the one the SSH sign-in gives.
        Some("terminal_shells") => json!({
            "type": "terminal_shells",
            "session_id": session_id,
            "shells": [{"id": "remote", "label": "Remote shell"}],
            "default": "remote",
            "chosen": false,
        }),
        Some("terminal_shell_default") => json!({
            "type": "error",
            "message": "A chat on an SSH computer opens that computer's own shell. Change the login shell there to use another one.",
        }),
        Some("workspace_terminals") => json!({
            "type": "workspace_terminals",
            "session_id": session_id,
            "terminals": running.iter().map(|r| r.session_id.clone()).collect::<Vec<_>>(),
        }),
        Some("workspace_terminal") => {
            let fresh = request["fresh"].as_bool().unwrap_or(false);
            if !fresh && let Some(first) = running.first() {
                return Some(
                    json!({"type": "workspace_terminal", "session_id": session_id, "terminal_id": first.session_id}),
                );
            }
            if running.len() >= 8 {
                return Some(
                    json!({"type": "error", "message": "Close a terminal first; a chat can have 8."}),
                );
            }
            let taken: Vec<&str> = running.iter().map(|r| r.session_id.as_str()).collect();
            let next = std::iter::once(base.clone())
                .chain((2..=9).map(|n| format!("{base}-{n}")))
                .find(|candidate| !taken.contains(&candidate.as_str()))
                .unwrap_or_else(|| format!("{base}-9"));
            let remote = crate::ssh_remote::remote_sh(
                &terminal_script(),
                &[&session.folder, &terminal_tmux(&next)],
            );
            let workspace = crate::ssh_remote::workspace_label(&target, &session.folder);
            match crate::ssh_remote::start_client(&next, &target, &workspace, remote, None).await {
                Ok(record) => {
                    json!({"type": "workspace_terminal", "session_id": session_id, "terminal_id": record.session_id, "remote": true})
                }
                Err(message) => json!({"type": "error", "message": message}),
            }
        }
        _ => {
            let terminal = request["terminal_id"].as_str().unwrap_or("");
            if !running.iter().any(|r| r.session_id == terminal) {
                return Some(
                    json!({"type": "error", "message": "That terminal is not open in this chat."}),
                );
            }
            // The client stops first, then its tmux session on the host, which would otherwise
            // keep the shell running.
            if noyce_pty::stop_session(terminal).await.is_err() {
                return Some(
                    json!({"type": "error", "message": "The terminal could not be closed. Close it again, or type exit in it."}),
                );
            }
            let _ = run_raw(
                &target,
                crate::ssh_remote::KILL_SCRIPT,
                &[&terminal_tmux(terminal)],
                None,
                Duration::from_secs(15),
            )
            .await;
            json!({"type": "close_workspace_terminal_ack", "session_id": session_id, "terminal_id": terminal})
        }
    })
}

// ---------------------------------------------------------------------------------------
// Attached files.
// ---------------------------------------------------------------------------------------

/// `$1` chat id, `$2` file name; stdin is the file. Prints where it was saved.
/// `$1` chat, `$2` file name; a name already there gets a number in front, so files with one
/// name are all kept. Prints the path on the host.
const ATTACH_SCRIPT: &str = r#"d=$HOME/.noyce/attachments/$1
mkdir -p "$d" && chmod 700 "$d" || exit 94
f=$2; n=2
while [ -e "$d/$f" ]; do f=$n-$2; n=$((n+1)); done
cat > "$d/$f" || { rm -f "$d/$f"; exit 95; }
printf '%s' "$d/$f""#;

/// Most files and bytes one remote start takes.
const MAX_ATTACHMENTS: usize = 10;
const MAX_ATTACHMENT_TOTAL: usize = 50 * 1024 * 1024;

/// Copies attached files to the host, into `~/.noyce/attachments/<chat>/`, and returns
/// their paths there for the first message.
pub(crate) async fn upload_attachments(
    target: &SshTarget,
    session_id: &str,
    attachments: &[Value],
) -> Result<Vec<String>, String> {
    if attachments.len() > MAX_ATTACHMENTS {
        return Err(format!(
            "Attach at most {MAX_ATTACHMENTS} files to one message."
        ));
    }
    let mut files = Vec::new();
    let mut total = 0;
    for item in attachments {
        let name = item.get("filename").and_then(Value::as_str).unwrap_or("");
        let data = item
            .get("data_base64")
            .and_then(Value::as_str)
            .unwrap_or("");
        let (name, bytes) = crate::attachments::decode_named(name, data)?;
        total += bytes.len();
        if total > MAX_ATTACHMENT_TOTAL {
            return Err(
                "The attached files are over 50 MiB together. Attach fewer or smaller files."
                    .to_owned(),
            );
        }
        files.push((name, bytes));
    }
    let mut paths = Vec::new();
    for (name, bytes) in files {
        match copy_attachment(target, session_id, &name, bytes).await {
            Ok((path, made)) => {
                paths.push(path);
                paths.extend(made);
            }
            Err(message) => {
                // The files this call copied go too; earlier ones of the chat stay.
                if !paths.is_empty() {
                    let copied: Vec<&str> = paths.iter().map(String::as_str).collect();
                    let script = r#"rm -f -- "$@""#;
                    let _ = run_raw(target, script, &copied, None, Duration::from_secs(30)).await;
                }
                return Err(message);
            }
        }
    }
    Ok(paths)
}

/// Copies a file, and beside it what the agent needs of it. Returns its path and theirs.
async fn copy_attachment(
    target: &SshTarget,
    session_id: &str,
    name: &str,
    bytes: Vec<u8>,
) -> Result<(String, Vec<String>), String> {
    if crate::media::reads(name) {
        let path = copy_file(target, session_id, name, bytes.clone()).await?;
        let text = crate::media::attach_on_host(target, &path, bytes).await;
        return Ok((path, text.into_iter().collect()));
    }
    let here = crate::documents::keep(bytes.clone(), name).await;
    let path = copy_file(target, session_id, name, bytes).await?;
    let saved = path.rsplit('/').next().unwrap_or(name);
    let mut paths = Vec::new();
    if let Some(file) = here {
        for (end, bytes) in crate::documents::made(file.path(), saved).await {
            // Without it the agent still has the file.
            let copied = copy_file(target, session_id, &format!("{saved}{end}"), bytes).await;
            paths.extend(copied);
        }
    }
    Ok((path, paths))
}

// Its chat may have been deleted with its folder meanwhile.
const PUT_SCRIPT: &str = r#"[ -d "${1%/*}" ] && cat > "$1.part" && mv -f -- "$1.part" "$1""#;
/// The name of the subtitles beside a video, then what is in them.
const SUBTITLES_SCRIPT: &str = r#"for f in "$1.srt" "$1.vtt" "$1".*.srt "$1".*.vtt; do
if [ -f "$f" ] && [ ! -L "$f" ]; then printf '%s\n' "${f##*/}"; head -c 4194304 -- "$f"; exit 0; fi
done"#;

/// Writes a file at `path` on the host. Who reads it there gets the old one or the new one.
pub(crate) async fn put_file(target: &SshTarget, path: &str, bytes: Vec<u8>) -> bool {
    let patience = Duration::from_secs(120);
    let ran = run_raw(target, PUT_SCRIPT, &[path], Some(bytes), patience).await;
    ran.is_ok_and(|it| it.code == 0)
}

/// The subtitles beside a video on the host (`clip.srt` or `clip.en.vtt` for `clip.mp4`): name
/// and text.
pub(crate) async fn subtitles(target: &SshTarget, path: &str) -> Option<(String, String)> {
    let (stem, _) = path.rsplit_once('.')?;
    let patience = Duration::from_secs(30);
    let ran = run_raw(target, SUBTITLES_SCRIPT, &[stem], None, patience).await;
    let said = ran.ok().filter(|it| it.code == 0)?.stdout;
    let said = String::from_utf8_lossy(&said);
    let (name, text) = said.split_once('\n')?;
    Some((name.to_owned(), text.to_owned()))
}

async fn copy_file(
    target: &SshTarget,
    session_id: &str,
    name: &str,
    bytes: Vec<u8>,
) -> Result<String, String> {
    let ran = run_raw(
        target,
        ATTACH_SCRIPT,
        &[session_id, name],
        Some(bytes),
        Duration::from_secs(120),
    )
    .await
    .map_err(|error| reply_text(&error))?;
    if ran.code != 0 {
        return Err(format!(
            "{name} could not be copied to {}: {}",
            crate::ssh::label(target),
            ran.stderr.trim()
        ));
    }
    Ok(String::from_utf8_lossy(&ran.stdout).trim().to_owned())
}

/// `upload_attachment` for a remote chat: the file is copied to its host and the reply names
/// the path there, so the agent can read it. `None` for a chat on this computer.
pub(crate) async fn attachment_command(db: &Db, request: &Value) -> Option<Value> {
    let id = request.get("session_id").and_then(Value::as_str)?;
    let runner = match HostRunner::remote_for(db, id).await? {
        Ok(runner) => runner,
        Err(reply) => return Some(reply),
    };
    let request_id = request
        .get("request_id")
        .and_then(Value::as_str)
        .unwrap_or("");
    let fail =
        |message: String| json!({"type": "error", "message": message, "request_id": request_id});
    let name = request
        .get("filename")
        .and_then(Value::as_str)
        .unwrap_or("");
    let data = request
        .get("data_base64")
        .and_then(Value::as_str)
        .unwrap_or("");
    let (name, bytes) = match crate::attachments::decode_named(name, data) {
        Ok(decoded) => decoded,
        Err(message) => return Some(fail(message)),
    };
    let size = bytes.len();
    Some(
        match copy_attachment(&runner.target, id, &name, bytes).await {
            Ok((path, made)) => {
                let mut reply = json!({
                "type": "attachment_ack",
                "session_id": id,
                "request_id": request_id,
                "filename": name,
                "mime_type": request.get("mime_type").cloned().unwrap_or(json!("application/octet-stream")),
                "size": size,
                "workspace_path": path,
                });
                crate::documents::name_made(&mut reply, &made);
                reply
            }
            Err(message) => fail(message),
        },
    )
}

fn reply_text(error: &RunError) -> String {
    error.reply()["message"]
        .as_str()
        .unwrap_or("The connection failed.")
        .to_owned()
}

/// The first message with the attached files listed, as a local chat words it.
pub(crate) fn with_attachments(prompt: Option<&str>, paths: &[String]) -> Option<String> {
    if paths.is_empty() {
        return prompt.map(str::to_owned);
    }
    let list = paths
        .iter()
        .map(|p| format!("- {p}"))
        .collect::<Vec<_>>()
        .join("\n");
    Some(format!(
        "{}\n\nAttached files:\n{list}",
        prompt.unwrap_or("Take a look at the attached files.")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    fn local_sh(line: &str, stdin: &[u8]) -> std::process::Output {
        use std::io::Write as _;
        let mut child = std::process::Command::new("sh")
            .arg("-c")
            .arg(line)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("sh");
        child
            .stdin
            .take()
            .expect("stdin")
            .write_all(stdin)
            .expect("write");
        child.wait_with_output().expect("wait")
    }

    #[cfg(unix)]
    fn script(script: &str, args: &[&str], stdin: &[u8]) -> std::process::Output {
        local_sh(&crate::ssh_remote::remote_sh(script, args), stdin)
    }

    #[cfg(unix)]
    #[test]
    fn run_script_passes_each_argument_as_one_word() {
        let dir = tempfile::tempdir().expect("dir");
        let folder = dir.path().join("my folder's");
        std::fs::create_dir(&folder).expect("folder");
        let out = script(
            RUN_SCRIPT,
            &[
                &folder.to_string_lossy(),
                "printf",
                "%s|",
                "a b",
                "it's",
                "$HOME",
                "-n",
            ],
            b"",
        );
        assert_eq!(String::from_utf8_lossy(&out.stdout), "a b|it's|$HOME|-n|");
        let gone = script(RUN_SCRIPT, &["/no/such/folder", "true"], b"");
        assert_eq!(gone.status.code(), Some(97));
        // stdin reaches the program (how `git apply` gets a patch).
        let out = script(RUN_SCRIPT, &[&folder.to_string_lossy(), "cat"], b"patch\n");
        assert_eq!(String::from_utf8_lossy(&out.stdout), "patch\n");
    }

    #[cfg(unix)]
    fn git(dir: &std::path::Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .args([
                "-c",
                "user.name=T",
                "-c",
                "user.email=t@t",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .current_dir(dir)
            .output()
            .expect("git");
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    #[cfg(unix)]
    #[test]
    fn worktree_scripts_remove_only_noyce_checkouts_and_snapshot_without_the_index() {
        let dir = tempfile::tempdir().expect("dir");
        let repo = dir.path().join("repo");
        std::fs::create_dir(&repo).expect("repo");
        git(&repo, &["init", "-q", "-b", "main"]);
        std::fs::write(repo.join("a.txt"), "one\n").expect("w");
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-qm", "init"]);
        let wt = dir.path().join(".noyce/worktrees/checkouts/ssh-1/repo");
        git(
            &repo,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "noyce/ssh-1",
                &wt.to_string_lossy(),
            ],
        );
        let (repo_s, wt_s) = (repo.to_string_lossy(), wt.to_string_lossy());

        // Uncommitted work becomes a tree; the real index is left as it was.
        std::fs::write(wt.join("b.txt"), "new\n").expect("w");
        let out = script(WORKING_TREE_SCRIPT, &[&wt_s], b"");
        let tree = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        assert_eq!(tree.len(), 40, "{out:?}");
        assert!(git(&wt, &["ls-tree", "--name-only", &tree]).contains("b.txt"));
        assert_eq!(git(&wt, &["status", "--porcelain"]), "?? b.txt");

        // The worktree of another system in the same repository: its folder is not found here.
        let theirs = dir.path().join("theirs");
        let theirs_s = theirs.to_string_lossy();
        git(&repo, &["worktree", "add", "-q", "-b", "theirs", &theirs_s]);
        let entry = repo.join(".git/worktrees/theirs");
        std::fs::write(entry.join("gitdir"), "D:/theirs/.git\n").expect("their path");

        // A folder outside the Noyce checkouts is never removed.
        let outside = script(
            REMOVE_WORKTREE_SCRIPT,
            &[&repo_s, &repo_s, "-D", "main"],
            b"",
        );
        assert_eq!(outside.status.code(), Some(95));
        assert!(repo.join("a.txt").exists());
        let out = script(
            REMOVE_WORKTREE_SCRIPT,
            &[&repo_s, &wt_s, "-D", "noyce/ssh-1"],
            b"",
        );
        assert_eq!(out.status.code(), Some(0), "{out:?}");
        assert!(!wt.exists());
        assert!(entry.exists(), "only this one is forgotten");
        assert!(!git(&repo, &["branch", "--list"]).contains("noyce/ssh-1"));
        assert!(git(&repo, &["branch", "--list"]).contains("main"));
    }

    #[cfg(unix)]
    #[test]
    fn task_file_is_written_and_kept_out_of_git_status() {
        let dir = tempfile::tempdir().expect("dir");
        git(dir.path(), &["init", "-q"]);
        let root = dir.path().to_string_lossy();
        for _ in 0..2 {
            let out = script(
                WRITE_TASK_SCRIPT,
                &[&root, ".noyce/worker/TASK.md"],
                b"do it\n",
            );
            assert_eq!(out.status.code(), Some(0), "{out:?}");
        }
        assert_eq!(
            std::fs::read_to_string(dir.path().join(".noyce/worker/TASK.md")).expect("task"),
            "do it\n"
        );
        let exclude = std::fs::read_to_string(dir.path().join(".git/info/exclude")).expect("ex");
        assert_eq!(exclude.lines().filter(|l| *l == ".noyce/").count(), 1);
        assert_eq!(git(dir.path(), &["status", "--porcelain"]), "");
    }

    #[cfg(unix)]
    #[test]
    fn attachments_with_one_name_are_all_kept() {
        let dir = tempfile::tempdir().expect("dir");
        let line = |stdin: &[u8]| {
            let call = crate::ssh_remote::remote_sh(ATTACH_SCRIPT, &["ssh-1", "notes.txt"]);
            local_sh(&format!("HOME='{}'; {call}", dir.path().display()), stdin)
        };
        let first = String::from_utf8_lossy(&line(b"one").stdout).into_owned();
        let second = String::from_utf8_lossy(&line(b"two").stdout).into_owned();
        assert!(
            first.ends_with("/.noyce/attachments/ssh-1/notes.txt"),
            "{first}"
        );
        assert!(
            second.ends_with("/.noyce/attachments/ssh-1/2-notes.txt"),
            "{second}"
        );
        assert_eq!(std::fs::read_to_string(&first).expect("first"), "one");
        assert_eq!(std::fs::read_to_string(&second).expect("second"), "two");
    }

    #[cfg(unix)]
    #[test]
    fn what_was_read_in_a_video_replaces_the_first_text_and_subtitles_are_found() {
        let dir = tempfile::tempdir().expect("dir");
        let at = |name: &str| dir.path().join(name).to_string_lossy().into_owned();
        for text in ["wait", "all of it"] {
            let out = script(PUT_SCRIPT, &[&at("it's.mp4.noyce.md")], text.as_bytes());
            assert!(out.status.success(), "{out:?}");
        }
        let text = std::fs::read_to_string(at("it's.mp4.noyce.md")).expect("text");
        assert_eq!(text, "all of it");
        let gone = script(PUT_SCRIPT, &[&at("gone/a.md")], b"x");
        assert!(!gone.status.success());

        let found = |stem: &str| script(SUBTITLES_SCRIPT, &[&at(stem)], b"").stdout;
        assert!(found("clip").is_empty());
        std::fs::write(at("clip.en.vtt"), "WEBVTT\n").expect("vtt");
        assert_eq!(found("clip"), b"clip.en.vtt\nWEBVTT\n");
        std::os::unix::fs::symlink(at("it's.mp4.noyce.md"), at("clip.srt")).expect("link");
        assert_eq!(found("clip"), b"clip.en.vtt\nWEBVTT\n");
    }

    #[cfg(unix)]
    #[test]
    fn files_scripts_list_read_save_and_stay_inside_the_folder() {
        let dir = tempfile::tempdir().expect("dir");
        let root = dir.path().join("proj");
        std::fs::create_dir_all(root.join("src")).expect("src");
        std::fs::create_dir_all(root.join(".git")).expect("git");
        std::fs::write(root.join("src/it's main.rs"), "fn main() {}\n").expect("w");
        std::fs::write(root.join("README.md"), "hi\n").expect("w");
        std::fs::write(dir.path().join("secret.txt"), "no").expect("w");
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.path().join("secret.txt"), root.join("leak.txt"))
            .expect("link");
        let r = root.to_string_lossy().into_owned();

        let out = script(&list_script(false), &[&r, ""], b"");
        let (entries, more) = parse_listing(&String::from_utf8_lossy(&out.stdout), "", false);
        assert!(!more);
        let names: Vec<&str> = entries
            .iter()
            .map(|e| e["name"].as_str().unwrap_or(""))
            .collect();
        assert_eq!(
            names,
            ["src", "README.md"],
            "folders first, no .git, no links"
        );
        let out = script(&list_script(true), &[&r, ""], b"");
        let (entries, _) = parse_listing(&String::from_utf8_lossy(&out.stdout), "", true);
        let paths: Vec<&str> = entries
            .iter()
            .map(|e| e["path"].as_str().unwrap_or(""))
            .collect();
        assert_eq!(paths, ["README.md", "src/it's main.rs"]);
        let out = script(&list_script(false), &[&r, "src"], b"");
        let (entries, _) = parse_listing(&String::from_utf8_lossy(&out.stdout), "src", false);
        assert_eq!(entries[0]["path"], "src/it's main.rs");
        assert_eq!(entries[0]["size"], 13);

        let read = format!("{CONFINE}{READ_SCRIPT}");
        let out = script(&read, &[&r, "src/it's main.rs"], b"");
        let (size, bytes) = split_read(&out.stdout).expect("read");
        assert_eq!((size, bytes), (13, &b"fn main() {}\n"[..]));
        assert_eq!(
            script(&read, &[&r, "leak.txt"], b"").status.code(),
            Some(93)
        );
        assert_eq!(
            script(&read, &[&r, "nope.txt"], b"").status.code(),
            Some(96)
        );
        assert_eq!(script(&read, &[&r, "src"], b"").status.code(), Some(94));
        assert_eq!(
            script(&read, &[&r, "../secret.txt"], b"").status.code(),
            Some(95)
        );

        let save = format!("{CONFINE}{SAVE_SCRIPT}");
        let old = revision(b"hi\n");
        let out = script(&save, &[&r, "README.md", &old], b"new text\n");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(
            std::fs::read_to_string(root.join("README.md")).expect("r"),
            "new text\n"
        );
        // A second save with the stale revision is refused and changes nothing.
        let out = script(&save, &[&r, "README.md", &old], b"lost\n");
        assert_eq!(out.status.code(), Some(92));
        assert_eq!(
            std::fs::read_to_string(root.join("README.md")).expect("r"),
            "new text\n"
        );
        assert_eq!(
            script(&save, &[&r, "leak.txt", ""], b"x").status.code(),
            Some(93)
        );
        assert_eq!(
            std::fs::read_to_string(dir.path().join("secret.txt")).expect("r"),
            "no"
        );
        let leftovers = std::fs::read_dir(&root)
            .expect("dir")
            .filter(|e| {
                e.as_ref()
                    .is_ok_and(|e| e.file_name().to_string_lossy().starts_with(".noyce-save"))
            })
            .count();
        assert_eq!(leftovers, 0);

        let found = format!("{CONFINE}{FIND_SCRIPT}");
        let out = script(&found, &[&r, "it's main.rs"], b"");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout).trim(),
            "./src/it's main.rs"
        );
    }

    /// A long log on a host is shown and searched just as one on this computer.
    #[test]
    #[cfg(unix)]
    fn a_long_text_comes_in_the_same_pieces_as_here() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().to_string_lossy().into_owned();
        let line = |it: u32| {
            format!(
                "{it} {}",
                if it.is_multiple_of(9) {
                    "Fault: x"
                } else {
                    "fine"
                }
            )
        };
        let text: Vec<String> = (1..=2500).map(line).collect();
        let script = format!("{CONFINE}{WINDOW_SCRIPT}");
        for end in ["\n", ""] {
            let text = text.join("\n") + end;
            std::fs::write(dir.path().join("-a.log"), &text).unwrap();
            for (from, find) in [
                (1, ""),
                (1001, ""),
                (2400, ""),
                (9999, ""),
                (1, "fault: X"),
                (1900, "fault"),
                (1, "nothing"),
            ] {
                let ask = crate::documents::text::Ask {
                    from,
                    find: find.to_owned(),
                };
                let ran = std::process::Command::new("sh")
                    .args([
                        "-c",
                        &script,
                        "sh",
                        &folder,
                        "-a.log",
                        &from.to_string(),
                        find,
                    ])
                    .output()
                    .unwrap();
                assert!(ran.status.success(), "{ran:?}");
                let here = crate::documents::text::window(text.as_bytes(), &ask).unwrap();
                let there = window_of(&ran.stdout, &ask);
                assert_eq!(there["lines"], json!(here.lines), "{from} {find}");
                assert_eq!(there["next"], json!(here.next), "{from} {find}");
            }
        }
    }

    /// Files of a chat on a real host, the way the app sends and opens them: `NOYCE_LIVE_SSH`
    /// (default `oracle-vm`) through the `ssh` in PATH. Run by hand (`--ignored`); needs `ffmpeg`.
    #[cfg(unix)]
    #[tokio::test]
    #[ignore = "needs a real SSH host"]
    async fn live_files_on_a_host() {
        let chat = format!("noyce-live-{}", std::process::id());
        let target = SshTarget {
            id: "live".into(),
            host: std::env::var("NOYCE_LIVE_SSH").unwrap_or_else(|_| "oracle-vm".into()),
            user: None,
            port: None,
            cwd: "~".into(),
            name: None,
        };
        let runner = HostRunner {
            session_id: chat.clone(),
            ..HostRunner::on(&target)
        };
        let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
        let fixture = |name: &str| std::fs::read(fixtures.join(name)).unwrap();
        let ask = |path: &str, more: Value| {
            let mut request = json!({"path": path});
            request
                .as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            request
        };

        let (path, made) = copy_attachment(
            &target,
            &chat,
            "brief.docx",
            fixture("documents/brief.docx"),
        )
        .await
        .unwrap();
        println!("{path} {made:?}");
        let folder = path.rsplit_once('/').unwrap().0.to_owned();
        assert_eq!(made, [format!("{path}{}", crate::documents::TEXT_SUFFIX)]);
        let read = document(&runner, &chat, &ask(&path, json!({})))
            .await
            .unwrap();
        assert!(!read["document"]["parts"].as_array().unwrap().is_empty());

        // An agent there cannot open a drawing: it gets a picture of it and its words.
        let (_, made) = copy_attachment(&target, &chat, "logo.svg", fixture("files/logo.svg"))
            .await
            .unwrap();
        assert_eq!(made.len(), 2, "{made:?}");

        let log: String = (1..=2500).fold(String::new(), |all, it| all + &format!("line {it}\n"));
        let (path, _) = copy_attachment(&target, &chat, "long.log", log.into_bytes())
            .await
            .unwrap();
        let window = document(
            &runner,
            &chat,
            &ask(&path, json!({"text": true, "from": 1001})),
        )
        .await
        .unwrap();
        assert_eq!(window["window"]["lines"][0], json!([1001, "line 1001"]));
        assert_eq!(window["window"]["total"], 2500);
        let found = document(
            &runner,
            &chat,
            &ask(&path, json!({"text": true, "find": "LINE 2499"})),
        )
        .await
        .unwrap();
        assert_eq!(found["window"]["lines"], json!([[2499, "line 2499"]]));

        let clip = tempfile::tempdir().unwrap();
        let clip = clip.path().join("clip.mp4");
        let ran = std::process::Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc=d=2:s=160x120:r=10",
            ])
            .arg(&clip)
            .status();
        assert!(ran.unwrap().success());
        let (path, made) =
            copy_attachment(&target, &chat, "clip.mp4", std::fs::read(&clip).unwrap())
                .await
                .unwrap();
        let mut text = String::new();
        for _ in 0..60 {
            let ran = run_raw(&target, r#"cat -- "$1""#, &[&made[0]], None, TIMEOUT).await;
            text = String::from_utf8(ran.map_err(|it| reply_text(&it)).unwrap().stdout).unwrap();
            if !text.contains("still reading") {
                break;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        println!("{text}");
        assert!(text.contains(&format!("{path}.sheet-1.jpg")), "{text}");
        let list = run_raw(&target, r#"ls -- "$1""#, &[&folder], None, TIMEOUT).await;
        println!(
            "{}",
            String::from_utf8_lossy(&list.map_err(|it| reply_text(&it)).unwrap().stdout)
        );
        let frame = media(&runner, &chat, &ask(&path, json!({"frame": 1000})))
            .await
            .unwrap();
        assert!(
            frame["picture"]
                .as_str()
                .unwrap()
                .starts_with("data:image/")
        );

        assert!(folder.ends_with(&format!("/attachments/{chat}")));
        let gone = run_raw(&target, r#"rm -r -- "$1""#, &[&folder], None, TIMEOUT).await;
        assert_eq!(gone.map_err(|it| reply_text(&it)).unwrap().code, 0);
    }

    #[test]
    fn listing_parser_skips_odd_lines_and_flags_more() {
        let (entries, more) = parse_listing("f 3 a.txt\nnonsense\nd sub\nf x bad\n", "", false);
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0]["kind"], "dir");
        assert!(!more);
        let many = "f 1 x\n".repeat(2001);
        assert!(parse_listing(&many, "", false).1);
    }

    #[test]
    fn terminal_tmux_names_are_short_and_distinct() {
        let base = format!("workspace-terminal-{}", "ab".repeat(32));
        assert_eq!(terminal_tmux(&base), "noyce-term-abababababababab");
        assert_eq!(
            terminal_tmux(&format!("{base}-2")),
            "noyce-term-abababababababab-2"
        );
        assert!(crate::ssh_remote::session_of_tmux(&terminal_tmux(&base)).is_none());
    }

    #[test]
    fn attachments_are_listed_in_the_first_message() {
        assert_eq!(with_attachments(Some("hi"), &[]), Some("hi".to_owned()));
        assert_eq!(
            with_attachments(None, &["/h/.noyce/attachments/s/a.png".to_owned()]),
            Some("Take a look at the attached files.\n\nAttached files:\n- /h/.noyce/attachments/s/a.png".to_owned())
        );
    }

    #[test]
    fn mux_options_share_one_connection_per_host() {
        let args = crate::ssh_remote::mux_options(std::path::Path::new("/h/.noyce/ssh-mux"));
        assert_eq!(
            args,
            [
                "-o",
                "ControlMaster=auto",
                "-o",
                "ControlPath=/h/.noyce/ssh-mux/%C",
                "-o",
                "ControlPersist=60"
            ]
        );
    }
}

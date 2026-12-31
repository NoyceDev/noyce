//! Git worktree per session: create, merge, discard and open a pull request (roadmap F1, ADR 0051).
//!
//! A worktree session runs its agent in a separate checkout under the Noyce data folder
//! (`<home>/worktrees`, never the system temp folder), on its own branch. Everything here runs
//! `git` (and optionally `gh`) with fixed arguments and paths taken from Noyce's own records,
//! never from request text. Nothing forces, rebases or switches the user's branch: a merge
//! happens only when the user asks for it, only into the branch the worktree was cut from, and
//! only when that branch is already checked out and clean in the original repository.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;
use thiserror::Error;

const GIT_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_BRANCH_CHARS: usize = 120;
static CHECKOUT_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
static CREATE_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// A refusal or failure, worded for the person using the app.
#[derive(Debug, Error)]
pub(crate) enum WorktreeError {
    #[error("That folder is not inside a git repository, so it cannot be isolated in a worktree.")]
    NotGit,
    #[error("This repository has no commits yet. Make a first commit before isolating a session.")]
    NoCommits,
    #[error("Check out a branch first: HEAD is detached, so there is nothing to merge back into.")]
    DetachedHead,
    #[error("\"{0}\" is not a valid branch name.")]
    InvalidBranch(String),
    #[error("The branch \"{0}\" already exists. Pick another branch name.")]
    BranchExists(String),
    #[error("A worktree for \"{0}\" already exists.")]
    AlreadyExists(String),
    #[error("git is not installed or not on PATH.")]
    GitMissing,
    #[error("The folder {0} is not there any more. It may have been moved, renamed or deleted.")]
    FolderMissing(String),
    #[error("git: {0}")]
    Git(String),
    #[error("git did not answer: {0}. This computer may be very busy. Try again.")]
    NoAnswer(String),
    #[error("This session has no worktree.")]
    NotFound,
    #[error("Stop this session first: its agent is still using the worktree.")]
    InUse,
    #[error("Check out \"{base}\" in {repo} first. Noyce never switches your branch for you.")]
    BaseNotCheckedOut { base: String, repo: String },
    #[error(
        "{repo} has uncommitted changes to tracked files. Commit or stash them, then try again."
    )]
    DirtyRepo { repo: String },
    #[error(
        "Merging into {base} stopped on conflicts in {files}. {repo} is now in the middle of the merge: resolve those files, then press Continue, or Abort to put {base} back as it was. The worktree is untouched."
    )]
    Conflicts {
        base: String,
        repo: String,
        files: String,
    },
    #[error(
        "The {hook} hook stopped the commit, so nothing was committed. Fix what it reports, then commit again."
    )]
    HookFailed { hook: String, output: String },
    #[error(
        "GitHub CLI (gh) is not installed or not signed in. Install it and run `gh auth login`, or push the branch yourself."
    )]
    GhUnavailable,
    #[error("This repository has no \"origin\" remote to push to.")]
    NoRemote,
    #[error("Could not open the pull request: {0}")]
    PullRequest(String),
    #[error("Worktree files could not be read or written: {0}")]
    Io(String),
    #[error("{0}")]
    LowDiskSpace(String),
    /// Nothing was removed: why this worktree stays.
    #[error("{0}")]
    Kept(String),
    /// The place the repository lives (an SSH target, a WSL distro) could not run the command:
    /// why, and the fix.
    #[error("{0}")]
    Remote(String),
}

impl WorktreeError {
    pub(crate) fn status(&self) -> axum::http::StatusCode {
        use axum::http::StatusCode;
        match self {
            Self::NotFound => StatusCode::NOT_FOUND,
            Self::InUse
            | Self::BaseNotCheckedOut { .. }
            | Self::DirtyRepo { .. }
            | Self::Conflicts { .. }
            | Self::BranchExists(_)
            | Self::Kept(_)
            | Self::AlreadyExists(_) => StatusCode::CONFLICT,
            Self::NotGit
            | Self::FolderMissing(_)
            | Self::NoCommits
            | Self::DetachedHead
            | Self::InvalidBranch(_)
            | Self::GhUnavailable
            | Self::HookFailed { .. }
            | Self::NoRemote => StatusCode::UNPROCESSABLE_ENTITY,
            Self::GitMissing
            | Self::Git(_)
            | Self::NoAnswer(_)
            | Self::PullRequest(_)
            | Self::Io(_)
            | Self::Remote(_) => StatusCode::INTERNAL_SERVER_ERROR,
            Self::LowDiskSpace(_) => StatusCode::INSUFFICIENT_STORAGE,
        }
    }
}

/// What Noyce remembers about one worktree session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct WorktreeRecord {
    pub(crate) session_id: String,
    /// Top level of the original repository.
    pub(crate) repo: String,
    /// Top level of the worktree checkout.
    pub(crate) path: String,
    /// Folder the agent starts in (the worktree top level, or the same subfolder as requested).
    pub(crate) cwd: String,
    pub(crate) branch: String,
    /// Branch the worktree was cut from, and the only merge target.
    pub(crate) base_branch: String,
    /// Commit the worktree was cut from; the review diff is taken against it.
    pub(crate) base_commit: String,
    pub(crate) created_at: String,
    #[serde(default)]
    pub(crate) owner_kind: Option<String>,
    #[serde(default)]
    pub(crate) archived: bool,
}

/// Live status of a managed worktree, including outside-app changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct WorktreeStatus {
    pub(crate) session_id: String,
    pub(crate) exists: bool,
    pub(crate) branch: String,
    pub(crate) expected_branch: String,
    pub(crate) base_branch: String,
    pub(crate) base_commit: String,
    pub(crate) dirty: bool,
    pub(crate) ahead: u64,
    pub(crate) archived: bool,
    pub(crate) branch_changed: bool,
}

/// Where managed worktrees and their records live.
pub(crate) fn managed_root() -> PathBuf {
    noyce_platform::worktrees_root()
}

fn record_path(root: &Path, session_id: &str) -> PathBuf {
    root.join("records").join(format!("{session_id}.json"))
}

fn valid_session_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
        && !id.starts_with('.')
}

fn save_record(root: &Path, record: &WorktreeRecord) -> Result<(), WorktreeError> {
    let path = record_path(root, &record.session_id);
    let bytes = serde_json::to_vec_pretty(record).map_err(|e| WorktreeError::Io(e.to_string()))?;
    std::fs::create_dir_all(path.parent().unwrap_or(root))
        .and_then(|()| std::fs::write(&path, bytes))
        .map_err(|e| WorktreeError::Io(e.to_string()))
}

pub(crate) fn load_record(root: &Path, session_id: &str) -> Option<WorktreeRecord> {
    if !valid_session_id(session_id) {
        return None;
    }
    serde_json::from_slice(&std::fs::read(record_path(root, session_id)).ok()?).ok()
}

async fn remove_record(root: &Path, session_id: &str) -> Result<(), WorktreeError> {
    if valid_session_id(session_id) {
        let path = record_path(root, session_id);
        settle_ports(root, session_id, false).await?;
        if let Err(error) = std::fs::remove_file(path)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            return Err(WorktreeError::Io(format!(
                "Could not remove the worktree record: {error}. Check Noyce's data folder permissions and use Recover."
            )));
        }
    }
    Ok(())
}

async fn settle_ports(root: &Path, lane: &str, allocate: bool) -> Result<(), WorktreeError> {
    let root = root.to_owned();
    let lane = lane.to_owned();
    let result = tokio::task::spawn_blocking(move || {
        let mut ports = noyce_store::WorktreePorts::open(&root)?;
        if allocate {
            ports.allocate(&lane).map(|_| ())
        } else {
            ports.release(&lane)
        }
    })
    .await;
    match result {
        Ok(Ok(())) => Ok(()),
        Ok(Err(error @ noyce_store::Error::WorktreePortsExhausted)) => Err(WorktreeError::Io(error.to_string())),
        _ => Err(WorktreeError::Io("Could not update development ports because the local reservation database is unavailable. Check that Noyce can write to its data folder, then retry.".into())),
    }
}

/// All stored records by session id.
pub(crate) fn record_index(root: &Path) -> HashMap<String, WorktreeRecord> {
    let Ok(entries) = std::fs::read_dir(root.join("records")) else {
        return HashMap::new();
    };
    entries
        .filter_map(Result::ok)
        .filter_map(|entry| std::fs::read(entry.path()).ok())
        .filter_map(|bytes| serde_json::from_slice::<WorktreeRecord>(&bytes).ok())
        .map(|record| (record.session_id.clone(), record))
        .collect()
}

fn same_or_inside(path: &Path, parent: &Path) -> bool {
    let path = noyce_platform::executables::physical_workspace_path(path);
    let path = path.canonicalize().unwrap_or(path);
    let parent = parent
        .canonicalize()
        .unwrap_or_else(|_| parent.to_path_buf());
    path.starts_with(parent)
}

/// True when any live hosted agent is running inside this worktree.
pub(crate) fn in_use(record: &WorktreeRecord) -> bool {
    if let Some(busy) = crate::ssh_host::scoped_busy() {
        return busy;
    }
    used_now(Path::new(&record.path))
}

/// True when any live hosted agent is running inside `folder` on this computer.
pub(crate) fn used_now(folder: &Path) -> bool {
    noyce_pty::list_active_sessions()
        .iter()
        .any(|session| same_or_inside(Path::new(&session.repo_path), folder))
}

/// Like [`in_use`], and also true when the running agents cannot be listed: for deleting work.
pub(crate) fn may_be_in_use(record: &WorktreeRecord) -> bool {
    match noyce_pty::try_list_active_sessions() {
        Ok(sessions) => sessions
            .iter()
            .any(|it| same_or_inside(Path::new(&it.repo_path), Path::new(&record.path))),
        // No sessions folder yet: no agent has run on this computer.
        Err(noyce_pty::Error::Io(error)) => error.kind() != std::io::ErrorKind::NotFound,
        Err(_) => true,
    }
}

/// The commit a workspace's review diff should be taken against, when it is a managed worktree.
pub(crate) fn diff_base(root: &Path, workspace: &Path) -> Option<String> {
    record_index(root)
        .into_values()
        .find(|record| same_or_inside(workspace, Path::new(&record.path)))
        .map(|record| record.base_commit)
        .filter(|sha| !sha.is_empty() && sha.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

pub(crate) struct Output {
    pub(crate) ok: bool,
    /// `None` when something ended the program before it could answer.
    code: Option<i32>,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
}

pub(crate) async fn run(program: &str, dir: &Path, args: &[&str]) -> Result<Output, WorktreeError> {
    run_env(program, dir, args, &[]).await
}

fn is_gh(program: &str) -> bool {
    std::path::Path::new(program)
        .file_stem()
        .is_some_and(|stem| stem.eq_ignore_ascii_case("gh"))
}

impl WorktreeError {
    /// A command that could not start: the system gives one answer for a missing program and a
    /// missing folder to run it in.
    pub(crate) fn not_found(dir: &Path) -> Self {
        if dir.is_dir() {
            Self::GitMissing
        } else {
            Self::FolderMissing(dir.display().to_string())
        }
    }
}

/// Like [`run`], with extra environment variables for this one command.
pub(crate) async fn run_env(
    program: &str,
    dir: &Path,
    args: &[&str],
    envs: &[(&str, &str)],
) -> Result<Output, WorktreeError> {
    // A chat on an SSH target: git runs on that host, gh here against its repository.
    if let Some(ran) = crate::ssh_host::scoped_run(program, dir, args, None, envs).await {
        let ran = ran.map_err(WorktreeError::Remote)?;
        return Ok(Output {
            ok: ran.code == 0,
            code: Some(ran.code),
            stdout: String::from_utf8_lossy(&ran.stdout).trim().to_owned(),
            stderr: ran.stderr.trim().to_owned(),
        });
    }
    let native =
        noyce_platform::executables::workspace_command(program, dir, args).map_err(|error| {
            // A stopped or missing WSL distro: its message already says what to do.
            if error.kind() == std::io::ErrorKind::NotConnected {
                WorktreeError::Remote(error.to_string())
            } else {
                WorktreeError::Io(error.to_string())
            }
        })?;
    let mut command = tokio::process::Command::from(native);
    // Signed in to GitHub in Noyce: `gh` works as that account. A GH_TOKEN the caller or the
    // environment already chose wins.
    if is_gh(program)
        && !envs.iter().any(|(key, _)| *key == "GH_TOKEN")
        && std::env::var_os("GH_TOKEN").is_none()
        && std::env::var_os("GITHUB_TOKEN").is_none()
        && let Some(token) = crate::connections::github_token_for_gh()
    {
        command.env("GH_TOKEN", token);
    }
    command
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_MERGE_AUTOEDIT", "no")
        .env("LC_ALL", "C")
        .envs(envs.iter().copied())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);
    let child = command.spawn().map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            WorktreeError::not_found(dir)
        } else {
            WorktreeError::Io(error.to_string())
        }
    })?;
    let output = tokio::time::timeout(GIT_TIMEOUT, child.wait_with_output())
        .await
        .map_err(|_| WorktreeError::NoAnswer("it ran for 2 minutes and was stopped".into()))?
        .map_err(|error| WorktreeError::Io(error.to_string()))?;
    Ok(Output {
        ok: output.status.success(),
        code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).trim().to_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
    })
}

fn last_line(text: &str) -> String {
    text.lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("command failed")
        .chars()
        .take(300)
        .collect()
}

/// Runs git and returns trimmed stdout, or its last error line.
pub(crate) async fn git(dir: &Path, args: &[&str]) -> Result<String, WorktreeError> {
    let out = run("git", dir, args).await?;
    if out.ok {
        if args == ["rev-parse", "--show-toplevel"] {
            return Ok(
                noyce_platform::executables::path_in_workspace(dir, &out.stdout)
                    .to_string_lossy()
                    .into_owned(),
            );
        }
        Ok(out.stdout)
    } else {
        Err(out.failure())
    }
}

impl Output {
    fn failure(self) -> WorktreeError {
        if self.code.is_none() {
            return WorktreeError::NoAnswer("it was stopped before it finished".into());
        }
        WorktreeError::Git(last_line(&if self.stderr.is_empty() {
            self.stdout
        } else {
            self.stderr
        }))
    }
}

/// The exit code git gives a question about something that is not there.
const FATAL: i32 = 128;
/// `symbolic-ref -q` without a branch: this code, and not a word.
const NO_BRANCH: i32 = 1;

/// Asks git something whose "no" has the exit code `no`. Only that answer becomes `refusal`: a
/// git that was too slow, was stopped or failed otherwise is asked once more, and then named as
/// what it is.
async fn ask(
    dir: &Path,
    args: &[&str],
    no: i32,
    refusal: WorktreeError,
) -> Result<String, WorktreeError> {
    let mut out = run("git", dir, args).await;
    if !settled(&out, no) {
        out = run("git", dir, args).await;
    }
    answer(out, no, refusal)
}

/// Whether there is no need to ask again. A missing branch is not trusted at once: a start of
/// git that went wrong can look the same.
fn settled(out: &Result<Output, WorktreeError>, no: i32) -> bool {
    matches!(out, Ok(out) if out.ok || (no == FATAL && out.code == Some(no)))
}

fn answer(
    out: Result<Output, WorktreeError>,
    no: i32,
    refusal: WorktreeError,
) -> Result<String, WorktreeError> {
    let out = out?;
    if out.ok {
        return Ok(out.stdout);
    }
    let silent = out.stdout.is_empty() && out.stderr.is_empty();
    Err(if out.code == Some(no) && (no != NO_BRANCH || silent) {
        refusal
    } else {
        out.failure()
    })
}

/// The branch that is checked out in `dir`; [`WorktreeError::DetachedHead`] only when git says
/// that there is none.
pub(crate) async fn checked_out(dir: &Path) -> Result<String, WorktreeError> {
    let args = ["symbolic-ref", "--short", "-q", "HEAD"];
    ask(dir, &args, NO_BRANCH, WorktreeError::DetachedHead).await
}

/// The commit `rev` names; [`WorktreeError::NoCommits`] only when git says that there is none.
async fn commit_of(dir: &Path, rev: &str) -> Result<String, WorktreeError> {
    let args = ["rev-parse", "--verify", rev];
    ask(dir, &args, FATAL, WorktreeError::NoCommits).await
}

async fn git_succeeds(dir: &Path, args: &[&str]) -> Result<bool, WorktreeError> {
    Ok(run("git", dir, args).await?.ok)
}

/// The top folder of the git repository holding `dir`. Only git's own answer means "not a
/// repository"; a place that could not run git (a stopped distro, an unreachable host) says so.
pub(crate) async fn repo_top(dir: &Path) -> Result<PathBuf, WorktreeError> {
    let args = ["rev-parse", "--show-toplevel"];
    let top = ask(dir, &args, FATAL, WorktreeError::NotGit).await?;
    Ok(noyce_platform::executables::path_in_workspace(dir, &top))
}

/// Whether `folder` is in no git repository at all, going by what is on disk and never by an
/// answer of git's: a repository git refuses to read (another owner, a damaged `.git`) is still
/// one, and so is a folder that cannot be looked at. Only then may a run work in it directly.
pub(crate) fn is_plain_folder(folder: &Path) -> bool {
    let Ok(real) = folder.canonicalize() else {
        return false;
    };
    real.ancestors().all(|dir| {
        let missing = |name: &str| {
            std::fs::symlink_metadata(dir.join(name))
                .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        };
        // The second part is a repository without a work tree.
        missing(".git") && (missing("HEAD") || missing("objects"))
    })
}

/// Creates a worktree for `session_id` from the current branch of the repository at `repo_path`.
pub(crate) async fn create(
    root: &Path,
    repo_path: &Path,
    session_id: &str,
    branch: Option<&str>,
) -> Result<WorktreeRecord, WorktreeError> {
    create_from(root, repo_path, session_id, branch, None).await
}

/// A commit to cut a worktree from instead of the checked-out branch, and the branch it belongs
/// to (the merge target). A repository prepared for a new chat uses the fetched branch here, so
/// the clone's own checkout is never switched.
#[derive(Clone, Copy)]
pub(crate) struct BaseRef<'a> {
    pub(crate) branch: &'a str,
    pub(crate) commit: &'a str,
}

/// Like [`create`], cut from `base` when given.
pub(crate) async fn create_from(
    root: &Path,
    repo_path: &Path,
    session_id: &str,
    branch: Option<&str>,
    base: Option<BaseRef<'_>>,
) -> Result<WorktreeRecord, WorktreeError> {
    if !valid_session_id(session_id) {
        return Err(WorktreeError::Io("invalid session id".into()));
    }
    let _create_guard = CREATE_LOCK.lock().await;
    if load_record(root, session_id).is_some() {
        return Err(WorktreeError::AlreadyExists(session_id.to_owned()));
    }
    let top = repo_top(repo_path).await?;
    let (base_commit, base_branch) = match base {
        Some(base) => {
            let commit = commit_of(&top, &format!("{}^{{commit}}", base.commit)).await?;
            (commit, base.branch.to_owned())
        }
        None => (commit_of(&top, "HEAD").await?, checked_out(&top).await?),
    };
    let branch = match branch.map(str::trim).filter(|name| !name.is_empty()) {
        Some(name) => {
            if name.chars().count() > MAX_BRANCH_CHARS
                || name.starts_with('-')
                || !git_succeeds(&top, &["check-ref-format", "--branch", name]).await?
            {
                return Err(WorktreeError::InvalidBranch(
                    name.chars().take(60).collect(),
                ));
            }
            name.to_owned()
        }
        None => format!("noyce/{session_id}"),
    };
    if git_succeeds(
        &top,
        &[
            "show-ref",
            "--verify",
            "--quiet",
            &format!("refs/heads/{branch}"),
        ],
    )
    .await?
    {
        return Err(WorktreeError::BranchExists(branch));
    }
    if std::env::var_os("NOYCE_SKIP_DISK_GUARD").is_none() {
        noyce_core::byovm::check_min_disk_space(
            noyce_platform::disk_free_bytes(root),
            "create worktree",
        )
        .map_err(WorktreeError::LowDiskSpace)?;
    }
    let name = top
        .file_name()
        .map_or_else(|| "repo".into(), |name| name.to_string_lossy().into_owned());
    let checkouts = noyce_platform::wsl::checkouts_for(repo_path);
    let checkouts = checkouts.unwrap_or_else(|| root.join("checkouts"));
    let checkout = checkouts.join(session_id).join(name);
    let checkout =
        noyce_platform::executables::path_in_workspace(repo_path, &checkout.to_string_lossy());
    std::fs::create_dir_all(checkout.parent().unwrap_or(root))
        .map_err(|error| WorktreeError::Io(error.to_string()))?;
    git(
        &top,
        &[
            "worktree",
            "add",
            "-b",
            &branch,
            &checkout.to_string_lossy(),
            &base_commit,
        ],
    )
    .await?;
    // Start the agent in the same subfolder the user chose, when it exists in the checkout.
    let relative = repo_path
        .canonicalize()
        .ok()
        .zip(top.canonicalize().ok())
        .and_then(|(chosen, top)| chosen.strip_prefix(top).ok().map(Path::to_path_buf))
        .unwrap_or_default();
    let cwd = if checkout.join(&relative).is_dir() {
        checkout.join(&relative)
    } else {
        checkout.clone()
    };
    let record = WorktreeRecord {
        session_id: session_id.to_owned(),
        repo: top.to_string_lossy().into_owned(),
        path: checkout.to_string_lossy().into_owned(),
        cwd: cwd.to_string_lossy().into_owned(),
        branch,
        base_branch,
        base_commit,
        created_at: chrono::Utc::now().to_rfc3339(),
        owner_kind: Some("session".to_owned()),
        archived: false,
    };
    if let Err(error) = save_record(root, &record) {
        let _ = remove_worktree(root, &record, true).await;
        return Err(error);
    }
    if let Err(error) = settle_ports(root, session_id, true).await {
        let _ = remove_worktree(root, &record, true).await;
        return Err(error);
    }
    Ok(record)
}

/// Removes the worktree folder (with any `target/` or `node_modules/` inside), prunes git's
/// bookkeeping and optionally deletes the branch. Never touches any other branch.
async fn remove_worktree(
    root: &Path,
    record: &WorktreeRecord,
    delete_branch_hard: bool,
) -> Result<(), WorktreeError> {
    // A worktree of a chat on an SSH target is removed on that host.
    if let Some(removed) = crate::ssh_host::scoped_remove_worktree(record, delete_branch_hard).await
    {
        return removed;
    }
    let repo = Path::new(&record.repo);
    let path = Path::new(&record.path);
    // Only ever delete inside the managed checkouts folder, even if a record file is edited.
    let managed = root.join("checkouts");
    let ours = noyce_platform::executables::physical_workspace_path(path).starts_with(&managed)
        || noyce_platform::wsl::in_checkouts(path).is_some();
    if !ours
        || path
            .components()
            .any(|part| matches!(part, std::path::Component::ParentDir))
        || record.branch == record.base_branch
    {
        return Err(WorktreeError::Io(
            "this worktree record points outside the Noyce worktree folder".into(),
        ));
    }
    forget_entry(record).await;
    if path.exists() {
        std::fs::remove_dir_all(path).map_err(|error| {
            WorktreeError::Io(format!(
                "could not delete {}: {error}. Close anything using it and discard again.",
                record.path
            ))
        })?;
        forget_entry(record).await;
    }
    if let Some(parent) = path.parent() {
        // The per-session folder only holds this checkout.
        let _ = std::fs::remove_dir(parent);
    }
    let flag = if delete_branch_hard { "-D" } else { "-d" };
    let _ = run("git", repo, &["branch", flag, &record.branch]).await;
    remove_record(root, &record.session_id).await
}

/// Removes the worktree as Git does it, or only its entry when the folder is gone already. Never
/// `git worktree prune`: in a project used from Windows and WSL that drops every worktree of the
/// other system too, as it finds no folder at their paths.
async fn forget_entry(record: &WorktreeRecord) {
    let (repo, path) = (Path::new(&record.repo), Path::new(&record.path));
    let remove = async |it: &str| {
        let ran = run("git", repo, &["worktree", "remove", "--force", it]).await;
        ran.is_ok_and(|it| it.ok)
    };
    if remove(&record.path).await || path.exists() {
        return;
    }
    // Git may know a folder that is gone by another spelling: a short name, or where a link goes.
    // It also takes the end of a path, and these two names are of this chat only.
    let mut names = path.iter().rev().filter_map(|it| it.to_str());
    if let (Some(name), Some(own)) = (names.next(), names.next()) {
        remove(&format!("{own}/{name}")).await;
    }
}

/// Undoes a launch whose agent never started.
pub(crate) async fn abort_launch(root: &Path, record: &WorktreeRecord) {
    let _ = remove_worktree(root, record, true).await;
}

/// Saves the agent's uncommitted work on the session branch. Returns whether a commit was made.
pub(crate) async fn commit_all(record: &WorktreeRecord) -> Result<bool, WorktreeError> {
    let path = Path::new(&record.path);
    if git(path, &["status", "--porcelain"]).await?.is_empty() {
        return Ok(false);
    }
    git(path, &["add", "-A"]).await?;
    // A file rewritten with the same content (line endings git normalizes, for one) shows in
    // status but stages nothing: there is no work to save.
    if git(path, &["diff", "--cached", "--name-only"])
        .await?
        .is_empty()
    {
        return Ok(false);
    }
    git(
        path,
        &[
            "commit",
            "-q",
            "-m",
            &format!("Noyce: save session work on {}", record.branch),
        ],
    )
    .await
    .map_err(|error| match error {
        WorktreeError::Git(message) => WorktreeError::Git(format!(
            "could not save the session's changes ({message}). Is git user.name and user.email set?"
        )),
        other => other,
    })?;
    Ok(true)
}

pub(crate) async fn commits_ahead(record: &WorktreeRecord) -> Result<u64, WorktreeError> {
    let range = format!("{}..{}", record.base_commit, record.branch);
    git(Path::new(&record.path), &["rev-list", "--count", &range])
        .await?
        .parse()
        .map_err(|_| WorktreeError::Git("unreadable commit count".into()))
}

/// Result of a merge.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Merged {
    /// Merge commit, or `None` when the worktree had no changes.
    pub(crate) commit: Option<String>,
    pub(crate) base_branch: String,
    /// Set when the folder could not be fully removed after a successful merge.
    pub(crate) cleanup_warning: Option<String>,
}

/// Merges the session branch into its base branch, then removes the worktree.
pub(crate) async fn merge(root: &Path, record: &WorktreeRecord) -> Result<Merged, WorktreeError> {
    let repo = Path::new(&record.repo);
    commit_all(record).await?;
    if commits_ahead(record).await? == 0 {
        let cleanup_warning = remove_worktree(root, record, false)
            .await
            .err()
            .map(|e| e.to_string());
        return Ok(Merged {
            commit: None,
            base_branch: record.base_branch.clone(),
            cleanup_warning,
        });
    }
    let current = match checked_out(repo).await {
        Err(WorktreeError::DetachedHead) => String::new(),
        read => read?,
    };
    if current != record.base_branch {
        return Err(WorktreeError::BaseNotCheckedOut {
            base: record.base_branch.clone(),
            repo: record.repo.clone(),
        });
    }
    if !git(repo, &["status", "--porcelain", "--untracked-files=no"])
        .await?
        .is_empty()
    {
        return Err(WorktreeError::DirtyRepo {
            repo: record.repo.clone(),
        });
    }
    let message = format!("Merge {} from a Noyce worktree session", record.branch);
    let merged = run(
        "git",
        repo,
        &["merge", "--no-ff", "-m", &message, &record.branch],
    )
    .await?;
    if !merged.ok {
        let conflicted = git(repo, &["diff", "--name-only", "--diff-filter=U"])
            .await
            .unwrap_or_default();
        // Conflicts keep the merge in progress so they can be resolved and continued (or
        // aborted) from the Git pane. Any other failure is undone at once.
        if conflicted.is_empty() {
            let _ = run("git", repo, &["merge", "--abort"]).await;
            return Err(WorktreeError::Git(last_line(
                &if merged.stderr.is_empty() {
                    merged.stdout
                } else {
                    merged.stderr
                },
            )));
        }
        return Err(WorktreeError::Conflicts {
            base: record.base_branch.clone(),
            repo: record.repo.clone(),
            files: conflicted.lines().collect::<Vec<_>>().join(", "),
        });
    }
    let commit = git(repo, &["rev-parse", "HEAD"]).await?;
    let cleanup_warning = remove_worktree(root, record, false)
        .await
        .err()
        .map(|e| e.to_string());
    Ok(Merged {
        commit: Some(commit),
        base_branch: record.base_branch.clone(),
        cleanup_warning,
    })
}

/// Removes the worktree and deletes its branch. The base branch is never touched.
pub(crate) async fn discard(root: &Path, record: &WorktreeRecord) -> Result<(), WorktreeError> {
    remove_worktree(root, record, true).await
}

/// Removes the worktree and keeps its branch, unless that is merged or pushed. A folder an agent
/// still runs in stays: the person can go on in the chat of a task that is over.
pub(crate) async fn put_away(root: &Path, record: &WorktreeRecord) -> Result<(), WorktreeError> {
    if may_be_in_use(record) {
        return Err(WorktreeError::InUse);
    }
    remove_worktree(root, record, false).await
}

/// Outcome of cleaning up a worker's git worktree and branch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct WorkerCleanupOutcome {
    pub(crate) worktree_removed: bool,
    pub(crate) branch_deleted: bool,
    /// True when the worktree was kept because it has uncommitted changes and `force` was false.
    pub(crate) kept_dirty: bool,
    /// True when the branch was kept because it has unmerged commits and `force` was false.
    pub(crate) kept_unmerged: bool,
    pub(crate) unmerged_commits: u64,
    pub(crate) warning: Option<String>,
}

/// Counts commits on `branch` not reachable from `base_ref` in `repo`.
/// Returns `Some(0)` when the branch does not exist or has no unique commits, and `None` when
/// git could not verify the count.
pub(crate) async fn branch_unmerged_commits(
    repo: &Path,
    branch: &str,
    base_ref: &str,
) -> Option<u64> {
    let exists = git_succeeds(
        repo,
        &[
            "show-ref",
            "--verify",
            "--quiet",
            &format!("refs/heads/{branch}"),
        ],
    )
    .await
    .ok()?;
    if !exists {
        return Some(0);
    }
    let range = format!("{base_ref}..{branch}");
    git(repo, &["rev-list", "--count", &range])
        .await
        .ok()
        .and_then(|s| s.trim().parse().ok())
}

/// Safely removes a worker's git worktree and prunes its branch when safe.
///
/// Uncommitted changes and unmerged commits are never deleted unless `force` is true.
/// Reuses [`remove_worktree`] for managed-path checks, port release, and SSH-remote handling.
pub(crate) async fn cleanup_worker_worktree(
    root: &Path,
    record: &WorktreeRecord,
    force: bool,
) -> Result<WorkerCleanupOutcome, WorktreeError> {
    let status = inspect(record).await;
    let repo = Path::new(&record.repo);
    let base_ref = if !record.base_branch.is_empty() {
        record.base_branch.as_str()
    } else {
        record.base_commit.as_str()
    };
    let unmerged_opt = branch_unmerged_commits(repo, &record.branch, base_ref).await;
    let unmerged_commits = unmerged_opt.unwrap_or(status.ahead);

    if status.exists && status.dirty && !force {
        return Ok(WorkerCleanupOutcome {
            worktree_removed: false,
            branch_deleted: false,
            kept_dirty: true,
            kept_unmerged: unmerged_commits > 0,
            unmerged_commits,
            warning: Some(format!(
                "Kept worktree {} because it has uncommitted changes.",
                record.branch
            )),
        });
    }

    // `git branch -d` may accept a branch merged only into its upstream.
    // Keep the checkout until its commits are known to be in the base branch.
    if !force && unmerged_opt != Some(0) {
        return Ok(WorkerCleanupOutcome {
            worktree_removed: false,
            branch_deleted: false,
            kept_dirty: false,
            kept_unmerged: true,
            unmerged_commits,
            warning: Some(format!(
                "Kept {} until its commits are merged or discard is confirmed.",
                record.branch
            )),
        });
    }

    let delete_branch_hard =
        force || (record.branch != record.base_branch && unmerged_opt == Some(0));
    let remove_res = if status.exists {
        remove_worktree(root, record, delete_branch_hard).await
    } else {
        forget_entry(record).await;
        if record.branch != record.base_branch {
            let flag = if delete_branch_hard { "-D" } else { "-d" };
            let _ = run("git", repo, &["branch", flag, &record.branch]).await;
        }
        remove_record(root, &record.session_id).await
    };

    if let Err(err) = remove_res {
        return Ok(WorkerCleanupOutcome {
            worktree_removed: false,
            branch_deleted: false,
            kept_dirty: status.dirty,
            kept_unmerged: unmerged_commits > 0,
            unmerged_commits,
            warning: Some(err.to_string()),
        });
    }

    let branch_still_exists = git_succeeds(
        repo,
        &[
            "show-ref",
            "--verify",
            "--quiet",
            &format!("refs/heads/{}", record.branch),
        ],
    )
    .await
    .unwrap_or(false);

    let kept_unmerged = branch_still_exists && unmerged_commits > 0;
    let warning = kept_unmerged.then(|| {
        format!(
            "Kept branch {} ({unmerged_commits} unmerged commit{}).",
            record.branch,
            if unmerged_commits == 1 { "" } else { "s" }
        )
    });

    Ok(WorkerCleanupOutcome {
        worktree_removed: status.exists,
        branch_deleted: !branch_still_exists,
        kept_dirty: false,
        kept_unmerged,
        unmerged_commits,
        warning,
    })
}

/// Safely prunes an orphaned `orch/*` branch when its worktree record is already gone.
/// Never deletes non-`orch/` branches or branches with unmerged commits unless `force` is true.
pub(crate) async fn prune_orch_branch(
    repo: &Path,
    branch: &str,
    force: bool,
) -> WorkerCleanupOutcome {
    if !branch.starts_with("orch/") {
        return WorkerCleanupOutcome {
            worktree_removed: false,
            branch_deleted: false,
            kept_dirty: false,
            kept_unmerged: false,
            unmerged_commits: 0,
            warning: None,
        };
    }
    let exists = git_succeeds(
        repo,
        &[
            "show-ref",
            "--verify",
            "--quiet",
            &format!("refs/heads/{branch}"),
        ],
    )
    .await
    .unwrap_or(false);
    if !exists {
        return WorkerCleanupOutcome {
            worktree_removed: false,
            branch_deleted: false,
            kept_dirty: false,
            kept_unmerged: false,
            unmerged_commits: 0,
            warning: None,
        };
    }
    let unmerged_opt = branch_unmerged_commits(repo, branch, "HEAD").await;
    let unmerged_commits = unmerged_opt.unwrap_or(0);
    if !force && unmerged_opt != Some(0) {
        let warning = match unmerged_opt {
            Some(count) => format!(
                "Kept branch {branch} ({count} unmerged commit{}).",
                if count == 1 { "" } else { "s" }
            ),
            None => format!("Kept branch {branch} (could not verify merge status)."),
        };
        return WorkerCleanupOutcome {
            worktree_removed: false,
            branch_deleted: false,
            kept_dirty: false,
            kept_unmerged: true,
            unmerged_commits,
            warning: Some(warning),
        };
    }
    let deleted = run("git", repo, &["branch", "-D", branch])
        .await
        .is_ok_and(|out| out.ok);
    let warning = (!deleted).then(|| format!("Kept branch {branch} (could not safely delete)."));
    WorkerCleanupOutcome {
        worktree_removed: false,
        branch_deleted: deleted,
        kept_dirty: false,
        kept_unmerged: !deleted,
        unmerged_commits,
        warning,
    }
}

/// Inspects a worktree on disk to detect dirty state, ahead commits, or outside-app changes.
pub(crate) async fn inspect(record: &WorktreeRecord) -> WorktreeStatus {
    let path = Path::new(&record.path);
    if !crate::ssh_host::is_dir(path).await {
        return WorktreeStatus {
            session_id: record.session_id.clone(),
            exists: false,
            branch: record.branch.clone(),
            expected_branch: record.branch.clone(),
            base_branch: record.base_branch.clone(),
            base_commit: record.base_commit.clone(),
            dirty: false,
            ahead: 0,
            archived: record.archived,
            branch_changed: false,
        };
    }
    let current_branch = match checked_out(path).await {
        Ok(branch) => branch,
        Err(WorktreeError::DetachedHead) => "HEAD (detached)".to_owned(),
        // Not known is not changed.
        Err(_) => record.branch.clone(),
    };
    let dirty = git(path, &["status", "--porcelain"])
        .await
        .map(|out| !out.is_empty())
        .unwrap_or(false);
    let ahead = git(
        path,
        &[
            "rev-list",
            "--count",
            &format!("{}..HEAD", record.base_commit),
        ],
    )
    .await
    .ok()
    .and_then(|s| s.parse().ok())
    .unwrap_or(0);
    let branch_changed = current_branch != record.branch;
    WorktreeStatus {
        session_id: record.session_id.clone(),
        exists: true,
        branch: current_branch,
        expected_branch: record.branch.clone(),
        base_branch: record.base_branch.clone(),
        base_commit: record.base_commit.clone(),
        dirty,
        ahead,
        archived: record.archived,
        branch_changed,
    }
}

/// Marks a worktree as archived while preserving its branch and checkout on disk.
pub(crate) fn archive(
    root: &Path,
    record: &WorktreeRecord,
) -> Result<WorktreeRecord, WorktreeError> {
    let mut updated = record.clone();
    updated.archived = true;
    save_record(root, &updated)?;
    Ok(updated)
}

/// Reconciles outside-app worktree deletion or branch changes without touching unrelated checkouts.
pub(crate) async fn recover(
    root: &Path,
    record: &WorktreeRecord,
) -> Result<Option<WorktreeRecord>, WorktreeError> {
    let path = Path::new(&record.path);
    if !path.is_dir() {
        forget_entry(record).await;
        remove_record(root, &record.session_id).await?;
        return Ok(None);
    }
    let status = inspect(record).await;
    if status.branch_changed && status.branch != "HEAD (detached)" {
        let mut updated = record.clone();
        updated.branch = status.branch;
        save_record(root, &updated)?;
        return Ok(Some(updated));
    }
    Ok(Some(record.clone()))
}

/// Stages all workspace changes and creates a commit with `message`.
#[cfg(test)]
pub(crate) async fn git_commit(workspace: &Path, message: &str) -> Result<String, WorktreeError> {
    git_commit_options(workspace, message, false, false).await
}

/// Pushes the active branch to `origin` without `--force`.
pub(crate) async fn git_push(workspace: &Path) -> Result<String, WorktreeError> {
    let top = repo_top(workspace).await?;
    if !git_succeeds(&top, &["remote", "get-url", "origin"]).await? {
        return Err(WorktreeError::NoRemote);
    }
    let branch = checked_out(&top).await?;
    git(&top, &["push", "-u", "origin", &branch]).await?;
    Ok(branch)
}

/// The toolbar's sync: fetches the upstream, fast-forwards when behind and pushes when ahead.
/// It never merges or rebases; a branch that has diverged is refused with what to do instead.
/// Returns a sentence saying what happened.
pub(crate) async fn git_sync(workspace: &Path) -> Result<String, WorktreeError> {
    let top = repo_top(workspace).await?;
    let branch = checked_out(&top).await?;
    let (remote, merge) = tracked_upstream(&top, &branch).await?;
    let upstream = git(
        &top,
        &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"],
    )
    .await
    .unwrap_or_else(|_| format!("{remote}/{}", short_branch(&merge)));
    git(&top, &["fetch", "--quiet", &remote])
        .await
        .map_err(|e| {
            WorktreeError::Git(format!(
                "Could not fetch from {remote}: {e}. Check your network and your access to {remote}, then sync again."
            ))
        })?;
    let counts = git(
        &top,
        &["rev-list", "--left-right", "--count", "HEAD...@{u}"],
    )
    .await?;
    let mut parts = counts.split_whitespace().map(str::parse::<u64>);
    let (Some(Ok(ahead)), Some(Ok(behind))) = (parts.next(), parts.next()) else {
        return Err(WorktreeError::Git(format!(
            "Could not compare {branch} with {upstream}."
        )));
    };
    if ahead > 0 && behind > 0 {
        return Err(WorktreeError::Git(format!(
            "{branch} and {upstream} have diverged ({ahead} to push, {behind} to pull). Merge or rebase it in a terminal; Noyce does not choose for you."
        )));
    }
    if behind > 0 {
        git(&top, &["merge", "--ff-only", "--quiet", "@{u}"])
            .await
            .map_err(|e| {
                WorktreeError::Git(format!(
                    "Could not pull {behind} commit(s) from {upstream}: {e}. Commit or stash your changes, then sync again."
                ))
            })?;
        return Ok(format!(
            "Pulled {behind} commit{} from {upstream}.",
            if behind == 1 { "" } else { "s" }
        ));
    }
    if ahead > 0 {
        // Always to the tracked remote and branch, never wherever push.default would choose.
        let refspec = format!("HEAD:{merge}");
        git(&top, &["push", "--quiet", &remote, &refspec])
            .await
            .map_err(|e| {
                WorktreeError::Git(format!(
                    "Could not push to {upstream}: {e}. Check your access to {remote}, then sync again."
                ))
            })?;
        return Ok(format!(
            "Pushed {ahead} commit{} to {upstream}.",
            if ahead == 1 { "" } else { "s" }
        ));
    }
    Ok(format!("{branch} is up to date with {upstream}."))
}

/// The remote and the full upstream ref (`refs/heads/...`) that `branch` tracks, read from its
/// own configuration so remote and branch names with slashes stay whole.
pub(crate) async fn tracked_upstream(
    top: &Path,
    branch: &str,
) -> Result<(String, String), WorktreeError> {
    let setting = |key: &str| format!("branch.{branch}.{key}");
    let remote = git(top, &["config", "--get", &setting("remote")]).await;
    let merge = git(top, &["config", "--get", &setting("merge")]).await;
    let (Ok(remote), Ok(merge)) = (remote, merge) else {
        return Err(WorktreeError::Git(format!(
            "{branch} does not track a remote branch yet. Use Push to publish it first."
        )));
    };
    if remote == "." {
        return Err(WorktreeError::Git(format!(
            "{branch} tracks the local branch {}, not a remote one, so there is nothing to sync. Use Push to publish it to a remote first.",
            short_branch(&merge)
        )));
    }
    if remote.is_empty() || remote.starts_with('-') || !merge.starts_with("refs/heads/") {
        return Err(WorktreeError::Git(format!(
            "{branch} tracks an upstream Noyce cannot read ({remote} {merge}). Set it again with git branch --set-upstream-to in a terminal, then sync."
        )));
    }
    Ok((remote, merge))
}

fn short_branch(merge: &str) -> &str {
    merge.strip_prefix("refs/heads/").unwrap_or(merge)
}

/// Short branch name for a full ref. `refname:short` would turn `refs/remotes/origin/HEAD` into a bogus "origin".
fn short_ref(refname: &str) -> String {
    refname
        .strip_prefix("refs/heads/")
        .or_else(|| refname.strip_prefix("refs/remotes/"))
        .unwrap_or(refname)
        .to_owned()
}

/// Lists cached local and remote branches and reports whether the checkout has changes.
pub(crate) async fn git_branches(workspace: &Path) -> Result<(Vec<String>, bool), WorktreeError> {
    let refs = git(
        workspace,
        &[
            "for-each-ref",
            "--format=%(refname)",
            "refs/heads",
            "refs/remotes",
        ],
    )
    .await?;
    let branches = refs
        .lines()
        .filter(|name| !name.ends_with("/HEAD"))
        .map(short_ref)
        .collect();
    let dirty = !git(workspace, &["status", "--porcelain"]).await?.is_empty();
    Ok((branches, dirty))
}

/// Branch entry with upstream and ahead/behind counts for the Git pane.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct GitBranchDetail {
    pub(crate) name: String,
    pub(crate) upstream: Option<String>,
    pub(crate) ahead: u64,
    pub(crate) behind: u64,
    pub(crate) current: bool,
}

/// Lists local and remote branches with ahead/behind counts relative to their upstream.
pub(crate) async fn git_branch_details(
    workspace: &Path,
) -> Result<Vec<GitBranchDetail>, WorktreeError> {
    let refs = git(
        workspace,
        &[
            "for-each-ref",
            "--format=%(HEAD)\x1f%(refname)\x1f%(upstream:short)\x1f%(upstream:track)",
            "refs/heads",
            "refs/remotes",
        ],
    )
    .await?;
    let mut details = Vec::new();
    for line in refs.lines() {
        let mut parts = line.split('\x1f');
        let head = parts.next().unwrap_or("");
        let name = parts.next().unwrap_or("");
        let upstream = parts.next().unwrap_or("");
        let track = parts.next().unwrap_or("");
        if name.is_empty() || name.ends_with("/HEAD") {
            continue;
        }
        let (ahead, behind) = parse_track_counts(track);
        details.push(GitBranchDetail {
            name: short_ref(name),
            upstream: (!upstream.is_empty()).then(|| upstream.to_owned()),
            ahead,
            behind,
            current: head == "*",
        });
    }
    Ok(details)
}

fn parse_track_counts(track: &str) -> (u64, u64) {
    let inner = track
        .trim()
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or("");
    let mut ahead = 0;
    let mut behind = 0;
    for part in inner.split(',') {
        let p = part.trim();
        if let Some(n) = p.strip_prefix("ahead ") {
            ahead = n.trim().parse().unwrap_or(0);
        } else if let Some(n) = p.strip_prefix("behind ") {
            behind = n.trim().parse().unwrap_or(0);
        }
    }
    (ahead, behind)
}

fn validate_repo_rel_path(path: &str) -> Result<&str, WorktreeError> {
    let trimmed = path.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('-')
        || trimmed.contains('\0')
        || trimmed.split(['/', '\\']).any(|seg| seg == "..")
    {
        return Err(WorktreeError::Git(
            "Invalid file path. Choose a file inside the repository.".into(),
        ));
    }
    Ok(trimmed)
}

/// Stages a single file inside the workspace repository.
pub(crate) async fn git_stage(workspace: &Path, path: &str) -> Result<String, WorktreeError> {
    let rel = validate_repo_rel_path(path)?;
    let top = PathBuf::from(git(workspace, &["rev-parse", "--show-toplevel"]).await?);
    git(&top, &["add", "--", rel]).await?;
    Ok(format!("Staged {rel}."))
}

/// Unstages a single file inside the workspace repository.
pub(crate) async fn git_unstage(workspace: &Path, path: &str) -> Result<String, WorktreeError> {
    let rel = validate_repo_rel_path(path)?;
    let top = PathBuf::from(git(workspace, &["rev-parse", "--show-toplevel"]).await?);
    let has_head = git_succeeds(&top, &["rev-parse", "--verify", "HEAD"]).await?;
    if has_head {
        git(&top, &["reset", "-q", "HEAD", "--", rel]).await?;
    } else {
        git(&top, &["rm", "--cached", "--", rel]).await?;
    }
    Ok(format!("Unstaged {rel}."))
}

/// Commits either staged changes (`staged_only = true`) or all changes, and optionally pushes.
pub(crate) async fn git_commit_options(
    workspace: &Path,
    message: &str,
    staged_only: bool,
    push: bool,
) -> Result<String, WorktreeError> {
    let trimmed = message.trim();
    if trimmed.is_empty() {
        return Err(WorktreeError::Git("Commit message cannot be empty.".into()));
    }
    let top = repo_top(workspace).await?;
    if staged_only {
        if git(&top, &["diff", "--cached", "--name-only"])
            .await?
            .is_empty()
        {
            return Err(WorktreeError::Git(
                "No staged changes to commit. Stage at least one file first, then try again."
                    .into(),
            ));
        }
    } else {
        if git(&top, &["status", "--porcelain"]).await?.is_empty() {
            return Err(WorktreeError::Git("No changes to commit.".into()));
        }
        // `add -A` would mark unresolved files as resolved and commit their conflict markers.
        let unresolved = git(&top, &["diff", "--name-only", "--diff-filter=U"]).await?;
        if !unresolved.is_empty() {
            let files: Vec<&str> = unresolved.lines().collect();
            let one = files.len() == 1;
            return Err(WorktreeError::Git(format!(
                "{} still {} merge conflicts: {}. Resolve {} (or use Resolve with agent), then commit again.",
                if one { "This file" } else { "These files" },
                if one { "has" } else { "have" },
                files.join(", "),
                if one { "it" } else { "them" },
            )));
        }
        git(&top, &["add", "-A"]).await?;
    }
    crate::git_actions::commit(&top, &["-q", "-m", trimmed]).await?;
    let sha = git(&top, &["rev-parse", "--short", "HEAD"]).await?;
    if push {
        git_push(&top).await.map_err(|error| {
            WorktreeError::Git(format!(
                "Committed {sha}, but push failed: {error}. Check your remote access and push again."
            ))
        })?;
    }
    Ok(sha)
}

/// One Git stash entry, newest first.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct GitStashEntry {
    pub(crate) reference: String,
    pub(crate) sha: String,
    pub(crate) message: String,
    pub(crate) branch: String,
    pub(crate) created_at: String,
    pub(crate) noyce: bool,
}

fn parse_stash_subject(subject: &str) -> (String, String) {
    for prefix in ["On ", "WIP on "] {
        if let Some(rest) = subject.strip_prefix(prefix)
            && let Some((branch, msg)) = rest.split_once(": ")
        {
            return (branch.trim().to_owned(), msg.trim().to_owned());
        }
    }
    (String::new(), subject.trim().to_owned())
}

fn validate_stash_ref(reference: &str) -> Result<&str, WorktreeError> {
    let trimmed = reference.trim();
    let valid = trimmed
        .strip_prefix("stash@{")
        .and_then(|s| s.strip_suffix('}'))
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    if !valid {
        return Err(WorktreeError::Git(
            "Invalid stash reference. Refresh the stash list and try again.".into(),
        ));
    }
    Ok(trimmed)
}

/// Lists Git stashes newest first.
pub(crate) async fn git_stashes(workspace: &Path) -> Result<Vec<GitStashEntry>, WorktreeError> {
    let out = git(
        workspace,
        &["stash", "list", "--format=%gd\x1f%H\x1f%cI\x1f%gs"],
    )
    .await?;
    let mut entries = Vec::new();
    for line in out.lines() {
        let mut parts = line.split('\x1f');
        let reference = parts.next().unwrap_or("").trim();
        let sha = parts.next().unwrap_or("").trim();
        let created_at = parts.next().unwrap_or("").trim();
        let subject = parts.next().unwrap_or("").trim();
        if reference.is_empty() {
            continue;
        }
        let (branch, message) = parse_stash_subject(subject);
        let noyce = message.starts_with("Noyce ");
        entries.push(GitStashEntry {
            reference: reference.to_owned(),
            sha: sha.to_owned(),
            message,
            branch,
            created_at: created_at.to_owned(),
            noyce,
        });
    }
    Ok(entries)
}

/// Applies (or pops) a Git stash. On conflict, the stash is always kept and conflicting files are reported.
/// Refuses to act when `stash_ref` no longer points at the stash the user saw (`expected_sha`).
async fn ensure_stash_unchanged(
    top: &Path,
    stash_ref: &str,
    expected_sha: Option<&str>,
) -> Result<(), WorktreeError> {
    let Some(expected) = expected_sha.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(());
    };
    let current = git(top, &["rev-parse", "--verify", "--quiet", stash_ref])
        .await
        .unwrap_or_default();
    if current != expected {
        return Err(WorktreeError::Git(format!(
            "Stash list changed since it was loaded, so {stash_ref} is no longer the stash you chose. Nothing was changed. Refresh the Git pane and try again."
        )));
    }
    Ok(())
}

pub(crate) async fn git_stash_apply_checked(
    workspace: &Path,
    reference: &str,
    pop: bool,
    expected_sha: Option<&str>,
) -> Result<String, WorktreeError> {
    let stash_ref = validate_stash_ref(reference)?;
    let top = PathBuf::from(git(workspace, &["rev-parse", "--show-toplevel"]).await?);
    ensure_stash_unchanged(&top, stash_ref, expected_sha).await?;
    if let Err(error) = git(&top, &["stash", "apply", stash_ref]).await {
        let conflicts = git(&top, &["diff", "--name-only", "--diff-filter=U"])
            .await
            .unwrap_or_default();
        let files: Vec<&str> = conflicts.lines().filter(|l| !l.trim().is_empty()).collect();
        if !files.is_empty() {
            return Err(WorktreeError::Git(format!(
                "Applying {stash_ref} caused conflicts in {}. The stash was kept so no work was lost. Resolve the conflicts in those files, or discard only the applied stash changes to them by running `git restore --source=HEAD --staged --worktree -- {}` in a terminal. Your other uncommitted changes stay untouched.",
                files.join(", "),
                files.join(" ")
            )));
        }
        return Err(WorktreeError::Git(format!(
            "Could not apply {stash_ref}: {error}. The stash was kept so no work was lost. Commit or stash your current changes, then try again."
        )));
    }
    if pop {
        git(&top, &["stash", "drop", stash_ref]).await?;
        Ok(format!("Popped {stash_ref}."))
    } else {
        Ok(format!("Applied {stash_ref}."))
    }
}

/// Drops a Git stash permanently.
pub(crate) async fn git_stash_drop_checked(
    workspace: &Path,
    reference: &str,
    expected_sha: Option<&str>,
) -> Result<String, WorktreeError> {
    let stash_ref = validate_stash_ref(reference)?;
    let top = PathBuf::from(git(workspace, &["rev-parse", "--show-toplevel"]).await?);
    ensure_stash_unchanged(&top, stash_ref, expected_sha).await?;
    git(&top, &["stash", "drop", stash_ref]).await?;
    Ok(format!("Dropped {stash_ref}."))
}

/// One commit row for the Recent commits list.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct GitLogEntry {
    pub(crate) sha: String,
    pub(crate) full_sha: String,
    pub(crate) subject: String,
    pub(crate) author: String,
    pub(crate) committed_at: String,
}

/// Lists the most recent commits (up to `limit`, clamped to 1..=50).
pub(crate) async fn git_log(
    workspace: &Path,
    limit: usize,
) -> Result<Vec<GitLogEntry>, WorktreeError> {
    let top = PathBuf::from(git(workspace, &["rev-parse", "--show-toplevel"]).await?);
    if !git_succeeds(&top, &["rev-parse", "--verify", "HEAD"]).await? {
        return Ok(Vec::new());
    }
    let count = limit.clamp(1, 50).to_string();
    let out = git(
        &top,
        &["log", "-n", &count, "--format=%h\x1f%H\x1f%s\x1f%an\x1f%cI"],
    )
    .await?;
    let mut entries = Vec::new();
    for line in out.lines() {
        let mut parts = line.split('\x1f');
        let sha = parts.next().unwrap_or("").trim();
        let full_sha = parts.next().unwrap_or("").trim();
        let subject = parts.next().unwrap_or("").trim();
        let author = parts.next().unwrap_or("").trim();
        let committed_at = parts.next().unwrap_or("").trim();
        if sha.is_empty() {
            continue;
        }
        entries.push(GitLogEntry {
            sha: sha.to_owned(),
            full_sha: full_sha.to_owned(),
            subject: subject.to_owned(),
            author: author.to_owned(),
            committed_at: committed_at.to_owned(),
        });
    }
    Ok(entries)
}

/// Returns the unified diff for a commit SHA (capped at 1 MiB).
pub(crate) async fn git_commit_diff(workspace: &Path, sha: &str) -> Result<String, WorktreeError> {
    let trimmed = sha.trim();
    if trimmed.len() < 4 || trimmed.len() > 40 || !trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(WorktreeError::Git(
            "Invalid commit hash. Select a commit from the list and try again.".into(),
        ));
    }
    let top = PathBuf::from(git(workspace, &["rev-parse", "--show-toplevel"]).await?);
    let mut diff = git(&top, &["show", "--patch", "--no-color", trimmed]).await?;
    const MAX_DIFF_BYTES: usize = 1024 * 1024;
    if diff.len() > MAX_DIFF_BYTES {
        let mut end = MAX_DIFF_BYTES;
        while !diff.is_char_boundary(end) {
            end -= 1;
        }
        diff.truncate(end);
        diff.push_str("\n... (diff truncated at 1 MiB)\n");
    }
    Ok(diff)
}

async fn require_idle_checkout(top: &Path) -> Result<(), WorktreeError> {
    let hosts = match noyce_pty::try_list_active_sessions() {
        Ok(hosts) => hosts,
        // No sessions folder yet (no agent has run on this machine): nothing can hold the checkout.
        Err(noyce_pty::Error::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => {
            Vec::new()
        }
        Err(error) => return Err(WorktreeError::Io(error.to_string())),
    };
    if hosts.iter().any(|record| {
        crate::chat_agent(&record.agent) && same_or_inside(Path::new(&record.repo_path), top)
    }) {
        return Err(WorktreeError::InUse);
    }
    Ok(())
}

async fn stash_changes(workspace: &Path) -> Result<Option<String>, WorktreeError> {
    if git(workspace, &["status", "--porcelain"]).await?.is_empty() {
        return Ok(None);
    }
    let label = format!(
        "Noyce branch picker {}",
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
    );
    git(workspace, &["stash", "push", "--include-untracked", "-m", &label])
        .await
        .map_err(|error| WorktreeError::Git(format!(
            "Could not stash your changes. {error}. Check Git status and the stash list before retrying."
        )))?;
    let entries = git(workspace, &["stash", "list", "--format=%H %gs"]).await?;
    entries
        .lines()
        .filter_map(|line| line.split_once(' '))
        .find(|(_, subject)| subject.ends_with(&label))
        .map(|(sha, _)| Some(sha.to_owned()))
        .ok_or_else(|| WorktreeError::Git(
            "Could not locate the new stash. Check Git status and the stash list before retrying.".into()
        ))
}

/// Transfers working changes into a new session worktree, retaining the stash as a backup.
pub(crate) async fn move_changes_to_worktree(
    root: &Path,
    workspace: &Path,
    session_id: &str,
) -> Result<WorktreeRecord, WorktreeError> {
    let _checkout_guard = CHECKOUT_LOCK.lock().await;
    let top = PathBuf::from(git(workspace, &["rev-parse", "--show-toplevel"]).await?);
    require_idle_checkout(&top).await?;
    let record = create(root, workspace, session_id, None).await?;
    let stash = stash_changes(&top).await.map_err(|error| {
        WorktreeError::Git(format!(
            "The worktree was created at {}, but the transfer stopped. {error}",
            record.path
        ))
    })?;
    if let Some(stash) = stash {
        git(Path::new(&record.path), &["stash", "apply", "--index", &stash])
            .await
            .map_err(|error| WorktreeError::Git(format!(
                "Could not apply the changes in {}. {error}. Your changes are saved in stash {stash}. Check the new worktree for conflicts before restoring the stash.",
                record.path
            )))?;
    }
    Ok(record)
}

/// Switches branch, optionally stashing dirty changes, or creates a branch at HEAD.
pub(crate) async fn git_switch_branch(
    workspace: &Path,
    branch: &str,
    create_new: bool,
    stash_first: bool,
) -> Result<String, WorktreeError> {
    let _checkout_guard = CHECKOUT_LOCK.lock().await;
    let name = branch.trim();
    if name.is_empty()
        || name.chars().count() > MAX_BRANCH_CHARS
        || name.starts_with('-')
        || !git_succeeds(workspace, &["check-ref-format", "--branch", name]).await?
    {
        return Err(WorktreeError::InvalidBranch(
            name.chars().take(60).collect(),
        ));
    }
    let top = repo_top(workspace).await?;
    require_idle_checkout(&top).await?;
    if create_new {
        git(&top, &["switch", "-c", name]).await?;
        return git(&top, &["branch", "--show-current"]).await;
    }
    let stash = if stash_first {
        stash_changes(&top).await?
    } else {
        if !git(&top, &["status", "--porcelain"]).await?.is_empty() {
            return Err(WorktreeError::DirtyRepo {
                repo: top.to_string_lossy().into_owned(),
            });
        }
        None
    };
    if let Err(error) = switch_existing_branch(&top, name).await {
        return Err(match stash {
            Some(sha) => WorktreeError::Git(format!(
                "Could not switch to {name}. {error}. Your changes are saved in stash {sha}. Check Git status, then restore them on your original branch with git stash apply --index {sha}."
            )),
            None => error,
        });
    }
    git(&top, &["branch", "--show-current"]).await
}

async fn switch_existing_branch(top: &Path, name: &str) -> Result<(), WorktreeError> {
    if !git_succeeds(
        top,
        &[
            "show-ref",
            "--verify",
            "--quiet",
            &format!("refs/heads/{name}"),
        ],
    )
    .await?
        && git_succeeds(
            top,
            &[
                "show-ref",
                "--verify",
                "--quiet",
                &format!("refs/remotes/{name}"),
            ],
        )
        .await?
    {
        git(top, &["switch", "--track", name]).await?;
    } else {
        git(top, &["switch", name]).await?;
    }
    Ok(())
}

/// Structured summary of an existing GitHub pull request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct PrSummary {
    pub(crate) number: u64,
    pub(crate) url: String,
    pub(crate) state: String,
    pub(crate) title: String,
    pub(crate) base_branch: String,
    pub(crate) is_draft: bool,
}

/// Structured CI check entry from `gh pr view`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct PrCheckItem {
    pub(crate) name: String,
    pub(crate) status: String,
    pub(crate) conclusion: String,
    pub(crate) details_url: String,
}

/// Structured PR review entry (untrusted text, bounded).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct PrReviewItem {
    pub(crate) author: String,
    pub(crate) state: String,
    pub(crate) body: String,
}

/// Pre-flight PR/MR, remote, target, CI check, approval, and review status for a checkout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct PrStatus {
    pub(crate) forge: crate::forge::ForgeKind,
    pub(crate) branch: String,
    pub(crate) remote: Option<String>,
    pub(crate) dirty: bool,
    pub(crate) existing_pr: Option<PrSummary>,
    pub(crate) approvals: Option<crate::forge::PrApprovals>,
    pub(crate) checks: Vec<PrCheckItem>,
    pub(crate) reviews: Vec<PrReviewItem>,
    pub(crate) gh_error: Option<String>,
}

/// Approvals derived from the latest review of each reviewer in `gh pr view --json` output.
fn github_approvals(raw: &str, viewer: Option<&str>) -> Option<crate::forge::PrApprovals> {
    let val: serde_json::Value = serde_json::from_str(raw).ok()?;
    let login = |v: &serde_json::Value| v.pointer("/author/login")?.as_str().map(str::to_owned);
    let mut latest: Vec<(String, bool)> = Vec::new();
    for review in val.get("reviews")?.as_array()? {
        let (Some(author), Some(state)) = (
            login(review),
            review.get("state").and_then(serde_json::Value::as_str),
        ) else {
            continue;
        };
        if !matches!(state, "APPROVED" | "CHANGES_REQUESTED" | "DISMISSED") {
            continue;
        }
        latest.retain(|(name, _)| *name != author);
        latest.push((author, state == "APPROVED"));
    }
    let approved_by: Vec<String> = latest
        .iter()
        .filter(|(_, ok)| *ok)
        .map(|(name, _)| name.clone())
        .collect();
    let blocked_reason = (viewer.is_some() && viewer == login(&val).as_deref()).then(|| {
        "You opened this pull request, and GitHub does not let authors approve their own work."
            .to_owned()
    });
    Some(crate::forge::PrApprovals {
        approved: !approved_by.is_empty(),
        approved_count: approved_by.len() as u64,
        approvals_required: 0,
        approved_by_me: viewer.is_some_and(|me| approved_by.iter().any(|name| name == me)),
        approved_by,
        blocked_reason,
    })
}

fn parse_pr_view(raw: &str) -> Option<(PrSummary, Vec<PrCheckItem>, Vec<PrReviewItem>)> {
    let val: serde_json::Value = serde_json::from_str(raw).ok()?;
    let number = val.get("number").and_then(serde_json::Value::as_u64)?;
    let url = val
        .get("url")
        .and_then(serde_json::Value::as_str)?
        .to_owned();
    let state = val
        .get("state")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("OPEN")
        .to_owned();
    let title = val
        .get("title")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .chars()
        .take(200)
        .collect();
    let base_branch = val
        .get("baseRefName")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("main")
        .to_owned();
    let checks = val
        .get("statusCheckRollup")
        .and_then(serde_json::Value::as_array)
        .map(|arr| {
            arr.iter()
                .take(40)
                .filter_map(|item| {
                    let name = item
                        .get("name")
                        .or_else(|| item.get("context"))
                        .and_then(serde_json::Value::as_str)?
                        .chars()
                        .take(120)
                        .collect();
                    let status = item
                        .get("status")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("")
                        .to_owned();
                    let conclusion = item
                        .get("conclusion")
                        .or_else(|| item.get("state"))
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("")
                        .to_owned();
                    let details_url = item
                        .get("detailsUrl")
                        .or_else(|| item.get("targetUrl"))
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("")
                        .to_owned();
                    Some(PrCheckItem {
                        name,
                        status,
                        conclusion,
                        details_url,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let reviews = val
        .get("reviews")
        .and_then(serde_json::Value::as_array)
        .map(|arr| {
            arr.iter()
                .take(30)
                .filter_map(|item| {
                    let author = item
                        .get("author")
                        .and_then(|a| a.get("login"))
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("reviewer")
                        .to_owned();
                    let state = item
                        .get("state")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("")
                        .to_owned();
                    let body: String = item
                        .get("body")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("")
                        .chars()
                        .take(600)
                        .collect();
                    if body.is_empty() && state != "CHANGES_REQUESTED" {
                        return None;
                    }
                    Some(PrReviewItem {
                        author,
                        state,
                        body,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Some((
        PrSummary {
            number,
            url,
            state,
            title,
            base_branch,
            is_draft: val
                .get("isDraft")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false),
        },
        checks,
        reviews,
    ))
}

/// Inspects active branch, origin remote, existing PR, CI checks, and reviews under the default profile.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) async fn git_pr_status(workspace: &Path, gh: &str) -> Result<PrStatus, WorktreeError> {
    git_pr_status_for_profile(
        workspace,
        gh,
        noyce_core::profiles::DEFAULT_PROFILE_ID,
        noyce_core::profiles::DEFAULT_PROFILE_NAME,
    )
    .await
}

/// Inspects active branch, origin remote, existing PR, CI checks, and reviews scoped to `profile_id` (fail closed).
pub(crate) async fn git_pr_status_for_profile(
    workspace: &Path,
    gh: &str,
    profile_id: &str,
    profile_name: &str,
) -> Result<PrStatus, WorktreeError> {
    let top = repo_top(workspace).await?;
    let branch = checked_out(&top).await?;
    let remote = git(&top, &["remote", "get-url", "origin"]).await.ok();
    let dirty = !git(&top, &["status", "--porcelain"]).await?.is_empty();

    let mut existing_pr = None;
    let mut approvals = None;
    let mut checks = Vec::new();
    let mut reviews = Vec::new();
    let mut gh_error = None;

    let gitlab_cfg = crate::forge::load_gitlab_config_for_profile(profile_id);
    let configured_host = gitlab_cfg.as_ref().map(|c| c.host.as_str());
    let detected = remote
        .as_deref()
        .map(|url| crate::forge::detect_forge(url, configured_host));
    let forge = detected
        .as_ref()
        .map_or(crate::forge::ForgeKind::Unknown, |d| d.kind);
    let gitlab_mismatch = remote
        .as_deref()
        .and_then(|url| crate::forge::gitlab_host_mismatch(url, configured_host));

    if let Some(err) = gitlab_mismatch {
        gh_error = Some(err.to_string());
    } else if let Some(ref detected_forge) = detected
        && detected_forge.kind == crate::forge::ForgeKind::Bitbucket
    {
        match crate::forge::load_bitbucket_config_for_profile(profile_id) {
            Some(cfg) => {
                match crate::forge::bitbucket_pr_status(
                    &detected_forge.api_base,
                    &detected_forge.project_path,
                    &branch,
                    &cfg.username,
                    &cfg.token,
                )
                .await
                {
                    Ok(pr) => {
                        existing_pr = pr.existing_pr;
                        approvals = pr.approvals;
                        checks = pr.checks;
                        reviews = pr.reviews;
                    }
                    Err(err) => {
                        gh_error = Some(err.to_string());
                    }
                }
            }
            None => {
                gh_error = Some(
                    crate::forge::missing_bitbucket_error(profile_id, profile_name).to_string(),
                );
            }
        }
    } else if let Some(ref detected_forge) = detected
        && detected_forge.kind == crate::forge::ForgeKind::Gitlab
    {
        match gitlab_cfg {
            Some(cfg) => {
                match crate::forge::gitlab_mr_status(
                    &detected_forge.api_base,
                    &detected_forge.project_path,
                    &branch,
                    &cfg.token,
                )
                .await
                {
                    Ok(mr) => {
                        existing_pr = mr.existing_pr;
                        approvals = mr.approvals;
                        checks = mr.checks;
                        reviews = mr.reviews;
                    }
                    Err(err) => {
                        gh_error = Some(err.to_string());
                    }
                }
            }
            None => {
                gh_error = Some(
                    crate::forge::missing_gitlab_error(
                        detected_forge.host.clone(),
                        profile_id,
                        profile_name,
                    )
                    .to_string(),
                );
            }
        }
    } else if remote.is_some() {
        match run(
            gh,
            &top,
            &[
                "pr",
                "view",
                &branch,
                "--json",
                "number,url,state,title,baseRefName,statusCheckRollup,reviews,author,isDraft",
            ],
        )
        .await
        {
            Ok(out) if out.ok => {
                if let Some((summary, c, r)) = parse_pr_view(&out.stdout) {
                    let viewer = run(gh, &top, &["api", "user", "--jq", ".login"])
                        .await
                        .ok()
                        .filter(|o| o.ok)
                        .map(|o| o.stdout.trim().to_owned())
                        .filter(|login| !login.is_empty());
                    approvals = github_approvals(&out.stdout, viewer.as_deref());
                    existing_pr = Some(summary);
                    checks = c;
                    reviews = r;
                }
            }
            Ok(out) => {
                let text = if out.stderr.is_empty() {
                    out.stdout
                } else {
                    out.stderr
                };
                if text.contains("not logged")
                    || text.contains("auth login")
                    || text.contains("HTTP 401")
                    || text.contains("Bad credentials")
                {
                    gh_error = Some(WorktreeError::GhUnavailable.to_string());
                }
            }
            Err(WorktreeError::GitMissing) => {
                gh_error = Some(WorktreeError::GhUnavailable.to_string());
            }
            Err(err) => {
                gh_error = Some(err.to_string());
            }
        }
    }

    Ok(PrStatus {
        forge,
        branch,
        remote: remote.map(|it| noyce_core::origin::remote_without_login(&it)),
        dirty,
        existing_pr,
        approvals,
        checks,
        reviews,
        gh_error,
    })
}

/// Pushes branch and creates a PR with user-reviewed draft fields, avoiding duplicate PRs.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) async fn git_open_pr_with_draft(
    workspace: &Path,
    gh: &str,
    title: Option<&str>,
    body: Option<&str>,
    base: Option<&str>,
) -> Result<String, WorktreeError> {
    git_open_pr_as(workspace, gh, title, body, base, false).await
}

/// [`git_open_pr_with_draft`], opening the pull request as a draft when `as_draft` is set
/// (GitHub `--draft`, a `Draft:` title on GitLab, Bitbucket's draft flag).
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) async fn git_open_pr_as(
    workspace: &Path,
    gh: &str,
    title: Option<&str>,
    body: Option<&str>,
    base: Option<&str>,
    as_draft: bool,
) -> Result<String, WorktreeError> {
    git_open_pr_as_for_profile(
        workspace,
        gh,
        title,
        body,
        base,
        as_draft,
        noyce_core::profiles::DEFAULT_PROFILE_ID,
        noyce_core::profiles::DEFAULT_PROFILE_NAME,
    )
    .await
}

/// [`git_open_pr_as`] scoped strictly to `profile_id` (fail closed).
#[allow(clippy::too_many_arguments)]
pub(crate) async fn git_open_pr_as_for_profile(
    workspace: &Path,
    gh: &str,
    title: Option<&str>,
    body: Option<&str>,
    base: Option<&str>,
    as_draft: bool,
    profile_id: &str,
    profile_name: &str,
) -> Result<String, WorktreeError> {
    let status = git_pr_status_for_profile(workspace, gh, profile_id, profile_name).await?;
    if let Some(existing) = status.existing_pr
        && existing.state == "OPEN"
    {
        return Ok(existing.url);
    }
    if status.forge == crate::forge::ForgeKind::Unknown
        && let Some(err) = status.remote.as_deref().and_then(|url| {
            let saved = crate::forge::load_gitlab_config_for_profile(profile_id);
            crate::forge::gitlab_host_mismatch(url, saved.as_ref().map(|c| c.host.as_str()))
        })
    {
        return Err(WorktreeError::PullRequest(err.to_string()));
    }
    let top = PathBuf::from(git(workspace, &["rev-parse", "--show-toplevel"]).await?);
    if base
        .map(str::trim)
        .is_some_and(|base| base == status.branch)
    {
        return Err(WorktreeError::PullRequest(
            "Choose a target branch different from the source branch.".into(),
        ));
    }
    let branch = git_push(&top).await?;
    let title_trimmed = title.map(str::trim).filter(|s| !s.is_empty());
    let body_trimmed = body.map(str::trim).filter(|s| !s.is_empty());
    let base_trimmed = base.map(str::trim).filter(|s| !s.is_empty());

    if status.forge == crate::forge::ForgeKind::Gitlab {
        let remote_url = status.remote.as_deref().unwrap_or("");
        let gitlab_cfg =
            crate::forge::load_gitlab_config_for_profile(profile_id).ok_or_else(|| {
                let host = crate::forge::detect_forge(remote_url, None).host;
                let host_name = if host.is_empty() {
                    crate::forge::DEFAULT_GITLAB_HOST.to_owned()
                } else {
                    host
                };
                WorktreeError::PullRequest(
                    crate::forge::missing_gitlab_error(host_name, profile_id, profile_name)
                        .to_string(),
                )
            })?;
        let detected = crate::forge::detect_forge(remote_url, Some(&gitlab_cfg.host));
        let target = base_trimmed.unwrap_or("main");
        let gitlab_title = title_trimmed.unwrap_or(&branch);
        let gitlab_title = if as_draft && !gitlab_title.starts_with("Draft:") {
            format!("Draft: {gitlab_title}")
        } else {
            gitlab_title.to_owned()
        };
        return crate::forge::gitlab_create_mr(
            &detected.api_base,
            &detected.project_path,
            &gitlab_cfg.token,
            &branch,
            target,
            &gitlab_title,
            body_trimmed.unwrap_or(""),
        )
        .await
        .map_err(|err| {
            WorktreeError::PullRequest(format!(
                "Pushed {branch} to origin, but merge request creation failed: {err}"
            ))
        });
    }

    if status.forge == crate::forge::ForgeKind::Bitbucket {
        let cfg = crate::forge::load_bitbucket_config_for_profile(profile_id).ok_or_else(|| {
            WorktreeError::PullRequest(
                crate::forge::missing_bitbucket_error(profile_id, profile_name).to_string(),
            )
        })?;
        let remote_url = status.remote.as_deref().unwrap_or("");
        let detected = crate::forge::detect_forge(remote_url, None);
        let target = base_trimmed.unwrap_or("main");
        return crate::forge::bitbucket_create_pr_as(
            &detected.api_base,
            &detected.project_path,
            (&cfg.username, &cfg.token),
            (&branch, target),
            title_trimmed.unwrap_or(&branch),
            body_trimmed.unwrap_or(""),
            as_draft,
        )
        .await
        .map_err(|err| {
            WorktreeError::PullRequest(format!(
                "Pushed {branch} to origin, but pull request creation failed: {err}"
            ))
        });
    }

    let mut args = vec!["pr", "create", "--head", &branch];
    if as_draft {
        args.push("--draft");
    }
    if let Some(t) = title_trimmed {
        args.extend(["--title", t]);
        args.extend(["--body", body_trimmed.unwrap_or("")]);
    } else {
        args.push("--fill");
    }
    if let Some(b) = base_trimmed {
        args.extend(["--base", b]);
    }
    match run(gh, &top, &args).await {
        Ok(out) if out.ok => Ok(first_url(&out.stdout)
            .or_else(|| first_url(&out.stderr))
            .unwrap_or_else(|| out.stdout.clone())),
        Ok(out) => {
            let text = if out.stderr.is_empty() {
                out.stdout
            } else {
                out.stderr
            };
            if text.contains("not logged")
                || text.contains("auth login")
                || text.contains("HTTP 401")
            {
                Err(WorktreeError::PullRequest(format!(
                    "Pushed {branch} to origin, but PR creation failed: GitHub CLI is not signed in."
                )))
            } else if let Some(url) = first_url(&text) {
                Ok(url)
            } else {
                Err(WorktreeError::PullRequest(format!(
                    "Pushed {branch} to origin, but PR creation failed: {}",
                    last_line(&text)
                )))
            }
        }
        Err(WorktreeError::GitMissing) => Err(WorktreeError::PullRequest(format!(
            "Pushed {branch} to origin, but PR creation failed: GitHub CLI (gh) is not installed."
        ))),
        Err(error) => Err(WorktreeError::PullRequest(format!(
            "Pushed {branch} to origin, but PR creation failed: {error}"
        ))),
    }
}

fn first_url(text: &str) -> Option<String> {
    text.split_whitespace()
        .find(|word| word.starts_with("https://"))
        .map(|word| word.trim_end_matches(['.', ',', ')']).to_owned())
}

/// Merges an open Pull Request for the current branch on Bitbucket Cloud or GitHub scoped to `profile_id`.
pub(crate) async fn git_merge_pr_for_profile(
    workspace: &Path,
    gh: &str,
    pr_number: Option<u64>,
    message: Option<&str>,
    profile_id: &str,
    profile_name: &str,
) -> Result<String, WorktreeError> {
    let status = git_pr_status_for_profile(workspace, gh, profile_id, profile_name).await?;
    let pr_id = pr_number
        .or_else(|| status.existing_pr.as_ref().map(|p| p.number))
        .ok_or_else(|| {
            WorktreeError::PullRequest(
                "No open pull request was found for this branch. Create a pull request first, then try merging again.".into(),
            )
        })?;

    if status.forge == crate::forge::ForgeKind::Bitbucket {
        let cfg = crate::forge::load_bitbucket_config_for_profile(profile_id).ok_or_else(|| {
            WorktreeError::PullRequest(
                crate::forge::missing_bitbucket_error(profile_id, profile_name).to_string(),
            )
        })?;
        let remote_url = status.remote.as_deref().unwrap_or("");
        let detected = crate::forge::detect_forge(remote_url, None);
        let outcome = crate::forge::bitbucket_merge_pr(
            &detected.api_base,
            &detected.project_path,
            pr_id,
            &cfg.username,
            &cfg.token,
            message,
        )
        .await
        .map_err(|err| WorktreeError::PullRequest(err.to_string()))?;
        return Ok(match (outcome.queued, outcome.commit) {
            (true, _) => format!(
                "Merge of Bitbucket pull request #{pr_id} started. Bitbucket finishes it in the background, so reopen this panel in a moment to confirm."
            ),
            (false, Some(sha)) => format!("Merged Bitbucket pull request #{pr_id} ({sha})."),
            (false, None) => format!("Merged Bitbucket pull request #{pr_id}."),
        });
    }

    if status.forge == crate::forge::ForgeKind::Gitlab {
        return Err(WorktreeError::PullRequest(
            "Merging from Noyce is supported for GitHub and Bitbucket Cloud only, and this remote is GitLab. Merge the pull request on your forge's website instead.".into(),
        ));
    }

    let top = PathBuf::from(git(workspace, &["rev-parse", "--show-toplevel"]).await?);
    let pr_arg = pr_id.to_string();
    let out = run(gh, &top, &["pr", "merge", &pr_arg, "--merge"]).await?;
    if out.ok {
        Ok(format!("Merged pull request #{pr_id}."))
    } else {
        let text = if out.stderr.is_empty() {
            out.stdout
        } else {
            out.stderr
        };
        Err(WorktreeError::PullRequest(last_line(&text)))
    }
}

/// Marks the open pull request ready for review, or back to draft when `draft` is set, scoped to `profile_id`.
pub(crate) async fn git_ready_pr_for_profile(
    workspace: &Path,
    gh: &str,
    pr_number: Option<u64>,
    draft: bool,
    profile_id: &str,
    profile_name: &str,
) -> Result<String, WorktreeError> {
    use crate::forge::{ForgeError, ForgeKind};
    let status = git_pr_status_for_profile(workspace, gh, profile_id, profile_name).await?;
    let pr = status
        .existing_pr
        .as_ref()
        .filter(|p| p.state == "OPEN" && pr_number.is_none_or(|n| n == p.number))
        .ok_or_else(|| {
            WorktreeError::PullRequest(
                "No open pull request was found for this branch. Refresh the status, then try again.".into(),
            )
        })?;
    let id = pr.number;
    let fail = |err: ForgeError| WorktreeError::PullRequest(err.to_string());
    let remote_url = status.remote.as_deref().unwrap_or("");
    let done = if draft {
        "Moved back to draft"
    } else {
        "Marked ready for review"
    };
    match status.forge {
        ForgeKind::Bitbucket => {
            let cfg =
                crate::forge::load_bitbucket_config_for_profile(profile_id).ok_or_else(|| {
                    fail(crate::forge::missing_bitbucket_error(
                        profile_id,
                        profile_name,
                    ))
                })?;
            let detected = crate::forge::detect_forge(remote_url, None);
            crate::forge::bitbucket_set_draft(
                &detected.api_base,
                &detected.project_path,
                id,
                &cfg.username,
                &cfg.token,
                draft,
            )
            .await
            .map_err(fail)?;
        }
        ForgeKind::Gitlab => {
            let cfg =
                crate::forge::load_gitlab_config_for_profile(profile_id).ok_or_else(|| {
                    fail(crate::forge::missing_gitlab_error(
                        crate::forge::detect_forge(remote_url, None).host,
                        profile_id,
                        profile_name,
                    ))
                })?;
            let detected = crate::forge::detect_forge(remote_url, Some(&cfg.host));
            crate::forge::gitlab_set_draft(
                &detected.api_base,
                &detected.project_path,
                id,
                &cfg.token,
                draft,
            )
            .await
            .map_err(fail)?;
        }
        _ => {
            let top = PathBuf::from(git(workspace, &["rev-parse", "--show-toplevel"]).await?);
            let arg = id.to_string();
            let mut args = vec!["pr", "ready", arg.as_str()];
            if draft {
                args.push("--undo");
            }
            let out = run(gh, &top, &args).await?;
            if !out.ok {
                let text = if out.stderr.is_empty() {
                    out.stdout
                } else {
                    out.stderr
                };
                return Err(fail(crate::forge::github_approval_error(&text)));
            }
        }
    }
    Ok(format!("{done}: #{id}."))
}

/// Approves, or with `revoke` withdraws approval of, the open pull request for the current branch scoped to `profile_id`.
pub(crate) async fn git_approve_pr_for_profile(
    workspace: &Path,
    gh: &str,
    pr_number: Option<u64>,
    revoke: bool,
    profile_id: &str,
    profile_name: &str,
) -> Result<String, WorktreeError> {
    use crate::forge::{ForgeError, ForgeKind};
    let status = git_pr_status_for_profile(workspace, gh, profile_id, profile_name).await?;
    let pr = status
        .existing_pr
        .as_ref()
        .filter(|p| pr_number.is_none_or(|n| n == p.number))
        .ok_or_else(|| {
            WorktreeError::PullRequest(
                "No open pull request was found for this branch. Create or refresh the pull request, then try again.".into(),
            )
        })?;
    if pr.state != "OPEN" {
        return Err(WorktreeError::PullRequest(
            "This pull request is no longer open, and approvals only apply to open work. Refresh the status, or reopen it on your forge if it needs another review.".into(),
        ));
    }
    let id = pr.number;
    let fail = |err: ForgeError| WorktreeError::PullRequest(err.to_string());
    let remote_url = status.remote.as_deref().unwrap_or("");
    let verb = if revoke {
        "Removed your approval from"
    } else {
        "Approved"
    };
    match status.forge {
        ForgeKind::Bitbucket => {
            let cfg =
                crate::forge::load_bitbucket_config_for_profile(profile_id).ok_or_else(|| {
                    fail(crate::forge::missing_bitbucket_error(
                        profile_id,
                        profile_name,
                    ))
                })?;
            let detected = crate::forge::detect_forge(remote_url, None);
            crate::forge::bitbucket_approve_pr(
                &detected.api_base,
                &detected.project_path,
                id,
                &cfg.username,
                &cfg.token,
                revoke,
            )
            .await
            .map_err(fail)?;
            Ok(format!("{verb} Bitbucket pull request #{id}."))
        }
        ForgeKind::Gitlab => {
            let cfg =
                crate::forge::load_gitlab_config_for_profile(profile_id).ok_or_else(|| {
                    fail(crate::forge::missing_gitlab_error(
                        crate::forge::detect_forge(remote_url, None).host,
                        profile_id,
                        profile_name,
                    ))
                })?;
            let detected = crate::forge::detect_forge(remote_url, Some(&cfg.host));
            crate::forge::gitlab_approve_mr(
                &detected.api_base,
                &detected.project_path,
                id,
                &cfg.token,
                revoke,
            )
            .await
            .map_err(fail)?;
            Ok(format!("{verb} GitLab merge request !{id}."))
        }
        _ if revoke => Err(fail(crate::forge::github_unapprove_unsupported())),
        _ => {
            let top = PathBuf::from(git(workspace, &["rev-parse", "--show-toplevel"]).await?);
            let arg = id.to_string();
            let out = run(gh, &top, &["pr", "review", &arg, "--approve"]).await?;
            if out.ok {
                Ok(format!("Approved pull request #{id}."))
            } else {
                let text = if out.stderr.is_empty() {
                    out.stdout
                } else {
                    out.stderr
                };
                Err(fail(crate::forge::github_approval_error(&text)))
            }
        }
    }
}

/// Pushes the session branch (never forced) and opens a pull request with `gh` or Bitbucket API.
/// Returns the pull request URL. The worktree stays in place.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) async fn open_pr(record: &WorktreeRecord, gh: &str) -> Result<String, WorktreeError> {
    open_pr_for_profile(
        record,
        gh,
        noyce_core::profiles::DEFAULT_PROFILE_ID,
        noyce_core::profiles::DEFAULT_PROFILE_NAME,
    )
    .await
}

/// [`open_pr`] scoped strictly to `profile_id` (fail closed).
pub(crate) async fn open_pr_for_profile(
    record: &WorktreeRecord,
    gh: &str,
    profile_id: &str,
    profile_name: &str,
) -> Result<String, WorktreeError> {
    open_pr_using_in_profile(
        record,
        gh,
        crate::forge::load_gitlab_config_for_profile(profile_id).as_ref(),
        profile_id,
        profile_name,
    )
    .await
}

/// [`open_pr`] with the saved GitLab settings passed in, so tests never read the real file.
#[cfg_attr(not(test), allow(dead_code))]
async fn open_pr_using(
    record: &WorktreeRecord,
    gh: &str,
    gitlab: Option<&crate::forge::GitLabConfig>,
) -> Result<String, WorktreeError> {
    open_pr_using_in_profile(
        record,
        gh,
        gitlab,
        noyce_core::profiles::DEFAULT_PROFILE_ID,
        noyce_core::profiles::DEFAULT_PROFILE_NAME,
    )
    .await
}

async fn open_pr_using_in_profile(
    record: &WorktreeRecord,
    gh: &str,
    gitlab: Option<&crate::forge::GitLabConfig>,
    profile_id: &str,
    profile_name: &str,
) -> Result<String, WorktreeError> {
    let path = Path::new(&record.path);
    let remote = git(path, &["remote", "get-url", "origin"]).await.ok();
    if let Some(ref remote_url) = remote {
        let gitlab_host = gitlab.map(|c| c.host.as_str());
        if let Some(err) = crate::forge::gitlab_host_mismatch(remote_url, gitlab_host) {
            return Err(WorktreeError::PullRequest(err.to_string()));
        }
        let detected = crate::forge::detect_forge(remote_url, gitlab_host);
        if detected.kind == crate::forge::ForgeKind::Gitlab {
            let cfg = gitlab.ok_or_else(|| {
                WorktreeError::PullRequest(
                    crate::forge::missing_gitlab_error(
                        detected.host.clone(),
                        profile_id,
                        profile_name,
                    )
                    .to_string(),
                )
            })?;
            commit_all(record).await?;
            if commits_ahead(record).await? == 0 {
                return Err(WorktreeError::PullRequest(
                    "this worktree has no changes yet".into(),
                ));
            }
            git(path, &["push", "-u", "origin", &record.branch]).await?;
            return crate::forge::gitlab_create_mr(
                &detected.api_base,
                &detected.project_path,
                &cfg.token,
                &record.branch,
                &record.base_branch,
                &record.branch,
                "",
            )
            .await
            .map_err(|err| {
                WorktreeError::PullRequest(format!(
                    "pushed {} to origin, but merge request creation failed: {err}",
                    record.branch
                ))
            });
        }
        if detected.kind == crate::forge::ForgeKind::Bitbucket {
            let cfg =
                crate::forge::load_bitbucket_config_for_profile(profile_id).ok_or_else(|| {
                    WorktreeError::PullRequest(
                        crate::forge::missing_bitbucket_error(profile_id, profile_name).to_string(),
                    )
                })?;
            commit_all(record).await?;
            if commits_ahead(record).await? == 0 {
                return Err(WorktreeError::PullRequest(
                    "this worktree has no changes yet".into(),
                ));
            }
            git(path, &["push", "-u", "origin", &record.branch]).await?;
            return crate::forge::bitbucket_create_pr(
                &detected.api_base,
                &detected.project_path,
                &cfg.username,
                &cfg.token,
                &record.branch,
                &record.base_branch,
                &record.branch,
                "",
            )
            .await
            .map_err(|err| WorktreeError::PullRequest(err.to_string()));
        }
    }
    let ready = match run(gh, path, &["auth", "status"]).await {
        Ok(out) => out.ok,
        Err(WorktreeError::GitMissing) => false,
        Err(error) => return Err(error),
    };
    if !ready {
        return Err(WorktreeError::GhUnavailable);
    }
    if !git_succeeds(path, &["remote", "get-url", "origin"]).await? {
        return Err(WorktreeError::NoRemote);
    }
    commit_all(record).await?;
    if commits_ahead(record).await? == 0 {
        return Err(WorktreeError::PullRequest(
            "this worktree has no changes yet".into(),
        ));
    }
    git(path, &["push", "-u", "origin", &record.branch]).await?;
    let created = run(
        gh,
        path,
        &[
            "pr",
            "create",
            "--fill",
            "--base",
            &record.base_branch,
            "--head",
            &record.branch,
        ],
    )
    .await?;
    let text = format!("{}\n{}", created.stdout, created.stderr);
    match (created.ok, first_url(&text)) {
        (true, Some(url)) => Ok(url),
        (false, Some(url)) if text.contains("already exists") => Ok(url),
        _ => Err(WorktreeError::PullRequest(last_line(&text))),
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

    /// File contents with line endings normalised, since git may write CRLF on Windows.
    fn text(path: &Path) -> String {
        std::fs::read_to_string(path)
            .expect("read")
            .lines()
            .map(|line| format!("{line}\n"))
            .collect()
    }

    fn repo() -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("repo");
        sh(dir.path(), &["init", "-q", "-b", "main"]);
        sh(dir.path(), &["config", "user.email", "t@example.com"]);
        sh(dir.path(), &["config", "user.name", "Test"]);
        sh(dir.path(), &["config", "commit.gpgsign", "false"]);
        std::fs::create_dir_all(dir.path().join("src")).expect("src");
        std::fs::write(dir.path().join("a.txt"), "one\n").expect("a");
        std::fs::write(dir.path().join(".gitignore"), "target/\n").expect("ignore");
        std::fs::write(dir.path().join("src/lib.rs"), "fn a() {}\n").expect("lib");
        sh(dir.path(), &["add", "-A"]);
        sh(dir.path(), &["commit", "-q", "-m", "init"]);
        dir
    }

    #[tokio::test]
    async fn orphan_cleanup_preserves_unknown_merge_status_even_with_merged_upstream() {
        let dir = repo();
        sh(dir.path(), &["branch", "orch/test"]);
        sh(
            dir.path(),
            &["branch", "--set-upstream-to=main", "orch/test"],
        );
        sh(dir.path(), &["symbolic-ref", "HEAD", "refs/heads/missing"]);
        assert_eq!(
            branch_unmerged_commits(dir.path(), "orch/test", "HEAD").await,
            None
        );
        let result = prune_orch_branch(dir.path(), "orch/test", false).await;
        assert!(!result.branch_deleted);
        assert!(result.kept_unmerged);
        sh(
            dir.path(),
            &["show-ref", "--verify", "refs/heads/orch/test"],
        );
    }

    #[tokio::test]
    async fn tracked_upstream_refuses_remotes_and_refs_git_would_read_as_options() {
        let dir = repo();
        sh(dir.path(), &["config", "branch.main.remote", "-oops"]);
        sh(
            dir.path(),
            &["config", "branch.main.merge", "refs/heads/main"],
        );
        let error = super::tracked_upstream(dir.path(), "main")
            .await
            .expect_err("option-like remote");
        assert!(error.to_string().contains("cannot read"), "{error}");

        sh(dir.path(), &["config", "branch.main.remote", "origin"]);
        sh(
            dir.path(),
            &["config", "branch.main.merge", "--upload-pack=x"],
        );
        let error = super::tracked_upstream(dir.path(), "main")
            .await
            .expect_err("ref outside refs/heads");
        assert!(error.to_string().contains("cannot read"), "{error}");
    }

    #[tokio::test]
    async fn discard_refuses_records_that_point_outside_the_managed_folder() {
        let root = tempfile::tempdir().expect("root");
        let victim = tempfile::tempdir().expect("victim");
        std::fs::write(victim.path().join("keep.txt"), "keep").expect("file");
        let record = WorktreeRecord {
            session_id: "s1".into(),
            repo: victim.path().to_string_lossy().into_owned(),
            path: victim.path().to_string_lossy().into_owned(),
            cwd: victim.path().to_string_lossy().into_owned(),
            branch: "noyce/s1".into(),
            base_branch: "main".into(),
            base_commit: "0".repeat(40),
            created_at: String::new(),
            owner_kind: None,
            archived: false,
        };
        assert!(discard(root.path(), &record).await.is_err());
        assert!(victim.path().join("keep.txt").exists());
        let same_branch = WorktreeRecord {
            path: root
                .path()
                .join("checkouts")
                .join("s1")
                .to_string_lossy()
                .into_owned(),
            branch: "main".into(),
            ..record
        };
        assert!(discard(root.path(), &same_branch).await.is_err());
    }

    #[tokio::test]
    async fn create_makes_a_managed_checkout_on_its_own_branch() {
        let repo = repo();
        let root = tempfile::tempdir().expect("root");
        let record = create(root.path(), repo.path(), "claude-1", None)
            .await
            .expect("create");
        assert_eq!(record.branch, "noyce/claude-1");
        assert_eq!(record.base_branch, "main");
        assert_eq!(record.base_commit, sh(repo.path(), &["rev-parse", "HEAD"]));
        let path = PathBuf::from(&record.path);
        assert!(path.starts_with(root.path().join("checkouts")));
        assert!(path.join("a.txt").is_file());
        assert_eq!(
            sh(&path, &["symbolic-ref", "--short", "HEAD"]),
            record.branch
        );
        assert_eq!(load_record(root.path(), "claude-1"), Some(record));
        // The original checkout is untouched.
        assert_eq!(
            sh(repo.path(), &["symbolic-ref", "--short", "HEAD"]),
            "main"
        );
    }

    #[tokio::test]
    async fn create_starts_the_agent_in_the_chosen_subfolder() {
        let repo = repo();
        let root = tempfile::tempdir().expect("root");
        let record = create(
            root.path(),
            &repo.path().join("src"),
            "codex-1",
            Some("feature/x"),
        )
        .await
        .expect("create");
        assert_eq!(record.branch, "feature/x");
        assert!(Path::new(&record.cwd).ends_with("src"));
        assert!(Path::new(&record.cwd).starts_with(&record.path));
    }

    #[test]
    fn only_a_folder_in_no_repository_at_all_is_plain() {
        let root = tempfile::tempdir().expect("root");
        let made = |name: &str| {
            let folder = root.path().join(name);
            std::fs::create_dir_all(&folder).expect("folder");
            folder
        };
        assert!(is_plain_folder(&made("notes/deeper")));
        assert!(!is_plain_folder(&root.path().join("not there")));
        // In a repository, and anywhere below it.
        made("project/.git");
        assert!(!is_plain_folder(&root.path().join("project")));
        assert!(!is_plain_folder(&made("project/src/app")));
        // A worktree or submodule has a file, and a damaged one is still a repository.
        std::fs::write(made("tree").join(".git"), "gitdir: gone").expect("file");
        assert!(!is_plain_folder(&root.path().join("tree")));
        // One without a work tree.
        std::fs::write(made("bare/objects").join("../HEAD"), "ref: x").expect("head");
        assert!(!is_plain_folder(&root.path().join("bare")));
    }

    #[test]
    fn only_gits_own_answer_means_a_detached_head_or_no_repository() {
        let out = |code: Option<i32>, stderr: &str| {
            Ok(Output {
                ok: code == Some(0),
                code,
                stdout: String::new(),
                stderr: stderr.to_owned(),
            })
        };
        let detached = |ran| answer(ran, NO_BRANCH, WorktreeError::DetachedHead).unwrap_err();
        assert!(matches!(
            detached(out(Some(1), "")),
            WorktreeError::DetachedHead
        ));
        for (ran, says) in [
            (out(Some(1), "The system is out of memory"), "out of memory"),
            (
                out(Some(128), "fatal: unable to read HEAD"),
                "unable to read",
            ),
            (out(Some(-1), ""), "command failed"),
            (out(None, ""), "did not answer"),
            (Err(WorktreeError::NoAnswer("too slow".into())), "too slow"),
        ] {
            assert!(!settled(&ran, NO_BRANCH), "asked once more: {says}");
            let error = detached(ran).to_string();
            assert!(
                error.contains(says) && !error.contains("detached"),
                "{error}"
            );
        }
        let top = |ran| answer(ran, FATAL, WorktreeError::NotGit).unwrap_err();
        assert!(settled(
            &out(Some(128), "fatal: not a git repository"),
            FATAL
        ));
        assert!(matches!(
            top(out(Some(128), "fatal: not a git repository")),
            WorktreeError::NotGit
        ));
        assert!(matches!(top(out(None, "")), WorktreeError::NoAnswer(_)));
        assert!(matches!(top(out(Some(-1), "")), WorktreeError::Git(_)));
    }

    #[tokio::test]
    async fn create_refuses_bad_input_without_changing_the_repository() {
        let repo = repo();
        let root = tempfile::tempdir().expect("root");
        for bad in ["bad name", "-x", "a..b", "x.lock", &"y".repeat(200)] {
            assert!(
                matches!(
                    create(root.path(), repo.path(), "s1", Some(bad)).await,
                    Err(WorktreeError::InvalidBranch(_))
                ),
                "{bad}"
            );
        }
        assert!(matches!(
            create(root.path(), repo.path(), "s1", Some("main")).await,
            Err(WorktreeError::BranchExists(_))
        ));
        let plain = tempfile::tempdir().expect("plain");
        assert!(matches!(
            create(root.path(), plain.path(), "s2", None).await,
            Err(WorktreeError::NotGit)
        ));
        let empty = tempfile::tempdir().expect("empty");
        sh(empty.path(), &["init", "-q"]);
        assert!(matches!(
            create(root.path(), empty.path(), "s3", None).await,
            Err(WorktreeError::NoCommits)
        ));
        sh(repo.path(), &["checkout", "-q", "--detach"]);
        assert!(matches!(
            create(root.path(), repo.path(), "s4", None).await,
            Err(WorktreeError::DetachedHead)
        ));
        assert!(record_index(root.path()).is_empty());
        assert!(!root.path().join("checkouts").join("s1").join("x").exists());
    }

    async fn worked(repo: &Path, root: &Path, id: &str) -> WorktreeRecord {
        let record = create(root, repo, id, None).await.expect("create");
        let path = PathBuf::from(&record.path);
        std::fs::write(path.join("new.txt"), "agent work\n").expect("new");
        std::fs::write(path.join("a.txt"), "one\ntwo\n").expect("edit");
        std::fs::create_dir_all(path.join("target/debug")).expect("target");
        std::fs::write(path.join("target/debug/big.bin"), vec![0u8; 4096]).expect("bin");
        record
    }

    #[tokio::test]
    async fn merge_saves_work_merges_into_base_and_cleans_up_everything() {
        let repo = repo();
        let root = tempfile::tempdir().expect("root");
        let before = sh(repo.path(), &["rev-parse", "HEAD"]);
        let record = worked(repo.path(), root.path(), "claude-2").await;
        let merged = merge(root.path(), &record).await.expect("merge");
        assert_eq!(merged.base_branch, "main");
        assert!(merged.cleanup_warning.is_none());
        let head = sh(repo.path(), &["rev-parse", "HEAD"]);
        assert_eq!(merged.commit.as_deref(), Some(head.as_str()));
        // History is preserved: the previous tip is an ancestor, nothing was rewritten.
        sh(
            repo.path(),
            &["merge-base", "--is-ancestor", &before, "HEAD"],
        );
        assert_eq!(text(&repo.path().join("new.txt")), "agent work\n");
        assert_eq!(text(&repo.path().join("a.txt")), "one\ntwo\n");
        assert!(
            !repo.path().join("target").exists(),
            "build output must not be committed"
        );
        assert!(
            !Path::new(&record.path).exists(),
            "worktree and target/ removed"
        );
        assert!(!Path::new(&record.path).parent().expect("parent").exists());
        assert!(sh(repo.path(), &["branch", "--list", &record.branch]).is_empty());
        assert!(!sh(repo.path(), &["worktree", "list"]).contains("checkouts"));
        assert!(load_record(root.path(), "claude-2").is_none());
    }

    #[tokio::test]
    async fn merge_with_no_changes_just_cleans_up() {
        let repo = repo();
        let root = tempfile::tempdir().expect("root");
        let record = create(root.path(), repo.path(), "codex-2", None)
            .await
            .expect("create");
        let mut ports = noyce_store::WorktreePorts::open(root.path()).expect("port store");
        let range = ports.allocate(&record.session_id).expect("worktree range");
        let merged = merge(root.path(), &record).await.expect("merge");
        assert!(merged.commit.is_none());
        assert!(!Path::new(&record.path).exists());
        assert!(sh(repo.path(), &["branch", "--list", &record.branch]).is_empty());
        assert_eq!(
            ports.allocate("next-worktree").expect("released range"),
            range
        );
    }

    #[tokio::test]
    async fn merge_refuses_unsafe_repository_state_and_keeps_the_worktree() {
        let repo = repo();
        let root = tempfile::tempdir().expect("root");
        let record = worked(repo.path(), root.path(), "claude-3").await;
        // Original checkout on another branch: never switched for the user.
        sh(repo.path(), &["checkout", "-q", "-b", "other"]);
        assert!(matches!(
            merge(root.path(), &record).await,
            Err(WorktreeError::BaseNotCheckedOut { .. })
        ));
        assert_eq!(
            sh(repo.path(), &["symbolic-ref", "--short", "HEAD"]),
            "other"
        );
        // On the base branch but with uncommitted tracked changes.
        sh(repo.path(), &["checkout", "-q", "main"]);
        std::fs::write(repo.path().join("a.txt"), "dirty\n").expect("dirty");
        assert!(matches!(
            merge(root.path(), &record).await,
            Err(WorktreeError::DirtyRepo { .. })
        ));
        assert_eq!(
            std::fs::read_to_string(repo.path().join("a.txt")).expect("a"),
            "dirty\n"
        );
        assert!(Path::new(&record.path).is_dir());
        assert!(load_record(root.path(), "claude-3").is_some());
    }

    #[tokio::test]
    async fn merge_conflict_keeps_the_merge_to_abort_or_continue() {
        let repo = repo();
        let root = tempfile::tempdir().expect("root");
        let record = create(root.path(), repo.path(), "claude-4", None)
            .await
            .expect("create");
        std::fs::write(Path::new(&record.path).join("a.txt"), "from agent\n").expect("agent");
        std::fs::write(repo.path().join("a.txt"), "from user\n").expect("user");
        sh(repo.path(), &["commit", "-q", "-am", "user edit"]);
        let tip = sh(repo.path(), &["rev-parse", "HEAD"]);
        let error = merge(root.path(), &record).await.expect_err("conflict");
        assert!(
            matches!(&error, WorktreeError::Conflicts { files, base, .. } if files.contains("a.txt") && base == "main"),
            "{error}"
        );
        assert!(error.to_string().contains("Continue"), "{error}");
        // The merge is kept so it can be finished; nothing was committed yet.
        assert_eq!(sh(repo.path(), &["rev-parse", "HEAD"]), tip);
        let state = crate::git_actions::repo_state(repo.path())
            .await
            .expect("state");
        assert_eq!(state.operation, Some("merge"));
        assert_eq!(state.conflicted, vec!["a.txt".to_owned()]);
        assert!(Path::new(&record.path).is_dir());

        // Abort puts the base branch back exactly as it was.
        crate::git_actions::abort_operation(repo.path())
            .await
            .expect("abort");
        assert_eq!(sh(repo.path(), &["rev-parse", "HEAD"]), tip);
        assert!(
            sh(
                repo.path(),
                &["status", "--porcelain", "--untracked-files=no"]
            )
            .is_empty()
        );
        assert_eq!(text(&repo.path().join("a.txt")), "from user\n");

        // Merge again, resolve, continue: the merge commit lands and a second merge cleans up.
        merge(root.path(), &record)
            .await
            .expect_err("conflict again");
        let refused = crate::git_actions::continue_operation(repo.path())
            .await
            .expect_err("markers left");
        assert_eq!(refused.code, "conflicts", "{}", refused.message);
        std::fs::write(repo.path().join("a.txt"), "from both\n").expect("resolve");
        crate::git_actions::continue_operation(repo.path())
            .await
            .expect("continue");
        let parents = sh(repo.path(), &["rev-list", "--parents", "-n", "1", "HEAD"]);
        assert_eq!(
            parents.split_whitespace().count(),
            3,
            "merge commit: {parents}"
        );
        let merged = merge(root.path(), &record).await.expect("finish");
        assert!(merged.commit.is_some());
        assert!(!Path::new(&record.path).exists());
        assert_eq!(text(&repo.path().join("a.txt")), "from both\n");
    }

    #[tokio::test]
    async fn discard_removes_checkout_build_dirs_and_branch_but_not_base() {
        let repo = repo();
        let root = tempfile::tempdir().expect("root");
        let before = sh(repo.path(), &["rev-parse", "HEAD"]);
        let record = worked(repo.path(), root.path(), "gemini-1").await;
        discard(root.path(), &record).await.expect("discard");
        assert!(!Path::new(&record.path).exists());
        assert!(sh(repo.path(), &["branch", "--list", &record.branch]).is_empty());
        assert_eq!(sh(repo.path(), &["rev-parse", "HEAD"]), before);
        assert!(!repo.path().join("new.txt").exists());
        assert!(load_record(root.path(), "gemini-1").is_none());
    }

    #[tokio::test]
    async fn diff_base_identifies_worktree_paths_only() {
        let repo = repo();
        let root = tempfile::tempdir().expect("root");
        let record = create(root.path(), repo.path(), "claude-5", None)
            .await
            .expect("create");
        assert_eq!(
            diff_base(root.path(), Path::new(&record.path)),
            Some(record.base_commit.clone())
        );
        assert_eq!(
            diff_base(root.path(), &Path::new(&record.path).join("src")),
            Some(record.base_commit)
        );
        assert_eq!(diff_base(root.path(), repo.path()), None);
    }

    #[tokio::test]
    async fn abort_launch_rolls_everything_back() {
        let repo = repo();
        let root = tempfile::tempdir().expect("root");
        let record = create(root.path(), repo.path(), "claude-6", None)
            .await
            .expect("create");
        abort_launch(root.path(), &record).await;
        assert!(!Path::new(&record.path).exists());
        assert!(sh(repo.path(), &["branch", "--list", &record.branch]).is_empty());
        assert!(record_index(root.path()).is_empty());
    }

    fn fake_gh(dir: &Path, ready: bool) -> String {
        #[cfg(windows)]
        {
            let path = dir.join("gh.cmd");
            let script = format!(
                "@echo off\r\nif \"%1\"==\"auth\" exit /b {}\r\necho https://github.com/o/r/pull/7\r\n",
                i32::from(!ready)
            );
            std::fs::write(&path, script).expect("gh");
            path.to_string_lossy().into_owned()
        }
        #[cfg(not(windows))]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let path = dir.join("gh");
            let script = format!(
                "#!/bin/sh\nif [ \"$1\" = auth ]; then exit {}; fi\necho https://github.com/o/r/pull/7\n",
                i32::from(!ready)
            );
            std::fs::write(&path, script).expect("gh");
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
            path.to_string_lossy().into_owned()
        }
    }

    #[tokio::test]
    async fn open_pr_needs_gh_and_a_remote_then_pushes_without_force() {
        let repo = repo();
        let root = tempfile::tempdir().expect("root");
        let record = worked(repo.path(), root.path(), "claude-7").await;
        let tools = tempfile::tempdir().expect("tools");
        // gh missing or signed out: clear error, nothing pushed, nothing committed. A full
        // path, so a PATH entry the machine cannot read (a dead WSL `/mnt/c`) cannot change it.
        let missing = tools.path().join("noyce-no-such-gh-binary");
        assert!(matches!(
            open_pr(&record, &missing.to_string_lossy()).await,
            Err(WorktreeError::GhUnavailable)
        ));
        let signed_out = fake_gh(tools.path(), false);
        assert!(matches!(
            open_pr(&record, &signed_out).await,
            Err(WorktreeError::GhUnavailable)
        ));
        let gh = fake_gh(tools.path(), true);
        assert!(matches!(
            open_pr(&record, &gh).await,
            Err(WorktreeError::NoRemote)
        ));
        // With a remote it commits the work, pushes the branch and returns the URL.
        let remote = tempfile::tempdir().expect("remote");
        sh(remote.path(), &["init", "-q", "--bare"]);
        sh(
            repo.path(),
            &["remote", "add", "origin", &remote.path().to_string_lossy()],
        );
        let url = open_pr(&record, &gh).await.expect("pr");
        assert_eq!(url, "https://github.com/o/r/pull/7");
        assert!(!sh(remote.path(), &["branch", "--list", &record.branch]).is_empty());
        // The worktree is kept for further work.
        assert!(Path::new(&record.path).is_dir());
        assert!(sh(Path::new(&record.path), &["status", "--porcelain"]).is_empty());
    }

    #[tokio::test]
    async fn open_pr_on_gitlab_opens_a_merge_request_instead_of_calling_gh() {
        use axum::{Json, Router, extract::Path as UrlPath, http::HeaderMap, routing::post};
        use std::sync::{Arc, Mutex as StdMutex};
        let seen: Arc<StdMutex<Vec<(String, String, serde_json::Value)>>> = Arc::default();
        let log = Arc::clone(&seen);
        let app = Router::new().route(
            "/api/v4/projects/{id}/merge_requests",
            post(
                move |UrlPath(id): UrlPath<String>, headers: HeaderMap, Json(body): Json<serde_json::Value>| {
                    let log = Arc::clone(&log);
                    async move {
                        let token = headers
                            .get("PRIVATE-TOKEN")
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or_default()
                            .to_owned();
                        log.lock().expect("log").push((id, token, body));
                        (
                            axum::http::StatusCode::CREATED,
                            Json(serde_json::json!({"web_url": "https://git.example/team/app/-/merge_requests/5"})),
                        )
                    }
                },
            ),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let repo = repo();
        let root = tempfile::tempdir().expect("root");
        let record = worked(repo.path(), root.path(), "codex-11").await;
        // Fetch from the mock GitLab address, push into a local bare repository.
        let pushed = tempfile::tempdir().expect("remote");
        sh(pushed.path(), &["init", "-q", "--bare"]);
        sh(
            repo.path(),
            &[
                "remote",
                "add",
                "origin",
                &format!("http://{addr}/team/app.git"),
            ],
        );
        sh(
            repo.path(),
            &[
                "remote",
                "set-url",
                "--push",
                "origin",
                &pushed.path().to_string_lossy(),
            ],
        );
        let no_gh = "noyce-no-such-gh-binary";

        // A GitLab host saved for another server is named, and nothing is pushed.
        let other = crate::forge::GitLabConfig {
            host: "gitlab.other.example".into(),
            token: "glpat-other".into(),
        };
        let mismatch = open_pr_using(&record, no_gh, Some(&other))
            .await
            .expect_err("host mismatch");
        let text = mismatch.to_string();
        assert!(
            text.contains(&addr.to_string()) && text.contains("gitlab.other.example"),
            "{text}"
        );
        assert!(sh(pushed.path(), &["branch", "--list", &record.branch]).is_empty());

        // With the matching host it pushes and opens a merge request into the base branch.
        let cfg = crate::forge::GitLabConfig {
            host: format!("http://{addr}"),
            token: "glpat-right".into(),
        };
        let url = open_pr_using(&record, no_gh, Some(&cfg))
            .await
            .expect("merge request");
        assert_eq!(url, "https://git.example/team/app/-/merge_requests/5");
        assert!(!sh(pushed.path(), &["branch", "--list", &record.branch]).is_empty());
        let calls = seen.lock().expect("log").clone();
        assert_eq!(calls.len(), 1);
        let (id, token, body) = &calls[0];
        assert_eq!(id, "team/app");
        assert_eq!(token, "glpat-right");
        assert_eq!(body["source_branch"], record.branch.as_str());
        assert_eq!(body["target_branch"], "main");
    }

    #[test]
    fn first_url_finds_the_pull_request_link() {
        assert_eq!(
            first_url("Creating pull request\nhttps://github.com/o/r/pull/9\n").as_deref(),
            Some("https://github.com/o/r/pull/9")
        );
        assert_eq!(first_url("nothing here"), None);
    }

    #[test]
    fn records_reject_path_like_session_ids() {
        let root = tempfile::tempdir().expect("root");
        assert!(load_record(root.path(), "../etc").is_none());
        assert!(load_record(root.path(), "").is_none());
        assert!(!valid_session_id(".hidden"));
        assert!(valid_session_id("claude-123"));
    }

    #[tokio::test]
    async fn competing_creates_serialize_and_reject_duplicate() {
        let repo = repo();
        let root = tempfile::tempdir().expect("root");
        let (first, second) = tokio::join!(
            create(root.path(), repo.path(), "race-1", Some("feat/race")),
            create(root.path(), repo.path(), "race-1", Some("feat/race")),
        );
        assert!(
            first.is_ok() ^ second.is_ok(),
            "exactly one create must win"
        );
        let err = first.err().or_else(|| second.err()).expect("loser error");
        assert!(matches!(
            err,
            WorktreeError::AlreadyExists(_) | WorktreeError::BranchExists(_)
        ));
    }

    #[tokio::test]
    async fn linked_checkout_and_unrelated_worktrees_are_preserved() {
        let main_repo = repo();
        let linked = tempfile::tempdir().expect("linked");
        let linked_path = linked.path().join("linked-wt");
        sh(
            main_repo.path(),
            &[
                "worktree",
                "add",
                "-b",
                "feat/linked",
                &linked_path.to_string_lossy(),
            ],
        );
        let unrelated = tempfile::tempdir().expect("unrelated");
        let unrelated_path = unrelated.path().join("keep-me");
        sh(
            main_repo.path(),
            &[
                "worktree",
                "add",
                "-b",
                "feat/unrelated",
                &unrelated_path.to_string_lossy(),
            ],
        );
        let root = tempfile::tempdir().expect("root");
        let record = create(root.path(), &linked_path, "linked-1", None)
            .await
            .expect("create from linked checkout");
        assert_eq!(record.base_branch, "feat/linked");
        discard(root.path(), &record).await.expect("discard");
        assert!(linked_path.is_dir());
        assert!(unrelated_path.is_dir());
    }

    /// A project used from Windows and from WSL has worktrees of both, and neither finds a folder
    /// at the paths of the other. Removing one worktree made Git forget all of the other system.
    #[tokio::test]
    async fn removing_a_worktree_keeps_the_ones_another_system_made() {
        let repo = repo();
        let theirs = tempfile::tempdir().expect("theirs");
        let folder = theirs.path().join("theirs").to_string_lossy().into_owned();
        sh(repo.path(), &["worktree", "add", "-b", "theirs", &folder]);
        let known = repo.path().join(".git/worktrees");
        std::fs::write(
            known.join("theirs/gitdir"),
            "/on/another/system/theirs/.git\n",
        )
        .expect("their path");
        let left = || {
            let entries = std::fs::read_dir(&known).map(|it| it.flatten().collect());
            let entries: Vec<std::fs::DirEntry> = entries.unwrap_or_default();
            let names = entries.iter().map(|it| it.file_name());
            names.collect::<Vec<_>>()
        };
        let root = tempfile::tempdir().expect("root");
        let made = async |id: &str| {
            let made = create(root.path(), repo.path(), id, None).await;
            made.expect("create")
        };
        let gone = |record: &WorktreeRecord| {
            let own = Path::new(&record.path).parent().expect("own folder");
            std::fs::remove_dir_all(own).expect("deleted outside Noyce");
        };

        let record = made("discarded").await;
        discard(root.path(), &record).await.expect("discard");
        assert_eq!(left(), ["theirs"], "discarded");

        let record = made("cleaned").await;
        gone(&record);
        let done = cleanup_worker_worktree(root.path(), &record, true).await;
        assert!(done.expect("clean up").warning.is_none());
        assert_eq!(
            left(),
            ["theirs"],
            "cleaned up after its folder was deleted"
        );

        let record = made("recovered").await;
        gone(&record);
        let now = recover(root.path(), &record).await.expect("recover");
        assert!(now.is_none());
        assert_eq!(left(), ["theirs"], "looked at after its folder was deleted");

        // Git resolved a link or a short name that Noyce kept.
        let mut record = made("linked").await;
        gone(&record);
        let name = Path::new(&record.path).file_name().expect("name");
        let linked = Path::new("/a link to").join("linked").join(name);
        record.path = linked.to_string_lossy().into_owned();
        let now = recover(root.path(), &record).await.expect("recover");
        assert!(now.is_none());
        assert_eq!(left(), ["theirs"], "known to Git by another path");
    }

    #[tokio::test]
    async fn inspect_archive_and_recover_handle_outside_app_changes() {
        let repo = repo();
        let root = tempfile::tempdir().expect("root");
        let record = create(root.path(), repo.path(), "rec-1", None)
            .await
            .expect("create");
        std::fs::write(Path::new(&record.path).join("dirty.txt"), "wip").expect("write");
        let status = inspect(&record).await;
        assert!(status.exists && status.dirty && !status.branch_changed);

        let archived = archive(root.path(), &record).expect("archive");
        assert!(archived.archived);
        assert!(Path::new(&record.path).is_dir());

        sh(
            Path::new(&record.path),
            &["checkout", "-b", "outside/branch"],
        );
        let changed = inspect(&archived).await;
        assert!(changed.branch_changed);
        assert_eq!(changed.branch, "outside/branch");

        let reconciled = recover(root.path(), &archived)
            .await
            .expect("recover")
            .expect("still present");
        assert_eq!(reconciled.branch, "outside/branch");

        std::fs::remove_dir_all(&reconciled.path).expect("delete outside app");
        assert!(!inspect(&reconciled).await.exists);
        assert!(
            recover(root.path(), &reconciled)
                .await
                .expect("prune")
                .is_none()
        );
        assert!(load_record(root.path(), "rec-1").is_none());
    }

    #[tokio::test]
    async fn branch_picker_lists_local_and_remote_refs_without_switching() {
        let repo = repo();
        sh(repo.path(), &["branch", "feature/picker"]);
        let before = sh(repo.path(), &["branch", "--show-current"]);
        let (branches, dirty) = git_branches(repo.path()).await.expect("list branches");
        assert!(!dirty);
        assert!(branches.iter().any(|name| name == "feature/picker"));
        assert_eq!(sh(repo.path(), &["branch", "--show-current"]), before);
    }

    #[tokio::test]
    async fn branch_lists_skip_the_remote_head_alias() {
        let repo = repo();
        sh(
            repo.path(),
            &["remote", "add", "origin", &repo.path().to_string_lossy()],
        );
        sh(
            repo.path(),
            &["update-ref", "refs/remotes/origin/feature", "HEAD"],
        );
        sh(
            repo.path(),
            &[
                "symbolic-ref",
                "refs/remotes/origin/HEAD",
                "refs/remotes/origin/feature",
            ],
        );
        let (branches, _) = git_branches(repo.path()).await.expect("branches");
        assert!(branches.contains(&"origin/feature".to_owned()));
        assert!(!branches.contains(&"origin".to_owned()), "{branches:?}");
        let details = git_branch_details(repo.path()).await.expect("details");
        assert!(details.iter().all(|d| d.name != "origin"), "{details:?}");
    }

    #[tokio::test]
    async fn remote_branch_selection_creates_a_tracking_branch_instead_of_detaching_head() {
        let repo = repo();
        sh(
            repo.path(),
            &["remote", "add", "origin", &repo.path().to_string_lossy()],
        );
        sh(
            repo.path(),
            &["update-ref", "refs/remotes/origin/remote-work", "HEAD"],
        );
        let branch = git_switch_branch(repo.path(), "origin/remote-work", false, false)
            .await
            .expect("switch");
        assert_eq!(branch, "remote-work");
        assert_eq!(
            sh(repo.path(), &["symbolic-ref", "HEAD"]),
            "refs/heads/remote-work"
        );
    }

    #[tokio::test]
    async fn branch_switch_works_before_any_agent_has_run() {
        if !crate::isolated_home(
            "worktree_session::tests::branch_switch_works_before_any_agent_has_run",
        ) {
            return;
        }
        assert!(!noyce_pty::sessions_dir().exists());
        let repo = repo();
        sh(repo.path(), &["branch", "feat/fresh"]);
        let branch = git_switch_branch(repo.path(), "feat/fresh", false, false)
            .await
            .expect("switch on a fresh install");
        assert_eq!(branch, "feat/fresh");
    }

    #[tokio::test]
    async fn git_commit_and_switch_branch_enforce_clean_checkout() {
        let repo = repo();
        assert!(git_commit(repo.path(), "empty").await.is_err());

        std::fs::write(repo.path().join("src/lib.rs"), "fn b() {}\n").expect("dirty");
        assert!(matches!(
            git_switch_branch(repo.path(), "feat/next", false, false).await,
            Err(WorktreeError::DirtyRepo { .. })
        ));

        sh(repo.path(), &["branch", "feat/next"]);
        let sha = git_commit(repo.path(), "update lib").await.expect("commit");
        assert!(!sha.is_empty());
        let branch = git_switch_branch(repo.path(), "feat/next", false, false)
            .await
            .expect("switch");
        assert_eq!(branch, "feat/next");
    }

    #[tokio::test]
    async fn create_branch_keeps_staged_and_untracked_changes() {
        let repo = repo();
        std::fs::write(repo.path().join("src/lib.rs"), "fn changed() {}\n").expect("tracked");
        sh(repo.path(), &["add", "src/lib.rs"]);
        std::fs::write(repo.path().join("new.txt"), "draft").expect("untracked");
        let status = sh(repo.path(), &["status", "--porcelain"]);
        let branch = git_switch_branch(repo.path(), "feat/draft", true, false)
            .await
            .expect("create with changes");
        assert_eq!(branch, "feat/draft");
        assert_eq!(sh(repo.path(), &["status", "--porcelain"]), status);
    }

    #[tokio::test]
    async fn stash_switch_keeps_a_recoverable_backup_even_if_switch_fails() {
        let repo = repo();
        let original = sh(repo.path(), &["branch", "--show-current"]);
        let draft = repo.path().join("draft.txt");
        std::fs::write(&draft, "untracked").expect("draft");
        let (_, dirty) = git_branches(repo.path()).await.expect("list branches");
        assert!(dirty);

        let error = git_switch_branch(repo.path(), "missing-branch", false, true)
            .await
            .expect_err("missing branch");
        assert!(error.to_string().contains("saved in stash"));
        assert_eq!(sh(repo.path(), &["branch", "--show-current"]), original);
        sh(repo.path(), &["stash", "apply", "--index", "stash@{0}"]);
        assert_eq!(
            std::fs::read_to_string(&draft).expect("restored draft"),
            "untracked"
        );

        sh(repo.path(), &["branch", "target"]);
        let branch = git_switch_branch(repo.path(), "target", false, true)
            .await
            .expect("stash and switch");
        assert_eq!(branch, "target");
        assert!(!draft.exists());
    }

    #[tokio::test]
    async fn moving_dirty_changes_preserves_index_and_original_branch() {
        let repo = repo();
        let root = tempfile::tempdir().expect("worktree root");
        let original = sh(repo.path(), &["branch", "--show-current"]);
        std::fs::write(repo.path().join("src/lib.rs"), "fn changed() {}\n").expect("tracked");
        sh(repo.path(), &["add", "src/lib.rs"]);
        std::fs::write(repo.path().join("draft.txt"), "untracked").expect("draft");
        let status = sh(repo.path(), &["status", "--porcelain"]);

        let moved = move_changes_to_worktree(root.path(), repo.path(), "move-test")
            .await
            .expect("move");
        assert_eq!(
            sh(Path::new(&moved.path), &["status", "--porcelain"]),
            status
        );
        assert_eq!(sh(repo.path(), &["branch", "--show-current"]), original);
        assert!(sh(repo.path(), &["status", "--porcelain"]).is_empty());
        assert!(!sh(repo.path(), &["stash", "list"]).is_empty());
    }

    #[tokio::test]
    async fn git_push_requires_origin_and_refuses_detached_head() {
        let repo = repo();
        assert!(matches!(
            git_push(repo.path()).await,
            Err(WorktreeError::NoRemote)
        ));

        let remote = tempfile::tempdir().expect("remote");
        sh(remote.path(), &["init", "-q", "--bare"]);
        sh(
            repo.path(),
            &["remote", "add", "origin", &remote.path().to_string_lossy()],
        );
        sh(repo.path(), &["checkout", "--detach", "HEAD"]);
        assert!(matches!(
            git_push(repo.path()).await,
            Err(WorktreeError::DetachedHead)
        ));
    }

    #[tokio::test]
    async fn git_sync_pulls_pushes_and_refuses_divergence_with_reasons() {
        let repo = repo();
        let remote = tempfile::tempdir().expect("remote");
        sh(remote.path(), &["init", "-q", "--bare"]);
        let url = remote.path().to_string_lossy().into_owned();
        sh(repo.path(), &["remote", "add", "origin", &url]);
        let untracked = git_sync(repo.path()).await.expect_err("no upstream");
        assert!(untracked.to_string().contains("Use Push"), "{untracked}");
        sh(repo.path(), &["push", "-q", "-u", "origin", "main"]);
        assert!(
            git_sync(repo.path())
                .await
                .expect("sync")
                .contains("up to date")
        );

        let other = tempfile::tempdir().expect("other");
        sh(other.path(), &["clone", "-q", "-b", "main", &url, "."]);
        sh(other.path(), &["config", "user.email", "t@example.com"]);
        sh(other.path(), &["config", "user.name", "Test"]);
        sh(other.path(), &["config", "commit.gpgsign", "false"]);
        std::fs::write(other.path().join("b.txt"), "b\n").expect("b");
        sh(other.path(), &["add", "-A"]);
        sh(other.path(), &["commit", "-q", "-m", "remote"]);
        sh(other.path(), &["push", "-q"]);
        assert_eq!(
            git_sync(repo.path()).await.expect("pull"),
            "Pulled 1 commit from origin/main."
        );
        assert!(repo.path().join("b.txt").exists());

        std::fs::write(repo.path().join("c.txt"), "c\n").expect("c");
        sh(repo.path(), &["add", "-A"]);
        sh(repo.path(), &["commit", "-q", "-m", "local"]);
        assert_eq!(
            git_sync(repo.path()).await.expect("push"),
            "Pushed 1 commit to origin/main."
        );

        std::fs::write(repo.path().join("d.txt"), "d\n").expect("d");
        sh(repo.path(), &["add", "-A"]);
        sh(repo.path(), &["commit", "-q", "-m", "local 2"]);
        sh(other.path(), &["pull", "-q", "--ff-only"]);
        std::fs::write(other.path().join("e.txt"), "e\n").expect("e");
        sh(other.path(), &["add", "-A"]);
        sh(other.path(), &["commit", "-q", "-m", "remote 2"]);
        sh(other.path(), &["push", "-q"]);
        let diverged = git_sync(repo.path()).await.expect_err("diverged");
        assert!(
            diverged
                .to_string()
                .contains("have diverged (1 to push, 1 to pull)"),
            "{diverged}"
        );
    }

    #[tokio::test]
    async fn git_sync_uses_the_tracked_remote_and_branch_even_with_slashes() {
        let repo = repo();
        let remote = tempfile::tempdir().expect("remote");
        sh(remote.path(), &["init", "-q", "--bare"]);
        let url = remote.path().to_string_lossy().into_owned();
        // A remote whose name has a slash, and a local branch that tracks an upstream branch of
        // another name (also with a slash). A bare `git push` with push.default=current would
        // publish a new "work" branch instead of updating feature/x.
        sh(repo.path(), &["remote", "add", "team/fork", &url]);
        sh(repo.path(), &["push", "-q", "team/fork", "main:feature/x"]);
        sh(repo.path(), &["checkout", "-q", "-b", "work"]);
        sh(
            repo.path(),
            &["branch", "-q", "--set-upstream-to=team/fork/feature/x"],
        );
        sh(repo.path(), &["config", "push.default", "current"]);
        assert!(
            git_sync(repo.path())
                .await
                .expect("sync")
                .contains("up to date with team/fork/feature/x")
        );
        std::fs::write(repo.path().join("c.txt"), "c\n").expect("c");
        sh(repo.path(), &["add", "-A"]);
        sh(repo.path(), &["commit", "-q", "-m", "local"]);
        assert_eq!(
            git_sync(repo.path()).await.expect("push"),
            "Pushed 1 commit to team/fork/feature/x."
        );
        let head = sh(repo.path(), &["rev-parse", "HEAD"]);
        assert_eq!(sh(remote.path(), &["rev-parse", "feature/x"]), head);
        let heads = sh(
            remote.path(),
            &["for-each-ref", "--format=%(refname:short)", "refs/heads"],
        );
        assert!(!heads.lines().any(|name| name == "work"), "{heads}");

        // Tracking a local branch (remote ".") has nothing to fetch or push to.
        sh(repo.path(), &["branch", "-q", "--set-upstream-to=main"]);
        let local = git_sync(repo.path()).await.expect_err("local upstream");
        assert!(
            local.to_string().contains("tracks the local branch main"),
            "{local}"
        );
    }

    #[tokio::test]
    async fn git_pr_status_parses_existing_pr_failed_ci_and_revoked_auth() {
        let repo = repo();
        let remote = tempfile::tempdir().expect("remote");
        sh(remote.path(), &["init", "-q", "--bare"]);
        sh(
            repo.path(),
            &["remote", "add", "origin", &remote.path().to_string_lossy()],
        );
        let tools = tempfile::tempdir().expect("tools");
        let gh_ok = if cfg!(windows) {
            let p = tools.path().join("gh-pr.cmd");
            std::fs::write(
                &p,
                "@echo off\r\nif \"%1\"==\"pr\" if \"%2\"==\"view\" (\r\n  echo {\"number\":42,\"url\":\"https://github.com/o/r/pull/42\",\"state\":\"OPEN\",\"title\":\"Demo\",\"baseRefName\":\"main\",\"statusCheckRollup\":[{\"name\":\"ci\",\"status\":\"COMPLETED\",\"conclusion\":\"FAILURE\",\"detailsUrl\":\"https://ci/1\"}],\"reviews\":[{\"author\":{\"login\":\"alice\"},\"state\":\"CHANGES_REQUESTED\",\"body\":\"Fix lint\"}]}\r\n  exit /b 0\r\n)\r\nexit /b 1\r\n",
            ).expect("cmd");
            p.to_string_lossy().into_owned()
        } else {
            let p = tools.path().join("gh-pr.sh");
            std::fs::write(
                &p,
                "#!/bin/sh\nif [ \"$1\" = \"pr\" ] && [ \"$2\" = \"view\" ]; then\n  echo '{\"number\":42,\"url\":\"https://github.com/o/r/pull/42\",\"state\":\"OPEN\",\"title\":\"Demo\",\"baseRefName\":\"main\",\"statusCheckRollup\":[{\"name\":\"ci\",\"status\":\"COMPLETED\",\"conclusion\":\"FAILURE\",\"detailsUrl\":\"https://ci/1\"}],\"reviews\":[{\"author\":{\"login\":\"alice\"},\"state\":\"CHANGES_REQUESTED\",\"body\":\"Fix lint\"}]}'\n  exit 0\nfi\nexit 1\n",
            ).expect("sh");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                let mut perms = std::fs::metadata(&p).expect("meta").permissions();
                perms.set_mode(0o755);
                std::fs::set_permissions(&p, perms).expect("chmod");
            }
            p.to_string_lossy().into_owned()
        };

        let status = git_pr_status(repo.path(), &gh_ok).await.expect("status");
        assert_eq!(status.existing_pr.as_ref().map(|p| p.number), Some(42));
        assert_eq!(status.checks.len(), 1);
        assert_eq!(status.checks[0].conclusion, "FAILURE");
        assert_eq!(status.reviews.len(), 1);
        assert_eq!(status.reviews[0].author, "alice");

        let gh_revoked = if cfg!(windows) {
            let p = tools.path().join("gh-revoked.cmd");
            std::fs::write(&p, "@echo off\r\necho To get started with GitHub CLI, please run: gh auth login 1>&2\r\nexit /b 4\r\n").expect("cmd");
            p.to_string_lossy().into_owned()
        } else {
            let p = tools.path().join("gh-revoked.sh");
            std::fs::write(&p, "#!/bin/sh\necho 'To get started with GitHub CLI, please run: gh auth login' >&2\nexit 4\n").expect("sh");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                let mut perms = std::fs::metadata(&p).expect("meta").permissions();
                perms.set_mode(0o755);
                std::fs::set_permissions(&p, perms).expect("chmod");
            }
            p.to_string_lossy().into_owned()
        };
        let revoked = git_pr_status(repo.path(), &gh_revoked)
            .await
            .expect("revoked auth status");
        assert!(
            revoked
                .gh_error
                .as_deref()
                .is_some_and(|e| e.contains("gh auth login"))
        );
    }

    #[tokio::test]
    async fn git_open_pr_with_draft_preserves_push_receipt_on_pr_failure() {
        let repo = repo();
        let remote = tempfile::tempdir().expect("remote");
        sh(remote.path(), &["init", "-q", "--bare"]);
        sh(
            repo.path(),
            &["remote", "add", "origin", &remote.path().to_string_lossy()],
        );
        let tools = tempfile::tempdir().expect("tools");
        let gh_fail = if cfg!(windows) {
            let p = tools.path().join("gh-fail.cmd");
            std::fs::write(
                &p,
                "@echo off\r\nif \"%1\"==\"pr\" if \"%2\"==\"view\" exit /b 1\r\necho permission denied 1>&2\r\nexit /b 1\r\n",
            ).expect("cmd");
            p.to_string_lossy().into_owned()
        } else {
            let p = tools.path().join("gh-fail.sh");
            std::fs::write(
                &p,
                "#!/bin/sh\nif [ \"$1\" = \"pr\" ] && [ \"$2\" = \"view\" ]; then exit 1; fi\necho \"permission denied\" >&2\nexit 1\n",
            ).expect("sh");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                let mut perms = std::fs::metadata(&p).expect("meta").permissions();
                perms.set_mode(0o755);
                std::fs::set_permissions(&p, perms).expect("chmod");
            }
            p.to_string_lossy().into_owned()
        };

        let err = git_open_pr_with_draft(repo.path(), &gh_fail, Some("Title"), Some("Body"), None)
            .await
            .expect_err("pr create fails");
        assert!(err.to_string().contains("Pushed"));
        assert!(err.to_string().contains("PR creation failed"));
    }

    #[tokio::test]
    async fn git_stage_unstage_and_staged_commit() {
        let repo = repo();
        std::fs::write(repo.path().join("a.txt"), "changed a\n").expect("a");
        std::fs::write(repo.path().join("b.txt"), "new b\n").expect("b");

        git_stage(repo.path(), "a.txt").await.expect("stage a");
        let staged = sh(repo.path(), &["diff", "--cached", "--name-only"]);
        assert_eq!(staged, "a.txt");

        git_unstage(repo.path(), "a.txt").await.expect("unstage a");
        assert!(sh(repo.path(), &["diff", "--cached", "--name-only"]).is_empty());

        let err = git_commit_options(repo.path(), "nothing staged", true, false)
            .await
            .expect_err("staged_only requires staged files");
        assert!(err.to_string().contains("No staged changes"));

        git_stage(repo.path(), "a.txt")
            .await
            .expect("stage a again");
        let sha = git_commit_options(repo.path(), "only a", true, false)
            .await
            .expect("commit staged");
        assert!(!sha.is_empty());
        // b.txt must remain untracked
        let status = sh(repo.path(), &["status", "--porcelain"]);
        assert!(status.contains("?? b.txt"));
        assert!(!status.contains("a.txt"));
    }

    #[tokio::test]
    async fn commit_all_refuses_unresolved_merge_conflicts() {
        let repo = repo();
        let base = sh(repo.path(), &["rev-parse", "--abbrev-ref", "HEAD"]);
        sh(repo.path(), &["checkout", "-q", "-b", "side"]);
        std::fs::write(repo.path().join("a.txt"), "side\n").expect("side");
        sh(repo.path(), &["commit", "-qam", "side"]);
        sh(repo.path(), &["checkout", "-q", &base]);
        std::fs::write(repo.path().join("a.txt"), "main\n").expect("main");
        sh(repo.path(), &["commit", "-qam", "main"]);
        // The merge stops on a conflict; `sh` would panic on the non-zero exit.
        let merged = std::process::Command::new("git")
            .args(["merge", "-q", "side"])
            .current_dir(repo.path())
            .output()
            .expect("run merge");
        assert!(!merged.status.success());

        let err = git_commit_options(repo.path(), "merge", false, false)
            .await
            .expect_err("unresolved conflicts block commit all");
        assert!(err.to_string().contains("still has merge conflicts: a.txt"));
        // Nothing was staged or committed with markers.
        assert_eq!(
            sh(repo.path(), &["diff", "--name-only", "--diff-filter=U"]),
            "a.txt"
        );
    }

    #[tokio::test]
    async fn git_stashes_list_apply_pop_drop_and_conflict_preserves_stash() {
        let repo = repo();
        std::fs::write(repo.path().join("a.txt"), "stashed version\n").expect("a");
        let sha = stash_changes(repo.path())
            .await
            .expect("stash")
            .expect("some");
        assert!(!sha.is_empty());

        let list = git_stashes(repo.path()).await.expect("list");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].reference, "stash@{0}");
        assert!(list[0].noyce);
        assert_eq!(list[0].branch, "main");

        // Create a conflicting change on a.txt
        std::fs::write(repo.path().join("a.txt"), "conflicting version\n").expect("conflict");
        sh(repo.path(), &["add", "a.txt"]);
        sh(repo.path(), &["commit", "-q", "-m", "conflict commit"]);

        let err = git_stash_apply_checked(repo.path(), "stash@{0}", true, None)
            .await
            .expect_err("conflict");
        let msg = err.to_string();
        assert!(msg.contains("a.txt"), "should name conflicting file: {msg}");
        assert!(msg.contains("kept"), "should explain stash was kept: {msg}");

        // Stash must still exist after failed pop
        let after_conflict = git_stashes(repo.path()).await.expect("list after conflict");
        assert_eq!(after_conflict.len(), 1);

        // Drop removes it
        git_stash_drop_checked(repo.path(), "stash@{0}", None)
            .await
            .expect("drop");
        assert!(git_stashes(repo.path()).await.expect("empty").is_empty());
    }

    #[tokio::test]
    async fn git_stash_actions_refuse_a_stale_reference() {
        let repo = repo();
        std::fs::write(repo.path().join("a.txt"), "first stash\n").expect("a");
        stash_changes(repo.path())
            .await
            .expect("stash")
            .expect("some");
        let first = git_stashes(repo.path()).await.expect("list")[0].sha.clone();
        // A newer stash pushes the first one to stash@{1}.
        std::fs::write(repo.path().join("a.txt"), "second stash\n").expect("a2");
        stash_changes(repo.path())
            .await
            .expect("stash2")
            .expect("some2");

        let err = git_stash_drop_checked(repo.path(), "stash@{0}", Some(&first))
            .await
            .expect_err("stale ref must be refused");
        assert!(err.to_string().contains("Stash list changed"), "{err}");
        let err = git_stash_apply_checked(repo.path(), "stash@{0}", true, Some(&first))
            .await
            .expect_err("stale pop must be refused");
        assert!(err.to_string().contains("Stash list changed"), "{err}");
        assert_eq!(git_stashes(repo.path()).await.expect("list").len(), 2);

        git_stash_drop_checked(repo.path(), "stash@{1}", Some(&first))
            .await
            .expect("matching sha drops");
        assert_eq!(git_stashes(repo.path()).await.expect("list").len(), 1);
    }

    #[tokio::test]
    async fn git_stash_conflict_recovery_is_not_destructive_and_user_stashes_are_not_noyce() {
        let repo = repo();
        std::fs::write(repo.path().join("a.txt"), "stashed version\n").expect("a");
        stash_changes(repo.path())
            .await
            .expect("stash")
            .expect("some");
        std::fs::write(repo.path().join("a.txt"), "conflicting\n").expect("c");
        sh(repo.path(), &["add", "a.txt"]);
        sh(repo.path(), &["commit", "-q", "-m", "conflict"]);
        let err = git_stash_apply_checked(repo.path(), "stash@{0}", false, None)
            .await
            .expect_err("conflict");
        let msg = err.to_string();
        assert!(!msg.contains("checkout -- ."), "{msg}");
        assert!(
            msg.contains("git restore") && msg.contains("a.txt"),
            "{msg}"
        );

        sh(repo.path(), &["reset", "-q", "--hard"]);
        std::fs::write(repo.path().join("b.txt"), "x\n").expect("b");
        sh(
            repo.path(),
            &["stash", "push", "-u", "-m", "notes about Noyce usage"],
        );
        let list = git_stashes(repo.path()).await.expect("list");
        let user = list
            .iter()
            .find(|s| s.message.contains("notes about"))
            .expect("user stash");
        assert!(!user.noyce);
    }

    #[tokio::test]
    async fn git_log_and_commit_diff_return_recent_commits() {
        let repo = repo();
        std::fs::write(repo.path().join("a.txt"), "two\n").expect("a");
        sh(repo.path(), &["add", "a.txt"]);
        sh(repo.path(), &["commit", "-q", "-m", "second commit"]);

        let entries = git_log(repo.path(), 20).await.expect("log");
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].subject, "second commit");
        assert_eq!(entries[1].subject, "init");

        let diff = git_commit_diff(repo.path(), &entries[0].sha)
            .await
            .expect("diff");
        assert!(diff.contains("+two"));
        assert!(diff.contains("-one"));
    }

    #[tokio::test]
    async fn git_branch_details_reports_ahead_behind() {
        let repo = repo();
        let remote = tempfile::tempdir().expect("remote");
        sh(remote.path(), &["init", "-q", "--bare"]);
        sh(
            repo.path(),
            &["remote", "add", "origin", &remote.path().to_string_lossy()],
        );
        sh(repo.path(), &["push", "-q", "-u", "origin", "main"]);
        std::fs::write(repo.path().join("a.txt"), "ahead\n").expect("a");
        sh(repo.path(), &["add", "a.txt"]);
        sh(repo.path(), &["commit", "-q", "-m", "ahead commit"]);

        let details = git_branch_details(repo.path()).await.expect("details");
        let main = details.iter().find(|b| b.name == "main").expect("main");
        assert!(main.current);
        assert_eq!(main.ahead, 1);
        assert_eq!(main.behind, 0);
    }
}

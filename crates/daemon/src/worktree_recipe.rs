//! Worktree setup recipe execution, consent persistence, and progress tracking.

use crate::worktree_session::WorktreeRecord;
use noyce_core::worktree_recipe::{
    WorktreeRecipe, consent_hash, merge_recipes, parse_worktreeinclude, parse_yaml,
    validate_relative_path,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

const COMMAND_TIMEOUT: Duration = Duration::from_secs(300);

/// Lifecycle phase of worktree recipe setup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SetupPhase {
    Idle,
    AwaitingConsent,
    Running,
    Completed,
    Failed,
    Skipped,
}

/// Execution status of one setup step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum StepStatus {
    Pending,
    Running,
    Completed,
    Failed,
    Skipped,
}

/// One step in a worktree setup run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SetupStep {
    pub(crate) kind: String,
    pub(crate) label: String,
    pub(crate) status: StepStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) detail: Option<String>,
}

/// Plain-English failure details with recovery guidance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SetupFailure {
    pub(crate) what: String,
    pub(crate) why: String,
    pub(crate) recovery: String,
    #[serde(default)]
    pub(crate) needs_overwrite: bool,
}

/// Persisted setup state for one worktree session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct WorktreeSetupState {
    pub(crate) session_id: String,
    pub(crate) repo: String,
    pub(crate) worktree_path: String,
    pub(crate) recipe_hash: String,
    pub(crate) phase: SetupPhase,
    #[serde(default)]
    pub(crate) copy: Vec<String>,
    #[serde(default)]
    pub(crate) setup: Vec<String>,
    #[serde(default)]
    pub(crate) tabs: Vec<String>,
    #[serde(default)]
    pub(crate) steps: Vec<SetupStep>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) failure: Option<SetupFailure>,
    pub(crate) updated_at: String,
}

/// User decision on the worktree recipe consent dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ConsentDecision {
    AllowOnce,
    Always,
    Skip,
}

fn consent_store_path(root: &Path) -> PathBuf {
    root.join("recipe-consent.json")
}

fn setup_state_path(root: &Path, session_id: &str) -> PathBuf {
    root.join("setup").join(format!("{session_id}.json"))
}

fn canonical_repo_key(repo: &Path) -> String {
    repo.canonicalize()
        .unwrap_or_else(|_| repo.to_path_buf())
        .to_string_lossy()
        .into_owned()
}

fn active_set() -> &'static Mutex<HashSet<String>> {
    static ACTIVE: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    ACTIVE.get_or_init(Mutex::default)
}

fn active_key(root: &Path, session_id: &str) -> String {
    format!("{}::{session_id}", root.display())
}

/// Marks a session as having a live setup task; released on drop.
pub(crate) struct ActiveGuard(String);

impl Drop for ActiveGuard {
    fn drop(&mut self) {
        active_set()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&self.0);
    }
}

/// Claims the session for a setup run; `None` when one is already running.
fn try_begin(root: &Path, session_id: &str) -> Option<ActiveGuard> {
    let key = active_key(root, session_id);
    let inserted = active_set()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(key.clone());
    inserted.then_some(ActiveGuard(key))
}

fn is_active(root: &Path, session_id: &str) -> bool {
    active_set()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .contains(&active_key(root, session_id))
}

/// Loads persisted setup state for a worktree session, if any.
///
/// A state saved as `Running` with no live task (the app closed mid-setup) is reported as
/// `Failed` with recovery guidance, so the banner never spins forever.
pub(crate) fn load_state(root: &Path, session_id: &str) -> Option<WorktreeSetupState> {
    if session_id.is_empty()
        || session_id.len() > 128
        || session_id.starts_with('.')
        || session_id.contains("..")
        || session_id.contains(['/', '\\'])
    {
        return None;
    }
    let bytes = std::fs::read(setup_state_path(root, session_id)).ok()?;
    let mut state: WorktreeSetupState = serde_json::from_slice(&bytes).ok()?;
    if state.phase == SetupPhase::Running && !is_active(root, session_id) {
        for step in &mut state.steps {
            if step.status == StepStatus::Running {
                step.status = StepStatus::Failed;
            }
        }
        state.phase = SetupPhase::Failed;
        state.failure = Some(SetupFailure {
            what: "Worktree setup was interrupted".to_owned(),
            why: "Noyce closed or restarted while setup was running.".to_owned(),
            recovery: "Select Retry. Steps that already finished are kept and setup resumes at the step that was interrupted.".to_owned(),
            needs_overwrite: false,
        });
        state.updated_at = now_rfc3339();
        let _ = save_state(root, &state);
    }
    Some(state)
}

/// Persists setup state for a worktree session.
pub(crate) fn save_state(root: &Path, state: &WorktreeSetupState) -> Result<(), SetupFailure> {
    let path = setup_state_path(root, &state.session_id);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| SetupFailure {
            what: "Could not save worktree setup state".to_owned(),
            why: e.to_string(),
            recovery: "Check disk permissions for your Noyce data folder and retry.".to_owned(),
            needs_overwrite: false,
        })?;
    }
    let bytes = serde_json::to_vec_pretty(state).map_err(|e| SetupFailure {
        what: "Could not serialize worktree setup state".to_owned(),
        why: e.to_string(),
        recovery: "Retry setup.".to_owned(),
        needs_overwrite: false,
    })?;
    // Write-then-rename so a concurrent reader never sees a half-written file.
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, bytes)
        .and_then(|()| std::fs::rename(&tmp, &path))
        .map_err(|e| SetupFailure {
            what: "Could not write worktree setup state".to_owned(),
            why: e.to_string(),
            recovery: "Check disk space and permissions, then retry.".to_owned(),
            needs_overwrite: false,
        })
}

/// Returns `true` if the user previously selected "Always for this repo" for this exact recipe hash.
pub(crate) fn is_consented(root: &Path, repo: &Path, hash: &str) -> bool {
    let Ok(bytes) = std::fs::read(consent_store_path(root)) else {
        return false;
    };
    let Ok(map) = serde_json::from_slice::<HashMap<String, String>>(&bytes) else {
        return false;
    };
    let key = canonical_repo_key(repo);
    map.get(&key).is_some_and(|saved| saved == hash)
}

/// Saves repo-wide consent for the exact recipe hash.
pub(crate) fn save_consent(root: &Path, repo: &Path, hash: &str) -> Result<(), SetupFailure> {
    let path = consent_store_path(root);
    let mut map: HashMap<String, String> = std::fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    map.insert(canonical_repo_key(repo), hash.to_owned());
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| SetupFailure {
            what: "Could not save recipe consent".to_owned(),
            why: e.to_string(),
            recovery: "Check permissions for your Noyce data folder and try again.".to_owned(),
            needs_overwrite: false,
        })?;
    }
    let bytes = serde_json::to_vec_pretty(&map).map_err(|e| SetupFailure {
        what: "Could not encode recipe consent".to_owned(),
        why: e.to_string(),
        recovery: "Try again.".to_owned(),
        needs_overwrite: false,
    })?;
    std::fs::write(&path, bytes).map_err(|e| SetupFailure {
        what: "Could not write recipe consent".to_owned(),
        why: e.to_string(),
        recovery: "Check disk permissions and try again.".to_owned(),
        needs_overwrite: false,
    })
}

/// Loads `.noyce/worktree.yaml` (or Gnomcode's `.gnomcode/worktree.yaml`) and/or
/// `.worktreeinclude` from `repo_root`.
pub(crate) fn load_recipe(repo_root: &Path) -> Result<Option<WorktreeRecipe>, SetupFailure> {
    crate::project_dir::migrate(repo_root);
    let yaml_path = crate::project_dir::read_path(repo_root, "worktree.yaml");
    let include_path = repo_root.join(".worktreeinclude");

    let yaml = if yaml_path.is_file() {
        let content = std::fs::read_to_string(&yaml_path).map_err(|e| SetupFailure {
            what: "Could not read .noyce/worktree.yaml".to_owned(),
            why: e.to_string(),
            recovery: "Check file permissions on .noyce/worktree.yaml and retry.".to_owned(),
            needs_overwrite: false,
        })?;
        Some(parse_yaml(&content).map_err(|e| SetupFailure {
            what: "Invalid .noyce/worktree.yaml".to_owned(),
            why: e.to_string(),
            recovery:
                "Fix the syntax or path in .noyce/worktree.yaml, then select Retry.".to_owned(),
            needs_overwrite: false,
        })?)
    } else {
        None
    };

    let include_paths = if include_path.is_file() {
        let content = std::fs::read_to_string(&include_path).map_err(|e| SetupFailure {
            what: "Could not read .worktreeinclude".to_owned(),
            why: e.to_string(),
            recovery: "Check file permissions on .worktreeinclude and retry.".to_owned(),
            needs_overwrite: false,
        })?;
        parse_worktreeinclude(&content).map_err(|e| SetupFailure {
            what: "Invalid .worktreeinclude".to_owned(),
            why: e.to_string(),
            recovery: "Fix the unsafe path in .worktreeinclude, then select Retry.".to_owned(),
            needs_overwrite: false,
        })?
    } else {
        Vec::new()
    };

    if yaml.is_none() && include_paths.is_empty() {
        return Ok(None);
    }

    let merged = merge_recipes(yaml, include_paths);
    if merged.is_empty() {
        return Ok(None);
    }
    Ok(Some(merged))
}

fn build_steps(recipe: &WorktreeRecipe) -> Vec<SetupStep> {
    let mut steps = Vec::new();
    for path in &recipe.copy {
        steps.push(SetupStep {
            kind: "copy".to_owned(),
            label: format!("Copy {path}"),
            status: StepStatus::Pending,
            detail: None,
        });
    }
    for cmd in &recipe.setup {
        steps.push(SetupStep {
            kind: "setup".to_owned(),
            label: cmd.clone(),
            status: StepStatus::Pending,
            detail: None,
        });
    }
    steps
}

fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339()
}

/// Safely copies one relative file or directory from `repo_root` to `worktree_root`.
///
/// Never copies outside `repo_root` (including symlinks) and never overwrites an existing
/// file in `worktree_root` unless `allow_overwrite` is `true`.
pub(crate) fn copy_entry(
    repo_root: &Path,
    worktree_root: &Path,
    rel: &str,
    allow_overwrite: bool,
) -> Result<(), SetupFailure> {
    let normalized = validate_relative_path(rel).map_err(|e| SetupFailure {
        what: format!("Refused to copy {rel}"),
        why: e.to_string(),
        recovery: "Use a relative path inside the repository in your recipe, then retry."
            .to_owned(),
        needs_overwrite: false,
    })?;

    let repo_canon = repo_root.canonicalize().map_err(|e| SetupFailure {
        what: format!("Could not resolve repository folder for {normalized}"),
        why: e.to_string(),
        recovery: "Ensure the main repository folder still exists and retry.".to_owned(),
        needs_overwrite: false,
    })?;
    let wt_canon = worktree_root.canonicalize().map_err(|e| SetupFailure {
        what: format!("Could not resolve worktree folder for {normalized}"),
        why: e.to_string(),
        recovery: "Ensure the worktree folder still exists and retry.".to_owned(),
        needs_overwrite: false,
    })?;

    let src = repo_root.join(&normalized);
    if !src.exists() {
        return Err(SetupFailure {
            what: format!("Could not copy {normalized}"),
            why: "The file or folder does not exist in the main checkout.".to_owned(),
            recovery: format!(
                "Create {normalized} in the main checkout or remove it from the recipe, then select Retry."
            ),
            needs_overwrite: false,
        });
    }

    let src_canon = src.canonicalize().map_err(|e| SetupFailure {
        what: format!("Could not resolve {normalized}"),
        why: e.to_string(),
        recovery: "Check that the file is readable and not a broken symlink, then retry."
            .to_owned(),
        needs_overwrite: false,
    })?;
    if !src_canon.starts_with(&repo_canon) {
        return Err(SetupFailure {
            what: format!("Refused to copy {normalized}"),
            why: "The path resolves outside the repository root (for example via a symlink)."
                .to_owned(),
            recovery: "Replace the symlink with a file inside the repository or remove it from the recipe."
                .to_owned(),
            needs_overwrite: false,
        });
    }

    let dst = wt_canon.join(&normalized);
    if src_canon.is_dir() {
        copy_dir_recursive(
            &repo_canon,
            &wt_canon,
            &src_canon,
            &dst,
            &normalized,
            allow_overwrite,
        )
    } else {
        copy_single_file(&wt_canon, &src_canon, &dst, &normalized, allow_overwrite)
    }
}

/// Refuses to write through a symlink anywhere between the worktree root and `dst`.
///
/// The worktree is checked-out repository content, so a committed symlink such as
/// `config -> ~/.ssh` could otherwise redirect a copy outside the worktree.
fn refuse_symlink_dest(wt_canon: &Path, dst: &Path, rel: &str) -> Result<(), SetupFailure> {
    let tail = dst.strip_prefix(wt_canon).map_err(|_| SetupFailure {
        what: format!("Refused to copy {rel}"),
        why: "The destination is outside the worktree.".to_owned(),
        recovery: "Use a relative path inside the repository in your recipe, then retry."
            .to_owned(),
        needs_overwrite: false,
    })?;
    let mut cur = wt_canon.to_path_buf();
    for component in tail.components() {
        cur.push(component);
        match std::fs::symlink_metadata(&cur) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(SetupFailure {
                    what: format!("Refused to copy {rel}"),
                    why: "The destination in this worktree is a symbolic link, so writing would leave the worktree."
                        .to_owned(),
                    recovery: "Remove the symlink from the repository or the worktree, or drop this path from the recipe, then select Retry."
                        .to_owned(),
                    needs_overwrite: false,
                });
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
            Err(e) => {
                return Err(SetupFailure {
                    what: format!("Could not inspect destination for {rel}"),
                    why: e.to_string(),
                    recovery: "Check folder permissions in the worktree and retry.".to_owned(),
                    needs_overwrite: false,
                });
            }
        }
    }
    Ok(())
}

fn exists_error(display_rel: &str) -> SetupFailure {
    SetupFailure {
        what: format!("Skipped overwriting {display_rel}"),
        why: format!("{display_rel} already exists in this worktree."),
        recovery:
            "Select Retry and overwrite to replace existing files, or keep the file already in the worktree."
                .to_owned(),
        needs_overwrite: true,
    }
}

fn copy_single_file(
    wt_canon: &Path,
    src_canon: &Path,
    dst: &Path,
    display_rel: &str,
    allow_overwrite: bool,
) -> Result<(), SetupFailure> {
    refuse_symlink_dest(wt_canon, dst, display_rel)?;
    if !allow_overwrite && std::fs::symlink_metadata(dst).is_ok() {
        return Err(exists_error(display_rel));
    }
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent).map_err(|e| SetupFailure {
            what: format!("Could not create folder for {display_rel}"),
            why: e.to_string(),
            recovery: "Check folder permissions in the worktree and retry.".to_owned(),
            needs_overwrite: false,
        })?;
        refuse_symlink_dest(wt_canon, dst, display_rel)?;
    }
    let copy_failed = |e: std::io::Error| SetupFailure {
        what: format!("Could not copy {display_rel}"),
        why: e.to_string(),
        recovery: "Check file permissions and disk space, then retry.".to_owned(),
        needs_overwrite: false,
    };
    if allow_overwrite {
        std::fs::copy(src_canon, dst).map_err(copy_failed)?;
    } else {
        // create_new never follows a symlink and fails if anything appeared since the check.
        let mut out = match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(dst)
        {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                return Err(exists_error(display_rel));
            }
            Err(e) => return Err(copy_failed(e)),
        };
        let mut input = std::fs::File::open(src_canon).map_err(copy_failed)?;
        std::io::copy(&mut input, &mut out).map_err(copy_failed)?;
        if let Ok(meta) = std::fs::metadata(src_canon) {
            let _ = std::fs::set_permissions(dst, meta.permissions());
        }
    }
    Ok(())
}

fn copy_dir_recursive(
    repo_canon: &Path,
    wt_canon: &Path,
    src_dir: &Path,
    dst_dir: &Path,
    display_rel: &str,
    allow_overwrite: bool,
) -> Result<(), SetupFailure> {
    refuse_symlink_dest(wt_canon, dst_dir, display_rel)?;
    std::fs::create_dir_all(dst_dir).map_err(|e| SetupFailure {
        what: format!("Could not create directory {display_rel}"),
        why: e.to_string(),
        recovery: "Check folder permissions in the worktree and retry.".to_owned(),
        needs_overwrite: false,
    })?;
    let entries = std::fs::read_dir(src_dir).map_err(|e| SetupFailure {
        what: format!("Could not read directory {display_rel}"),
        why: e.to_string(),
        recovery: "Check folder permissions in the main checkout and retry.".to_owned(),
        needs_overwrite: false,
    })?;
    for entry in entries {
        let entry = entry.map_err(|e| SetupFailure {
            what: format!("Could not read entry in {display_rel}"),
            why: e.to_string(),
            recovery: "Check folder permissions and retry.".to_owned(),
            needs_overwrite: false,
        })?;
        let child_src = entry.path();
        let child_canon = child_src.canonicalize().map_err(|e| SetupFailure {
            what: format!("Could not resolve {}", child_src.display()),
            why: e.to_string(),
            recovery: "Check for broken symlinks and retry.".to_owned(),
            needs_overwrite: false,
        })?;
        if !child_canon.starts_with(repo_canon) {
            return Err(SetupFailure {
                what: format!("Refused to copy inside {display_rel}"),
                why: "A file or symlink inside this directory points outside the repository."
                    .to_owned(),
                recovery: "Remove the external symlink or narrow the recipe copy list.".to_owned(),
                needs_overwrite: false,
            });
        }
        let name = entry.file_name();
        let child_rel = format!("{display_rel}/{}", name.to_string_lossy());
        let child_dst = dst_dir.join(name);
        if child_canon.is_dir() {
            copy_dir_recursive(
                repo_canon,
                wt_canon,
                &child_canon,
                &child_dst,
                &child_rel,
                allow_overwrite,
            )?;
        } else {
            copy_single_file(
                wt_canon,
                &child_canon,
                &child_dst,
                &child_rel,
                allow_overwrite,
            )?;
        }
    }
    Ok(())
}

async fn run_setup_command(worktree_root: &Path, cmd: &str) -> Result<(), SetupFailure> {
    #[cfg(windows)]
    let mut command = {
        let mut c = tokio::process::Command::new("cmd");
        c.args(["/C", cmd]);
        c.creation_flags(0x0800_0000);
        c
    };
    #[cfg(not(windows))]
    let mut command = {
        let mut c = tokio::process::Command::new("sh");
        c.args(["-c", cmd]);
        c
    };

    command
        .current_dir(worktree_root)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);

    let child = command.spawn().map_err(|e| SetupFailure {
        what: format!("Could not start setup command: {cmd}"),
        why: e.to_string(),
        recovery: "Verify the shell and command are available on PATH, then select Retry."
            .to_owned(),
        needs_overwrite: false,
    })?;

    let output = tokio::time::timeout(COMMAND_TIMEOUT, child.wait_with_output())
        .await
        .map_err(|_| SetupFailure {
            what: format!("Setup command timed out: {cmd}"),
            why: "The command did not finish within 5 minutes.".to_owned(),
            recovery:
                "Run the command manually in the worktree terminal or simplify .noyce/worktree.yaml, then select Retry."
                    .to_owned(),
            needs_overwrite: false,
        })?
        .map_err(|e| SetupFailure {
            what: format!("Setup command failed to finish: {cmd}"),
            why: e.to_string(),
            recovery: "Select Retry or run the command manually in the worktree terminal."
                .to_owned(),
            needs_overwrite: false,
        })?;

    if output.status.success() {
        return Ok(());
    }

    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let last_line = stderr
        .lines()
        .rev()
        .chain(stdout.lines().rev())
        .find(|line| !line.trim().is_empty())
        .map(|s| s.trim().chars().take(240).collect::<String>())
        .unwrap_or_else(|| {
            format!(
                "Exited with status {}",
                output
                    .status
                    .code()
                    .map_or_else(|| "unknown".to_owned(), |c| c.to_string())
            )
        });

    Err(SetupFailure {
        what: format!("Setup command failed: {cmd}"),
        why: last_line,
        recovery:
            "Fix the error in the worktree or update .noyce/worktree.yaml, then select Retry."
                .to_owned(),
        needs_overwrite: false,
    })
}

/// Runs the copy and setup steps in order, skipping completed ones, and persists progress.
async fn execute_setup(
    root: &Path,
    mut state: WorktreeSetupState,
    allow_overwrite: bool,
    _guard: ActiveGuard,
) -> WorktreeSetupState {
    state.phase = SetupPhase::Running;
    state.failure = None;
    state.updated_at = now_rfc3339();
    let _ = save_state(root, &state);

    let repo_root = PathBuf::from(&state.repo);
    let wt_root = PathBuf::from(&state.worktree_path);

    let copy_count = state.copy.len();
    for idx in 0..state.steps.len() {
        // A retry resumes: steps that already finished are not repeated.
        if state.steps[idx].status == StepStatus::Completed {
            continue;
        }
        state.steps[idx].status = StepStatus::Running;
        state.steps[idx].detail = None;
        state.updated_at = now_rfc3339();
        let _ = save_state(root, &state);

        let result = if idx < copy_count {
            let rel = state.copy[idx].clone();
            copy_entry(&repo_root, &wt_root, &rel, allow_overwrite)
        } else {
            let cmd = state.setup[idx - copy_count].clone();
            run_setup_command(&wt_root, &cmd).await
        };

        match result {
            Ok(()) => {
                state.steps[idx].status = StepStatus::Completed;
                state.updated_at = now_rfc3339();
                let _ = save_state(root, &state);
            }
            Err(failure) => {
                state.steps[idx].status = StepStatus::Failed;
                state.steps[idx].detail = Some(failure.why.clone());
                state.phase = SetupPhase::Failed;
                state.failure = Some(failure);
                state.updated_at = now_rfc3339();
                let _ = save_state(root, &state);
                return state;
            }
        }
    }

    state.phase = SetupPhase::Completed;
    state.failure = None;
    state.updated_at = now_rfc3339();
    let _ = save_state(root, &state);
    state
}

/// Initializes setup state when a new worktree is created.
///
/// If the recipe has setup commands and the repo+hash is not yet consented, holds in
/// `AwaitingConsent`. Otherwise executes the recipe in the background.
pub(crate) fn initialize_for_worktree(
    root: &Path,
    record: &WorktreeRecord,
) -> Option<WorktreeSetupState> {
    let repo_root = Path::new(&record.repo);
    let recipe = match load_recipe(repo_root) {
        Ok(Some(recipe)) => recipe,
        Ok(None) => return None,
        Err(failure) => {
            let state = WorktreeSetupState {
                session_id: record.session_id.clone(),
                repo: record.repo.clone(),
                worktree_path: record.path.clone(),
                recipe_hash: String::new(),
                phase: SetupPhase::Failed,
                copy: Vec::new(),
                setup: Vec::new(),
                tabs: Vec::new(),
                steps: Vec::new(),
                failure: Some(failure),
                updated_at: now_rfc3339(),
            };
            let _ = save_state(root, &state);
            return Some(state);
        }
    };

    let hash = consent_hash(&recipe);
    let needs_consent = recipe.requires_consent() && !is_consented(root, repo_root, &hash);
    let steps = build_steps(&recipe);
    let phase = if needs_consent {
        SetupPhase::AwaitingConsent
    } else if steps.is_empty() {
        SetupPhase::Completed
    } else {
        SetupPhase::Running
    };

    let state = WorktreeSetupState {
        session_id: record.session_id.clone(),
        repo: record.repo.clone(),
        worktree_path: record.path.clone(),
        recipe_hash: hash,
        phase,
        copy: recipe.copy,
        setup: recipe.setup,
        tabs: recipe.tabs,
        steps,
        failure: None,
        updated_at: now_rfc3339(),
    };

    if phase == SetupPhase::Running
        && let Some(guard) = try_begin(root, &record.session_id)
    {
        return Some(spawn_setup(root, state, false, guard));
    }
    let _ = save_state(root, &state);
    Some(state)
}

/// Marks the state `Running`, persists it, and runs setup in the background.
///
/// Returns immediately so callers (and the UI) never block on long commands; progress is
/// read by polling the persisted state.
fn spawn_setup(
    root: &Path,
    mut state: WorktreeSetupState,
    allow_overwrite: bool,
    guard: ActiveGuard,
) -> WorktreeSetupState {
    state.phase = SetupPhase::Running;
    state.failure = None;
    for step in &mut state.steps {
        if step.status != StepStatus::Completed {
            step.status = StepStatus::Pending;
            step.detail = None;
        }
    }
    state.updated_at = now_rfc3339();
    let _ = save_state(root, &state);
    let root_owned = root.to_path_buf();
    let run_state = state.clone();
    tokio::spawn(async move {
        let _ = execute_setup(&root_owned, run_state, allow_overwrite, guard).await;
    });
    state
}

/// Applies a user's consent decision (`allow_once`, `always`, `skip`) for a worktree session.
///
/// Only a session that is waiting for consent accepts a decision, so a second click or a
/// second device cannot start a concurrent run. Execution continues in the background.
pub(crate) fn apply_consent(
    root: &Path,
    record: &WorktreeRecord,
    decision: ConsentDecision,
    allow_overwrite: bool,
) -> WorktreeSetupState {
    let Some(mut state) = load_state(root, &record.session_id) else {
        return WorktreeSetupState {
            session_id: record.session_id.clone(),
            repo: record.repo.clone(),
            worktree_path: record.path.clone(),
            recipe_hash: String::new(),
            phase: SetupPhase::Idle,
            copy: Vec::new(),
            setup: Vec::new(),
            tabs: Vec::new(),
            steps: Vec::new(),
            failure: None,
            updated_at: now_rfc3339(),
        };
    };
    if state.phase != SetupPhase::AwaitingConsent {
        return state;
    }

    match decision {
        ConsentDecision::Skip => {
            state.phase = SetupPhase::Skipped;
            state.failure = None;
            for step in &mut state.steps {
                if step.status == StepStatus::Pending {
                    step.status = StepStatus::Skipped;
                }
            }
            state.updated_at = now_rfc3339();
            let _ = save_state(root, &state);
            state
        }
        ConsentDecision::AllowOnce => start_consented(root, state, allow_overwrite),
        ConsentDecision::Always => {
            if !state.recipe_hash.is_empty()
                && let Err(failure) =
                    save_consent(root, Path::new(&record.repo), &state.recipe_hash)
            {
                state.phase = SetupPhase::Failed;
                state.failure = Some(failure);
                state.updated_at = now_rfc3339();
                let _ = save_state(root, &state);
                return state;
            }
            start_consented(root, state, allow_overwrite)
        }
    }
}

fn start_consented(
    root: &Path,
    state: WorktreeSetupState,
    allow_overwrite: bool,
) -> WorktreeSetupState {
    match try_begin(root, &state.session_id) {
        Some(guard) => spawn_setup(root, state, allow_overwrite, guard),
        None => state,
    }
}

/// Retries setup for a worktree, re-reading the recipe from the main checkout.
pub(crate) fn retry_setup(
    root: &Path,
    record: &WorktreeRecord,
    allow_overwrite: bool,
) -> WorktreeSetupState {
    let repo_root = Path::new(&record.repo);
    let recipe = match load_recipe(repo_root) {
        Ok(Some(recipe)) => recipe,
        Ok(None) => {
            let state = WorktreeSetupState {
                session_id: record.session_id.clone(),
                repo: record.repo.clone(),
                worktree_path: record.path.clone(),
                recipe_hash: String::new(),
                phase: SetupPhase::Completed,
                copy: Vec::new(),
                setup: Vec::new(),
                tabs: Vec::new(),
                steps: Vec::new(),
                failure: None,
                updated_at: now_rfc3339(),
            };
            let _ = save_state(root, &state);
            return state;
        }
        Err(failure) => {
            let state = WorktreeSetupState {
                session_id: record.session_id.clone(),
                repo: record.repo.clone(),
                worktree_path: record.path.clone(),
                recipe_hash: String::new(),
                phase: SetupPhase::Failed,
                copy: Vec::new(),
                setup: Vec::new(),
                tabs: Vec::new(),
                steps: Vec::new(),
                failure: Some(failure),
                updated_at: now_rfc3339(),
            };
            let _ = save_state(root, &state);
            return state;
        }
    };

    let hash = consent_hash(&recipe);
    let previous = load_state(root, &record.session_id);
    if let Some(prev) = &previous
        && prev.phase == SetupPhase::Running
    {
        // Already running (this device or another): never start a second run.
        return prev.clone();
    }
    // Commands run without a fresh prompt only when the user already decided on this exact
    // recipe and it ran (Failed/Completed). A skipped or never-answered recipe asks again.
    let same_hash = previous.as_ref().is_some_and(|prev| {
        prev.recipe_hash == hash && matches!(prev.phase, SetupPhase::Failed | SetupPhase::Completed)
    });

    if recipe.requires_consent() && !same_hash && !is_consented(root, repo_root, &hash) {
        let state = WorktreeSetupState {
            session_id: record.session_id.clone(),
            repo: record.repo.clone(),
            worktree_path: record.path.clone(),
            recipe_hash: hash,
            phase: SetupPhase::AwaitingConsent,
            steps: build_steps(&recipe),
            copy: recipe.copy,
            setup: recipe.setup,
            tabs: recipe.tabs,
            failure: None,
            updated_at: now_rfc3339(),
        };
        let _ = save_state(root, &state);
        return state;
    }

    let mut steps = build_steps(&recipe);
    if same_hash && let Some(prev) = &previous {
        for (step, old) in steps.iter_mut().zip(&prev.steps) {
            if old.status == StepStatus::Completed {
                step.status = StepStatus::Completed;
            }
        }
    }
    let state = WorktreeSetupState {
        session_id: record.session_id.clone(),
        repo: record.repo.clone(),
        worktree_path: record.path.clone(),
        recipe_hash: hash,
        phase: SetupPhase::Running,
        steps,
        copy: recipe.copy,
        setup: recipe.setup,
        tabs: recipe.tabs,
        failure: None,
        updated_at: now_rfc3339(),
    };
    match try_begin(root, &record.session_id) {
        Some(guard) => spawn_setup(root, state, allow_overwrite, guard),
        None => state,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn sample_record(repo: &Path, wt: &Path) -> WorktreeRecord {
        WorktreeRecord {
            session_id: "sess-recipe-1".to_owned(),
            repo: repo.to_string_lossy().into_owned(),
            path: wt.to_string_lossy().into_owned(),
            cwd: wt.to_string_lossy().into_owned(),
            branch: "noyce/test".to_owned(),
            base_branch: "main".to_owned(),
            base_commit: "0123456789abcdef".to_owned(),
            created_at: now_rfc3339(),
            owner_kind: Some("session".to_owned()),
            archived: false,
        }
    }

    #[test]
    fn copy_entry_copies_file_and_refuses_overwrite_without_asking() {
        let dir = TempDir::new().expect("tempdir");
        let repo = dir.path().join("repo");
        let wt = dir.path().join("wt");
        std::fs::create_dir_all(&repo).expect("repo");
        std::fs::create_dir_all(&wt).expect("wt");
        std::fs::write(repo.join(".env"), "API_KEY=from-main\n").expect("write .env");

        copy_entry(&repo, &wt, ".env", false).expect("initial copy succeeds");
        assert_eq!(
            std::fs::read_to_string(wt.join(".env")).expect("read copied"),
            "API_KEY=from-main\n"
        );

        std::fs::write(wt.join(".env"), "API_KEY=modified\n").expect("modify wt .env");
        let err = copy_entry(&repo, &wt, ".env", false).expect_err("must not overwrite");
        assert!(err.needs_overwrite);
        assert_eq!(
            std::fs::read_to_string(wt.join(".env")).expect("unchanged"),
            "API_KEY=modified\n"
        );

        copy_entry(&repo, &wt, ".env", true).expect("explicit overwrite succeeds");
        assert_eq!(
            std::fs::read_to_string(wt.join(".env")).expect("overwritten"),
            "API_KEY=from-main\n"
        );
    }

    #[test]
    fn copy_entry_refuses_paths_outside_repo() {
        let dir = TempDir::new().expect("tempdir");
        let repo = dir.path().join("repo");
        let wt = dir.path().join("wt");
        std::fs::create_dir_all(&repo).expect("repo");
        std::fs::create_dir_all(&wt).expect("wt");
        std::fs::write(dir.path().join("secret.txt"), "top-secret").expect("secret");

        let err =
            copy_entry(&repo, &wt, "../secret.txt", false).expect_err("must reject traversal");
        assert!(!err.needs_overwrite);
        assert!(!wt.join("secret.txt").exists());
    }

    #[tokio::test]
    async fn consent_gate_holds_until_approved_and_invalidates_on_hash_change() {
        let dir = TempDir::new().expect("tempdir");
        let root = dir.path().join("managed");
        let repo = dir.path().join("repo");
        let wt = dir.path().join("wt");
        std::fs::create_dir_all(repo.join(".noyce")).expect("noyce dir");
        std::fs::create_dir_all(&wt).expect("wt");
        std::fs::write(repo.join(".env"), "FOO=1\n").expect("env");
        std::fs::write(
            repo.join(".noyce").join("worktree.yaml"),
            "copy:\n  - .env\nsetup:\n  - echo setup-ok\ntabs:\n  - terminal\n",
        )
        .expect("recipe");

        let record = sample_record(&repo, &wt);
        let initial = initialize_for_worktree(&root, &record).expect("recipe found");
        assert_eq!(initial.phase, SetupPhase::AwaitingConsent);
        assert!(!wt.join(".env").exists());

        let started = apply_consent(&root, &record, ConsentDecision::Always, false);
        assert_eq!(started.phase, SetupPhase::Running);
        let after_always = wait_done(&root, &record.session_id).await;
        assert_eq!(after_always.phase, SetupPhase::Completed);
        assert!(wt.join(".env").exists());
        assert!(is_consented(&root, &repo, &initial.recipe_hash));

        // Changing the recipe changes the hash and invalidates consent
        std::fs::write(
            repo.join(".noyce").join("worktree.yaml"),
            "copy:\n  - .env\nsetup:\n  - echo setup-changed\n",
        )
        .expect("updated recipe");
        let updated = load_recipe(&repo).expect("load").expect("some");
        let new_hash = consent_hash(&updated);
        assert_ne!(new_hash, initial.recipe_hash);
        assert!(!is_consented(&root, &repo, &new_hash));
    }

    async fn wait_done(root: &Path, id: &str) -> WorktreeSetupState {
        for _ in 0..200 {
            if let Some(state) = load_state(root, id)
                && state.phase != SetupPhase::Running
            {
                return state;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        load_state(root, id)
            .filter(|state| state.phase != SetupPhase::Running)
            .expect("setup did not finish in time")
    }

    #[cfg(windows)]
    const NEEDS_OK_FILE: &str = "type ok.txt";
    #[cfg(not(windows))]
    const NEEDS_OK_FILE: &str = "cat ok.txt";

    fn recipe_fixture(setup_cmd: &str) -> (TempDir, PathBuf, PathBuf, PathBuf, WorktreeRecord) {
        let dir = TempDir::new().expect("tempdir");
        let root = dir.path().join("managed");
        let repo = dir.path().join("repo");
        let wt = dir.path().join("wt");
        std::fs::create_dir_all(repo.join(".noyce")).expect("noyce dir");
        std::fs::create_dir_all(&wt).expect("wt");
        std::fs::write(repo.join(".env"), "FOO=1\n").expect("env");
        std::fs::write(
            repo.join(".noyce").join("worktree.yaml"),
            format!("copy:\n  - .env\nsetup:\n  - {setup_cmd}\n"),
        )
        .expect("recipe");
        let record = sample_record(&repo, &wt);
        (dir, root, repo, wt, record)
    }

    #[tokio::test]
    async fn retry_resumes_at_failed_step_without_recopying() {
        let (_dir, root, _repo, wt, record) = recipe_fixture(NEEDS_OK_FILE);
        initialize_for_worktree(&root, &record).expect("recipe");
        apply_consent(&root, &record, ConsentDecision::AllowOnce, false);
        let failed = wait_done(&root, &record.session_id).await;
        assert_eq!(failed.phase, SetupPhase::Failed);
        assert_eq!(failed.steps[0].status, StepStatus::Completed);

        std::fs::write(wt.join(".env"), "FOO=edited\n").expect("edit");
        std::fs::write(wt.join("ok.txt"), "ok").expect("marker");
        retry_setup(&root, &record, false);
        let done = wait_done(&root, &record.session_id).await;
        assert_eq!(done.phase, SetupPhase::Completed, "{:?}", done.failure);
        assert_eq!(
            std::fs::read_to_string(wt.join(".env")).expect("env"),
            "FOO=edited\n"
        );
    }

    #[tokio::test]
    async fn skipped_recipe_asks_again_on_retry() {
        let (_dir, root, _repo, wt, record) = recipe_fixture("echo hi");
        initialize_for_worktree(&root, &record).expect("recipe");
        apply_consent(&root, &record, ConsentDecision::Skip, false);
        let retried = retry_setup(&root, &record, false);
        assert_eq!(retried.phase, SetupPhase::AwaitingConsent);
        assert!(!wt.join(".env").exists());
    }

    #[tokio::test]
    async fn second_consent_does_not_start_a_second_run() {
        let (_dir, root, _repo, _wt, record) = recipe_fixture("echo hi");
        initialize_for_worktree(&root, &record).expect("recipe");
        let first = apply_consent(&root, &record, ConsentDecision::AllowOnce, false);
        assert_eq!(first.phase, SetupPhase::Running);
        let second = apply_consent(&root, &record, ConsentDecision::AllowOnce, false);
        assert_ne!(second.phase, SetupPhase::AwaitingConsent);
        let done = wait_done(&root, &record.session_id).await;
        assert_eq!(done.phase, SetupPhase::Completed);
    }

    #[test]
    fn stale_running_state_is_reported_failed_with_recovery() {
        let (_dir, root, repo, wt, record) = recipe_fixture("echo hi");
        let state = WorktreeSetupState {
            session_id: record.session_id.clone(),
            repo: repo.to_string_lossy().into_owned(),
            worktree_path: wt.to_string_lossy().into_owned(),
            recipe_hash: "h".to_owned(),
            phase: SetupPhase::Running,
            copy: vec![],
            setup: vec!["echo hi".to_owned()],
            tabs: vec![],
            steps: vec![SetupStep {
                kind: "setup".to_owned(),
                label: "echo hi".to_owned(),
                status: StepStatus::Running,
                detail: None,
            }],
            failure: None,
            updated_at: now_rfc3339(),
        };
        save_state(&root, &state).expect("save");
        let loaded = load_state(&root, &record.session_id).expect("state");
        assert_eq!(loaded.phase, SetupPhase::Failed);
        assert!(loaded.failure.expect("failure").recovery.contains("Retry"));
    }

    fn try_symlink(target: &Path, link: &Path) -> bool {
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(target, link).is_ok()
        }
        #[cfg(windows)]
        {
            std::os::windows::fs::symlink_dir(target, link).is_ok()
        }
    }

    #[test]
    fn copy_never_writes_through_a_symlinked_destination() {
        let dir = TempDir::new().expect("tempdir");
        let repo = dir.path().join("repo");
        let wt = dir.path().join("wt");
        let outside = dir.path().join("outside");
        std::fs::create_dir_all(repo.join("config")).expect("repo");
        std::fs::create_dir_all(&wt).expect("wt");
        std::fs::create_dir_all(&outside).expect("outside");
        std::fs::write(repo.join("config").join("a.txt"), "data").expect("src");
        if !try_symlink(&outside, &wt.join("config")) {
            return; // symlinks unavailable (unprivileged Windows)
        }
        for overwrite in [false, true] {
            let err = copy_entry(&repo, &wt, "config", overwrite).expect_err("must refuse");
            assert!(err.why.contains("symbolic link"), "{err:?}");
            let err = copy_entry(&repo, &wt, "config/a.txt", overwrite).expect_err("must refuse");
            assert!(err.why.contains("symbolic link"), "{err:?}");
        }
        assert!(!outside.join("a.txt").exists());
    }
}

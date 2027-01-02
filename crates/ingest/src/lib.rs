//! File watching, reconciliation, incremental tailing, and checkpointing
//! of agent logs into the SQLite store (`SPEC §3.5`, `§4.4`).

mod agent_writer;
mod antigravity;
mod ledger_paths;
pub mod live;
pub mod watcher;

pub use agent_writer::{
    AGENT_WRITER_MARKER, agent_writer_folder, agent_writer_runs_folder, register_writer_run,
    register_writer_run_in,
};

use chrono::Utc;
use noyce_adapters::{
    FileCtx, SourceAdapter,
    antigravity::{AntigravityAdapter, extract_conversation_id},
    claude::ClaudeAdapter,
    codex::{CodexAdapter, codex_session_id_from_path},
    opencode::OpenCodeAdapter,
};
use noyce_core::{AgentId, Project, Session, Surface};
use noyce_platform::{
    AgentRoot, detect_local_subscriptions, discover_agent_roots, read_antigravity_fallback_model,
    read_from_offset, read_from_offset_limited,
};
use noyce_store::{Database, SourceCheckpoint};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;
use thiserror::Error;

/// Ingestion engine error type.
#[derive(Debug, Error)]
pub enum Error {
    /// Platform reading error.
    #[error("platform error: {0}")]
    Platform(#[from] noyce_platform::Error),
    /// Store operation error.
    #[error("store error: {0}")]
    Store(#[from] noyce_store::Error),
    /// Standard I/O error.
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

/// Discovered log file candidate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredFile {
    /// Owning agent.
    pub agent: AgentId,
    /// Absolute path to the log file.
    pub path: PathBuf,
}

/// Sizes a directory listing reported for logs on a WSL share, where asking for one file's
/// size is a round trip and the listing already carries it (Windows reads it from the entry).
type ListedSizes = std::collections::HashMap<PathBuf, u64>;

/// Recursively scans agent log directories for parseable log files.
#[must_use]
pub fn scan_log_files(roots: &[AgentRoot]) -> Vec<DiscoveredFile> {
    scan_log_files_sized(roots).0
}

fn scan_log_files_sized(roots: &[AgentRoot]) -> (Vec<DiscoveredFile>, ListedSizes) {
    let mut files = Vec::new();
    let mut sizes = ListedSizes::new();
    for root in roots {
        if !root.exists {
            continue;
        }
        if root.path.is_file() {
            if is_agent_log_file(root.agent, &root.path) {
                files.push(DiscoveredFile {
                    agent: root.agent,
                    path: root.path.clone(),
                });
            }
        } else if root.agent == AgentId::Antigravity {
            // Brain folders hold thousands of artifacts; transcripts sit at a fixed depth.
            for conversation in fs::read_dir(&root.path).into_iter().flatten().flatten() {
                let path = conversation
                    .path()
                    .join(".system_generated")
                    .join("logs")
                    .join("transcript.jsonl");
                if path.is_file() {
                    files.push(DiscoveredFile {
                        agent: root.agent,
                        path,
                    });
                }
            }
        } else {
            // NTFS listings can lag a file another program holds open, so only a WSL share's
            // listing (read from the Linux side) is trusted for sizes.
            let listed = noyce_platform::wsl::is_wsl_path(&root.path).then_some(&mut sizes);
            collect_files_recursively(root.agent, &root.path, &mut files, listed);
        }
    }
    (files, sizes)
}

/// The logs under `roots` that no change notification covers (a WSL share seen from Windows),
/// with the sizes their directory listing gave: one listing per folder, no file opened.
#[must_use]
pub fn list_unwatched_logs(roots: &[AgentRoot]) -> Vec<(DiscoveredFile, u64)> {
    let unwatched: Vec<AgentRoot> = roots
        .iter()
        .filter(|root| noyce_platform::wsl::is_wsl_path(&root.path))
        .cloned()
        .collect();
    if unwatched.is_empty() {
        return Vec::new();
    }
    let (files, sizes) = scan_log_files_sized(&unwatched);
    files
        .into_iter()
        .filter(|file| !is_archived_codex_rollout(&file.path))
        .filter_map(|file| {
            let size = *sizes.get(&file.path)?;
            Some((file, size))
        })
        .collect()
}

/// The agent log at `path`, when it is one under `roots` (a changed path a watcher reported).
#[must_use]
pub fn log_file_for(roots: &[AgentRoot], path: &Path) -> Option<DiscoveredFile> {
    roots
        .iter()
        .filter(|root| root.exists)
        .find(|root| {
            path.starts_with(&root.path)
                || path.starts_with(noyce_platform::canonical_watch_path(&root.path))
        })
        .filter(|root| is_agent_log_file(root.agent, path) && !is_archived_codex_rollout(path))
        .map(|root| DiscoveredFile {
            agent: root.agent,
            path: path.to_path_buf(),
        })
}

fn collect_files_recursively(
    agent: AgentId,
    dir: &Path,
    out: &mut Vec<DiscoveredFile>,
    mut sizes: Option<&mut ListedSizes>,
) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        // The entry's own type costs nothing; asking the path is a call per entry.
        let is_dir = entry.file_type().map_or_else(
            |_| path.is_dir(),
            |kind| kind.is_dir() || kind.is_symlink() && path.is_dir(),
        );
        if is_dir {
            collect_files_recursively(agent, &path, out, sizes.as_deref_mut());
        } else if is_agent_log_file(agent, &path) {
            if let Some(sizes) = sizes.as_deref_mut()
                && let Ok(meta) = entry.metadata()
            {
                sizes.insert(path.clone(), meta.len());
            }
            out.push(DiscoveredFile { agent, path });
        }
    }
}

fn is_agent_log_file(agent: AgentId, path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|s| s.to_str()) else {
        return false;
    };
    match agent {
        AgentId::ClaudeCode => ext.eq_ignore_ascii_case("jsonl"),
        AgentId::Codex => {
            ext.eq_ignore_ascii_case("jsonl")
                && path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .is_some_and(|n| n.starts_with("rollout-"))
                || is_archived_codex_rollout(path)
        }
        AgentId::Antigravity => {
            ext.eq_ignore_ascii_case("jsonl")
                && path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .is_some_and(|n| n == "transcript.jsonl")
        }
        AgentId::OpenCode | AgentId::Acp => ext.eq_ignore_ascii_case("jsonl"),
        AgentId::GenericCli => false,
    }
}

/// Newer Codex versions compress finished rollouts to `rollout-*.jsonl.zst`.
fn is_archived_codex_rollout(path: &Path) -> bool {
    path.file_name()
        .and_then(|s| s.to_str())
        .is_some_and(|n| n.starts_with("rollout-") && n.ends_with(".jsonl.zst"))
}

/// Upper bound for one decompressed archive; larger ones are skipped rather than exhausting memory.
const MAX_ARCHIVE_BYTES: u64 = 256 * 1024 * 1024;

fn decompress_archive(bytes: &[u8]) -> Option<Vec<u8>> {
    use std::io::Read as _;
    let decoder = ruzstd::decoding::StreamingDecoder::new(bytes).ok()?;
    let mut out = Vec::new();
    decoder
        .take(MAX_ARCHIVE_BYTES + 1)
        .read_to_end(&mut out)
        .ok()?;
    (out.len() as u64 <= MAX_ARCHIVE_BYTES).then_some(out)
}

/// Most bytes of one log read and parsed at a time. A longer unread part is read in several
/// pieces, each ending at a complete line and committed with its own checkpoint, and other
/// files get a turn in between. This is also the longest line ingest accepts: a longer one is
/// skipped as malformed rather than held in memory.
const MAX_READ_BYTES: u64 = 64 * 1024 * 1024;

#[cfg(not(test))]
fn read_limit() -> u64 {
    MAX_READ_BYTES
}

// Tests lower the limit on their own thread only, so parallel tests keep the real one.
#[cfg(test)]
thread_local! {
    #[allow(clippy::missing_const_for_thread_local)]
    static READ_LIMIT: std::cell::Cell<u64> = const { std::cell::Cell::new(MAX_READ_BYTES) };
}

#[cfg(test)]
fn read_limit() -> u64 {
    READ_LIMIT.with(std::cell::Cell::get)
}

/// The offset just past the next newline at or after `from`, reading 1 MiB at a time; `None`
/// when the file ends first (the line is still being written).
fn offset_after_next_newline(path: &Path, from: u64) -> Option<u64> {
    const STEP: u64 = 1024 * 1024;
    let mut at = from;
    loop {
        let chunk = read_from_offset_limited(path, at, STEP).ok()?;
        if chunk.effective_start_offset != at || chunk.bytes.is_empty() {
            return None;
        }
        if let Some(i) = chunk.bytes.iter().position(|b| *b == b'\n') {
            return Some(at + i as u64 + 1);
        }
        at += chunk.bytes.len() as u64;
    }
}

fn complete_jsonl_prefix_len(bytes: &[u8]) -> usize {
    bytes
        .iter()
        .rposition(|byte| *byte == b'\n')
        .map_or(0, |i| i + 1)
}

fn resolve_full_transcript(path: &Path, bytes: &[u8]) -> Vec<u8> {
    use serde_json::Value;
    let truncated = |value: &Value| {
        value.get("truncated_fields").is_some()
            || value
                .get("content")
                .and_then(Value::as_str)
                .is_some_and(|text| text.contains("<truncated "))
    };
    let lines: Vec<_> = bytes.split_inclusive(|byte| *byte == b'\n').collect();
    if !lines
        .iter()
        .any(|line| serde_json::from_slice::<Value>(line).is_ok_and(|v| truncated(&v)))
    {
        return bytes.to_vec();
    }
    let Ok(full) = read_from_offset_limited(
        &path.with_file_name("transcript_full.jsonl"),
        0,
        read_limit(),
    ) else {
        return bytes.to_vec();
    };
    let full: std::collections::HashMap<_, _> = full.bytes
        [..complete_jsonl_prefix_len(&full.bytes)]
        .split(|byte| *byte == b'\n')
        .filter_map(|line| {
            let value: Value = serde_json::from_slice(line).ok()?;
            let index = value.get("step_index")?.as_u64()?;
            (!truncated(&value)).then_some((index, value))
        })
        .collect();
    let mut resolved = Vec::new();
    for line in lines {
        let replacement = serde_json::from_slice::<Value>(line)
            .ok()
            .filter(|value| truncated(value))
            .and_then(|value| value.get("step_index")?.as_u64())
            .and_then(|index| full.get(&index));
        if let Some(value) = replacement.and_then(|value| serde_json::to_vec(value).ok()) {
            resolved.extend(value);
            resolved.push(b'\n');
        } else {
            resolved.extend_from_slice(line);
        }
    }
    resolved
}

/// Resolves a session folder to its repository: the Git remote when there is one, otherwise the
/// repository root (worktrees and subfolders share their repository). Scratch folders, unassigned
/// folders and folders outside any usable repository keep their path identity.
#[must_use]
pub fn resolve_project(project: &Project) -> Project {
    if project.is_unassigned() || project.is_scratch() {
        return project.clone();
    }
    let (root, remote) = noyce_platform::resolve_git_repo_and_remote(Path::new(&project.repo_root));
    let Some(root) = root else {
        return project.clone();
    };
    // A project already keyed by its remote keeps that key even when the folder has none. One with
    // a login in its address follows the folder: a new token would otherwise split its chats. Not
    // to another repository, as the one around a folder that was deleted.
    let remote = if project.address() != project.canonical_key {
        let same = |remote: &String| {
            Project::from_origin(Some(remote), &project.repo_root, None).address()
                == project.address()
        };
        remote
            .filter(same)
            .or_else(|| Some(project.canonical_key.clone()))
    } else if project.has_remote_key() {
        Some(project.canonical_key.clone())
    } else {
        remote
    };
    let mut resolved = Project::from_origin(
        remote.as_deref(),
        &root.to_string_lossy(),
        project.git_branch.as_deref(),
    );
    if resolved.is_unassigned() || resolved.is_scratch() {
        return project.clone();
    }
    // People know a project by its folder; a renamed remote would otherwise show an old name.
    if let Some(folder) = root.file_name().and_then(|name| name.to_str()) {
        folder.clone_into(&mut resolved.name);
    }
    resolved
}

/// Resolves the projects of a freshly parsed batch and points its sessions at the resolved ids.
///
/// Returns each session's own folder (before resolution; none for Unassigned), so resume can start
/// the agent where the session ran even when its project merges several folders.
fn resolve_batch_projects(batch: &mut noyce_adapters::ParsedBatch) -> Vec<(String, String)> {
    let cwds = batch
        .sessions
        .iter()
        .filter_map(|session| {
            let project = batch.projects.iter().find(|p| p.id == session.project_id)?;
            (!project.is_unassigned()).then(|| (session.id.clone(), project.repo_root.clone()))
        })
        .collect();
    for project in &mut batch.projects {
        let resolved = resolve_project(project);
        if resolved.id == project.id {
            *project = resolved;
            continue;
        }
        for session in batch
            .sessions
            .iter_mut()
            .filter(|session| session.project_id == project.id)
        {
            session.project_id.clone_from(&resolved.id);
        }
        *project = resolved;
    }
    cwds
}

/// Rewrites Linux project folders parsed from a WSL log (`/home/a/x`) to their UNC
/// spelling (`\\wsl.localhost\<distro>\home\a\x`) so they share the Windows project
/// key normalization and can be resolved, launched and tagged (ADR 0060).
fn map_wsl_projects(batch: &mut noyce_adapters::ParsedBatch, distro: &str) {
    // Limits belong to the account signed in inside this distro, so tag its readings.
    for quota in &mut batch.quota_snapshots {
        quota.origin = format!("wsl:{distro}");
    }
    for project in &mut batch.projects {
        if project.is_unassigned() {
            continue;
        }
        let Some(unc) = noyce_core::wsl::linux_to_unc(distro, &project.repo_root) else {
            continue;
        };
        let mapped = Project::from_origin(
            project
                .has_remote_key()
                .then_some(project.canonical_key.as_str()),
            &unc,
            project.git_branch.as_deref(),
        );
        for session in batch
            .sessions
            .iter_mut()
            .filter(|session| session.project_id == project.id)
        {
            session.project_id.clone_from(&mapped.id);
        }
        *project = mapped;
    }
}

/// Maps folders a Claude Code log reports back to the folder the chat started in. Claude stores a
/// chat under `projects/<start folder, encoded>/`, and `claude --resume` finds it only from that
/// folder. Folders with no matching ancestor (the agent ran `cd` elsewhere, or Claude shortened a
/// long name) move out of `cwds` and are returned: they may fill an empty folder, never replace one.
fn keep_claude_start_folders(
    transcript: &Path,
    cwds: &mut Vec<(String, String)>,
) -> Vec<(String, String)> {
    let mut unmatched = Vec::new();
    // A subagent's log sits under its parent's folder but may run in its own worktree.
    if transcript
        .components()
        .any(|c| c.as_os_str() == "subagents")
    {
        return unmatched;
    }
    let Some(encoded) = transcript
        .ancestors()
        .find(|dir| {
            dir.parent()
                .and_then(Path::file_name)
                .is_some_and(|name| name == "projects")
        })
        .and_then(Path::file_name)
        .map(|name| name.to_string_lossy().into_owned())
    else {
        return unmatched;
    };
    for (session, cwd) in std::mem::take(cwds) {
        match noyce_core::claude_start_folder(&cwd, &encoded) {
            Some(start) => cwds.push((session, start.to_owned())),
            None => unmatched.push((session, cwd)),
        }
    }
    unmatched
}

fn record_cwds(db: &Database, cwds: &[(String, String)], fallback: &[(String, String)]) {
    for (session, cwd) in cwds {
        if let Err(error) = db.record_observed_session_cwd(session, cwd) {
            tracing::warn!("session folder could not be recorded: {error}");
        }
    }
    for (session, cwd) in fallback {
        if let Err(error) = db.record_missing_session_cwd(session, cwd) {
            tracing::warn!("session folder could not be recorded: {error}");
        }
    }
}

/// Recomputes the derived identity of every stored project (names, merged spellings, repository
/// roots). Sessions, usage and chat are untouched; only project rows are merged or renamed.
///
/// # Errors
/// Returns [`Error`] if the store fails.
pub fn reproject_all(db: &mut Database) -> Result<usize, Error> {
    let mut changed = 0;
    if let Err(error) = db.repair_claude_start_folders() {
        tracing::warn!("Claude chat folders could not be repaired: {error}");
    }
    for project in db.list_projects()? {
        // A project with no local folder (a chat on an SSH machine, keyed by host and folder)
        // cannot be derived again here: an alias such as `devbox` would turn it into "unknown".
        if project.repo_root.is_empty() && !project.is_unassigned() {
            continue;
        }
        // A remote-keyed project keeps its key (the stored key is already normalized).
        let remote = project
            .has_remote_key()
            .then_some(project.canonical_key.as_str());
        let target =
            resolve_project_cached(remote, &project.repo_root, project.git_branch.as_deref());
        if target.id != project.id
            || target.name != project.name
            || target.repo_root != project.repo_root
        {
            if target.id != project.id && !target.is_unassigned() {
                // Before the merge a stored project is one folder: each session's own.
                db.backfill_session_cwd(&project.id, &project.repo_root)?;
            }
            db.reassign_project(&project.id, &target)?;
            changed += 1;
        }
    }
    Ok(changed)
}

/// How long one folder's repository lookup is reused by [`reproject_all`]. Every ingestion pass
/// reprojects every stored project (twice), and each lookup walks the folder's parents checking
/// for `.git`: a few hundred projects, many on a WSL share or in folders that no longer exist,
/// cost a third of a second per run, every pass. A repository created or moved is still picked
/// up, within this long.
const RESOLVE_REUSE: std::time::Duration = std::time::Duration::from_secs(5 * 60);

type ResolveKey = (Option<String>, String, Option<String>);

static RESOLVED: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<ResolveKey, (std::time::Instant, Project)>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

/// [`resolve_project`] for a stored project, reusing a lookup made within [`RESOLVE_REUSE`].
fn resolve_project_cached(remote: Option<&str>, repo_root: &str, branch: Option<&str>) -> Project {
    resolve_project_reusing(remote, repo_root, branch, RESOLVE_REUSE)
}

fn resolve_project_reusing(
    remote: Option<&str>,
    repo_root: &str,
    branch: Option<&str>,
    reuse: std::time::Duration,
) -> Project {
    let key = (
        remote.map(str::to_owned),
        repo_root.to_owned(),
        branch.map(str::to_owned),
    );
    if let Some((at, project)) = RESOLVED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&key)
        && at.elapsed() < reuse
    {
        return project.clone();
    }
    let resolved = resolve_project(&Project::from_origin(remote, repo_root, branch));
    RESOLVED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(key, (std::time::Instant::now(), resolved.clone()));
    resolved
}

/// The moment `NOYCE_INGEST_SINCE` names (whole seconds since 1970), when it is set. A sweep
/// leaves every log last written before it unread. It is for a Noyce started for one job on a
/// computer with years of agent history, such as the desktop benchmark's own: reading all of it
/// takes minutes and the job never looks at it. A chat written to from that moment on is read
/// whole. Anything that is not a number of seconds counts as not set.
fn ingest_since() -> Option<std::time::SystemTime> {
    since_from(noyce_core::env::var("INGEST_SINCE").ok().as_deref())
}

fn since_from(seconds: Option<&str>) -> Option<std::time::SystemTime> {
    let seconds = seconds?.trim().parse().ok()?;
    UNIX_EPOCH.checked_add(std::time::Duration::from_secs(seconds))
}

/// Drops the logs last written before `since`. One whose time cannot be read is kept.
fn keep_written_since(files: &mut Vec<DiscoveredFile>, since: std::time::SystemTime) {
    files.retain(|file| {
        fs::metadata(&file.path)
            .and_then(|meta| meta.modified())
            .map_or(true, |written| written >= since)
    });
}

/// What one ingestion pass changed, so live chats can be followed closely and their viewers told.
#[derive(Debug, Default)]
pub struct PassReport {
    /// New token usage records.
    pub records: u64,
    /// Log files that had new bytes, with the size read up to and when the file last changed.
    pub grown: Vec<(DiscoveredFile, u64, Option<std::time::SystemTime>)>,
    /// Sessions whose chat or metadata were written.
    pub sessions: std::collections::BTreeSet<String>,
    /// Earliest `turn_index` written per session in this pass, so older-turn edits can force a full chat read.
    pub min_turns: std::collections::BTreeMap<String, u64>,
    /// The agent roots the pass looked in.
    pub roots: Vec<AgentRoot>,
    /// Logs that could not be read this time (worth trying again).
    pub unread: Vec<PathBuf>,
}

/// Ingests all available agent logs across discovered roots in one synchronous pass.
///
/// # Errors
/// Returns [`Error`] if database commit or reading fails.
pub fn ingest_all(db: &mut Database) -> Result<u64, Error> {
    ingest_all_report(db, &|_| false).map(|report| report.records)
}

/// Ingests only `files` (logs already known to be live), skipping the tree-wide scan and the
/// slower whole-store upkeep a full pass does. Reads only bytes appended since the checkpoint.
///
/// # Errors
/// Returns [`Error`] if database commit or reading fails.
pub fn ingest_paths(
    db: &mut Database,
    roots: &[AgentRoot],
    files: &[DiscoveredFile],
) -> Result<PassReport, Error> {
    let mut report = PassReport::default();
    let agy = if files.iter().any(|f| f.agent == AgentId::Antigravity) {
        let ids: Vec<&str> = files
            .iter()
            .filter(|f| f.agent == AgentId::Antigravity)
            .map(|f| extract_conversation_id(f.path.to_str().unwrap_or_default()))
            .collect();
        antigravity::Catalog::scan_only(roots, &ids)
    } else {
        antigravity::Catalog::default()
    };
    report.records = ingest_file_list(db, &agy, files, &ListedSizes::new(), false, &mut report)?.0;
    Ok(report)
}

/// [`ingest_all`], also reporting which files grew and which sessions changed. Logs for which
/// `followed` is true are left to whoever follows them (see [`ingest_paths`]).
///
/// # Errors
/// Returns [`Error`] if database commit or reading fails.
pub fn ingest_all_report(
    db: &mut Database,
    followed: &dyn Fn(&Path) -> bool,
) -> Result<PassReport, Error> {
    let mut report = PassReport::default();
    reproject_all(db)?;
    let roots = discover_agent_roots();
    let (mut discovered, sizes) = scan_log_files_sized(&roots);
    let repair_chat_format = db.chat_format_needs_repair()?;
    if !repair_chat_format {
        discovered.retain(|file| !followed(&file.path));
    }
    if let Some(since) = ingest_since() {
        keep_written_since(&mut discovered, since);
    }
    let total = ingest_files_report(
        db,
        &roots,
        &discovered,
        &sizes,
        repair_chat_format,
        &mut report,
    )?;
    report.records = total;
    report.roots = roots;
    // The host's readings plus one file per WSL distro whose Claude Code was integrated.
    let home = noyce_platform::noyce_home();
    let mut files = vec![home.join(CLAUDE_LIMITS_FILE)];
    if let Ok(entries) = fs::read_dir(&home) {
        files.extend(entries.flatten().map(|e| e.path()).filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("claude-limits-") && n.ends_with(".json"))
        }));
    }
    for file in files {
        ingest_claude_status_limits(db, &file)?;
    }
    Ok(report)
}

/// Written by `noyce statusline` from Claude Code's status line input.
pub const CLAUDE_LIMITS_FILE: &str = "claude-limits.json";

pub use noyce_core::wsl::valid_origin as valid_limits_origin;

/// The limits file for `origin`: the host keeps `claude-limits.json`, a distro its own file.
#[must_use]
pub fn claude_limits_file(origin: &str) -> String {
    match origin.strip_prefix("wsl:") {
        Some(distro) if valid_limits_origin(origin) => format!("claude-limits-wsl-{distro}.json"),
        _ => CLAUDE_LIMITS_FILE.to_owned(),
    }
}

fn ingest_claude_status_limits(db: &mut Database, path: &Path) -> Result<(), Error> {
    let Ok(bytes) = fs::read(path) else {
        return Ok(());
    };
    let path_str = path.to_string_lossy().into_owned();
    // The file is a few hundred bytes of limits only, so its content is the fingerprint.
    let fingerprint = String::from_utf8_lossy(&bytes).into_owned();
    if db
        .get_checkpoint(&path_str)?
        .is_some_and(|checkpoint| checkpoint.fingerprint == fingerprint)
    {
        return Ok(());
    }
    let quota = noyce_adapters::claude::parse_status_limits(&bytes);
    let size = bytes.len() as u64;
    db.commit_batch(
        &[],
        &[],
        &[],
        &[],
        &quota,
        &SourceCheckpoint {
            file_path: path_str,
            last_read_offset: size,
            file_size: size,
            fingerprint,
            last_ingested_at: Utc::now(),
        },
    )?;
    Ok(())
}

#[cfg(test)]
fn ingest_files(
    db: &mut Database,
    roots: &[AgentRoot],
    discovered: &[DiscoveredFile],
    repair_chat_format: bool,
) -> Result<u64, Error> {
    ingest_files_report(
        db,
        roots,
        discovered,
        &ListedSizes::new(),
        repair_chat_format,
        &mut PassReport::default(),
    )
}

fn ingest_files_report(
    db: &mut Database,
    roots: &[AgentRoot],
    discovered: &[DiscoveredFile],
    sizes: &ListedSizes,
    repair_chat_format: bool,
    report: &mut PassReport,
) -> Result<u64, Error> {
    let agy = antigravity::Catalog::scan(roots);
    let (mut total_records_ingested, repair_complete) =
        ingest_file_list(db, &agy, discovered, sizes, repair_chat_format, report)?;

    if repair_chat_format {
        if repair_complete {
            db.finish_chat_format_repair()?;
        }
        return ingest_files_report(db, roots, discovered, sizes, false, report);
    }
    refresh_native_titles(db, roots)?;
    agy.repair_surfaces(db)?;
    total_records_ingested += antigravity::ingest_trajectories(db, &agy)?;

    let detected_subs = detect_local_subscriptions();
    let _ = db.auto_populate_subscriptions(
        detected_subs.anthropic.map(|(p, _)| p),
        detected_subs.google.map(|(p, _)| p),
    );

    Ok(total_records_ingested)
}

static ONE_FILE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Reads each file from its checkpoint and commits what it parsed. Returns the usage records
/// added and whether every file could be read (a chat-format repair only finishes then).
fn ingest_file_list(
    db: &mut Database,
    agy: &antigravity::Catalog,
    discovered: &[DiscoveredFile],
    sizes: &ListedSizes,
    repair_chat_format: bool,
    report: &mut PassReport,
) -> Result<(u64, bool), Error> {
    let mut total_records_ingested = 0;
    let mut repair_complete = true;

    let agy_fallback_model = if discovered.iter().any(|f| f.agent == AgentId::Antigravity) {
        read_antigravity_fallback_model()
    } else {
        None
    };

    // A file with more unread bytes than one read takes goes back in the queue after each
    // piece, so other files (and the live follower) get the lock in between.
    let mut queue: std::collections::VecDeque<&DiscoveredFile> = discovered.iter().collect();
    // Where the next piece of a file being repaired starts (repairs keep no checkpoint).
    let mut repair_offsets: std::collections::HashMap<&Path, u64> =
        std::collections::HashMap::new();
    while let Some(file) = queue.pop_front() {
        // From the checkpoint read to its commit, so a sweep and the live follower never both
        // read the same new bytes; either waits for one piece of one file at most.
        let _one_file = ONE_FILE_AT_A_TIME
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let path_str = file.path.to_string_lossy().into_owned();
        let checkpoint = match db.get_checkpoint(&path_str) {
            Ok(cp) => cp,
            Err(e) => {
                tracing::warn!("skipping checkpoint lookup for {path_str}: {e}");
                repair_complete = false;
                continue;
            }
        };
        let start_offset = checkpoint.as_ref().map_or(0, |c| c.last_read_offset);
        let archived = is_archived_codex_rollout(&file.path);

        let file_fingerprint = if archived {
            fs::metadata(&file.path).ok().and_then(|meta| {
                let modified = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
                Some(format!("{}:{}", meta.len(), modified.as_nanos()))
            })
        } else {
            None
        };
        if !repair_chat_format
            && file_fingerprint.as_ref().is_some_and(|fingerprint| {
                checkpoint
                    .as_ref()
                    .is_some_and(|cp| &cp.fingerprint == fingerprint)
            })
        {
            continue;
        }
        // A log whose size has not moved since it was last read has nothing new: one metadata
        // call instead of opening and reading it (each is a round trip on a WSL share).
        if !archived
            && !repair_chat_format
            && let Some(cp) = &checkpoint
            && sizes
                .get(&file.path)
                .copied()
                .or_else(|| fs::metadata(&file.path).ok().map(|meta| meta.len()))
                == Some(cp.file_size)
        {
            continue;
        }

        let read_offset = if archived {
            0
        } else if repair_chat_format {
            repair_offsets
                .get(file.path.as_path())
                .copied()
                .unwrap_or(0)
        } else {
            start_offset
        };
        // An archive is decompressed whole (capped below), so its compressed size is capped too.
        let limit = if archived {
            MAX_ARCHIVE_BYTES + 1
        } else {
            read_limit()
        };
        let Ok(mut read_result) = read_from_offset_limited(&file.path, read_offset, limit) else {
            repair_complete = false;
            report.unread.push(file.path.clone());
            continue;
        };
        if archived && read_result.bytes.len() as u64 > MAX_ARCHIVE_BYTES {
            tracing::warn!("skipping a Codex archive larger than 256 MiB");
            continue;
        }
        let chunk_end = read_result.effective_start_offset + read_result.bytes.len() as u64;
        // More bytes remain after this piece (never for an archive, read whole).
        let more = !archived && chunk_end < read_result.file_size;
        if archived {
            let Some(bytes) = decompress_archive(&read_result.bytes) else {
                tracing::warn!("skipping unreadable Codex archive");
                continue;
            };
            read_result.bytes = bytes;
        }
        if read_result.bytes.is_empty() && read_offset == read_result.file_size {
            continue;
        }

        let fallback_model = match file.agent {
            AgentId::Codex => {
                let sid =
                    Session::compose_id(AgentId::Codex, codex_session_id_from_path(&path_str));
                db.get_session_model(&sid)
            }
            AgentId::Antigravity => {
                let sid =
                    Session::compose_id(AgentId::Antigravity, extract_conversation_id(&path_str));
                // The last model chosen in the 2.0 app says nothing about CLI or IDE sessions.
                db.get_session_model(&sid).or_else(|| {
                    (agy.owner(extract_conversation_id(&path_str)) == Some(Surface::DesktopApp))
                        .then(|| agy_fallback_model.clone())
                        .flatten()
                })
            }
            _ => None,
        };

        let codex_session = (file.agent == AgentId::Codex)
            .then(|| Session::compose_id(AgentId::Codex, codex_session_id_from_path(&path_str)));
        let fallback_cwd = if let Some(id) = codex_session.as_deref() {
            db.get_session_focus_target(id)?
                .and_then(|target| target.repo_root)
        } else if file.agent == AgentId::Antigravity {
            let conv_id = extract_conversation_id(&path_str);
            db.find_antigravity_workspace(conv_id)
        } else {
            None
        };

        let ctx = FileCtx {
            source_path: path_str.clone(),
            source_offset: read_result.effective_start_offset,
            fallback_model,
            fallback_cwd,
            fallback_state: codex_session
                .as_deref()
                .map(|id| db.session_state(id))
                .transpose()?
                .flatten(),
            open_steps: db.ledger_open_steps(&path_str)?,
        };

        let mut adapter: Box<dyn SourceAdapter> = match file.agent {
            AgentId::ClaudeCode => Box::new(ClaudeAdapter::new()),
            AgentId::Codex => Box::new(CodexAdapter::new()),
            AgentId::Antigravity => Box::new(AntigravityAdapter::new().with_usage_from_trajectory(
                agy.usage_from_trajectory(db, extract_conversation_id(&path_str)),
            )),
            AgentId::OpenCode => Box::new(OpenCodeAdapter::new()),
            AgentId::Acp => Box::new(noyce_adapters::acp::AcpAdapter::new()),
            AgentId::GenericCli => continue,
        };

        let parsed_len = if archived {
            read_result.bytes.len()
        } else {
            complete_jsonl_prefix_len(&read_result.bytes)
        };
        if parsed_len == 0 {
            // A full piece with no line end is a line longer than ingest accepts: skip it as
            // malformed once it is complete, instead of reading it again on every pass.
            if more
                && !repair_chat_format
                && let Some(next) =
                    offset_after_next_newline(&file.path, read_result.effective_start_offset)
            {
                tracing::warn!("skipping a log line longer than 64 MiB");
                let skipped = SourceCheckpoint {
                    file_path: path_str.clone(),
                    last_read_offset: next,
                    file_size: next,
                    fingerprint: format!("{next}:{next}"),
                    last_ingested_at: Utc::now(),
                };
                if db
                    .commit_batch_with_chat(&[], &[], &[], &[], &[], &skipped, &[])
                    .is_ok()
                {
                    queue.push_back(file);
                }
            }
            continue;
        }
        let piece_end = read_result.effective_start_offset + parsed_len as u64;
        // The size this read accounts for: the whole file once it is read to the end, else the
        // end of this piece, so the next pass does not mistake the rest for already read.
        let seen_size = if more {
            piece_end
        } else {
            read_result.file_size
        };
        let parse_bytes = if file.agent == AgentId::Antigravity {
            resolve_full_transcript(&file.path, &read_result.bytes[..parsed_len])
        } else {
            read_result.bytes[..parsed_len].to_vec()
        };
        let mut batch = adapter.parse(&ctx, &parse_bytes);
        // Noyce's own one-shot writer runs (commit messages, pull request text) are not chats.
        agent_writer::drop_writer_sessions(&mut batch);
        if file.agent == AgentId::Antigravity
            && let Some(owner) = agy.owner(extract_conversation_id(&path_str))
        {
            for session in &mut batch.sessions {
                session.surface = owner;
            }
        }
        if let Some(distro) = noyce_core::wsl::distro_of(&path_str) {
            map_wsl_projects(&mut batch, distro);
        }
        let mut cwds = resolve_batch_projects(&mut batch);
        let fallback_cwds = if file.agent == AgentId::ClaudeCode {
            keep_claude_start_folders(&file.path, &mut cwds)
        } else {
            Vec::new()
        };
        ledger_paths::relative_to_checkout(
            db,
            &mut batch.tool_steps,
            &batch.sessions,
            &[cwds.as_slice(), fallback_cwds.as_slice()].concat(),
        );
        if repair_chat_format {
            db.repair_chat_contents(&batch.chat_events)?;
            db.repair_session_metadata(&batch.projects, &batch.sessions)?;
            record_cwds(db, &cwds, &fallback_cwds);
            if more {
                repair_offsets.insert(file.path.as_path(), piece_end);
                queue.push_back(file);
            }
            continue;
        }
        if archived
            && batch.parse_errors > 0
            && batch.usage_records.is_empty()
            && batch.chat_events.is_empty()
        {
            continue;
        }
        total_records_ingested += batch.usage_records.len() as u64;

        let new_offset = piece_end;
        let new_checkpoint = SourceCheckpoint {
            file_path: path_str.clone(),
            last_read_offset: new_offset,
            file_size: seen_size,
            fingerprint: file_fingerprint.unwrap_or_else(|| format!("{seen_size}:{new_offset}")),
            last_ingested_at: Utc::now(),
        };

        if let Err(e) = db.commit_batch_with_ledger(
            &batch.projects,
            &batch.sessions,
            &batch.usage_records,
            &batch.activity_events,
            &batch.quota_snapshots,
            &new_checkpoint,
            &batch.chat_events,
            &batch.tool_steps,
        ) {
            tracing::warn!("failed to commit batch for {path_str}: {e}");
        } else {
            record_cwds(db, &cwds, &fallback_cwds);
            report
                .sessions
                .extend(batch.sessions.iter().map(|s| s.id.clone()));
            report
                .sessions
                .extend(batch.chat_events.iter().map(|e| e.session_id.clone()));
            for event in &batch.chat_events {
                if let Ok(turn) = u64::try_from(event.turn_index) {
                    report
                        .min_turns
                        .entry(event.session_id.clone())
                        .and_modify(|min| *min = (*min).min(turn))
                        .or_insert(turn);
                }
            }
            if !archived {
                let modified = fs::metadata(&file.path).and_then(|m| m.modified()).ok();
                report.grown.push((file.clone(), seen_size, modified));
            }
            if more {
                queue.push_back(file);
            }
        }
        import_native_titles(db, file.agent, &read_result.bytes[..parsed_len])?;
        if file.agent == AgentId::ClaudeCode {
            import_subagent_label(db, &path_str);
        }
    }
    Ok((total_records_ingested, repair_complete))
}

/// Names a Claude subagent from the `agent-<id>.meta.json` Claude Code writes beside its transcript.
fn import_subagent_label(db: &Database, transcript: &str) {
    let Some((sidecar, id)) = noyce_adapters::claude::subagent_sidecar(transcript) else {
        return;
    };
    if !fs::metadata(&sidecar).is_ok_and(|metadata| metadata.len() <= 64 * 1024) {
        return;
    }
    if let Some(label) = fs::read(&sidecar)
        .ok()
        .and_then(|bytes| noyce_adapters::claude::subagent_label_from_meta(&bytes))
        && let Err(error) = db.update_native_session_title(&id, &label)
    {
        tracing::warn!("failed to name subagent: {error}");
    }
}

fn import_native_titles(db: &Database, agent: AgentId, bytes: &[u8]) -> Result<(), Error> {
    for (id, title) in noyce_adapters::titles::native_session_titles(agent, bytes) {
        db.update_native_session_title(&id, &title)?;
    }
    for (id, title) in noyce_adapters::titles::generated_session_titles(agent, bytes) {
        db.name_untitled_session(&id, &title)?;
    }
    Ok(())
}

fn refresh_native_titles(db: &Database, roots: &[AgentRoot]) -> Result<(), Error> {
    for root in roots.iter().filter(|root| root.exists) {
        let paths = match root.agent {
            AgentId::Codex => root
                .path
                .parent()
                .map(|parent| vec![parent.join("session_index.jsonl")])
                .unwrap_or_default(),
            AgentId::ClaudeCode => fs::read_dir(&root.path)
                .into_iter()
                .flatten()
                .flatten()
                .filter(|entry| entry.path().is_dir())
                .map(|entry| entry.path().join("sessions-index.json"))
                .collect(),
            _ => Vec::new(),
        };
        for path in paths {
            if !fs::metadata(&path).is_ok_and(|metadata| metadata.len() <= 8 * 1024 * 1024) {
                continue;
            }
            if let Ok(read) = read_from_offset(&path, 0) {
                import_native_titles(db, root.agent, &read.bytes)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod antigravity_tests;
#[cfg(test)]
mod antigravity_title_tests;
#[cfg(test)]
mod project_tests;

#[cfg(test)]
mod tests {
    #[test]
    fn wsl_status_limits_keep_their_origin_and_never_replace_the_hosts() {
        let dir = tempfile::tempdir().expect("temp");
        let limits = |origin: &str, used: f64| {
            serde_json::json!({
                "observed_at": chrono::Utc::now().to_rfc3339(),
                "origin": origin,
                "rate_limits": {"five_hour": {"used_percentage": used, "resets_at": chrono::Utc::now().timestamp() + 3600}},
            })
            .to_string()
        };
        let host = dir.path().join(super::claude_limits_file(""));
        let wsl = dir
            .path()
            .join(super::claude_limits_file("wsl:Ubuntu-22.04"));
        assert_ne!(host, wsl);
        std::fs::write(&host, limits("", 10.0)).expect("host");
        std::fs::write(&wsl, limits("wsl:Ubuntu-22.04", 80.0)).expect("wsl");
        let mut db = noyce_store::Database::open_in_memory().expect("db");
        super::ingest_claude_status_limits(&mut db, &host).expect("host ingest");
        super::ingest_claude_status_limits(&mut db, &wsl).expect("wsl ingest");
        let mut origins: Vec<_> = db
            .get_latest_quota_snapshots()
            .expect("quota")
            .into_iter()
            .filter(|q| q.provider == "claude-code")
            .map(|q| q.origin)
            .collect();
        origins.sort();
        origins.dedup();
        assert_eq!(origins, ["", "wsl:Ubuntu-22.04"]);
        assert!(
            !super::valid_limits_origin("wsl:../x"),
            "a distro name cannot leave the folder"
        );
        assert_eq!(
            super::claude_limits_file("wsl:../x"),
            super::CLAUDE_LIMITS_FILE
        );
    }

    #[test]
    fn legacy_markdown_repairs_from_native_source_without_rewinding_checkpoint() {
        const CHILD: &str = "NOYCE_TEST_CHAT_REPAIR";
        if std::env::var_os(CHILD).is_none() {
            let root = tempfile::tempdir().expect("root");
            let status=std::process::Command::new(std::env::current_exe().expect("test binary"))
                .args(["--exact","tests::legacy_markdown_repairs_from_native_source_without_rewinding_checkpoint"])
                .env(CHILD,root.path()).env("NOYCE_HOME",root.path()).env("HOME",root.path()).env("USERPROFILE",root.path())
                .env("APPDATA",root.path()).env("LOCALAPPDATA",root.path()).env("XDG_CONFIG_HOME",root.path()).env("XDG_DATA_HOME",root.path())
                .env("CODEX_HOME",root.path().join("codex")).env("CLAUDE_CONFIG_DIR",root.path().join("claude")).env("GEMINI_HOME",root.path().join("gemini"))
                .status().expect("isolated test");
            assert!(status.success());
            return;
        }
        use super::*;
        let root = PathBuf::from(std::env::var_os(CHILD).expect("root"));
        let directory = root.join("codex").join("sessions");
        fs::create_dir_all(&directory).expect("sessions");
        let path = directory.join("rollout-format.jsonl");
        let markdown = "# Result\n\n- one\n- two\n\n```rust\nlet x = 1;\n```";
        let bytes = format!(
            "{}\n{}\n",
            serde_json::json!({"type":"session_meta","timestamp":"2026-11-02T00:00:00Z","payload":{"id":"format","cwd":"/workspace"}}),
            serde_json::json!({"type":"response_item","timestamp":"2026-11-02T00:00:01Z","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":markdown}]}})
        );
        fs::write(&path, &bytes).expect("native log");
        let context = FileCtx {
            source_path: path.to_string_lossy().into_owned(),
            ..FileCtx::default()
        };
        let mut batch = CodexAdapter::new().parse(&context, bytes.as_bytes());
        let expected_project = batch.sessions[0].project_id.clone();
        let original_project = batch.projects[0].clone();
        batch.sessions[0].project_id = noyce_core::Project::from_origin(None, "/unknown", None).id;
        batch
            .projects
            .push(noyce_core::Project::from_origin(None, "/unknown", None));
        batch.chat_events[0].content = markdown.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut db = Database::open_in_memory().expect("db");
        let checkpoint = SourceCheckpoint {
            file_path: context.source_path.clone(),
            last_read_offset: bytes.len() as u64,
            file_size: bytes.len() as u64,
            fingerprint: "original".into(),
            last_ingested_at: Utc::now(),
        };
        db.commit_batch_with_chat(
            &batch.projects,
            &batch.sessions,
            &batch.usage_records,
            &batch.activity_events,
            &batch.quota_snapshots,
            &checkpoint,
            &batch.chat_events,
        )
        .expect("legacy chat");
        let event_id = batch.chat_events[0].event_id.clone();
        let fresh = directory.join("rollout-fresh.jsonl");
        fs::write(
            &fresh,
            bytes.replace("\"id\":\"format\"", "\"id\":\"fresh\""),
        )
        .expect("new log");
        let roots = discover_agent_roots();
        let discovered = scan_log_files(&roots);
        let unavailable = root.join("temporarily-unavailable.jsonl");
        fs::rename(&path, &unavailable).expect("source disappears after discovery");
        ingest_files(&mut db, &roots, &discovered, true)
            .expect("continue despite unreadable source");
        assert!(db.chat_format_needs_repair().expect("repair pending"));
        assert_eq!(
            db.get_session_chat("codex:fresh", None)
                .expect("normal ingestion")
                .len(),
            1
        );
        assert_eq!(
            db.get_session_chat("codex:format", None)
                .expect("legacy chat")[0]
                .content,
            batch.chat_events[0].content
        );
        fs::rename(unavailable, &path).expect("source becomes readable");
        ingest_all(&mut db).expect("repair");
        let chat = db.get_session_chat("codex:format", None).expect("chat");
        assert_eq!(chat[0].content, markdown);
        assert_eq!(
            db.get_session_focus_target("codex:format")
                .expect("focus")
                .expect("session")
                .repo_root
                .as_deref(),
            Some(original_project.repo_root.as_str())
        );
        assert!(!expected_project.is_empty());
        assert_eq!(chat[0].event_id, event_id);
        assert_eq!(
            db.get_checkpoint(&context.source_path)
                .expect("checkpoint")
                .expect("source")
                .fingerprint,
            "original"
        );
        assert!(!db.chat_format_needs_repair().expect("finished"));
        assert_eq!(fs::read_to_string(path).expect("untouched source"), bytes);
    }
    #[test]
    fn native_index_renames_refresh_without_reingesting_or_touching_activity() {
        use super::*;
        let batch = CodexAdapter::new().parse(
            &FileCtx::default(),
            include_bytes!("../../../fixtures/codex/v0.162/conversation_sample.jsonl"),
        );
        let mut db = Database::open_in_memory().expect("database");
        db.commit_batch_with_chat(
            &batch.projects,
            &batch.sessions,
            &batch.usage_records,
            &batch.activity_events,
            &batch.quota_snapshots,
            &SourceCheckpoint {
                file_path: "fixture".into(),
                last_read_offset: 1,
                file_size: 1,
                fingerprint: "unchanged".into(),
                last_ingested_at: Utc::now(),
            },
            &batch.chat_events,
        )
        .expect("fixture");
        let source = &batch.sessions[0];
        let dir = tempfile::tempdir().expect("temp");
        let sessions = dir.path().join("sessions");
        fs::create_dir(&sessions).expect("sessions directory");
        let roots = [AgentRoot {
            agent: AgentId::Codex,
            path: sessions,
            exists: true,
        }];
        let raw_id = source.id.strip_prefix("codex:").expect("native id");
        for name in ["Original native title", "Renamed in the app"] {
            fs::write(
                dir.path().join("session_index.jsonl"),
                format!(r#"{{"id":"{raw_id}","thread_name":"{name}"}}"#),
            )
            .expect("index");
            refresh_native_titles(&db, &roots).expect("refresh names");
            let stored = db.list_active_sessions(10).expect("sessions");
            assert_eq!(stored[0].title.as_deref(), Some(name));
            assert_eq!(stored[0].last_event_at, source.last_event_at);
            assert_eq!(
                db.get_checkpoint("fixture")
                    .expect("checkpoint")
                    .expect("present")
                    .fingerprint,
                "unchanged"
            );
        }
    }
    #[test]
    fn codex_chat_batch_persists_and_replays_without_duplicates() {
        use noyce_adapters::{FileCtx, SourceAdapter, codex::CodexAdapter};
        let bytes = include_bytes!("../../../fixtures/codex/v0.162/conversation_sample.jsonl");
        let batch = CodexAdapter::new().parse(&FileCtx::default(), bytes);
        let mut db = noyce_store::Database::open_in_memory().expect("database");
        let checkpoint = noyce_store::SourceCheckpoint {
            file_path: "synthetic".into(),
            last_read_offset: bytes.len() as u64,
            file_size: bytes.len() as u64,
            fingerprint: "synthetic".into(),
            last_ingested_at: chrono::Utc::now(),
        };
        for _ in 0..2 {
            db.commit_batch_with_chat(
                &batch.projects,
                &batch.sessions,
                &batch.usage_records,
                &batch.activity_events,
                &batch.quota_snapshots,
                &checkpoint,
                &batch.chat_events,
            )
            .expect("commit");
        }
        let chat = db.get_session_chat("codex:id_0001", None).expect("chat");
        assert_eq!(chat.len(), 2);
        assert_eq!(chat[0].role, noyce_core::ChatRole::User);
        assert_eq!(chat[1].role, noyce_core::ChatRole::Assistant);
    }
    #[test]
    fn deleted_chat_stays_deleted_after_source_replay() {
        use noyce_adapters::{FileCtx, SourceAdapter, codex::CodexAdapter};
        let bytes = include_bytes!("../../../fixtures/codex/v0.162/conversation_sample.jsonl");
        let batch = CodexAdapter::new().parse(&FileCtx::default(), bytes);
        let mut db = noyce_store::Database::open_in_memory().expect("database");
        let checkpoint = noyce_store::SourceCheckpoint {
            file_path: "synthetic".into(),
            last_read_offset: bytes.len() as u64,
            file_size: bytes.len() as u64,
            fingerprint: "synthetic".into(),
            last_ingested_at: chrono::Utc::now(),
        };
        db.commit_batch_with_chat(
            &batch.projects,
            &batch.sessions,
            &batch.usage_records,
            &batch.activity_events,
            &batch.quota_snapshots,
            &checkpoint,
            &batch.chat_events,
        )
        .expect("first import");
        db.delete_session_chat("codex:id_0001").expect("delete");
        db.commit_batch_with_chat(
            &batch.projects,
            &batch.sessions,
            &batch.usage_records,
            &batch.activity_events,
            &batch.quota_snapshots,
            &checkpoint,
            &batch.chat_events,
        )
        .expect("source replay");
        assert!(
            db.get_session_chat("codex:id_0001", None)
                .expect("chat")
                .is_empty()
        );
    }

    use super::{complete_jsonl_prefix_len, scan_log_files};
    use noyce_core::AgentId;
    use noyce_platform::AgentRoot;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn scan_log_files_filters_proper_extensions_and_names() {
        let dir = tempdir().expect("temp dir");
        let claude_dir = dir.path().join("claude");
        fs::create_dir_all(&claude_dir).expect("create claude dir");
        fs::write(claude_dir.join("session-1.jsonl"), b"{}").expect("write claude");
        fs::write(claude_dir.join("ignore.txt"), b"").expect("write ignore");

        let roots = [AgentRoot {
            agent: AgentId::ClaudeCode,
            path: claude_dir,
            exists: true,
        }];

        let files = scan_log_files(&roots);
        assert_eq!(files.len(), 1);
        assert!(files.iter().any(|f| f.agent == AgentId::ClaudeCode));
    }

    #[test]
    fn antigravity_scan_reads_only_fixed_transcript_paths() {
        let dir = tempdir().expect("temp dir");
        let logs = dir
            .path()
            .join("conv")
            .join(".system_generated")
            .join("logs");
        fs::create_dir_all(&logs).expect("logs");
        fs::write(logs.join("transcript.jsonl"), b"{}").expect("transcript");
        fs::write(dir.path().join("conv").join("artifact.jsonl"), b"{}").expect("artifact");
        let files = scan_log_files(&[AgentRoot {
            agent: AgentId::Antigravity,
            path: dir.path().to_path_buf(),
            exists: true,
        }]);
        assert_eq!(files.len(), 1);
        assert!(files[0].path.ends_with("transcript.jsonl"));
    }

    #[test]
    fn archived_codex_rollouts_are_discovered_and_decompressed() {
        let name = "rollout-2026-10-06T18-57-03-01a11180-e7a8-7d12-9e69-9f6fadc2399b.jsonl.zst";
        assert!(super::is_agent_log_file(
            AgentId::Codex,
            std::path::Path::new(name)
        ));
        assert_eq!(
            noyce_adapters::codex::codex_session_id_from_path(name),
            "01a11180-e7a8-7d12-9e69-9f6fadc2399b"
        );
        let plain = b"{\"type\":\"session_meta\"}
"
        .repeat(100);
        let mut packed = Vec::new();
        ruzstd::encoding::compress(
            &plain[..],
            &mut packed,
            ruzstd::encoding::CompressionLevel::Fastest,
        );
        assert_eq!(
            super::decompress_archive(&packed).as_deref(),
            Some(&plain[..])
        );
        assert!(super::decompress_archive(b"not zstd").is_none());
    }

    #[test]
    fn checkpoint_waits_for_complete_jsonl_line() {
        assert_eq!(complete_jsonl_prefix_len(b"{\"a\":1}\n{\"b\":"), 8);
        assert_eq!(complete_jsonl_prefix_len(b"{\"b\":2}\r\n"), 9);
        assert_eq!(complete_jsonl_prefix_len(b"{\"a\":"), 0);
    }
}

#[cfg(test)]
mod claude_start_folder_tests {
    use super::keep_claude_start_folders;
    use std::path::PathBuf;

    #[test]
    fn keeps_only_the_folder_the_claude_chat_started_in() {
        let transcript: PathBuf = [
            r"\\wsl.localhost\Ubuntu-22.04\home\wahaj\.claude",
            "projects",
            "-home-wahaj-FYTT",
            "9c6b9c0a.jsonl",
        ]
        .iter()
        .collect();
        let mut cwds = vec![
            (
                "a".to_owned(),
                r"\\wsl.localhost\Ubuntu-22.04\home\wahaj\FYTT\backend".to_owned(),
            ),
            (
                "b".to_owned(),
                r"\\wsl.localhost\Ubuntu-22.04\mnt\c\Users\Wahaj\Documents\GitHub\gnomcode"
                    .to_owned(),
            ),
        ];
        let unmatched = keep_claude_start_folders(&transcript, &mut cwds);
        assert_eq!(unmatched.len(), 1);
        assert_eq!(unmatched[0].0, "b");
        assert_eq!(
            cwds,
            [(
                "a".to_owned(),
                r"\\wsl.localhost\Ubuntu-22.04\home\wahaj\FYTT".to_owned()
            )]
        );

        // A subagent's own worktree is kept.
        let subagent = transcript
            .with_file_name("9c6b9c0a")
            .join("subagents")
            .join("agent-a.jsonl");
        let mut cwds = vec![("s".to_owned(), r"D:\elsewhere".to_owned())];
        keep_claude_start_folders(&subagent, &mut cwds);
        assert_eq!(cwds.len(), 1);

        let windows: PathBuf = [r"C:\Users\W\.claude", "projects", "C--repo-app", "s.jsonl"]
            .iter()
            .collect();
        let mut cwds = vec![("s".to_owned(), r"C:\repo\app".to_owned())];
        keep_claude_start_folders(&windows, &mut cwds);
        assert_eq!(cwds.len(), 1);
    }
}

#[cfg(test)]
mod full_transcript_tests {
    use super::*;
    #[test]
    fn anonymized_full_transcript_golden() {
        let dir = tempfile::tempdir().expect("directory");
        let compact = include_bytes!("../../../fixtures/antigravity/cli-1.5.27/transcript.jsonl");
        let full = include_bytes!("../../../fixtures/antigravity/cli-1.5.27/transcript_full.jsonl");
        std::fs::write(dir.path().join("transcript_full.jsonl"), full).expect("full");
        let resolved = resolve_full_transcript(&dir.path().join("transcript.jsonl"), compact);
        let actual: serde_json::Value = serde_json::from_slice(&resolved).expect("resolved");
        let expected: serde_json::Value = serde_json::from_slice(full).expect("golden");
        assert_eq!(actual, expected);
    }
    #[test]
    fn full_transcript_resolves_by_step_and_preserves_compact_fallback() {
        let dir = tempfile::tempdir().expect("directory");
        let compact = b"{\"step_index\":7,\"source\":\"MODEL\",\"type\":\"PLANNER_RESPONSE\",\"content\":\"<truncated 42 bytes>\"}\n";
        let path = dir.path().join("transcript.jsonl");
        assert_eq!(resolve_full_transcript(&path, compact), compact);
        std::fs::write(dir.path().join("transcript_full.jsonl"), b"{\"step_index\":8,\"content\":\"wrong step\"}\n{\"step_index\":7,\"source\":\"MODEL\",\"type\":\"PLANNER_RESPONSE\",\"content\":\"complete answer\"}\n").expect("full");
        let resolved = resolve_full_transcript(&path, compact);
        assert!(String::from_utf8_lossy(&resolved).contains("complete answer"));
        assert!(!String::from_utf8_lossy(&resolved).contains("wrong step"));
    }
}

#[cfg(test)]
mod bounded_read_tests {
    use super::*;

    fn message(text: &str, second: usize) -> String {
        serde_json::json!({
            "type": "response_item",
            "timestamp": format!("2026-11-02T00:{:02}:{:02}Z", second / 60, second % 60),
            "payload": {"type": "message", "role": "assistant", "content": [{"type": "output_text", "text": text}]}
        })
        .to_string()
    }

    #[test]
    fn a_log_larger_than_one_read_is_ingested_in_pieces_and_skips_an_overlong_line() {
        READ_LIMIT.with(|limit| limit.set(1000));
        let dir = tempfile::tempdir().expect("dir");
        let id = "0199a000-0000-7000-8000-00000000b08a";
        let path = dir
            .path()
            .join(format!("rollout-2026-11-02T00-00-00-{id}.jsonl"));
        let mut log = serde_json::json!({"type":"session_meta","timestamp":"2026-11-02T00:00:00Z","payload":{"id":id,"cwd":"/workspace"}}).to_string();
        log.push('\n');
        for i in 0..20 {
            log.push_str(&message(&format!("before {i}"), i + 1));
            log.push('\n');
        }
        // One line longer than a whole read: skipped as malformed, never held whole.
        log.push_str(&message(&"x".repeat(5000), 30));
        log.push('\n');
        for i in 0..20 {
            log.push_str(&message(&format!("after {i}"), i + 40));
            log.push('\n');
        }
        // A partial last line waits for the rest.
        let complete = log.len() as u64;
        log.push_str("{\"type\":\"response_item\"");
        fs::write(&path, &log).expect("log");

        let mut db = Database::open_in_memory().expect("db");
        let discovered = [DiscoveredFile {
            agent: AgentId::Codex,
            path: path.clone(),
        }];
        let agy = antigravity::Catalog::scan(&[]);
        ingest_file_list(
            &mut db,
            &agy,
            &discovered,
            &ListedSizes::new(),
            false,
            &mut PassReport::default(),
        )
        .expect("ingest");

        let chat = db
            .get_session_chat(&format!("codex:{id}"), None)
            .expect("chat");
        let texts: Vec<&str> = chat.iter().map(|event| event.content.as_str()).collect();
        assert_eq!(texts.len(), 40, "{texts:?}");
        assert_eq!(texts[0], "before 0");
        assert_eq!(texts[39], "after 19");
        assert!(!texts.iter().any(|text| text.starts_with("xxx")));
        let checkpoint = db
            .get_checkpoint(&path.to_string_lossy())
            .expect("checkpoint")
            .expect("saved");
        assert_eq!(checkpoint.last_read_offset, complete);
        assert_eq!(checkpoint.file_size, log.len() as u64);
    }

    #[test]
    fn only_logs_written_since_the_named_moment_are_read() {
        use std::time::{Duration, SystemTime};
        assert_eq!(
            since_from(Some(" 1800000000 ")),
            Some(UNIX_EPOCH + Duration::from_secs(1_800_000_000))
        );
        for unset in [None, Some(""), Some("yesterday"), Some("-5"), Some("1.5")] {
            assert_eq!(since_from(unset), None, "{unset:?}");
        }

        let dir = tempfile::tempdir().expect("dir");
        let since = SystemTime::now() - Duration::from_secs(60);
        let log = |id: &str, written: SystemTime| {
            let path = dir
                .path()
                .join(format!("rollout-2026-11-02T00-00-00-{id}.jsonl"));
            let meta = serde_json::json!({"type":"session_meta","timestamp":"2026-11-02T00:00:00Z","payload":{"id":id,"cwd":"/workspace"}});
            fs::write(&path, format!("{meta}\n{}\n", message("hello", 1))).expect("log");
            fs::File::options()
                .write(true)
                .open(&path)
                .and_then(|file| file.set_modified(written))
                .expect("time");
            DiscoveredFile {
                agent: AgentId::Codex,
                path,
            }
        };
        let old = "0199a000-0000-7000-8000-0000000000a1";
        let new = "0199a000-0000-7000-8000-0000000000b2";
        let gone = DiscoveredFile {
            agent: AgentId::Codex,
            path: dir.path().join("rollout-gone.jsonl"),
        };
        let mut discovered = vec![
            log(old, since - Duration::from_secs(3600)),
            log(new, since + Duration::from_secs(30)),
            gone.clone(),
        ];
        keep_written_since(&mut discovered, since);
        // The one whose time cannot be read stays: reading it decides, as without the setting.
        assert_eq!(discovered.len(), 2);
        assert!(discovered.contains(&gone));

        let mut db = Database::open_in_memory().expect("db");
        ingest_file_list(
            &mut db,
            &antigravity::Catalog::scan(&[]),
            &discovered,
            &ListedSizes::new(),
            false,
            &mut PassReport::default(),
        )
        .expect("ingest");
        let chat = |id: &str| {
            db.get_session_chat(&format!("codex:{id}"), None)
                .expect("chat")
                .len()
        };
        assert_eq!((chat(old), chat(new)), (0, 1));
    }

    /// The setting itself, in a process of its own whose agent folders are a temporary one.
    #[test]
    fn a_sweep_told_since_when_leaves_older_history_unread() {
        use std::time::{Duration, SystemTime};
        const CHILD: &str = "NOYCE_TEST_INGEST_SINCE";
        let Some(root) = std::env::var_os(CHILD).map(PathBuf::from) else {
            let root = tempfile::tempdir().expect("root");
            let since = SystemTime::now() - Duration::from_secs(600);
            let seconds = since.duration_since(UNIX_EPOCH).expect("time").as_secs();
            let status = std::process::Command::new(std::env::current_exe().expect("test binary"))
                .args([
                    "--exact",
                    "bounded_read_tests::a_sweep_told_since_when_leaves_older_history_unread",
                ])
                .env(CHILD, root.path())
                .env("NOYCE_INGEST_SINCE", seconds.to_string())
                .env("NOYCE_HOME", root.path())
                .env("HOME", root.path())
                .env("USERPROFILE", root.path())
                .env("APPDATA", root.path())
                .env("LOCALAPPDATA", root.path())
                .env("XDG_CONFIG_HOME", root.path())
                .env("XDG_DATA_HOME", root.path())
                .env("CODEX_HOME", root.path().join("codex"))
                .env("CLAUDE_CONFIG_DIR", root.path().join("claude"))
                .env("GEMINI_HOME", root.path().join("gemini"))
                .status()
                .expect("isolated test");
            assert!(status.success());
            return;
        };
        let since = ingest_since().expect("set");
        let sessions = root.join("codex").join("sessions");
        fs::create_dir_all(&sessions).expect("sessions");
        let log = |id: &str, written: SystemTime| {
            let path = sessions.join(format!("rollout-2026-11-02T00-00-00-{id}.jsonl"));
            let meta = serde_json::json!({"type":"session_meta","timestamp":"2026-11-02T00:00:00Z","payload":{"id":id,"cwd":"/workspace"}});
            fs::write(&path, format!("{meta}\n{}\n", message("hello", 1))).expect("log");
            fs::File::options()
                .write(true)
                .open(&path)
                .and_then(|file| file.set_modified(written))
                .expect("time");
        };
        let old = "0199a000-0000-7000-8000-0000000000c3";
        let new = "0199a000-0000-7000-8000-0000000000d4";
        log(old, since - Duration::from_secs(3600));
        log(new, SystemTime::now());
        let mut db = Database::open_in_memory().expect("db");
        ingest_all(&mut db).expect("sweep");
        let chat = |db: &Database, id: &str| {
            db.get_session_chat(&format!("codex:{id}"), None)
                .expect("chat")
                .len()
        };
        assert_eq!((chat(&db, old), chat(&db, new)), (0, 1));
        // The old chat is written to again: the next sweep reads all of it.
        log(old, SystemTime::now());
        ingest_all(&mut db).expect("sweep");
        assert_eq!((chat(&db, old), chat(&db, new)), (1, 1));
    }

    #[test]
    fn map_wsl_projects_leaves_unassigned_project_unmapped() {
        let unassigned = Project::from_origin(None, "/unknown", None);
        assert!(unassigned.is_unassigned());
        let mut batch = noyce_adapters::ParsedBatch {
            projects: vec![unassigned.clone()],
            ..Default::default()
        };
        map_wsl_projects(&mut batch, "Ubuntu-22.04");
        assert_eq!(batch.projects[0].repo_root, unassigned.repo_root);
        assert!(batch.projects[0].is_unassigned());
    }
}

//! Project trust: one setting per project folder that decides whether agents ask before they
//! edit files or run commands there. It covers the folder, its subfolders and its worktrees.
//!
//! - `ask` (a new project's default): the agents' own permission prompts, as without Noyce.
//! - `edits`: agents edit files in the project without asking.
//! - `full`: agents edit files and run commands without asking.
//!
//! Every launch Noyce makes looks the level up here (`noyce_pty` calls [`launch_level`]) and
//! starts the agent with its own flags for it (`noyce_pty::project_trust_args`). A host keeps the
//! mode it started with, so the setting reports which running agents need a restart.
//! At any trusted level (above Ask), the agent's "do you trust this folder" screen is answered
//! for you, on this computer, in WSL, on an SSH machine and on a VM, and so it is in a project
//! the person remembered with "Trust this project" (`session_setup::answers_trust`). Otherwise
//! it never is: that screen guards against code a repository runs by itself (Claude Code hooks
//! and project MCP servers, a Codex project config), so the person answers it.

use noyce_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use tokio::sync::Mutex;

const PREF_KEY: &str = "project_trust";
const MAX_FOLDER: usize = 4096;

/// How far a project's agents may go without asking, from least to most.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Level {
    Ask,
    Edits,
    Full,
    #[serde(alias = "yolo")]
    SkipAll,
}

impl Level {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "ask" => Some(Self::Ask),
            "edits" => Some(Self::Edits),
            "full" => Some(Self::Full),
            "skip_all" | "yolo" => Some(Self::SkipAll),
            _ => None,
        }
    }

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::Edits => "edits",
            Self::Full => "full",
            Self::SkipAll => "skip_all",
        }
    }

    fn trusted(self) -> bool {
        self != Self::Ask
    }
}

/// One project folder's chosen level, as saved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Entry {
    pub(crate) folder: String,
    pub(crate) level: Level,
}

fn cache() -> &'static RwLock<Vec<Entry>> {
    static CACHE: RwLock<Vec<Entry>> = RwLock::new(Vec::new());
    &CACHE
}

fn cached() -> Vec<Entry> {
    cache()
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

fn read(db: &Database) -> Vec<Entry> {
    db.conn_query_pref(PREF_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

/// Loads the saved levels and makes every launch in this process look them up.
pub(crate) fn init(db: &Database) {
    *cache()
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = read(db);
    noyce_pty::set_project_trust_resolver(launch_level);
}

/// Saves `level` for `folder` (replacing its earlier choice) and returns every saved entry.
fn save(db: &Database, folder: &str, level: Level) -> Result<Vec<Entry>, noyce_store::Error> {
    let key = normalize(folder);
    let mut entries = read(db);
    entries.retain(|entry| normalize(&entry.folder) != key);
    entries.push(Entry {
        folder: folder.to_owned(),
        level,
    });
    db.conn_execute_pref(PREF_KEY, &serde_json::to_string(&entries)?)?;
    *cache()
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = entries.clone();
    Ok(entries)
}

/// A folder in one comparable spelling: `/` separators, no `\\?\`, both WSL share names as
/// `wsl://<distro>/...`, a WSL view of a Windows drive (`/mnt/c/...`) as `c:/...`, and Windows
/// drive and share paths in lower case (Windows ignores case there; Linux does not).
pub(crate) fn normalize(path: &str) -> String {
    let mut p = path.trim().replace('\\', "/");
    // `UNC/` alone is how earlier versions saved a verbatim share path (`\\?\` cut off).
    if let Some(rest) = p
        .strip_prefix("//?/UNC/")
        .or_else(|| p.strip_prefix("UNC/"))
    {
        p = format!("//{rest}");
    } else if let Some(rest) = p.strip_prefix("//?/") {
        p = rest.to_owned();
    }
    let lower = p.to_ascii_lowercase();
    if let Some(prefix) = ["//wsl$/", "//wsl.localhost/"]
        .into_iter()
        .find(|prefix| lower.starts_with(prefix))
    {
        let rest = &p[prefix.len()..];
        let (distro, tail) = rest.split_once('/').unwrap_or((rest, ""));
        p = format!("wsl://{}/{tail}", distro.to_ascii_lowercase());
    } else if let Some(rest) = p.strip_prefix("/mnt/") {
        let bytes = rest.as_bytes();
        if !bytes.is_empty()
            && bytes[0].is_ascii_alphabetic()
            && (bytes.len() == 1 || bytes[1] == b'/')
        {
            p = format!("{}:/{}", &rest[..1], rest.get(2..).unwrap_or(""));
        }
    }
    let bytes = p.as_bytes();
    let drive = bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
    if drive || (p.starts_with("//") && !p.starts_with("//wsl")) {
        p = p.to_ascii_lowercase();
    }
    while p.len() > 1 && p.ends_with('/') && !p.ends_with(":/") && !p.ends_with("://") {
        p.pop();
    }
    p
}

/// Whether normalized `child` is `parent` or inside it.
pub(crate) fn within(child: &str, parent: &str) -> bool {
    child == parent
        || (parent.ends_with('/') && child.starts_with(parent))
        || child
            .strip_prefix(parent)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// The spellings a launch folder is matched by: itself, its real path, and for a worktree or
/// subfolder of a git repository, that repository's main folder.
pub(crate) fn candidates(path: &Path) -> Vec<String> {
    let text = path.to_string_lossy();
    let mut out = vec![normalize(&text)];
    if text.starts_with("ssh://") {
        return out;
    }
    if let Ok(real) = path.canonicalize() {
        out.push(normalize(&real.to_string_lossy()));
    }
    if let (Some(root), _) = noyce_platform::resolve_git_repo_and_remote(path) {
        out.push(normalize(&root.to_string_lossy()));
    }
    out
}

/// The saved entry that covers `path`: the most specific folder containing it or its repository.
fn find_in<'a>(entries: &'a [Entry], path: &Path) -> Option<&'a Entry> {
    let candidates = candidates(path);
    entries
        .iter()
        .filter(|entry| {
            // The saved folder may be a link to the real one (macOS keeps /var under /private/var).
            let folder = normalize(&entry.folder);
            let real = Path::new(&entry.folder)
                .canonicalize()
                .ok()
                .map(|real| normalize(&real.to_string_lossy()));
            candidates.iter().any(|child| {
                within(child, &folder) || real.as_ref().is_some_and(|real| within(child, real))
            })
        })
        .max_by_key(|entry| normalize(&entry.folder).len())
}

/// Whether the person chose a level for a project that covers `path` (Ask included).
pub(crate) fn chosen(path: &Path) -> bool {
    find_in(&cached(), path).is_some()
}

/// The level that applies in `path` (Ask when no project around it chose one).
pub(crate) fn level_for(path: &Path) -> Level {
    find_in(&cached(), path).map_or(Level::Ask, |entry| entry.level)
}

/// Agents whose permissions a launch can set. Others (OpenCode, any other CLI, shells) are
/// launched exactly as before.
fn has_permission_flags(agent: &str) -> bool {
    matches!(
        agent,
        "claude" | "claude-code" | "codex" | "agy" | "antigravity"
    )
}

fn launch_record(host: &str) -> PathBuf {
    noyce_pty::sessions_dir().join(format!("{host}.trust"))
}

/// What one host was started with, when Noyce started it after project trust existed.
fn launched_level(host: &str) -> Option<Level> {
    std::fs::read_to_string(launch_record(host))
        .ok()
        .and_then(|text| {
            text.lines()
                .next()
                .and_then(|line| Level::parse(line.trim()))
        })
}

/// Notes in `record` what a host starts with. The first one on a computer starts before the folder
/// of the sessions is there.
fn note_start(record: &Path, level: &str) {
    let written = record
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(record, level));
    if let Err(error) = written {
        tracing::warn!(%error, "could not note the trust a host started with");
    }
}

/// Second line of a launch record [`unwatched_env`] wrote: nobody was watching that start.
const UNWATCHED_MARK: &str = "unwatched";

/// Whether `host` was started by [`unwatched_env`] at the project's own level, capped.
fn started_unwatched(host: &str) -> bool {
    std::fs::read_to_string(launch_record(host))
        .is_ok_and(|text| text.lines().nth(1).map(str::trim) == Some(UNWATCHED_MARK))
}

/// `noyce_pty`'s lookup at every launch: remembers what the host started with, and returns the
/// level to pass on (`None` at Ask).
fn launch_level(host: &str, agent: &str, repo: &Path) -> Option<String> {
    if !has_permission_flags(agent) {
        return None;
    }
    let level = level_for(repo);
    note_start(&launch_record(host), level.as_str());
    level.trusted().then(|| level.as_str().to_owned())
}

/// Notes what a host started for a run nobody watches may do without asking (its
/// [`noyce_pty::UNATTENDED_ENV`] in `env`): edits as Trust edits, commands as Trust fully. Such
/// a run skips the launch lookup, so without the note an edit its agent chose to ask about
/// would be answered by the level. Agents without such options ask as at Ask: no note.
pub(crate) fn note_unattended(host: &str, agent: &str, env: &[(String, String)]) {
    let Some((_, access)) = env
        .iter()
        .find(|(key, _)| key == noyce_pty::UNATTENDED_ENV)
        .filter(|_| has_permission_flags(agent))
    else {
        return;
    };
    let level = match access.as_str() {
        "commands" => Level::Full,
        "edits" => Level::Edits,
        // Read only: nothing it asks for is answered for the person.
        _ => Level::Ask,
    };
    note_start(&launch_record(host), level.as_str());
}

tokio::task_local! {
    static UNWATCHED: Option<Vec<(String, String)>>;
}

/// Runs `work` as a start nobody asked for just now: auto-resume, resume on reset, a scheduled
/// or queued message, a worker's or a run's message to a chat. A chat it starts or wakes never
/// gets Skip all permissions ([`unwatched_env`]).
pub(crate) async fn unwatched<F: std::future::Future>(work: F) -> F::Output {
    UNWATCHED.scope(None, work).await
}

/// [`unwatched`] for a chat a scheduled task or bot run started: what it starts gets the run's
/// own unattended `env` (see `noyce_pty::unattended_args`), not the project's level, so an
/// edits-only run never comes back able to run commands.
pub(crate) async fn unwatched_run<F: std::future::Future>(
    env: Vec<(String, String)>,
    work: F,
) -> F::Output {
    UNWATCHED.scope(Some(env), work).await
}

/// [`unwatched`] for work on `chat`: when a scheduled task or bot run works in that chat, what
/// it starts gets the run's own access ([`unwatched_run`]).
pub(crate) async fn unwatched_chat<F: std::future::Future>(
    db: &Arc<Mutex<Database>>,
    chat: &str,
    work: F,
) -> F::Output {
    let run = crate::automation_runs::env_for_host(&*db.lock().await, chat);
    match run {
        Some(env) => unwatched_run(env, work).await,
        None => unwatched(work).await,
    }
}

/// `work` for a task of its own, which starts what it starts as whoever made it would: inside
/// [`unwatched`] or [`unwatched_run`] it stays so.
pub(crate) fn carried<F: std::future::Future>(
    work: F,
) -> impl std::future::Future<Output = F::Output> {
    let run = UNWATCHED.try_with(Clone::clone).ok();
    async move {
        match run {
            Some(run) => UNWATCHED.scope(run, work).await,
            None => work.await,
        }
    }
}

/// The trust entries for a host started inside [`unwatched`]: the project's level with Skip all
/// capped at Trust fully, noted as what the host started with, or inside [`unwatched_run`] the
/// run's own entries. Empty outside both (and at Ask), so the launch asks [`launch_level`] and a
/// Resume the person clicks keeps the project's level.
pub(crate) fn unwatched_env(host: &str, agent: &str, repo: &Path) -> Vec<(String, String)> {
    let Ok(run) = UNWATCHED.try_with(Clone::clone) else {
        return Vec::new();
    };
    if let Some(env) = run.filter(|env| env.iter().any(|(key, _)| key == noyce_pty::UNATTENDED_ENV))
    {
        note_unattended(host, agent, &env);
        return env;
    }
    if !has_permission_flags(agent) {
        return Vec::new();
    }
    let level = match level_for(repo) {
        Level::SkipAll => Level::Full,
        level => level,
    };
    let record = format!("{}\n{UNWATCHED_MARK}", level.as_str());
    note_start(&launch_record(host), &record);
    if level.trusted() {
        vec![(
            noyce_pty::PROJECT_TRUST_ENV.to_owned(),
            level.as_str().to_owned(),
        )]
    } else {
        Vec::new()
    }
}

/// The level the running host behind `session_id` (its own id, or the agent's session id)
/// started with, as [`launch_level`] or [`unwatched_env`] noted it: `None` when no host is
/// found or it noted none. A host that did not know its agent's chat yet is found by the
/// daemon's binding. Until that binding exists (a fresh chat whose transcript is not read
/// yet), any live host of `agent` in `path` that knows no chat and started below Skip all may
/// be the one asking, so its level is taken, Trust edits or Trust fully first when several
/// could be: that only ever asks the person more.
pub(crate) fn launched_with(
    db: &Database,
    agent: &str,
    session_id: &str,
    path: &str,
) -> Option<Level> {
    let agent = noyce_core::canonical_agent(agent);
    let prefix = format!("{agent}:");
    let native = if session_id.starts_with(&prefix) {
        session_id.to_owned()
    } else {
        format!("{prefix}{session_id}")
    };
    let hosted = noyce_pty::list_active_sessions();
    if let Some(host) = hosted
        .iter()
        .find(|host| host.session_id == session_id || host.native_id.as_deref() == Some(&native))
    {
        return launched_level(&host.session_id);
    }
    let bound = crate::remote::binding_sessions(db, &[&native], &hosted)
        .ok()
        .and_then(|sessions| {
            crate::remote::conversation_host(db, &native, &sessions, &hosted)
                .ok()
                .flatten()
        });
    if let Some(host) = bound {
        return launched_level(&host.session_id);
    }
    let root = normalize(path);
    hosted
        .iter()
        .filter(|host| {
            host.native_id.is_none()
                && !matches!(db.host_native_id(&host.session_id), Ok(Some(_)))
                && noyce_core::canonical_agent(&host.agent) == agent
                && candidates(Path::new(&host.repo_path))
                    .iter()
                    .any(|folder| within(folder, &root))
        })
        .filter_map(|host| {
            launched_level(&host.session_id).filter(|level| *level != Level::SkipAll)
        })
        // Any of them may be asking: one at its trust flags sends the edit to the person.
        .max_by_key(|level| matches!(level, Level::Edits | Level::Full))
}

/// Whether an agent that started with `launched` holds `tool` by its own choice: at Trust edits
/// or Trust fully its options already let it make ordinary edits in the project, so an edit it
/// still holds (a protected file, a path outside) is one it chose to ask about. Only the person
/// answers it; a host at Skip all asks nothing.
pub(crate) fn asks_by_choice(launched: Option<Level>, tool: &str) -> bool {
    matches!(launched, Some(Level::Edits | Level::Full)) && is_edit(tool)
}

/// The trust arguments for an agent started some other way (an SSH host's folder label). Inside
/// [`unwatched`] Skip all permissions is capped at Trust fully, as on this computer.
pub(crate) fn args_for(agent: &str, folder: &str) -> Vec<String> {
    let agent = match agent {
        "claude-code" => "claude",
        other => other,
    };
    let level = match level_for(Path::new(folder)) {
        Level::SkipAll if UNWATCHED.try_with(|_| ()).is_ok() => Level::Full,
        level => level,
    };
    noyce_pty::project_trust_args(agent, level.as_str())
}

const EDIT_TOOLS: [&str; 7] = [
    "edit",
    "write",
    "multiedit",
    "notebookedit",
    "delete",
    "move",
    "applypatch",
];
const COMMAND_TOOLS: [&str; 4] = ["bash", "powershell", "execute", "shell"];

/// Whether `tool` held for `agent` is a command from an agent that keeps its own sandbox at
/// every trusted level below Skip all (Codex `workspace-write`, Antigravity `--sandbox`).
/// Such an agent asks only to run a command outside that sandbox, so the person decides.
pub(crate) fn leaves_sandbox(agent: &str, tool: &str) -> bool {
    matches!(noyce_core::canonical_agent(agent), "codex" | "antigravity")
        && COMMAND_TOOLS.contains(&tool.to_ascii_lowercase().as_str())
}

/// Files and folders in a project that make an agent, an editor or a tool run code there
/// (hooks, project MCP servers and skills, agent, editor, shell and build tool settings,
/// Claude Code's protected paths): an edit to one, at any depth, is the person's to allow, as
/// the folder-trust screen is.
const RUNS_CODE: &[&str] = &[
    // Git and agents.
    ".git",
    ".gitconfig",
    ".gitmodules",
    ".gitattributes",
    ".claude",
    ".claude.json",
    ".mcp.json",
    ".codex",
    ".agents",
    ".agent",
    ".gemini",
    ".opencode",
    "opencode.json",
    "opencode.jsonc",
    // Editors and containers.
    ".vscode",
    ".idea",
    ".cursor",
    ".zed",
    ".devcontainer",
    ".devcontainer.json",
    ".config",
    // Shells and environments.
    ".bashrc",
    ".bash_profile",
    ".bash_login",
    ".bash_aliases",
    ".bash_logout",
    ".zshrc",
    ".zprofile",
    ".zshenv",
    ".zlogin",
    ".zlogout",
    ".profile",
    ".envrc",
    "mise.toml",
    ".mise.toml",
    ".mise",
    // Hooks and tools.
    ".husky",
    ".pre-commit-config.yaml",
    "lefthook.yml",
    "lefthook.yaml",
    ".lefthook.yml",
    ".lefthook.yaml",
    ".ripgreprc",
    "pyrightconfig.json",
    // Package managers and build tools.
    ".cargo",
    ".npmrc",
    ".yarnrc",
    ".yarnrc.yml",
    ".yarn",
    ".pnp.cjs",
    ".pnp.loader.mjs",
    ".pnpmfile.cjs",
    "bunfig.toml",
    ".bunfig.toml",
    ".bazelrc",
    ".bazelversion",
    ".bazeliskrc",
    ".mvn",
    "gradle-wrapper.properties",
    "maven-wrapper.properties",
];

/// Whether `rest`, a path inside the project, passes through one of [`RUNS_CODE`]: without
/// case (macOS and Windows), and as Windows reads a name (trailing dots and spaces, and a
/// `:stream` suffix, dropped).
fn runs_code(rest: &str) -> bool {
    rest.split('/').any(|part| {
        let name = part.split(':').next().unwrap_or_default();
        let name = name.trim_end_matches(['.', ' ']).to_ascii_lowercase();
        RUNS_CODE.contains(&name.as_str())
    })
}

/// Whether `tool` is an edit.
pub(crate) fn is_edit(tool: &str) -> bool {
    EDIT_TOOLS.contains(&tool.to_ascii_lowercase().as_str())
}

/// Whether a held request stays in the project folder `project`: anything but an edit, or an
/// edit whose every file (`files`, as the agent names them, never none) is inside it by its
/// real path on this computer and does not pass through one of [`RUNS_CODE`]. A WSL or SSH
/// chat's files cannot be read by their real path here (a link there could lead out), and
/// reading them there takes longer than a held request may wait, so they are not inside.
pub(crate) fn stays_inside(project: &Path, tool: &str, files: &[String]) -> bool {
    if !is_edit(tool) {
        return true;
    }
    // The project as written and by its real path, as the files are compared by theirs.
    let roots: Vec<String> = std::iter::once(normalize(&project.to_string_lossy()))
        .chain(crate::remote_scope::real_spelling(
            &project.to_string_lossy(),
        ))
        .filter(|root| !root.contains("://"))
        .collect();
    !files.is_empty()
        && files.iter().all(|file| {
            crate::remote_scope::real_spelling(file)
                .or_else(|| crate::remote_scope::real_spelling(&normalize(file)))
                .is_some_and(|real| {
                    roots
                        .iter()
                        .any(|root| within(&real, root) && !runs_code(&real[root.len()..]))
                })
        })
}

/// Whether a request `agent` holds for approval in `path` is already covered by the project's
/// level: the folder-trust screen at any trusted level, edits inside the project
/// ([`stays_inside`]) at `edits`, those and Claude Code's commands at `full` (its `full`
/// options already allow `Bash` and `PowerShell`), and everything at an attended `skip_all`.
/// Codex and Antigravity commands ([`leaves_sandbox`]), other agents' commands, edits outside
/// the project and anything else (web, other tools, asking for more access) still ask. A run
/// nobody watches, or a chat Noyce started again by itself (`unattended`), never gets Skip
/// all: it is covered as at `full`.
pub(crate) fn covers(
    path: &Path,
    agent: &str,
    tool: &str,
    files: &[String],
    unattended: bool,
) -> bool {
    let level = match level_for(path) {
        Level::SkipAll if unattended => Level::Full,
        level => level,
    };
    let edit = is_edit(tool) && stays_inside(path, tool, files);
    match level {
        Level::Ask => false,
        _ if tool.eq_ignore_ascii_case("trustfolder") => true,
        Level::Edits => edit,
        Level::Full => {
            edit || (noyce_core::canonical_agent(agent) == "claude-code"
                && COMMAND_TOOLS.contains(&tool.to_ascii_lowercase().as_str()))
        }
        Level::SkipAll => true,
    }
}

/// The access a scheduled task nobody watches gets in `path` from the project's level
/// (`noyce_pty::unattended_args`): `edits`, `commands`, or none at Ask.
/// Unattended runs and auto-resume never escalate to `SkipAll`.
#[allow(dead_code)] // for the scheduled-task runner (automation_runs.rs)
pub(crate) fn unattended_access(path: &Path) -> Option<&'static str> {
    match level_for(path) {
        Level::Ask => None,
        Level::Edits => Some("edits"),
        Level::Full | Level::SkipAll => Some("commands"),
    }
}

/// Whether `host` was started at Skip all permissions.
pub(crate) fn started_skipping_all(host: &str) -> bool {
    launched_level(host) == Some(Level::SkipAll)
}

/// [`started_skipping_all`], also for a chat on an SSH machine: its start is not noted here, so
/// the level its project has now counts.
pub(crate) fn skips_all(db: &Database, host: &str, repo: &str) -> bool {
    // Without a note a running one counts as its project does: rather a question too many.
    let lost = || launched_level(host).is_none() && noyce_pty::session_file_path(host).exists();
    started_skipping_all(host)
        || level_for(Path::new(repo)) == Level::SkipAll && lost()
        || repo.starts_with("ssh://")
            && level_for(Path::new(&crate::ssh_remote::trust_folder(db, host, repo)))
                == Level::SkipAll
}

/// Whether `host` runs below its project's level because Noyce started it with nobody watching
/// (see [`unwatched_env`]), and a restart from Project trust would lift it. A chat the person
/// started before the project was raised is not held back (Project trust still lists it), and
/// the agent of a scheduled task or bot run keeps its run's access instead.
pub(crate) fn held_back(db: &Database, host: &noyce_pty::SessionRecord) -> bool {
    started_unwatched(&host.session_id)
        && launched_level(&host.session_id)
            .is_some_and(|started| started < level_for(Path::new(&host.repo_path)))
        && crate::automation_runs::env_for_host(db, &host.session_id).is_none()
}

/// Whether the agent's "do you trust this folder" screen may be answered for the person in
/// `folder` by its level: its project is trusted above Ask, cloned by Noyce or not.
fn answers_in(folder: &str) -> bool {
    level_for(Path::new(folder)).trusted()
}

/// [`answers_in`] for a hosted chat. An SSH chat in a worktree reads its repository's folder.
pub(crate) async fn answers_folder_question(
    db: &Arc<Mutex<Database>>,
    record: &noyce_pty::SessionRecord,
) -> bool {
    if !record.repo_path.starts_with("ssh://") {
        return answers_in(&record.repo_path);
    }
    let folder =
        crate::ssh_remote::trust_folder(&*db.lock().await, &record.session_id, &record.repo_path);
    answers_in(&folder)
}

fn failure(message: &str) -> Value {
    json!({"type": "error", "message": message})
}

/// Running agents in `folder`'s project that started with another level than `level`. The
/// agent of a scheduled task or bot run is left out: it keeps the access its run allows.
fn needing_restart(db: &Database, folder: &str, level: Level) -> Vec<Value> {
    let entry = [Entry {
        folder: folder.to_owned(),
        level,
    }];
    noyce_pty::list_active_sessions()
        .into_iter()
        .filter(|host| has_permission_flags(&host.agent))
        .filter(|host| find_in(&entry, Path::new(&host.repo_path)).is_some())
        .filter(|host| crate::automation_runs::env_for_host(db, &host.session_id).is_none())
        .filter_map(|host| {
            let launched = launched_level(&host.session_id)?;
            (level_for(Path::new(&host.repo_path)) != launched).then(|| {
                json!({
                    "host": host.session_id,
                    "chat": db.conversation_id(&host.session_id).unwrap_or_else(|_| host.session_id.clone()),
                    "agent": host.agent,
                    "launched": launched.as_str(),
                })
            })
        })
        .collect()
}

/// The reply for one folder: its saved level (null when never chosen), the project folder the
/// setting belongs to, every saved entry, and running agents still on another level.
fn report(db: &Database, path: &str) -> Value {
    let entries = cached();
    let found = (!path.is_empty())
        .then(|| find_in(&entries, Path::new(path)))
        .flatten();
    let project = found.map_or_else(
        || {
            if path.starts_with("ssh://") || path.is_empty() {
                return path.to_owned();
            }
            noyce_platform::resolve_git_repo_and_remote(Path::new(path))
                .0
                // `\\?\UNC\wsl.localhost\...` must come back as `\\wsl.localhost\...`, or the
                // level is saved under a name no launch folder matches.
                .map(|root| noyce_platform::workspaces::display_path(&root))
                .unwrap_or_else(|| path.to_owned())
        },
        |entry| entry.folder.clone(),
    );
    let level = found.map_or(Level::Ask, |entry| entry.level);
    json!({
        "type": "project_trust",
        "folder": path,
        "project_folder": project,
        "level": found.map(|entry| entry.level.as_str()),
        // The level in force (Ask when never chosen), for screens that only show it.
        "trust": level.as_str(),
        "projects": entries,
        "running": if path.is_empty() { Vec::new() } else { needing_restart(db, &project, level) },
        "agy_sandbox": agy_sandbox_note(db, path),
        // A scheduled task works right in such a folder; elsewhere it gets a worktree.
        "plain_folder": !path.is_empty() && !path.starts_with("ssh://")
            && crate::worktree_session::is_plain_folder(Path::new(path)),
    })
}

/// Plain words when Antigravity cannot use its command sandbox where `folder` is (this computer,
/// the folder's WSL distro or SSH machine, as last checked), so at Trust fully it still asks
/// before each of its commands there and a scheduled task stops at the first one. Noyce never
/// passes a bypass flag instead.
fn agy_sandbox_note(db: &Database, folder: &str) -> Option<String> {
    let place = if folder.is_empty() {
        return None;
    } else if folder.starts_with("ssh://") {
        let checks = crate::ssh_remote::load_checks(db);
        let target = crate::ssh::load_targets(db).into_iter().find(|target| {
            let root = crate::ssh_remote::workspace_label(target, "/");
            folder.starts_with(&root) || root.strip_suffix('/') == Some(folder)
        })?;
        checks.get(&target.id)?.agy_sandbox_blocked.then(|| {
            format!(
                "on {}",
                target.name.as_deref().unwrap_or(target.host.as_str())
            )
        })?
    } else if let Some(distro) = noyce_core::wsl::distro_of(folder) {
        noyce_platform::wsl::last_scan(distro)?
            .agy_sandbox_blocked()
            .then(|| format!("in {distro}"))?
    } else {
        (!noyce_platform::sandbox::agy_sandbox_available())
            .then(|| "on this computer".to_owned())?
    };
    Some(noyce_core::agent_cli::agy_no_sandbox_warning(&place))
}

/// The folder a request is about; `workspace` is its chat's (see [`chat_workspace`]).
fn folder_of(db: &Database, request: &Value, workspace: Option<&Path>) -> Result<String, Value> {
    if let Some(folder) = request
        .get("folder")
        .or_else(|| request.get("repo"))
        .and_then(Value::as_str)
    {
        let folder = folder.trim();
        if folder.len() > MAX_FOLDER || folder.contains('\0') {
            return Err(failure(
                "That folder path is not valid. Choose the project folder again.",
            ));
        }
        return Ok(folder.to_owned());
    }
    if let Some(id) = request.get("session_id").and_then(Value::as_str) {
        return workspace
            .map(|path| path.to_string_lossy().into_owned())
            // A level belongs to a folder path, so a chat whose folder is missing on disk right
            // now still reads the level saved for the folder it recorded.
            .or_else(|| recorded_folder(db, id))
            .ok_or_else(|| {
                failure("Noyce could not find this chat's folder. Reopen the chat and try again.")
            });
    }
    Ok(String::new())
}

/// The working folder of the chat a request names, looked up before the database lock is taken:
/// its disk can be slow.
async fn chat_workspace(db: &Arc<Mutex<Database>>, request: &Value) -> Option<PathBuf> {
    let id = request.get("session_id").and_then(Value::as_str)?;
    crate::workspace_files::session_workspace(db, id).await.ok()
}

/// The folder a chat recorded (its project root, or the folder Noyce launched it in), whether or
/// not that folder exists on disk right now.
fn recorded_folder(db: &Database, id: &str) -> Option<String> {
    let source = db.conversation_source(id).unwrap_or_else(|_| id.to_owned());
    [id, source.as_str()].into_iter().find_map(|candidate| {
        db.get_session_focus_target(candidate)
            .ok()
            .flatten()
            .and_then(|target| target.repo_root)
            .or_else(|| {
                db.conversation_launch(candidate)
                    .ok()
                    .flatten()
                    .map(|launch| launch.repo)
            })
            .filter(|folder| !folder.trim().is_empty())
    })
}

/// Stops a chat's agent and starts it again on the same conversation, so it picks up the
/// project's current level. Refused while it works, before Noyce knows its conversation, and for
/// the agent of a scheduled task or bot run, which keeps the access its run allows.
async fn restart(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let Some(id) = request
        .get("session_id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty() && id.len() <= 128)
    else {
        return failure("Choose a chat to restart.");
    };
    let host = {
        let guard = db.lock().await;
        let sessions = guard.list_active_sessions(usize::MAX).unwrap_or_default();
        let hosted = noyce_pty::list_active_sessions();
        let Some(host) = crate::remote::conversation_host(&guard, id, &sessions, &hosted)
            .ok()
            .flatten()
            .cloned()
        else {
            return failure(
                "This agent is not running, so there is nothing to restart. It starts with the project's trust next time.",
            );
        };
        let native = host.native_id.clone().or_else(|| {
            guard
                .conversation_target(id)
                .ok()
                .flatten()
                .and_then(|(_, native, _)| native)
        });
        let busy = native.as_deref().is_some_and(|native| {
            sessions.iter().any(|session| {
                session.id == native
                    && matches!(
                        session.state,
                        noyce_core::SessionState::Thinking | noyce_core::SessionState::Tool
                    )
            })
        });
        if crate::automation_runs::env_for_host(&guard, &host.session_id).is_some() {
            return failure(
                "This agent works for a scheduled task or bot run, which keeps the access the run allows. It is not restarted from Project trust.",
            );
        }
        if native.is_none() {
            return failure(
                "Noyce does not know this chat's conversation yet, so a restart would start it over. Send it a message first, then restart it.",
            );
        }
        if busy {
            return failure(
                "The agent is working. Wait for it to finish its turn, then restart it.",
            );
        }
        host
    };
    if noyce_pty::stop_session(&host.session_id).await.is_err() {
        return failure("Noyce could not stop the agent. Open its terminal and try again.");
    }
    match crate::resume_conversation(db, id).await {
        Ok(_) => json!({"type": "restart_agent_ack", "session_id": id}),
        Err(error) => json!({
            "type": "error",
            "message": format!("The agent stopped but did not start again: {error} Open the chat and send a message to start it."),
        }),
    }
}

/// `project_trust` (read one folder or chat, or every entry; `project_trust_get` with `repo`
/// is the same), `set_project_trust` and `restart_agent`. Only the desktop and approved devices reach the command dispatcher.
pub(crate) async fn remote_command(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    match request.get("type").and_then(Value::as_str) {
        Some("restart_agent") => restart(db, request).await,
        Some("set_project_trust") => {
            let Some(level) = request
                .get("level")
                .and_then(Value::as_str)
                .and_then(Level::parse)
            else {
                return failure("Choose Ask, Trust edits, Trust fully or Skip all permissions.");
            };
            let workspace = chat_workspace(db, request).await;
            let guard = db.lock().await;
            let folder = match folder_of(&guard, request, workspace.as_deref()) {
                Ok(folder) if !folder.is_empty() => folder,
                Ok(_) => return failure("Choose a project folder first."),
                Err(reply) => return reply,
            };
            if let Err(error) = save(&guard, &folder, level) {
                tracing::warn!(%error, "project trust was not saved");
                return failure(
                    "Noyce could not save project trust. Check free disk space, then try again.",
                );
            }
            tracing::info!(level = level.as_str(), "project trust changed");
            report(&guard, &folder)
        }
        _ => {
            let workspace = chat_workspace(db, request).await;
            let guard = db.lock().await;
            match folder_of(&guard, request, workspace.as_deref()) {
                Ok(folder) => {
                    let mut reply = report(&guard, &folder);
                    // The chat of a scheduled task or bot run has its own access, not the level.
                    reply["run_access"] = request
                        .get("session_id")
                        .and_then(Value::as_str)
                        .and_then(|chat| crate::automation_runs::run_access(&guard, chat))
                        .into();
                    reply
                }
                Err(reply) => reply,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Work moved to a task of its own keeps the access of whoever asked for it.
    #[tokio::test]
    async fn carried_work_stays_unwatched() {
        let inside = || async { UNWATCHED.try_with(Clone::clone).ok() };
        let run = Some(vec![("A".to_owned(), "b".to_owned())]);
        let spawn = || async { tokio::spawn(carried(inside())).await.expect("task") };
        assert_eq!(unwatched(spawn()).await, Some(None));
        let env = run.clone().unwrap_or_default();
        assert_eq!(unwatched_run(env, spawn()).await, Some(run));
        assert_eq!(spawn().await, None);
    }

    /// Tests that touch the shared saved levels take turns.
    static SHARED: Mutex<()> = Mutex::const_new(());

    /// Whether the chat's host started below Skip all, as an approval reads it.
    fn started_below_skip_all(db: &Database, agent: &str, id: &str, path: &str) -> bool {
        launched_with(db, agent, id, path).is_some_and(|level| level != Level::SkipAll)
    }

    fn entry(folder: &str, level: Level) -> Entry {
        Entry {
            folder: folder.to_owned(),
            level,
        }
    }

    /// Where Antigravity's command sandbox cannot run (here: an SSH machine whose last check
    /// found user namespaces blocked), the trust reply says so in plain words, for that machine
    /// only.
    #[test]
    fn the_reply_says_where_antigravity_has_no_sandbox() {
        let db = Database::open_in_memory().expect("db");
        db.conn_execute_pref(
            "ssh_targets",
            &json!([
                {"id": "a", "host": "box", "cwd": "~", "name": "Build box"},
                {"id": "b", "host": "other", "cwd": "~"},
            ])
            .to_string(),
        )
        .expect("targets");
        let checked = |userns: &str| {
            crate::ssh_remote::parse_check(
                &format!("\u{1e}NOYCE-CHECK\u{1e}\nsystem=Linux x86_64\nuserns={userns}\n"),
                "now",
            )
            .expect("check")
        };
        db.conn_execute_pref(
            "ssh_target_checks",
            &json!({"a": checked(",15000,1"), "b": checked("1,15000,0")}).to_string(),
        )
        .expect("checks");
        let note = |folder: &str| report(&db, folder)["agy_sandbox"].clone();
        let warning = note("ssh://box/srv/app");
        assert!(
            warning
                .as_str()
                .is_some_and(|text| text.contains("on Build box") && text.contains("asks")),
            "{warning}"
        );
        assert_eq!(note("ssh://other/srv/app"), Value::Null);
        assert_eq!(note(""), Value::Null);
    }

    #[test]
    fn folders_compare_across_windows_and_wsl_spellings() {
        assert_eq!(normalize(r"C:\Users\Me\Repo\"), "c:/users/me/repo");
        assert_eq!(normalize(r"\\?\C:\Users\Me\Repo"), "c:/users/me/repo");
        assert_eq!(normalize("/mnt/c/Users/Me/Repo"), "c:/users/me/repo");
        assert_eq!(
            normalize(r"\\wsl.localhost\Ubuntu\home\me\Repo"),
            normalize(r"\\wsl$\ubuntu\home\me\Repo/")
        );
        assert_eq!(
            normalize(r"\\wsl$\Ubuntu\home\me\Repo"),
            "wsl://ubuntu/home/me/Repo"
        );
        // Linux paths keep their case; a root stays a root.
        assert_eq!(normalize("/home/me/Repo/"), "/home/me/Repo");
        assert_ne!(normalize("/home/me/Repo"), normalize("/home/me/repo"));
        assert_eq!(normalize("C:/"), "c:/");
        assert_eq!(normalize("/"), "/");
        assert_eq!(normalize("ssh://dev@box/srv/app/"), "ssh://dev@box/srv/app");
        // Earlier versions saved a WSL repository as `UNC\wsl.localhost\...` (a verbatim path
        // with only `\\?\` cut off); it still names the same folder.
        assert_eq!(
            normalize(r"UNC\wsl.localhost\Ubuntu-22.04\home\me\Repo"),
            normalize(r"\\wsl.localhost\Ubuntu-22.04\home\me\Repo")
        );
    }

    #[test]
    fn a_wsl_chat_finds_a_level_saved_under_the_old_unc_spelling() {
        let entries = [entry(
            r"UNC\wsl.localhost\Ubuntu-22.04\home\me\Repo",
            Level::SkipAll,
        )];
        let found = find_in(
            &entries,
            Path::new(r"\\wsl.localhost\Ubuntu-22.04\home\me\Repo\src"),
        );
        assert_eq!(found.map(|entry| entry.level), Some(Level::SkipAll));
    }

    #[test]
    fn a_level_covers_subfolders_but_not_neighbours_and_the_closest_folder_wins() {
        let entries = [
            entry(r"C:\code\app", Level::Edits),
            entry(r"C:\code\app\vendor", Level::Ask),
            entry("ssh://dev@box/srv/site", Level::Full),
        ];
        let level = |path: &str| find_in(&entries, Path::new(path)).map(|e| e.level);
        assert_eq!(level(r"C:\code\app"), Some(Level::Edits));
        assert_eq!(level("/mnt/c/code/app/src/lib"), Some(Level::Edits));
        assert_eq!(level(r"c:\CODE\APP\vendor\x"), Some(Level::Ask));
        assert_eq!(
            level(r"C:\code\app-old"),
            None,
            "a neighbour with the same prefix"
        );
        assert_eq!(level(r"C:\code"), None, "a parent is not covered");
        assert_eq!(level("ssh://dev@box/srv/site/web"), Some(Level::Full));
        assert_eq!(level("ssh://dev@box/srv/other"), None);
    }

    #[test]
    fn a_chat_whose_folder_is_missing_still_reads_its_recorded_folder() {
        let db = Database::open_in_memory().expect("db");
        // Launched in a folder that is not on this disk (moved, or an unplugged drive).
        db.save_conversation_launch("host-x", "claude-code", "/gone/app", None)
            .expect("launch");
        let request = json!({"type": "project_trust", "session_id": "host-x"});
        assert_eq!(
            folder_of(&db, &request, None).expect("recorded folder"),
            "/gone/app"
        );
        let unknown = json!({"type": "project_trust", "session_id": "claude-code:none"});
        assert!(folder_of(&db, &unknown, None).is_err());
    }

    #[test]
    fn a_worktree_gets_its_repositorys_level() {
        let dir = tempfile::tempdir().expect("dir");
        let repo = dir.path().join("repo");
        let git = repo.join(".git");
        std::fs::create_dir_all(git.join("worktrees").join("wt")).expect("git");
        std::fs::write(
            git.join("worktrees").join("wt").join("commondir"),
            "../..\n",
        )
        .expect("c");
        // Noyce keeps worktrees outside the project folder.
        let tree = dir.path().join("noyce-worktrees").join("wt");
        std::fs::create_dir_all(&tree).expect("tree");
        std::fs::write(
            tree.join(".git"),
            format!("gitdir: {}\n", git.join("worktrees").join("wt").display()),
        )
        .expect("gitfile");
        let entries = [entry(&repo.to_string_lossy(), Level::Full)];
        assert_eq!(find_in(&entries, &tree).map(|e| e.level), Some(Level::Full));
        let other = tempfile::tempdir().expect("other");
        assert!(find_in(&entries, other.path()).is_none());
    }

    #[test]
    fn levels_are_saved_per_folder_and_replace_the_earlier_choice() {
        let _turn = SHARED.blocking_lock();
        let db = Database::open_in_memory().expect("db");
        assert!(read(&db).is_empty());
        save(&db, r"C:\code\app", Level::Edits).expect("save");
        save(&db, "/mnt/c/code/app/", Level::Full).expect("same folder, other spelling");
        save(&db, r"C:\code\api", Level::Ask).expect("explicit ask is remembered");
        let saved = read(&db);
        assert_eq!(saved.len(), 2, "{saved:?}");
        assert!(saved.contains(&entry("/mnt/c/code/app/", Level::Full)));
        assert!(saved.contains(&entry(r"C:\code\api", Level::Ask)));
        // Unreadable saved data reads as nothing chosen, never as trusted.
        db.conn_execute_pref(PREF_KEY, "not json").expect("corrupt");
        assert!(read(&db).is_empty());
    }

    #[test]
    fn no_level_below_skip_all_passes_a_bypass_flag_here_or_over_ssh() {
        let _turn = SHARED.blocking_lock();
        *cache().write().unwrap() = vec![
            entry("/p/ask", Level::Ask),
            entry("/p/edits", Level::Edits),
            entry("/p/full", Level::Full),
            entry("/p/skip", Level::SkipAll),
        ];
        let escalates = |args: &[String]| {
            args.iter().any(|arg| {
                let arg = arg.to_ascii_lowercase();
                [
                    "dangerously",
                    "yolo",
                    "bypass",
                    "danger-full-access",
                    "always-proceed",
                    "approve-all",
                    "allow-all",
                ]
                .iter()
                .any(|flag| arg.contains(flag))
            })
        };
        let agents = [
            "claude",
            "claude-code",
            "codex",
            "agy",
            "antigravity",
            "opencode",
            "generic-cli:aider",
        ];
        for agent in agents {
            for folder in ["/p/ask", "/p/edits/src", "/p/full", "/elsewhere"] {
                assert!(!escalates(&args_for(agent, folder)), "{agent} {folder}");
                for unattended in [false, true] {
                    let words = crate::ssh_remote::trust_words(agent, folder, unattended);
                    assert!(!escalates(&words), "{agent} {folder} {unattended}");
                }
            }
            // Unattended runs never get Skip all, here or on an SSH host.
            assert!(!escalates(&crate::ssh_remote::trust_words(
                agent, "/p/skip", true
            )));
        }
        // Only the confirmed Skip all level passes them, to an attended chat.
        for agent in ["claude", "codex", "antigravity"] {
            assert!(escalates(&args_for(agent, "/p/skip")), "{agent}");
        }
        // Held requests: Codex and Antigravity commands go to the person at every level below
        // Skip all, and an unattended run never gets Skip all's answer-everything.
        for agent in ["codex", "agy", "antigravity"] {
            for unattended in [false, true] {
                for folder in ["/p/ask", "/p/edits", "/p/full", "/p/skip"] {
                    let held = !covers(Path::new(folder), agent, "execute", &[], unattended);
                    assert_eq!(held, unattended || folder != "/p/skip", "{agent} {folder}");
                }
            }
        }
        assert!(covers(
            Path::new("/p/skip"),
            "claude",
            "WebFetch",
            &[],
            false
        ));
        assert!(!covers(
            Path::new("/p/skip"),
            "claude",
            "WebFetch",
            &[],
            true
        ));
        cache().write().unwrap().clear();
    }

    /// What `noyce_pty` passes the agent: the launch's own trust entry, else [`launch_level`].
    fn launch_args(host: &str, agent: &str, repo: &str) -> Vec<String> {
        let level = unwatched_env(host, agent, Path::new(repo))
            .pop()
            .map(|(_, level)| level)
            .or_else(|| launch_level(host, agent, Path::new(repo)))
            .unwrap_or_default();
        noyce_pty::project_trust_args(agent, &level)
    }

    #[tokio::test]
    async fn a_run_agent_restarted_on_its_own_keeps_the_run_access() {
        let _turn = SHARED.lock().await;
        *cache().write().unwrap() = vec![entry("/p/skip-run", Level::SkipAll)];
        std::fs::create_dir_all(noyce_pty::sessions_dir()).expect("sessions");
        let edits = vec![(noyce_pty::UNATTENDED_ENV.to_owned(), "edits".to_owned())];
        let env = unwatched_run(edits.clone(), async {
            unwatched_env("run-restart", "claude-code", Path::new("/p/skip-run"))
        })
        .await;
        assert_eq!(env, edits);
        assert_eq!(launched_level("run-restart"), Some(Level::Edits));
        // A run with no access of its own falls back to the capped project level.
        let env = unwatched_run(Vec::new(), async {
            unwatched_env("run-restart", "claude-code", Path::new("/p/skip-run"))
        })
        .await;
        assert_eq!(
            env,
            vec![(noyce_pty::PROJECT_TRUST_ENV.to_owned(), "full".to_owned())]
        );
        let _ = std::fs::remove_file(launch_record("run-restart"));
        cache().write().unwrap().clear();
    }

    #[tokio::test]
    async fn a_chat_that_skips_all_is_known_here_and_over_ssh() {
        let _turn = SHARED.lock().await;
        let there = "ssh://me@vm/srv/shop";
        *cache().write().unwrap() = vec![
            entry("/p/skip", Level::SkipAll),
            entry(there, Level::SkipAll),
        ];
        std::fs::create_dir_all(noyce_pty::sessions_dir()).expect("sessions");
        let db = Database::open_in_memory().expect("db");
        let host = "skips-all-here";
        launch_args(host, "codex", "/p/skip");
        assert!(skips_all(&db, host, "/p/skip"));
        unwatched(async { launch_args(host, "codex", "/p/skip") }).await;
        assert!(!skips_all(&db, host, "/p/skip"), "started below it");
        let _ = std::fs::remove_file(launch_record(host));
        assert!(skips_all(&db, "over-ssh", there));
        assert!(!skips_all(&db, "over-ssh", "ssh://me@vm/srv/other"));
    }

    /// The first chat on a new computer starts before the folder of the sessions is there.
    #[test]
    fn what_the_first_chat_started_with_is_noted_too() {
        let home = tempfile::tempdir().expect("home");
        let record = home.path().join("sessions").join("first.trust");
        note_start(&record, "skip_all");
        let noted = std::fs::read_to_string(&record).expect("noted");
        assert_eq!(noted, "skip_all");
    }

    #[tokio::test]
    async fn a_running_chat_without_a_note_counts_as_its_project_does() {
        let _turn = SHARED.lock().await;
        *cache().write().unwrap() = vec![entry("/p/skip-lost", Level::SkipAll)];
        let sessions = noyce_pty::sessions_dir();
        std::fs::create_dir_all(&sessions).expect("sessions");
        let db = Database::open_in_memory().expect("db");
        let host = "lost-its-note";
        assert!(!skips_all(&db, host, "/p/skip-lost"), "it does not run");
        let running = sessions.join(format!("{host}.json"));
        std::fs::write(&running, "{}").expect("host");
        assert!(skips_all(&db, host, "/p/skip-lost"));
        assert!(!skips_all(&db, host, "/p/else"));
        let _ = std::fs::remove_file(running);
    }

    #[tokio::test]
    async fn a_restart_nobody_asked_for_never_gets_skip_all() {
        let _turn = SHARED.lock().await;
        *cache().write().unwrap() = vec![
            entry("/p/skip", Level::SkipAll),
            entry("/p/edits", Level::Edits),
        ];
        std::fs::create_dir_all(noyce_pty::sessions_dir()).expect("sessions");
        for agent in ["claude-code", "codex", "antigravity"] {
            let host = format!("resume-unwatched-{agent}");
            let restarted = unwatched(async { launch_args(&host, agent, "/p/skip/src") }).await;
            assert!(
                !restarted.iter().any(|arg| arg.contains("dangerously")),
                "{agent}: {restarted:?}"
            );
            assert_eq!(
                restarted,
                noyce_pty::project_trust_args(agent, "full"),
                "{agent}"
            );
            // On an SSH machine as well.
            let there = unwatched(async { args_for(agent, "/p/skip") }).await;
            assert_eq!(there, restarted, "{agent}");
            // The host says it started below the project's level, so Restart agent is offered.
            assert_eq!(launched_level(&host), Some(Level::Full), "{agent}");
            // Lower levels are unchanged, and a Resume the person clicks keeps Skip all.
            let edits = unwatched(async { launch_args(&host, agent, "/p/edits") }).await;
            assert_eq!(
                edits,
                noyce_pty::project_trust_args(agent, "edits"),
                "{agent}"
            );
            let clicked = launch_args(&host, agent, "/p/skip");
            assert_eq!(
                clicked,
                noyce_pty::project_trust_args(agent, "skip_all"),
                "{agent}"
            );
            let _ = std::fs::remove_file(launch_record(&host));
        }
        // What a restarted Claude Code holds (web fetch, say) is not answered as at Skip all.
        let native = "claude-code:native-unwatched";
        noyce_pty::save_session_record(&noyce_pty::SessionRecord {
            session_id: "resume-unwatched".into(),
            agent: "claude-code".into(),
            repo_path: "/p/skip".into(),
            model: None,
            host_pid: std::process::id(),
            child_pid: std::process::id(),
            port: 1,
            token: "fixture".into(),
            started_at: chrono::Utc::now().to_rfc3339(),
            native_id: Some(native.into()),
            first_input_at: None,
        })
        .expect("live host");
        let _ = std::fs::remove_file(launch_record("resume-unwatched"));
        let db = Database::open_in_memory().expect("db");
        let below = |id: &str| started_below_skip_all(&db, "claude", id, "/p/skip");
        assert!(!below("native-unwatched"), "no note yet");
        unwatched(async { launch_args("resume-unwatched", "claude-code", "/p/skip") }).await;
        for id in ["native-unwatched", native, "resume-unwatched"] {
            assert!(below(id), "{id}");
        }
        launch_args("resume-unwatched", "claude-code", "/p/skip");
        assert!(!below(native), "a clicked Resume keeps Skip all");
        let _ = std::fs::remove_file(launch_record("resume-unwatched"));
        let _ = std::fs::remove_file(noyce_pty::session_file_path("resume-unwatched"));
        // Agents without permission flags get nothing either way.
        assert!(
            unwatched(async { launch_args("h", "opencode", "/p/skip") })
                .await
                .is_empty()
        );
        cache().write().unwrap().clear();
    }

    /// A fresh host Noyce started by itself does not know its agent's chat until the agent names
    /// it, so the first requests come with an id no host has: a live host of that agent in that
    /// folder that started below Skip all and knows no chat caps them. Once the daemon binds the
    /// chat to its host, the host keeps it and is found by it.
    #[tokio::test]
    async fn a_fresh_restart_is_capped_before_its_agent_names_its_chat() {
        let _turn = SHARED.lock().await;
        let db = Database::open_in_memory().expect("db");
        let dir = tempfile::tempdir().expect("dir");
        let folder = dir.path().canonicalize().expect("real");
        let folder = folder.to_string_lossy().into_owned();
        *cache().write().unwrap() = vec![entry(&folder, Level::SkipAll)];
        std::fs::create_dir_all(noyce_pty::sessions_dir()).expect("sessions");
        let host = |id: &str, agent: &str, repo: &str| {
            noyce_pty::save_session_record(&noyce_pty::SessionRecord {
                session_id: id.into(),
                agent: agent.into(),
                repo_path: repo.into(),
                model: None,
                host_pid: std::process::id(),
                child_pid: std::process::id(),
                port: 1,
                token: "fixture".into(),
                started_at: chrono::Utc::now().to_rfc3339(),
                native_id: None,
                first_input_at: None,
            })
            .expect("live host");
        };
        let gone = |id: &str| {
            let _ = std::fs::remove_file(launch_record(id));
            let _ = std::fs::remove_file(noyce_pty::session_file_path(id));
        };
        for agent in ["claude-code", "codex", "antigravity"] {
            let fresh = format!("fresh-auto-{agent}");
            host(&fresh, agent, &folder);
            unwatched(async { launch_args(&fresh, agent, &folder) }).await;
            assert!(
                started_below_skip_all(&db, agent, "brand-new", &folder),
                "{agent}"
            );
            // Not for another agent, nor in another folder.
            let other = if agent == "codex" {
                "claude-code"
            } else {
                "codex"
            };
            assert!(
                !started_below_skip_all(&db, other, "brand-new", &folder),
                "{agent}"
            );
            assert!(
                !started_below_skip_all(&db, agent, "brand-new", "/elsewhere"),
                "{agent}"
            );
            gone(&fresh);
        }
        // A chat the person started at Skip all is not capped.
        host("clicked", "claude-code", &folder);
        launch_args("clicked", "claude-code", &folder);
        assert!(!started_below_skip_all(&db, "claude", "new-chat", &folder));
        // The daemon binds the automatic host's chat: the host keeps it, so it no longer caps
        // the person's other chats there.
        host("fresh-auto", "claude-code", &folder);
        unwatched(async { launch_args("fresh-auto", "claude-code", &folder) }).await;
        db.bind_conversation_host("fresh-auto", "claude-code:bound-chat")
            .expect("bind");
        assert!(started_below_skip_all(&db, "claude", "bound-chat", &folder));
        // Found by the binding alone: the host's own record is never rewritten from here.
        assert_eq!(
            noyce_pty::load_session_record("fresh-auto")
                .expect("host")
                .native_id,
            None
        );
        assert!(!started_below_skip_all(&db, "claude", "new-chat", &folder));
        for id in ["clicked", "fresh-auto"] {
            gone(id);
        }
        cache().write().unwrap().clear();
    }

    /// Two fresh chats of one agent in one project, neither bound to its host yet: one host
    /// started at Ask, the other after the level was raised. Either may be the one asking, so
    /// the held edit goes to the person whichever host is listed first.
    #[tokio::test]
    async fn an_unsure_fresh_host_sends_a_held_edit_to_the_person() {
        let _turn = SHARED.lock().await;
        let db = Database::open_in_memory().expect("db");
        let dir = tempfile::tempdir().expect("dir");
        let folder = dir.path().canonicalize().expect("real");
        let folder = folder.to_string_lossy().into_owned();
        *cache().write().unwrap() = vec![entry(&folder, Level::Edits)];
        std::fs::create_dir_all(noyce_pty::sessions_dir()).expect("sessions");
        for agent in ["claude-code", "codex", "antigravity"] {
            let hosts = [format!("unsure-a-{agent}"), format!("unsure-b-{agent}")];
            for id in &hosts {
                noyce_pty::save_session_record(&noyce_pty::SessionRecord {
                    session_id: id.clone(),
                    agent: agent.into(),
                    repo_path: folder.clone(),
                    model: None,
                    host_pid: std::process::id(),
                    child_pid: std::process::id(),
                    port: 1,
                    token: "fixture".into(),
                    started_at: chrono::Utc::now().to_rfc3339(),
                    native_id: None,
                    first_input_at: None,
                })
                .expect("live host");
            }
            let held = |first: Level, second: Level| {
                std::fs::write(launch_record(&hosts[0]), first.as_str()).expect("note");
                std::fs::write(launch_record(&hosts[1]), second.as_str()).expect("note");
                asks_by_choice(launched_with(&db, agent, "brand-new", &folder), "Edit")
            };
            for flags in [Level::Edits, Level::Full] {
                assert!(held(Level::Ask, flags), "{agent} Ask then {flags:?}");
                assert!(held(flags, Level::Ask), "{agent} {flags:?} then Ask");
            }
            // Both started at Ask: the level answers, as for one host.
            assert!(!held(Level::Ask, Level::Ask), "{agent}");
            for id in &hosts {
                let _ = std::fs::remove_file(launch_record(id));
                let _ = std::fs::remove_file(noyce_pty::session_file_path(id));
            }
        }
        cache().write().unwrap().clear();
    }

    /// An agent Noyce started with its trust flags (Trust edits or Trust fully) already makes
    /// ordinary edits in the project itself, so an edit it still holds is one it chose to ask
    /// about: neither the level nor a remembered "Trust this project" answers it. One started
    /// at Ask asks about every edit, so the level answers those inside the project.
    #[tokio::test]
    async fn an_agent_at_its_trust_flags_gets_no_held_edit_answered() {
        let _turn = SHARED.lock().await;
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
        let dir = tempfile::tempdir().expect("dir");
        let root = dir.path().canonicalize().expect("real");
        std::fs::create_dir_all(root.join("src")).expect("src");
        let folder = root.to_string_lossy().into_owned();
        let inside = vec![root.join("src").join("a.rs").to_string_lossy().into_owned()];
        std::fs::create_dir_all(noyce_pty::sessions_dir()).expect("sessions");
        for agent in ["claude-code", "codex", "antigravity"] {
            let host = format!("flags-{agent}");
            noyce_pty::save_session_record(&noyce_pty::SessionRecord {
                session_id: host.clone(),
                agent: agent.into(),
                repo_path: folder.clone(),
                model: None,
                host_pid: std::process::id(),
                child_pid: std::process::id(),
                port: 1,
                token: "fixture".into(),
                started_at: chrono::Utc::now().to_rfc3339(),
                native_id: None,
                first_input_at: None,
            })
            .expect("live host");
            let held = || crate::approvals::project_trusted(&db, &host, agent, "Edit", &inside);
            for level in [Level::Edits, Level::Full] {
                *cache().write().unwrap() = vec![entry(&folder, level)];
                launch_args(&host, agent, &folder);
                assert!(!held().await, "{agent} {level:?}");
                db.lock()
                    .await
                    .set_project_trusted(&folder, true)
                    .expect("remember");
                assert!(!held().await, "remembered {agent} {level:?}");
                db.lock()
                    .await
                    .set_project_trusted(&folder, false)
                    .expect("forget");
            }
            *cache().write().unwrap() = vec![entry(&folder, Level::Ask)];
            launch_args(&host, agent, &folder);
            *cache().write().unwrap() = vec![entry(&folder, Level::Edits)];
            assert!(held().await, "started at Ask {agent}");
            let _ = std::fs::remove_file(launch_record(&host));
            let _ = std::fs::remove_file(noyce_pty::session_file_path(&host));
        }
        cache().write().unwrap().clear();
    }

    /// A scheduled task or bot run starts its agent with its own options (edits, or edits and
    /// commands) and no trust lookup: an edit it still holds is one it chose to ask about, so
    /// the level does not answer it. A run in an Ask project starts with none and asks about
    /// every edit, as a chat started at Ask does.
    #[tokio::test]
    async fn an_unattended_run_gets_no_held_edit_answered() {
        let _turn = SHARED.lock().await;
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
        let dir = tempfile::tempdir().expect("dir");
        let root = dir.path().canonicalize().expect("real");
        std::fs::create_dir_all(root.join("src")).expect("src");
        let folder = root.to_string_lossy().into_owned();
        let inside = vec![root.join("src").join("a.rs").to_string_lossy().into_owned()];
        std::fs::create_dir_all(noyce_pty::sessions_dir()).expect("sessions");
        for agent in ["claude-code", "codex", "antigravity", "opencode"] {
            let host = format!("run-{agent}");
            noyce_pty::save_session_record(&noyce_pty::SessionRecord {
                session_id: host.clone(),
                agent: agent.into(),
                repo_path: folder.clone(),
                model: None,
                host_pid: std::process::id(),
                child_pid: std::process::id(),
                port: 1,
                token: "fixture".into(),
                started_at: chrono::Utc::now().to_rfc3339(),
                native_id: None,
                first_input_at: None,
            })
            .expect("live host");
            let held = || crate::approvals::project_trusted(&db, &host, agent, "Edit", &inside);
            for level in [Level::Edits, Level::Full] {
                *cache().write().unwrap() = vec![entry(&folder, level)];
                for access in ["edits", "commands"] {
                    let env = [(noyce_pty::UNATTENDED_ENV.to_owned(), access.to_owned())];
                    note_unattended(&host, agent, &env);
                    // OpenCode has no such options and asks about every edit.
                    assert_eq!(
                        held().await,
                        agent == "opencode",
                        "{agent} {level:?} {access}"
                    );
                    let _ = std::fs::remove_file(launch_record(&host));
                }
                note_unattended(&host, agent, &[]);
                assert!(held().await, "no access {agent} {level:?}");
            }
            let _ = std::fs::remove_file(noyce_pty::session_file_path(&host));
        }
        cache().write().unwrap().clear();
    }

    #[test]
    fn approvals_and_the_folder_screen_follow_the_level() {
        let _turn = SHARED.blocking_lock();
        // A rooted path on Windows has a drive; one without names no real file there.
        let p = |s: &str| {
            if cfg!(windows) {
                format!("C:{s}")
            } else {
                s.to_owned()
            }
        };
        let entries = [
            entry(&p("/p/ask"), Level::Ask),
            entry(&p("/p/edits"), Level::Edits),
            entry(&p("/p/full"), Level::Full),
        ];
        *cache().write().unwrap() = entries.to_vec();
        let path = Path::new;
        let covers = |folder: &str, agent, tool| {
            covers(
                path(folder),
                agent,
                tool,
                &[format!("{folder}/src/a.rs")],
                false,
            )
        };
        assert!(!covers(&p("/p/ask"), "claude", "Edit"));
        // The folder-trust screen: answered at every trusted level, never at Ask.
        for folder in [&p("/p/ask"), "/elsewhere"] {
            assert!(!answers_in(folder), "{folder}");
            assert!(!covers(folder, "codex", "TrustFolder"), "{folder}");
        }
        for folder in [&p("/p/edits/src"), &p("/p/full")] {
            assert!(answers_in(folder), "{folder}");
            assert!(covers(folder, "codex", "TrustFolder"), "{folder}");
        }
        assert!(covers(&p("/p/edits"), "codex", "Write"));
        assert!(covers(&p("/p/edits"), "antigravity", "edit"));
        assert!(!covers(&p("/p/edits"), "claude-code", "Bash"));
        assert!(!covers(&p("/p/edits"), "agy", "execute"));
        // Trust fully allows Claude Code's commands, as its `--allowedTools Bash PowerShell`.
        assert!(covers(&p("/p/full"), "claude-code", "Bash"));
        assert!(covers(&p("/p/full"), "claude", "PowerShell"));
        // Codex and Antigravity ask only to leave their sandbox: the person decides.
        for agent in ["codex", "agy", "antigravity"] {
            for tool in ["Bash", "execute", "shell", "PowerShell"] {
                assert!(!covers(&p("/p/full"), agent, tool), "{agent} {tool}");
                assert!(leaves_sandbox(agent, tool), "{agent} {tool}");
            }
            assert!(covers(&p("/p/full"), agent, "Edit"), "{agent}");
        }
        assert!(!leaves_sandbox("claude-code", "Bash"));
        // Not widened for agents Noyce sets no permissions for.
        for agent in ["opencode", "generic-cli:aider", "terminal"] {
            assert!(!covers(&p("/p/full"), agent, "Bash"), "{agent}");
        }
        for agent in ["claude-code", "codex", "antigravity"] {
            assert!(!covers(&p("/p/full"), agent, "WebFetch"));
            assert!(!covers(&p("/p/full"), agent, "Permissions"));
        }
        assert_eq!(
            args_for("claude-code", &p("/p/full")),
            noyce_pty::project_trust_args("claude", "full")
        );
        assert!(args_for("opencode", &p("/p/full")).is_empty());
        assert_eq!(unattended_access(path(&p("/p/full/x"))), Some("commands"));
        assert_eq!(unattended_access(path(&p("/p/edits"))), Some("edits"));
        assert_eq!(unattended_access(path(&p("/p/ask"))), None);
        assert!(args_for("codex", &p("/p/ask")).is_empty());
        cache().write().unwrap().clear();
    }

    /// A project opened through a link is compared by its real path too, as the files are: an
    /// edit inside it is answered, one outside it still goes to the person.
    #[cfg(unix)]
    #[test]
    fn a_project_reached_through_a_link_answers_edits_inside_it() {
        let dir = tempfile::tempdir().expect("dir");
        let real = dir.path().canonicalize().expect("real").join("real");
        std::fs::create_dir_all(real.join("src")).expect("src");
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&real, &link).expect("link");
        let inside = real.join("src").join("a.rs").to_string_lossy().into_owned();
        let outside = dir.path().join("b.rs").to_string_lossy().into_owned();
        assert!(stays_inside(&link, "Edit", &[inside]));
        assert!(!stays_inside(&link, "Edit", &[outside]));
    }

    /// Below an attended Skip all, an edit is answered only when every file it names is inside
    /// the project folder by its real path; an agent at its trust flags asks only about edits
    /// that leave its scope, so the rest goes to the person.
    #[test]
    fn an_edit_is_answered_only_inside_the_project_folder() {
        let _turn = SHARED.blocking_lock();
        let dir = tempfile::tempdir().expect("dir");
        let root = dir.path().canonicalize().expect("real");
        let outside = root.join("outside");
        std::fs::create_dir_all(&outside).expect("outside");
        let wsl = r"\\wsl.localhost\Ubuntu\home\me\proj";
        let ssh = "ssh://dev@vm.example/srv/app";
        let mut entries = vec![entry(wsl, Level::Full), entry(ssh, Level::Full)];
        let mut projects = Vec::new();
        for level in [Level::Edits, Level::Full, Level::SkipAll] {
            let project = root.join(level.as_str());
            std::fs::create_dir_all(project.join("src")).expect("project");
            entries.push(entry(&project.to_string_lossy(), level));
            projects.push((level, project));
        }
        *cache().write().unwrap() = entries;
        let text = |path: &Path| path.to_string_lossy().into_owned();
        for (level, project) in &projects {
            let edit = |files: &[String], unattended| {
                ["codex", "claude-code", "antigravity"]
                    .iter()
                    .all(|agent| covers(project, agent, "Edit", files, unattended))
            };
            let inside = text(&project.join("src").join("new.rs"));
            assert!(edit(std::slice::from_ref(&inside), false), "{level:?}");
            assert!(edit(std::slice::from_ref(&inside), true), "{level:?}");
            let attended_skip_all = *level == Level::SkipAll;
            for files in [
                Vec::new(),
                vec![text(&outside.join(".bashrc"))],
                vec![inside.clone(), text(&outside.join("x"))],
                vec![format!("{}/src/../../outside/x", text(project))],
                vec!["src/new.rs".to_owned()],
                // Files that make an agent or git run code are the person's to allow.
                vec![text(&project.join(".claude").join("settings.json"))],
                vec![text(&project.join(".git").join("hooks").join("pre-commit"))],
                vec![text(&project.join(".mcp.json"))],
                // At any depth, in any case, as Windows spells them (trailing dots and spaces
                // dropped), and for every agent's and tool's own settings.
                vec![text(
                    &project.join("sub").join(".claude").join("settings.json"),
                )],
                vec![text(
                    &project.join("sub").join(".git").join("hooks").join("x"),
                )],
                vec![text(&project.join(".Claude").join("settings.json"))],
                vec![text(&project.join(".MCP.json"))],
                vec![text(&project.join(".claude.").join("settings.json"))],
                vec![text(&project.join(".git ").join("config"))],
                vec![text(&project.join("opencode.json"))],
                vec![text(&project.join("opencode.jsonc"))],
                vec![text(&project.join(".opencode").join("plugin").join("x.ts"))],
                vec![text(&project.join(".vscode").join("tasks.json"))],
                vec![text(&project.join(".config").join("git").join("config"))],
                vec![text(&project.join(".husky").join("pre-commit"))],
                vec![text(&project.join(".envrc"))],
                vec![text(&project.join("lefthook.yml"))],
                vec![text(&project.join(".pre-commit-config.yaml"))],
                vec![text(&project.join(".npmrc"))],
                // Claude Code's protected files, and editor and tool settings that run code.
                vec![text(&project.join(".gitconfig"))],
                vec![text(&project.join(".bashrc"))],
                vec![text(&project.join("sub").join(".zshrc"))],
                vec![text(&project.join(".profile"))],
                vec![text(&project.join(".ripgreprc"))],
                vec![text(&project.join(".yarn").join("plugins").join("x.cjs"))],
                vec![text(&project.join(".mvn").join("wrapper").join("x"))],
                vec![text(&project.join("bunfig.toml"))],
                vec![text(&project.join(".bazelrc"))],
                vec![text(&project.join("lefthook.yaml"))],
                vec![text(
                    &project.join("gradle").join("gradle-wrapper.properties"),
                )],
                vec![text(&project.join(".devcontainer.json"))],
                vec![text(&project.join("pyrightconfig.json"))],
                vec![text(&project.join(".cursor").join("mcp.json"))],
                vec![text(&project.join(".zed").join("settings.json"))],
                vec![text(&project.join("mise.toml"))],
                vec![text(&project.join(".mise.toml"))],
                vec![text(&project.join(".agents").join("skills").join("x.md"))],
                vec![text(&project.join(".agent").join("workflows").join("x.md"))],
            ] {
                assert_eq!(
                    edit(&files, false),
                    attended_skip_all,
                    "{level:?} {files:?}"
                );
                assert!(!edit(&files, true), "unattended {level:?} {files:?}");
            }
            #[cfg(unix)]
            {
                let link = project.join("link");
                let _ = std::os::unix::fs::symlink(&outside, &link);
                assert_eq!(
                    edit(&[text(&link.join("x"))], false),
                    attended_skip_all,
                    "a link out of the project"
                );
            }
        }
        // A WSL chat's files cannot be read by their real path here (the Claude Code hook runs
        // through Windows interop too), so its edits go to the person, for every agent.
        for agent in ["claude-code", "codex", "antigravity", "opencode"] {
            for file in [
                "/home/me/proj/src/a.rs",
                r"\\wsl.localhost\Ubuntu\home\me\proj\src\a.rs",
                "/home/me/.bashrc",
            ] {
                assert!(
                    !covers(Path::new(wsl), agent, "Write", &[file.to_owned()], false),
                    "{agent} {file}"
                );
            }
        }
        // An SSH machine's files cannot be checked here: they go to the person.
        assert!(!covers(
            Path::new(ssh),
            "claude-code",
            "Write",
            &["/srv/app/a.rs".to_owned()],
            false
        ));
        // Commands and the folder screen name no file and are unchanged.
        assert!(covers(&projects[1].1, "claude-code", "Bash", &[], false));
        assert!(covers(&projects[0].1, "codex", "TrustFolder", &[], false));
        cache().write().unwrap().clear();
    }

    #[tokio::test]
    async fn the_setting_is_read_and_changed_through_the_command_protocol() {
        let _turn = SHARED.lock().await;
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
        let dir = tempfile::tempdir().expect("dir");
        let folder = dir.path().to_string_lossy().into_owned();
        let read = remote_command(&db, &json!({"type": "project_trust", "folder": folder})).await;
        assert_eq!(read["type"], "project_trust");
        assert_eq!(
            read["level"],
            Value::Null,
            "never chosen: the first-open question shows"
        );
        for bad in [
            json!({"level": "invalid_level", "folder": folder}),
            json!({"level": "full"}),
        ] {
            let mut request = bad.clone();
            request["type"] = json!("set_project_trust");
            assert_eq!(
                remote_command(&db, &request).await["type"],
                "error",
                "{bad}"
            );
        }
        let set = remote_command(
            &db,
            &json!({"type": "set_project_trust", "folder": folder, "level": "edits"}),
        )
        .await;
        assert_eq!(set["level"], "edits", "{set}");
        assert_eq!(set["project_folder"], json!(folder));
        let sub = dir.path().join("src");
        std::fs::create_dir_all(&sub).expect("sub");
        let read = remote_command(
            &db,
            &json!({"type": "project_trust", "folder": sub.to_string_lossy()}),
        )
        .await;
        assert_eq!(read["level"], "edits");
        assert_eq!(read["project_folder"], json!(folder));
        let restart =
            remote_command(&db, &json!({"type": "restart_agent", "session_id": "nope"})).await;
        assert_eq!(restart["type"], "error");
        let skip = remote_command(
            &db,
            &json!({"type": "set_project_trust", "folder": folder, "level": "skip_all"}),
        )
        .await;
        assert_eq!(skip["level"], "skip_all");
        assert_eq!(unattended_access(&sub), Some("commands"));
        assert_eq!(
            args_for("claude", &sub.to_string_lossy()),
            ["--dangerously-skip-permissions"]
        );
        assert_eq!(
            args_for("codex", &sub.to_string_lossy()),
            ["--dangerously-bypass-approvals-and-sandbox"]
        );
        assert_eq!(
            args_for("antigravity", &sub.to_string_lossy()),
            ["--dangerously-skip-permissions"]
        );
        cache().write().unwrap().clear();
    }

    fn host(id: &str, folder: &str) -> noyce_pty::SessionRecord {
        noyce_pty::SessionRecord {
            session_id: id.into(),
            agent: "generic-cli".into(),
            repo_path: folder.into(),
            model: None,
            host_pid: 0,
            child_pid: 0,
            port: 0,
            token: String::new(),
            started_at: String::new(),
            native_id: None,
            first_input_at: None,
        }
    }

    /// The folder question is answered only on the person's say-so: a level above Ask, or the
    /// project remembered with "Trust this project" on an approval (which keeps the level at Ask).
    /// Neither one: the agent asks.
    #[tokio::test]
    async fn a_project_remembered_from_an_approval_also_answers_the_folder_question() {
        let _turn = SHARED.lock().await;
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
        let dir = tempfile::tempdir().expect("dir");
        let folder = |name: &str| {
            let path = dir.path().join(name);
            std::fs::create_dir_all(&path).expect("folder");
            path.canonicalize()
                .expect("real")
                .to_string_lossy()
                .into_owned()
        };
        let (remembered, plain, trusted) =
            (folder("remembered"), folder("plain"), folder("trusted"));
        {
            let guard = db.lock().await;
            for (chat, path) in [("a", &remembered), ("b", &plain), ("c", &trusted)] {
                guard
                    .save_conversation_launch(&format!("codex:{chat}"), "codex", path, None)
                    .expect("launch");
            }
            guard
                .set_project_trusted(&remembered, true)
                .expect("remember");
        }
        for folder in [&remembered, &plain] {
            remote_command(
                &db,
                &json!({"type": "set_project_trust", "folder": folder, "level": "ask"}),
            )
            .await;
        }
        remote_command(
            &db,
            &json!({"type": "set_project_trust", "folder": trusted, "level": "edits"}),
        )
        .await;
        // As the background watch sees a host: by its own id, with no chat open.
        let answers = |chat: &str, path: &str| {
            let db = Arc::clone(&db);
            let mut record = host(&format!("pty-{chat}"), path);
            record.agent = "codex".into();
            async move { crate::session_setup::answers_trust(&db, &record).await }
        };
        assert_eq!(level_for(Path::new(&remembered)), Level::Ask);
        // The level alone (what the background watch used to ask) misses a remembered project.
        assert!(!answers_folder_question(&db, &host("pty-a", &remembered)).await);
        assert!(answers("a", &remembered).await, "remembered at Ask");
        assert!(!answers("b", &plain).await, "neither level nor remembered");
        assert!(answers("c", &trusted).await, "level above Ask");
        assert!(
            !answers("missing", &dir.path().join("elsewhere").to_string_lossy()).await,
            "an unknown chat"
        );
        let his = crate::jake::folder();
        let of = |path: std::path::PathBuf| path.to_string_lossy().into_owned();
        assert!(answers("d", &of(his.clone())).await, "Jake's own folder");
        assert!(!answers("e", &of(his.join("x"))).await, "nothing in it");
        let beside = his.parent().unwrap().join("other");
        assert!(!answers("f", &of(beside)).await, "nothing beside it");
        cache().write().unwrap().clear();
    }

    /// Issue 695: the agent's folder question is answered at every trusted level and never at
    /// Ask, whether or not Noyce cloned the folder: on this computer, in a WSL share, on an SSH
    /// machine (worktrees included) and on a VM (whose Noyce sees its own local folders).
    #[tokio::test]
    async fn the_folder_question_follows_the_level_everywhere() {
        let _turn = SHARED.lock().await;
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
        let dir = tempfile::tempdir().expect("dir");
        let clone = dir.path().join("acme").join("widgets");
        let mine = dir.path().join("mine");
        std::fs::create_dir_all(clone.join("src")).expect("clone");
        std::fs::create_dir_all(&mine).expect("mine");
        let local = clone.to_string_lossy().into_owned();
        let mine = mine.to_string_lossy().into_owned();
        let ssh = "ssh://dev@box/home/dev/noyce/repos/github.com/acme/widgets";
        let wsl = r"\\wsl.localhost\Ubuntu\home\ada\api";
        let answers = |path: &str| {
            let db = Arc::clone(&db);
            let record = host("ssh-1", path);
            async move { answers_folder_question(&db, &record).await }
        };
        let set = |folder: &str, level: &str| {
            let db = Arc::clone(&db);
            let request = json!({"type": "set_project_trust", "folder": folder, "level": level});
            async move { remote_command(&db, &request).await }
        };
        let folders = [local.as_str(), mine.as_str(), ssh, wsl];
        // Never chosen, and at Ask: the agent asks, and nothing else changes either.
        for folder in folders {
            assert!(!answers(folder).await, "{folder}");
        }
        for folder in folders {
            assert_eq!(set(folder, "ask").await["level"], "ask", "{folder}");
            assert!(!answers(folder).await, "at Ask: {folder}");
        }
        for agent in ["claude-code", "codex", "antigravity", "opencode"] {
            assert!(args_for(agent, &local).is_empty(), "{agent}");
            assert!(args_for(agent, ssh).is_empty(), "{agent}");
        }
        // Every level above Ask answers it, in each place and in subfolders.
        for level in ["edits", "full", "skip_all"] {
            for folder in folders {
                assert_eq!(set(folder, level).await["level"], level, "{folder}");
                assert!(answers(folder).await, "{level}: {folder}");
            }
            assert!(
                answers(&clone.join("src").to_string_lossy()).await,
                "{level}"
            );
            assert!(
                answers(&format!("{wsl}\\src")).await,
                "{level}: WSL subfolder"
            );
        }
        assert!(!answers("ssh://dev@other/home/dev/noyce/repos/github.com/acme/widgets").await);
        assert!(
            !answers(&dir.path().to_string_lossy()).await,
            "not the parent"
        );
        // An SSH chat in a worktree Noyce cut reads the repository it was cut from.
        let tree = "/home/dev/.noyce/worktrees/checkouts/ssh-1/widgets";
        {
            let guard = db.lock().await;
            let session = json!([{
                "session_id": "ssh-1", "target_id": "t", "agent": "codex", "folder": tree,
                "tmux": null, "title": "Codex on box", "started_at": "", "attached_at": "",
                "state": "connected", "note": null, "attempts": 0,
                "worktree": {"path": tree, "branch": "noyce/ssh-1", "base_commit": "abc",
                    "repo": "/home/dev/noyce/repos/github.com/acme/widgets"}
            }]);
            guard
                .conn_execute_pref("ssh_sessions", &session.to_string())
                .expect("sessions");
        }
        assert!(answers(&format!("ssh://dev@box{tree}")).await);
        let other = host("ssh-2", &format!("ssh://dev@box{tree}"));
        assert!(
            !answers_folder_question(&db, &other).await,
            "another chat's worktree"
        );
        // A new start reads the saved levels.
        init(&*db.lock().await);
        assert!(answers(ssh).await);
        // Back to Ask: asked again.
        set(ssh, "ask").await;
        assert!(!answers(ssh).await);
        cache().write().unwrap().clear();
    }

    #[tokio::test]
    async fn agents_noyce_starts_on_its_own_never_skip_all_and_a_restart_by_hand_does() {
        if !crate::isolated_home(
            "project_trust::tests::agents_noyce_starts_on_its_own_never_skip_all_and_a_restart_by_hand_does",
        ) {
            return;
        }
        let _turn = SHARED.lock().await;
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
        let dir = tempfile::tempdir().expect("dir");
        let folder = dir.path().to_string_lossy().into_owned();
        let skip = remote_command(
            &db,
            &json!({"type": "set_project_trust", "folder": folder, "level": "skip_all"}),
        )
        .await;
        assert_eq!(skip["level"], "skip_all");
        std::fs::create_dir_all(noyce_pty::sessions_dir()).expect("sessions");
        let switch = crate::PreparedSwitch {
            agent: "claude-code",
            repo: folder.clone(),
            model: "@default".into(),
            native: None,
            resume_native: None,
            env_overrides: Vec::new(),
            conversation: "chat".into(),
            after_turn: false,
        };
        // An automatic switch starts its agent at Trust fully, never with a skip flag, and notes
        // that; a switch the person starts adds nothing, so its launch takes Skip all.
        assert_eq!(
            unwatched(async { switch.launch_env("switched") }).await,
            [(noyce_pty::PROJECT_TRUST_ENV.to_owned(), "full".to_owned())]
        );
        assert_eq!(launched_level("switched"), Some(Level::Full));
        assert!(switch.launch_env("by-hand").is_empty());
        assert_eq!(launched_level("by-hand"), None);
        // Project trust lists the agent Noyce started at Trust fully, for a restart by hand.
        let switched = noyce_pty::SessionRecord {
            session_id: "switched".into(),
            agent: "claude-code".into(),
            repo_path: folder.clone(),
            model: None,
            host_pid: std::process::id(),
            child_pid: std::process::id(),
            port: 1,
            token: "fixture".into(),
            started_at: chrono::Utc::now().to_rfc3339(),
            native_id: None,
            first_input_at: None,
        };
        noyce_pty::save_session_record(&switched).expect("host");
        // Held back, so a restart after a crash keeps it held back.
        assert!(held_back(&*db.lock().await, &switched));
        let running = || async {
            remote_command(&db, &json!({"type": "project_trust", "folder": folder})).await
                ["running"]
                .clone()
        };
        let listed = running().await;
        assert_eq!(listed[0]["host"], "switched", "{listed}");
        assert_eq!(listed[0]["launched"], "full", "{listed}");
        // That restart (`resume_conversation`) passes no unattended level, so its launch gets
        // the project's own level, Skip all, and the row goes away.
        assert_eq!(
            launch_level("switched", "claude-code", dir.path()).as_deref(),
            Some("skip_all")
        );
        assert_eq!(running().await, json!([]));
        assert!(!held_back(&*db.lock().await, &switched));
        // A bot run's agent keeps its run's access: not listed, and not restarted from here.
        let run = crate::automation_runs::enqueue(
            &*db.lock().await,
            crate::automation_runs::RunRequest {
                source: "bot".into(),
                source_id: "trust-bot".into(),
                event_key: "trust-bot-1".into(),
                name: "Fix it".into(),
                repo: folder.clone(),
                agent: "claude-code".into(),
                model: None,
                profile_id: None,
                host_id: None,
                machine_id: None,
                prompt: "Fix the test".into(),
                budget_usd: None,
                continues: None,
                channel_only: false,
                ..crate::automation_runs::RunRequest::default()
            },
            None,
        )
        .expect("run");
        let run_host = noyce_pty::SessionRecord {
            session_id: run.session_id.clone(),
            ..switched.clone()
        };
        noyce_pty::save_session_record(&run_host).expect("run host");
        note_unattended(
            &run.session_id,
            "claude-code",
            &[(noyce_pty::UNATTENDED_ENV.to_owned(), "edits".to_owned())],
        );
        assert_eq!(running().await, json!([]));
        assert!(!held_back(&*db.lock().await, &run_host));
        // A chat the person started at Trust edits before the project was raised is listed for a
        // restart, but nobody was left unwatched, so it gets no held-back notice.
        let by_person = noyce_pty::SessionRecord {
            session_id: "by-person".into(),
            ..switched.clone()
        };
        noyce_pty::save_session_record(&by_person).expect("person's host");
        std::fs::write(launch_record("by-person"), Level::Edits.as_str()).expect("note");
        let listed = running().await;
        assert_eq!(listed[0]["host"], "by-person", "{listed}");
        assert_eq!(listed[0]["launched"], "edits", "{listed}");
        assert!(!held_back(&*db.lock().await, &by_person));
        let refused = remote_command(
            &db,
            &json!({"type": "restart_agent", "session_id": run.session_id}),
        )
        .await;
        assert!(
            refused["message"]
                .as_str()
                .is_some_and(|message| message.contains("scheduled task or bot run")),
            "{refused}"
        );
        cache().write().unwrap().clear();
    }
}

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
//! At any trusted level, the agent's "do you trust this folder" screen is answered for you.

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
    if let Some(rest) = p.strip_prefix("//?/UNC/") {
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
        .and_then(|text| Level::parse(text.trim()))
}

/// `noyce_pty`'s lookup at every launch: remembers what the host started with, and returns the
/// level to pass on (`None` at Ask). A run nobody watches keeps its `unattended` access; it is
/// noted only when that is below the project's level, so Project trust offers a restart.
fn launch_level(host: &str, agent: &str, repo: &Path, unattended: Option<&str>) -> Option<String> {
    if !has_permission_flags(agent) {
        return None;
    }
    let level = level_for(repo);
    let started = match unattended {
        None => level,
        // Antigravity runs commands unasked only with its skip flag, so it accepts edits.
        Some("commands") if !matches!(agent, "agy" | "antigravity") => Level::Full,
        Some("edits" | "commands") => Level::Edits,
        Some(_) => Level::Ask,
    };
    if (unattended.is_none() || started < level)
        && let Err(error) = std::fs::write(launch_record(host), started.as_str())
    {
        tracing::debug!(%error, "could not note the trust a host started with");
    }
    (unattended.is_none() && level.trusted()).then(|| level.as_str().to_owned())
}

/// The trust arguments for an agent started some other way (an SSH host's folder label).
pub(crate) fn args_for(agent: &str, folder: &str) -> Vec<String> {
    let agent = match agent {
        "claude-code" => "claude",
        other => other,
    };
    noyce_pty::project_trust_args(agent, level_for(Path::new(folder)).as_str())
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
const COMMAND_TOOLS: [&str; 3] = ["bash", "execute", "shell"];

/// Whether a request held for approval in `path` is already covered by the project's level:
/// the folder-trust screen at any trusted level, edits at `edits`, edits and commands at `full`.
/// Anything else (web, other tools, asking for more access) still asks.
pub(crate) fn covers(path: &Path, tool: &str) -> bool {
    let level = level_for(path);
    let tool = tool.to_ascii_lowercase();
    match level {
        Level::Ask => false,
        _ if tool == "trustfolder" => true,
        Level::Edits => EDIT_TOOLS.contains(&tool.as_str()),
        Level::Full => {
            EDIT_TOOLS.contains(&tool.as_str()) || COMMAND_TOOLS.contains(&tool.as_str())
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

/// Launch environment for `agent`, started by Noyce on its own in `path` (auto-resume, an
/// automatic switch, a restart after a crash): the project's own level, unless that level would
/// pass a skip flag (Skip all permissions, or Trust fully for Antigravity). Then it starts at what
/// an unattended run gets (invariant 7), and Project trust offers the person a restart.
pub(crate) fn unattended_launch_env(agent: &str, path: &Path) -> Vec<(String, String)> {
    let skips = match level_for(path) {
        Level::SkipAll => true,
        Level::Full => matches!(agent, "agy" | "antigravity"),
        _ => false,
    };
    match unattended_access(path) {
        Some(access) if skips => vec![(noyce_pty::UNATTENDED_ENV.to_owned(), access.to_owned())],
        _ => Vec::new(),
    }
}

/// Whether `host` was started at Skip all permissions.
pub(crate) fn started_skipping_all(host: &str) -> bool {
    launched_level(host) == Some(Level::SkipAll)
}

/// Whether `host` runs below its project's level, as an agent Noyce started on its own does
/// (see [`unattended_launch_env`]).
pub(crate) fn held_back(host: &noyce_pty::SessionRecord) -> bool {
    launched_level(&host.session_id)
        .is_some_and(|started| started < level_for(Path::new(&host.repo_path)))
}

/// Whether the agent's "do you trust this folder" screen may be answered for the person.
pub(crate) fn answers_folder_question(repo_path: &str) -> bool {
    level_for(Path::new(repo_path)).trusted()
}

fn failure(message: &str) -> Value {
    json!({"type": "error", "message": message})
}

/// Running agents in `folder`'s project that started with another level than `level`.
fn needing_restart(db: &Database, folder: &str, level: Level) -> Vec<Value> {
    let entry = [Entry {
        folder: folder.to_owned(),
        level,
    }];
    noyce_pty::list_active_sessions()
        .into_iter()
        .filter(|host| has_permission_flags(&host.agent))
        .filter(|host| find_in(&entry, Path::new(&host.repo_path)).is_some())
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
                .map(|root| {
                    let root = root.to_string_lossy().into_owned();
                    root.strip_prefix(r"\\?\")
                        .map(str::to_owned)
                        .unwrap_or(root)
                })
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
    })
}

fn folder_of(db: &Database, request: &Value) -> Result<String, Value> {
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
        return crate::workspace_files::resolve_session_workspace(db, id)
            .map(|path| path.to_string_lossy().into_owned())
            // A level belongs to a folder path, so a chat whose folder is missing on disk right
            // now still reads the level saved for the folder it recorded.
            .or_else(|_| recorded_folder(db, id).ok_or(()))
            .map_err(|()| {
                failure("Noyce could not find this chat's folder. Reopen the chat and try again.")
            });
    }
    Ok(String::new())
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
/// project's current level. Refused while it works or before Noyce knows its conversation.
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
            let guard = db.lock().await;
            let folder = match folder_of(&guard, request) {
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
            let guard = db.lock().await;
            match folder_of(&guard, request) {
                Ok(folder) => report(&guard, &folder),
                Err(reply) => reply,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tests that touch the shared saved levels take turns.
    static SHARED: Mutex<()> = Mutex::const_new(());

    fn entry(folder: &str, level: Level) -> Entry {
        Entry {
            folder: folder.to_owned(),
            level,
        }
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
            folder_of(&db, &request).expect("recorded folder"),
            "/gone/app"
        );
        let unknown = json!({"type": "project_trust", "session_id": "claude-code:none"});
        assert!(folder_of(&db, &unknown).is_err());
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
    fn approvals_and_the_folder_screen_follow_the_level() {
        let _turn = SHARED.blocking_lock();
        let entries = [
            entry("/p/ask", Level::Ask),
            entry("/p/edits", Level::Edits),
            entry("/p/full", Level::Full),
        ];
        *cache().write().unwrap() = entries.to_vec();
        let path = Path::new;
        assert!(!covers(path("/p/ask"), "Edit"));
        assert!(!covers(path("/p/ask"), "TrustFolder"));
        assert!(!answers_folder_question("/p/ask"));
        assert!(!covers(path("/elsewhere"), "TrustFolder"));
        assert!(covers(path("/p/edits/src"), "TrustFolder"));
        assert!(answers_folder_question("/p/edits"));
        assert!(covers(path("/p/edits"), "Write"));
        assert!(covers(path("/p/edits"), "edit"));
        assert!(!covers(path("/p/edits"), "Bash"));
        assert!(!covers(path("/p/edits"), "execute"));
        assert!(covers(path("/p/full"), "Bash"));
        assert!(covers(path("/p/full"), "execute"));
        assert!(!covers(path("/p/full"), "WebFetch"));
        assert!(!covers(path("/p/full"), "Permissions"));
        assert_eq!(
            args_for("claude-code", "/p/full"),
            noyce_pty::project_trust_args("claude", "full")
        );
        assert!(args_for("opencode", "/p/full").is_empty());
        assert_eq!(unattended_access(path("/p/full/x")), Some("commands"));
        assert_eq!(unattended_access(path("/p/edits")), Some("edits"));
        assert_eq!(unattended_access(path("/p/ask")), None);
        // Below Skip all, an agent Noyce starts on its own keeps the project's own level,
        // except Antigravity at Trust fully, whose level there is its skip flag.
        for folder in ["/p/ask", "/p/edits", "/p/full"] {
            assert!(
                unattended_launch_env("claude-code", path(folder)).is_empty(),
                "{folder}"
            );
        }
        assert!(unattended_launch_env("antigravity", path("/p/edits")).is_empty());
        assert_eq!(
            unattended_launch_env("antigravity", path("/p/full")),
            [(noyce_pty::UNATTENDED_ENV.to_owned(), "commands".to_owned())]
        );
        assert!(args_for("codex", "/p/ask").is_empty());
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
        assert_eq!(args_for("antigravity", &sub.to_string_lossy()), ["--yolo"]);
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
        let switch = |unattended| crate::PreparedSwitch {
            agent: "claude-code",
            repo: folder.clone(),
            model: "@default".into(),
            native: None,
            resume_native: None,
            env_overrides: Vec::new(),
            conversation: "chat".into(),
            after_turn: false,
            unattended,
        };
        let unattended = [(noyce_pty::UNATTENDED_ENV.to_owned(), "commands".to_owned())];
        // Auto-resume, an automatic switch and a crash restart of a held-back agent start at the
        // unattended level, never with a skip or bypass flag.
        assert_eq!(unattended_launch_env("codex", dir.path()), unattended);
        assert_eq!(unattended_launch_env("antigravity", dir.path()), unattended);
        assert_eq!(switch(true).launch_env(), unattended);
        for agent in ["claude", "codex", "antigravity"] {
            let args = noyce_pty::unattended_args(agent, "commands");
            assert!(!args.is_empty());
            assert!(
                args.iter()
                    .all(|arg| !arg.contains("dangerously") && arg != "--yolo"),
                "{args:?}"
            );
        }
        // The launch lookup passes nothing on for such a run, and notes what it started with:
        // Trust fully, or accepting edits for Antigravity.
        assert_eq!(
            launch_level("switched", "claude-code", dir.path(), Some("commands")),
            None
        );
        assert_eq!(launched_level("switched"), Some(Level::Full));
        assert_eq!(
            launch_level("to-agy", "antigravity", dir.path(), Some("commands")),
            None
        );
        assert_eq!(launched_level("to-agy"), Some(Level::Edits));
        // A switch the person starts adds nothing, so the launch takes the project's level.
        assert!(switch(false).launch_env().is_empty());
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
        assert!(held_back(&switched));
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
            launch_level("switched", "claude-code", dir.path(), None).as_deref(),
            Some("skip_all")
        );
        assert_eq!(running().await, json!([]));
        assert!(!held_back(&switched));
        // A scheduled Antigravity run in a Trust fully project accepts edits, is noted, and
        // shows for a restart by hand; a Claude Code one there runs at the project's level.
        let full = remote_command(
            &db,
            &json!({"type": "set_project_trust", "folder": folder, "level": "full"}),
        )
        .await;
        assert_eq!(full["level"], "full");
        assert_eq!(
            launch_level("scheduled-agy", "antigravity", dir.path(), Some("commands")),
            None
        );
        assert_eq!(launched_level("scheduled-agy"), Some(Level::Edits));
        assert_eq!(
            launch_level(
                "scheduled-claude",
                "claude-code",
                dir.path(),
                Some("commands")
            ),
            None
        );
        assert_eq!(launched_level("scheduled-claude"), None);
        cache().write().unwrap().clear();
    }
}

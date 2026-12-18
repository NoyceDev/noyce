//! Desktop Remote visibility toggle and per-chat Remote exposure scope (`PR 4A`).

use noyce_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};

const PREF_KEY: &str = "desktop_remote_settings_v1";

static SCREEN_LOCKED: AtomicBool = AtomicBool::new(false);

/// Terminals that are not chats, by id: a chat's workspace shell maps to that chat, and a
/// machine's shell (Settings > Machines) to `None`. Filled when a command that passed the
/// Remote check opens one, so a phone may then read and type in that terminal.
static TERMINAL_OWNERS: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<String, Option<String>>>,
> = std::sync::LazyLock::new(Default::default);

/// Notes who owns the terminal a `workspace_terminal` or `ssh_machine_terminal` reply opened.
pub(crate) fn remember_terminal(request: &Value, reply: &Value) {
    let Some(terminal) = reply.get("terminal_id").and_then(Value::as_str) else {
        return;
    };
    let owner = match reply.get("type").and_then(Value::as_str) {
        Some("workspace_terminal") => match request.get("session_id").and_then(Value::as_str) {
            Some(chat) if !chat.trim().is_empty() => Some(chat.trim().to_owned()),
            _ => return,
        },
        Some("ssh_machine_terminal") => None,
        _ => return,
    };
    if let Ok(mut owners) = TERMINAL_OWNERS.lock() {
        owners.insert(terminal.to_owned(), owner);
    }
}

/// The owner of a terminal that is not a chat: `Some(None)` for a machine's shell.
fn terminal_owner(id: &str) -> Option<Option<String>> {
    TERMINAL_OWNERS.lock().ok()?.get(id).cloned()
}

/// Persisted Desktop Remote access toggles.
///
/// Interactive desktops default to `enabled: false` (manual tray/topbar toggle or lock-screen
/// auto-enable), whereas headless BYOVM daemons default to `enabled: true`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct DesktopRemoteSettings {
    pub enabled: bool,
    #[serde(default = "default_auto_on_lock")]
    pub auto_on_lock: bool,
}

const fn default_auto_on_lock() -> bool {
    true
}

impl Default for DesktopRemoteSettings {
    fn default() -> Self {
        Self {
            enabled: crate::byovm::is_headless_mode(),
            auto_on_lock: true,
        }
    }
}

/// Loads Desktop Remote toggle settings, falling back cleanly when unset or malformed.
#[must_use]
pub(crate) fn load_settings(db: &Database) -> DesktopRemoteSettings {
    let Ok(Some(raw)) = db.conn_query_pref(PREF_KEY) else {
        return DesktopRemoteSettings::default();
    };
    serde_json::from_str::<DesktopRemoteSettings>(&raw).unwrap_or_default()
}

/// Persists Desktop Remote toggle settings.
pub(crate) fn save_settings(
    db: &Database,
    settings: &DesktopRemoteSettings,
) -> Result<(), noyce_store::Error> {
    let encoded = serde_json::to_string(settings).unwrap_or_else(|_| "{}".to_owned());
    db.conn_execute_pref(PREF_KEY, &encoded)
}

/// Records OS lock-screen state observed by the Electron main process.
pub(crate) fn set_screen_locked(locked: bool) -> bool {
    SCREEN_LOCKED.swap(locked, Ordering::SeqCst)
}

/// Returns whether the host OS screen is currently reported locked.
#[must_use]
pub(crate) fn is_screen_locked() -> bool {
    SCREEN_LOCKED.load(Ordering::Acquire)
}

/// Pure helper computing effective Remote state from persisted settings and lock state.
#[must_use]
pub(crate) const fn effective_enabled_for(settings: &DesktopRemoteSettings, locked: bool) -> bool {
    settings.enabled || (settings.auto_on_lock && locked)
}

/// Effective Remote availability: explicit user toggle, or automatic lock-screen activation.
#[must_use]
pub(crate) fn effective_enabled(db: &Database) -> bool {
    effective_enabled_for(&load_settings(db), is_screen_locked())
}

/// Whether `conversation_or_session_id` should be exposed to paired Remote/mobile clients.
///
/// Headless hosts expose all chats; interactive desktops expose only explicitly marked chats.
#[must_use]
pub(crate) fn chat_visible_to_remote(db: &Database, conversation_or_session_id: &str) -> bool {
    if crate::byovm::is_headless_mode() {
        return true;
    }
    db.is_conversation_remote_exposed(conversation_or_session_id)
        .unwrap_or(false)
}

/// Said to a phone that names a chat the computer has not shared.
pub(crate) const NOT_SHARED: &str = "This chat is not shared with Remote. To open it here, share it from Noyce on your computer: open the chat there and turn on Share with Remote.";
/// Said to a phone that tries to turn Remote access on or off.
pub(crate) const TOGGLE_FROM_REMOTE: &str = "Remote access can only be turned on or off on the computer. Use the Remote switch in Noyce there.";
/// Said to a phone that tries to share a chat.
pub(crate) const SHARE_FROM_REMOTE: &str = "Chats can only be shared from Noyce on the computer. Open the chat there and turn on Share with Remote.";

/// Said to a phone that tries to change sign-in sync on a computer someone sits at.
pub(crate) const SIGN_IN_SYNC_FROM_REMOTE: &str = "Sign-in sync on a computer is changed in Noyce on that computer. From a phone you can change it only on a VM or server that runs Noyce without a screen.";

/// Request fields that name a chat in Remote commands (`lead_id`: the chat that leads workers).
const CHAT_FIELDS: [&str; 5] = [
    "session_id",
    "with_session_id",
    "main_id",
    "conversation_id",
    "lead_id",
];

fn refusal(kind: &str, message: &str) -> Value {
    json!({"type": "error", "request_type": kind, "message": message})
}

/// Why a request from a paired phone or browser must not run, or `None` when it may.
///
/// Remote clients may change neither the computer's Remote switch nor which chats are shared, and
/// every command that names a chat (directly, or through a queued message, approval, image or
/// scheduled message that belongs to one) runs only for chats shared with Remote.
#[must_use]
pub(crate) fn remote_refusal(db: &Database, request: &Value) -> Option<Value> {
    let kind = request
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if kind == "remote_toggle_set" {
        return Some(refusal(kind, TOGGLE_FROM_REMOTE));
    }
    if kind == "set_chat_remote"
        && request
            .get("remote_exposed")
            .or_else(|| request.get("exposed"))
            .and_then(Value::as_bool)
            != Some(false)
    {
        return Some(refusal(kind, SHARE_FROM_REMOTE));
    }
    if crate::byovm::is_headless_mode() {
        return None;
    }
    // Writing agent sign-ins is a request the person makes at the computer; a VM has no screen.
    if kind == "credential_sync" && request.get("action").is_some() {
        return Some(refusal(kind, SIGN_IN_SYNC_FROM_REMOTE));
    }
    let mut named: Vec<String> = CHAT_FIELDS
        .iter()
        .filter_map(|field| request.get(*field).and_then(Value::as_str))
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
        .collect();
    let item = request
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty());
    // A terminal that is not a chat answers to its owner: a workspace shell to its chat, a
    // machine's shell to nobody (a paired client may manage machines anyway).
    if matches!(
        kind,
        "terminal_screen" | "terminal_input" | "terminal_subscribe" | "terminal_unsubscribe"
    ) && let Some(id) = request.get("session_id").and_then(Value::as_str)
        && let Some(owner) = terminal_owner(id.trim())
    {
        return owner
            .filter(|chat| !chat_visible_to_remote(db, chat))
            .map(|_| refusal(kind, NOT_SHARED));
    }
    match kind {
        "chat_image" => {
            if let Some(event) = request.get("event_id").and_then(Value::as_str)
                && let Ok(Some((session, _))) = db.chat_event_location(event)
            {
                named.push(session);
            }
        }
        "chat_queue_add" | "chat_queue_update" | "chat_queue_delete" => {
            if let Some(id) = item
                && let Ok(Some(session)) = db.queued_message_session(id)
            {
                named.push(session);
            }
        }
        "approval" => {
            if let Some(id) = item
                && let Some(pending) = crate::approvals::global()
                    .pending()
                    .into_iter()
                    .find(|approval| approval.id == id)
            {
                named.push(pending.session_id);
            }
        }
        "cancel_schedule" if named.is_empty() => {
            if let Some(id) = item
                && let Ok(Some(conversation)) = db.scheduled_message_conversation(id)
            {
                named.push(conversation);
            }
        }
        _ => {}
    }
    if named.iter().any(|id| !chat_visible_to_remote(db, id)) {
        return Some(refusal(kind, NOT_SHARED));
    }
    folder_refusal(db, kind, request).or_else(|| config_folder_refusal(db, kind, request))
}

/// Said to a phone that points an agent at a config folder no profile uses yet.
pub(crate) const NEW_CONFIG_FOLDER: &str = "A custom config folder for an agent can only be chosen in Noyce on your computer. Keep the folder this profile already uses, or change it there.";

/// Refuses a Remote profile save that points an agent at a config folder (where it reads its
/// settings and keeps its sign-in) that no saved profile uses. Saving a profile with the folders
/// it already has is fine.
fn config_folder_refusal(db: &Database, kind: &str, request: &Value) -> Option<Value> {
    let asked: Vec<&str> = match kind {
        "save_profile" => request
            .get("config_root")
            .and_then(Value::as_str)
            .into_iter()
            .collect(),
        "unified_profile_save" => request
            .get("agents")
            .and_then(Value::as_object)
            .into_iter()
            .flat_map(|agents| agents.values())
            .filter(|agent| agent.pointer("/account_mode/mode") == Some(&json!("custom_path")))
            .filter_map(|agent| agent.pointer("/account_mode/path").and_then(Value::as_str))
            .collect(),
        _ => return None,
    };
    if asked.is_empty() {
        return None;
    }
    let mut saved: Vec<String> = db
        .list_provider_profiles()
        .unwrap_or_default()
        .into_iter()
        .map(|profile| profile.config_root)
        .collect();
    for profile in db.list_profiles().unwrap_or_default() {
        for agent in profile.agents.into_values() {
            if let noyce_core::profiles::AccountMode::CustomPath { path } = agent.account_mode {
                saved.push(path);
            }
        }
    }
    let saved: Vec<String> = saved
        .iter()
        .map(|path| crate::project_trust::normalize(path))
        .collect();
    asked
        .iter()
        .any(|path| !saved.contains(&crate::project_trust::normalize(path)))
        .then(|| refusal(kind, NEW_CONFIG_FOLDER))
}

/// Said to a phone that names a folder Noyce does not know as a project.
pub(crate) const UNKNOWN_FOLDER: &str = "That folder is not one of your projects. From a phone, Noyce works only in project folders it already knows. Start a chat in that folder from Noyce on your computer first, then try again here.";

/// Request fields that name a folder on this computer (or a project on an SSH machine), by
/// command. Every other path a Remote command takes is relative to its chat's folder and
/// checked there, or is chosen by Noyce itself.
fn folder_fields(kind: &str) -> &'static [&'static str] {
    match kind {
        "workspaces" => &["path"],
        "launch"
        | "tasks"
        | "task_start_worktree"
        | "orchestration_create"
        | "unified_profile_resolve" => &["repo_path"],
        "pr_loop_status" | "pr_loop_check_log" | "pr_loop_draft" | "pr_loop_create_stacked" => {
            &["workspace"]
        }
        "project_trust" | "project_trust_get" | "set_project_trust" => &["folder", "repo"],
        "agent_commands" => &["folder"],
        "host_repo_map_set" => &["local_path"],
        "resolve_or_clone_repo" => &["workspace_root"],
        "bot_connector_save" | "automation_job_create" | "automation_job_update" => &["repo"],
        _ => &[],
    }
}

/// Refuses a Remote command that names a folder outside every known project (see [`folder_known`]).
fn folder_refusal(db: &Database, kind: &str, request: &Value) -> Option<Value> {
    // A scheduled task on an SSH machine names a folder there: it is checked as that machine's
    // folder, never as one on this computer.
    let machine = matches!(kind, "automation_job_create" | "automation_job_update")
        .then(|| request.get("machine_id").and_then(Value::as_str))
        .flatten()
        .map(str::trim)
        .filter(|id| !id.is_empty());
    let target = match machine {
        Some(id) => match crate::ssh::load_targets(db)
            .into_iter()
            .find(|t| t.id == id)
        {
            Some(target) => Some(target),
            // An unknown machine is refused when the task is saved.
            None => return None,
        },
        None => None,
    };
    let named: Vec<String> = folder_fields(kind)
        .iter()
        .filter_map(|field| request.get(*field).and_then(Value::as_str))
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .map(|path| match &target {
            Some(target) => crate::ssh_remote::workspace_label(target, path),
            None => path.to_owned(),
        })
        .collect();
    if named.is_empty() {
        return None;
    }
    let mut known = known_folders(db);
    // A chat's own folder, so a command about the chat may name it (the chat is shared: checked above).
    if let Some(chat) = request.get("session_id").and_then(Value::as_str)
        && let Ok(folder) = crate::workspace_files::resolve_session_workspace(db, chat.trim())
    {
        add_known(&mut known, &folder.to_string_lossy());
    }
    named
        .iter()
        .any(|path| !folder_known(&known, path))
        .then(|| refusal(kind, UNKNOWN_FOLDER))
}

fn add_known(known: &mut Vec<String>, folder: &str) {
    if folder.trim().is_empty() {
        return;
    }
    let spelled = crate::project_trust::normalize(folder);
    // A WSL or network share is not resolved for every request: that can wake a stopped
    // distribution or wait on the network. Its own spelling is matched (both WSL share names).
    let share = spelled.starts_with("//") || spelled.starts_with("wsl://");
    known.push(spelled);
    if share {
        return;
    }
    if let Ok(real) = std::path::Path::new(folder).canonicalize() {
        known.push(crate::project_trust::normalize(&real.to_string_lossy()));
    }
}

/// Every folder Noyce knows as a project, in [`crate::project_trust::normalize`] spelling (WSL
/// folders in either share name, `/mnt/c` as `c:/`), with its real path when it is a link: project
/// roots, folders chats ran or were started in, the folders bots and scheduled tasks work in (set
/// on the computer, or checked here when a phone set them), and SSH machines' folders and chat
/// folders as `ssh://` labels.
pub(crate) fn known_folders(db: &Database) -> Vec<String> {
    let mut known = Vec::new();
    for folder in db.known_workspace_folders().unwrap_or_default() {
        add_known(&mut known, &folder);
    }
    for profile in crate::bots::all_profile_ids(db) {
        let bots: Vec<Value> =
            crate::bots::load_json_for_profile(db, &profile, crate::bots::CONNECTORS_KEY)
                .unwrap_or_default();
        for bot in bots {
            add_known(&mut known, bot["repo"].as_str().unwrap_or(""));
        }
    }
    let targets = crate::ssh::load_targets(db);
    for job in crate::repo_triggers::load_jobs(db).unwrap_or_default() {
        // A scheduled task on an SSH machine knows that machine's folder, not this computer's.
        match &job.machine_id {
            None => add_known(&mut known, &job.repo),
            Some(id) => {
                if let Some(target) = targets.iter().find(|t| &t.id == id) {
                    known.push(crate::project_trust::normalize(
                        &crate::ssh_remote::workspace_label(target, &job.repo),
                    ));
                }
            }
        }
    }
    for target in &targets {
        known.push(crate::project_trust::normalize(
            &crate::ssh_remote::workspace_label(target, &target.cwd),
        ));
    }
    for session in crate::ssh_remote::load_sessions(db) {
        if let Some(target) = targets.iter().find(|t| t.id == session.target_id) {
            // A worktree chat's repository too: it is the project the chat is listed under and
            // the folder whose trust covers it.
            let repo = session.worktree.as_ref().map(|tree| tree.repo.as_str());
            for folder in std::iter::once(session.folder.as_str()).chain(repo) {
                known.push(crate::project_trust::normalize(
                    &crate::ssh_remote::workspace_label(target, folder),
                ));
            }
        }
    }
    known
}

/// A folder that holds everything (a drive or WSL root, `/`, the home folder): naming it is
/// fine when it is known, but it does not make every folder under it a project.
fn holds_everything(folder: &str) -> bool {
    folder == "/"
        || folder.ends_with(":/")
        || folder
            .strip_prefix("wsl://")
            .is_some_and(|rest| !rest.trim_end_matches('/').contains('/'))
        || folder
            == crate::project_trust::normalize(&noyce_platform::user_home_dir().to_string_lossy())
}

/// Whether `path` is a known folder (normalized, see [`known_folders`]) or inside one. A `..`
/// step is refused outright, and a folder on this computer must also be inside a known one by
/// its real path, so a link inside a project cannot lead out of it.
pub(crate) fn folder_known(known: &[String], path: &str) -> bool {
    if path.split(['/', '\\']).any(|step| step == "..") {
        return false;
    }
    let inside = |folder: &str| {
        known.iter().any(|root| {
            folder == root
                || (!holds_everything(root) && crate::project_trust::within(folder, root))
        })
    };
    if !inside(&crate::project_trust::normalize(path)) {
        return false;
    }
    std::path::Path::new(path)
        .canonicalize()
        .map_or(true, |real| {
            inside(&crate::project_trust::normalize(&real.to_string_lossy()))
        })
}

/// Drops entries about unshared chats from a list reply sent to a Remote client.
pub(crate) fn filter_remote_reply(db: &Database, reply: &mut Value) {
    if crate::byovm::is_headless_mode() {
        return;
    }
    let (list, field) = match reply.get("type").and_then(Value::as_str) {
        Some("approvals" | "activity_feed") => ("items", "session_id"),
        Some("running") => ("chats", "session_id"),
        Some("notices") => ("notices", "conversation_id"),
        _ => return,
    };
    if let Some(items) = reply.get_mut(list).and_then(Value::as_array_mut) {
        items.retain(|item| match item.get(field).and_then(Value::as_str) {
            Some(id) if !id.is_empty() => chat_visible_to_remote(db, id),
            // A notice about no chat in particular (a provider limit) says nothing about one.
            _ => field == "conversation_id",
        });
    }
}

/// Whether a reply of this kind may list several chats and goes through [`filter_remote_reply`].
#[must_use]
pub(crate) fn needs_remote_filter(kind: &str) -> bool {
    matches!(kind, "approvals" | "activity_feed" | "running" | "notices")
}

/// Serializes the full Remote toggle status payload shared across HTTP, WS, and Electron tray.
#[must_use]
pub(crate) fn status_json(db: &Database) -> Value {
    let settings = load_settings(db);
    let locked = is_screen_locked();
    let effective = settings.enabled || (settings.auto_on_lock && locked);
    json!({
        "type": "remote_toggle",
        "enabled": settings.enabled,
        "auto_on_lock": settings.auto_on_lock,
        "screen_locked": locked,
        "effective_enabled": effective,
        "headless": crate::byovm::is_headless_mode(),
        "host_name": noyce_platform::hostname(),
    })
}

/// Applies optional `enabled`, `auto_on_lock`, and `screen_locked` fields and returns updated JSON.
pub(crate) fn apply_update(db: &Database, payload: &Value) -> Result<Value, String> {
    let mut settings = load_settings(db);
    let mut dirty = false;
    if let Some(enabled) = payload.get("enabled").and_then(Value::as_bool) {
        settings.enabled = enabled;
        dirty = true;
    }
    if let Some(auto_on_lock) = payload.get("auto_on_lock").and_then(Value::as_bool) {
        settings.auto_on_lock = auto_on_lock;
        dirty = true;
    }
    if let Some(screen_locked) = payload.get("screen_locked").and_then(Value::as_bool) {
        set_screen_locked(screen_locked);
    }
    if dirty {
        save_settings(db, &settings).map_err(|e| format!("Could not save Remote setting: {e}"))?;
    }
    Ok(status_json(db))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_phone_may_use_the_terminals_it_opened_through_a_checked_command() {
        let db = Database::open_in_memory().expect("db");
        let input = |id: &str| json!({"type": "terminal_input", "session_id": id, "text": "ls\r"});
        // Unknown terminals are treated as chats: not shared, so refused.
        assert!(remote_refusal(&db, &input("machine-terminal-unit-1")).is_some());
        remember_terminal(
            &json!({"type": "ssh_machine_terminal", "target_id": "t1"}),
            &json!({"type": "ssh_machine_terminal", "terminal_id": "machine-terminal-unit-1"}),
        );
        assert!(remote_refusal(&db, &input("machine-terminal-unit-1")).is_none());
        // A workspace shell follows its chat, which is not shared here.
        remember_terminal(
            &json!({"type": "workspace_terminal", "session_id": "chat-unit-1"}),
            &json!({"type": "workspace_terminal", "terminal_id": "workspace-terminal-unit-1"}),
        );
        assert!(remote_refusal(&db, &input("workspace-terminal-unit-1")).is_some());
        // An error reply records nothing.
        remember_terminal(
            &json!({"type": "workspace_terminal", "session_id": "chat-unit-2"}),
            &json!({"type": "error", "terminal_id": "workspace-terminal-unit-2"}),
        );
        assert!(terminal_owner("workspace-terminal-unit-2").is_none());
    }

    #[test]
    fn a_phone_keeps_but_never_chooses_an_agent_config_folder() {
        let db = Database::open_in_memory().expect("db");
        let custom = |path: &str| {
            json!({"type": "unified_profile_save", "name": "Work", "agents": {
                "claude-code": {"account_mode": {"mode": "custom_path", "path": path}},
                "codex": {"account_mode": {"mode": "isolated"}},
            }})
        };
        let refused = |request: &Value| {
            remote_refusal(&db, request).is_some_and(|reply| reply["message"] == NEW_CONFIG_FOLDER)
        };
        assert!(refused(&custom("/tmp/elsewhere")));
        assert!(refused(
            &json!({"type": "save_profile", "label": "Work", "agent": "codex", "config_root": "/tmp/elsewhere"})
        ));
        assert!(!refused(
            &json!({"type": "unified_profile_save", "name": "Work", "agents": {"codex": {"account_mode": {"mode": "shared"}}}})
        ));
        db.save_provider_profile(noyce_core::ProviderProfile {
            id: "work".into(),
            label: "Work".into(),
            agent: "claude-code".into(),
            config_root: "/home/ada/.claude-work".into(),
        })
        .expect("saved on the computer");
        assert!(!refused(&custom("/home/ada/.claude-work")));
        assert!(!refused(
            &json!({"type": "save_profile", "label": "Work", "agent": "claude-code", "config_root": "/home/ada/.claude-work"})
        ));
        assert!(refused(&custom("/home/ada/.claude-other")));
    }

    #[test]
    fn workers_answer_to_their_lead_chat_sharing() {
        let db = Database::open_in_memory().expect("db");
        for kind in ["workers_list", "workers_start", "workers_auto_merge"] {
            let reply = remote_refusal(&db, &json!({"type": kind, "lead_id": "private-lead"}));
            assert_eq!(reply.expect("refused")["message"], NOT_SHARED, "{kind}");
        }
        db.set_conversation_remote_exposed("shared-lead", true)
            .expect("share");
        assert!(
            remote_refusal(
                &db,
                &json!({"type": "workers_list", "lead_id": "shared-lead"})
            )
            .is_none()
        );
    }

    #[test]
    fn settings_persist_and_lock_screen_temporarily_enables_remote() {
        let db = Database::open_in_memory().expect("db");
        let defaults = load_settings(&db);
        assert_eq!(defaults.enabled, crate::byovm::is_headless_mode());
        assert!(defaults.auto_on_lock);

        apply_update(&db, &json!({ "enabled": false, "auto_on_lock": true })).expect("save off");
        let loaded = load_settings(&db);
        assert!(!effective_enabled_for(&loaded, false));
        assert!(effective_enabled_for(&loaded, true));

        apply_update(&db, &json!({ "enabled": false, "auto_on_lock": false })).expect("save off2");
        let loaded = load_settings(&db);
        assert!(!effective_enabled_for(&loaded, true));

        apply_update(&db, &json!({ "enabled": true })).expect("save on");
        let loaded = load_settings(&db);
        assert!(effective_enabled_for(&loaded, false));
    }

    fn known(folders: &[&str]) -> Vec<String> {
        let mut out = Vec::new();
        for folder in folders {
            add_known(&mut out, folder);
        }
        out
    }

    #[test]
    fn a_folder_counts_only_inside_a_known_project() {
        let k = known(&["/work/app", "/srv/other/"]);
        assert!(folder_known(&k, "/work/app"));
        assert!(folder_known(&k, "/work/app/"));
        assert!(folder_known(&k, "/work/app/crates/core"));
        assert!(folder_known(&k, "/srv/other"));
        // A neighbour that only shares the prefix, and anything else, is not a project.
        assert!(!folder_known(&k, "/work/app2"));
        assert!(!folder_known(&k, "/work"));
        assert!(!folder_known(&k, "/etc"));
        // `..` is refused even when it would land back inside.
        assert!(!folder_known(&k, "/work/app/../../etc"));
        assert!(!folder_known(&k, "/work/app/../app"));
        assert!(!folder_known(&k, r"C:\Work\App\..\..\Windows"));
        // An empty known folder never makes every path known.
        assert!(!folder_known(&known(&["", "  "]), "/etc"));
    }

    #[test]
    fn windows_wsl_and_ssh_spellings_match_their_project() {
        let k = known(&[
            r"C:\Work\App",
            r"\\wsl$\Ubuntu\home\ada\api",
            "ssh://dev@vm.example:2222/srv/site",
        ]);
        assert!(folder_known(&k, "c:/work/app/src"));
        assert!(folder_known(&k, r"\\?\C:\Work\App"));
        assert!(folder_known(&k, "/mnt/c/Work/App/docs"));
        assert!(folder_known(&k, r"\\wsl.localhost\Ubuntu\home\ada\api\src"));
        assert!(!folder_known(&k, r"\\wsl.localhost\Debian\home\ada\api"));
        assert!(!folder_known(&k, r"C:\Work\Apps"));
        assert!(folder_known(&k, "ssh://dev@vm.example:2222/srv/site/app"));
        assert!(!folder_known(&k, "ssh://dev@vm.example/srv/site"));
        assert!(!folder_known(&k, "ssh://dev@vm.example:2222/srv"));
    }

    #[test]
    fn a_root_or_home_project_does_not_make_everything_under_it_known() {
        let home = noyce_platform::user_home_dir()
            .to_string_lossy()
            .into_owned();
        let k = known(&["/", "D:\\", r"\\wsl$\Ubuntu", &home]);
        assert!(folder_known(&k, "/"));
        assert!(folder_known(&k, &home));
        assert!(!folder_known(&k, "/etc"));
        assert!(!folder_known(&k, r"D:\secrets"));
        assert!(!folder_known(&k, r"\\wsl$\Ubuntu\etc"));
        assert!(!folder_known(
            &k,
            &std::path::Path::new(&home).join("other").to_string_lossy()
        ));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_inside_a_project_cannot_lead_out_of_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let project = dir.path().join("project");
        let outside = dir.path().join("outside");
        std::fs::create_dir_all(project.join("src")).expect("project");
        std::fs::create_dir_all(&outside).expect("outside");
        std::os::unix::fs::symlink(&outside, project.join("escape")).expect("link");
        let k = known(&[&project.to_string_lossy()]);
        assert!(folder_known(&k, &project.join("src").to_string_lossy()));
        assert!(!folder_known(&k, &project.join("escape").to_string_lossy()));
        // A project reached through a link still matches its real folder.
        let alias = dir.path().join("alias");
        std::os::unix::fs::symlink(&project, &alias).expect("alias");
        assert!(folder_known(
            &known(&[&alias.to_string_lossy()]),
            &project.to_string_lossy()
        ));
    }

    #[test]
    fn remote_commands_name_only_known_project_folders() {
        let dir = tempfile::tempdir().expect("tempdir");
        let project = dir.path().join("project");
        let chat_folder = dir.path().join("chat-only");
        std::fs::create_dir_all(&project).expect("project");
        std::fs::create_dir_all(&chat_folder).expect("chat folder");
        let project = project.to_string_lossy().into_owned();
        let db = Database::open_in_memory().expect("db");
        db.save_conversation_launch("known-chat", "codex", &project, None)
            .expect("launch");
        db.conn_execute_pref(
            "ssh_targets",
            r#"[{"id":"vm","host":"vm.example","user":"dev","cwd":"/srv/site"}]"#,
        )
        .expect("ssh target");
        let refused = |request: Value| {
            remote_refusal(&db, &request).is_some_and(|reply| reply["message"] == UNKNOWN_FOLDER)
        };
        let unknown = dir.path().join("elsewhere").to_string_lossy().into_owned();
        // Every command that names a folder, in every field it uses.
        for (kind, field) in [
            ("tasks", "repo_path"),
            ("task_start_worktree", "repo_path"),
            ("launch", "repo_path"),
            ("orchestration_create", "repo_path"),
            ("unified_profile_resolve", "repo_path"),
            ("workspaces", "path"),
            ("pr_loop_status", "workspace"),
            ("pr_loop_draft", "workspace"),
            ("set_project_trust", "folder"),
            ("project_trust_get", "repo"),
            ("agent_commands", "folder"),
            ("host_repo_map_set", "local_path"),
            ("resolve_or_clone_repo", "workspace_root"),
            ("bot_connector_save", "repo"),
            ("automation_job_create", "repo"),
            ("automation_job_update", "repo"),
        ] {
            assert!(
                refused(json!({"type": kind, field: unknown})),
                "{kind} {field}"
            );
            assert!(
                !refused(json!({"type": kind, field: project})),
                "{kind} {field}"
            );
        }
        assert!(refused(json!({"type": "tasks", "repo_path": "/"})));
        assert!(!refused(json!({"type": "tasks", "provider": "linear"})));
        // An SSH machine's folder is a project too.
        assert!(!refused(
            json!({"type": "set_project_trust", "folder": "ssh://dev@vm.example/srv/site"})
        ));
        // A chat's own folder may be named by a command about that chat once it is shared.
        let chat_path = chat_folder.to_string_lossy().into_owned();
        db.save_conversation_launch("shared-chat", "codex", &chat_path, None)
            .expect("chat launch");
        db.set_conversation_remote_exposed("shared-chat", true)
            .expect("share");
        assert!(!refused(
            json!({"type": "pr_loop_status", "session_id": "shared-chat", "workspace": chat_path})
        ));
        // Folders a bot or scheduled task already works in stay usable from the phone.
        let bot_folder = dir.path().join("bot-repo").to_string_lossy().into_owned();
        assert!(refused(
            json!({"type": "bot_connector_save", "repo": bot_folder})
        ));
        db.conn_execute_pref(
            crate::bots::CONNECTORS_KEY,
            &json!([{"id": "b1", "repo": bot_folder}]).to_string(),
        )
        .expect("bot");
        assert!(!refused(
            json!({"type": "bot_connector_save", "repo": bot_folder})
        ));
    }

    #[test]
    fn a_scheduled_task_on_an_ssh_machine_names_a_folder_there() {
        let db = Database::open_in_memory().expect("db");
        db.conn_execute_pref(
            "ssh_targets",
            r#"[{"id":"vm","host":"vm.example","user":"dev","cwd":"/srv/site"}]"#,
        )
        .expect("ssh target");
        let refused = |request: Value| {
            remote_refusal(&db, &request).is_some_and(|reply| reply["message"] == UNKNOWN_FOLDER)
        };
        for kind in ["automation_job_create", "automation_job_update"] {
            // The machine's project folder, and folders inside it, are known there.
            assert!(!refused(
                json!({"type": kind, "machine_id": "vm", "repo": "/srv/site/app"})
            ));
            assert!(refused(
                json!({"type": kind, "machine_id": "vm", "repo": "/etc"})
            ));
            // The same path on this computer is not a project.
            assert!(refused(json!({"type": kind, "repo": "/srv/site"})));
        }
        // A saved task on the machine does not make its folder known on this computer.
        let job = json!([{"id": "auto-1", "name": "Nightly", "repo": "/opt/tools",
            "trigger_kind": "interval", "interval_minutes": 60, "timezone_offset_minutes": 0,
            "prompt": "Run the tests.", "paused": false, "cancelled": false,
            "requires_approval": false, "next_run_at": "2026-12-18T00:00:00Z",
            "last_run_at": null, "last_run_key": null, "machine_id": "vm"}]);
        db.conn_execute_pref("automation_jobs", &job.to_string())
            .expect("job");
        assert_eq!(crate::repo_triggers::load_jobs(&db).expect("jobs").len(), 1);
        assert!(refused(
            json!({"type": "automation_job_create", "repo": "/opt/tools"})
        ));
        assert!(!refused(
            json!({"type": "automation_job_create", "machine_id": "vm", "repo": "/opt/tools"})
        ));
    }
}

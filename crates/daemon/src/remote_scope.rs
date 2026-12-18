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
    named
        .iter()
        .any(|id| !chat_visible_to_remote(db, id))
        .then(|| refusal(kind, NOT_SHARED))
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
    fn workers_answer_to_their_lead_chat_sharing() {
        let db = Database::open_in_memory().expect("db");
        for kind in ["workers_list", "workers_start", "workers_auto_merge"] {
            let reply = remote_refusal(&db, &json!({"type": kind, "lead_id": "private-lead"}));
            assert_eq!(reply.expect("refused")["message"], NOT_SHARED, "{kind}");
        }
        db.set_conversation_remote_exposed("shared-lead", true).expect("share");
        assert!(remote_refusal(&db, &json!({"type": "workers_list", "lead_id": "shared-lead"})).is_none());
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
}

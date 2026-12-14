//! Desktop Remote visibility toggle and per-chat Remote exposure scope (`PR 4A`).

use noyce_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};

const PREF_KEY: &str = "desktop_remote_settings_v1";

static SCREEN_LOCKED: AtomicBool = AtomicBool::new(false);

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

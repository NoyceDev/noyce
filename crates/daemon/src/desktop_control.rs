//! Window-scoped desktop and external browser QA control (IDE Step 20).
//!
//! Enforces explicit user authorization of a single non-sensitive test window for a short TTL,
//! validates target identity on every operation (rejecting stale focus, overlays, or replacement
//! windows), and exposes immediate revoke/emergency stop.
//!
//! No capture or input backend exists yet: `desktop_qa_action` checks the authorization and
//! then answers with a plain "not available" error, and the app shows no Desktop tab.

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::LazyLock;
use tokio::sync::Mutex;

const SESSION_TTL_MINUTES: i64 = 10;
/// What `desktop_qa_action` answers: this version cannot capture a window or send it input.
const WINDOW_CONTROL_UNAVAILABLE: &str = "Window capture and input are not available in this version. To show the agent a window, take a screenshot and attach it in the message box.";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct DesktopWindowInfo {
    pub window_id: String,
    pub title: String,
    pub process_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct DesktopQaSession {
    pub session_id: String,
    pub window_id: String,
    pub window_title: String,
    pub process_name: String,
    pub expires_at: DateTime<Utc>,
    pub active: bool,
    pub revoked: bool,
    pub emergency_stopped: bool,
}

static QA_SESSIONS: LazyLock<Mutex<HashMap<String, DesktopQaSession>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Rejects credential managers, OS auth prompts, and unrelated sensitive windows.
#[must_use]
pub(crate) fn is_sensitive_window(title: &str, process_name: &str) -> bool {
    let hay = format!(
        "{} {}",
        title.to_ascii_lowercase(),
        process_name.to_ascii_lowercase()
    );
    [
        "1password",
        "bitwarden",
        "keepass",
        "lastpass",
        "keychain",
        "credential",
        "password",
        "sudo",
        "uac",
        "consent.exe",
        "lockapp",
    ]
    .iter()
    .any(|kw| hay.contains(kw))
}

/// Reports OS-level desktop capture/input capability and Wayland constraints.
#[must_use]
pub(crate) fn platform_capability() -> Value {
    if cfg!(target_os = "linux") {
        let is_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some()
            || std::env::var("XDG_SESSION_TYPE").is_ok_and(|v| v.eq_ignore_ascii_case("wayland"));
        if is_wayland {
            return json!({
                "supported": false,
                "platform": "linux-wayland",
                "note": "Wayland blocks unrestricted window capture and synthetic input. Use X11 or the Electron embedded browser."
            });
        }
        return json!({
            "supported": true,
            "platform": "linux-x11",
            "note": "Scoped to chosen X11 test window."
        });
    }
    if cfg!(target_os = "macos") {
        return json!({
            "supported": true,
            "platform": "macos",
            "note": "Requires macOS Screen Recording and Accessibility permissions."
        });
    }
    json!({
        "supported": true,
        "platform": std::env::consts::OS,
        "note": "Scoped to chosen non-elevated test window."
    })
}

fn verify_target_identity(
    session: &DesktopQaSession,
    active_id: &str,
    active_title: &str,
    active_process: &str,
    now: DateTime<Utc>,
) -> Result<(), String> {
    if session.emergency_stopped {
        return Err("Desktop QA stopped by emergency stop.".to_owned());
    }
    if session.revoked || !session.active {
        return Err("Desktop QA session was revoked or stopped.".to_owned());
    }
    if now >= session.expires_at {
        return Err("Desktop QA authorization expired; re-authorize the test window.".to_owned());
    }
    if active_id != session.window_id {
        return Err("Stale focus: another window or overlay is active.".to_owned());
    }
    if active_process != session.process_name || active_title != session.window_title {
        return Err(
            "Window identity changed (replacement window detected); stopping QA.".to_owned(),
        );
    }
    Ok(())
}

/// Handles `desktop_qa_*` remote commands.
pub(crate) async fn remote_command(request: &Value) -> Value {
    let kind = request.get("type").and_then(Value::as_str).unwrap_or("");
    let session_id = request
        .get("session_id")
        .and_then(Value::as_str)
        .unwrap_or("default")
        .to_owned();
    let now = Utc::now();

    match kind {
        "desktop_qa_windows" => {
            let cap = platform_capability();
            let raw_windows = noyce_platform::list_candidate_windows();
            let windows: Vec<DesktopWindowInfo> = raw_windows
                .into_iter()
                .enumerate()
                .filter(|(_, (proc_name, title))| !is_sensitive_window(title, proc_name))
                .take(25)
                .map(|(i, (proc_name, title))| DesktopWindowInfo {
                    window_id: format!("win-{i}"),
                    title,
                    process_name: proc_name,
                })
                .collect();
            json!({
                "type": "desktop_qa_windows",
                "capability": cap,
                "windows": windows,
            })
        }
        "desktop_qa_authorize" => {
            let Some(window_id) = request
                .get("window_id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                return json!({"type":"error","message":"Choose a test window to authorize"});
            };
            let window_title = request
                .get("window_title")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let process_name = request
                .get("process_name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            if window_title.is_empty() || process_name.is_empty() {
                return json!({"type":"error","message":"Window title and process_name are required"});
            }
            if is_sensitive_window(window_title, process_name) {
                return json!({"type":"error","message":"Refusing sensitive or credential window"});
            }
            let session = DesktopQaSession {
                session_id: session_id.clone(),
                window_id: window_id.to_owned(),
                window_title: window_title.to_owned(),
                process_name: process_name.to_owned(),
                expires_at: now + Duration::minutes(SESSION_TTL_MINUTES),
                active: true,
                revoked: false,
                emergency_stopped: false,
            };
            QA_SESSIONS.lock().await.insert(session_id, session.clone());
            json!({"type":"desktop_qa_authorized","session":session})
        }
        "desktop_qa_action" => {
            if request.get("permission_granted").and_then(Value::as_bool) == Some(false) {
                return json!({"type":"error","message":"Missing OS capture or input permission. Grant Screen Recording/Accessibility in system settings."});
            }
            let mut guard = QA_SESSIONS.lock().await;
            let Some(session) = guard.get_mut(&session_id) else {
                return json!({"type":"error","message":"No authorized Desktop QA session"});
            };
            let active_id = request
                .get("active_window_id")
                .and_then(Value::as_str)
                .unwrap_or(&session.window_id);
            let active_title = request
                .get("active_window_title")
                .and_then(Value::as_str)
                .unwrap_or(&session.window_title);
            let active_proc = request
                .get("active_process")
                .and_then(Value::as_str)
                .unwrap_or(&session.process_name);
            if let Err(msg) =
                verify_target_identity(session, active_id, active_title, active_proc, now)
            {
                session.active = false;
                return json!({"type":"error","message":msg});
            }
            // Nothing captures the window or sends input yet. Say so instead of acknowledging
            // an action that did not happen.
            json!({"type":"error","message":WINDOW_CONTROL_UNAVAILABLE})
        }
        "desktop_qa_stop" => {
            let emergency = request.get("emergency").and_then(Value::as_bool) == Some(true);
            let mut guard = QA_SESSIONS.lock().await;
            if let Some(session) = guard.get_mut(&session_id) {
                session.active = false;
                session.revoked = true;
                session.emergency_stopped = emergency;
            }
            json!({
                "type": "desktop_qa_stopped",
                "session_id": session_id,
                "emergency": emergency,
            })
        }
        _ => json!({"type": "error", "message": "Unsupported desktop_qa command"}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_sensitive_windows_and_stale_or_replacement_focus() {
        assert!(is_sensitive_window("1Password - Vault", "1Password.exe"));
        assert!(is_sensitive_window("Administrator: UAC", "consent.exe"));
        assert!(!is_sensitive_window("My Test App", "test-app.exe"));

        let session = DesktopQaSession {
            session_id: "s1".into(),
            window_id: "win-1".into(),
            window_title: "My Test App".into(),
            process_name: "test-app.exe".into(),
            expires_at: Utc::now() + Duration::minutes(5),
            active: true,
            revoked: false,
            emergency_stopped: false,
        };
        assert!(
            verify_target_identity(&session, "win-1", "My Test App", "test-app.exe", Utc::now())
                .is_ok()
        );
        // Overlay / focus change
        assert!(
            verify_target_identity(&session, "win-2", "Other", "other.exe", Utc::now()).is_err()
        );
        // Replacement window at same ID
        assert!(
            verify_target_identity(&session, "win-1", "Terminal", "cmd.exe", Utc::now()).is_err()
        );
    }

    #[tokio::test]
    async fn stop_during_input_and_missing_permission_reject_cleanly() {
        let auth = remote_command(&json!({
            "type": "desktop_qa_authorize",
            "session_id": "qa-1",
            "window_id": "win-1",
            "window_title": "Sample App",
            "process_name": "sample.exe"
        }))
        .await;
        assert_eq!(auth["type"], "desktop_qa_authorized");

        let perm = remote_command(&json!({
            "type": "desktop_qa_action",
            "session_id": "qa-1",
            "action": "capture",
            "permission_granted": false
        }))
        .await;
        assert_eq!(perm["type"], "error");
        assert!(perm["message"].as_str().unwrap().contains("Missing OS"));

        let capture = remote_command(&json!({
            "type": "desktop_qa_action",
            "session_id": "qa-1",
            "action": "capture"
        }))
        .await;
        assert_eq!(capture["type"], "error");
        assert_eq!(capture["message"], WINDOW_CONTROL_UNAVAILABLE);

        let stopped = remote_command(&json!({
            "type": "desktop_qa_stop",
            "session_id": "qa-1",
            "emergency": true
        }))
        .await;
        assert_eq!(stopped["type"], "desktop_qa_stopped");

        let after = remote_command(&json!({
            "type": "desktop_qa_action",
            "session_id": "qa-1",
            "action": "click"
        }))
        .await;
        assert_eq!(after["type"], "error");
        assert!(
            after["message"]
                .as_str()
                .unwrap()
                .contains("emergency stop")
        );
    }
}

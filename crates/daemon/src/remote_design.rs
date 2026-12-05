//! Paired Remote Design Mode session management (IDE Step 16).
//!
//! Restricts preview sessions to user-approved local project URLs (`localhost` / `127.0.0.1`),
//! scales client coordinates to host Chromium viewport bounds, tracks host device + TTL,
//! and stops visibly on revoke, disconnect, or expiry.
//!
//! Frame streaming is not built yet: no frame is ever produced, so `remote_design_frame` answers
//! with a plain "not available" error and the phone and website show no Start session control.

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::LazyLock;
use tokio::sync::Mutex;

/// What `remote_design_frame` answers: this version streams no frames to other devices.
const STREAMING_UNAVAILABLE: &str = "Design Mode works in the desktop app. Streaming it to a phone or browser is not available in this version.";
const SESSION_TTL_MINUTES: i64 = 15;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Viewport {
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct RemoteDesignSession {
    pub session_id: String,
    pub host_device: String,
    pub approved_origin: String,
    pub current_url: String,
    pub viewport: Viewport,
    pub expires_at: DateTime<Utc>,
    pub revoked: bool,
    pub active: bool,
    /// Frames sent so far. Stays 0: no frames are produced in this version.
    pub frame_seq: u64,
}

static SESSIONS: LazyLock<Mutex<HashMap<String, RemoteDesignSession>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Only user-approved local project preview URLs (`http://localhost:...` or `http://127.0.0.1:...`)
/// are allowed in Remote Design Mode.
pub(crate) fn validate_approved_preview_url(raw: &str) -> Result<(String, String), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 2048 || trimmed.bytes().any(|b| b < 0x20) {
        return Err("Invalid preview URL".to_owned());
    }
    let rest = trimmed.strip_prefix("http://").ok_or_else(|| {
        "Remote Design Mode allows http://localhost or http://127.0.0.1 project previews only"
            .to_owned()
    })?;
    let host_port = rest.split('/').next().unwrap_or("");
    if host_port.contains('@') {
        return Err("Embedded credentials are not allowed in preview URLs".to_owned());
    }
    let host = host_port
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if host != "localhost" && host != "127.0.0.1" {
        return Err(format!(
            "Blocked navigation to '{host}': only user-approved localhost/127.0.0.1 previews are allowed"
        ));
    }
    let origin = format!("http://{host_port}");
    Ok((origin, trimmed.to_owned()))
}

/// Scales client viewport coordinates `(x, y)` into host Chromium viewport coordinates.
pub(crate) fn scale_coordinates(
    x: f64,
    y: f64,
    client: Viewport,
    host: Viewport,
) -> Result<(u32, u32), String> {
    if !x.is_finite() || !y.is_finite() || x < 0.0 || y < 0.0 {
        return Err("Coordinates must be non-negative finite numbers".to_owned());
    }
    if client.width == 0 || client.height == 0 || host.width == 0 || host.height == 0 {
        return Err("Viewport dimensions must be non-zero".to_owned());
    }
    let sx = ((x / f64::from(client.width)) * f64::from(host.width))
        .round()
        .clamp(0.0, f64::from(host.width.saturating_sub(1))) as u32;
    let sy = ((y / f64::from(client.height)) * f64::from(host.height))
        .round()
        .clamp(0.0, f64::from(host.height.saturating_sub(1))) as u32;
    Ok((sx, sy))
}

fn parse_viewport(val: Option<&Value>) -> Viewport {
    let w = val
        .and_then(|v| v.get("width"))
        .and_then(Value::as_u64)
        .unwrap_or(1280)
        .clamp(320, 2560) as u32;
    let h = val
        .and_then(|v| v.get("height"))
        .and_then(Value::as_u64)
        .unwrap_or(800)
        .clamp(240, 1600) as u32;
    Viewport {
        width: w,
        height: h,
    }
}

fn stop_reason(s: &RemoteDesignSession, now: DateTime<Utc>) -> Option<&'static str> {
    if s.revoked {
        Some("revoked")
    } else if now >= s.expires_at {
        Some("expired")
    } else if !s.active {
        Some("disconnected")
    } else {
        None
    }
}

/// Handles `remote_design_*` commands over the authenticated Remote/local channel.
pub(crate) async fn remote_command(request: &Value) -> Value {
    let kind = request.get("type").and_then(Value::as_str).unwrap_or("");
    let session_id = request
        .get("session_id")
        .and_then(Value::as_str)
        .unwrap_or("default")
        .to_owned();
    let now = Utc::now();

    match kind {
        "remote_design_start" => {
            let Some(raw_url) = request.get("url").and_then(Value::as_str) else {
                return json!({"type":"error","message":"Missing preview url"});
            };
            let (origin, url) = match validate_approved_preview_url(raw_url) {
                Ok(v) => v,
                Err(msg) => return json!({"type":"error","message":msg}),
            };
            let viewport = parse_viewport(request.get("viewport"));
            let session = RemoteDesignSession {
                session_id: session_id.clone(),
                host_device: noyce_platform::hostname(),
                approved_origin: origin,
                current_url: url,
                viewport,
                expires_at: now + Duration::minutes(SESSION_TTL_MINUTES),
                revoked: false,
                active: true,
                frame_seq: 0,
            };
            SESSIONS.lock().await.insert(session_id, session.clone());
            json!({"type":"remote_design_started","session":session})
        }
        "remote_design_status" => {
            let mut guard = SESSIONS.lock().await;
            let Some(s) = guard.get_mut(&session_id) else {
                return json!({"type":"remote_design_status","active":false});
            };
            if let Some(reason) = stop_reason(s, now) {
                s.active = false;
                return json!({"type":"remote_design_stopped","reason":reason,"session":s});
            }
            json!({"type":"remote_design_status","active":true,"session":s})
        }
        "remote_design_frame" => {
            let mut guard = SESSIONS.lock().await;
            let Some(s) = guard.get_mut(&session_id) else {
                return json!({"type":"error","message":"No active Remote Design session"});
            };
            if let Some(reason) = stop_reason(s, now) {
                s.active = false;
                return json!({"type":"remote_design_stopped","reason":reason,"session":s});
            }
            json!({"type":"error","message":STREAMING_UNAVAILABLE})
        }
        "remote_design_input" => {
            let mut guard = SESSIONS.lock().await;
            let Some(s) = guard.get_mut(&session_id) else {
                return json!({"type":"error","message":"No active Remote Design session"});
            };
            if let Some(reason) = stop_reason(s, now) {
                s.active = false;
                return json!({"type":"remote_design_stopped","reason":reason,"session":s});
            }
            let action = request
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or("click");
            if action == "navigate" {
                let Some(next_url) = request.get("url").and_then(Value::as_str) else {
                    return json!({"type":"error","message":"Missing navigation url"});
                };
                let (next_origin, normalized) = match validate_approved_preview_url(next_url) {
                    Ok(v) => v,
                    Err(msg) => return json!({"type":"error","message":msg}),
                };
                if next_origin != s.approved_origin {
                    return json!({"type":"error","message":format!("Blocked navigation outside approved origin {}", s.approved_origin)});
                }
                s.current_url = normalized;
                return json!({"type":"remote_design_input_ack","action":"navigate","session":s});
            }
            let x = request.get("x").and_then(Value::as_f64).unwrap_or(0.0);
            let y = request.get("y").and_then(Value::as_f64).unwrap_or(0.0);
            let client_vp = request
                .get("client_viewport")
                .map_or(s.viewport, |v| parse_viewport(Some(v)));
            match scale_coordinates(x, y, client_vp, s.viewport) {
                Ok((hx, hy)) => json!({
                    "type": "remote_design_input_ack",
                    "action": action,
                    "host_x": hx,
                    "host_y": hy,
                    "session": s,
                }),
                Err(msg) => json!({"type":"error","message":msg}),
            }
        }
        "remote_design_revoke" => {
            let mut guard = SESSIONS.lock().await;
            if let Some(s) = guard.get_mut(&session_id) {
                s.revoked = true;
                s.active = false;
                json!({"type":"remote_design_stopped","reason":"revoked","session":s})
            } else {
                json!({"type":"remote_design_stopped","reason":"revoked"})
            }
        }
        _ => json!({"type":"error","message":"Unsupported remote_design command"}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_approved_local_preview_and_scales_coordinates() {
        assert!(validate_approved_preview_url("http://localhost:3000/app").is_ok());
        assert!(validate_approved_preview_url("http://127.0.0.1:41738/").is_ok());
        assert!(validate_approved_preview_url("https://evil.com/phish").is_err());
        assert!(validate_approved_preview_url("file:///etc/passwd").is_err());

        let (hx, hy) = scale_coordinates(
            160.0,
            120.0,
            Viewport {
                width: 320,
                height: 240,
            },
            Viewport {
                width: 1280,
                height: 960,
            },
        )
        .unwrap();
        assert_eq!((hx, hy), (640, 480));
        assert!(
            scale_coordinates(
                -1.0,
                0.0,
                Viewport {
                    width: 320,
                    height: 240
                },
                Viewport {
                    width: 1280,
                    height: 960
                }
            )
            .is_err()
        );
    }

    #[tokio::test]
    async fn blocks_cross_origin_navigation_and_stops_on_revoke_or_expiry() {
        let start = remote_command(&json!({
            "type": "remote_design_start",
            "session_id": "rd-test-1",
            "url": "http://localhost:3000/"
        }))
        .await;
        assert_eq!(start["type"], "remote_design_started");
        assert_eq!(start["session"]["frame_seq"], 0);
        assert!(start["session"].get("last_latency_ms").is_none());

        let frame = remote_command(&json!({
            "type": "remote_design_frame",
            "session_id": "rd-test-1"
        }))
        .await;
        assert_eq!(frame["type"], "error");
        assert_eq!(frame["message"], STREAMING_UNAVAILABLE);

        let blocked = remote_command(&json!({
            "type": "remote_design_input",
            "session_id": "rd-test-1",
            "action": "navigate",
            "url": "http://localhost:4000/"
        }))
        .await;
        assert_eq!(blocked["type"], "error");
        assert!(
            blocked["message"]
                .as_str()
                .unwrap()
                .contains("Blocked navigation")
        );

        let revoked = remote_command(&json!({
            "type": "remote_design_revoke",
            "session_id": "rd-test-1"
        }))
        .await;
        assert_eq!(revoked["type"], "remote_design_stopped");
        assert_eq!(revoked["reason"], "revoked");

        let after_revoke = remote_command(&json!({
            "type": "remote_design_frame",
            "session_id": "rd-test-1"
        }))
        .await;
        assert_eq!(after_revoke["type"], "remote_design_stopped");
        assert_eq!(after_revoke["reason"], "revoked");

        // Expiry check
        let _ = remote_command(&json!({
            "type": "remote_design_start",
            "session_id": "rd-test-2",
            "url": "http://127.0.0.1:5173/"
        }))
        .await;
        {
            let mut guard = SESSIONS.lock().await;
            guard.get_mut("rd-test-2").unwrap().expires_at = Utc::now() - Duration::seconds(1);
        }
        let expired = remote_command(&json!({
            "type": "remote_design_frame",
            "session_id": "rd-test-2"
        }))
        .await;
        assert_eq!(expired["type"], "remote_design_stopped");
        assert_eq!(expired["reason"], "expired");
    }
}

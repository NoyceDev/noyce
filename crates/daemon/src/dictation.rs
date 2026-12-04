//! Optional local-only speech-to-text dictation (`32-dictation`).
//!
//! Enforces press-to-talk, local model selection, no remote audio transfers
//! (no Browser Speech API), editable composer insertion, and explicit
//! confirmation before terminal input.
//!
//! No local speech engine ships yet. `dictation_status` says so with
//! `engine_available: false`, the app hides its Dictate button, and
//! `dictation_transcribe` refuses instead of returning made-up text.

use noyce_core::redact::redact_chat_content;
use noyce_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::Mutex as AsyncMutex;

const CONFIG_KEY: &str = "dictation_config";
const AVAILABLE_MODELS: &[&str] = &["whisper-tiny-en", "whisper-base"];
/// Whether this build can turn recorded audio into text on this computer.
const ENGINE_AVAILABLE: bool = false;
const NO_ENGINE: &str = "Dictation is not available: this version of Noyce has no local speech engine, so it cannot turn your voice into text. Type your message instead.";

/// Persisted local dictation preferences.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct DictationConfig {
    pub enabled: bool,
    pub model: String,
    pub local_only: bool,
    pub permission_granted: bool,
    pub require_terminal_confirmation: bool,
}

impl Default for DictationConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            model: "whisper-tiny-en".to_string(),
            local_only: true,
            permission_granted: true,
            require_terminal_confirmation: true,
        }
    }
}

fn load_config(db: &Database) -> DictationConfig {
    db.conn_query_pref(CONFIG_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<DictationConfig>(&raw).ok())
        .unwrap_or_default()
}

fn save_config(db: &Database, cfg: &DictationConfig) -> Result<(), String> {
    let encoded = serde_json::to_string(cfg).map_err(|e| e.to_string())?;
    db.conn_execute_pref(CONFIG_KEY, &encoded)
        .map_err(|e| e.to_string())
}

fn err(request: &Value, msg: &str) -> Value {
    let mut out = json!({ "type": "error", "message": msg });
    if let Some(id) = request.get("id").and_then(Value::as_str) {
        out["id"] = json!(id);
    }
    out
}

fn ok(request: &Value, mut payload: Value) -> Value {
    if let Some(id) = request.get("id").and_then(Value::as_str) {
        payload["id"] = json!(id);
    }
    payload
}

/// Turns base64 recorded audio into text with the chosen local model. No engine ships yet,
/// so this always refuses: dictation never inserts text the user did not say.
fn transcribe_local(_model: &str, _audio: &str) -> Result<String, String> {
    Err(NO_ENGINE.to_owned())
}

pub(crate) async fn remote_command(db: &AsyncMutex<Database>, request: &Value) -> Value {
    let guard = db.lock().await;
    dispatch(&guard, request)
}

fn dispatch(db: &Database, request: &Value) -> Value {
    let req_type = request
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default();

    match req_type {
        "dictation_status" => {
            let cfg = load_config(db);
            ok(
                request,
                json!({
                    "type": "dictation_status",
                    "config": cfg,
                    "available_models": AVAILABLE_MODELS,
                    "engine_available": ENGINE_AVAILABLE,
                    "unavailable_reason": (!ENGINE_AVAILABLE).then_some(NO_ENGINE),
                    "remote_audio_blocked": true,
                }),
            )
        }
        "dictation_configure" => {
            if request
                .get("use_browser_speech_api")
                .and_then(Value::as_bool)
                .unwrap_or(false)
                || request
                    .get("remote_endpoint")
                    .and_then(Value::as_str)
                    .is_some_and(|s| !s.trim().is_empty())
            {
                return err(
                    request,
                    "remote audio transfers are disabled by privacy policy; local model required",
                );
            }
            let mut cfg = load_config(db);
            if let Some(enabled) = request.get("enabled").and_then(Value::as_bool) {
                cfg.enabled = enabled;
            }
            if let Some(model) = request.get("model").and_then(Value::as_str) {
                let trimmed = model.trim();
                if trimmed != "none" && !AVAILABLE_MODELS.contains(&trimmed) {
                    return err(request, "unsupported local speech model");
                }
                cfg.model = trimmed.to_string();
            }
            if let Some(perm) = request.get("permission_granted").and_then(Value::as_bool) {
                cfg.permission_granted = perm;
            }
            if let Some(confirm) = request
                .get("require_terminal_confirmation")
                .and_then(Value::as_bool)
            {
                cfg.require_terminal_confirmation = confirm;
            }
            cfg.local_only = true;
            if let Err(e) = save_config(db, &cfg) {
                return err(request, &e);
            }
            ok(
                request,
                json!({
                    "type": "dictation_configured",
                    "config": cfg,
                    "remote_audio_blocked": true,
                }),
            )
        }
        "dictation_transcribe" => {
            let cfg = load_config(db);
            let target = request
                .get("target")
                .and_then(Value::as_str)
                .unwrap_or("composer");
            if request
                .get("cancelled")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                return ok(
                    request,
                    json!({
                        "type": "dictation_cancelled",
                        "target": target,
                        "recording": false,
                    }),
                );
            }
            let perm = request
                .get("permission_granted")
                .and_then(Value::as_bool)
                .unwrap_or(cfg.permission_granted);
            if !perm {
                return err(request, "microphone permission denied");
            }
            if cfg.model.is_empty() || cfg.model == "none" {
                return err(request, "no local speech model selected");
            }
            let Some(audio) = request
                .get("audio")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
            else {
                return err(
                    request,
                    "No audio was recorded. Select Press to talk, speak, then select Stop & transcribe.",
                );
            };
            let raw = match transcribe_local(&cfg.model, audio) {
                Ok(text) => text,
                Err(message) => return err(request, &message),
            };
            if raw.trim().is_empty() {
                return err(
                    request,
                    "No speech was heard in the recording. Speak closer to the microphone and try again.",
                );
            }
            let transcript = redact_chat_content(raw.trim());
            let confirmed = request
                .get("confirmed")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if target == "terminal" && cfg.require_terminal_confirmation && !confirmed {
                return ok(
                    request,
                    json!({
                        "type": "dictation_confirm_terminal",
                        "target": "terminal",
                        "transcript": transcript,
                        "requires_confirmation": true,
                        "local_only": true,
                    }),
                );
            }
            ok(
                request,
                json!({
                    "type": "dictation_transcript",
                    "target": target,
                    "transcript": transcript,
                    "model": cfg.model,
                    "local_only": true,
                }),
            )
        }
        _ => err(request, "unknown dictation command"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_db() -> (Database, tempfile::TempDir) {
        let dir = tempfile::tempdir().expect("tempdir");
        let db = Database::open(&dir.path().join("test.db")).expect("db");
        (db, dir)
    }

    #[test]
    fn rejects_remote_audio_and_browser_speech_api() {
        let (db, _dir) = test_db();
        let res = dispatch(
            &db,
            &json!({ "type": "dictation_configure", "use_browser_speech_api": true }),
        );
        assert_eq!(res["type"], "error");
        let res2 = dispatch(
            &db,
            &json!({ "type": "dictation_configure", "remote_endpoint": "https://api.example.com/stt" }),
        );
        assert_eq!(res2["type"], "error");
    }

    #[test]
    fn handles_permission_denied_no_model_and_cancel() {
        let (db, _dir) = test_db();
        let denied = dispatch(
            &db,
            &json!({ "type": "dictation_transcribe", "permission_granted": false }),
        );
        assert_eq!(denied["type"], "error");
        assert_eq!(denied["message"], "microphone permission denied");

        let _ = dispatch(
            &db,
            &json!({ "type": "dictation_configure", "model": "none" }),
        );
        let no_model = dispatch(&db, &json!({ "type": "dictation_transcribe" }));
        assert_eq!(no_model["type"], "error");
        assert_eq!(no_model["message"], "no local speech model selected");

        let cancelled = dispatch(
            &db,
            &json!({ "type": "dictation_transcribe", "cancelled": true }),
        );
        assert_eq!(cancelled["type"], "dictation_cancelled");
        assert_eq!(cancelled["recording"], false);
    }

    #[test]
    fn reports_no_engine_and_never_returns_placeholder_text() {
        let (db, _dir) = test_db();
        let status = dispatch(&db, &json!({ "type": "dictation_status" }));
        assert_eq!(status["engine_available"], false);
        assert_eq!(status["unavailable_reason"], NO_ENGINE);

        let no_audio = dispatch(&db, &json!({ "type": "dictation_transcribe" }));
        assert_eq!(no_audio["type"], "error");
        assert!(no_audio.get("transcript").is_none());

        // Old clients sent a fixed sample line; it must never come back as a transcript.
        let sample = dispatch(
            &db,
            &json!({
                "type": "dictation_transcribe",
                "sample_text": "Run cargo test on the workspace",
                "audio": "AAAA",
            }),
        );
        assert_eq!(sample["type"], "error");
        assert_eq!(sample["message"], NO_ENGINE);
        assert!(sample.get("transcript").is_none());
    }
}

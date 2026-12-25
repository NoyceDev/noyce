//! Optional local-only speech-to-text dictation (`32-dictation`).
//!
//! Enforces press-to-talk, local model selection, no remote audio transfers
//! (no Browser Speech API), editable composer insertion, and explicit
//! confirmation before terminal input.
//!
//! No local speech engine ships with Noyce. `dictation_status` says so with
//! `engine_available: false`, the app hides its Dictate button, and
//! `dictation_transcribe` refuses instead of returning made-up text.
//!
//! What is said in an attached video or recording ([`transcript`]) is written down by whisper.cpp
//! when the person installed it with a model. Nothing is downloaded or sent anywhere. It is the
//! one place where speech becomes text; the Dictate button does not use it.

use crate::media::Why;
use noyce_core::media::{Cue, Info, Missing, cues};
use noyce_core::redact::redact_chat_content;
use noyce_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;
use std::time::Duration;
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

/// Longest recording that is listened to, in milliseconds.
const LISTENED: u64 = 60 * 60 * 1000;
/// Longest that takes.
const PATIENCE: Duration = Duration::from_secs(30 * 60);
/// Largest transcript that is read.
const MAX_TRANSCRIPT: u64 = 8 * 1024 * 1024;

/// Why there is no transcript.
pub(crate) enum Silent {
    /// A program or a model has to be installed.
    Missing(Missing),
    /// It did not work.
    Failed(String),
}

/// Writes down what is said in `file` with whisper.cpp on this computer. Returns the name of the
/// model, the words with their times, and what else there is to say about them.
pub(crate) async fn transcript(
    file: &Path,
    info: &Info,
    step: &(dyn Fn(&'static str, u8) + Send + Sync),
) -> Result<(String, Vec<Cue>, Option<String>), Silent> {
    use noyce_platform::media_tools as tools;
    let missing = |text: &str, commands| {
        Err(Silent::Missing(Missing {
            text: text.to_owned(),
            commands,
        }))
    };
    let failed = |why: &str| {
        Silent::Failed(format!(
            "There is sound, but Noyce could not write down what is said. {why}"
        ))
    };
    let (program, model) = (tools::whisper(), tools::whisper_model());
    let model = match model {
        Ok(model) => model,
        Err(named) => {
            return Err(failed(&format!(
                "NOYCE_WHISPER_MODEL names {}, and there is no such file. Correct it, or remove it to use a model from the usual folders.",
                named.display()
            )));
        }
    };
    let (program, model) = match (program, model) {
        (Some(program), Some(model)) => (program, model),
        (None, Some(_)) => {
            return missing(
                "There is sound, but no transcript: whisper.cpp (the program whisper-cli), which turns speech into text on this computer, is not installed. Install it with the command below, or attach subtitles (srt or vtt) with the same name.",
                vec![tools::whisper_install()],
            );
        }
        (Some(_), None) => {
            return missing(
                "There is sound, but no transcript: whisper.cpp is installed, but it has no speech model. The command below downloads one (about 150 MB) to where Noyce looks. NOYCE_WHISPER_MODEL can name a model somewhere else.",
                tools::model_install(),
            );
        }
        (None, None) => {
            let mut commands = vec![tools::whisper_install()];
            commands.extend(tools::model_install());
            return missing(
                "There is sound, but no transcript: whisper.cpp (the program whisper-cli), which turns speech into text on this computer, and its speech model are not installed. The commands below install the program and download a model (about 150 MB) to where Noyce looks. You can also attach subtitles (srt or vtt) with the same name.",
                commands,
            );
        }
    };
    let name = model.file_stem().unwrap_or_default().to_string_lossy();
    let name = name.trim_start_matches("ggml-").to_owned();
    step("Writing down what is said", 0);
    let work = tempfile::tempdir()
        .map_err(|_| failed("Check that this computer's disk has free space."))?;
    let sound = work.path().join("sound.wav");
    let said = |why: Why| failed(&why.to_string());
    crate::media::sound(file, LISTENED, &sound)
        .await
        .map_err(said)?;
    let out = work.path().join("words");
    let mut run = crate::media::command(&program);
    // A model for English alone cannot tell which language it is.
    let language = if name.contains(".en") { "en" } else { "auto" };
    let threads = std::thread::available_parallelism().map_or(2, |it| it.get().div_ceil(2).min(8));
    run.arg("-m").arg(&model).arg("-f").arg(&sound);
    run.args(["-l", language, "-t", &threads.to_string()]);
    run.args(["-ovtt", "-pp", "-of"]).arg(&out);
    let progress = |line: &str| {
        let percent = line.split_once("progress =").map(|(_, it)| it.trim());
        if let Some(percent) = percent.and_then(|it| it.trim_end_matches('%').parse().ok()) {
            step("Writing down what is said", percent);
        }
    };
    let done = crate::media::watch_errors(&mut run, PATIENCE, &progress).await;
    let done = done.map_err(|why| match why {
        Why::Slow => {
            failed("It took over 30 minutes, so Noyce stopped. A smaller speech model is quicker.")
        }
        _ => failed("whisper.cpp did not start. Install it again."),
    })?;
    let words = out.with_extension("vtt");
    let small = std::fs::metadata(&words).is_ok_and(|it| it.len() <= MAX_TRANSCRIPT);
    let text = std::fs::read(&words).ok().filter(|_| done && small);
    let text = text.ok_or_else(|| {
        failed(&format!(
            "whisper.cpp stopped with an error. The model {name} may be damaged or made for another version: download it again, or update whisper.cpp."
        ))
    })?;
    let mut cues = cues(&String::from_utf8_lossy(&text));
    // Sounds are written in brackets: [Music], (wind), [BLANK_AUDIO].
    cues.retain(|it| {
        let text = it.text.as_str();
        !(text.starts_with(['[', '(']) && text.ends_with([']', ')']))
    });
    let note = if cues.is_empty() {
        Some(format!(
            "The speech model ({name}) heard no words in the sound. It can miss quiet speech."
        ))
    } else {
        (info.duration > LISTENED)
            .then(|| "Only what is said in the first hour is written down.".to_owned())
    };
    Ok((name, cues, note))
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

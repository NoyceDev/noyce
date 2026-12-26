//! Setup screens of hosted agents (`SPEC §3.10`): reports when a launched agent waits on a
//! folder-trust question or another setup screen, and confirms folder trust for one explicit
//! click from the console or a paired phone.
//!
//! Nothing here answers an agent on Noyce's own initiative except the folder-trust question
//! in a project the person trusted (Project trust) or in Jake's own folder, and nothing but that question can be
//! answered from here: a login, key or update screen is only reported, so the person opens
//! the agent terminal for it.

use crate::api::{AppState, validate_auth};
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Json},
};
use noyce_pty::SetupBlocker;
use noyce_store::Database;
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::sync::Mutex;

fn agent_name(agent: &str) -> &'static str {
    noyce_core::capabilities::display_name(agent).unwrap_or("The agent")
}

/// The live host that owns a conversation, if Noyce launched one for it.
pub(crate) async fn host_of(
    db: &Arc<Mutex<Database>>,
    id: &str,
) -> Option<noyce_pty::SessionRecord> {
    let database = Arc::clone(db);
    let id = id.to_owned();
    tokio::task::spawn_blocking(move || {
        let guard = database.blocking_lock();
        let sessions = guard.list_active_sessions(usize::MAX).ok()?;
        let hosted = noyce_pty::list_active_sessions();
        crate::remote::conversation_host(&guard, &id, &sessions, &hosted)
            .ok()?
            .cloned()
    })
    .await
    .ok()
    .flatten()
}

/// Whether Noyce answers the folder-trust screen of the hosted agent `record`: only on the person's
/// own say-so, either the project's level is above Ask (Project trust) or they remembered the
/// project with "Trust this project" on an approval. The empty folder Jake's agent works in is
/// Noyce's own, not a project of theirs, and nobody sees its question. Never otherwise.
pub(crate) async fn answers_trust(
    db: &Arc<Mutex<Database>>,
    record: &noyce_pty::SessionRecord,
) -> bool {
    if std::path::Path::new(&record.repo_path) == crate::jake::folder()
        || crate::project_trust::answers_folder_question(db, record).await
    {
        return true;
    }
    // A remembered project is this computer's folder, by its real path (`approvals::project_path`).
    let Some(path) = std::path::Path::new(&record.repo_path)
        .canonicalize()
        .ok()
        .and_then(|path| path.to_str().map(str::to_owned))
    else {
        return false;
    };
    db.lock()
        .await
        .trusted_projects()
        .is_ok_and(|paths| paths.contains(&path))
}

/// The message the hosted agent suggests next, redacted; none once the person turned suggested
/// messages off, also for an agent that started before.
async fn suggestion(
    db: &Arc<Mutex<Database>>,
    record: &noyce_pty::SessionRecord,
) -> Option<String> {
    let text = noyce_pty::suggestion(record).await?;
    crate::reads::read(db, |db| db.get_feature_toggles())
        .await?
        .ok()?
        .suggested_messages_enabled
        .then(|| noyce_core::redact::redact_chat_content(&text))
}

/// What the conversation's hosted agent is waiting on: `blocker` is `trust_folder`, `setup`
/// or null. An unknown conversation or unreachable host reports null, never a question.
pub(crate) async fn status(db: &Arc<Mutex<Database>>, id: &str) -> Value {
    let Some(record) = host_of(db, id).await else {
        return json!({"type": "setup", "session_id": id, "blocker": null, "hosted": false});
    };
    let mut blocker = noyce_pty::setup_blocker(&record).await;
    if blocker == Some(SetupBlocker::TrustFolder)
        && answers_trust(db, &record).await
        && noyce_pty::confirm_trust(&record).await.unwrap_or(false)
    {
        blocker = None;
    }
    if blocker == Some(SetupBlocker::Setup) && answer_attachment_folder(&record).await {
        blocker = None;
    }
    let controls = noyce_pty::native_turn_controls(&record).await;
    let protocol = noyce_pty::is_protocol(&record).await;
    json!({
        "type": "setup",
        "session_id": id,
        "blocker": blocker,
        "agent": agent_name(&record.agent),
        "hosted": true,
        "native_terminal": protocol == Some(false),
        "folder": record.repo_path,
        "limit_message": noyce_pty::limit_message(&record).await,
        // The agent's own suggested next message, while it offers one. Never stored or logged.
        "suggestion": suggestion(db, &record).await,
        // A reachable host uses protocol or terminal evidence when it has either.
        "busy": noyce_pty::turn_busy(&record).await,
        "can_background": controls.as_ref().is_some_and(|c| c.can_background),
        "background_tasks": controls.as_ref().map(|c| &c.background_tasks),
        "native_queue": controls.as_ref().is_some_and(|c| c.native_queue),
        "send_now_mode": controls.as_ref().map_or("queue", |c| c.send_now_mode.as_str()),
        // How this agent's prompts reach a card, and why the rest stay in its terminal.
        "route": noyce_core::question::route_for(&record.agent, protocol == Some(true)),
        // The shared capability contract for this chat; the fields above add what only the
        // running agent can report.
        "capabilities": noyce_core::capabilities::capabilities(&record.agent, protocol == Some(true)),
        // Present only when the agent offers a plan mode: the composer shows its toggle then.
        "plan_mode": noyce_pty::plan_mode(&record).await.map(|on| json!({"on": on})),
    })
}

/// Runs a tool in the background only when the native terminal advertises the action.
pub(crate) async fn background(db: &Arc<Mutex<Database>>, id: &str) -> Value {
    let Some(record) = host_of(db, id).await else {
        return json!({"type":"error","message":"No hosted session"});
    };
    match noyce_pty::native_turn_action(&record, "background", "").await {
        Ok(()) => json!({"type":"background_ack","session_id":id}),
        Err(_) => json!({"type":"error","message":"Native backgrounding is unavailable"}),
    }
}

pub(crate) async fn background_handler(
    headers: HeaderMap,
    Path(id): Path<String>,
    State(state): State<AppState>,
) -> Result<Json<Value>, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    Ok(Json(background(&state.db, &id).await))
}

/// Whether `screen` shows Claude Code's "Adding a new directory" question for a folder inside
/// Noyce's own attachments folder `root` (Noyce passes it with `--add-dir`). Any other folder,
/// or any other screen, is never answered. The path may wrap across lines, so spaces and line
/// breaks are ignored on both sides; a WSL view (`/mnt/c/...`) matches its Windows folder.
pub(crate) fn attachment_folder_question(screen: &str, root: &std::path::Path) -> bool {
    const MARK: &str = "Adding a new directory:";
    let Some(at) = screen.rfind(MARK) else {
        return false;
    };
    let rest = &screen[at + MARK.len()..];
    let Some(end) = ["This session", "Is this a directory"]
        .iter()
        .filter_map(|word| rest.find(word))
        .min()
    else {
        return false;
    };
    if !rest.contains("Yes, add it") {
        return false;
    }
    let squeeze = |text: &str| {
        text.chars()
            .filter(|c| !c.is_whitespace())
            .collect::<String>()
    };
    let shown = crate::project_trust::normalize(&squeeze(&rest[..end]));
    let root = crate::project_trust::normalize(&squeeze(&root.to_string_lossy()));
    !shown.is_empty() && crate::project_trust::within(&shown, &root)
}

/// Has Codex go on without hooks it asks about in the chat Jake speaks through: nobody sees that
/// screen, and he would never answer. In any other chat the person decides.
pub(crate) async fn skip_hooks_for_jake(record: &noyce_pty::SessionRecord) -> bool {
    std::path::Path::new(&record.repo_path) == crate::jake::folder()
        && noyce_pty::skip_hooks(record).await.unwrap_or(false)
}

/// Answers "Yes, add it" when Claude Code asks about Noyce's own attachments folder: it is
/// Noyce's folder, not the person's project, so this applies whatever the project's trust.
/// Claude starts on "No"; the answer moves down once and confirms only when "Yes" is selected.
pub(crate) async fn answer_attachment_folder(record: &noyce_pty::SessionRecord) -> bool {
    if !matches!(record.agent.as_str(), "claude" | "claude-code") {
        return false;
    }
    let screen = || async {
        noyce_pty::terminal_output(record, Some(u64::MAX), None, None)
            .await
            .ok()
            .and_then(|out| out["screen"].as_str().map(str::to_owned))
            .unwrap_or_default()
    };
    let root = noyce_platform::attachments_root();
    if !attachment_folder_question(&screen().await, &root) {
        return false;
    }
    let yes_selected = |text: &str| {
        text.lines().any(|line| {
            let line = line.trim_start();
            line.contains("Yes, add it") && (line.starts_with('>') || line.starts_with('\u{276f}'))
        })
    };
    if !yes_selected(&screen().await) {
        if noyce_pty::send_input_with_id(record, b"\x1b[B", None)
            .await
            .is_err()
        {
            return false;
        }
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    }
    let now = screen().await;
    if !(attachment_folder_question(&now, &root) && yes_selected(&now)) {
        return false;
    }
    let answered = noyce_pty::send_input_with_id(record, b"\r", None)
        .await
        .is_ok();
    if answered {
        tracing::info!("answered Claude Code's question about Noyce's attachments folder");
    }
    answered
}

/// Confirms the folder-trust question the person was shown. `Ok(false)` when that question
/// is no longer on the agent's screen; `Err` when the host cannot be reached.
pub(crate) async fn trust_folder(db: &Arc<Mutex<Database>>, id: &str) -> Result<bool, ()> {
    let record = host_of(db, id).await.ok_or(())?;
    if noyce_pty::setup_blocker(&record).await != Some(SetupBlocker::TrustFolder) {
        return Ok(false);
    }
    let confirmed = noyce_pty::confirm_trust(&record).await.map_err(|_| ())?;
    if confirmed {
        tracing::info!(agent = %record.agent, "folder trust confirmed by the user");
    }
    Ok(confirmed)
}

/// `GET /api/v1/sessions/{id}/setup`.
pub(crate) async fn status_handler(
    headers: HeaderMap,
    Path(id): Path<String>,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    Ok(Json(status(&state.db, &id).await))
}

/// `POST /api/v1/sessions/{id}/trust-folder`: `409` when no trust question is showing.
pub(crate) async fn trust_handler(
    headers: HeaderMap,
    Path(id): Path<String>,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    match trust_folder(&state.db, &id).await {
        Ok(true) => Ok(Json(json!({"ok": true, "session_id": id}))),
        Ok(false) => Err(StatusCode::CONFLICT),
        Err(()) => Err(StatusCode::NOT_FOUND),
    }
}

/// Encrypted Remote requests `setup` (status) and `trust_folder` (confirm).
pub(crate) async fn remote_command(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let id = request
        .get("session_id")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if id.is_empty() || id.len() > 256 || id.chars().any(char::is_control) {
        return json!({"type": "error", "message": "Choose a conversation first."});
    }
    if request.get("type").and_then(Value::as_str) == Some("setup") {
        return status(db, id).await;
    }
    if request.get("type").and_then(Value::as_str) == Some("background") {
        return background(db, id).await;
    }
    if request.get("type").and_then(Value::as_str) == Some("plan_mode") {
        let on = request.get("on").and_then(Value::as_bool) == Some(true);
        let Some(record) = host_of(db, id).await else {
            return json!({"type": "error", "message": "This chat's agent is not running. Send a message to start it, then try again."});
        };
        if noyce_pty::plan_mode(&record).await.is_none() {
            return json!({"type": "error", "message": "This agent has no plan mode in Noyce."});
        }
        return match noyce_pty::send_prompt(&record, if on { "/plan on" } else { "/plan off" })
            .await
        {
            Ok(()) => json!({"type": "plan_mode_ack", "session_id": id, "on": on}),
            Err(_) => {
                json!({"type": "error", "message": "Could not reach the agent. Try again, or open its terminal."})
            }
        };
    }
    match trust_folder(db, id).await {
        Ok(true) => json!({"type": "trust_folder_ack", "session_id": id}),
        Ok(false) => json!({
            "type": "error",
            "message": "The agent is no longer asking to trust this folder.",
        }),
        Err(()) => json!({
            "type": "error",
            "message": "Could not reach the agent. Open its terminal on your laptop.",
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_noyces_attachments_folder_is_recognised_in_claudes_add_dir_question() {
        let screen = |path: &str| {
            format!(
                " Adding a new directory:\n\n {path}\n\n This session hasn't worked here before. Is this a directory you created or one you trust?\n\n > No, start without it\n   Yes, add it\n"
            )
        };
        let root = std::path::Path::new(r"C:\Users\Me\.noyce\attachments");
        assert!(attachment_folder_question(
            &screen(r"C:\Users\Me\.noyce\attachments\chat-1"),
            root
        ));
        // Wrapped across lines at a narrow width, and the WSL view of the same folder.
        assert!(attachment_folder_question(
            &screen("C:\\Users\\Me\\.noyce\\attach\n ments\\chat-1"),
            root
        ));
        assert!(attachment_folder_question(
            &screen("/mnt/c/Users/Me/.noyce/attachments/chat-1"),
            root
        ));
        // Any other folder, a neighbour with the same start, or another screen: never.
        assert!(!attachment_folder_question(
            &screen(r"C:\Users\Me\code\app"),
            root
        ));
        assert!(!attachment_folder_question(
            &screen(r"C:\Users\Me\.noyce\attachments-evil\x"),
            root
        ));
        assert!(!attachment_folder_question(
            &screen(r"C:\Users\Me\.noyce"),
            root
        ));
        assert!(!attachment_folder_question(
            " Accessing workspace:\n C:\\Users\\Me\\.noyce\\attachments\n Yes, I trust this folder",
            root
        ));
        assert!(!attachment_folder_question(
            &screen(r"C:\Users\Me\.noyce\attachments\x").replace("Yes, add it", "Yes"),
            root
        ));
    }

    /// The host's suggestion reaches the chat redacted, and not at all once it is turned off.
    #[tokio::test]
    async fn a_suggested_message_is_redacted_and_follows_the_switch() {
        let secret = format!("ghp_{}", "a1B2".repeat(9));
        let health = json!({"suggestion": format!("Push it with {secret}")});
        let app = axum::Router::new().route(
            "/health",
            axum::routing::get(move || std::future::ready(Json(health.clone()))),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let record: noyce_pty::SessionRecord = serde_json::from_value(json!({
            "session_id": "chat-1", "agent": "claude", "repo_path": "/work", "model": null,
            "host_pid": 1, "child_pid": 1, "token": "h0st", "started_at": "x",
            "port": listener.local_addr().expect("addr").port(),
        }))
        .expect("record");
        tokio::spawn(async move { axum::serve(listener, app).await });
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("database")));
        let text = suggestion(&db, &record).await.expect("suggestion");
        assert!(text.starts_with("Push it with ") && !text.contains(&secret));
        let off = noyce_core::FeatureToggles {
            suggested_messages_enabled: false,
            ..noyce_core::FeatureToggles::default()
        };
        db.lock().await.set_feature_toggles(&off).expect("save");
        assert_eq!(suggestion(&db, &record).await, None);
    }

    #[tokio::test]
    async fn only_jakes_own_chat_goes_on_without_hooks_codex_asks_about() {
        let app = axum::Router::new().route(
            "/skip-hooks",
            axum::routing::post(|| async { axum::http::StatusCode::OK }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let mut record: noyce_pty::SessionRecord = serde_json::from_value(json!({
            "session_id": "jake-1", "agent": "codex", "repo_path": crate::jake::folder(),
            "model": null, "host_pid": 1, "child_pid": 1, "token": "h0st", "started_at": "x",
            "port": listener.local_addr().expect("addr").port(),
        }))
        .expect("record");
        tokio::spawn(async move { axum::serve(listener, app).await });
        assert!(skip_hooks_for_jake(&record).await);
        record.repo_path = "/work".into();
        assert!(!skip_hooks_for_jake(&record).await, "the person decides");
    }

    #[tokio::test]
    async fn an_unknown_conversation_reports_no_blocker_and_cannot_be_trusted() {
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("database")));
        let status = status(&db, "codex:missing").await;
        assert_eq!(status["blocker"], Value::Null);
        assert_eq!(trust_folder(&db, "codex:missing").await, Err(()));
        let reply = remote_command(&db, &json!({"type": "trust_folder", "session_id": ""})).await;
        assert_eq!(reply["type"], "error");
    }
}

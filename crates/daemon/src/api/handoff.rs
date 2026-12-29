//! Model switch, continue and legacy resume handlers.

use super::*;
use crate::handoff_brief::Handoff;
use noyce_core::ledger::{Brief, LedgerView, Message};

/// Request payload to switch a session to a target model with zero-token handoff.
#[derive(Debug, Deserialize)]
pub struct SwitchSessionRequest {
    /// Target model to switch to.
    pub target_model: String,
    /// Optional agent surface identifier.
    pub agent: Option<String>,
    /// What the person prepared for the next agent.
    #[serde(flatten)]
    pub pending: noyce_store::PendingHandoff,
}

pub(super) async fn switch_session_handler(
    headers: HeaderMap,
    Path(id): Path<String>,
    State(state): State<AppState>,
    Json(payload): Json<SwitchSessionRequest>,
) -> Result<axum::response::Response, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let _control = crate::CONVERSATION_CONTROL
        .for_conversation(&state.db, &id)
        .await;
    let prepared = crate::prepare_model_change(
        &state.db,
        &id,
        &payload.target_model,
        payload.agent.as_deref(),
    )
    .await;
    let prepared = match prepared {
        Ok(value) => value,
        Err(error) => return Ok(handoff_error_response(error)),
    };
    let after_turn = prepared.after_turn;
    let record = match crate::execute_switch(prepared).await {
        Ok(value) => value,
        Err(error) => return Ok(handoff_error_response(error)),
    };
    crate::remote::persist_model_change(&state.db, &id, &record)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if !payload.pending.is_empty() {
        state
            .db
            .lock()
            .await
            .save_pending_handoff(&id, &payload.pending)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    }
    Ok(Json(json!({
        "ok": true,
        "source_session_id": id,
        "session_id": id,
        "agent": record.agent,
        "model": record.model,
        "after_turn": after_turn
    }))
    .into_response())
}

/// Request payload for `POST /api/v1/sessions/{id}/handoff/prepare`.
#[derive(Debug, Deserialize)]
pub struct PrepareHandoffSummaryRequest {
    /// Target model to switch to.
    pub target_model: String,
    /// Optional target agent identifier.
    pub agent: Option<String>,
}

/// Timeout for asking the outgoing agent to write an AI handoff summary.
// Antigravity's print mode gets 40 seconds; leave time for it to exit with its answer.
const AI_SUMMARY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(45);
/// The same when the agent answers from a copy of the chat, which it reads again first.
const IN_CHAT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(90);

fn outgoing_agent_for_session(
    db: &noyce_store::Database,
    id: &str,
    native_id: &str,
    current: Option<&noyce_pty::SessionRecord>,
) -> Option<String> {
    if let Some(record) = current {
        return Some(record.agent.clone());
    }
    if let Ok(Some(target)) = db.get_session_focus_target(native_id) {
        return Some(target.agent);
    }
    db.conversation_launch(id)
        .ok()
        .flatten()
        .map(|launch| launch.agent)
}

/// The chat behind `id` for its own agent to answer from a copy, when both are on this computer.
fn chat_copy(
    db: &noyce_store::Database,
    id: &str,
    native: &str,
    outgoing: &str,
) -> Option<crate::commit_writer::ChatCopy> {
    let writer = crate::commit_writer::Writer::for_agent(outgoing)?;
    let (agent, native) = native.split_once(':')?;
    if noyce_core::canonical_agent(agent) != noyce_core::canonical_agent(outgoing) {
        return None;
    }
    let folder = std::path::PathBuf::from(db.conversation_launch(id).ok().flatten()?.repo);
    let chat = crate::commit_writer::ChatCopy {
        native: native.to_owned(),
        folder,
    };
    (chat.folder.is_dir()
        && !noyce_platform::wsl::is_wsl_path(&chat.folder)
        && writer.copy_args(std::path::Path::new(""), &chat).is_some())
    .then_some(chat)
}

async fn outgoing_ai_availability(
    db: &tokio::sync::Mutex<noyce_store::Database>,
    outgoing_agent: &str,
) -> (String, Option<crate::commit_writer::Writer>, Option<String>) {
    let agent_name = {
        let guard = db.lock().await;
        crate::commit_writer::agent_name(&guard, outgoing_agent)
    };
    let Some(writer) = crate::commit_writer::Writer::for_agent(outgoing_agent) else {
        let reason = if outgoing_agent.is_empty() {
            "Noyce does not know which agent this chat uses.".to_owned()
        } else {
            format!("{agent_name} has no one-shot summary mode.")
        };
        return (agent_name, None, Some(reason));
    };
    let unavailable = crate::commit_writer::unavailable(db, writer)
        .await
        .map(|reason| format!("{reason}."));
    (agent_name, Some(writer), unavailable)
}

pub(crate) async fn prepare_handoff_summary(
    db: &tokio::sync::Mutex<noyce_store::Database>,
    id: &str,
    target_model: &str,
    requested_agent: Option<&str>,
) -> Result<Value, crate::HandoffError> {
    let target_model = crate::model_change_id(db, id, target_model, requested_agent).await?;
    let target_model = target_model.as_str();
    let target_agent = crate::agent_for_model(target_model, requested_agent)
        .ok_or(crate::HandoffError::UnsupportedTarget)?;

    let (mode, handoff, outgoing_agent, in_chat) = {
        let guard = db.lock().await;
        let sessions = guard.list_active_sessions(usize::MAX)?;
        let hosted = noyce_pty::list_active_sessions();
        let current = crate::remote::conversation_host(&guard, id, &sessions, &hosted)?;
        if current.is_none() && guard.conversation_launch(id)?.is_none() {
            return Err(if guard.get_session_focus_target(id)?.is_some() {
                crate::HandoffError::ImportedSession
            } else {
                crate::HandoffError::MissingSession
            });
        }
        let native = crate::remote::active_conversation_id(&guard, id, &sessions, &hosted)?;
        let is_same_agent = matches!(target_agent, "codex" | "claude-code" | "antigravity")
            && target_model != "@default"
            && current
                .map(|r| r.agent.as_str())
                .or_else(|| {
                    guard
                        .get_session_focus_target(&native)
                        .ok()
                        .flatten()
                        .map(|t| t.agent)
                        .as_deref()
                        .map(|_| "")
                })
                .is_some()
            && outgoing_agent_for_session(&guard, id, &native, current)
                .as_deref()
                .and_then(|a| crate::agent_for_model("@default", Some(a)))
                == Some(target_agent);
        let mode = guard.get_handoff_summary_mode().unwrap_or_default();
        if is_same_agent {
            return Ok(json!({
                "needs_question": false,
                "trimmed": false,
                "mode": mode.as_str(),
                "outgoing_agent": outgoing_agent_for_session(&guard, id, &native, current).unwrap_or_default(),
                "outgoing_agent_name": "",
                "ai_available": false,
                "ai_unavailable_reason": Value::Null,
                "noyce_summary": ""
            }));
        }
        let outgoing = outgoing_agent_for_session(&guard, id, &native, current).unwrap_or_default();
        let mut handoff = Handoff::read(&guard, id, &hosted, target_agent)?;
        // The dialog shows a fresh brief, not what was prepared for an earlier switch.
        handoff.pending = noyce_store::PendingHandoff::default();
        let in_chat = chat_copy(&guard, id, &native, &outgoing).is_some();
        (mode, handoff, outgoing, in_chat)
    };
    let (brief, view) = written(handoff, noyce_core::ledger::BriefTarget::Switch).await?;
    let shortened = not_whole(&view, &brief.text).count();
    // "Switch right away" in Settings: the brief needs no choice.
    let ask = shortened > 0 && mode != noyce_core::handoff::HandoffSummaryMode::Noyce;
    let (agent_name, _writer, unavailable_reason) =
        outgoing_ai_availability(db, &outgoing_agent).await;
    Ok(json!({
        "needs_question": ask,
        "trimmed": shortened > 0,
        "mode": mode.as_str(),
        "outgoing_agent": outgoing_agent,
        "outgoing_agent_name": agent_name,
        "ai_available": unavailable_reason.is_none(),
        "ai_in_chat": in_chat && unavailable_reason.is_none(),
        "ai_unavailable_reason": unavailable_reason,
        "brief": brief.text,
        "approx_tokens": brief.approx_tokens,
        "shortened_messages": shortened,
        // Consoles older than the brief show this as the summary to edit.
        "noyce_summary": ""
    }))
}

/// Writes the brief off the async threads: it reads the folder's Git state.
async fn written(
    handoff: Handoff,
    target: noyce_core::ledger::BriefTarget,
) -> Result<(Brief, LedgerView), crate::HandoffError> {
    tokio::task::spawn_blocking(move || handoff.write(target))
        .await
        .map_err(|_| crate::HandoffError::Command("Could not write the brief. Try again.".into()))
}

pub(super) async fn prepare_handoff_summary_handler(
    headers: HeaderMap,
    Path(id): Path<String>,
    State(state): State<AppState>,
    Json(payload): Json<PrepareHandoffSummaryRequest>,
) -> Result<axum::response::Response, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    match prepare_handoff_summary(
        &state.db,
        &id,
        &payload.target_model,
        payload.agent.as_deref(),
    )
    .await
    {
        Ok(value) => Ok(Json(value).into_response()),
        Err(error) => Ok(handoff_error_response(error)),
    }
}

const SUMMARY_RULES: &str = "Write what the brief below leaves out and the next agent needs: why things were decided, what was tried and did not work, and what is half done. Keep its open requests, task states and test results as they are. Name files and symbols exactly. Plain sentences or \"-\" bullets, at most 2,500 characters. No code fences, no preamble. Do not run commands or read files.";

/// What an agent is asked for a summary. `older` is the conversation the brief leaves out, or
/// `None` for an agent that answers from the chat itself.
fn ai_summary_prompt(brief: &str, older: Option<&str>) -> String {
    let older = older.map_or_else(String::new, |older| {
        format!("\n\nThe part of the conversation the brief leaves out:\n{older}")
    });
    format!(
        "{}\nThis coding chat moves to another agent. {SUMMARY_RULES}\n\nThe brief it already gets (secrets are replaced with <REDACTED>):\n{brief}{older}",
        noyce_ingest::AGENT_WRITER_MARKER
    )
}

/// Messages the brief leaves out or shortens, latest first.
fn not_whole<'a>(view: &'a LedgerView, brief: &'a str) -> impl Iterator<Item = &'a Message> {
    let missing =
        |message: &&Message| !brief.contains(&noyce_core::ledger::plain_tags(&message.text));
    view.messages.iter().rev().filter(missing)
}

/// The newest messages that are not in the brief, oldest first, within `room` characters.
fn left_out(view: &LedgerView, brief: &str, room: usize) -> String {
    let mut used = 0;
    let mut lines: Vec<String> = not_whole(view, brief)
        .map(|message| {
            let who = if message.from_user { "Person" } else { "Agent" };
            let text: String = message.text.chars().take(1_500).collect();
            format!("{who}: {text}")
        })
        .take_while(|line| {
            used += line.len() + 1;
            used <= room
        })
        .collect();
    lines.reverse();
    lines.join("\n")
}

/// Asks the outgoing agent for a summary to go with the brief: in a run of its own, or with
/// `in_chat` from a copy of the chat, which costs more because it reads the whole chat again.
pub(crate) async fn summarize_handoff(
    db: &tokio::sync::Mutex<noyce_store::Database>,
    id: &str,
    in_chat: bool,
) -> Result<Value, crate::HandoffError> {
    let (mut handoff, outgoing_agent, copy) = {
        let guard = db.lock().await;
        let sessions = guard.list_active_sessions(usize::MAX)?;
        let hosted = noyce_pty::list_active_sessions();
        let current = crate::remote::conversation_host(&guard, id, &sessions, &hosted)?;
        if current.is_none() && guard.conversation_launch(id)?.is_none() {
            return Err(if guard.get_session_focus_target(id)?.is_some() {
                crate::HandoffError::ImportedSession
            } else {
                crate::HandoffError::MissingSession
            });
        }
        let native = crate::remote::active_conversation_id(&guard, id, &sessions, &hosted)?;
        let outgoing = outgoing_agent_for_session(&guard, id, &native, current).unwrap_or_default();
        let copy = in_chat
            .then(|| chat_copy(&guard, id, &native, &outgoing))
            .flatten();
        // No tools: the summary run cannot look anything up.
        (Handoff::read(&guard, id, &hosted, "")?, outgoing, copy)
    };
    handoff.pending = noyce_store::PendingHandoff::default();
    let view = handoff.view();
    let (agent_name, writer, unavailable) = outgoing_ai_availability(db, &outgoing_agent).await;
    let none = |note: String| {
        json!({
            "ok": true,
            "summary": "",
            "agent": outgoing_agent,
            "agent_name": agent_name,
            "fallback": true,
            "note": note
        })
    };
    let writer = match (writer, unavailable) {
        (Some(writer), None) => writer,
        (_, reason) => {
            let reason = reason.unwrap_or_default();
            return Ok(none(format!(
                "No summary from {agent_name}: {reason} The brief goes without one."
            )));
        }
    };
    let cap = if writer.prompt_on_stdin() {
        noyce_core::handoff::MAX_AI_TRANSCRIPT_CHARS
    } else {
        crate::commit_writer::MAX_ARGUMENT_DIFF
    };
    // Half for the brief, half for what it leaves out.
    handoff.set_budget(u32::try_from(cap / 8).unwrap_or(u32::MAX));
    let brief = written(handoff, noyce_core::ledger::BriefTarget::Export)
        .await?
        .0
        .text;
    let mut note = Value::Null;
    let mut answer = Err(String::new());
    if in_chat {
        answer = match &copy {
            Some(copy) => {
                let prompt = ai_summary_prompt(&brief, None);
                ask(writer, &prompt, IN_CHAT_TIMEOUT, Some(copy)).await
            }
            None => Err("this chat cannot be copied".to_owned()),
        };
        if let Err(reason) = &answer {
            note = json!(format!(
                "{agent_name} could not answer in this chat ({reason}), so it read the brief and the older messages instead."
            ));
        }
    }
    if answer.is_err() {
        let older = left_out(&view, &brief, cap.saturating_sub(brief.len() + 1_000));
        let prompt = ai_summary_prompt(&brief, Some(&older));
        answer = ask(writer, &prompt, AI_SUMMARY_TIMEOUT, None).await;
    }
    Ok(match answer {
        Ok(answer) => json!({
            "ok": true,
            "summary": noyce_core::redact::redact_chat_content(answer.trim()),
            "agent": outgoing_agent,
            "agent_name": agent_name,
            "fallback": false,
            "note": note
        }),
        Err(reason) => none(format!(
            "No summary from {agent_name} ({reason}). The brief goes without one."
        )),
    })
}

async fn ask(
    writer: crate::commit_writer::Writer,
    prompt: &str,
    limit: std::time::Duration,
    copy: Option<&crate::commit_writer::ChatCopy>,
) -> Result<String, String> {
    // Also bounds the queue for the agent, its inventory and its cleanup.
    let whole = limit + std::time::Duration::from_secs(20);
    tokio::time::timeout(
        whole,
        crate::commit_writer::run_writer(writer, prompt, limit, copy),
    )
    .await
    .unwrap_or_else(|_| Err(format!("it took more than {} seconds", whole.as_secs())))
}

/// Request payload for `POST /api/v1/sessions/{id}/handoff/summarize`.
#[derive(Debug, Default, Deserialize)]
pub struct SummarizeHandoffRequest {
    /// Ask in a copy of the chat instead of a run of its own.
    #[serde(default)]
    pub in_chat: bool,
}

pub(super) async fn summarize_handoff_handler(
    headers: HeaderMap,
    Path(id): Path<String>,
    State(state): State<AppState>,
    Json(payload): Json<SummarizeHandoffRequest>,
) -> Result<axum::response::Response, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    match summarize_handoff(&state.db, &id, payload.in_chat).await {
        Ok(value) => Ok(Json(value).into_response()),
        Err(error) => Ok(handoff_error_response(error)),
    }
}

pub(super) fn handoff_error_response(error: crate::HandoffError) -> axum::response::Response {
    if let crate::HandoffError::Command(message) = &error {
        return (StatusCode::BAD_REQUEST, Json(json!({"message": message}))).into_response();
    }
    if matches!(error, crate::HandoffError::OrphanBusy) {
        return (
            StatusCode::CONFLICT,
            Json(json!({"message": error.to_string()})),
        )
            .into_response();
    }
    // The console clears a busy refusal once the turn ends; other problems stay until dismissed.
    let code = match &error {
        crate::HandoffError::Busy => Some("busy"),
        crate::HandoffError::Unconfirmed => Some(crate::receipts::UNCERTAIN),
        _ => None,
    };
    let unconfirmed = crate::HandoffError::Unconfirmed.to_string();
    let (status, message) = match error {
        crate::HandoffError::ImportedSession => (
            StatusCode::FORBIDDEN,
            "This provider session is view-only. Start a Noyce conversation to send messages or switch models.",
        ),
        crate::HandoffError::Busy => (
            StatusCode::CONFLICT,
            "Wait for the current response or approval to finish before sending or changing models.",
        ),
        crate::HandoffError::NotReady => (
            StatusCode::CONFLICT,
            "The agent is starting or needs native approval. Open Agent terminal, finish setup, then retry. Your draft is preserved.",
        ),
        crate::HandoffError::MissingSession => (
            StatusCode::NOT_FOUND,
            "The source session or workspace is no longer available. Reload conversations and retry.",
        ),
        crate::HandoffError::UnsupportedTarget => (
            StatusCode::BAD_REQUEST,
            "The selected model is not supported by that agent.",
        ),
        crate::HandoffError::Platform(_) => (
            StatusCode::CONFLICT,
            "The workspace could not be inspected. Check folder access and Git status.",
        ),
        crate::HandoffError::Store(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Conversation metadata could not be read. Reload and retry.",
        ),
        crate::HandoffError::Unconfirmed => (StatusCode::BAD_GATEWAY, unconfirmed.as_str()),
        crate::HandoffError::Launch(_)
        | crate::HandoffError::Command(_)
        | crate::HandoffError::OrphanBusy => (
            StatusCode::BAD_GATEWAY,
            "The target agent could not start or accept the handoff. Check its installation and desktop login.",
        ),
    };
    (status, Json(json!({"message":message, "code":code}))).into_response()
}

/// Request payload to resume an idle or suspended session.
pub(super) async fn continue_session_handler(
    headers: HeaderMap,
    Path(id): Path<String>,
    State(state): State<AppState>,
) -> Result<axum::response::Response, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    Ok(match crate::resume_conversation(&state.db, &id).await {
        Ok(_) => Json(json!({"ok":true,"session_id":id})).into_response(),
        Err(error) => handoff_error_response(error),
    })
}

/// Request payload to resume an idle or suspended session.
#[derive(Debug, Deserialize, Default)]
pub struct ResumeSessionRequest {
    /// Optional resume prompt instruction.
    pub prompt: Option<String>,
    /// Optional maximum run count.
    pub max_runs: Option<u32>,
}

pub(super) async fn resume_session_handler(
    headers: HeaderMap,
    Path(id): Path<String>,
    State(state): State<AppState>,
    Json(payload): Json<ResumeSessionRequest>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    if payload
        .prompt
        .as_deref()
        .is_some_and(|prompt| prompt != "continue")
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    let db = state.db.lock().await;

    let target = db
        .get_session_focus_target(&id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;
    if db
        .conversation_launch(&id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .is_none()
    {
        return Err(StatusCode::FORBIDDEN);
    }
    drop(target);
    drop(db);
    let reply = crate::automation::command(
        &state.db,
        json!({"type":"resume_on_reset","session_id":id,"enabled":true}),
    )
    .await;
    if reply["type"] == "error" {
        return Err(StatusCode::CONFLICT);
    }
    Ok(Json(reply))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use noyce_store::Database;
    use std::sync::Arc;
    use tokio::sync::Mutex;
    use tower::ServiceExt as _;

    #[test]
    fn summary_deadline_allows_antigravity_to_finish_printing() {
        let args = crate::commit_writer::Writer::Antigravity
            .args(std::path::Path::new("unused"), "summary");
        let index = args
            .iter()
            .position(|arg| arg == "--print-timeout")
            .expect("print timeout");
        let seconds = args[index + 1]
            .trim_end_matches('s')
            .parse::<u64>()
            .expect("seconds");
        assert!(AI_SUMMARY_TIMEOUT > std::time::Duration::from_secs(seconds));
    }

    #[tokio::test]
    async fn switch_session_endpoint_compiles_handoff_packet() {
        let app = build_router(AppState {
            db: Arc::new(Mutex::new(Database::open_in_memory().expect("database"))),
            bearer_token: "switch-token".to_owned(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });

        let req = Request::builder()
            .method("POST")
            .uri("/api/v1/sessions/switch-test-s1/switch")
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer switch-token")
            .header("Content-Type", "application/json")
            .body(Body::from(r#"{"target_model":"o3"}"#))
            .expect("request");

        let res = app.oneshot(req).await.expect("res");
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn resume_session_rejects_unknown_session() {
        let app = build_router(AppState {
            db: Arc::new(Mutex::new(Database::open_in_memory().expect("database"))),
            bearer_token: "resume-token".to_owned(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });

        let req = Request::builder()
            .method("POST")
            .uri("/api/v1/sessions/resume-test-s1/resume")
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer resume-token")
            .header("Content-Type", "application/json")
            .body(Body::from(r#"{"prompt":"continue","max_runs":2}"#))
            .expect("request");

        let res = app.oneshot(req).await.expect("res");
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn imported_session_cannot_be_armed_through_the_legacy_resume_endpoint() {
        use noyce_core::{AgentId, Project, Session, SessionState, Surface};
        let mut db = Database::open_in_memory().expect("database");
        let project = Project::from_origin(None, "/workspace/resume", None);
        let session = Session {
            id: "codex:resume-test".to_owned(),
            agent: AgentId::Codex,
            surface: Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: None,
            title: None,
            state: SessionState::Idle,
            pid: None,
            started_at: chrono::Utc::now(),
            last_event_at: chrono::Utc::now(),
        };
        let checkpoint = noyce_store::SourceCheckpoint {
            file_path: "/fixture".to_owned(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: "unit".to_owned(),
            last_ingested_at: chrono::Utc::now(),
        };
        db.commit_batch(&[project], &[session], &[], &[], &[], &checkpoint)
            .expect("fixture");
        let db = Arc::new(Mutex::new(db));
        let app = build_router(AppState {
            db: db.clone(),
            bearer_token: "resume-token".to_owned(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });
        let req = Request::builder()
            .method("POST")
            .uri("/api/v1/sessions/codex:resume-test/resume")
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer resume-token")
            .header("Content-Type", "application/json")
            .body(Body::from("{}"))
            .expect("request");
        assert_eq!(
            app.oneshot(req).await.expect("response").status(),
            StatusCode::FORBIDDEN
        );
        let db = db.lock().await;
        let queue = db.list_resume_queue().expect("queue");
        assert!(queue.is_empty());
    }

    fn seed_handoff_chat(
        db: &mut Database,
        session_id: &str,
        agent: noyce_core::AgentId,
        long: bool,
    ) {
        use noyce_core::{ChatEvent, ChatRole, Project, Session, SessionState, Surface};
        let now = chrono::Utc::now();
        let project = Project::from_origin(None, "/workspace/handoff", None);
        let session = Session {
            id: session_id.to_owned(),
            agent,
            surface: Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: None,
            title: Some("Handoff test".to_owned()),
            state: SessionState::Idle,
            pid: None,
            started_at: now,
            last_event_at: now,
        };
        let mut events = vec![
            ChatEvent {
                event_id: format!("{session_id}-0"),
                session_id: session_id.to_owned(),
                turn_index: 0,
                role: ChatRole::User,
                content: "Build idempotency locks".to_owned(),
                tool_name: None,
                status: None,
                created_at: now,
            },
            ChatEvent {
                event_id: format!("{session_id}-1"),
                session_id: session_id.to_owned(),
                turn_index: 1,
                role: ChatRole::Assistant,
                content: "We'll use PostgreSQL advisory locks instead of Redis.\n\nPlan:\n- [ ] Add lock test in src/locks_test.rs".to_owned(),
                tool_name: None,
                status: None,
                created_at: now,
            },
        ];
        if long {
            for idx in 2..60 {
                events.push(ChatEvent {
                    event_id: format!("{session_id}-{idx}"),
                    session_id: session_id.to_owned(),
                    turn_index: idx,
                    role: ChatRole::Assistant,
                    content: "filler ".repeat(350),
                    tool_name: None,
                    status: None,
                    created_at: now,
                });
            }
        }
        let checkpoint = noyce_store::SourceCheckpoint {
            file_path: format!("/fixture/{session_id}"),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: session_id.to_owned(),
            last_ingested_at: now,
        };
        db.commit_batch_with_chat(&[project], &[session], &[], &[], &[], &checkpoint, &events)
            .expect("seed");
        db.save_conversation_launch(session_id, agent.as_str(), "/workspace/handoff", None)
            .expect("launch");
    }

    #[tokio::test]
    async fn short_chat_prepare_asks_no_question() {
        let mut db = Database::open_in_memory().expect("database");
        seed_handoff_chat(
            &mut db,
            "handoff-short",
            noyce_core::AgentId::ClaudeCode,
            false,
        );
        let db = Arc::new(Mutex::new(db));
        let res = prepare_handoff_summary(&db, "handoff-short", "@default", Some("codex"))
            .await
            .expect("prepare");
        assert_eq!(res["needs_question"], false);
        assert_eq!(res["trimmed"], false);
    }

    #[tokio::test]
    async fn long_antigravity_same_agent_switch_asks_no_question() {
        let mut db = Database::open_in_memory().expect("database");
        seed_handoff_chat(
            &mut db,
            "antigravity:long-chat",
            noyce_core::AgentId::Antigravity,
            true,
        );
        let db = Arc::new(Mutex::new(db));
        let res = prepare_handoff_summary(
            &db,
            "antigravity:long-chat",
            "gemini-4-neon-high",
            Some("antigravity"),
        )
        .await
        .expect("prepare");
        assert_eq!(res["needs_question"], false);
        assert_eq!(res["trimmed"], false);
    }

    #[tokio::test]
    async fn long_chat_prepare_returns_the_brief_and_disables_ai_when_limit_reached() {
        let mut db = Database::open_in_memory().expect("database");
        seed_handoff_chat(
            &mut db,
            "handoff-long",
            noyce_core::AgentId::ClaudeCode,
            true,
        );
        let checkpoint = noyce_store::SourceCheckpoint {
            file_path: "/fixture/quota".to_owned(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: "quota".to_owned(),
            last_ingested_at: chrono::Utc::now(),
        };
        db.commit_batch(
            &[],
            &[],
            &[],
            &[],
            &[noyce_core::QuotaSnapshot {
                provider: "claude-code".into(),
                limit_id: "session".into(),
                window: noyce_core::QuotaWindow::FiveHour,
                used_pct: 100.0,
                resets_at: Some(chrono::Utc::now() + chrono::Duration::minutes(30)),
                plan: None,
                basis: noyce_core::TrustLevel::Exact,
                observed_at: chrono::Utc::now(),
                origin: "local".into(),
            }],
            &checkpoint,
        )
        .expect("quota");
        let db = Arc::new(Mutex::new(db));
        // The limit is what this test checks, so a runner without the Claude CLI must not change the reason.
        crate::commit_writer::ASSUME_INSTALLED.with(|assume| assume.set(true));
        let res = prepare_handoff_summary(&db, "handoff-long", "@default", Some("codex"))
            .await
            .expect("prepare");
        assert_eq!(res["needs_question"], true);
        assert_eq!(res["trimmed"], true);
        assert_eq!(res["mode"], "ask");
        assert_eq!(res["ai_available"], false);
        assert!(
            res["ai_unavailable_reason"]
                .as_str()
                .is_some_and(|s| s.contains("usage limit"))
        );
        assert_eq!(res["ai_in_chat"], false);
        let brief = res["brief"].as_str().expect("brief");
        assert!(brief.contains("Build idempotency locks"));
        assert!(res["approx_tokens"].as_u64().is_some_and(|n| n > 1_000));
        assert!(res["shortened_messages"].as_u64().is_some_and(|n| n > 0));

        let fallback = summarize_handoff(&db, "handoff-long", true)
            .await
            .expect("fallback");
        assert_eq!(fallback["fallback"], true);
        assert_eq!(fallback["summary"], "");
        assert!(
            fallback["note"]
                .as_str()
                .is_some_and(|s| s.contains("usage limit"))
        );
    }

    #[test]
    fn a_summary_is_asked_for_with_the_brief_and_what_it_leaves_out() {
        let db = crate::handoff_brief::tests::chat();
        let handoff = Handoff::read(&db, crate::handoff_brief::tests::CHAT, &[], "").expect("read");
        let view = handoff.view();
        let brief = "Agent: Tax is in; one test still fails.";
        let older = left_out(&view, brief, 1_000);
        assert_eq!(
            older,
            "Person: Add tax to the cart. At the end, update the README."
        );
        assert_eq!(left_out(&view, brief, 10), "");
        // A brief makes tags quoted in a chat plain text; such a message is still whole.
        let quoted = noyce_core::ledger::edited_brief("Agent: see <system> there", None, None);
        let view = LedgerView {
            messages: vec![Message {
                text: "see <system> there".into(),
                ..view.messages[0].clone()
            }],
            ..view
        };
        assert_eq!(not_whole(&view, &quoted.text).count(), 0);
        let prompt = ai_summary_prompt(brief, Some(&older));
        assert!(prompt.starts_with(noyce_ingest::AGENT_WRITER_MARKER));
        assert!(prompt.contains(brief) && prompt.contains(&older));
        assert!(!ai_summary_prompt(brief, None).contains("leaves out:"));
    }

    #[test]
    fn only_a_local_chat_of_an_agent_that_can_copy_it_is_asked_in_place() {
        let db = Database::open_in_memory().expect("database");
        let folder = tempfile::tempdir().expect("folder");
        let here = folder.path().to_string_lossy();
        for agent in ["codex", "claude-code", "antigravity", "opencode"] {
            db.save_conversation_launch(agent, agent, &here, None)
                .expect("launch");
        }
        db.save_conversation_launch("gone", "codex", "/no/such/folder", None)
            .expect("launch");
        let copy = |id: &str, native: &str, agent: &str| chat_copy(&db, id, native, agent);
        assert_eq!(
            copy("codex", "codex:abc", "codex").map(|chat| chat.native),
            Some("abc".to_owned())
        );
        assert!(copy("claude-code", "claude-code:abc", "claude-code").is_some());
        assert!(copy("antigravity", "antigravity:abc", "antigravity").is_none());
        assert!(copy("opencode", "opencode:abc", "opencode").is_none());
        assert!(copy("gone", "codex:abc", "codex").is_none());
        // Not bound to its history yet, or its history is another agent's.
        assert!(copy("codex", "host-1", "codex").is_none());
        assert!(copy("codex", "claude-code:abc", "codex").is_none());
    }
}

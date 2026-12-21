//! Model switch, continue and legacy resume handlers.

use super::*;

/// Request payload to switch a session to a target model with zero-token handoff.
#[derive(Debug, Deserialize)]
pub struct SwitchSessionRequest {
    /// Target model to switch to.
    pub target_model: String,
    /// Optional agent surface identifier.
    pub agent: Option<String>,
    /// Optional user-reviewed or AI-written summary of earlier turns.
    #[serde(default)]
    pub handoff_summary: Option<String>,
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
    if let Some(summary) = payload
        .handoff_summary
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        state
            .db
            .lock()
            .await
            .save_pending_handoff_summary(&id, summary)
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
// Also bound the serialized writer queue, inventory and cleanup, before the transport expires.
const AI_SUMMARY_REQUEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(100);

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

fn handoff_context_for_session(
    db: &noyce_store::Database,
    id: &str,
    sessions: &[noyce_core::Session],
    hosted: &[noyce_pty::SessionRecord],
) -> Result<(noyce_core::handoff::HandoffContext, Option<String>, String), crate::HandoffError> {
    let current = crate::remote::conversation_host(db, id, sessions, hosted)?;
    let native = crate::remote::active_conversation_id(db, id, sessions, hosted)?;
    let outgoing = outgoing_agent_for_session(db, id, &native, current).unwrap_or_default();
    let (events, title) = crate::remote::conversation_handoff_chat(db, id, &native, sessions)?;
    let events = noyce_adapters::codex::clean_stored_conversation(
        noyce_adapters::antigravity::clean_stored_conversation(events),
    );
    let ctx = noyce_core::handoff::build_handoff_context(&events, title.as_deref(), &[], None);
    let goal = events
        .iter()
        .find(|e| {
            e.role == noyce_core::ChatRole::User
                && !noyce_core::redact::clean_user_message(&e.content)
                    .trim()
                    .is_empty()
        })
        .map(|e| {
            noyce_core::redact::redact_chat_content(&noyce_core::redact::clean_user_message(
                &e.content,
            ))
            .chars()
            .take(1_000)
            .collect::<String>()
        });
    Ok((ctx, goal, outgoing))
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
    let target_agent = crate::agent_for_model(target_model, requested_agent)
        .ok_or(crate::HandoffError::UnsupportedTarget)?;

    let (same_agent_native, mode, ctx, outgoing_agent) = {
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
        let (ctx, _goal, outgoing) = handoff_context_for_session(&guard, id, &sessions, &hosted)?;
        (is_same_agent, mode, ctx, outgoing)
    };

    if same_agent_native || !ctx.trimmed {
        return Ok(json!({
            "needs_question": false,
            "trimmed": false,
            "mode": mode.as_str(),
            "outgoing_agent": outgoing_agent,
            "outgoing_agent_name": "",
            "ai_available": false,
            "ai_unavailable_reason": Value::Null,
            "noyce_summary": ""
        }));
    }

    let (agent_name, _writer, unavailable_reason) =
        outgoing_ai_availability(db, &outgoing_agent).await;
    Ok(json!({
        "needs_question": true,
        "trimmed": true,
        "mode": mode.as_str(),
        "outgoing_agent": outgoing_agent,
        "outgoing_agent_name": agent_name,
        "ai_available": unavailable_reason.is_none(),
        "ai_unavailable_reason": unavailable_reason,
        "noyce_summary": ctx.middle_summary,
        "recent_messages": ctx.recent_messages
    }))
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

fn ai_summary_prompt(
    writer: crate::commit_writer::Writer,
    goal: Option<&str>,
    transcript: &str,
) -> String {
    let cap = if writer.prompt_on_stdin() {
        noyce_core::handoff::MAX_AI_TRANSCRIPT_CHARS
    } else {
        crate::commit_writer::MAX_ARGUMENT_DIFF
    };
    let mut clipped = transcript.to_owned();
    if clipped.len() > cap {
        let mut end = cap;
        while !clipped.is_char_boundary(end) {
            end -= 1;
        }
        clipped.truncate(end);
    }
    let goal_text = goal.filter(|g| !g.trim().is_empty()).unwrap_or("(none)");
    format!(
        "{}\nSummarize the dropped middle of this coding conversation for the next agent that will continue it.\nRules: Keep key architectural or implementation decisions, important file paths and symbol names, open tasks or blockers, and constraints. Be concise: plain sentences or \"-\" bullets, at most 1,500 characters. Do not use code fences, preamble, or run commands or read files.\n\nOriginal goal:\n{goal_text}\n\nDropped middle (secrets are replaced with <REDACTED>):\n{clipped}",
        noyce_ingest::AGENT_WRITER_MARKER
    )
}

pub(crate) async fn summarize_handoff(
    db: &tokio::sync::Mutex<noyce_store::Database>,
    id: &str,
) -> Result<Value, crate::HandoffError> {
    let (ctx, goal, outgoing_agent) = {
        let guard = db.lock().await;
        let sessions = guard.list_active_sessions(usize::MAX)?;
        let hosted = noyce_pty::list_active_sessions();
        if crate::remote::conversation_host(&guard, id, &sessions, &hosted)?.is_none()
            && guard.conversation_launch(id)?.is_none()
        {
            return Err(if guard.get_session_focus_target(id)?.is_some() {
                crate::HandoffError::ImportedSession
            } else {
                crate::HandoffError::MissingSession
            });
        }
        handoff_context_for_session(&guard, id, &sessions, &hosted)?
    };

    let (agent_name, writer, unavailable_reason) =
        outgoing_ai_availability(db, &outgoing_agent).await;
    if let Some(reason) = unavailable_reason {
        return Ok(json!({
            "ok": true,
            "summary": ctx.middle_summary,
            "agent": outgoing_agent,
            "agent_name": agent_name,
            "fallback": true,
            "note": format!("Could not get an AI summary from {agent_name} ({reason}). Using Noyce summary instead.")
        }));
    }

    let Some(writer) = writer else {
        return Ok(json!({
            "ok": true,
            "summary": ctx.middle_summary,
            "agent": outgoing_agent,
            "agent_name": agent_name,
            "fallback": true,
            "note": format!("{agent_name} has no one-shot summary mode. Using Noyce summary instead.")
        }));
    };

    let prompt = ai_summary_prompt(writer, goal.as_deref(), &ctx.dropped_middle_text);
    let answer = match tokio::time::timeout(
        AI_SUMMARY_REQUEST_TIMEOUT,
        crate::commit_writer::run_writer(writer, &prompt, AI_SUMMARY_TIMEOUT),
    )
    .await
    {
        Ok(answer) => answer,
        Err(_) => Err("summary preparation took more than 100 seconds".to_owned()),
    };
    match answer {
        Ok(answer) => {
            let redacted = noyce_core::redact::redact_chat_content(answer.trim());
            Ok(json!({
                "ok": true,
                "summary": redacted,
                "agent": outgoing_agent,
                "agent_name": agent_name,
                "fallback": false,
                "note": Value::Null
            }))
        }
        Err(reason) => Ok(json!({
            "ok": true,
            "summary": ctx.middle_summary,
            "agent": outgoing_agent,
            "agent_name": agent_name,
            "fallback": true,
            "note": format!("Could not get an AI summary from {agent_name} ({reason}). Using Noyce summary instead.")
        })),
    }
}

pub(super) async fn summarize_handoff_handler(
    headers: HeaderMap,
    Path(id): Path<String>,
    State(state): State<AppState>,
) -> Result<axum::response::Response, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    match summarize_handoff(&state.db, &id).await {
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
    let code = matches!(error, crate::HandoffError::Busy).then_some("busy");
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
            for idx in 2..20 {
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
    async fn long_chat_prepare_returns_noyce_summary_and_disables_ai_when_limit_reached() {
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
        let summary = res["noyce_summary"].as_str().expect("summary");
        assert!(summary.contains("PostgreSQL advisory locks"));
        assert!(summary.contains("src/locks_test.rs"));
        let recent = res["recent_messages"].as_array().expect("recent messages");
        assert_eq!(recent.len(), noyce_core::handoff::HANDOFF_RECENT_MESSAGES);
        assert!(recent.iter().all(|message| message["role"] == "assistant"));

        let fallback = summarize_handoff(&db, "handoff-long")
            .await
            .expect("fallback");
        assert_eq!(fallback["fallback"], true);
        assert!(
            fallback["summary"]
                .as_str()
                .is_some_and(|s| s.contains("PostgreSQL advisory locks"))
        );
        assert!(
            fallback["note"]
                .as_str()
                .is_some_and(|s| s.contains("Using Noyce summary instead"))
        );
    }

    #[test]
    fn pending_handoff_summary_is_redacted_and_injected_into_continuation_prompt() {
        let mut db = Database::open_in_memory().expect("database");
        seed_handoff_chat(
            &mut db,
            "handoff-custom",
            noyce_core::AgentId::ClaudeCode,
            true,
        );
        db.save_pending_handoff_summary(
            "handoff-custom",
            "Use advisory locks. API_KEY=sk-live-secret1234567890",
        )
        .expect("save summary");
        let stored = db
            .get_pending_handoff_summary("handoff-custom")
            .expect("get")
            .expect("some");
        assert!(!stored.contains("sk-live-secret1234567890"));
        assert!(stored.contains("Use advisory locks"));

        let events = db
            .conversation_chat("handoff-custom", None, None)
            .expect("events");
        let prompt = crate::continuation_prompt_with_title_and_summary(
            &events,
            "Continue",
            Some("Handoff test"),
            Some(&stored),
        );
        assert!(prompt.contains("Summary of earlier conversation:"));
        assert!(prompt.contains("Use advisory locks"));
        assert!(!prompt.contains("sk-live-secret1234567890"));

        db.clear_pending_handoff_summary("handoff-custom")
            .expect("clear");
        assert!(
            db.get_pending_handoff_summary("handoff-custom")
                .expect("get")
                .is_none()
        );
    }
}

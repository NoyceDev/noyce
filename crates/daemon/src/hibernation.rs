//! Session hibernation persistence, API handlers, and idle background reaper.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use chrono::Utc;
use noyce_core::hibernation::{
    HibernateCandidate, HibernateDecision, HibernatedSessionState, HibernationSettings,
    prepare_scrollback, select_resume_plan,
};
use noyce_store::Database;
use serde::Deserialize;
use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::Mutex;

use crate::api::{AppState, validate_auth};

const SETTINGS_KEY: &str = "hibernation_settings";
const SESSIONS_KEY: &str = "hibernated_sessions";

/// Loads persisted hibernation settings, falling back to defaults.
#[must_use]
pub(crate) fn load_settings(db: &Database) -> HibernationSettings {
    db.conn_query_pref(SETTINGS_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<HibernationSettings>(&raw).ok())
        .map_or_else(HibernationSettings::default, HibernationSettings::sanitized)
}

/// Persists sanitized hibernation settings.
pub(crate) fn save_settings(
    db: &Database,
    settings: HibernationSettings,
) -> Result<HibernationSettings, String> {
    let clean = settings.sanitized();
    let encoded = serde_json::to_string(&clean)
        .map_err(|e| format!("Could not encode hibernation settings: {e}"))?;
    db.conn_execute_pref(SETTINGS_KEY, &encoded)
        .map_err(|e| format!("Could not save hibernation settings: {e}"))?;
    Ok(clean)
}

/// Loads all persisted hibernated session states keyed by session ID.
#[must_use]
pub(crate) fn load_hibernated(db: &Database) -> HashMap<String, HibernatedSessionState> {
    db.conn_query_pref(SESSIONS_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<HashMap<String, HibernatedSessionState>>(&raw).ok())
        .unwrap_or_default()
}

/// Persists the hibernated session map.
pub(crate) fn save_hibernated(
    db: &Database,
    map: &HashMap<String, HibernatedSessionState>,
) -> Result<(), String> {
    let encoded = serde_json::to_string(map)
        .map_err(|e| format!("Could not encode hibernated sessions: {e}"))?;
    db.conn_execute_pref(SESSIONS_KEY, &encoded)
        .map_err(|e| format!("Could not save hibernated sessions: {e}"))
}

/// Best-effort RSS memory measurement for a process ID, if measurable on this platform.
#[must_use]
fn measure_process_rss_bytes(_pid: u32) -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let status = std::fs::read_to_string(format!("/proc/{_pid}/status")).ok()?;
        for line in status.lines() {
            if let Some(rest) = line.strip_prefix("VmRSS:") {
                let kb: u64 = rest.split_whitespace().next()?.parse().ok()?;
                return Some(kb.saturating_mul(1024));
            }
        }
        None
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

/// `GET /api/v1/settings/hibernation`
pub(crate) async fn settings_get_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let db = state.db.lock().await;
    Ok(Json(load_settings(&db)))
}

/// `POST /api/v1/settings/hibernation`
pub(crate) async fn settings_post_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(payload): Json<HibernationSettings>,
) -> Result<axum::response::Response, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let db = state.db.lock().await;
    match save_settings(&db, payload) {
        Ok(saved) => Ok(Json(saved).into_response()),
        Err(msg) => Ok((
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({
                "ok": false,
                "message": format!("Could not save hibernation settings: {msg}. Try again or check disk space."),
            })),
        )
            .into_response()),
    }
}

/// `GET /api/v1/sessions/hibernated`
pub(crate) async fn list_hibernated_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let db = state.db.lock().await;
    let sessions: Vec<HibernatedSessionState> = load_hibernated(&db).into_values().collect();
    Ok(Json(json!({ "sessions": sessions })))
}

/// True when the chat already has a live host: it was brought back another way (a queued
/// message, a model switch), so its hibernated mark is stale and is dropped. Waking it would
/// start a second agent on the same conversation.
fn superseded(db: &Database, id: &str) -> bool {
    let hosted = noyce_pty::list_active_sessions();
    let sessions = crate::remote::binding_sessions(db, &[id], &hosted).unwrap_or_default();
    let live = crate::remote::conversation_host(db, id, &sessions, &hosted)
        .ok()
        .flatten()
        .is_some();
    if live {
        forget_hibernated(db, &[id]);
    }
    live
}

/// Drops hibernation entries for deleted chats so stale badges never reappear.
pub(crate) fn forget_hibernated(db: &Database, ids: &[&str]) {
    let mut map = load_hibernated(db);
    let before = map.len();
    for id in ids {
        map.remove(*id);
    }
    if map.len() != before {
        let _ = save_hibernated(db, &map);
    }
}

/// Whether the hosted agent is in plan mode right now, and the mode a terminal agent shows,
/// when its host can say.
async fn host_modes(target: &str) -> (Option<bool>, Option<String>) {
    let Some(record) = noyce_pty::list_active_sessions()
        .into_iter()
        .find(|record| record.session_id == target)
    else {
        return (None, None);
    };
    tokio::join!(
        noyce_pty::plan_mode(&record),
        noyce_pty::terminal_mode(&record)
    )
}

/// Stops a hosted agent. An agent that is already gone counts as stopped.
async fn stop_hosted(target: &str) -> Result<(), noyce_pty::Error> {
    match noyce_pty::stop_session(target).await {
        Ok(()) | Err(noyce_pty::Error::SessionNotFound(_)) => Ok(()),
        Err(err) => Err(err),
    }
}

/// Optional payload for manual hibernation (e.g. client-supplied scrollback or draft check).
#[derive(Debug, Default, Deserialize)]
pub(crate) struct HibernateRequest {
    /// Optional terminal scrollback snapshot captured by the client.
    #[serde(default)]
    pub scrollback: Option<String>,
    /// True if the user currently has unsent text in the composer.
    #[serde(default)]
    pub has_unsent_input: bool,
}

/// The ingested row of a hosted conversation. A conversation is known by several ids (its own,
/// each host, each native session) and rows are keyed by the native one, so matching only the
/// conversation id finds nothing for a hosted chat and makes a busy chat look idle.
fn conversation_row<'a>(
    db: &Database,
    id: &str,
    record: Option<&noyce_pty::SessionRecord>,
    sessions: &'a [noyce_core::Session],
) -> Option<&'a noyce_core::Session> {
    let root = db.conversation_id(id).unwrap_or_else(|_| id.to_owned());
    let aliases = db.conversation_member_ids(id).unwrap_or_default();
    sessions.iter().find(|s| {
        s.id == root
            || s.id == id
            || record.is_some_and(|r| {
                r.session_id == s.id || r.native_id.as_deref() == Some(s.id.as_str())
            })
            || aliases.iter().any(|alias| alias == &s.id)
    })
}

/// The agent's own session id for a host. A protocol host reports it; a terminal host does not,
/// but ingest bound the native session to the conversation, so that mapping is the fallback.
/// Without it a hibernated terminal chat woke as a fresh agent with no history.
fn observed_native_id(db: &Database, record: &noyce_pty::SessionRecord) -> Option<String> {
    record.native_id.clone().or_else(|| {
        db.host_native_id(&record.session_id)
            .ok()
            .flatten()
            .filter(|native| native != &record.session_id)
    })
}

/// `POST /api/v1/sessions/{id}/hibernate`
pub(crate) async fn hibernate_session_handler(
    headers: HeaderMap,
    Path(id): Path<String>,
    State(state): State<AppState>,
    payload: Option<Json<HibernateRequest>>,
) -> Result<axum::response::Response, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let req = payload.map(|Json(p)| p).unwrap_or_default();

    let _guard = crate::CONVERSATION_CONTROL.lock().await;

    // Gather session metadata and check safety guards.
    let (agent, repo_path, model, native_id, host_id, child_pid, is_working, waiting_approval) = {
        let db = state.db.lock().await;
        let map = load_hibernated(&db);
        if let Some(existing) = map.get(&id) {
            return Ok(Json(json!({
                "ok": true,
                "session_id": id,
                "hibernated": true,
                "freed_memory_bytes": existing.freed_memory_bytes,
                "state": existing,
            }))
            .into_response());
        }

        let sessions = db.list_active_sessions(usize::MAX).unwrap_or_default();
        let hosted = noyce_pty::list_active_sessions();
        let host = crate::remote::conversation_host(&db, &id, &sessions, &hosted)
            .ok()
            .flatten();
        let session = conversation_row(&db, &id, host, &sessions);

        let is_working = session.is_some_and(|s| {
            matches!(
                s.state,
                noyce_core::SessionState::Thinking | noyce_core::SessionState::Tool
            )
        });
        let waiting_approval =
            session.is_some_and(|s| s.state == noyce_core::SessionState::AwaitingApproval);

        let launch = db.conversation_launch(&id).ok().flatten();
        if host.is_none() && session.is_none() && launch.is_none() {
            return Ok((
                StatusCode::NOT_FOUND,
                Json(json!({
                    "ok": false,
                    "message": "Could not hibernate this session because it was not found. Refresh the session list and try again.",
                })),
            )
                .into_response());
        }

        let agent = host
            .as_ref()
            .map(|h| h.agent.clone())
            .or_else(|| session.map(|s| s.agent.as_str().to_owned()))
            .or_else(|| launch.as_ref().map(|l| l.agent.clone()))
            .unwrap_or_else(|| "claude-code".to_owned());
        let repo_path = host
            .as_ref()
            .map(|h| h.repo_path.clone())
            .or_else(|| launch.as_ref().map(|l| l.repo.clone()))
            .unwrap_or_default();
        let model = host
            .as_ref()
            .and_then(|h| h.model.clone())
            .or_else(|| session.and_then(|s| s.model.clone()))
            .or_else(|| launch.and_then(|l| l.model));
        let native_id = host
            .and_then(|h| observed_native_id(&db, h))
            .or_else(|| session.map(|s| s.id.clone()));
        let host_id = host.as_ref().map(|h| h.session_id.clone());
        let child_pid = host.as_ref().map(|h| h.child_pid);

        (
            agent,
            repo_path,
            model,
            native_id,
            host_id,
            child_pid,
            is_working,
            waiting_approval,
        )
    };

    if is_working {
        return Ok((
            StatusCode::CONFLICT,
            Json(json!({
                "ok": false,
                "message": "Could not hibernate this session because the agent is still working. Wait for the current turn to finish or stop it, then try again.",
            })),
        )
            .into_response());
    }
    if waiting_approval {
        return Ok((
            StatusCode::CONFLICT,
            Json(json!({
                "ok": false,
                "message": "Could not hibernate this session because it is waiting for your approval. Approve or deny the pending request first, then try again.",
            })),
        )
            .into_response());
    }
    if req.has_unsent_input {
        return Ok((
            StatusCode::CONFLICT,
            Json(json!({
                "ok": false,
                "message": "Could not hibernate this session because you have unsent input in the composer. Send or clear your draft, then try again.",
            })),
        )
            .into_response());
    }

    let Some(target) = host_id.as_deref() else {
        return Ok((
            StatusCode::CONFLICT,
            Json(json!({
                "ok": false,
                "message": "Could not hibernate this session because Noyce is not running it, so there is nothing to free. Only chats started in Noyce can hibernate; use Continue here to start a managed chat.",
            })),
        )
            .into_response());
    };

    let freed_memory_bytes = child_pid.and_then(measure_process_rss_bytes);
    let (planning, agent_mode) = host_modes(target).await;

    crate::approvals::global().revoke(target);
    if let Err(err) = stop_hosted(target).await {
        return Ok((
            StatusCode::BAD_GATEWAY,
            Json(json!({
                "ok": false,
                "message": format!("Could not hibernate this session because the agent did not stop ({err}). It is still running and was left as is. Try again, or stop the chat first."),
            })),
        )
            .into_response());
    }

    let saved = HibernatedSessionState {
        session_id: id.clone(),
        agent,
        repo_path,
        model,
        native_id,
        hibernated_at: Utc::now().to_rfc3339(),
        scrollback: prepare_scrollback(req.scrollback.as_deref().unwrap_or("")),
        freed_memory_bytes,
        manual: true,
        planning,
        agent_mode,
    };

    {
        let db = state.db.lock().await;
        let mut map = load_hibernated(&db);
        map.insert(id.clone(), saved.clone());
        if let Err(msg) = save_hibernated(&db, &map) {
            return Ok((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({
                    "ok": false,
                    "message": format!("Stopped the session, but could not save its hibernation state: {msg}. Start a new chat or check disk space."),
                })),
            )
                .into_response());
        }
    }

    Ok(Json(json!({
        "ok": true,
        "session_id": id,
        "hibernated": true,
        "freed_memory_bytes": freed_memory_bytes,
        "state": saved,
    }))
    .into_response())
}

/// The effort and environment a woken chat starts with: the chat's profile (its sign-ins and
/// settings), its saved effort for the model, and, when it was not planning before it slept,
/// the override that keeps a resumed agent out of plan mode. Without these a woken chat ran
/// under the default profile and reopened in plan mode with the agent's default model.
async fn wake_launch(
    db: &Arc<Mutex<Database>>,
    id: &str,
    saved: &HibernatedSessionState,
) -> Result<(Option<String>, Vec<(String, String)>), String> {
    let (effort, mut env_overrides) = {
        let guard = db.lock().await;
        let profile_id = guard
            .conversation_profile(id)
            .map_err(|error| error.to_string())?;
        let (_, env_overrides) = crate::profiles::resolve_profile_env(
            &guard,
            &saved.agent,
            std::path::Path::new(&saved.repo_path),
            profile_id.as_deref(),
        )?;
        let effort = match saved.model.as_deref() {
            Some(model) => guard
                .chat_effort(id, &saved.agent, model)
                .map_err(|error| error.to_string())?,
            None => None,
        };
        (effort, env_overrides)
    };
    let effort = match effort {
        Some(effort)
            if crate::api::allows_effort(
                &saved.agent,
                saved.model.as_deref(),
                Some(&saved.repo_path),
                &effort,
            )
            .await =>
        {
            Some(effort)
        }
        _ => None,
    };
    if saved.planning == Some(false) {
        env_overrides.push((noyce_pty::RESUME_KEEPS_MODE_ENV.to_owned(), "1".to_owned()));
    } else if let Some(mode) = saved.agent_mode.as_deref() {
        env_overrides.push((noyce_pty::RESUME_MODE_ENV.to_owned(), mode.to_owned()));
    }
    env_overrides.extend(crate::project_trust::unwatched_env(
        id,
        &saved.agent,
        std::path::Path::new(&saved.repo_path),
    ));
    Ok((effort, env_overrides))
}

/// Wakes a hibernated session, returning `(fresh_start, notice, scrollback)` on success
/// or a plain-English what/why/recovery error message on failure.
pub(crate) async fn wake_session_inner(
    db: &Arc<Mutex<Database>>,
    id: &str,
) -> Result<(bool, Option<String>, String), (StatusCode, String)> {
    let (saved, live, routed_elsewhere) = {
        let db = db.lock().await;
        let mut saved = load_hibernated(&db).get(id).cloned();
        // Saved before Noyce recorded terminal hosts' native ids: the conversation mapping still
        // knows which agent session holds the history.
        if let Some(state) = saved.as_mut().filter(|state| state.native_id.is_none()) {
            state.native_id = db
                .conversation_target(id)
                .ok()
                .flatten()
                .and_then(|(_, native, _)| native)
                .filter(|native| native != id);
        }
        let routed_elsewhere = db
            .conversation_target(id)
            .ok()
            .flatten()
            .is_some_and(|(host, _, _)| host != id);
        (saved, superseded(&db, id), routed_elsewhere)
    };
    let Some(mut saved) = saved else {
        // A second press, or another device that woke it a moment earlier: the agent is already
        // running again, so this wake is done rather than an error.
        let awake = {
            let db = db.lock().await;
            let hosted = noyce_pty::list_active_sessions();
            let sessions = crate::remote::binding_sessions(&db, &[id], &hosted).unwrap_or_default();
            crate::remote::conversation_host(&db, id, &sessions, &hosted)
                .ok()
                .flatten()
                .is_some()
        };
        if awake {
            return Ok((false, None, String::new()));
        }
        return Err((
            StatusCode::NOT_FOUND,
            "Could not wake this session because it is not hibernated. Refresh the session list or start a new chat."
                .to_owned(),
        ));
    };
    if live {
        return Ok((false, None, saved.scrollback));
    }

    if saved.agent != "acp" {
        saved.model = crate::model_catalog::launch_model(
            &saved.agent,
            saved.model.as_deref(),
            &saved.repo_path,
        )
        .await
        .map_err(|why| (StatusCode::UNPROCESSABLE_ENTITY, why))?;
    }

    let plan = select_resume_plan(
        &saved.agent,
        saved.native_id.as_deref(),
        saved.model.as_deref(),
    );

    if saved.repo_path.is_empty() {
        return Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            "Could not wake this session because its workspace folder is unknown, so there is nowhere to start the agent. Open the chat in its folder or start a new chat."
                .to_owned(),
        ));
    }
    {
        let repo = std::path::Path::new(&saved.repo_path);
        if noyce_pty::wsl::target(repo).is_none() && !repo.is_dir() {
            return Err((
                StatusCode::BAD_REQUEST,
                format!(
                    "Could not wake this session because its workspace folder ({}) is missing or unavailable. Reconnect the drive or restore the folder, then press Wake again.",
                    saved.repo_path
                ),
            ));
        }

        // The chat moved on to another host (resumed or switched) after it was hibernated: start
        // it through the conversation, so the new host is the one the chat talks to. Waking the
        // old host id here would run a second agent the chat cannot see.
        // An agent started from its own command is started from its profile again the same way.
        let spawn_result = if routed_elsewhere || saved.agent == "acp" {
            crate::ensure_conversation_running(db, id)
                .await
                .map(|_| ())
                .map_err(|error| error.to_string())
        } else {
            let native_id = saved
                .native_id
                .as_deref()
                .and_then(noyce_core::hibernation::clean_native_id)
                .filter(|_| !plan.fresh_start);
            match wake_launch(db, id, &saved).await {
                Ok((effort, env_overrides)) => match native_id {
                    Some(native_id) => {
                        noyce_pty::resume_session_with_model_and_env(
                            id,
                            &saved.agent,
                            repo,
                            native_id,
                            saved.model.as_deref(),
                            effort.as_deref(),
                            &env_overrides,
                        )
                        .await
                    }
                    None => {
                        noyce_pty::launch_session_with_env(
                            id,
                            &saved.agent,
                            repo,
                            saved.model.as_deref(),
                            effort.as_deref(),
                            &env_overrides,
                        )
                        .await
                    }
                }
                .map(|_| ())
                .map_err(|error| error.to_string()),
                Err(error) => Err(error),
            }
        };

        if let Err(err) = spawn_result {
            return Err((
                StatusCode::UNPROCESSABLE_ENTITY,
                format!(
                    "Could not wake this {} session because launching `{}` failed ({err}). Verify the CLI is installed and on your PATH, then press Wake again.",
                    saved.agent, plan.executable
                ),
            ));
        }
    }

    {
        let db = db.lock().await;
        let mut map = load_hibernated(&db);
        map.remove(id);
        if let Err(msg) = save_hibernated(&db, &map) {
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                format!(
                    "The agent started, but Noyce could not clear the hibernated mark ({msg}). Press Wake again or check disk space."
                ),
            ));
        }
    }

    Ok((plan.fresh_start, plan.notice, saved.scrollback))
}

/// Wakes `id` if it is hibernated, before a prompt is delivered. Returns the fresh-start notice.
/// Shared by the desktop and remote prompt routes.
pub(crate) async fn wake_for_prompt(
    db: &Arc<Mutex<Database>>,
    id: &str,
) -> Result<Option<Option<String>>, (StatusCode, String)> {
    let hibernated = {
        let guard = db.lock().await;
        load_hibernated(&guard).contains_key(id) && !superseded(&guard, id)
    };
    if !hibernated {
        return Ok(None);
    }
    let _guard = crate::CONVERSATION_CONTROL.lock().await;
    wake_session_inner(db, id)
        .await
        .map(|(_, notice, _)| Some(notice))
}

/// Wakes a hibernated chat for queued delivery; the caller already holds `CONVERSATION_CONTROL`.
/// `Ok(false)` when the chat was not hibernated.
pub(crate) async fn wake_for_queue_locked(
    db: &Arc<Mutex<Database>>,
    id: &str,
) -> Result<bool, String> {
    let hibernated = {
        let guard = db.lock().await;
        load_hibernated(&guard).contains_key(id) && !superseded(&guard, id)
    };
    if !hibernated {
        return Ok(false);
    }
    wake_session_inner(db, id)
        .await
        .map(|_| true)
        .map_err(|(_, message)| message)
}

/// `POST /api/v1/sessions/{id}/wake`
pub(crate) async fn wake_session_handler(
    headers: HeaderMap,
    Path(id): Path<String>,
    State(state): State<AppState>,
) -> Result<axum::response::Response, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let _guard = crate::CONVERSATION_CONTROL.lock().await;

    match wake_session_inner(&state.db, &id).await {
        Ok((fresh_start, notice, scrollback)) => Ok(Json(json!({
            "ok": true,
            "session_id": id,
            "hibernated": false,
            "fresh_start": fresh_start,
            "notice": notice,
            "scrollback": scrollback,
        }))
        .into_response()),
        Err((status, message)) => {
            Ok((status, Json(json!({ "ok": false, "message": message }))).into_response())
        }
    }
}

/// Runs one pass of the idle hibernation reaper against currently hosted sessions.
pub(crate) async fn reap_idle_sessions_once(db: &Arc<Mutex<Database>>) {
    // Process checks and file reads for every host: off the async workers, which answer /health.
    let guard = db.clone().lock_owned().await;
    let Ok(Some((settings, candidates))) = tokio::task::spawn_blocking(move || {
        let settings = load_settings(&guard);
        if !settings.enabled {
            return None;
        }
        let hibernated = load_hibernated(&guard);
        let sessions = guard.list_active_sessions(usize::MAX).unwrap_or_default();
        let hosted = noyce_pty::list_active_sessions();
        let kept_awake = crate::workers::kept_awake(&guard);
        let now = Utc::now();

        let mut list = Vec::new();
        for record in hosted {
            let root = guard
                .conversation_id(&record.session_id)
                .unwrap_or_else(|_| record.session_id.clone());
            if kept_awake.contains(&root) {
                continue;
            }
            let session = conversation_row(&guard, &record.session_id, Some(&record), &sessions);
            let is_working = session.is_some_and(|s| {
                matches!(
                    s.state,
                    noyce_core::SessionState::Thinking | noyce_core::SessionState::Tool
                )
            });
            let waiting_for_approval =
                session.is_some_and(|s| s.state == noyce_core::SessionState::AwaitingApproval);
            let has_unsent_input = guard
                .scheduled_messages(&root)
                .map(|msgs| msgs.iter().any(|m| m.status == "pending"))
                .unwrap_or(false);
            // Only real activity counts. Falling back to the launch time would measure the
            // session's age, so a chat that Noyce cannot read the activity of was stopped
            // exactly `idle_minutes` after it started however hard it was working.
            //
            // A terminal pane or a generic CLI agent is hosted but never ingested, so it has no
            // row here. Its host's transcript log still records when it last wrote, which is
            // activity; without it those sessions could never be hibernated at all, and they
            // are the ones most likely to sit idle holding memory.
            let last_ts = session.map(|s| s.last_event_at).or_else(|| {
                noyce_pty::last_output_at(&record.session_id).map(chrono::DateTime::<Utc>::from)
            });
            let idle_seconds = last_ts
                .map(|t| now.signed_duration_since(t).num_seconds().max(0) as u64)
                .unwrap_or(0);

            let candidate = HibernateCandidate {
                // Only a session whose host process Noyce is still running is Noyce's to stop.
                is_managed: noyce_pty::is_pid_alive(record.host_pid),
                activity_known: last_ts.is_some(),
                already_hibernated: hibernated.contains_key(&root),
                is_working,
                waiting_for_approval,
                has_unsent_input,
                idle_seconds,
            };
            if noyce_core::hibernation::evaluate_idle_policy(&candidate, &settings)
                == HibernateDecision::Hibernate
            {
                let native_id = observed_native_id(&guard, &record);
                list.push((root, record, native_id));
            }
        }
        Some((settings, list))
    })
    .await
    else {
        return;
    };

    if !settings.enabled || candidates.is_empty() {
        return;
    }

    let _guard = crate::CONVERSATION_CONTROL.lock().await;
    for (root, record, native_id) in candidates {
        let freed_memory_bytes = measure_process_rss_bytes(record.child_pid);
        let (planning, agent_mode) = tokio::join!(
            noyce_pty::plan_mode(&record),
            noyce_pty::terminal_mode(&record)
        );
        crate::approvals::global().revoke(&record.session_id);
        if let Err(err) = stop_hosted(&record.session_id).await {
            tracing::warn!(
                session = %record.session_id,
                "hibernation skipped: the agent did not stop: {err}"
            );
            continue;
        }

        let saved = HibernatedSessionState {
            session_id: root.clone(),
            agent: record.agent,
            repo_path: record.repo_path,
            model: record.model,
            native_id,
            hibernated_at: Utc::now().to_rfc3339(),
            scrollback: String::new(),
            freed_memory_bytes,
            manual: false,
            planning,
            agent_mode,
        };
        let guard = db.lock().await;
        let mut map = load_hibernated(&guard);
        map.insert(root, saved);
        let _ = save_hibernated(&guard, &map);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::build_router;
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt as _;

    fn test_app() -> (axum::Router, Arc<Mutex<Database>>) {
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
        let app = build_router(AppState {
            db: Arc::clone(&db),
            bearer_token: "hib-token".to_owned(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });
        (app, db)
    }

    #[tokio::test]
    async fn hibernation_settings_api_persists_and_sanitizes() {
        let (app, _db) = test_app();

        let post = Request::builder()
            .method("POST")
            .uri("/api/v1/settings/hibernation")
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer hib-token")
            .header("Content-Type", "application/json")
            .body(Body::from(r#"{"enabled":true,"idle_minutes":60}"#))
            .expect("req");
        let res = app.clone().oneshot(post).await.expect("res");
        assert_eq!(res.status(), StatusCode::OK);

        let get = Request::builder()
            .uri("/api/v1/settings/hibernation")
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer hib-token")
            .body(Body::empty())
            .expect("req");
        let res = app.oneshot(get).await.expect("res");
        assert_eq!(res.status(), StatusCode::OK);
        let body = axum::body::to_bytes(res.into_body(), 4096)
            .await
            .expect("body");
        let parsed: HibernationSettings = serde_json::from_slice(&body).expect("json");
        assert!(parsed.enabled);
        assert_eq!(parsed.idle_minutes, 60);
    }

    #[tokio::test]
    async fn wake_missing_session_returns_actionable_error() {
        let (app, _db) = test_app();

        let wake = Request::builder()
            .method("POST")
            .uri("/api/v1/sessions/nonexistent/wake")
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer hib-token")
            .body(Body::empty())
            .expect("req");
        let res = app.oneshot(wake).await.expect("res");
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
        let body = axum::body::to_bytes(res.into_body(), 4096)
            .await
            .expect("body");
        let text = String::from_utf8_lossy(&body);
        assert!(text.contains("not hibernated"));
        assert!(text.contains("Refresh"));
    }

    fn state(id: &str, repo: &str) -> HibernatedSessionState {
        HibernatedSessionState {
            session_id: id.to_owned(),
            agent: "claude-code".to_owned(),
            repo_path: repo.to_owned(),
            model: None,
            native_id: Some("native-1".to_owned()),
            hibernated_at: Utc::now().to_rfc3339(),
            scrollback: String::new(),
            freed_memory_bytes: None,
            manual: true,
            planning: None,
            agent_mode: None,
        }
    }

    async fn post(app: &axum::Router, uri: &str, body: &str) -> (StatusCode, String) {
        let req = Request::builder()
            .method("POST")
            .uri(uri)
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer hib-token")
            .header("Content-Type", "application/json")
            .body(Body::from(body.to_owned()))
            .expect("req");
        let res = app.clone().oneshot(req).await.expect("res");
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), 8192)
            .await
            .expect("body");
        (status, String::from_utf8_lossy(&bytes).into_owned())
    }

    #[tokio::test]
    async fn wake_without_a_workspace_fails_and_keeps_the_hibernated_mark() {
        let (app, db) = test_app();
        {
            let guard = db.lock().await;
            let mut map = HashMap::new();
            map.insert("s1".to_owned(), state("s1", ""));
            save_hibernated(&guard, &map).expect("save");
        }
        let (status, text) = post(&app, "/api/v1/sessions/s1/wake", "").await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(text.contains("workspace folder is unknown"), "{text}");
        assert!(text.contains("start a new chat"), "{text}");
        assert!(load_hibernated(&*db.lock().await).contains_key("s1"));
    }

    #[tokio::test]
    async fn wake_with_a_missing_folder_keeps_the_hibernated_mark() {
        let (app, db) = test_app();
        {
            let guard = db.lock().await;
            let mut map = HashMap::new();
            map.insert("s2".to_owned(), state("s2", "/definitely/not/here/noyce"));
            save_hibernated(&guard, &map).expect("save");
        }
        let (status, text) = post(&app, "/api/v1/sessions/s2/wake", "").await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(text.contains("missing or unavailable"), "{text}");
        assert!(load_hibernated(&*db.lock().await).contains_key("s2"));
    }

    #[tokio::test]
    async fn queued_delivery_wakes_only_hibernated_chats_and_reports_failures() {
        let (_app, db) = test_app();
        assert_eq!(wake_for_queue_locked(&db, "awake").await, Ok(false));
        {
            let guard = db.lock().await;
            let mut map = HashMap::new();
            map.insert("q1".to_owned(), state("q1", "/definitely/not/here/noyce"));
            save_hibernated(&guard, &map).expect("save");
        }
        let error = wake_for_queue_locked(&db, "q1")
            .await
            .expect_err("missing folder");
        assert!(error.contains("missing or unavailable"), "{error}");
        assert!(load_hibernated(&*db.lock().await).contains_key("q1"));
    }

    #[tokio::test]
    async fn hibernating_an_unhosted_session_is_refused() {
        let (app, db) = test_app();
        db.lock()
            .await
            .save_conversation_launch("s3", "claude-code", "/tmp", None)
            .expect("launch");
        let (status, text) = post(&app, "/api/v1/sessions/s3/hibernate", "{}").await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert!(text.contains("not running it"), "{text}");
        assert!(!load_hibernated(&*db.lock().await).contains_key("s3"));
    }

    #[tokio::test]
    async fn hibernating_with_unsent_input_is_refused() {
        let (app, db) = test_app();
        db.lock()
            .await
            .save_conversation_launch("s4", "claude-code", "/tmp", None)
            .expect("launch");
        let (status, text) = post(
            &app,
            "/api/v1/sessions/s4/hibernate",
            r#"{"has_unsent_input":true}"#,
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert!(text.contains("unsent input"), "{text}");
    }

    /// A terminal host never reports its agent's session id, so hibernating one saved none and
    /// waking it started a fresh agent with no history; manual hibernate also looked the chat up
    /// by its own id only, so a busy hosted chat looked idle and its turn was cut off.
    #[tokio::test]
    async fn a_terminal_host_keeps_its_agent_session_and_its_busy_row() {
        let (_app, db) = test_app();
        let guard = db.lock().await;
        guard
            .bind_conversation_host("host-1", "native-1")
            .expect("bind");
        let record = noyce_pty::SessionRecord {
            session_id: "host-1".into(),
            agent: "claude-code".into(),
            repo_path: "/tmp".into(),
            model: None,
            host_pid: 1,
            child_pid: 1,
            port: 1,
            token: "fixture".into(),
            started_at: Utc::now().to_rfc3339(),
            native_id: None,
            first_input_at: None,
        };
        assert_eq!(
            observed_native_id(&guard, &record).as_deref(),
            Some("native-1")
        );
        let rows = vec![noyce_core::Session {
            id: "native-1".into(),
            agent: noyce_core::AgentId::ClaudeCode,
            surface: noyce_core::Surface::Cli,
            project_id: "p".into(),
            parent_session_id: None,
            model: None,
            title: None,
            state: noyce_core::SessionState::Thinking,
            pid: None,
            started_at: Utc::now(),
            last_event_at: Utc::now(),
        }];
        let found = conversation_row(&guard, "host-1", Some(&record), &rows);
        assert_eq!(found.map(|s| s.id.as_str()), Some("native-1"));
        // Found through the conversation's aliases even when no host record is at hand.
        assert!(conversation_row(&guard, "host-1", None, &rows).is_some());
    }

    #[tokio::test]
    async fn forgetting_removes_only_the_named_entries() {
        let (_app, db) = test_app();
        let guard = db.lock().await;
        let mut map = HashMap::new();
        map.insert("a".to_owned(), state("a", "/tmp"));
        map.insert("b".to_owned(), state("b", "/tmp"));
        save_hibernated(&guard, &map).expect("save");
        forget_hibernated(&guard, &["a", "zzz"]);
        let left = load_hibernated(&guard);
        assert!(!left.contains_key("a"));
        assert!(left.contains_key("b"));
    }

    /// A hibernated chat later resumed by a queued message kept its mark, and the next typed
    /// message woke a second agent under the old id that the chat could not see (2026-12-04).
    #[tokio::test]
    async fn a_chat_running_in_another_host_drops_its_stale_mark_instead_of_waking_again() {
        const CHILD: &str = "NOYCE_STALE_HIBERNATION_TEST";
        if std::env::var_os(CHILD).is_none() {
            let home = tempfile::tempdir().expect("isolated home");
            let status = std::process::Command::new(std::env::current_exe().expect("test binary"))
                .args(["--exact", "hibernation::tests::a_chat_running_in_another_host_drops_its_stale_mark_instead_of_waking_again", "--nocapture"])
                .env(CHILD, "1")
                .env("NOYCE_HOME", home.path())
                .status()
                .expect("isolated process");
            assert!(status.success());
            return;
        }
        let (app, db) = test_app();
        let repo = tempfile::tempdir().expect("repo");
        let repo_path = repo.path().to_string_lossy().into_owned();
        noyce_pty::save_session_record(&noyce_pty::SessionRecord {
            session_id: "resume-1".into(),
            agent: "codex".into(),
            repo_path: repo_path.clone(),
            model: None,
            host_pid: std::process::id(),
            child_pid: std::process::id(),
            port: 1,
            token: "fixture".into(),
            started_at: Utc::now().to_rfc3339(),
            native_id: Some("codex:native-1".into()),
            first_input_at: None,
        })
        .expect("live host record");
        {
            let guard = db.lock().await;
            guard
                .reattach_conversation("chat-1", "resume-1", Some("codex:native-1"))
                .expect("member");
            guard
                .save_conversation_launch("resume-1", "codex", &repo_path, None)
                .expect("launch");
            let mut map = HashMap::new();
            map.insert("chat-1".to_owned(), state("chat-1", &repo_path));
            map.insert("chat-2".to_owned(), state("chat-2", &repo_path));
            save_hibernated(&guard, &map).expect("save");
        }
        assert!(matches!(wake_for_prompt(&db, "chat-1").await, Ok(None)));
        assert!(!load_hibernated(&*db.lock().await).contains_key("chat-1"));

        // The Wake button agrees: nothing new starts and the badge goes.
        {
            let guard = db.lock().await;
            let mut map = load_hibernated(&guard);
            map.insert("chat-1".to_owned(), state("chat-1", &repo_path));
            save_hibernated(&guard, &map).expect("save");
        }
        let (status, _) = post(&app, "/api/v1/sessions/chat-1/wake", "").await;
        assert_eq!(status, StatusCode::OK);
        let left = load_hibernated(&*db.lock().await);
        assert!(!left.contains_key("chat-1"));
        assert!(left.contains_key("chat-2"), "other chats keep their mark");
        assert_eq!(noyce_pty::list_active_sessions().len(), 1, "no second host");
    }

    #[tokio::test]
    async fn wake_for_prompt_ignores_awake_chats() {
        let (_app, db) = test_app();
        assert!(matches!(wake_for_prompt(&db, "nope").await, Ok(None)));
    }
}

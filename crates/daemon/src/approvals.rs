//! Tool approvals answered from the console or a paired phone (`SPEC §3.10`, ADR 0032).
//!
//! A Claude Code `PermissionRequest` hook forwards the prompt here over the loopback API.
//! The daemon holds it only while someone can answer (a paired phone is reachable or the
//! console is open). Any failure, timeout or missing audience leaves the agent's own
//! prompt in charge; nothing is ever allowed by default.

use crate::api::{AppState, validate_auth};
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Json},
};
use gnomcode_core::approval::{
    Applied, Approval, ApprovalBook, CreateError, DecideError, Decider, Decision, Grant, HOLD_SECS,
    NewApproval, Scope, State as ApprovalState,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::{
    Mutex, OnceLock, PoisonError,
    atomic::{AtomicU64, Ordering},
};
use std::time::Duration;

/// Seconds after the console last asked for approvals during which it counts as watching.
const CONSOLE_WATCH_SECS: u64 = 15;

/// What a waiting hook gets back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Allowed once.
    Allow,
    /// Exact provider-native session choice selected by the user.
    AllowForProviderSession,
    /// Denied.
    Deny,
    /// No decision: the agent's own prompt decides.
    NoDecision,
}

/// Process-wide set of pending approvals.
#[derive(Default)]
pub struct Approvals {
    book: Mutex<ApprovalBook>,
    changed: tokio::sync::Notify,
    console_seen: AtomicU64,
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// The registry shared by the HTTP handlers and Remote.
pub fn global() -> &'static Approvals {
    static REGISTRY: OnceLock<Approvals> = OnceLock::new();
    REGISTRY.get_or_init(Approvals::default)
}

impl Approvals {
    pub(crate) fn state(&self, id: &str) -> Option<ApprovalState> {
        self.book().state(id, now())
    }
    fn book(&self) -> std::sync::MutexGuard<'_, ApprovalBook> {
        self.book.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Adds a pending request that stops waiting after `hold_secs`.
    ///
    /// # Errors
    /// [`CreateError::Rejected`] when too many are pending or the random id cannot be made.
    pub fn create(
        &self,
        agent: &str,
        session_id: &str,
        tool: &str,
        summary: &str,
        hold_secs: u64,
    ) -> Result<Approval, CreateError> {
        self.create_scoped(agent, session_id, tool, summary, hold_secs, None)
    }

    /// Creates a request with an optional explicitly offered provider scope.
    pub(crate) fn create_scoped(
        &self,
        agent: &str,
        session_id: &str,
        tool: &str,
        summary: &str,
        hold_secs: u64,
        native_session_scope: Option<&str>,
    ) -> Result<Approval, CreateError> {
        let mut bytes = [0_u8; 16];
        getrandom::fill(&mut bytes).map_err(|_| CreateError::Rejected)?;
        let id = crate::remote_trust::hex(&bytes);
        let created = self.book().create(
            &NewApproval {
                id: &id,
                agent,
                session_id,
                tool,
                summary,
                native_session_scope,
            },
            now(),
            hold_secs,
        )?;
        self.changed.notify_waiters();
        Ok(created)
    }

    /// Records a decision for the exact request id.
    ///
    /// # Errors
    /// See [`DecideError`].
    pub fn decide(
        &self,
        id: &str,
        decision: Decision,
        by: Decider,
    ) -> Result<Applied, DecideError> {
        let result = self.book().decide(id, decision, by, now());
        if matches!(result, Ok(Applied::Recorded)) {
            tracing::info!(?decision, ?by, "approval decided");
        }
        self.changed.notify_waiters();
        result
    }

    /// Makes an allowed request a standing grant for its session (console only, in memory).
    pub fn grant(&self, id: &str, scope: Scope) -> Option<Grant> {
        let grant = self.book().grant(id, scope, now());
        if let Some(grant) = &grant {
            tracing::info!(
                agent = %grant.agent,
                all_tools = grant.tool.is_none(),
                "session approval grant recorded"
            );
        }
        grant
    }

    fn decide_provider_session(&self, id: &str, by: Decider) -> Result<Applied, DecideError> {
        let result = self.book().decide_provider_session(id, by, now());
        self.changed.notify_waiters();
        result
    }

    /// Whether a standing grant already covers this tool in this session.
    #[must_use]
    pub fn granted(&self, session_id: &str, tool: &str) -> bool {
        self.book().granted(session_id, tool)
    }

    /// Ends the standing grants of a session (it stopped, or the person revoked them).
    pub fn revoke(&self, session_id: &str) -> bool {
        self.book().revoke(session_id)
    }

    /// Standing grants.
    #[must_use]
    pub fn grants(&self) -> Vec<Grant> {
        self.book().grants(now()).to_vec()
    }

    /// Marks a pending request cancelled because the agent stopped waiting.
    pub fn cancel(&self, id: &str) {
        self.book().cancel(id, now());
        self.changed.notify_waiters();
    }

    /// Requests still waiting.
    #[must_use]
    pub fn pending(&self) -> Vec<Approval> {
        self.book().pending(now())
    }

    /// Notes that the console asked for approvals, so it counts as an audience.
    pub fn touch_console(&self) {
        self.console_seen.store(now(), Ordering::Relaxed);
    }

    /// Whether the console is open and polling.
    #[must_use]
    pub fn console_watching(&self) -> bool {
        let seen = self.console_seen.load(Ordering::Relaxed);
        seen != 0 && now().saturating_sub(seen) <= CONSOLE_WATCH_SECS
    }

    fn has_pending_for(&self, session_id: &str) -> bool {
        self.pending()
            .iter()
            .any(|item| item.session_id == session_id)
    }

    /// Waits until the request is decided, expires or is cancelled.
    pub async fn wait(&self, id: &str) -> Outcome {
        loop {
            let notified = self.changed.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            match self.book().state(id, now()) {
                Some(ApprovalState::Allowed) => return Outcome::Allow,
                Some(ApprovalState::AllowedForProviderSession) => {
                    return Outcome::AllowForProviderSession;
                }
                Some(ApprovalState::Denied) => return Outcome::Deny,
                Some(ApprovalState::Pending) => {}
                _ => return Outcome::NoDecision,
            }
            tokio::select! {
                () = &mut notified => {}
                () = tokio::time::sleep(Duration::from_millis(250)) => {}
            }
        }
    }
}

/// Cancels a still-pending request when a waiting hook disconnects (the agent was answered
/// natively, or the session ended).
struct CancelOnDrop(String);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        global().cancel(&self.0);
    }
}

/// Request body from the hook.
#[derive(Debug, Deserialize)]
pub struct CreateBody {
    /// Agent slug.
    pub agent: String,
    /// Agent-native session id.
    pub session_id: String,
    /// Tool name.
    pub tool: String,
    /// Summary already redacted by the hook; redacted again on entry.
    pub summary: String,
    /// Exact native command scope displayed before session approval.
    pub native_session_scope: Option<String>,
}

/// Resolves the daemon-owned workspace identity; aliases and symlinks share one grant.
pub(crate) fn project_path(db: &gnomcode_store::Database, session_id: &str) -> Option<String> {
    crate::workspace_files::resolve_session_workspace(db, session_id)
        .ok()?
        .canonicalize()
        .ok()?
        .to_str()
        .map(str::to_owned)
}

fn approval_project_path(
    db: &gnomcode_store::Database,
    agent: &str,
    session_id: &str,
) -> Option<String> {
    let agent = gnomcode_core::canonical_agent(agent);
    let prefix = format!("{agent}:");
    let id = if session_id.starts_with(&prefix) {
        session_id.to_owned()
    } else {
        format!("{prefix}{session_id}")
    };
    project_path(db, &id).or_else(|| project_path(db, session_id))
}

/// Checks persistent project coverage without ever answering permission escalation.
pub(crate) async fn project_trusted(
    db: &std::sync::Arc<tokio::sync::Mutex<gnomcode_store::Database>>,
    session_id: &str,
    agent: &str,
    tool: &str,
) -> bool {
    if tool == gnomcode_core::approval::ESCALATION_TOOL {
        return false;
    }
    let db = std::sync::Arc::clone(db);
    let session_id = session_id.to_owned();
    let agent = agent.to_owned();
    tokio::task::spawn_blocking(move || {
        let guard = db.blocking_lock();
        let Some(path) = approval_project_path(&guard, &agent, &session_id) else {
            return false;
        };
        guard
            .trusted_projects()
            .is_ok_and(|paths| paths.contains(&path))
    })
    .await
    .unwrap_or(false)
}

/// Explicitly remembers the current conversation workspace, never a supplied path.
pub(crate) async fn trust_project_handler(
    headers: HeaderMap,
    Path(session_id): Path<String>,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let path = tokio::task::spawn_blocking(move || {
        let guard = state.db.blocking_lock();
        let path = project_path(&guard, &session_id).ok_or(StatusCode::CONFLICT)?;
        guard
            .set_project_trusted(&path, true)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        Ok::<_, StatusCode>(path)
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)??;
    Ok(Json(json!({"ok": true, "path": path})))
}

/// Revokes a remembered project without changing agent configuration.
pub(crate) async fn revoke_project_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(body): Json<Value>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let path = body
        .get("path")
        .and_then(Value::as_str)
        .filter(|p| !p.is_empty() && p.len() <= 32768)
        .ok_or(StatusCode::BAD_REQUEST)?
        .to_owned();
    tokio::task::spawn_blocking(move || state.db.blocking_lock().set_project_trusted(&path, false))
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(json!({"ok": true})))
}

/// `POST /api/v1/approvals`: records a request and says whether the hook should wait.
pub(crate) async fn create_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(body): Json<CreateBody>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let registry = global();
    // A standing grant needs nobody watching: the person already answered for this session.
    let project_granted =
        project_trusted(&state.db, &body.session_id, &body.agent, &body.tool).await;
    let granted = project_granted || registry.granted(&body.session_id, &body.tool);
    if !(granted || registry.console_watching() || state.remote.reachable().await) {
        return Ok(Json(json!({"hold": false, "reason": "no_listener"})));
    }
    let Ok(approval) = registry.create_scoped(
        &body.agent,
        &body.session_id,
        &body.tool,
        &body.summary,
        HOLD_SECS,
        body.native_session_scope.as_deref(),
    ) else {
        return Ok(Json(json!({"hold": false, "reason": "busy"})));
    };
    if project_granted {
        let _ = registry.decide(&approval.id, Decision::Allow, Decider::Console);
    }
    if !project_granted && approval.state == ApprovalState::Pending {
        // Notification I/O must not delay the hook's short hold response.
        let db = state.db.clone();
        let held = approval.clone();
        tokio::spawn(async move {
            crate::automation::notify_held_approval(&db, &held.agent, &held.session_id).await;
        });
    }
    Ok(Json(
        json!({"hold": true, "id": approval.id, "wait_secs": HOLD_SECS}),
    ))
}

/// `GET /api/v1/approvals/{id}/wait`: holds until a decision, expiry or disconnect.
pub(crate) async fn wait_handler(
    headers: HeaderMap,
    Path(id): Path<String>,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let _cancel = CancelOnDrop(id.clone());
    let outcome = match global().wait(&id).await {
        Outcome::Allow => "allow",
        Outcome::AllowForProviderSession => "allow_provider_session",
        Outcome::Deny => "deny",
        Outcome::NoDecision => "none",
    };
    Ok(Json(json!({"outcome": outcome})))
}

/// `GET /api/v1/approvals`: pending requests for the console.
pub(crate) async fn list_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    global().touch_console();
    let db = state.db.clone();
    let projects = tokio::task::spawn_blocking(move || db.blocking_lock().trusted_projects())
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(
        json!({"items": global().pending(), "grants": global().grants(), "projects": projects}),
    ))
}

/// `DELETE /api/v1/approvals/grants/{session_id}`: ends a session's standing grants.
pub(crate) async fn revoke_grants_handler(
    headers: HeaderMap,
    Path(session_id): Path<String>,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    Ok(Json(
        json!({"ok": true, "revoked": global().revoke(&session_id)}),
    ))
}

/// Decision body from the console.
#[derive(Debug, Deserialize)]
pub struct DecisionBody {
    /// `allow` or `deny`.
    pub decision: String,
    /// `once` (default), `tool` or `session`: how far an allow reaches.
    #[serde(default)]
    pub scope: Option<String>,
}

/// `POST /api/v1/approvals/{id}/decision`.
pub(crate) async fn decision_handler(
    headers: HeaderMap,
    Path(id): Path<String>,
    State(state): State<AppState>,
    Json(body): Json<DecisionBody>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let decision = Decision::parse(&body.decision).ok_or(StatusCode::BAD_REQUEST)?;
    if body.scope.as_deref() == Some("provider_session") {
        if decision != Decision::Allow {
            return Err(StatusCode::BAD_REQUEST);
        }
        return global()
            .decide_provider_session(&id, Decider::Console)
            .map(|applied| Json(json!({"ok":true,"repeated":applied == Applied::Repeated})))
            .map_err(|error| match error {
                DecideError::NotFound => StatusCode::NOT_FOUND,
                DecideError::Conflict => StatusCode::CONFLICT,
                DecideError::Gone => StatusCode::GONE,
            });
    }
    let project = body.scope.as_deref() == Some("project");
    let scope = match body.scope.as_deref() {
        Some("project") => Scope::Session,
        None => Scope::Once,
        Some(value) => Scope::parse(value).ok_or(StatusCode::BAD_REQUEST)?,
    };
    if scope != Scope::Once && decision != Decision::Allow {
        return Err(StatusCode::BAD_REQUEST);
    }
    if project {
        let db = state.db.clone();
        let applied = tokio::task::spawn_blocking(move || {
            let guard = db.blocking_lock();
            let mut book = global().book();
            let decided_at = now();
            let approval = book
                .pending(decided_at)
                .into_iter()
                .find(|item| item.id == id)
                .ok_or(StatusCode::NOT_FOUND)?;
            if approval.tool == gnomcode_core::approval::ESCALATION_TOOL {
                return Err(StatusCode::BAD_REQUEST);
            }
            let path = approval_project_path(&guard, &approval.agent, &approval.session_id)
                .ok_or(StatusCode::CONFLICT)?;
            guard
                .set_project_trusted(&path, true)
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
            book.decide(&id, decision, Decider::Console, decided_at)
                .map_err(|_| StatusCode::CONFLICT)
        })
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)??;
        global().changed.notify_waiters();
        return Ok(Json(
            json!({"ok": true, "repeated": applied == Applied::Repeated, "grant": null}),
        ));
    }
    match global().decide(&id, decision, Decider::Console) {
        Ok(applied) => {
            // Only the local console may widen an allow; a phone answer is always one call.
            let grant = (decision == Decision::Allow && !project)
                .then(|| global().grant(&id, scope))
                .flatten();
            Ok(Json(json!({
                "ok": true,
                "repeated": applied == Applied::Repeated,
                "grant": grant,
            })))
        }
        Err(DecideError::NotFound) => Err(StatusCode::NOT_FOUND),
        Err(DecideError::Conflict) => Err(StatusCode::CONFLICT),
        Err(DecideError::Gone) => Err(StatusCode::GONE),
    }
}

/// Body for a `Notification` hook with a permission prompt.
#[derive(Debug, Deserialize)]
pub struct NotifyBody {
    /// Agent-native session id.
    pub session_id: String,
}

/// `POST /api/v1/approvals/notify`: detection only. A permission prompt that nobody could
/// answer from here still produces the generic "needs approval" notice.
pub(crate) async fn notify_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(body): Json<NotifyBody>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    if !global().has_pending_for(&body.session_id) {
        let minute = now() / 60;
        let session: String = body.session_id.chars().take(64).collect();
        crate::automation::notice(
            &state.db,
            &format!("approval-prompt:{session}:{minute}"),
            "",
            "Agent needs approval. Review it on your laptop.",
        )
        .await;
    }
    Ok(Json(json!({"ok": true})))
}

/// Remote requests `approvals` (list) and `approval` (decide), already inside the E2EE channel.
pub(crate) fn remote_command(request: &Value) -> Value {
    let registry = global();
    match request.get("type").and_then(Value::as_str) {
        Some("approvals") => json!({"type": "approvals", "items": registry.pending()}),
        Some("approval") => {
            let id = request
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let Some(decision) = request
                .get("decision")
                .and_then(Value::as_str)
                .and_then(Decision::parse)
            else {
                return json!({"type": "error", "message": "Choose approve or deny."});
            };
            let applied = if request["scope"] == "provider_session" {
                if decision != Decision::Allow {
                    return json!({"type":"error","message":"Only an allow can apply to the provider session."});
                }
                registry.decide_provider_session(id, Decider::Phone)
            } else {
                registry.decide(id, decision, Decider::Phone)
            };
            match applied {
                Ok(applied) => json!({
                    "type": "approval_ack",
                    "id": id,
                    "decision": decision,
                    "repeated": applied == Applied::Repeated,
                }),
                Err(DecideError::NotFound) => {
                    json!({"type": "error", "message": "That approval is no longer waiting."})
                }
                Err(DecideError::Conflict) => {
                    json!({"type": "error", "message": "That approval was already answered differently."})
                }
                Err(DecideError::Gone) => {
                    json!({"type": "error", "message": "That approval expired. Answer it on your laptop."})
                }
            }
        }
        _ => json!({"type": "error", "message": "Unknown request"}),
    }
}

/// Hook-side client. Plain `std` sockets: no runtime, no dependency, hard time limits.
pub mod client {
    use serde_json::Value;
    use std::io::{Read, Write};
    use std::net::{Ipv4Addr, SocketAddr, TcpStream};
    use std::time::Duration;

    /// Connect budget for the hook (SPEC invariant 3).
    pub const CONNECT_BUDGET: Duration = Duration::from_millis(50);
    /// Budget for the daemon to answer a short request.
    pub const REPLY_BUDGET: Duration = Duration::from_millis(500);

    /// Where the running daemon listens.
    #[derive(Debug, Clone)]
    pub struct Endpoint {
        /// Loopback port.
        pub port: u16,
        /// Bearer token.
        pub token: String,
    }

    impl Endpoint {
        /// Reads `daemon.json`; `None` when the daemon is not running.
        #[must_use]
        pub fn from_daemon_info() -> Option<Self> {
            crate::read_daemon_info().map(|info| Self {
                port: info.port,
                token: info.token,
            })
        }
    }

    /// Sends one request and returns the JSON reply.
    ///
    /// `None` on any failure: no daemon, refused or slow connect, timeout, non-200 reply or
    /// unreadable body. Callers treat `None` as "no decision" and fall through.
    #[must_use]
    pub fn call(
        endpoint: &Endpoint,
        method: &str,
        path: &str,
        body: Option<&Value>,
        read_timeout: Duration,
    ) -> Option<Value> {
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, endpoint.port));
        let mut stream = TcpStream::connect_timeout(&address, CONNECT_BUDGET).ok()?;
        stream.set_write_timeout(Some(REPLY_BUDGET)).ok()?;
        stream.set_read_timeout(Some(read_timeout)).ok()?;
        let payload = body.map(Value::to_string).unwrap_or_default();
        let request = format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
            endpoint.port,
            endpoint.token,
            payload.len()
        );
        stream.write_all(request.as_bytes()).ok()?;
        let mut raw = Vec::new();
        stream.take(64 * 1024).read_to_end(&mut raw).ok()?;
        let text = String::from_utf8(raw).ok()?;
        let (head, rest) = text.split_once("\r\n\r\n")?;
        let status_line = head.lines().next()?;
        if status_line.split_whitespace().nth(1) != Some("200") {
            return None;
        }
        serde_json::from_str(rest.trim()).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::approvals::client::{Endpoint, call};
    use axum::{body::Body, http::Request};
    use gnomcode_store::Database;
    use std::sync::Arc;
    use tokio::sync::Mutex as AsyncMutex;
    use tower::ServiceExt as _;

    #[tokio::test]
    async fn project_scope_is_recognized_before_looking_up_approval() {
        let app = crate::api::build_router(state());
        let response = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/approvals/missing-project1/decision")
                    .header("host", "127.0.0.1")
                    .header("authorization", "Bearer approval-test-token")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"decision":"allow","scope":"project"}"#))
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn project_trust_covers_future_native_ids_but_not_other_folders_or_permissions() {
        let state = state();
        let folder = tempfile::tempdir().expect("workspace");
        let other = tempfile::tempdir().expect("other workspace");
        {
            let db = state.db.lock().await;
            for id in ["codex:project-old", "codex:project-future"] {
                db.save_conversation_launch(
                    id,
                    "codex",
                    folder.path().to_str().expect("path"),
                    None,
                )
                .expect("launch");
            }
            db.save_conversation_launch(
                "codex:other-project",
                "codex",
                other.path().to_str().expect("path"),
                None,
            )
            .expect("launch");
        }
        let app = crate::api::build_router(state.clone());
        let request = |method: &str, uri: &str, body: Value| {
            Request::builder()
                .method(method)
                .uri(uri)
                .header("host", "127.0.0.1")
                .header("authorization", "Bearer approval-test-token")
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .expect("request")
        };
        let response = app
            .clone()
            .oneshot(request(
                "POST",
                "/api/v1/sessions/codex:project-old/trust-project",
                json!({}),
            ))
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::OK);
        assert!(project_trusted(&state.db, "project-future", "codex", "Bash").await);
        assert!(!project_trusted(&state.db, "other-project", "codex", "Bash").await);
        assert!(!project_trusted(&state.db, "project-future", "codex", "Permissions").await);
        assert!(!project_trusted(&state.db, "missing", "codex", "Bash").await);
        let response = app.clone().oneshot(request("POST", "/api/v1/approvals", json!({"agent":"codex","session_id":"project-future","tool":"Edit","summary":"test"}))).await.expect("response");
        let bytes = axum::body::to_bytes(response.into_body(), 8192)
            .await
            .expect("body");
        let reply: Value = serde_json::from_slice(&bytes).expect("json");
        let id = reply["id"].as_str().expect("id");
        assert_eq!(global().wait(id).await, Outcome::Allow);
        let path = folder
            .path()
            .canonicalize()
            .expect("canonical")
            .to_str()
            .expect("path")
            .to_owned();
        let response = app
            .oneshot(request(
                "DELETE",
                "/api/v1/approvals/projects",
                json!({"path":path}),
            ))
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::OK);
        assert!(!project_trusted(&state.db, "project-future", "codex", "Bash").await);
    }

    fn state() -> AppState {
        AppState {
            db: Arc::new(AsyncMutex::new(
                Database::open_in_memory().expect("database"),
            )),
            bearer_token: "approval-test-token".to_owned(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        }
    }

    async fn serve(state: AppState) -> Endpoint {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let token = state.bearer_token.clone();
        let router = crate::api::build_router(state);
        tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        Endpoint { port, token }
    }

    #[tokio::test]
    async fn held_approvals_queue_redacted_alerts_for_all_protocol_agents() {
        if std::env::var_os("GNOMCODE_TEST_APPROVAL_ALERTS").is_none() {
            let home = tempfile::tempdir().expect("isolated home");
            let output = std::process::Command::new(
                std::env::current_exe().expect("test executable"),
            )
            .args([
                "--exact",
                "approvals::tests::held_approvals_queue_redacted_alerts_for_all_protocol_agents",
            ])
            .env("GNOMCODE_HOME", home.path())
            .env("GNOMCODE_TEST_APPROVAL_ALERTS", "1")
            .output()
            .expect("isolated alerts test");
            assert!(
                output.status.success(),
                "{} {}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        }
        let state = state();
        let db = state.db.clone();
        let router = crate::api::build_router(state);
        global().touch_console();
        for agent in ["claude-code", "codex", "antigravity"] {
            let response = router.clone().oneshot(Request::builder().method("POST")
                .uri("/api/v1/approvals").header("Host", "127.0.0.1")
                .header("Authorization", "Bearer approval-test-token").header("Content-Type", "application/json")
                .body(Body::from(json!({"agent":agent,"session_id":format!("alert-{agent}"),"tool":"Bash","summary":"PRIVATE_TOOL_SUMMARY_1234"}).to_string())).expect("request"))
                .await.expect("response");
            assert_eq!(response.status(), StatusCode::OK);
        }
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                let notices = db
                    .lock()
                    .await
                    .pending_push_notices_with_meta()
                    .expect("push notices");
                let alerts: Vec<_> = notices
                    .iter()
                    .filter_map(|notice| notice.payload.as_ref())
                    .collect();
                if alerts.len() == 3 {
                    for payload in alerts {
                        assert_eq!(
                            payload.event,
                            gnomcode_core::notifications::NotificationEventKind::ApprovalWaiting
                        );
                        let serialized = serde_json::to_string(payload).expect("payload");
                        assert!(!serialized.contains("PRIVATE_TOOL_SUMMARY_1234"));
                        assert!(!serialized.contains("Bash"));
                        assert_eq!(
                            serde_json::to_value(payload)
                                .expect("payload")
                                .as_object()
                                .expect("object")
                                .len(),
                            3
                        );
                    }
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("each held provider approval must queue a redacted push payload");
        crate::automation::notify_held_approval(&db, "claude-code", "alert-claude-code").await;
        assert_eq!(
            db.lock()
                .await
                .pending_push_notices_with_meta()
                .expect("push notices")
                .len(),
            3
        );
    }

    #[tokio::test]
    async fn decision_flow_is_single_use_and_rejects_wrong_ids() {
        let registry = Approvals::default();
        let item = registry
            .create("claude-code", "s", "Bash", "ls", 30)
            .expect("create");
        assert_eq!(
            registry.decide("0123456789abcdef", Decision::Allow, Decider::Phone),
            Err(DecideError::NotFound)
        );
        assert_eq!(registry.pending().len(), 1);
        assert_eq!(
            registry.decide(&item.id, Decision::Deny, Decider::Console),
            Ok(Applied::Recorded)
        );
        assert_eq!(
            registry.decide(&item.id, Decision::Allow, Decider::Phone),
            Err(DecideError::Conflict)
        );
        assert_eq!(registry.wait(&item.id).await, Outcome::Deny);
    }

    #[tokio::test]
    async fn wait_resolves_on_decision_and_expires_to_no_decision() {
        let registry = Arc::new(Approvals::default());
        let item = registry
            .create("claude-code", "s", "Bash", "ls", 30)
            .expect("create");
        let waiting = tokio::spawn({
            let registry = registry.clone();
            let id = item.id.clone();
            async move { registry.wait(&id).await }
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        registry
            .decide(&item.id, Decision::Allow, Decider::Phone)
            .expect("decide");
        assert_eq!(waiting.await.expect("join"), Outcome::Allow);

        let short = registry
            .create("claude-code", "s", "Bash", "ls", 1)
            .expect("create");
        let started = std::time::Instant::now();
        assert_eq!(registry.wait(&short.id).await, Outcome::NoDecision);
        assert!(started.elapsed() < Duration::from_secs(4));
        assert_eq!(
            registry.decide(&short.id, Decision::Allow, Decider::Phone),
            Err(DecideError::Gone)
        );
    }

    #[tokio::test]
    async fn http_requires_auth_and_maps_decision_errors() {
        let app = crate::api::build_router(state());
        let request = |method: &str, uri: &str, auth: &str, body: &str| {
            Request::builder()
                .method(method)
                .uri(uri)
                .header("host", "127.0.0.1:41738")
                .header("authorization", auth)
                .header("content-type", "application/json")
                .body(Body::from(body.to_owned()))
                .expect("request")
        };
        let unauthorized = app
            .clone()
            .oneshot(request("GET", "/api/v1/approvals", "Bearer wrong", ""))
            .await
            .expect("response");
        assert_eq!(unauthorized.status(), StatusCode::UNAUTHORIZED);
        let missing = app
            .clone()
            .oneshot(request(
                "POST",
                "/api/v1/approvals/ffffffffffffffff/decision",
                "Bearer approval-test-token",
                r#"{"decision":"allow"}"#,
            ))
            .await
            .expect("response");
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
        let invalid = app
            .oneshot(request(
                "POST",
                "/api/v1/approvals/ffffffffffffffff/decision",
                "Bearer approval-test-token",
                r#"{"decision":"always"}"#,
            ))
            .await
            .expect("response");
        assert_eq!(invalid.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn hook_round_trip_over_loopback_then_disconnect_cancels() {
        let endpoint = serve(state()).await;
        let create = |endpoint: Endpoint| {
            tokio::task::spawn_blocking(move || {
                call(
                    &endpoint,
                    "POST",
                    "/api/v1/approvals",
                    Some(
                        &json!({"agent":"claude-code","session_id":"sess-e2e","tool":"Bash","summary":"echo hi"}),
                    ),
                    Duration::from_secs(2),
                )
            })
        };
        // Nobody is watching: the hook is told not to wait.
        let reply = create(endpoint.clone())
            .await
            .expect("join")
            .expect("reply");
        assert_eq!(reply["hold"], false);

        // The console polls, so it counts as an audience.
        let poll = {
            let endpoint = endpoint.clone();
            tokio::task::spawn_blocking(move || {
                call(
                    &endpoint,
                    "GET",
                    "/api/v1/approvals",
                    None,
                    Duration::from_secs(2),
                )
            })
        };
        poll.await.expect("join").expect("list");
        let reply = create(endpoint.clone())
            .await
            .expect("join")
            .expect("reply");
        assert_eq!(reply["hold"], true);
        let id = reply["id"].as_str().expect("id").to_owned();

        let waiter = {
            let (endpoint, id) = (endpoint.clone(), id.clone());
            tokio::task::spawn_blocking(move || {
                call(
                    &endpoint,
                    "GET",
                    &format!("/api/v1/approvals/{id}/wait"),
                    None,
                    Duration::from_secs(10),
                )
            })
        };
        tokio::time::sleep(Duration::from_millis(300)).await;
        let decided = {
            let (endpoint, id) = (endpoint.clone(), id.clone());
            tokio::task::spawn_blocking(move || {
                call(
                    &endpoint,
                    "POST",
                    &format!("/api/v1/approvals/{id}/decision"),
                    Some(&json!({"decision":"allow"})),
                    Duration::from_secs(2),
                )
            })
        };
        assert_eq!(decided.await.expect("join").expect("decision")["ok"], true);
        assert_eq!(
            waiter.await.expect("join").expect("wait")["outcome"],
            "allow"
        );

        // A hook that disconnects while waiting cancels its request.
        let reply = create(endpoint.clone())
            .await
            .expect("join")
            .expect("reply");
        let id = reply["id"].as_str().expect("id").to_owned();
        let abandoned = {
            let (endpoint, id) = (endpoint.clone(), id.clone());
            tokio::task::spawn_blocking(move || {
                call(
                    &endpoint,
                    "GET",
                    &format!("/api/v1/approvals/{id}/wait"),
                    None,
                    Duration::from_millis(300),
                )
            })
        };
        assert!(abandoned.await.expect("join").is_none());
        let mut cancelled = false;
        for _ in 0..40 {
            if !global().pending().iter().any(|item| item.id == id) {
                cancelled = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(cancelled, "disconnected hook must cancel its request");
    }

    #[test]
    fn hook_client_fails_open_fast_without_a_daemon() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        drop(listener);
        let started = std::time::Instant::now();
        let reply = call(
            &Endpoint {
                port,
                token: "x".into(),
            },
            "POST",
            "/api/v1/approvals",
            Some(&json!({})),
            Duration::from_secs(2),
        );
        assert!(reply.is_none());
        assert!(started.elapsed() < Duration::from_millis(500));
    }

    #[test]
    fn hook_client_gives_up_on_a_daemon_that_never_answers() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let started = std::time::Instant::now();
        let reply = call(
            &Endpoint {
                port,
                token: "x".into(),
            },
            "POST",
            "/api/v1/approvals",
            Some(&json!({})),
            Duration::from_millis(300),
        );
        assert!(reply.is_none());
        assert!(started.elapsed() < Duration::from_secs(2));
        drop(listener);
    }

    #[test]
    fn remote_requests_list_decide_and_reject() {
        let item = global()
            .create("claude-code", "remote-test", "Bash", "ls", 30)
            .expect("create");
        let listed = remote_command(&json!({"type": "approvals"}));
        assert!(
            listed["items"]
                .as_array()
                .expect("items")
                .iter()
                .any(|entry| entry["id"] == item.id.as_str())
        );
        let wrong =
            remote_command(&json!({"type":"approval","id":"nope-nope","decision":"approve"}));
        assert_eq!(wrong["type"], "error");
        let bad = remote_command(&json!({"type":"approval","id":item.id,"decision":"always"}));
        assert_eq!(bad["type"], "error");
        let ack = remote_command(&json!({"type":"approval","id":item.id,"decision":"deny"}));
        assert_eq!(ack["type"], "approval_ack");
        let again = remote_command(&json!({"type":"approval","id":item.id,"decision":"deny"}));
        assert_eq!(again["repeated"], true);
        let flipped = remote_command(&json!({"type":"approval","id":item.id,"decision":"approve"}));
        assert_eq!(flipped["type"], "error");
    }
}

#[cfg(test)]
mod provider_scope_tests {
    use super::*;

    #[tokio::test]
    async fn provider_session_decision_is_explicit_and_bound_to_one_request() {
        let registry = Approvals::default();
        let regular = registry
            .create("codex", "host", "Bash", "git status", 90)
            .unwrap();
        assert_eq!(
            registry.decide_provider_session(&regular.id, Decider::Phone),
            Err(DecideError::Conflict)
        );
        let offered = registry
            .create_scoped(
                "codex",
                "host",
                "Bash",
                "git status",
                90,
                Some("git status in C:/fixture"),
            )
            .unwrap();
        assert_eq!(
            registry.decide_provider_session(&offered.id, Decider::Phone),
            Ok(Applied::Recorded)
        );
        assert_eq!(
            registry.wait(&offered.id).await,
            Outcome::AllowForProviderSession
        );
        assert_eq!(
            registry.decide(&offered.id, Decision::Allow, Decider::Console),
            Err(DecideError::Conflict)
        );
        assert!(!registry.granted("host", "Bash"));
        let unrelated = registry
            .create("codex", "host", "Bash", "git diff", 90)
            .unwrap();
        assert_eq!(unrelated.state, ApprovalState::Pending);
        registry
            .decide(&regular.id, Decision::Allow, Decider::Console)
            .unwrap();
        assert_eq!(registry.wait(&regular.id).await, Outcome::Allow);
    }
}

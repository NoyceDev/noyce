//! Locally saved agent habits and authenticated settings API.

use crate::api::{AppState, validate_auth};
use axum::{
    Json,
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
};
use noyce_core::agent_habits::{HabitSettings, PREF_KEY, check_turn_habits};
use noyce_core::{ChatEvent, ChatRole, SessionState};
use noyce_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;
use tokio::sync::Mutex;

#[derive(Default, Deserialize)]
pub(crate) struct Scope {
    project: Option<String>,
}

/// Shared matching for the settings preview and MCP delivery; call on a blocking thread.
pub(crate) fn project_key<'a>(
    settings: &'a HabitSettings,
    project: Option<&Path>,
) -> Option<&'a str> {
    let candidates = project
        .map(crate::project_trust::candidates)
        .unwrap_or_default();
    settings
        .projects
        .keys()
        .filter(|folder| {
            let folder = crate::project_trust::normalize(folder);
            candidates
                .iter()
                .any(|path| crate::project_trust::within(path, &folder))
        })
        .max_by_key(|folder| crate::project_trust::normalize(folder).len())
        .map(String::as_str)
}

pub(crate) fn load(db: &Database) -> Result<HabitSettings, noyce_store::Error> {
    db.conn_query_pref(PREF_KEY)?.map_or_else(
        || Ok(HabitSettings::default()),
        |text| serde_json::from_str(&text).map_err(Into::into),
    )
}

pub(crate) async fn get_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Query(scope): Query<Scope>,
) -> Result<Json<Value>, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    if scope
        .project
        .as_ref()
        .is_some_and(|p| p.len() > 4096 || p.contains('\0'))
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    tokio::task::spawn_blocking(move || {
        let db = state.db.blocking_lock();
        let settings = load(&db).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let mut projects: Vec<String> = db
            .list_projects()
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
            .into_iter()
            .map(|p| p.repo_root)
            .filter(|p| !p.trim().is_empty())
            .collect();
        projects.extend(settings.projects.keys().cloned());
        projects.sort();
        projects.dedup();
        let resolved = settings.effective(project_key(&settings, scope.project.as_deref().map(Path::new)));
        let tools_enabled = db
            .get_feature_toggles()
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
            .agent_tools_enabled;
        Ok(Json(
            json!({"settings": settings, "projects": projects, "tools_enabled": tools_enabled, "resolved": resolved, "project": scope.project.unwrap_or_default()}),
        ))
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
}

fn validate_patterns(patterns: &[String]) -> bool {
    patterns.len() <= 100 && patterns.iter().all(|p| p.len() <= 256 && !p.contains('\0'))
}

pub(crate) async fn post_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(settings): Json<HabitSettings>,
) -> Result<Json<HabitSettings>, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    if settings.projects.len() > 1000
        || settings
            .projects
            .keys()
            .any(|p| p.trim().is_empty() || p.len() > 4096 || p.contains('\0'))
        || !validate_patterns(&settings.defaults.forbidden_commands)
        || !validate_patterns(&settings.defaults.protected_files)
        || settings.projects.values().any(|h| {
            !validate_patterns(&h.forbidden_commands) || !validate_patterns(&h.protected_files)
        })
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    tokio::task::spawn_blocking(move || {
        let text =
            serde_json::to_string(&settings).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        state
            .db
            .blocking_lock()
            .conn_execute_pref(PREF_KEY, &text)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        Ok(Json(settings))
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
}

const NOTICES_PREF_PREFIX: &str = "agent_habit_notices:";

/// One persisted habit violation note shown in a chat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct HabitNotice {
    pub id: String,
    pub turn_index: i64,
    pub kind: String,
    pub message: String,
    #[serde(default)]
    pub dismissed: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct HabitNoticeStore {
    notes: Vec<HabitNotice>,
    checked_ids: BTreeSet<String>,
    last_checked_turn: Option<i64>,
    limits_checked: bool,
}

fn load_notice_store(
    db: &Database,
    session_id: &str,
) -> Result<HabitNoticeStore, noyce_store::Error> {
    let key = format!("{NOTICES_PREF_PREFIX}{session_id}");
    db.conn_query_pref(&key)?.map_or_else(
        || Ok(HabitNoticeStore::default()),
        |text| serde_json::from_str(&text).map_err(Into::into),
    )
}

fn save_notice_store(
    db: &Database,
    session_id: &str,
    store: &HabitNoticeStore,
) -> Result<(), noyce_store::Error> {
    let key = format!("{NOTICES_PREF_PREFIX}{session_id}");
    let text = serde_json::to_string(store)?;
    db.conn_execute_pref(&key, &text)
}

fn any_enforced_anywhere(settings: &HabitSettings) -> bool {
    settings.defaults.any_enforced()
        || settings
            .projects
            .values()
            .any(noyce_core::agent_habits::Habits::any_enforced)
}

fn turn_checks_limits(turn_events: &[ChatEvent]) -> bool {
    turn_events.iter().any(|e| {
        e.role == ChatRole::Tool
            && (e
                .tool_name
                .as_deref()
                .is_some_and(|t| t.contains("noyce_quota_status"))
                || e.content
                    .to_ascii_lowercase()
                    .contains("noyce_quota_status"))
    })
}

/// Evaluates completed turns for `session_id` against opted-in habits and records chat notes.
/// Never blocks or escalates the agent.
#[cfg(test)]
pub(crate) fn check_session_turns(
    db: &Database,
    session_id: &str,
) -> Result<bool, noyce_store::Error> {
    let settings = load(db)?;
    check_session_turns_with(&settings, db, session_id)
}

fn check_session_turns_with(
    settings: &HabitSettings,
    db: &Database,
    session_id: &str,
) -> Result<bool, noyce_store::Error> {
    let workspace = crate::workspace_files::resolve_session_workspace(db, session_id).ok();
    let habits = settings.effective(project_key(settings, workspace.as_deref()));
    if !habits.any_enforced() {
        return Ok(false);
    }
    let events = db.get_session_chat(session_id, Some(500))?;
    if events.is_empty() {
        return Ok(false);
    }
    let mut by_turn: BTreeMap<i64, Vec<ChatEvent>> = BTreeMap::new();
    for event in events {
        by_turn.entry(event.turn_index).or_default().push(event);
    }
    let Some(latest_turn) = by_turn.keys().next_back().copied() else {
        return Ok(false);
    };
    let session_idle = db.session_state(session_id)?.is_some_and(|s| {
        matches!(
            s,
            SessionState::Idle | SessionState::Ended | SessionState::Error
        )
    });
    let mut store = load_notice_store(db, session_id)?;
    let max_evaluable_turn = if session_idle {
        latest_turn
    } else {
        latest_turn - 1
    };
    if store
        .last_checked_turn
        .is_some_and(|last| max_evaluable_turn <= last)
    {
        return Ok(false);
    }
    let has_proof = !db.list_proof(session_id)?.is_empty();
    let mut has_limits_check = store.limits_checked;
    let mut added = false;
    let mut store_dirty = false;
    for (turn_index, turn_events) in by_turn {
        if turn_index > max_evaluable_turn {
            break;
        }
        if turn_checks_limits(&turn_events) {
            has_limits_check = true;
        }
        if store
            .last_checked_turn
            .is_some_and(|last| turn_index <= last)
        {
            continue;
        }
        for v in check_turn_habits(&habits, &turn_events, has_proof, has_limits_check) {
            let id = format!("{turn_index}:{}", v.kind);
            if store.checked_ids.insert(id.clone()) {
                store.notes.push(HabitNotice {
                    id,
                    turn_index,
                    kind: v.kind,
                    message: v.message,
                    dismissed: false,
                });
                added = true;
            }
        }
        store.last_checked_turn = Some(turn_index);
        store_dirty = true;
    }
    if has_limits_check && !store.limits_checked {
        store.limits_checked = true;
        store_dirty = true;
    }
    if store_dirty {
        save_notice_store(db, session_id, &store)?;
    }
    Ok(added)
}

/// Checks completed turns for every recently updated session.
pub(crate) fn check_sessions_turns(db: &Database, sessions: &BTreeSet<String>) {
    if sessions.is_empty() {
        return;
    }
    let Ok(settings) = load(db) else {
        return;
    };
    if !any_enforced_anywhere(&settings) {
        return;
    }
    for session_id in sessions {
        if let Err(error) = check_session_turns_with(&settings, db, session_id) {
            tracing::warn!(%error, session_id, "habit turn check failed");
        }
    }
}

pub(crate) fn list_notices(
    db: &Database,
    session_id: &str,
) -> Result<Vec<HabitNotice>, noyce_store::Error> {
    let mut all = load_notice_store(db, session_id)?.notes;
    if let Ok(members) = db.conversation_member_ids(session_id) {
        for member in members {
            if member != session_id {
                match load_notice_store(db, &member) {
                    Ok(store) => all.extend(store.notes),
                    Err(error) => {
                        tracing::warn!(%error, member, "skipping unreadable habit notice store");
                    }
                }
            }
        }
    }
    all.retain(|n| !n.dismissed);
    Ok(all)
}

pub(crate) fn dismiss_notice(
    db: &Database,
    session_id: &str,
    id: &str,
) -> Result<Vec<HabitNotice>, noyce_store::Error> {
    let mut targets = vec![session_id.to_owned()];
    if let Ok(members) = db.conversation_member_ids(session_id) {
        for member in members {
            if member != session_id {
                targets.push(member);
            }
        }
    }
    for target in targets {
        let mut store = match load_notice_store(db, &target) {
            Ok(store) => store,
            Err(error) => {
                tracing::warn!(%error, target, "skipping unreadable habit notice store on dismiss");
                continue;
            }
        };
        let mut changed = false;
        for note in &mut store.notes {
            if note.id == id && !note.dismissed {
                note.dismissed = true;
                changed = true;
            }
        }
        if changed {
            save_notice_store(db, &target, &store)?;
        }
    }
    list_notices(db, session_id)
}

pub(crate) async fn remote_command(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let Some(session_id) = request.get("session_id").and_then(Value::as_str) else {
        return json!({ "type": "error", "message": "Missing session_id." });
    };
    let kind = request.get("type").and_then(Value::as_str).unwrap_or("");
    let db = Arc::clone(db);
    let session_id = session_id.to_owned();
    let dismiss_id = request.get("id").and_then(Value::as_str).map(str::to_owned);
    let kind_owned = kind.to_owned();
    tokio::task::spawn_blocking(move || {
        let guard = db.blocking_lock();
        match kind_owned.as_str() {
            "habit_notices" => match list_notices(&guard, &session_id) {
                Ok(notices) => json!({ "type": "habit_notices", "session_id": session_id, "notices": notices }),
                Err(e) => json!({ "type": "error", "message": e.to_string() }),
            },
            "habit_notice_dismiss" => {
                let Some(id) = dismiss_id else {
                    return json!({ "type": "error", "message": "Missing id." });
                };
                match dismiss_notice(&guard, &session_id, &id) {
                    Ok(notices) => json!({ "type": "habit_notice_dismissed", "session_id": session_id, "notices": notices }),
                    Err(e) => json!({ "type": "error", "message": e.to_string() }),
                }
            }
            _ => json!({ "type": "error", "message": "Unsupported habit command." }),
        }
    })
    .await
    .unwrap_or_else(|e| json!({ "type": "error", "message": e.to_string() }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::build_router;
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use std::sync::Arc;
    use tokio::sync::Mutex;
    use tower::ServiceExt;

    #[tokio::test]
    async fn habits_api_auth_validation_and_persistence() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("state.db");
        let db = Arc::new(Mutex::new(Database::open(&path).expect("db")));
        let app = build_router(AppState {
            db: Arc::clone(&db),
            bearer_token: "habits-test".into(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });
        let request = |token: &str, method: &str, body: Value| {
            Request::builder()
                .method(method)
                .uri("/api/v1/settings/agent-habits")
                .header("authorization", format!("Bearer {token}"))
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .expect("request")
        };
        let response = app
            .clone()
            .oneshot(request("bad", "GET", Value::Null))
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        let response = app
            .clone()
            .oneshot(request("habits-test", "GET", Value::Null))
            .await
            .expect("response");
        let body: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 8192).await.expect("body"))
                .expect("json");
        assert_eq!(body["settings"]["defaults"]["check_limits"], true);
        let settings = json!({"defaults":{"check_limits": false,"attach_proof":true},"projects":{"/work/a":{"check_limits":true,"attach_proof":false}}});
        let response = app
            .clone()
            .oneshot(request("habits-test", "POST", settings.clone()))
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::OK);
        let reopened = Database::open(&path).expect("reopen");
        let expected = serde_json::to_value(
            serde_json::from_value::<HabitSettings>(settings.clone()).expect("parsed"),
        )
        .expect("json");
        assert_eq!(
            serde_json::to_value(load(&reopened).expect("saved")).expect("json"),
            expected
        );
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/settings/agent-habits?project=/work/a/child")
                    .header("authorization", "Bearer habits-test")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");
        let preview: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 8192).await.expect("body"))
                .expect("json");
        assert_eq!(preview["resolved"], expected["projects"]["/work/a"]);
        assert_eq!(preview["project"], "/work/a/child");
        let response = app
            .clone()
            .oneshot(request("habits-test", "POST", json!({"projects":{" ":{}}})))
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let response = app
            .oneshot(request(
                "habits-test",
                "POST",
                json!({"defaults":{"check_limits":"yes"}}),
            ))
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            serde_json::to_value(load(&reopened).expect("saved")).expect("json"),
            expected
        );
    }

    #[test]
    fn most_specific_project_wins_and_siblings_do_not_match() {
        let mut settings = HabitSettings::default();
        settings
            .projects
            .insert("/work/a".into(), Default::default());
        settings
            .projects
            .insert("/work/a/nested".into(), Default::default());
        assert_eq!(
            project_key(&settings, Some(Path::new("/work/a/nested/child"))),
            Some("/work/a/nested")
        );
        assert_eq!(
            project_key(&settings, Some(Path::new("/work/another"))),
            None
        );
    }

    #[tokio::test]
    async fn turn_enforcement_records_dedupes_and_dismisses_chat_notes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut db = Database::open(&dir.path().join("state.db")).expect("db");
        let now = chrono::Utc::now();
        let project = noyce_core::Project::from_origin(None, &dir.path().to_string_lossy(), None);
        let session = noyce_core::Session {
            id: "sess-habit-1".into(),
            agent: noyce_core::AgentId::ClaudeCode,
            surface: noyce_core::Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            pid: None,
            title: Some("Habit Test".into()),
            model: None,
            state: noyce_core::SessionState::Idle,
            started_at: now,
            last_event_at: now,
        };
        let checkpoint = noyce_store::SourceCheckpoint {
            file_path: "fixture".into(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: "fixture".into(),
            last_ingested_at: now,
        };
        db.commit_batch(
            &[project],
            std::slice::from_ref(&session),
            &[],
            &[],
            &[],
            &checkpoint,
        )
        .expect("commit");
        db.record_session_cwd(&session.id, &dir.path().to_string_lossy())
            .expect("cwd");
        db.insert_chat_event(&ChatEvent {
            event_id: "ev-tool".into(),
            session_id: session.id.clone(),
            turn_index: 1,
            role: ChatRole::Tool,
            content: "git push --force origin main".into(),
            tool_name: Some("Bash".into()),
            status: Some("success".into()),
            created_at: now,
        })
        .expect("insert tool");
        db.insert_chat_event(&ChatEvent {
            event_id: "ev-asst".into(),
            session_id: session.id.clone(),
            turn_index: 1,
            role: ChatRole::Assistant,
            content: "Done.".into(),
            tool_name: None,
            status: None,
            created_at: now,
        })
        .expect("insert assistant");

        // Opt-in off by default: nothing recorded.
        assert!(!check_session_turns(&db, &session.id).expect("check"));
        assert!(list_notices(&db, &session.id).expect("list").is_empty());

        // Enable forbidden_commands enforcement.
        let mut settings = HabitSettings::default();
        settings.defaults.enforce_forbidden_commands = true;
        settings.defaults.forbidden_commands = vec!["git push --force".into()];
        db.conn_execute_pref(PREF_KEY, &serde_json::to_string(&settings).expect("json"))
            .expect("save settings");

        assert!(check_session_turns(&db, &session.id).expect("check"));
        // Re-running is idempotent.
        assert!(!check_session_turns(&db, &session.id).expect("recheck"));

        let shared = Arc::new(Mutex::new(db));
        let listed = remote_command(
            &shared,
            &json!({ "type": "habit_notices", "session_id": session.id }),
        )
        .await;
        assert_eq!(listed["type"], "habit_notices");
        let notices = listed["notices"].as_array().expect("notices array");
        assert_eq!(notices.len(), 1);
        let id = notices[0]["id"].as_str().expect("id").to_owned();
        assert!(
            notices[0]["message"]
                .as_str()
                .expect("msg")
                .contains("git push --force")
        );

        let dismissed = remote_command(
            &shared,
            &json!({ "type": "habit_notice_dismiss", "session_id": session.id, "id": id }),
        )
        .await;
        assert_eq!(dismissed["type"], "habit_notice_dismissed");
        assert_eq!(dismissed["notices"].as_array().expect("empty").len(), 0);
    }

    #[test]
    fn mid_turn_assistant_is_not_evaluated_until_idle_or_newer_turn_and_limits_is_session_aware() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut db = Database::open(&dir.path().join("state.db")).expect("db");
        let now = chrono::Utc::now();
        let project = noyce_core::Project::from_origin(None, &dir.path().to_string_lossy(), None);
        let mut session = noyce_core::Session {
            id: "sess-midturn".into(),
            agent: noyce_core::AgentId::ClaudeCode,
            surface: noyce_core::Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            pid: None,
            title: Some("Midturn".into()),
            model: None,
            state: noyce_core::SessionState::Thinking,
            started_at: now,
            last_event_at: now,
        };
        let checkpoint = noyce_store::SourceCheckpoint {
            file_path: "fixture".into(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: "fixture".into(),
            last_ingested_at: now,
        };
        db.commit_batch(
            std::slice::from_ref(&project),
            std::slice::from_ref(&session),
            &[],
            &[],
            &[],
            &checkpoint,
        )
        .expect("commit");
        db.record_session_cwd(&session.id, &dir.path().to_string_lossy())
            .expect("cwd");

        let mut settings = HabitSettings::default();
        settings.defaults.enforce_check_limits = true;
        settings.defaults.enforce_attach_proof = true;
        db.conn_execute_pref(PREF_KEY, &serde_json::to_string(&settings).expect("json"))
            .expect("save settings");

        // Turn 1 is still active (Thinking), has an Assistant text and 3 tool calls before noyce_quota_status.
        for (idx, role, tool, content) in [
            (0, ChatRole::Assistant, None, "Thinking..."),
            (1, ChatRole::Tool, Some("Read"), "a.rs"),
            (2, ChatRole::Tool, Some("Read"), "b.rs"),
            (3, ChatRole::Tool, Some("Read"), "c.rs"),
        ] {
            db.insert_chat_event(&ChatEvent {
                event_id: format!("t1-{idx}"),
                session_id: session.id.clone(),
                turn_index: 1,
                role,
                content: content.into(),
                tool_name: tool.map(str::to_owned),
                status: Some("success".into()),
                created_at: now,
            })
            .expect("insert");
        }

        // Must NOT fire mid-turn while Thinking.
        assert!(!check_session_turns(&db, &session.id).expect("check midturn"));
        assert!(list_notices(&db, &session.id).expect("list").is_empty());

        // Turn 1 now calls noyce_quota_status and session becomes Idle.
        db.insert_chat_event(&ChatEvent {
            event_id: "t1-quota".into(),
            session_id: session.id.clone(),
            turn_index: 1,
            role: ChatRole::Tool,
            content: "{}".into(),
            tool_name: Some("noyce_quota_status".into()),
            status: Some("success".into()),
            created_at: now,
        })
        .expect("insert quota");
        session.state = noyce_core::SessionState::Idle;
        db.commit_batch(&[project], &[session.clone()], &[], &[], &[], &checkpoint)
            .expect("idle");

        // Turn 1 is now clean (quota was checked before idle) and high-water mark is persisted.
        assert!(!check_session_turns(&db, &session.id).expect("check idle clean"));
        assert!(list_notices(&db, &session.id).expect("list").is_empty());
        let saved_store = load_notice_store(&db, &session.id).expect("load store");
        assert_eq!(saved_store.last_checked_turn, Some(1));
        assert!(saved_store.limits_checked);

        // Turn 2 runs 3 tool calls without calling noyce_quota_status again; session-aware check_limits must NOT fire.
        for (idx, content) in ["x.rs", "y.rs", "z.rs"].into_iter().enumerate() {
            db.insert_chat_event(&ChatEvent {
                event_id: format!("t2-{idx}"),
                session_id: session.id.clone(),
                turn_index: 2,
                role: ChatRole::Tool,
                content: content.into(),
                tool_name: Some("Read".into()),
                status: Some("success".into()),
                created_at: now,
            })
            .expect("insert t2");
        }
        assert!(!check_session_turns(&db, &session.id).expect("check t2"));
        assert!(list_notices(&db, &session.id).expect("list").is_empty());
        assert_eq!(
            load_notice_store(&db, &session.id)
                .expect("load store 2")
                .last_checked_turn,
            Some(2)
        );
    }

    #[test]
    fn list_notices_skips_corrupt_member_store() {
        let dir = tempfile::tempdir().expect("tempdir");
        let db = Database::open(&dir.path().join("state.db")).expect("db");
        let c1 = "sess-conv-1".to_owned();
        let c2 = "sess-conv-2".to_owned();
        db.continue_conversation(&c1, &c2)
            .expect("link conversation");

        let valid = HabitNoticeStore {
            notes: vec![HabitNotice {
                id: "1:check_limits".into(),
                turn_index: 1,
                kind: "check_limits".into(),
                message: "Valid notice".into(),
                dismissed: false,
            }],
            ..HabitNoticeStore::default()
        };
        save_notice_store(&db, &c1, &valid).expect("save c1");
        db.conn_execute_pref(&format!("{NOTICES_PREF_PREFIX}{c2}"), "{not valid json")
            .expect("corrupt c2");

        let notices = list_notices(&db, &c1).expect("list_notices should skip corrupt member");
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0].message, "Valid notice");
    }

    #[tokio::test]
    async fn validate_patterns_rejects_oversize_lists_and_long_or_nul_entries() {
        let dir = tempfile::tempdir().expect("tempdir");
        let db = Arc::new(Mutex::new(
            Database::open(&dir.path().join("state.db")).expect("db"),
        ));
        let app = build_router(AppState {
            db,
            bearer_token: "pat-test".into(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });
        let post = |body: Value| {
            Request::builder()
                .method("POST")
                .uri("/api/v1/settings/agent-habits")
                .header("authorization", "Bearer pat-test")
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .expect("request")
        };

        let too_many: Vec<String> = (0..101).map(|i| format!("cmd-{i}")).collect();
        let resp = app
            .clone()
            .oneshot(post(json!({"defaults":{"forbidden_commands": too_many}})))
            .await
            .expect("resp");
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

        let too_long = "a".repeat(257);
        let resp = app
            .clone()
            .oneshot(post(json!({"defaults":{"protected_files": [too_long]}})))
            .await
            .expect("resp");
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

        let resp = app
            .oneshot(post(json!({"defaults":{"forbidden_commands": ["rm\0rf"]}})))
            .await
            .expect("resp");
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }
}

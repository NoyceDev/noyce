//! Locally saved agent habits and authenticated settings API.

use crate::api::{AppState, validate_auth};
use axum::{
    Json,
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
};
use noyce_core::agent_habits::{HabitSettings, PREF_KEY};
use noyce_store::Database;
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;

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
        assert_eq!(
            serde_json::to_value(load(&reopened).expect("saved")).expect("json"),
            settings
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
        assert_eq!(preview["resolved"], settings["projects"]["/work/a"]);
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
            settings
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
}

//! Doctor diagnostics handler.

use super::*;

#[derive(Debug, Deserialize, Default)]
pub(super) struct DoctorQueryParams {
    repo: Option<String>,
    headless: Option<bool>,
}

pub(super) async fn doctor_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Query(params): Query<DoctorQueryParams>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let repo = params
        .repo
        .map(std::path::PathBuf::from)
        .filter(|path| path.is_dir());
    let db_path = noyce_platform::default_db_path();
    let headless = params.headless.unwrap_or(false) || crate::byovm::is_headless_mode();
    let report =
        crate::doctor::run_for_daemon_with_options(&state.db, &db_path, repo, headless).await;
    Ok(Json(report))
}

#[derive(Debug, Deserialize, Default)]
pub(super) struct OnboardingQuery {
    provider: Option<String>,
    distro: Option<String>,
}

/// `GET /api/v1/onboarding/status?provider=&distro=`: one provider, or all three.
pub(super) async fn onboarding_status_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Query(params): Query<OnboardingQuery>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let distro = params.distro.as_deref().filter(|d| !d.is_empty());
    let wanted: Vec<&str> = match params.provider.as_deref() {
        Some(p) => vec![p],
        None => crate::onboarding::PROVIDERS.to_vec(),
    };
    let mut providers = Vec::new();
    for provider in wanted {
        let status = crate::onboarding::status(&state.db, provider, distro)
            .await
            .ok_or(StatusCode::BAD_REQUEST)?;
        providers.push(status);
    }
    Ok(Json(json!({ "providers": providers })))
}

/// Largest first-run setup record kept: a step, a few agent ids and one folder.
const ONBOARDING_STATE_MAX: usize = 16 * 1024;

/// `GET /api/v1/onboarding/state`: saved setup progress, whether Noyce itself was used here
/// (`noyce_used`), whether Gnomcode data was carried over (`carried_over`), and whether any agent
/// can start a chat anywhere chats run (`agent_usable`: true, false or null when it cannot be
/// told). Setup opens when nothing is saved and no agent is usable, whatever else is there.
pub(super) async fn onboarding_state_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let db = Arc::clone(&state.db);
    let (saved, noyce_used, carried_over) = tokio::task::spawn_blocking(move || {
        let carried_over = crate::onboarding::carried_over(
            &noyce_platform::user_home_dir(),
            &noyce_platform::noyce_home(),
        );
        let db = db.blocking_lock();
        Ok::<_, noyce_store::Error>((
            db.onboarding_state()?,
            db.has_noyce_history()?,
            carried_over,
        ))
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let agent_usable = crate::onboarding::agent_usable(&state.db).await;
    Ok(Json(json!({
        "state": saved,
        "noyce_used": noyce_used,
        "carried_over": carried_over,
        "agent_usable": agent_usable,
    })))
}

/// `PUT /api/v1/onboarding/state`: saves setup progress so it resumes in the desktop app and the
/// browser console alike. Only a small JSON object is accepted.
pub(super) async fn save_onboarding_state_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(body): Json<Value>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    if !body.is_object() || body.to_string().len() > ONBOARDING_STATE_MAX {
        return Err(StatusCode::BAD_REQUEST);
    }
    let db = Arc::clone(&state.db);
    let saved = body.clone();
    tokio::task::spawn_blocking(move || db.blocking_lock().save_onboarding_state(&saved))
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(json!({ "state": body })))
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

    #[tokio::test]
    async fn doctor_endpoint_requires_auth_and_returns_checks() {
        let app = build_router(AppState {
            db: Arc::new(Mutex::new(Database::open_in_memory().expect("database"))),
            bearer_token: "doctor-token".to_owned(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });

        let unauth = Request::builder()
            .uri("/api/v1/doctor")
            .header("Host", "127.0.0.1")
            .body(Body::empty())
            .expect("request");
        let unauth_res = app.clone().oneshot(unauth).await.expect("res");
        assert_eq!(unauth_res.status(), StatusCode::UNAUTHORIZED);

        let authed = Request::builder()
            .uri("/api/v1/doctor")
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer doctor-token")
            .body(Body::empty())
            .expect("request");
        let res = app.oneshot(authed).await.expect("res");
        assert_eq!(res.status(), StatusCode::OK);
        let body = axum::body::to_bytes(res.into_body(), 65536)
            .await
            .expect("body");
        let report: crate::doctor::DoctorReport = serde_json::from_slice(&body).expect("json");
        let ids: Vec<&str> = report.checks.iter().map(|c| c.id.as_str()).collect();
        for expected in [
            "agent_clis",
            "claude_signin",
            "limit_sources",
            "claude_integration",
            "daemon",
            "disk_space",
            "keep_awake",
        ] {
            assert!(ids.contains(&expected), "missing check {expected}");
        }
    }

    #[tokio::test]
    async fn onboarding_status_requires_auth_and_rejects_bad_input() {
        let app = build_router(AppState {
            db: Arc::new(Mutex::new(Database::open_in_memory().expect("database"))),
            bearer_token: "t".to_owned(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });
        let get = |uri: &str, auth: bool| {
            let mut b = Request::builder().uri(uri).header("Host", "127.0.0.1");
            if auth {
                b = b.header("Authorization", "Bearer t");
            }
            b.body(Body::empty()).expect("request")
        };
        let res = app
            .clone()
            .oneshot(get("/api/v1/onboarding/status", false))
            .await
            .expect("res");
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
        for bad in [
            "/api/v1/onboarding/status?provider=gemini",
            "/api/v1/onboarding/status?provider=codex&distro=-x",
        ] {
            let res = app.clone().oneshot(get(bad, true)).await.expect("res");
            assert_eq!(res.status(), StatusCode::BAD_REQUEST, "{bad}");
        }
    }

    #[tokio::test]
    async fn onboarding_state_saves_resumes_and_rejects_bad_bodies() {
        let app = build_router(AppState {
            db: Arc::new(Mutex::new(Database::open_in_memory().expect("database"))),
            bearer_token: "t".to_owned(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });
        let request = |method: &str, body: Option<String>, auth: bool| {
            let mut b = Request::builder()
                .method(method)
                .uri("/api/v1/onboarding/state")
                .header("Host", "127.0.0.1")
                .header("Content-Type", "application/json");
            if auth {
                b = b.header("Authorization", "Bearer t");
            }
            b.body(body.map_or_else(Body::empty, Body::from))
                .expect("request")
        };
        let read = |res: axum::response::Response| async move {
            let bytes = axum::body::to_bytes(res.into_body(), 65536)
                .await
                .expect("body");
            serde_json::from_slice::<Value>(&bytes).expect("json")
        };
        let res = app
            .clone()
            .oneshot(request("GET", None, false))
            .await
            .expect("res");
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

        let res = app
            .clone()
            .oneshot(request("GET", None, true))
            .await
            .expect("res");
        assert_eq!(res.status(), StatusCode::OK);
        let fresh = read(res).await;
        assert_eq!(fresh["state"], Value::Null);
        assert_eq!(fresh["noyce_used"], Value::Bool(false));
        // Read from this machine's home folder, so only its shape is certain here.
        assert!(fresh["carried_over"].is_boolean());

        let saved = json!({"version": 1, "step": "project", "selected": ["claude", "opencode"]});
        let res = app
            .clone()
            .oneshot(request("PUT", Some(saved.to_string()), true))
            .await
            .expect("res");
        assert_eq!(res.status(), StatusCode::OK);
        let res = app
            .clone()
            .oneshot(request("GET", None, true))
            .await
            .expect("res");
        assert_eq!(read(res).await["state"], saved);

        for bad in [
            "[1,2]".to_owned(),
            json!({"pad": "x".repeat(ONBOARDING_STATE_MAX)}).to_string(),
        ] {
            let res = app
                .clone()
                .oneshot(request("PUT", Some(bad), true))
                .await
                .expect("res");
            assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        }
    }
}

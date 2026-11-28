//! Project and workspace browsing handlers.

use super::*;

/// Query for cost per branch: look back `days` (default 90, max 365); `prs=1` asks `gh` for pull
/// requests. GitHub is contacted only on that explicit request (invariant 4).
#[derive(Deserialize)]
pub(super) struct BranchCostQuery {
    days: Option<i64>,
    prs: Option<u8>,
}

/// Lists pull requests with the user's own `gh` login; `None` when `gh` is missing, signed out,
/// slow or the folder has no GitHub remote.
async fn gh_pull_requests(root: &std::path::Path) -> Option<String> {
    let mut command = tokio::process::Command::new("gh");
    command
        .args([
            "pr",
            "list",
            "--state",
            "all",
            "--limit",
            "200",
            "--json",
            "number,title,state,url,headRefName",
        ])
        .current_dir(root)
        .env("GH_PROMPT_DISABLED", "1")
        .env("NO_COLOR", "1")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);
    let output = tokio::time::timeout(std::time::Duration::from_secs(15), command.output())
        .await
        .ok()?
        .ok()?;
    (output.status.success() && output.stdout.len() < 4_000_000)
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Agent cost per git branch of a project, optionally with its pull requests (cost per PR).
/// PR titles come from `gh` on request and are never stored.
pub(super) async fn project_branches_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    axum::extract::Path(project_id): axum::extract::Path<String>,
    Query(query): Query<BranchCostQuery>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    if project_id.len() > 64 || !project_id.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let days = query.days.unwrap_or(90).clamp(1, 365);
    let from = (chrono::Utc::now() - chrono::Duration::days(days)).to_rfc3339();
    let db = state.db.clone();
    let lookup = project_id.clone();
    let (root, sessions) = tokio::task::spawn_blocking(move || {
        let db = db.blocking_lock();
        let root = db
            .list_projects()?
            .into_iter()
            .find(|p| p.id == lookup)
            .map(|p| std::path::PathBuf::from(p.repo_root));
        Ok::<_, gnomcode_store::Error>((root, db.project_session_usage(&lookup, &from)?))
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let root = root.ok_or(StatusCode::NOT_FOUND)?;
    let mut pr_status = "not_requested";
    let mut pulls = Vec::new();
    if query.prs == Some(1) {
        pr_status = "unavailable";
        if root.is_dir()
            && let Some(json) = gh_pull_requests(&root).await
        {
            pulls = gnomcode_core::branch_cost::parse_pull_requests(&json);
            pr_status = "ok";
        }
    }
    let branches = gnomcode_core::branch_cost::group_by_branch(&sessions, &pulls);
    Ok(Json(json!({
        "days": days,
        "pull_requests": pr_status,
        "summary": gnomcode_core::branch_cost::merged_summary(&branches),
        "branches": branches,
    })))
}

pub(super) async fn projects_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Query(params): Query<ReportQueryParams>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let range = params.range.as_deref().unwrap_or("all");
    if !matches!(range, "all" | "today" | "7d" | "30d" | "custom")
        || (range == "custom" && params.from.is_none())
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    for bound in [params.from.as_ref(), params.to.as_ref()]
        .into_iter()
        .flatten()
    {
        chrono::DateTime::parse_from_rfc3339(bound).map_err(|_| StatusCode::BAD_REQUEST)?;
    }
    let range = range.to_owned();
    let projects = tokio::task::spawn_blocking(move || {
        state.db.blocking_lock().generate_project_report(
            &range,
            params.from.as_deref(),
            params.to.as_deref(),
        )
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(projects))
}

pub(super) async fn workspaces_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(mut request): Json<Value>,
) -> Result<Json<Value>, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    if !request.is_object() {
        return Err(StatusCode::BAD_REQUEST);
    }
    request["type"] = json!("workspaces");
    Ok(Json(crate::remote::dispatch(&state.db, request).await))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use gnomcode_store::Database;
    use serde_json::json;
    use std::sync::Arc;
    use tokio::sync::Mutex;
    use tower::ServiceExt as _;

    #[tokio::test]
    async fn workspace_browser_requires_auth_and_lists_directories() {
        let dir = tempfile::tempdir().expect("workspace");
        std::fs::create_dir(dir.path().join("project")).expect("directory");
        let app = build_router(AppState {
            db: Arc::new(Mutex::new(Database::open_in_memory().expect("database"))),
            bearer_token: "local-test-token".to_owned(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });
        let body = json!({"path": dir.path().to_string_lossy()}).to_string();
        let request = |auth: &str| {
            Request::builder()
                .method("POST")
                .uri("/api/v1/workspaces")
                .header("host", "127.0.0.1:41738")
                .header("authorization", auth)
                .header("content-type", "application/json")
                .body(Body::from(body.clone()))
                .expect("request")
        };
        assert_eq!(
            app.clone()
                .oneshot(request("Bearer wrong"))
                .await
                .expect("response")
                .status(),
            StatusCode::UNAUTHORIZED
        );
        let response = app
            .oneshot(request("Bearer local-test-token"))
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(response.into_body(), 100_000)
            .await
            .expect("body");
        let listing: serde_json::Value = serde_json::from_slice(&bytes).expect("json");
        assert_eq!(listing["folders"][0]["name"], "project");
    }

    #[tokio::test]
    async fn project_filters_and_sync_status_require_valid_local_requests() {
        let app = build_router(AppState {
            db: Arc::new(Mutex::new(Database::open_in_memory().expect("database"))),
            bearer_token: "test-token".to_owned(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });
        for (path, expected) in [
            ("/api/v1/projects?range=all", StatusCode::OK),
            ("/api/v1/projects?range=invalid", StatusCode::BAD_REQUEST),
            ("/api/v1/projects?from=invalid", StatusCode::BAD_REQUEST),
            ("/api/v1/sync/status", StatusCode::OK),
        ] {
            let request = Request::builder()
                .uri(path)
                .header("Host", "127.0.0.1:41738")
                .header("Authorization", "Bearer test-token")
                .body(Body::empty())
                .expect("request");
            assert_eq!(
                app.clone()
                    .oneshot(request)
                    .await
                    .expect("response")
                    .status(),
                expected,
                "{path}"
            );
        }
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/model-catalog")
                    .header("Host", "127.0.0.1:41738")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(
            response.status(),
            StatusCode::UNAUTHORIZED,
            "model discovery must not launch CLI probes before authentication"
        );
    }
}

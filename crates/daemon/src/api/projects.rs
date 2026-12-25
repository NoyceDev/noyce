//! Project and workspace browsing handlers.

use super::*;

/// Archives (`{"archived": true}`) or restores a project. Hides it from lists only.
pub(super) async fn project_archive_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    axum::extract::Path(project_id): axum::extract::Path<String>,
    Json(payload): Json<Value>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    if project_id.is_empty()
        || project_id.len() > 64
        || !project_id.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    let archived = payload["archived"]
        .as_bool()
        .ok_or(StatusCode::BAD_REQUEST)?;
    let db = state.db.clone();
    tokio::task::spawn_blocking(move || {
        let result = db
            .blocking_lock()
            .set_project_archived(&project_id, archived);
        crate::reads::forget_totals(&db);
        result
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(json!({ "ok": true, "archived": archived })))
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
    let key = format!("projects {range} {:?} {:?}", params.from, params.to);
    let range = range.to_owned();
    let rows = crate::reads::kept(&state.db, key, move |db| {
        db.generate_project_report(&range, params.from.as_deref(), params.to.as_deref())
    })
    .await
    .ok_or(StatusCode::INTERNAL_SERVER_ERROR)?
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let projects = if params.ssh == Some(true) {
        crate::reads::read(&state.db, move |db| {
            crate::ssh_remote::with_machines(db, rows)
        })
        .await
        .ok_or(StatusCode::INTERNAL_SERVER_ERROR)?
    } else {
        rows
    };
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

/// `POST /api/v1/command`: runs one request through the same dispatcher encrypted Remote
/// uses, so the desktop app and the phone speak one protocol. Device management stays
/// Remote-only because it needs the pairing controller.
pub(super) async fn command_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(request): Json<Value>,
) -> Result<Json<Value>, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let kind = request
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let kind = kind.as_str();
    if kind.is_empty() || kind == "devices" {
        return Err(StatusCode::BAD_REQUEST);
    }
    let control = kind == "browser_agent"
        && request["action"]
            .as_str()
            .is_some_and(|action| crate::browser_commands::CONTROL_ACTIONS.contains(&action));
    let mut response = if control && !browser_control_allowed(&state.db).await {
        json!({ "type": "error", "message": crate::browser_commands::CONTROL_OFF })
    } else if kind == "browser_waiting" {
        crate::browser_commands::waiting().await
    } else if matches!(kind, "browser_agent" | "browser_poll" | "browser_reply") {
        crate::browser_commands::handle_for_conversation(&state.db, request.clone()).await
    } else if kind.starts_with("plugin_") {
        crate::plugins::local_command(&state.bearer_token, request.clone()).await
    } else if kind == "spotify" {
        crate::spotify::handle_command(&state.db, request.clone()).await
    } else if kind == "browser_library" {
        tokio::task::spawn_blocking(move || browser_library(&state.db.blocking_lock(), &request))
            .await
            .unwrap_or_else(|_| browser_library_error())
    } else if kind == "local_ports" {
        tokio::task::spawn_blocking(|| match noyce_platform::listening_ports::snapshot() {
            Ok(snapshot) => collect_local_ports(&snapshot, std::process::id(), &hosted_projects()),
            Err(_) => json!({"type":"local_ports","servers":[]}),
        })
        .await
        .unwrap_or_else(|_| json!({"type":"local_ports","servers":[]}))
    } else {
        crate::remote::dispatch(&state.db, request.clone()).await
    };
    if response.get("type").and_then(Value::as_str) == Some("error") {
        response["request_type"] = json!(kind);
    }
    Ok(Json(response))
}

/// "Let agents control the browser pane"; an unreadable setting keeps the default, on.
async fn browser_control_allowed(db: &tokio::sync::Mutex<noyce_store::Database>) -> bool {
    db.lock()
        .await
        .get_feature_toggles()
        .map_or(true, |toggles| toggles.agent_browser_control_enabled)
}

fn browser_library_error() -> Value {
    json!({"type":"error","message":"Could not update or read browser history because the local store rejected the request. Check that Noyce is running and try again."})
}

fn browser_profile_id(request: &Value) -> Result<String, ()> {
    match request.get("profile_id") {
        None | Some(Value::Null) => Ok("default".to_owned()),
        Some(Value::String(raw)) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Ok("default".to_owned());
            }
            if trimmed.len() <= 64
                && trimmed
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            {
                Ok(trimmed.to_owned())
            } else {
                Err(())
            }
        }
        _ => Err(()),
    }
}

fn favicon_allowed(favicon: &str) -> bool {
    favicon.is_empty()
        || (favicon.len() <= 65_536
            && (favicon.starts_with("data:image/")
                || favicon.starts_with("https://")
                || favicon.starts_with("http://")))
}

/// One running chat's process tree and the project it works in.
struct HostedProject {
    child_pid: u32,
    project: String,
}

/// The browser start page's local ports. A port held by a process a Noyce chat or terminal
/// started is that project's preview, named after its folder. Anything else listening on this
/// computer (databases, phone tools, other apps) is listed apart as "other", because a TCP
/// listener is not proof of a web page and those were shown as dev servers. Nothing is probed.
fn collect_local_ports(
    snapshot: &noyce_platform::listening_ports::Snapshot,
    self_pid: u32,
    hosted: &[HostedProject],
) -> Value {
    let mut previews = std::collections::BTreeMap::<u16, (String, Option<String>)>::new();
    let mut other = std::collections::BTreeMap::<u16, Option<String>>::new();
    for listener in &snapshot.listeners {
        if listener.pid == Some(self_pid) {
            continue;
        }
        let ip = listener.address.ip();
        if !(ip.is_loopback() || ip.is_unspecified()) {
            continue;
        }
        let port = listener.address.port();
        if !matches!(port, 80 | 443 | 1024..=49_151) {
            continue;
        }
        let process = listener
            .pid
            .and_then(|pid| snapshot.process_name(pid))
            .filter(|name| !name.trim().is_empty())
            .map(str::to_owned);
        let owner = hosted
            .iter()
            .find(|host| snapshot.owned_by(listener, &std::iter::once(host.child_pid).collect()));
        match owner {
            Some(host) => {
                previews
                    .entry(port)
                    .or_insert((host.project.clone(), process));
            }
            None => {
                other.entry(port).or_insert(process);
            }
        }
    }
    let url = |port: u16| {
        if port == 443 {
            "https://localhost".to_owned()
        } else if port == 80 {
            "http://localhost".to_owned()
        } else {
            format!("http://localhost:{port}")
        }
    };
    let servers: Vec<Value> = previews
        .into_iter()
        .map(|(port, (project, process))| {
            json!({"port": port, "url": url(port), "project": project, "process": process})
        })
        .collect();
    let mut other: Vec<(u16, Option<String>)> = other.into_iter().collect();
    other.truncate(32);
    let other: Vec<Value> = other
        .into_iter()
        .map(|(port, process)| json!({"port": port, "url": url(port), "process": process}))
        .collect();
    json!({"type": "local_ports", "servers": servers, "other": other})
}

/// Live Noyce-hosted chats and terminals with the folder name of their project.
fn hosted_projects() -> Vec<HostedProject> {
    noyce_pty::list_active_sessions()
        .into_iter()
        .filter(|record| record.child_pid != 0)
        .map(|record| HostedProject {
            child_pid: record.child_pid,
            project: std::path::Path::new(&record.repo_path)
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| record.repo_path.clone()),
        })
        .collect()
}

fn browser_library(db: &noyce_store::Database, request: &Value) -> Value {
    let Ok(profile_id) = browser_profile_id(request) else {
        return browser_library_error();
    };
    let result = match request["action"].as_str() {
        Some("list") => db
            .browser_history(
                &profile_id,
                request["query"].as_str().unwrap_or_default().trim(),
            )
            .map(|entries| json!({"type":"browser_library","entries":entries})),
        Some("clear") => match request["since"].as_i64() {
            Some(since) if since >= 0 => db
                .clear_browser_history(&profile_id, since)
                .map(|()| json!({"type":"browser_library"})),
            _ => return browser_library_error(),
        },
        Some("bookmark_list") => db
            .bookmarks(
                &profile_id,
                request["query"].as_str().unwrap_or_default().trim(),
            )
            .map(|entries| json!({"type":"browser_library","entries":entries})),
        Some("bookmark_remove") => match request["url"].as_str() {
            Some(url) if url.len() <= 2048 => db
                .remove_bookmark(&profile_id, url)
                .map(|()| json!({"type":"browser_library"})),
            _ => return browser_library_error(),
        },
        Some("bookmark_save") => {
            let Ok(bookmark) =
                serde_json::from_value::<noyce_store::Bookmark>(request["bookmark"].clone())
            else {
                return browser_library_error();
            };
            if bookmark.title.len() > 4096
                || !favicon_allowed(&bookmark.favicon)
                || bookmark.url.len() > 2048
                || bookmark.time < 0
                || !(bookmark.url.starts_with("https://") || bookmark.url.starts_with("http://"))
            {
                return browser_library_error();
            }
            db.save_bookmark(&profile_id, &bookmark)
                .map(|()| json!({"type":"browser_library"}))
        }
        Some("record" | "update") => {
            let Ok(visit) =
                serde_json::from_value::<noyce_store::BrowserVisit>(request["visit"].clone())
            else {
                return browser_library_error();
            };
            if visit.id.len() != 36
                || visit.title.len() > 4096
                || !favicon_allowed(&visit.favicon)
                || visit.url.len() > 2048
                || visit.time < 0
                || !(visit.url.starts_with("https://") || visit.url.starts_with("http://"))
            {
                return browser_library_error();
            }
            db.record_browser_visit(&profile_id, &visit, request["action"] == "record")
                .map(|()| json!({"type":"browser_library"}))
        }
        Some("tabs_load") => {
            let Some(scope_key) = request["scope_key"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.len() <= 128)
            else {
                return browser_library_error();
            };
            db.load_browser_tabs(&profile_id, scope_key).map(|raw| {
                let state = raw
                    .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                    .unwrap_or(Value::Null);
                json!({"type": "browser_library", "state": state})
            })
        }
        Some("tabs_save") => {
            let Some(scope_key) = request["scope_key"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.len() <= 128)
            else {
                return browser_library_error();
            };
            let state = &request["state"];
            if !state.is_object() {
                return browser_library_error();
            }
            let Ok(serialized) = serde_json::to_string(state) else {
                return browser_library_error();
            };
            if serialized.len() > 16_384 {
                return browser_library_error();
            }
            let now = chrono::Utc::now().timestamp_millis();
            db.save_browser_tabs(&profile_id, scope_key, &serialized, now)
                .map(|()| json!({"type":"browser_library"}))
        }
        _ => return browser_library_error(),
    };
    result.unwrap_or_else(|_| browser_library_error())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use noyce_store::Database;
    use serde_json::json;
    use std::sync::Arc;
    use tokio::sync::Mutex;
    use tower::ServiceExt as _;

    #[tokio::test]
    async fn browser_library_stores_history_and_bookmarks_and_rejects_bad_input() {
        let db = Database::open_in_memory().expect("database");
        let visit = json!({"id":"11111111-1111-1111-1111-111111111111","url":"https://a.test/","title":"A","favicon":"","time":5});
        assert_eq!(
            browser_library(&db, &json!({"action":"record","visit":visit}))["type"],
            "browser_library"
        );
        assert_eq!(
            browser_library(&db, &json!({"action":"list","query":"a.test"}))["entries"]
                .as_array()
                .expect("list")
                .len(),
            1
        );
        let bookmark = json!({"url":"https://a.test/","title":"A","favicon":"","time":6});
        assert_eq!(
            browser_library(&db, &json!({"action":"bookmark_save","bookmark":bookmark}))["type"],
            "browser_library"
        );
        assert_eq!(
            browser_library(&db, &json!({"action":"bookmark_list","query":""}))["entries"]
                .as_array()
                .expect("list")
                .len(),
            1
        );
        let unsafe_bookmark = json!({"url":"javascript:1","title":"x","favicon":"","time":6});
        assert_eq!(
            browser_library(
                &db,
                &json!({"action":"bookmark_save","bookmark":unsafe_bookmark})
            )["type"],
            "error"
        );
        assert_eq!(
            browser_library(
                &db,
                &json!({"action":"bookmark_remove","url":"https://a.test/"})
            )["type"],
            "browser_library"
        );
        assert_eq!(
            browser_library(&db, &json!({"action":"bookmark_list","query":""}))["entries"]
                .as_array()
                .expect("list")
                .len(),
            0
        );
        assert_eq!(
            browser_library(&db, &json!({"action":"clear","since":0}))["type"],
            "browser_library"
        );
        assert_eq!(
            browser_library(&db, &json!({"action":"list","query":""}))["entries"]
                .as_array()
                .expect("list")
                .len(),
            0
        );

        // Per-profile isolation, 32KB base64 favicon support, and durable open-tab state.
        let large_favicon = format!("data:image/png;base64,{}", "A".repeat(4096));
        assert_eq!(
            browser_library(
                &db,
                &json!({"action":"bookmark_save","profile_id":"work","bookmark":{"url":"https://work.test/","title":"Work","favicon":large_favicon,"time":10}})
            )["type"],
            "browser_library"
        );
        assert_eq!(
            browser_library(
                &db,
                &json!({"action":"bookmark_list","profile_id":"default","query":""})
            )["entries"]
                .as_array()
                .expect("default empty")
                .len(),
            0
        );
        assert_eq!(
            browser_library(
                &db,
                &json!({"action":"bookmark_list","profile_id":"work","query":""})
            )["entries"]
                .as_array()
                .expect("work bm")
                .len(),
            1
        );
        assert_eq!(
            browser_library(
                &db,
                &json!({"action":"tabs_save","profile_id":"work","scope_key":"standalone","state":{"tabs":[{"id":"t1","url":"https://work.test/"}],"active":"t1"}})
            )["type"],
            "browser_library"
        );
        let loaded = browser_library(
            &db,
            &json!({"action":"tabs_load","profile_id":"work","scope_key":"standalone"}),
        );
        assert_eq!(loaded["state"]["active"], "t1");
        assert_eq!(
            browser_library(
                &db,
                &json!({"action":"bookmark_list","profile_id":"../bad"})
            )["type"],
            "error"
        );
    }

    #[test]
    fn local_ports_show_only_project_previews_as_dev_servers() {
        use noyce_platform::listening_ports::{Listener, Process, Snapshot};
        let snapshot = Snapshot::from_entries(
            vec![
                Listener {
                    address: "127.0.0.1:41738".parse().unwrap(),
                    pid: Some(100),
                },
                Listener {
                    address: "0.0.0.0:5173".parse().unwrap(),
                    pid: Some(200),
                },
                Listener {
                    address: "[::1]:3000".parse().unwrap(),
                    pid: Some(300),
                },
                Listener {
                    address: "127.0.0.1:22000".parse().unwrap(),
                    pid: Some(400),
                },
                Listener {
                    address: "192.168.1.10:8080".parse().unwrap(),
                    pid: Some(500),
                },
            ],
            vec![
                Process {
                    pid: 200,
                    name: "vite".into(),
                    started_at: 1,
                },
                Process {
                    pid: 300,
                    name: "next-server".into(),
                    started_at: 2,
                },
            ],
        );
        // Only the listener a hosted chat started is a project preview; the rest are "other".
        let hosted = [HostedProject {
            child_pid: 200,
            project: "shop".into(),
        }];
        let reply = collect_local_ports(&snapshot, 100, &hosted);
        let servers = reply["servers"].as_array().expect("servers");
        assert_eq!(servers.len(), 1);
        assert_eq!(servers[0]["port"], 5173);
        assert_eq!(servers[0]["project"], "shop");
        assert_eq!(servers[0]["process"], "vite");
        assert!(servers[0].get("trust").is_none(), "no confidence label");
        let other = reply["other"].as_array().expect("other");
        let ports: Vec<u64> = other.iter().filter_map(|o| o["port"].as_u64()).collect();
        assert_eq!(
            ports,
            vec![3000, 22000],
            "own daemon and LAN-only listeners are skipped"
        );
    }

    #[tokio::test]
    async fn browser_commands_are_claimed_once_by_the_matching_session() {
        let submit = tokio::spawn(crate::browser_commands::handle(json!({
            "type": "browser_agent", "session_id": "browser-test", "action": "open", "url": "http://localhost:3000"
        })));
        tokio::task::yield_now().await;
        let poll = |session_id| {
            crate::browser_commands::handle(json!({
                "type": "browser_poll", "session_id": session_id
            }))
        };
        assert_eq!(poll("other").await["request"], Value::Null);
        let request = poll("browser-test").await["request"].clone();
        assert_eq!(request["url"], "http://localhost:3000");
        assert_eq!(poll("browser-test").await["request"], Value::Null);
        let reply = crate::browser_commands::handle(json!({
            "type": "browser_reply", "session_id": "browser-test", "id": request["id"], "stopped": true
        })).await;
        assert_eq!(reply["type"], "browser_reply");
        assert_eq!(submit.await.expect("submit")["type"], "error");
    }

    #[tokio::test]
    async fn browser_command_rejects_unsafe_addresses() {
        let result = crate::browser_commands::handle(json!({
            "type": "browser_agent", "session_id": "test", "action": "open", "url": "file:///tmp/page"
        })).await;
        assert_eq!(result["type"], "error");
    }

    #[tokio::test]
    async fn browser_poll_requires_the_local_bearer_token() {
        let app = build_router(AppState {
            db: Arc::new(Mutex::new(Database::open_in_memory().expect("database"))),
            bearer_token: "local-test-token".to_owned(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });
        let request = |auth| {
            Request::builder()
                .method("POST")
                .uri("/api/v1/command")
                .header("host", "127.0.0.1:41738")
                .header("authorization", auth)
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"type":"browser_poll","session_id":"browser-auth"}"#,
                ))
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
        assert_eq!(
            app.oneshot(request("Bearer local-test-token"))
                .await
                .expect("response")
                .status(),
            StatusCode::OK
        );
    }

    #[tokio::test]
    async fn browser_control_follows_its_setting() {
        let db = Database::open_in_memory().expect("database");
        db.set_feature_toggles(&noyce_core::FeatureToggles {
            agent_browser_control_enabled: false,
            ..noyce_core::FeatureToggles::default()
        })
        .expect("toggles");
        let app = build_router(AppState {
            db: Arc::new(Mutex::new(db)),
            bearer_token: "local-test-token".to_owned(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });
        let response = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/command")
                    .header("host", "127.0.0.1:41738")
                    .header("authorization", "Bearer local-test-token")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"type":"browser_agent","session_id":"s","action":"click","tab_id":"t","ref":"e1"}"#,
                    ))
                    .expect("request"),
            )
            .await
            .expect("response");
        let body = axum::body::to_bytes(response.into_body(), 1 << 16)
            .await
            .expect("body");
        let reply: Value = serde_json::from_slice(&body).expect("json");
        assert_eq!(reply["message"], crate::browser_commands::CONTROL_OFF);
    }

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

//! Supabase configuration and auth session handlers.

use super::*;

pub(super) async fn supabase_config_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let mut url = noyce_core::env::var("SUPABASE_URL").unwrap_or_default();
    let mut key = noyce_core::env::var("SUPABASE_KEY").unwrap_or_default();

    if url.is_empty() || key.is_empty() {
        let env_file = noyce_platform::noyce_home().join("supabase.env");
        if let Ok(content) = std::fs::read_to_string(env_file) {
            for line in content.lines() {
                let trimmed = line.trim();
                let Some(entry) = trimmed
                    .strip_prefix("NOYCE_")
                    .or_else(|| trimmed.strip_prefix("GNOMCODE_"))
                else {
                    continue;
                };
                if let Some(rest) = entry.strip_prefix("SUPABASE_URL=") {
                    url = rest.trim().to_owned();
                } else if let Some(rest) = entry.strip_prefix("SUPABASE_KEY=") {
                    key = rest.trim().to_owned();
                }
            }
        }
    }

    Ok((
        cors_headers(),
        Json(json!({
            "supabase_url": url,
            "supabase_key": key,
        })),
    ))
}

pub(super) fn session_file_path() -> std::path::PathBuf {
    noyce_platform::noyce_home().join("session.json")
}

pub(super) async fn auth_session_get_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let path = session_file_path();
    let session = std::fs::read(&path)
        .ok()
        .and_then(|raw| serde_json::from_slice::<Value>(&raw).ok());
    let paired = session.as_ref().is_some_and(|session| {
        session
            .pointer("/user/id")
            .and_then(Value::as_str)
            .is_some()
            && session["access_token"]
                .as_str()
                .is_some_and(|value| !value.is_empty())
            && session["refresh_token"]
                .as_str()
                .is_some_and(|value| !value.is_empty())
    });
    let email = session
        .as_ref()
        .and_then(|session| session.pointer("/user/email"))
        .and_then(Value::as_str);
    Ok((
        cors_headers(),
        Json(json!({
            "paired": paired,
            "email": email,
            // Signed out from another device, not by the person here.
            "ended": !paired && crate::account_devices::lost::ended_at(&path).is_some(),
        })),
    ))
}

pub(super) async fn auth_session_post_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(payload): Json<serde_json::Value>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let client = crate::loopback_http::client_builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let (base, key) = crate::sync::cloud_config();
    crate::sync::validate_session(&client, &base, &key, &payload)
        .await
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    complete_cloud_sign_in(&payload).await?;
    Ok((cors_headers(), Json(json!({ "success": true }))))
}

pub(super) async fn auth_signin_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(payload): Json<Value>,
) -> Result<Json<Value>, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let email = payload["email"]
        .as_str()
        .filter(|value| value.len() <= 320 && value.contains('@'))
        .ok_or(StatusCode::BAD_REQUEST)?;
    let password = payload["password"]
        .as_str()
        .filter(|value| !value.is_empty() && value.len() <= 1024)
        .ok_or(StatusCode::BAD_REQUEST)?;
    let client = https_client()?;
    let (base, key) = crate::sync::cloud_config();
    let response = client
        .post(format!("{base}/auth/v1/token?grant_type=password"))
        .header("apikey", &key)
        .json(&json!({"email":email,"password":password}))
        .send()
        .await
        .map_err(|_| StatusCode::BAD_GATEWAY)?;
    match response.status() {
        status if status.is_success() => {}
        StatusCode::TOO_MANY_REQUESTS => return Err(StatusCode::TOO_MANY_REQUESTS),
        status if status.is_server_error() => return Err(StatusCode::BAD_GATEWAY),
        _ => return Err(StatusCode::UNAUTHORIZED),
    }
    let session = response
        .json::<Value>()
        .await
        .map_err(|_| StatusCode::UNPROCESSABLE_ENTITY)?;
    complete_cloud_sign_in(&session).await?;
    Ok(Json(json!({"success":true})))
}

/// Saves a Supabase session. Signing in turns nothing on by itself: Remote and the account
/// sharing switches stay as they were until the person changes them in Settings. A reply with
/// no user or access token is `UNPROCESSABLE_ENTITY`, so it is not reported as unreachable.
async fn complete_cloud_sign_in(session: &Value) -> Result<(), StatusCode> {
    if session
        .pointer("/user/id")
        .and_then(Value::as_str)
        .is_none()
        || session["access_token"].as_str().is_none()
    {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }
    crate::sync::save_cloud_session(&session_file_path(), session)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

/// One desktop OAuth sign-in in flight: PKCE verifier and when it started.
static PENDING_OAUTH: std::sync::Mutex<Option<(String, std::time::Instant)>> =
    std::sync::Mutex::new(None);
const OAUTH_TTL: std::time::Duration = std::time::Duration::from_secs(600);

fn https_client() -> Result<reqwest::Client, StatusCode> {
    crate::loopback_http::client_builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)
}

/// RFC 7636 S256 code challenge: unpadded base64url of SHA-256(verifier).
pub(crate) fn pkce_challenge(verifier: &str) -> String {
    use sha2::Digest;
    noyce_core::file_preview::encode_base64(&sha2::Sha256::digest(verifier.as_bytes()))
        .replace('+', "-")
        .replace('/', "_")
        .trim_end_matches('=')
        .to_owned()
}

/// Starts browser sign-in with GitHub or Google (SPEC 3.15). Returns the URL the console opens
/// in the system browser; the provider returns to `/auth/callback` on this loopback port. With
/// `out_of_band` (`noyce account login`, ADR 0068) it returns to a website page that only shows
/// the code, for a machine whose loopback the signing-in browser cannot reach.
pub(super) async fn auth_oauth_start_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(payload): Json<Value>,
) -> Result<Json<Value>, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let provider = match payload["provider"].as_str() {
        Some(p @ ("github" | "google")) => p,
        _ => return Err(StatusCode::BAD_REQUEST),
    };
    let redirect = if payload["out_of_band"] == true {
        let site =
            noyce_core::branding::branding().map_or("https://noyce.dev", |b| b.base_url.as_str());
        format!("{site}/auth/cli")
    } else {
        let port = headers
            .get("host")
            .and_then(|h| h.to_str().ok())
            .and_then(|h| h.rsplit_once(':'))
            .and_then(|(_, port)| port.parse::<u16>().ok())
            .ok_or(StatusCode::BAD_REQUEST)?;
        format!("http://127.0.0.1:{port}/auth/callback")
    };
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let verifier: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let challenge = pkce_challenge(&verifier);
    *PENDING_OAUTH
        .lock()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)? =
        Some((verifier, std::time::Instant::now()));
    let (base, _) = crate::sync::cloud_config();
    let url = reqwest::Url::parse_with_params(
        &format!("{base}/auth/v1/authorize"),
        &[
            ("provider", provider),
            ("redirect_to", redirect.as_str()),
            ("code_challenge", challenge.as_str()),
            ("code_challenge_method", "s256"),
        ],
    )
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(json!({"url": url.as_str()})))
}

fn callback_page(ok: bool) -> axum::response::Html<String> {
    let (title, body) = if ok {
        (
            "Signed in",
            "Noyce is connected to your account. You can close this tab and return to the app.",
        )
    } else {
        (
            "Sign-in did not finish",
            "Start sign-in again from Noyce. The link works once and expires after 10 minutes.",
        )
    };
    axum::response::Html(format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>Noyce</title><style>body{{margin:0;min-height:100vh;display:grid;place-items:center;background:#0f1117;color:#e6e8ee;font:16px system-ui,sans-serif;text-align:center;padding:16px}}p{{color:#9aa1b2}}</style></head><body><main><h1>{title}</h1><p>{body}</p></main></body></html>"
    ))
}

/// Provider return for desktop OAuth. The browser holds no bearer, so this only completes the
/// pending flow (the console's, or a waiting `noyce account login`'s): the code is useless
/// without the in-memory verifier. A stray request can end a waiting sign-in, nothing more.
pub(super) async fn auth_callback_handler(
    headers: HeaderMap,
    State(_): State<AppState>,
    axum::extract::Query(query): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> impl IntoResponse {
    let loopback = headers
        .get("host")
        .and_then(|h| h.to_str().ok())
        .map(|h| h.split(':').next().unwrap_or(h))
        .is_some_and(|h| h == "127.0.0.1" || h == "localhost");
    let Some(code) = query.get("code").filter(|_| loopback) else {
        return callback_page(false);
    };
    callback_page(finish_pending_oauth(code).await.is_ok())
}

/// The account service answered, but not with a session this version understands.
const UNREADABLE_SESSION: &str = "Your account answered with a session this version of Noyce cannot read. Update Noyce, then run `noyce account login` again.";

/// `noyce account login`: finishes the pending out-of-band sign-in with the code the person
/// pasted from the website page. Errors carry a sentence the CLI shows as is.
pub(super) async fn auth_oauth_finish_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(payload): Json<Value>,
) -> Result<axum::response::Response, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let code = payload["code"].as_str().unwrap_or_default().trim();
    let (status, error) = match finish_pending_oauth(code).await {
        Ok(()) => return Ok(Json(json!({"success": true})).into_response()),
        Err(StatusCode::BAD_REQUEST) => (
            StatusCode::BAD_REQUEST,
            "That is not the code the sign-in page shows. Run `noyce account login` again and copy the whole code.",
        ),
        Err(StatusCode::GONE) => (
            StatusCode::GONE,
            "No sign-in is waiting: it expired, or another sign-in on this computer replaced it. Run `noyce account login` again.",
        ),
        Err(StatusCode::UNAUTHORIZED) => (
            StatusCode::UNAUTHORIZED,
            "Your account did not accept that code. It may have expired (paste it within 5 minutes), been used already, or another sign-in on this computer replaced this one. Run `noyce account login` again.",
        ),
        Err(StatusCode::INTERNAL_SERVER_ERROR) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Signed in, but this computer could not save the session. Check that the Noyce data folder is writable, then run `noyce account login` again.",
        ),
        Err(StatusCode::UNPROCESSABLE_ENTITY) => {
            (StatusCode::UNPROCESSABLE_ENTITY, UNREADABLE_SESSION)
        }
        Err(_) => (
            StatusCode::BAD_GATEWAY,
            "Noyce could not reach your account. Check your internet connection, then run `noyce account login` again.",
        ),
    };
    Ok((status, Json(json!({ "error": error }))).into_response())
}

/// Trades a provider code for a session with the pending verifier and saves it. A malformed code
/// leaves the sign-in waiting; any other outcome ends it, so each sign-in gets one try.
async fn finish_pending_oauth(code: &str) -> Result<(), StatusCode> {
    let well_formed = code.len() <= 512
        && !code.is_empty()
        && code
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if !well_formed {
        return Err(StatusCode::BAD_REQUEST);
    }
    let pending = PENDING_OAUTH
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
    let Some((verifier, _)) = pending.filter(|(_, started)| started.elapsed() <= OAUTH_TTL) else {
        return Err(StatusCode::GONE);
    };
    let client = https_client()?;
    let (base, key) = crate::sync::cloud_config();
    let response = client
        .post(format!("{base}/auth/v1/token?grant_type=pkce"))
        .header("apikey", &key)
        .json(&json!({"auth_code": code, "code_verifier": verifier}))
        .send()
        .await
        .map_err(|_| StatusCode::BAD_GATEWAY)?;
    if response.status().is_client_error() {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let session = response
        .error_for_status()
        .map_err(|_| StatusCode::BAD_GATEWAY)?
        .json::<Value>()
        .await
        .map_err(|_| StatusCode::UNPROCESSABLE_ENTITY)?;
    complete_cloud_sign_in(&session).await
}

pub(super) async fn auth_session_delete_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let path = session_file_path();
    if let Ok(bytes) = tokio::fs::read(&path).await
        && let Ok(session) = serde_json::from_slice::<Value>(&bytes)
        && let Some(owner) = session.pointer("/user/id").and_then(Value::as_str)
    {
        state
            .remote
            .devices
            .disconnect_owner(owner)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    }
    state
        .remote
        .devices
        .disconnect()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    state
        .remote
        .revoke()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let token = tokio::fs::read(&path).await.ok();
    crate::sync::remove_cloud_session(&path)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    // The account forgets this sign-in too, so it does not stay in the list of sign-ins and its
    // token is worth nothing. Signing out here never waits for that.
    if let Some(token) = token
        .and_then(|raw| serde_json::from_slice::<Value>(&raw).ok())
        .and_then(|session| session["access_token"].as_str().map(str::to_owned))
    {
        tokio::spawn(async move {
            let Ok(client) = https_client() else { return };
            let (base, key) = crate::sync::cloud_config();
            let _ = client
                .post(format!("{base}/auth/v1/logout?scope=local"))
                .header("apikey", &key)
                .bearer_auth(token)
                .send()
                .await;
        });
    }
    Ok((cors_headers(), Json(json!({ "success": true }))))
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn signing_in_saves_the_session_and_turns_nothing_on() {
        // Run in a child so the test never touches the real NOYCE_HOME.
        if std::env::var_os("NOYCE_SIGN_IN_TEST").is_none() {
            let home = tempfile::tempdir().expect("home");
            let result = std::process::Command::new(std::env::current_exe().expect("exe"))
                .args([
                    "api::account::tests::signing_in_saves_the_session_and_turns_nothing_on",
                    "--exact",
                ])
                .env("NOYCE_HOME", home.path())
                .env("NOYCE_SIGN_IN_TEST", "1")
                .output()
                .expect("child");
            assert!(
                result.status.success(),
                "{}{}",
                String::from_utf8_lossy(&result.stdout),
                String::from_utf8_lossy(&result.stderr)
            );
            return;
        }
        let session = serde_json::json!({
            "access_token": "synthetic",
            "refresh_token": "synthetic",
            "user": {"id": "70000000-0000-0000-0000-000000000007"}
        });
        super::complete_cloud_sign_in(&session)
            .await
            .expect("sign in");
        let home = noyce_platform::noyce_home();
        assert!(home.join("session.json").exists());
        assert!(
            !home.join("remote-devices").exists(),
            "signing in must not record Remote consent"
        );
        let db = noyce_store::Database::open_in_memory().expect("db");
        assert!(
            !db.get_feature_toggles()
                .expect("toggles")
                .account_sync_enabled
        );
    }

    /// `noyce account login` on a machine with no browser: the provider returns to a website
    /// page that shows the code, and the person pastes it. Runs in a child process with its own
    /// Noyce home, pointed at a stand-in account service on loopback.
    #[tokio::test]
    async fn out_of_band_sign_in_takes_one_pasted_code() {
        use axum::body::Body;
        use axum::http::{Request, StatusCode};
        use serde_json::{Value, json};
        use tower::ServiceExt as _;

        if std::env::var_os("NOYCE_OOB_SIGN_IN_TEST").is_none() {
            let service = axum::Router::new().route(
                "/auth/v1/token",
                axum::routing::post(|axum::Json(body): axum::Json<Value>| async move {
                    let verifier = body["code_verifier"].as_str().unwrap_or_default();
                    let session = json!({
                        "access_token": "synthetic",
                        "refresh_token": "synthetic",
                        "user": {"id": "70000000-0000-0000-0000-000000000007", "email": "cli@example.com"}
                    });
                    // Password sign-ins pick the account service's answer by address.
                    match body["email"].as_str() {
                        Some("busy@example.com") => (StatusCode::TOO_MANY_REQUESTS, axum::Json(json!({}))),
                        Some("down@example.com") => (StatusCode::SERVICE_UNAVAILABLE, axum::Json(json!({}))),
                        Some("odd@example.com") => (StatusCode::OK, axum::Json(json!({"user": {}}))),
                        Some(_) => (StatusCode::BAD_REQUEST, axum::Json(json!({}))),
                        None if body["auth_code"] == "good-code" && verifier.len() == 64 => {
                            (StatusCode::OK, axum::Json(session))
                        }
                        None => (StatusCode::BAD_REQUEST, axum::Json(json!({}))),
                    }
                }),
            );
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind");
            let port = listener.local_addr().expect("addr").port();
            tokio::spawn(async move { axum::serve(listener, service).await });
            let home = tempfile::tempdir().expect("home");
            let result = tokio::process::Command::new(std::env::current_exe().expect("exe"))
                .args([
                    "api::account::tests::out_of_band_sign_in_takes_one_pasted_code",
                    "--exact",
                ])
                .env("NOYCE_HOME", home.path())
                .env("NOYCE_SUPABASE_URL", format!("http://127.0.0.1:{port}"))
                .env("NOYCE_SUPABASE_KEY", "synthetic")
                .env("NOYCE_TEST_ALLOW_LOOPBACK_HTTP", "1")
                .env("NOYCE_OOB_SIGN_IN_TEST", "1")
                .output()
                .await
                .expect("child");
            let stdout = String::from_utf8_lossy(&result.stdout);
            assert!(result.status.success(), "{stdout}");
            assert!(stdout.contains("1 passed"), "the child must run: {stdout}");
            return;
        }
        let app = super::super::build_router(super::super::AppState {
            db: std::sync::Arc::new(tokio::sync::Mutex::new(
                noyce_store::Database::open_in_memory().expect("db"),
            )),
            bearer_token: "oob".into(),
            orchestrator: None,
            remote: std::sync::Arc::new(crate::remote::RemoteManager::new()),
        });
        let send = |method: &str, path: &str, body: Value| {
            let request = Request::builder()
                .method(method)
                .uri(path)
                .header("Host", "127.0.0.1")
                .header("Authorization", "Bearer oob")
                .header("Content-Type", "application/json")
                .body(Body::from(body.to_string()))
                .expect("request");
            let app = app.clone();
            async move {
                let response = app.oneshot(request).await.expect("response");
                let status = response.status();
                let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024)
                    .await
                    .expect("body");
                (
                    status,
                    serde_json::from_slice::<Value>(&bytes).unwrap_or_default(),
                )
            }
        };
        let start = json!({"provider": "github", "out_of_band": true});
        let finish = |code: &str| json!({ "code": code });

        // Password sign-in: say why it failed, never "could not reach" for a refusal.
        for (email, expected) in [
            ("busy@example.com", StatusCode::TOO_MANY_REQUESTS),
            ("down@example.com", StatusCode::BAD_GATEWAY),
            ("odd@example.com", StatusCode::UNPROCESSABLE_ENTITY),
            ("wrong@example.com", StatusCode::UNAUTHORIZED),
        ] {
            let body = json!({"email": email, "password": "synthetic"});
            let (status, _) = send("POST", "/api/v1/auth/signin", body).await;
            assert_eq!(status, expected, "{email}");
        }

        // Nothing started: the person is told to start again.
        let (status, body) = send("POST", "/api/v1/auth/oauth/finish", finish("good-code")).await;
        assert_eq!(status, StatusCode::GONE);
        assert!(
            body["error"]
                .as_str()
                .unwrap_or_default()
                .contains("noyce account login")
        );

        // The host header carries no port: an out-of-band sign-in does not return to loopback.
        let (status, body) = send("POST", "/api/v1/auth/oauth/start", start.clone()).await;
        assert_eq!(status, StatusCode::OK);
        let url = reqwest::Url::parse(body["url"].as_str().expect("url")).expect("parse");
        let query: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
        let site = noyce_core::branding::branding()
            .expect("branding")
            .base_url
            .clone();
        assert_eq!(query["redirect_to"], format!("{site}/auth/cli"));
        assert_eq!(query["code_challenge_method"], "s256");

        // A paste that is not a code is refused without using up the sign-in.
        let (status, _) = send("POST", "/api/v1/auth/oauth/finish", finish("not a code!")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        // A code the account service refuses ends this sign-in: it works once.
        let (status, body) = send("POST", "/api/v1/auth/oauth/finish", finish("wrong-code")).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert!(
            body["error"]
                .as_str()
                .unwrap_or_default()
                .contains("noyce account login")
        );
        let (status, _) = send("POST", "/api/v1/auth/oauth/finish", finish("good-code")).await;
        assert_eq!(status, StatusCode::GONE);

        // An expired sign-in is refused before any network call.
        let (status, _) = send("POST", "/api/v1/auth/oauth/start", start.clone()).await;
        assert_eq!(status, StatusCode::OK);
        if let Some((_, started)) = super::PENDING_OAUTH.lock().expect("pending").as_mut() {
            *started = std::time::Instant::now()
                .checked_sub(super::OAUTH_TTL + std::time::Duration::from_secs(1))
                .expect("past");
        }
        let (status, _) = send("POST", "/api/v1/auth/oauth/finish", finish("good-code")).await;
        assert_eq!(status, StatusCode::GONE);

        // The desktop flow still returns to loopback and finishes through the same exchange.
        let desktop_start = Request::builder()
            .method("POST")
            .uri("/api/v1/auth/oauth/start")
            .header("Host", "127.0.0.1:41738")
            .header("Authorization", "Bearer oob")
            .header("Content-Type", "application/json")
            .body(Body::from(json!({"provider": "github"}).to_string()))
            .expect("request");
        let response = app.clone().oneshot(desktop_start).await.expect("response");
        assert_eq!(response.status(), StatusCode::OK);
        let callback = Request::builder()
            .uri("/auth/callback?code=good-code")
            .header("Host", "127.0.0.1")
            .body(Body::empty())
            .expect("request");
        let response = app.clone().oneshot(callback).await.expect("response");
        let page = axum::body::to_bytes(response.into_body(), 64 * 1024)
            .await
            .expect("page");
        assert!(String::from_utf8_lossy(&page).contains("<h1>Signed in</h1>"));
        let (_, body) = send("GET", "/api/v1/auth/session", Value::Null).await;
        assert_eq!(body["paired"], true);
        std::fs::remove_file(super::session_file_path()).expect("sign out");
        let (_, body) = send("GET", "/api/v1/auth/session", Value::Null).await;
        assert_eq!(body["paired"], false);

        // The right code signs in exactly like the desktop: same session file, same state.
        let (status, _) = send("POST", "/api/v1/auth/oauth/start", start).await;
        assert_eq!(status, StatusCode::OK);
        let (status, _) = send("POST", "/api/v1/auth/oauth/finish", finish(" good-code\n")).await;
        assert_eq!(status, StatusCode::OK);
        let (status, body) = send("GET", "/api/v1/auth/session", Value::Null).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["paired"], true);
        assert_eq!(body["email"], "cli@example.com");
    }

    #[test]
    fn pkce_challenge_is_unpadded_base64url_sha256() {
        assert_eq!(
            super::pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gXr1Q8ylA"),
            // Python: base64.urlsafe_b64encode(hashlib.sha256(v).digest()).rstrip(b"=")
            "FgsCsZiDyRueoKIjFF_6HwgT0n_-DpVbNU5hTO-lWyw"
        );
    }
}

//! Native Spotify Web API + Connect integration (ADR: Native Spotify Integration).
//!
//! Stores OAuth tokens in the OS secret store via `noyce_platform::secrets`, falling
//! back to `noyce_platform::write_private_file` (`spotify-credentials.json`) only when
//! no OS secret store is available, and never in SQLite, `session.json`, account sync,
//! or logs. Never logs track titles, artists, playlists, search queries, or OAuth tokens.

use axum::{
    extract::{Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{Html, IntoResponse, Json},
};
use noyce_core::spotify::{
    SPOTIFY_API_BASE, SPOTIFY_TOKEN_URL, SpotifyAlbum, SpotifyConfigPublic, SpotifyDevice,
    SpotifyErrorKind, SpotifyPlaybackState, SpotifyPlaylist, SpotifyRepeatState,
    SpotifySearchResults, SpotifyTrack, build_authorize_url, classify_api_error, constant_time_eq,
    is_allowed_image_url, is_missing_permission, is_valid_client_id, is_valid_spotify_id,
    is_valid_spotify_uri, pick_local_device, pkce_challenge, validate_callback_query,
};
use noyce_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fmt;
use std::path::{Path as StdPath, PathBuf};
use std::sync::{Arc, LazyLock, Mutex as StdMutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::Mutex;

use crate::api::{AppState, cors_headers, validate_auth};
use crate::claude_token::{SecretStore, Store};

const CONFIG_PREF_KEY: &str = "spotify_config";
const CREDENTIALS_FILE: &str = "spotify-credentials.json";
const SPOTIFY_SECRET_NAME: &str = "spotify_oauth_tokens";
const OAUTH_TTL: Duration = Duration::from_secs(600);
const HTTP_TIMEOUT: Duration = Duration::from_secs(15);
const PLAYBACK_CACHE_TTL: Duration = Duration::from_millis(1200);
const MAX_ART_BYTES: usize = 2 * 1024 * 1024;
const TOKEN_REFRESH_SKEW_SECS: u64 = 60;

/// Non-secret Spotify configuration persisted in SQLite `desktop_preferences`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct SpotifyConfig {
    /// Bring-your-own Spotify Developer App Client ID.
    #[serde(default)]
    pub client_id: String,
    /// Optional preferred Spotify Connect device ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preferred_device_id: Option<String>,
}

/// Secret OAuth tokens persisted only via `write_private_file`.
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
struct SpotifyTokens {
    access_token: String,
    refresh_token: String,
    expires_at_unix_secs: u64,
    #[serde(default)]
    scopes: Vec<String>,
}

impl fmt::Debug for SpotifyTokens {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SpotifyTokens")
            .field("access_token", &"<REDACTED>")
            .field("refresh_token", &"<REDACTED>")
            .field("expires_at_unix_secs", &self.expires_at_unix_secs)
            .field("scopes", &self.scopes)
            .finish()
    }
}

#[derive(Clone)]
struct PendingOAuth {
    verifier: String,
    state: String,
    client_id: String,
    redirect_uri: String,
    started: Instant,
}

#[derive(Clone)]
struct CachedPlayback {
    fetched_at: Instant,
    state: Option<SpotifyPlaybackState>,
}

/// Overridable endpoints for unit tests with a local mock HTTP server.
#[derive(Clone, Debug)]
struct SpotifyEndpoints {
    token_url: String,
    api_base: String,
}

impl Default for SpotifyEndpoints {
    fn default() -> Self {
        Self {
            token_url: SPOTIFY_TOKEN_URL.to_owned(),
            api_base: SPOTIFY_API_BASE.to_owned(),
        }
    }
}

static PENDING_OAUTH: LazyLock<StdMutex<Option<PendingOAuth>>> =
    LazyLock::new(|| StdMutex::new(None));
static TOKEN_REFRESH_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));
static RATE_LIMIT_UNTIL: LazyLock<StdMutex<Option<Instant>>> =
    LazyLock::new(|| StdMutex::new(None));
static PLAYBACK_CACHE: LazyLock<StdMutex<Option<CachedPlayback>>> =
    LazyLock::new(|| StdMutex::new(None));

/// Error type for Spotify operations. Never includes tokens or track metadata in messages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpotifyError {
    /// Classified error kind for UI handling.
    pub kind: SpotifyErrorKind,
    /// Safe user-facing message.
    pub message: String,
}

impl SpotifyError {
    fn new(kind: SpotifyErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    fn status_code(&self) -> StatusCode {
        match self.kind {
            SpotifyErrorKind::Unauthorized => StatusCode::UNAUTHORIZED,
            SpotifyErrorKind::PremiumRequired | SpotifyErrorKind::Forbidden => {
                StatusCode::FORBIDDEN
            }
            SpotifyErrorKind::NoActiveDevice | SpotifyErrorKind::DeviceNotFound => {
                StatusCode::NOT_FOUND
            }
            SpotifyErrorKind::RateLimited => StatusCode::TOO_MANY_REQUESTS,
            SpotifyErrorKind::Network => StatusCode::BAD_GATEWAY,
        }
    }
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn default_credentials_path() -> PathBuf {
    noyce_platform::noyce_home().join(CREDENTIALS_FILE)
}

fn env_client_id() -> Option<String> {
    noyce_core::env::var("SPOTIFY_CLIENT_ID")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| is_valid_client_id(s))
}

fn load_config(db: &Database) -> SpotifyConfig {
    let mut cfg: SpotifyConfig = db
        .conn_query_pref(CONFIG_PREF_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    if cfg.client_id.trim().is_empty()
        && let Some(env_id) = env_client_id()
    {
        cfg.client_id = env_id;
    }
    cfg
}

fn save_config(db: &Database, cfg: &SpotifyConfig) -> Result<(), String> {
    let raw = serde_json::to_string(cfg).map_err(|e| e.to_string())?;
    db.conn_execute_pref(CONFIG_PREF_KEY, &raw)
        .map_err(|e| e.to_string())
}

struct OsSpotifyStore;

impl SecretStore for OsSpotifyStore {
    fn load(&self) -> Result<Option<String>, ()> {
        noyce_platform::secrets::load_secret(SPOTIFY_SECRET_NAME)
            .map(|v| v.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()))
            .map_err(|_| ())
    }

    fn save(&self, token: &str) -> Result<(), ()> {
        noyce_platform::secrets::save_secret(SPOTIFY_SECRET_NAME, token).map_err(|_| ())
    }

    fn delete(&self) -> Result<(), ()> {
        noyce_platform::secrets::delete_secret(SPOTIFY_SECRET_NAME).map_err(|_| ())
    }
}

fn os_spotify_store() -> Store {
    Arc::new(OsSpotifyStore)
}

fn parse_tokens_json(raw: &[u8]) -> Option<SpotifyTokens> {
    let parsed: SpotifyTokens = serde_json::from_slice(raw).ok()?;
    if parsed.access_token.trim().is_empty() || parsed.refresh_token.trim().is_empty() {
        return None;
    }
    Some(parsed)
}

fn read_tokens_at(path: &StdPath) -> Option<SpotifyTokens> {
    let bytes = std::fs::read(path).ok()?;
    parse_tokens_json(&bytes)
}

fn write_tokens_at(path: &StdPath, tokens: &SpotifyTokens) -> Result<(), String> {
    let bytes = serde_json::to_vec(tokens).map_err(|e| e.to_string())?;
    noyce_platform::write_private_file(path, &bytes).map_err(|e| e.to_string())
}

fn remove_tokens_at(path: &StdPath) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err.to_string()),
    }
}

fn read_tokens_with_store(
    store: &dyn SecretStore,
    fallback_path: &StdPath,
) -> Option<SpotifyTokens> {
    match store.load() {
        Ok(Some(raw)) => {
            let parsed = parse_tokens_json(raw.as_bytes())?;
            let _ = remove_tokens_at(fallback_path);
            Some(parsed)
        }
        Ok(None) => {
            let legacy = read_tokens_at(fallback_path)?;
            if let Ok(raw) = serde_json::to_string(&legacy)
                && store.save(&raw).is_ok()
            {
                let _ = remove_tokens_at(fallback_path);
            }
            Some(legacy)
        }
        Err(()) => read_tokens_at(fallback_path),
    }
}

fn write_tokens_with_store(
    store: &dyn SecretStore,
    fallback_path: &StdPath,
    tokens: &SpotifyTokens,
) -> Result<(), String> {
    let raw = serde_json::to_string(tokens).map_err(|e| e.to_string())?;
    if store.save(&raw).is_ok() {
        let _ = remove_tokens_at(fallback_path);
        Ok(())
    } else {
        write_tokens_at(fallback_path, tokens)
    }
}

fn remove_tokens_with_store(
    store: &dyn SecretStore,
    fallback_path: &StdPath,
) -> Result<(), String> {
    let store_cleared = store.delete().is_ok() || matches!(store.load(), Ok(None));
    let file_res = remove_tokens_at(fallback_path);
    if !store_cleared {
        return Err("Could not remove the Spotify tokens from the secret store.".to_owned());
    }
    file_res
}

async fn read_tokens_async(store: &Store, fallback_path: &StdPath) -> Option<SpotifyTokens> {
    let store = Arc::clone(store);
    let path = fallback_path.to_path_buf();
    tokio::task::spawn_blocking(move || read_tokens_with_store(store.as_ref(), &path))
        .await
        .ok()
        .flatten()
}

async fn write_tokens_async(
    store: &Store,
    fallback_path: &StdPath,
    tokens: SpotifyTokens,
) -> Result<(), String> {
    let store = Arc::clone(store);
    let path = fallback_path.to_path_buf();
    tokio::task::spawn_blocking(move || write_tokens_with_store(store.as_ref(), &path, &tokens))
        .await
        .map_err(|e| e.to_string())?
}

async fn remove_tokens_async(store: &Store, fallback_path: &StdPath) -> Result<(), String> {
    let store = Arc::clone(store);
    let path = fallback_path.to_path_buf();
    tokio::task::spawn_blocking(move || remove_tokens_with_store(store.as_ref(), &path))
        .await
        .map_err(|e| e.to_string())?
}

fn parse_host_port(raw: &str) -> (&str, Option<u16>) {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix('[')
        && let Some((host, after)) = rest.split_once(']')
    {
        let port = after.strip_prefix(':').and_then(|p| p.parse::<u16>().ok());
        return (host, port);
    }
    if trimmed.matches(':').count() == 1
        && let Some((host, p)) = trimmed.rsplit_once(':')
    {
        return (host, p.parse::<u16>().ok());
    }
    (trimmed, None)
}

fn redirect_uri_from_headers(headers: &HeaderMap) -> String {
    let port = headers
        .get("host")
        .and_then(|h| h.to_str().ok())
        .and_then(|h| parse_host_port(h).1)
        .unwrap_or(41738);
    format!("http://127.0.0.1:{port}/spotify/callback")
}

fn is_loopback_host(headers: &HeaderMap) -> bool {
    headers
        .get("host")
        .and_then(|h| h.to_str().ok())
        .map(|h| parse_host_port(h).0)
        .is_some_and(|h| matches!(h, "127.0.0.1" | "localhost" | "::1"))
}

fn http_client() -> Result<reqwest::Client, SpotifyError> {
    reqwest::Client::builder()
        .timeout(HTTP_TIMEOUT)
        .build()
        .map_err(|_| {
            SpotifyError::new(
                SpotifyErrorKind::Network,
                "Could not initialize HTTP client.",
            )
        })
}

fn check_rate_limit() -> Result<(), SpotifyError> {
    if let Ok(guard) = RATE_LIMIT_UNTIL.lock()
        && let Some(until) = *guard
        && Instant::now() < until
    {
        return Err(SpotifyError::new(
            SpotifyErrorKind::RateLimited,
            "Spotify rate limit active. Wait a moment and try again.",
        ));
    }
    Ok(())
}

fn record_rate_limit(retry_after_header: Option<&reqwest::header::HeaderValue>) {
    let secs = retry_after_header
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(5)
        .clamp(1, 120);
    if let Ok(mut guard) = RATE_LIMIT_UNTIL.lock() {
        *guard = Some(Instant::now() + Duration::from_secs(secs));
    }
}

fn clear_playback_cache() {
    if let Ok(mut guard) = PLAYBACK_CACHE.lock() {
        *guard = None;
    }
}

/// `GET /api/v1/spotify/config`
pub(crate) async fn get_config_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let redirect_uri = redirect_uri_from_headers(&headers);
    let cfg = {
        let db = state.db.lock().await;
        load_config(&db)
    };
    let has_tokens = read_tokens_async(&os_spotify_store(), &default_credentials_path())
        .await
        .is_some();
    let connected = has_tokens && is_valid_client_id(&cfg.client_id);
    Ok((
        cors_headers(),
        Json(SpotifyConfigPublic {
            client_id: cfg.client_id,
            preferred_device_id: cfg.preferred_device_id,
            has_tokens,
            connected,
            redirect_uri,
        }),
    ))
}

#[derive(Deserialize)]
pub(crate) struct PutSpotifyConfigPayload {
    #[serde(default)]
    client_id: String,
    #[serde(default)]
    preferred_device_id: Option<String>,
}

/// `PUT /api/v1/spotify/config`
pub(crate) async fn put_config_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(payload): Json<PutSpotifyConfigPayload>,
) -> Result<impl IntoResponse, (StatusCode, Json<Value>)> {
    put_config_with_store(
        &headers,
        &state,
        payload,
        &os_spotify_store(),
        &default_credentials_path(),
    )
    .await
}

async fn put_config_with_store(
    headers: &HeaderMap,
    state: &AppState,
    payload: PutSpotifyConfigPayload,
    store: &Store,
    creds_path: &StdPath,
) -> Result<(HeaderMap, Json<SpotifyConfigPublic>), (StatusCode, Json<Value>)> {
    validate_auth(headers, &state.bearer_token)
        .map_err(|s| (s, Json(json!({ "error": "Unauthorized" }))))?;
    let client_id = payload.client_id.trim().to_owned();
    if !client_id.is_empty() && !is_valid_client_id(&client_id) {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "Spotify Client ID must be 16 to 64 alphanumeric characters." })),
        ));
    }
    let preferred_device_id = payload
        .preferred_device_id
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty() && s.len() <= 128);
    let cfg = SpotifyConfig {
        client_id,
        preferred_device_id,
    };
    let client_id_changed = {
        let db = state.db.lock().await;
        let prev = load_config(&db);
        save_config(&db, &cfg).map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": "Could not save Spotify configuration." })),
            )
        })?;
        prev.client_id != cfg.client_id
    };
    if client_id_changed {
        if let Ok(mut slot) = PENDING_OAUTH.lock() {
            *slot = None;
        }
        clear_playback_cache();
        let _ = remove_tokens_async(store, creds_path).await;
    }
    let redirect_uri = redirect_uri_from_headers(headers);
    let has_tokens = read_tokens_async(store, creds_path).await.is_some();
    let connected = has_tokens && is_valid_client_id(&cfg.client_id);
    Ok((
        cors_headers(),
        Json(SpotifyConfigPublic {
            client_id: cfg.client_id,
            preferred_device_id: cfg.preferred_device_id,
            has_tokens,
            connected,
            redirect_uri,
        }),
    ))
}

/// `POST /api/v1/spotify/oauth/start`
pub(crate) async fn oauth_start_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, (StatusCode, Json<Value>)> {
    validate_auth(&headers, &state.bearer_token)
        .map_err(|s| (s, Json(json!({ "error": "Unauthorized" }))))?;
    let redirect_uri = redirect_uri_from_headers(&headers);
    let cfg = {
        let db = state.db.lock().await;
        load_config(&db)
    };
    if !is_valid_client_id(&cfg.client_id) {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "Enter a valid Spotify Client ID first." })),
        ));
    }
    let url = start_oauth(&cfg.client_id, &redirect_uri).map_err(|err| {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": err })),
        )
    })?;
    Ok((cors_headers(), Json(json!({ "url": url }))))
}

fn start_oauth(client_id: &str, redirect_uri: &str) -> Result<String, String> {
    let mut verifier_bytes = [0u8; 32];
    let mut state_bytes = [0u8; 16];
    getrandom::fill(&mut verifier_bytes).map_err(|_| "Could not generate PKCE verifier.")?;
    getrandom::fill(&mut state_bytes).map_err(|_| "Could not generate OAuth state.")?;
    let verifier: String = verifier_bytes.iter().map(|b| format!("{b:02x}")).collect();
    let state: String = state_bytes.iter().map(|b| format!("{b:02x}")).collect();
    let challenge = pkce_challenge(&verifier);
    let url = build_authorize_url(client_id, redirect_uri, &challenge, &state)
        .ok_or_else(|| "Invalid Spotify Client ID or redirect URI.".to_owned())?;
    let mut slot = PENDING_OAUTH
        .lock()
        .map_err(|_| "Could not lock OAuth state.".to_owned())?;
    *slot = Some(PendingOAuth {
        verifier,
        state,
        client_id: client_id.to_owned(),
        redirect_uri: redirect_uri.to_owned(),
        started: Instant::now(),
    });
    Ok(url)
}

fn callback_page(ok: bool) -> Html<String> {
    let (title, body) = if ok {
        (
            "Spotify connected",
            "Noyce is connected to your Spotify account. You can close this tab and return to the app.",
        )
    } else {
        (
            "Spotify sign-in did not finish",
            "Start Spotify sign-in again from Noyce Settings. The link works once and expires after 10 minutes.",
        )
    };
    Html(format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>Noyce</title><style>body{{margin:0;min-height:100vh;display:grid;place-items:center;background:#0f1117;color:#e6e8ee;font:16px system-ui,sans-serif;text-align:center;padding:16px}}p{{color:#9aa1b2}}</style></head><body><main><h1>{title}</h1><p>{body}</p></main></body></html>"
    ))
}

/// `GET /spotify/callback`
pub(crate) async fn oauth_callback_handler(
    headers: HeaderMap,
    State(_): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> impl IntoResponse {
    if !is_loopback_host(&headers) {
        return callback_page(false);
    }
    let ok = handle_callback_with_endpoints(
        &query,
        &os_spotify_store(),
        &default_credentials_path(),
        &SpotifyEndpoints::default(),
    )
    .await
    .is_ok();
    callback_page(ok)
}

fn form_body(pairs: &[(&str, &str)]) -> String {
    pairs
        .iter()
        .map(|(k, v)| {
            format!(
                "{}={}",
                encode_query_component(k),
                encode_query_component(v)
            )
        })
        .collect::<Vec<_>>()
        .join("&")
}

async fn handle_callback_with_endpoints(
    query: &HashMap<String, String>,
    store: &Store,
    creds_path: &StdPath,
    endpoints: &SpotifyEndpoints,
) -> Result<(), SpotifyError> {
    let pending = {
        let mut slot = PENDING_OAUTH.lock().map_err(|_| {
            SpotifyError::new(
                SpotifyErrorKind::Unauthorized,
                "Could not lock Spotify sign-in state.",
            )
        })?;
        let Some(current) = slot.as_ref() else {
            return Err(SpotifyError::new(
                SpotifyErrorKind::Unauthorized,
                "No pending Spotify sign-in.",
            ));
        };
        if current.started.elapsed() > OAUTH_TTL {
            let _ = slot.take();
            return Err(SpotifyError::new(
                SpotifyErrorKind::Unauthorized,
                "Spotify sign-in expired.",
            ));
        }
        let actual_state = query.get("state").map(String::as_str).unwrap_or("");
        if actual_state.is_empty()
            || !constant_time_eq(actual_state.as_bytes(), current.state.as_bytes())
        {
            return Err(SpotifyError::new(
                SpotifyErrorKind::Unauthorized,
                "Invalid OAuth callback.",
            ));
        }
        slot.take().ok_or_else(|| {
            SpotifyError::new(
                SpotifyErrorKind::Unauthorized,
                "No pending Spotify sign-in.",
            )
        })?
    };
    let code = validate_callback_query(
        query.get("code").map(String::as_str),
        query.get("state").map(String::as_str),
        query.get("error").map(String::as_str),
        &pending.state,
    )
    .ok_or_else(|| SpotifyError::new(SpotifyErrorKind::Unauthorized, "Invalid OAuth callback."))?;

    let client = http_client()?;
    let response = client
        .post(&endpoints.token_url)
        .header(
            reqwest::header::CONTENT_TYPE,
            "application/x-www-form-urlencoded",
        )
        .body(form_body(&[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", pending.redirect_uri.as_str()),
            ("client_id", pending.client_id.as_str()),
            ("code_verifier", pending.verifier.as_str()),
        ]))
        .send()
        .await
        .map_err(|_| {
            SpotifyError::new(
                SpotifyErrorKind::Network,
                "Could not reach Spotify token endpoint.",
            )
        })?;

    if !response.status().is_success() {
        return Err(SpotifyError::new(
            SpotifyErrorKind::Unauthorized,
            "Spotify rejected the authorization code.",
        ));
    }
    let body: Value = response.json().await.map_err(|_| {
        SpotifyError::new(
            SpotifyErrorKind::Network,
            "Invalid token response from Spotify.",
        )
    })?;
    let tokens = parse_token_response(&body, None)?;
    write_tokens_async(store, creds_path, tokens)
        .await
        .map_err(|_| {
            SpotifyError::new(
                SpotifyErrorKind::Network,
                "Could not persist Spotify credentials.",
            )
        })?;
    clear_playback_cache();
    Ok(())
}

fn parse_token_response(
    body: &Value,
    fallback_refresh: Option<&str>,
) -> Result<SpotifyTokens, SpotifyError> {
    let access_token = body["access_token"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| SpotifyError::new(SpotifyErrorKind::Unauthorized, "Missing access token."))?
        .to_owned();
    let refresh_token = body["refresh_token"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or(fallback_refresh)
        .ok_or_else(|| SpotifyError::new(SpotifyErrorKind::Unauthorized, "Missing refresh token."))?
        .to_owned();
    let expires_in = body["expires_in"].as_u64().unwrap_or(3600).max(60);
    let scopes = body["scope"]
        .as_str()
        .map(|s| s.split_whitespace().map(str::to_owned).collect())
        .unwrap_or_default();
    Ok(SpotifyTokens {
        access_token,
        refresh_token,
        expires_at_unix_secs: now_unix_secs().saturating_add(expires_in),
        scopes,
    })
}

async fn valid_token_with_endpoints(
    client_id: &str,
    store: &Store,
    creds_path: &StdPath,
    endpoints: &SpotifyEndpoints,
    force_refresh: bool,
) -> Result<String, SpotifyError> {
    if !is_valid_client_id(client_id) {
        return Err(SpotifyError::new(
            SpotifyErrorKind::Unauthorized,
            "Spotify Client ID is not configured.",
        ));
    }
    let now = now_unix_secs();
    if !force_refresh
        && let Some(tokens) = read_tokens_async(store, creds_path).await
        && tokens.expires_at_unix_secs > now.saturating_add(TOKEN_REFRESH_SKEW_SECS)
    {
        return Ok(tokens.access_token);
    }

    let _guard = TOKEN_REFRESH_LOCK.lock().await;
    let now = now_unix_secs();
    let tokens = read_tokens_async(store, creds_path).await.ok_or_else(|| {
        SpotifyError::new(SpotifyErrorKind::Unauthorized, "Spotify is not connected.")
    })?;
    if !force_refresh && tokens.expires_at_unix_secs > now.saturating_add(TOKEN_REFRESH_SKEW_SECS) {
        return Ok(tokens.access_token);
    }

    let client = http_client()?;
    let response = client
        .post(&endpoints.token_url)
        .header(
            reqwest::header::CONTENT_TYPE,
            "application/x-www-form-urlencoded",
        )
        .body(form_body(&[
            ("grant_type", "refresh_token"),
            ("refresh_token", tokens.refresh_token.as_str()),
            ("client_id", client_id),
        ]))
        .send()
        .await
        .map_err(|_| {
            SpotifyError::new(
                SpotifyErrorKind::Network,
                "Could not refresh Spotify token.",
            )
        })?;

    let status = response.status();
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        record_rate_limit(response.headers().get(reqwest::header::RETRY_AFTER));
        return Err(SpotifyError::new(
            SpotifyErrorKind::RateLimited,
            "Spotify rate limit active while refreshing token.",
        ));
    }
    if !status.is_success() {
        let text = response.text().await.unwrap_or_default();
        if status == reqwest::StatusCode::BAD_REQUEST
            && serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|v| v["error"].as_str().map(str::to_owned))
                .as_deref()
                == Some("invalid_grant")
        {
            let _ = remove_tokens_async(store, creds_path).await;
            clear_playback_cache();
            return Err(SpotifyError::new(
                SpotifyErrorKind::Unauthorized,
                "Spotify session expired. Reconnect in Settings > Integrations > Spotify.",
            ));
        }
        if status.is_server_error() {
            return Err(SpotifyError::new(
                SpotifyErrorKind::Network,
                "Spotify token service temporarily unavailable.",
            ));
        }
        return Err(SpotifyError::new(
            SpotifyErrorKind::Unauthorized,
            "Spotify session expired. Reconnect in Settings > Integrations > Spotify.",
        ));
    }
    let body: Value = response.json().await.map_err(|_| {
        SpotifyError::new(
            SpotifyErrorKind::Network,
            "Invalid refresh response from Spotify.",
        )
    })?;
    let next = parse_token_response(&body, Some(&tokens.refresh_token))?;
    let next_access = next.access_token.clone();
    write_tokens_async(store, creds_path, next)
        .await
        .map_err(|_| {
            SpotifyError::new(
                SpotifyErrorKind::Network,
                "Could not save refreshed Spotify tokens.",
            )
        })?;
    Ok(next_access)
}

/// `DELETE /api/v1/spotify/auth`
pub(crate) async fn disconnect_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    if let Ok(mut slot) = PENDING_OAUTH.lock() {
        *slot = None;
    }
    clear_playback_cache();
    remove_tokens_async(&os_spotify_store(), &default_credentials_path())
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok((cors_headers(), Json(json!({ "success": true }))))
}

/// `POST /api/v1/spotify/test`
pub(crate) async fn test_connection_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, (StatusCode, Json<Value>)> {
    validate_auth(&headers, &state.bearer_token)
        .map_err(|s| (s, Json(json!({ "error": "Unauthorized" }))))?;
    let cfg = {
        let db = state.db.lock().await;
        load_config(&db)
    };
    let result = test_connection_with_endpoints(
        &cfg.client_id,
        &os_spotify_store(),
        &default_credentials_path(),
        &SpotifyEndpoints::default(),
    )
    .await;
    match result {
        Ok(devices_count) => Ok((
            cors_headers(),
            Json(json!({ "ok": true, "devices_count": devices_count })),
        )),
        Err(err) => Err((
            err.status_code(),
            Json(json!({ "ok": false, "kind": err.kind, "error": err.message })),
        )),
    }
}

async fn test_connection_with_endpoints(
    client_id: &str,
    store: &Store,
    creds_path: &StdPath,
    endpoints: &SpotifyEndpoints,
) -> Result<usize, SpotifyError> {
    let val = api_request(
        reqwest::Method::GET,
        "/me/player/devices",
        None,
        client_id,
        store,
        creds_path,
        endpoints,
    )
    .await?;
    let count = val
        .as_ref()
        .and_then(|v| v["devices"].as_array())
        .map_or(0, Vec::len);
    Ok(count)
}

#[derive(Deserialize)]
pub(crate) struct ArtQuery {
    url: String,
}

/// `GET /api/v1/spotify/art?url=...`
pub(crate) async fn art_proxy_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Query(query): Query<ArtQuery>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let (content_type, bytes) = fetch_art_bytes(&query.url).await?;
    let mut out_headers = cors_headers();
    if let Ok(val) = header::HeaderValue::from_str(&content_type) {
        out_headers.insert(header::CONTENT_TYPE, val);
    }
    out_headers.insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("private, max-age=3600"),
    );
    Ok((out_headers, bytes))
}

fn is_allowed_art_content_type(content_type: &str) -> bool {
    matches!(
        content_type,
        "image/png" | "image/jpeg" | "image/webp" | "image/gif"
    )
}

async fn fetch_art_bytes(url: &str) -> Result<(String, Vec<u8>), StatusCode> {
    fetch_art_bytes_with_policy(url, true).await
}

async fn fetch_art_bytes_with_policy(
    url: &str,
    enforce_allowlist: bool,
) -> Result<(String, Vec<u8>), StatusCode> {
    if enforce_allowlist && !is_allowed_image_url(url) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let client = reqwest::Client::builder()
        .timeout(HTTP_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| StatusCode::BAD_GATEWAY)?;
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|_| StatusCode::BAD_GATEWAY)?;
    if !response.status().is_success() {
        return Err(StatusCode::BAD_GATEWAY);
    }
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if !is_allowed_art_content_type(&content_type) {
        return Err(StatusCode::UNSUPPORTED_MEDIA_TYPE);
    }
    if let Some(len) = response.content_length()
        && len > MAX_ART_BYTES as u64
    {
        return Err(StatusCode::PAYLOAD_TOO_LARGE);
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|_| StatusCode::BAD_GATEWAY)?;
    if bytes.len() > MAX_ART_BYTES {
        return Err(StatusCode::PAYLOAD_TOO_LARGE);
    }
    Ok((content_type, bytes.to_vec()))
}

async fn api_request(
    method: reqwest::Method,
    path: &str,
    body: Option<Value>,
    client_id: &str,
    store: &Store,
    creds_path: &StdPath,
    endpoints: &SpotifyEndpoints,
) -> Result<Option<Value>, SpotifyError> {
    check_rate_limit()?;
    let client = http_client()?;
    let url = format!("{}{}", endpoints.api_base.trim_end_matches('/'), path);

    for attempt in 0..2 {
        let token =
            valid_token_with_endpoints(client_id, store, creds_path, endpoints, attempt == 1)
                .await?;
        let mut req = client.request(method.clone(), &url).bearer_auth(&token);
        if let Some(ref json_body) = body {
            req = req.json(json_body);
        } else if matches!(
            method,
            reqwest::Method::PUT | reqwest::Method::POST | reqwest::Method::DELETE
        ) {
            // Spotify's edge can reject empty PUT/POST without an explicit Content-Length: 0.
            req = req
                .header(reqwest::header::CONTENT_LENGTH, 0)
                .body(Vec::new());
        }
        let response = req.send().await.map_err(|_| {
            SpotifyError::new(
                SpotifyErrorKind::Network,
                "Could not reach Spotify Web API.",
            )
        })?;
        let status = response.status();
        if status == reqwest::StatusCode::NO_CONTENT {
            return Ok(None);
        }
        if status == reqwest::StatusCode::UNAUTHORIZED {
            let text = response.text().await.unwrap_or_default();
            if is_missing_permission(&text) {
                return Err(SpotifyError::new(
                    SpotifyErrorKind::Unauthorized,
                    "Spotify did not give Noyce permission for this. Disconnect and connect again in Settings > Integrations > Spotify, and approve every permission.",
                ));
            }
            if attempt == 0 {
                continue;
            }
            return Err(SpotifyError::new(
                SpotifyErrorKind::Unauthorized,
                "Spotify session expired. Reconnect in Settings > Integrations > Spotify.",
            ));
        }
        if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
            record_rate_limit(response.headers().get(reqwest::header::RETRY_AFTER));
            return Err(SpotifyError::new(
                SpotifyErrorKind::RateLimited,
                "Spotify rate limit reached. Try again shortly.",
            ));
        }
        let text = response.text().await.unwrap_or_default();
        if !status.is_success() {
            let kind = classify_api_error(status.as_u16(), &text);
            tracing::warn!(status = status.as_u16(), %method, path, "spotify api error");
            let fallback = || {
                match kind {
                SpotifyErrorKind::Unauthorized => {
                    "Spotify session expired. Reconnect in Settings > Integrations > Spotify."
                        .to_owned()
                }
                SpotifyErrorKind::PremiumRequired => {
                    "Spotify Premium is required for remote playback control.".to_owned()
                }
                SpotifyErrorKind::NoActiveDevice => {
                    "No active Spotify Connect device. Pick a device or open Spotify.".to_owned()
                }
                SpotifyErrorKind::RateLimited => {
                    "Spotify rate limit reached. Try again shortly.".to_owned()
                }
                SpotifyErrorKind::Forbidden => {
                    "Spotify rejected the request (check Development Mode allowlist or permissions)."
                        .to_owned()
                }
                SpotifyErrorKind::DeviceNotFound => {
                    "The selected device is not reachable. Open Spotify on it, or pick another device."
                        .to_owned()
                }
                SpotifyErrorKind::Network => {
                    format!("Spotify Web API request failed (HTTP {}).", status.as_u16())
                }
            }
            };
            // Spotify says what went wrong; keep its words rather than a generic failure.
            let msg = match (kind, noyce_core::spotify::api_error_reason(&text)) {
                (SpotifyErrorKind::Network, Some(reason)) => {
                    format!("Spotify: {}.", reason.trim_end_matches('.'))
                }
                _ => fallback(),
            };
            return Err(SpotifyError::new(kind, msg));
        }
        if text.trim().is_empty() {
            return Ok(None);
        }
        let parsed: Value = serde_json::from_str(&text).map_err(|_| {
            SpotifyError::new(
                SpotifyErrorKind::Network,
                "Unexpected response from Spotify.",
            )
        })?;
        return Ok(Some(parsed));
    }
    Err(SpotifyError::new(
        SpotifyErrorKind::Unauthorized,
        "Spotify session expired. Reconnect in Settings > Integrations > Spotify.",
    ))
}

fn pick_art_url(images: Option<&Vec<Value>>) -> Option<String> {
    images?
        .iter()
        .filter_map(|img| img["url"].as_str())
        .find(|url| is_allowed_image_url(url))
        .map(str::to_owned)
}

fn parse_track(raw: &Value) -> Option<SpotifyTrack> {
    let name = raw["name"].as_str()?.to_owned();
    let uri = raw["uri"].as_str().unwrap_or_default().to_owned();
    let id = raw["id"]
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| uri.rsplit(':').next().unwrap_or("").to_owned());
    let artist = raw["artists"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|a| a["name"].as_str())
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default();
    let album = raw["album"]["name"].as_str().map(str::to_owned);
    let art_url = pick_art_url(raw["album"]["images"].as_array())
        .or_else(|| pick_art_url(raw["images"].as_array()));
    let duration_ms = raw["duration_ms"].as_u64().unwrap_or(0);
    Some(SpotifyTrack {
        id,
        uri,
        name,
        artist,
        album,
        art_url,
        duration_ms,
    })
}

fn parse_device(raw: &Value) -> Option<SpotifyDevice> {
    Some(SpotifyDevice {
        id: raw["id"].as_str().map(str::to_owned),
        name: raw["name"].as_str()?.to_owned(),
        device_type: raw["type"].as_str().unwrap_or("Computer").to_owned(),
        is_active: raw["is_active"].as_bool().unwrap_or(false),
        is_restricted: raw["is_restricted"].as_bool().unwrap_or(false),
        volume_percent: raw["volume_percent"]
            .as_u64()
            .and_then(|v| u8::try_from(v).ok()),
        supports_volume: raw["supports_volume"].as_bool().unwrap_or(true),
    })
}

fn parse_playback(raw: &Value) -> SpotifyPlaybackState {
    let repeat_state = match raw["repeat_state"].as_str() {
        Some("track") => SpotifyRepeatState::Track,
        Some("context") => SpotifyRepeatState::Context,
        _ => SpotifyRepeatState::Off,
    };
    SpotifyPlaybackState {
        is_playing: raw["is_playing"].as_bool().unwrap_or(false),
        progress_ms: raw["progress_ms"].as_u64(),
        shuffle_state: raw["shuffle_state"].as_bool().unwrap_or(false),
        repeat_state,
        track: raw.get("item").and_then(parse_track),
        device: raw.get("device").and_then(parse_device),
    }
}

fn parse_playlist(raw: &Value) -> Option<SpotifyPlaylist> {
    let id = raw["id"].as_str()?.to_owned();
    let uri = raw["uri"]
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| format!("spotify:playlist:{id}"));
    let name = raw["name"].as_str()?.to_owned();
    let owner = raw["owner"]["display_name"].as_str().map(str::to_owned);
    let track_count = raw["tracks"]["total"]
        .as_u64()
        .or_else(|| raw["items"]["total"].as_u64())
        .and_then(|n| u32::try_from(n).ok());
    let art_url = pick_art_url(raw["images"].as_array());
    Some(SpotifyPlaylist {
        id,
        uri,
        name,
        owner,
        track_count,
        art_url,
    })
}

fn parse_album(raw: &Value) -> Option<SpotifyAlbum> {
    let id = raw["id"].as_str()?.to_owned();
    let uri = raw["uri"]
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| format!("spotify:album:{id}"));
    let name = raw["name"].as_str()?.to_owned();
    let artist = raw["artists"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|a| a["name"].as_str())
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default();
    let art_url = pick_art_url(raw["images"].as_array());
    Some(SpotifyAlbum {
        id,
        uri,
        name,
        artist,
        art_url,
    })
}

fn encode_query_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            use std::fmt::Write as _;
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

fn error_response(err: SpotifyError) -> Value {
    json!({
        "type": "error",
        "kind": err.kind,
        "message": err.message,
    })
}

/// Dispatches `POST /api/v1/command` requests with `type: "spotify"`.
/// Desktop-only in Phase 1 (not exposed over `remote.rs`).
pub(crate) async fn handle_command(
    db: &std::sync::Arc<tokio::sync::Mutex<Database>>,
    request: Value,
) -> Value {
    let cfg = crate::reads::read(db, load_config)
        .await
        .unwrap_or_default();
    handle_command_with_endpoints(
        &cfg,
        &os_spotify_store(),
        &default_credentials_path(),
        &SpotifyEndpoints::default(),
        request,
    )
    .await
}

async fn handle_command_with_endpoints(
    cfg: &SpotifyConfig,
    store: &Store,
    creds_path: &StdPath,
    endpoints: &SpotifyEndpoints,
    request: Value,
) -> Value {
    if !is_valid_client_id(&cfg.client_id) || read_tokens_async(store, creds_path).await.is_none() {
        return json!({
            "type": "spotify",
            "connected": false,
            "playback": Value::Null,
        });
    }

    let action = request["action"].as_str().unwrap_or("status");
    let device_id = request["device_id"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 128)
        .map(str::to_owned);
    let device_qs = device_id
        .as_deref()
        .map(|id| format!("?device_id={}", encode_query_component(id)))
        .unwrap_or_default();

    let res: Result<Value, SpotifyError> = match action {
        "status" => {
            if let Ok(guard) = PLAYBACK_CACHE.lock()
                && let Some(cached) = guard.as_ref()
                && cached.fetched_at.elapsed() < PLAYBACK_CACHE_TTL
            {
                return json!({
                    "type": "spotify",
                    "connected": true,
                    "playback": cached.state,
                });
            }
            match api_request(
                reqwest::Method::GET,
                "/me/player",
                None,
                &cfg.client_id,
                store,
                creds_path,
                endpoints,
            )
            .await
            {
                Ok(val) => {
                    let playback = val.as_ref().map(parse_playback);
                    if let Ok(mut guard) = PLAYBACK_CACHE.lock() {
                        *guard = Some(CachedPlayback {
                            fetched_at: Instant::now(),
                            state: playback.clone(),
                        });
                    }
                    Ok(json!({
                        "type": "spotify",
                        "connected": true,
                        "playback": playback,
                    }))
                }
                Err(e)
                    if e.kind == SpotifyErrorKind::Unauthorized
                        && read_tokens_async(store, creds_path).await.is_none() =>
                {
                    Ok(json!({
                        "type": "spotify",
                        "connected": false,
                        "playback": Value::Null,
                    }))
                }
                Err(e) => Err(e),
            }
        }
        "devices" => api_request(
            reqwest::Method::GET,
            "/me/player/devices",
            None,
            &cfg.client_id,
            store,
            creds_path,
            endpoints,
        )
        .await
        .map(|val| {
            let devices: Vec<SpotifyDevice> = val
                .as_ref()
                .and_then(|v| v["devices"].as_array())
                .map(|arr| arr.iter().filter_map(parse_device).collect())
                .unwrap_or_default();
            json!({ "type": "spotify", "connected": true, "devices": devices })
        }),
        "transfer" => {
            let Some(target) = device_id else {
                return error_response(SpotifyError::new(
                    SpotifyErrorKind::NoActiveDevice,
                    "Select a target Spotify Connect device.",
                ));
            };
            clear_playback_cache();
            let play = request["play"].as_bool().unwrap_or(true);
            api_request(
                reqwest::Method::PUT,
                "/me/player",
                Some(json!({ "device_ids": [target], "play": play })),
                &cfg.client_id,
                store,
                creds_path,
                endpoints,
            )
            .await
            .map(|_| json!({ "type": "spotify", "connected": true, "ok": true }))
        }
        "play" => {
            clear_playback_cache();
            let mut body = serde_json::Map::new();
            if let Some(ctx) = request["context_uri"]
                .as_str()
                .filter(|u| is_valid_spotify_uri(u))
            {
                body.insert("context_uri".to_owned(), json!(ctx));
            }
            if let Some(uri) = request["uri"].as_str().filter(|u| is_valid_spotify_uri(u)) {
                body.insert("uris".to_owned(), json!([uri]));
            }
            let payload = if body.is_empty() {
                None
            } else {
                Some(Value::Object(body))
            };
            api_request(
                reqwest::Method::PUT,
                &format!("/me/player/play{device_qs}"),
                payload,
                &cfg.client_id,
                store,
                creds_path,
                endpoints,
            )
            .await
            .map(|_| json!({ "type": "spotify", "connected": true, "ok": true }))
        }
        "pause" => {
            clear_playback_cache();
            api_request(
                reqwest::Method::PUT,
                &format!("/me/player/pause{device_qs}"),
                None,
                &cfg.client_id,
                store,
                creds_path,
                endpoints,
            )
            .await
            .map(|_| json!({ "type": "spotify", "connected": true, "ok": true }))
        }
        "next" => {
            clear_playback_cache();
            api_request(
                reqwest::Method::POST,
                &format!("/me/player/next{device_qs}"),
                None,
                &cfg.client_id,
                store,
                creds_path,
                endpoints,
            )
            .await
            .map(|_| json!({ "type": "spotify", "connected": true, "ok": true }))
        }
        "previous" => {
            clear_playback_cache();
            api_request(
                reqwest::Method::POST,
                &format!("/me/player/previous{device_qs}"),
                None,
                &cfg.client_id,
                store,
                creds_path,
                endpoints,
            )
            .await
            .map(|_| json!({ "type": "spotify", "connected": true, "ok": true }))
        }
        "seek" => {
            let Some(pos_ms) = request["position_ms"].as_u64() else {
                return error_response(SpotifyError::new(
                    SpotifyErrorKind::Network,
                    "Missing position_ms.",
                ));
            };
            clear_playback_cache();
            let sep = if device_qs.is_empty() { "?" } else { "&" };
            api_request(
                reqwest::Method::PUT,
                &format!("/me/player/seek{device_qs}{sep}position_ms={pos_ms}"),
                None,
                &cfg.client_id,
                store,
                creds_path,
                endpoints,
            )
            .await
            .map(|_| json!({ "type": "spotify", "connected": true, "ok": true }))
        }
        "volume" => {
            let Some(pct) = request["volume_percent"].as_u64().filter(|v| *v <= 100) else {
                return error_response(SpotifyError::new(
                    SpotifyErrorKind::Network,
                    "volume_percent must be 0..=100.",
                ));
            };
            clear_playback_cache();
            let sep = if device_qs.is_empty() { "?" } else { "&" };
            api_request(
                reqwest::Method::PUT,
                &format!("/me/player/volume{device_qs}{sep}volume_percent={pct}"),
                None,
                &cfg.client_id,
                store,
                creds_path,
                endpoints,
            )
            .await
            .map(|_| json!({ "type": "spotify", "connected": true, "ok": true }))
        }
        "shuffle" => {
            let on = request["on"].as_bool().unwrap_or(false);
            clear_playback_cache();
            let sep = if device_qs.is_empty() { "?" } else { "&" };
            api_request(
                reqwest::Method::PUT,
                &format!("/me/player/shuffle{device_qs}{sep}state={on}"),
                None,
                &cfg.client_id,
                store,
                creds_path,
                endpoints,
            )
            .await
            .map(|_| json!({ "type": "spotify", "connected": true, "ok": true }))
        }
        "repeat" => {
            let mode = match request["mode"].as_str() {
                Some("track") => "track",
                Some("context" | "list") => "context",
                _ => "off",
            };
            clear_playback_cache();
            let sep = if device_qs.is_empty() { "?" } else { "&" };
            api_request(
                reqwest::Method::PUT,
                &format!("/me/player/repeat{device_qs}{sep}state={mode}"),
                None,
                &cfg.client_id,
                store,
                creds_path,
                endpoints,
            )
            .await
            .map(|_| json!({ "type": "spotify", "connected": true, "ok": true }))
        }
        "like_check" => {
            let Some(uri) = request["uri"].as_str().filter(|u| is_valid_spotify_uri(u)) else {
                return error_response(SpotifyError::new(
                    SpotifyErrorKind::Network,
                    "Invalid Spotify URI.",
                ));
            };
            api_request(
                reqwest::Method::GET,
                &format!("/me/library/contains?uris={}", encode_query_component(uri)),
                None,
                &cfg.client_id,
                store,
                creds_path,
                endpoints,
            )
            .await
            .map(|val| {
                let saved = val
                    .as_ref()
                    .and_then(|v| v.as_array())
                    .and_then(|arr| arr.first())
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                json!({ "type": "spotify", "connected": true, "saved": saved })
            })
        }
        "like_set" => {
            let Some(uri) = request["uri"].as_str().filter(|u| is_valid_spotify_uri(u)) else {
                return error_response(SpotifyError::new(
                    SpotifyErrorKind::Network,
                    "Invalid Spotify URI.",
                ));
            };
            let saved = request["saved"].as_bool().unwrap_or(true);
            let method = if saved {
                reqwest::Method::PUT
            } else {
                reqwest::Method::DELETE
            };
            api_request(
                method,
                &format!("/me/library?uris={}", encode_query_component(uri)),
                None,
                &cfg.client_id,
                store,
                creds_path,
                endpoints,
            )
            .await
            .map(|_| json!({ "type": "spotify", "connected": true, "saved": saved }))
        }
        "queue" => api_request(
            reqwest::Method::GET,
            "/me/player/queue",
            None,
            &cfg.client_id,
            store,
            creds_path,
            endpoints,
        )
        .await
        .map(|val| {
            let current = val
                .as_ref()
                .and_then(|v| v.get("currently_playing"))
                .and_then(parse_track);
            let queue: Vec<SpotifyTrack> = val
                .as_ref()
                .and_then(|v| v["queue"].as_array())
                .map(|arr| arr.iter().filter_map(parse_track).collect())
                .unwrap_or_default();
            json!({
                "type": "spotify",
                "connected": true,
                "currently_playing": current,
                "queue": queue,
            })
        }),
        "queue_add" => {
            let Some(uri) = request["uri"].as_str().filter(|u| is_valid_spotify_uri(u)) else {
                return error_response(SpotifyError::new(
                    SpotifyErrorKind::Network,
                    "Invalid Spotify URI.",
                ));
            };
            let mut path = format!("/me/player/queue?uri={}", encode_query_component(uri));
            if let Some(ref dev) = device_id {
                path.push_str("&device_id=");
                path.push_str(&encode_query_component(dev));
            }
            api_request(
                reqwest::Method::POST,
                &path,
                None,
                &cfg.client_id,
                store,
                creds_path,
                endpoints,
            )
            .await
            .map(|_| json!({ "type": "spotify", "connected": true, "ok": true }))
        }
        "playlists" => api_request(
            reqwest::Method::GET,
            "/me/playlists?limit=20",
            None,
            &cfg.client_id,
            store,
            creds_path,
            endpoints,
        )
        .await
        .map(|val| {
            let playlists: Vec<SpotifyPlaylist> = val
                .as_ref()
                .and_then(|v| v["items"].as_array())
                .map(|arr| arr.iter().filter_map(parse_playlist).collect())
                .unwrap_or_default();
            json!({ "type": "spotify", "connected": true, "playlists": playlists })
        }),
        "playlist_items" => {
            let Some(playlist_id) = request["playlist_id"]
                .as_str()
                .filter(|id| is_valid_spotify_id(id))
            else {
                return error_response(SpotifyError::new(
                    SpotifyErrorKind::Network,
                    "Invalid playlist ID.",
                ));
            };
            api_request(
                reqwest::Method::GET,
                &format!("/playlists/{playlist_id}/items?limit=50"),
                None,
                &cfg.client_id,
                store,
                creds_path,
                endpoints,
            )
            .await
            .map(|val| {
                let tracks: Vec<SpotifyTrack> = val
                    .as_ref()
                    .and_then(|v| v["items"].as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|entry| {
                                entry
                                    .get("item")
                                    .or_else(|| entry.get("track"))
                                    .and_then(parse_track)
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                json!({ "type": "spotify", "connected": true, "tracks": tracks })
            })
        }
        "recent" => api_request(
            reqwest::Method::GET,
            "/me/player/recently-played?limit=20",
            None,
            &cfg.client_id,
            store,
            creds_path,
            endpoints,
        )
        .await
        .map(|val| {
            let tracks: Vec<SpotifyTrack> = val
                .as_ref()
                .and_then(|v| v["items"].as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|entry| entry.get("track").and_then(parse_track))
                        .collect()
                })
                .unwrap_or_default();
            json!({ "type": "spotify", "connected": true, "tracks": tracks })
        }),
        "search" => {
            let q = request["query"].as_str().unwrap_or("").trim();
            if q.is_empty() || q.len() > 200 {
                return json!({
                    "type": "spotify",
                    "connected": true,
                    "results": SpotifySearchResults::default(),
                });
            }
            api_request(
                reqwest::Method::GET,
                &format!(
                    "/search?q={}&type=track,album,playlist&limit=10",
                    encode_query_component(q)
                ),
                None,
                &cfg.client_id,
                store,
                creds_path,
                endpoints,
            )
            .await
            .map(|val| {
                let tracks = val
                    .as_ref()
                    .and_then(|v| v["tracks"]["items"].as_array())
                    .map(|arr| arr.iter().filter_map(parse_track).collect())
                    .unwrap_or_default();
                let albums = val
                    .as_ref()
                    .and_then(|v| v["albums"]["items"].as_array())
                    .map(|arr| arr.iter().filter_map(parse_album).collect())
                    .unwrap_or_default();
                let playlists = val
                    .as_ref()
                    .and_then(|v| v["playlists"]["items"].as_array())
                    .map(|arr| arr.iter().filter_map(parse_playlist).collect())
                    .unwrap_or_default();
                json!({
                    "type": "spotify",
                    "connected": true,
                    "results": SpotifySearchResults { tracks, albums, playlists },
                })
            })
        }
        "play_here" => play_here(cfg, store, creds_path, endpoints, &request).await,
        _ => Err(SpotifyError::new(
            SpotifyErrorKind::Network,
            "Unsupported Spotify action.",
        )),
    };

    match res {
        Ok(val) => val,
        Err(err) => error_response(err),
    }
}

/// Starts playback on this computer's Spotify app. Waits up to `wait_ms` (at most 20 s)
/// for the app to appear as a Connect device after the console launched it, and answers
/// `needs_launch` when it never does.
async fn play_here(
    cfg: &SpotifyConfig,
    store: &Store,
    creds_path: &StdPath,
    endpoints: &SpotifyEndpoints,
    request: &Value,
) -> Result<Value, SpotifyError> {
    let wait = Duration::from_millis(request["wait_ms"].as_u64().unwrap_or(0).min(20_000));
    let deadline = Instant::now() + wait;
    let host = noyce_platform::hostname();
    let device = loop {
        let devices: Vec<SpotifyDevice> = api_request(
            reqwest::Method::GET,
            "/me/player/devices",
            None,
            &cfg.client_id,
            store,
            creds_path,
            endpoints,
        )
        .await?
        .as_ref()
        .and_then(|v| v["devices"].as_array())
        .map(|arr| arr.iter().filter_map(parse_device).collect())
        .unwrap_or_default();
        if let Some(device) = pick_local_device(&devices, &host) {
            break device.clone();
        }
        if Instant::now() >= deadline {
            return Ok(
                json!({ "type": "spotify", "connected": true, "ok": false, "needs_launch": true }),
            );
        }
        tokio::time::sleep(Duration::from_millis(1000)).await;
    };
    let Some(id) = device.id.clone() else {
        return Ok(
            json!({ "type": "spotify", "connected": true, "ok": false, "needs_launch": true }),
        );
    };
    clear_playback_cache();
    let mut body = serde_json::Map::new();
    if let Some(ctx) = request["context_uri"]
        .as_str()
        .filter(|u| is_valid_spotify_uri(u))
    {
        body.insert("context_uri".to_owned(), json!(ctx));
    }
    if let Some(uri) = request["uri"].as_str().filter(|u| is_valid_spotify_uri(u)) {
        body.insert("uris".to_owned(), json!([uri]));
    }
    if body.is_empty() {
        api_request(
            reqwest::Method::PUT,
            "/me/player",
            Some(json!({ "device_ids": [id], "play": true })),
            &cfg.client_id,
            store,
            creds_path,
            endpoints,
        )
        .await?;
    } else {
        api_request(
            reqwest::Method::PUT,
            &format!("/me/player/play?device_id={}", encode_query_component(&id)),
            Some(Value::Object(body)),
            &cfg.client_id,
            store,
            creds_path,
            endpoints,
        )
        .await?;
    }
    Ok(json!({ "type": "spotify", "connected": true, "ok": true, "device": device }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    const TEST_CLIENT_ID: &str = "0123456789abcdef0123456789abcdef";

    async fn spawn_mock_server<F>(handler: F) -> (String, tokio::task::JoinHandle<()>)
    where
        F: Fn(String, String) -> (u16, Vec<(&'static str, String)>, String) + Send + Sync + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let handler = Arc::new(handler);
        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let handler = Arc::clone(&handler);
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 16384];
                    let n = stream.read(&mut buf).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    let req = String::from_utf8_lossy(&buf[..n]).to_string();
                    let first_line = req.lines().next().unwrap_or("").to_owned();
                    let body = req.split("\r\n\r\n").nth(1).unwrap_or("").to_owned();
                    let (status, headers, resp_body) = handler(first_line, body);
                    let mut resp = format!(
                        "HTTP/1.1 {status} OK\r\nContent-Length: {}\r\nConnection: close\r\n",
                        resp_body.len()
                    );
                    for (k, v) in headers {
                        resp.push_str(&format!("{k}: {v}\r\n"));
                    }
                    resp.push_str("\r\n");
                    resp.push_str(&resp_body);
                    let _ = stream.write_all(resp.as_bytes()).await;
                });
            }
        });
        (format!("http://127.0.0.1:{}", addr.port()), handle)
    }

    static TEST_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

    fn reset_statics() {
        if let Ok(mut g) = PENDING_OAUTH.lock() {
            *g = None;
        }
        if let Ok(mut g) = RATE_LIMIT_UNTIL.lock() {
            *g = None;
        }
        clear_playback_cache();
    }

    fn test_store() -> Store {
        Arc::new(TestSecretStore::default())
    }

    #[tokio::test]
    async fn pkce_exchange_and_callback_persists_tokens_and_rejects_bad_state() {
        let _lock = TEST_LOCK.lock().await;
        reset_statics();
        let dir = tempfile::tempdir().expect("tempdir");
        let creds = dir.path().join("spotify-credentials.json");
        let store = test_store();
        let (base, server) = spawn_mock_server(|line, body| {
            assert!(line.starts_with("POST /api/token"));
            assert!(body.contains("grant_type=authorization_code"));
            (
                200,
                vec![("Content-Type", "application/json".to_owned())],
                json!({
                    "access_token": "secret-access-token",
                    "refresh_token": "secret-refresh-token",
                    "expires_in": 3600,
                    "scope": "user-read-playback-state"
                })
                .to_string(),
            )
        })
        .await;
        let endpoints = SpotifyEndpoints {
            token_url: format!("{base}/api/token"),
            api_base: format!("{base}/v1"),
        };

        let auth_url = start_oauth(TEST_CLIENT_ID, "http://127.0.0.1:41738/spotify/callback")
            .expect("start_oauth");
        assert!(auth_url.contains("state="));

        // Wrong state fails and preserves pending slot
        let mut bad_q = HashMap::new();
        bad_q.insert("code".to_owned(), "authcode1".to_owned());
        bad_q.insert("state".to_owned(), "wrong-state".to_owned());
        assert!(
            handle_callback_with_endpoints(&bad_q, &store, &creds, &endpoints)
                .await
                .is_err()
        );
        assert!(PENDING_OAUTH.lock().expect("lock").is_some());

        // Original sign-in still succeeds with valid state
        let state = auth_url
            .split("state=")
            .nth(1)
            .unwrap()
            .split('&')
            .next()
            .unwrap()
            .to_owned();
        let mut good_q = HashMap::new();
        good_q.insert("code".to_owned(), "authcode2".to_owned());
        good_q.insert("state".to_owned(), state.clone());
        handle_callback_with_endpoints(&good_q, &store, &creds, &endpoints)
            .await
            .expect("callback succeeds");

        let saved = read_tokens_with_store(store.as_ref(), &creds).expect("tokens saved");
        assert!(!creds.exists());
        assert_eq!(saved.access_token, "secret-access-token");
        assert_eq!(saved.refresh_token, "secret-refresh-token");
        // Debug representation must redact tokens
        let dbg = format!("{saved:?}");
        assert!(!dbg.contains("secret-access-token"));
        assert!(!dbg.contains("secret-refresh-token"));

        // Replay of same state fails (single-use)
        assert!(
            handle_callback_with_endpoints(&good_q, &store, &creds, &endpoints)
                .await
                .is_err()
        );
        let _ = state;
        server.abort();
    }

    #[tokio::test]
    async fn single_flight_token_refresh_prevents_concurrent_races() {
        let _lock = TEST_LOCK.lock().await;
        reset_statics();
        let dir = tempfile::tempdir().expect("tempdir");
        let creds = dir.path().join("spotify-credentials.json");
        let store = test_store();
        write_tokens_with_store(
            store.as_ref(),
            &creds,
            &SpotifyTokens {
                access_token: "expired-access".to_owned(),
                refresh_token: "refresh-1".to_owned(),
                expires_at_unix_secs: 1,
                scopes: vec![],
            },
        )
        .expect("write");

        let calls = Arc::new(AtomicUsize::new(0));
        let calls_ref = Arc::clone(&calls);
        let (base, server) = spawn_mock_server(move |_line, _body| {
            calls_ref.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(40));
            (
                200,
                vec![("Content-Type", "application/json".to_owned())],
                json!({
                    "access_token": "fresh-access-token",
                    "refresh_token": "refresh-2",
                    "expires_in": 3600
                })
                .to_string(),
            )
        })
        .await;
        let endpoints = SpotifyEndpoints {
            token_url: format!("{base}/api/token"),
            api_base: format!("{base}/v1"),
        };

        let (r1, r2, r3, r4, r5) = tokio::join!(
            valid_token_with_endpoints(TEST_CLIENT_ID, &store, &creds, &endpoints, false),
            valid_token_with_endpoints(TEST_CLIENT_ID, &store, &creds, &endpoints, false),
            valid_token_with_endpoints(TEST_CLIENT_ID, &store, &creds, &endpoints, false),
            valid_token_with_endpoints(TEST_CLIENT_ID, &store, &creds, &endpoints, false),
            valid_token_with_endpoints(TEST_CLIENT_ID, &store, &creds, &endpoints, false),
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        for res in [r1, r2, r3, r4, r5] {
            assert_eq!(res.expect("token"), "fresh-access-token");
        }
        server.abort();
    }

    #[tokio::test]
    async fn play_here_transfers_to_this_computer_and_permission_401_is_not_expiry() {
        let _lock = TEST_LOCK.lock().await;
        reset_statics();
        let dir = tempfile::tempdir().expect("tempdir");
        let creds = dir.path().join("spotify-credentials.json");
        let store = test_store();
        write_tokens_with_store(
            store.as_ref(),
            &creds,
            &SpotifyTokens {
                access_token: "valid-token".to_owned(),
                refresh_token: "refresh-1".to_owned(),
                expires_at_unix_secs: now_unix_secs() + 3600,
                scopes: vec![],
            },
        )
        .expect("write");
        let transfers = Arc::new(StdMutex::new(Vec::<String>::new()));
        let seen = Arc::clone(&transfers);
        let refreshes = Arc::new(AtomicUsize::new(0));
        let refresh_hits = Arc::clone(&refreshes);
        let (base, server) = spawn_mock_server(move |line, body| {
            if line.starts_with("GET /v1/me/player/devices") {
                let devices = r#"{"devices":[{"id":"phone","name":"Pixel","type":"Smartphone","is_active":true},{"id":"desk","name":"Desk","type":"Computer","is_active":false}]}"#;
                return (200, vec![("Content-Type", "application/json".to_owned())], devices.to_owned());
            }
            if line.starts_with("PUT /v1/me/player ") {
                if let Ok(mut t) = seen.lock() {
                    t.push(body);
                }
                return (204, vec![], String::new());
            }
            if line.starts_with("PUT /v1/me/player/pause") {
                return (401, vec![], r#"{"error":{"status":401,"message":"Permissions missing"}}"#.to_owned());
            }
            if line.starts_with("POST /api/token") {
                refresh_hits.fetch_add(1, Ordering::SeqCst);
            }
            (404, vec![], String::new())
        })
        .await;
        let endpoints = SpotifyEndpoints {
            token_url: format!("{base}/api/token"),
            api_base: format!("{base}/v1"),
        };
        let cfg = SpotifyConfig {
            client_id: TEST_CLIENT_ID.to_owned(),
            preferred_device_id: None,
        };

        let r = handle_command_with_endpoints(
            &cfg,
            &store,
            &creds,
            &endpoints,
            json!({ "type": "spotify", "action": "play_here" }),
        )
        .await;
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!(r["device"]["id"], "desk");
        let sent = transfers.lock().expect("lock").clone();
        assert_eq!(sent.len(), 1);
        assert!(
            sent[0].contains("\"desk\"") && sent[0].contains("\"play\":true"),
            "{sent:?}"
        );

        let r = handle_command_with_endpoints(
            &cfg,
            &store,
            &creds,
            &endpoints,
            json!({ "type": "spotify", "action": "pause" }),
        )
        .await;
        assert_eq!(r["type"], "error");
        assert!(
            r["message"]
                .as_str()
                .unwrap_or_default()
                .contains("permission"),
            "{r}"
        );
        assert_eq!(
            refreshes.load(Ordering::SeqCst),
            0,
            "a missing scope must not force a token refresh"
        );
        server.abort();
    }

    #[tokio::test]
    async fn play_here_without_a_local_device_asks_for_launch() {
        let _lock = TEST_LOCK.lock().await;
        reset_statics();
        let dir = tempfile::tempdir().expect("tempdir");
        let creds = dir.path().join("spotify-credentials.json");
        let store = test_store();
        write_tokens_with_store(
            store.as_ref(),
            &creds,
            &SpotifyTokens {
                access_token: "valid-token".to_owned(),
                refresh_token: "refresh-1".to_owned(),
                expires_at_unix_secs: now_unix_secs() + 3600,
                scopes: vec![],
            },
        )
        .expect("write");
        let (base, server) = spawn_mock_server(|line, _| {
            if line.starts_with("GET /v1/me/player/devices") {
                return (
                    200,
                    vec![("Content-Type", "application/json".to_owned())],
                    r#"{"devices":[]}"#.to_owned(),
                );
            }
            (404, vec![], String::new())
        })
        .await;
        let endpoints = SpotifyEndpoints {
            token_url: format!("{base}/api/token"),
            api_base: format!("{base}/v1"),
        };
        let cfg = SpotifyConfig {
            client_id: TEST_CLIENT_ID.to_owned(),
            preferred_device_id: None,
        };
        let r = handle_command_with_endpoints(
            &cfg,
            &store,
            &creds,
            &endpoints,
            json!({ "type": "spotify", "action": "play_here", "wait_ms": 0 }),
        )
        .await;
        assert_eq!(r["needs_launch"], true, "{r}");
        server.abort();
    }

    #[tokio::test]
    async fn rate_limit_204_idle_and_premium_required_are_handled_cleanly() {
        let _lock = TEST_LOCK.lock().await;
        reset_statics();
        let dir = tempfile::tempdir().expect("tempdir");
        let creds = dir.path().join("spotify-credentials.json");
        let store = test_store();
        write_tokens_with_store(
            store.as_ref(),
            &creds,
            &SpotifyTokens {
                access_token: "valid-token".to_owned(),
                refresh_token: "refresh-1".to_owned(),
                expires_at_unix_secs: now_unix_secs() + 3600,
                scopes: vec![],
            },
        )
        .expect("write");

        let hits = Arc::new(AtomicUsize::new(0));
        let hits_ref = Arc::clone(&hits);
        let (base, server) = spawn_mock_server(move |line, _body| {
            hits_ref.fetch_add(1, Ordering::SeqCst);
            if line.starts_with("GET /v1/me/player ") {
                return (204, vec![], String::new());
            }
            if line.starts_with("PUT /v1/me/player/play") {
                return (
                    403,
                    vec![("Content-Type", "application/json".to_owned())],
                    r#"{"error":{"status":403,"message":"Premium required","reason":"PREMIUM_REQUIRED"}}"#
                        .to_owned(),
                );
            }
            if line.starts_with("GET /v1/me/playlists") {
                return (
                    429,
                    vec![("Retry-After", "10".to_owned())],
                    String::new(),
                );
            }
            (404, vec![], String::new())
        })
        .await;
        let endpoints = SpotifyEndpoints {
            token_url: format!("{base}/api/token"),
            api_base: format!("{base}/v1"),
        };
        let cfg = SpotifyConfig {
            client_id: TEST_CLIENT_ID.to_owned(),
            preferred_device_id: None,
        };

        // 204 idle returns connected: true, playback: null
        let status = handle_command_with_endpoints(
            &cfg,
            &store,
            &creds,
            &endpoints,
            json!({ "type": "spotify", "action": "status" }),
        )
        .await;
        assert_eq!(status["connected"], true);
        assert!(status["playback"].is_null());

        // 403 PREMIUM_REQUIRED returns typed error without leaking secrets
        let play = handle_command_with_endpoints(
            &cfg,
            &store,
            &creds,
            &endpoints,
            json!({ "type": "spotify", "action": "play" }),
        )
        .await;
        assert_eq!(play["type"], "error");
        assert_eq!(play["kind"], "premium_required");
        assert!(!play.to_string().contains("valid-token"));

        // 429 sets backoff so second call short-circuits without hitting server
        let before = hits.load(Ordering::SeqCst);
        let rl1 = handle_command_with_endpoints(
            &cfg,
            &store,
            &creds,
            &endpoints,
            json!({ "type": "spotify", "action": "playlists" }),
        )
        .await;
        assert_eq!(rl1["kind"], "rate_limited");
        let after_first = hits.load(Ordering::SeqCst);
        assert_eq!(after_first, before + 1);

        let rl2 = handle_command_with_endpoints(
            &cfg,
            &store,
            &creds,
            &endpoints,
            json!({ "type": "spotify", "action": "playlists" }),
        )
        .await;
        assert_eq!(rl2["kind"], "rate_limited");
        assert_eq!(hits.load(Ordering::SeqCst), after_first);
        server.abort();
    }

    #[tokio::test]
    async fn command_dispatch_normalizes_playback_library_queue_playlists_and_search() {
        let _lock = TEST_LOCK.lock().await;
        reset_statics();
        let dir = tempfile::tempdir().expect("tempdir");
        let creds = dir.path().join("spotify-credentials.json");
        let store = test_store();
        write_tokens_with_store(
            store.as_ref(),
            &creds,
            &SpotifyTokens {
                access_token: "valid-token".to_owned(),
                refresh_token: "refresh-1".to_owned(),
                expires_at_unix_secs: now_unix_secs() + 3600,
                scopes: vec![],
            },
        )
        .expect("write");

        let (base, server) = spawn_mock_server(|line, _body| {
            let ok = |v: Value| {
                (
                    200,
                    vec![("Content-Type", "application/json".to_owned())],
                    v.to_string(),
                )
            };
            if line.starts_with("GET /v1/me/player ") {
                return ok(json!({
                    "is_playing": true,
                    "progress_ms": 12000,
                    "shuffle_state": true,
                    "repeat_state": "track",
                    "device": { "id": "dev1", "name": "Workstation", "type": "Computer", "is_active": true, "volume_percent": 65 },
                    "item": {
                        "id": "trk1",
                        "uri": "spotify:track:trk1",
                        "name": "Midnight City",
                        "duration_ms": 243000,
                        "artists": [{ "name": "M83" }],
                        "album": { "name": "Hurry Up", "images": [{ "url": "https://i.scdn.co/image/abc" }] }
                    }
                }));
            }
            if line.starts_with("GET /v1/me/library/contains?") {
                return ok(json!([true]));
            }
            if line.starts_with("GET /v1/playlists/pl1/items") {
                return ok(json!({
                    "items": [{ "item": { "id": "t2", "uri": "spotify:track:t2", "name": "Track Two", "duration_ms": 180000, "artists": [{ "name": "Artist B" }] } }]
                }));
            }
            if line.starts_with("GET /v1/search?") {
                return ok(json!({
                    "tracks": { "items": [{ "id": "t3", "uri": "spotify:track:t3", "name": "Search Hit", "duration_ms": 200000, "artists": [{ "name": "Artist C" }] }] },
                    "albums": { "items": [] },
                    "playlists": { "items": [] }
                }));
            }
            (204, vec![], String::new())
        })
        .await;
        let endpoints = SpotifyEndpoints {
            token_url: format!("{base}/api/token"),
            api_base: format!("{base}/v1"),
        };
        let cfg = SpotifyConfig {
            client_id: TEST_CLIENT_ID.to_owned(),
            preferred_device_id: None,
        };

        let status = handle_command_with_endpoints(
            &cfg,
            &store,
            &creds,
            &endpoints,
            json!({ "type": "spotify", "action": "status" }),
        )
        .await;
        assert_eq!(status["playback"]["is_playing"], true);
        assert_eq!(status["playback"]["track"]["name"], "Midnight City");
        assert_eq!(status["playback"]["device"]["volume_percent"], 65);

        let liked = handle_command_with_endpoints(
            &cfg,
            &store,
            &creds,
            &endpoints,
            json!({ "type": "spotify", "action": "like_check", "uri": "spotify:track:trk1" }),
        )
        .await;
        assert_eq!(liked["saved"], true);

        let pl_items = handle_command_with_endpoints(
            &cfg,
            &store,
            &creds,
            &endpoints,
            json!({ "type": "spotify", "action": "playlist_items", "playlist_id": "pl1" }),
        )
        .await;
        assert_eq!(pl_items["tracks"][0]["name"], "Track Two");

        let search = handle_command_with_endpoints(
            &cfg,
            &store,
            &creds,
            &endpoints,
            json!({ "type": "spotify", "action": "search", "query": "hit" }),
        )
        .await;
        assert_eq!(search["results"]["tracks"][0]["name"], "Search Hit");
        server.abort();
    }

    #[tokio::test]
    async fn refresh_400_invalid_grant_deletes_tokens_and_stops_polling() {
        let _lock = TEST_LOCK.lock().await;
        reset_statics();
        let dir = tempfile::tempdir().expect("tempdir");
        let creds = dir.path().join("spotify-credentials.json");
        let store = test_store();
        write_tokens_with_store(
            store.as_ref(),
            &creds,
            &SpotifyTokens {
                access_token: "expired-access".to_owned(),
                refresh_token: "revoked-refresh".to_owned(),
                expires_at_unix_secs: 1,
                scopes: vec![],
            },
        )
        .expect("write");

        let token_hits = Arc::new(AtomicUsize::new(0));
        let token_hits_ref = Arc::clone(&token_hits);
        let (base, server) = spawn_mock_server(move |line, _body| {
            if line.starts_with("POST /api/token") {
                token_hits_ref.fetch_add(1, Ordering::SeqCst);
                return (
                    400,
                    vec![("Content-Type", "application/json".to_owned())],
                    r#"{"error":"invalid_grant","error_description":"Refresh token revoked"}"#
                        .to_owned(),
                );
            }
            (500, vec![], String::new())
        })
        .await;
        let endpoints = SpotifyEndpoints {
            token_url: format!("{base}/api/token"),
            api_base: format!("{base}/v1"),
        };
        let cfg = SpotifyConfig {
            client_id: TEST_CLIENT_ID.to_owned(),
            preferred_device_id: None,
        };

        let first = handle_command_with_endpoints(
            &cfg,
            &store,
            &creds,
            &endpoints,
            json!({ "type": "spotify", "action": "status" }),
        )
        .await;
        assert_eq!(first["type"], "spotify");
        assert_eq!(first["connected"], false);
        assert!(read_tokens_with_store(store.as_ref(), &creds).is_none());
        assert_eq!(token_hits.load(Ordering::SeqCst), 1);

        let second = handle_command_with_endpoints(
            &cfg,
            &store,
            &creds,
            &endpoints,
            json!({ "type": "spotify", "action": "status" }),
        )
        .await;
        assert_eq!(second["connected"], false);
        assert_eq!(token_hits.load(Ordering::SeqCst), 1);
        server.abort();
    }

    #[tokio::test]
    async fn refresh_5xx_maps_to_network_error_and_keeps_tokens() {
        let _lock = TEST_LOCK.lock().await;
        reset_statics();
        let dir = tempfile::tempdir().expect("tempdir");
        let creds = dir.path().join("spotify-credentials.json");
        let store = test_store();
        write_tokens_with_store(
            store.as_ref(),
            &creds,
            &SpotifyTokens {
                access_token: "expired-access".to_owned(),
                refresh_token: "valid-refresh".to_owned(),
                expires_at_unix_secs: 1,
                scopes: vec![],
            },
        )
        .expect("write");

        let (base, server) = spawn_mock_server(|_line, _body| {
            (
                503,
                vec![("Content-Type", "application/json".to_owned())],
                r#"{"error":"temporarily_unavailable"}"#.to_owned(),
            )
        })
        .await;
        let endpoints = SpotifyEndpoints {
            token_url: format!("{base}/api/token"),
            api_base: format!("{base}/v1"),
        };

        let err = valid_token_with_endpoints(TEST_CLIENT_ID, &store, &creds, &endpoints, false)
            .await
            .expect_err("5xx should error");
        assert_eq!(err.kind, SpotifyErrorKind::Network);
        assert!(read_tokens_with_store(store.as_ref(), &creds).is_some());
        server.abort();
    }

    #[test]
    fn redirect_uri_parses_ipv4_ipv6_localhost_and_missing_port() {
        let uri_for = |host: Option<&str>| {
            let mut headers = HeaderMap::new();
            if let Some(h) = host {
                headers.insert(header::HOST, header::HeaderValue::from_str(h).unwrap());
            }
            redirect_uri_from_headers(&headers)
        };
        assert_eq!(
            uri_for(Some("127.0.0.1:41739")),
            "http://127.0.0.1:41739/spotify/callback"
        );
        assert_eq!(
            uri_for(Some("[::1]:41739")),
            "http://127.0.0.1:41739/spotify/callback"
        );
        assert_eq!(
            uri_for(Some("[::1]")),
            "http://127.0.0.1:41738/spotify/callback"
        );
        assert_eq!(
            uri_for(Some("::1")),
            "http://127.0.0.1:41738/spotify/callback"
        );
        assert_eq!(
            uri_for(Some("localhost:41740")),
            "http://127.0.0.1:41740/spotify/callback"
        );
        assert_eq!(
            uri_for(Some("localhost")),
            "http://127.0.0.1:41738/spotify/callback"
        );
        assert_eq!(
            uri_for(Some("127.0.0.1")),
            "http://127.0.0.1:41738/spotify/callback"
        );
        assert_eq!(uri_for(None), "http://127.0.0.1:41738/spotify/callback");
    }

    #[tokio::test]
    async fn put_config_changing_client_id_clears_tokens_and_pending_oauth() {
        let _lock = TEST_LOCK.lock().await;
        reset_statics();
        let dir = tempfile::tempdir().expect("tempdir");
        let creds = dir.path().join("spotify-credentials.json");
        let store = test_store();

        let state = AppState {
            db: std::sync::Arc::new(tokio::sync::Mutex::new(
                Database::open_in_memory().expect("db"),
            )),
            bearer_token: "test-bearer".to_owned(),
            orchestrator: None,
            remote: std::sync::Arc::new(crate::remote::RemoteManager::new()),
        };
        {
            let db = state.db.lock().await;
            save_config(
                &db,
                &SpotifyConfig {
                    client_id: TEST_CLIENT_ID.to_owned(),
                    preferred_device_id: None,
                },
            )
            .expect("save");
        }
        write_tokens_at(
            &creds,
            &SpotifyTokens {
                access_token: "access-1".to_owned(),
                refresh_token: "refresh-1".to_owned(),
                expires_at_unix_secs: now_unix_secs() + 3600,
                scopes: vec![],
            },
        )
        .expect("write");
        start_oauth(TEST_CLIENT_ID, "http://127.0.0.1:41738/spotify/callback").expect("start");

        let mut headers = HeaderMap::new();
        headers.insert(
            header::AUTHORIZATION,
            header::HeaderValue::from_static("Bearer test-bearer"),
        );
        let resp = put_config_with_store(
            &headers,
            &state,
            PutSpotifyConfigPayload {
                client_id: "fedcba9876543210fedcba9876543210".to_owned(),
                preferred_device_id: None,
            },
            &store,
            &creds,
        )
        .await
        .expect("put_config_with_store");
        assert_eq!(resp.into_response().status(), StatusCode::OK);
        assert!(read_tokens_with_store(store.as_ref(), &creds).is_none());
        assert!(PENDING_OAUTH.lock().expect("lock").is_none());
    }

    #[tokio::test]
    async fn art_proxy_rejects_redirects_and_svg_and_allows_raster_types() {
        let _lock = TEST_LOCK.lock().await;
        let (base, server) = spawn_mock_server(|line, _body| {
            if line.starts_with("GET /redirect ") {
                return (
                    302,
                    vec![("Location", "http://127.0.0.1/png".to_owned())],
                    String::new(),
                );
            }
            if line.starts_with("GET /svg ") {
                return (
                    200,
                    vec![("Content-Type", "image/svg+xml".to_owned())],
                    "<svg/>".to_owned(),
                );
            }
            if line.starts_with("GET /png ") {
                return (
                    200,
                    vec![("Content-Type", "image/png; charset=utf-8".to_owned())],
                    "PNGDATA".to_owned(),
                );
            }
            if line.starts_with("GET /webp ") {
                return (
                    200,
                    vec![("Content-Type", "image/webp".to_owned())],
                    "WEBPDATA".to_owned(),
                );
            }
            (404, vec![], String::new())
        })
        .await;

        assert_eq!(
            fetch_art_bytes("https://evil.example/a.png").await,
            Err(StatusCode::BAD_REQUEST)
        );
        assert_eq!(
            fetch_art_bytes_with_policy(&format!("{base}/redirect"), false).await,
            Err(StatusCode::BAD_GATEWAY)
        );
        assert_eq!(
            fetch_art_bytes_with_policy(&format!("{base}/svg"), false).await,
            Err(StatusCode::UNSUPPORTED_MEDIA_TYPE)
        );
        assert_eq!(
            fetch_art_bytes_with_policy(&format!("{base}/png"), false).await,
            Ok(("image/png".to_owned(), b"PNGDATA".to_vec()))
        );
        assert_eq!(
            fetch_art_bytes_with_policy(&format!("{base}/webp"), false).await,
            Ok(("image/webp".to_owned(), b"WEBPDATA".to_vec()))
        );
        server.abort();
    }

    #[derive(Default)]
    struct TestSecretStore {
        value: std::sync::Mutex<Option<String>>,
        broken: bool,
        delete_fails: bool,
    }

    impl crate::claude_token::SecretStore for TestSecretStore {
        fn load(&self) -> Result<Option<String>, ()> {
            if self.broken {
                return Err(());
            }
            Ok(self.value.lock().unwrap().clone())
        }

        fn save(&self, token: &str) -> Result<(), ()> {
            if self.broken {
                return Err(());
            }
            *self.value.lock().unwrap() = Some(token.to_owned());
            Ok(())
        }

        fn delete(&self) -> Result<(), ()> {
            if self.broken || self.delete_fails {
                return Err(());
            }
            *self.value.lock().unwrap() = None;
            Ok(())
        }
    }

    #[test]
    fn disconnect_fails_when_the_store_still_holds_tokens() {
        let dir = tempfile::tempdir().expect("tempdir");
        let fallback = dir.path().join("spotify-credentials.json");
        let store = TestSecretStore {
            value: std::sync::Mutex::new(Some("{}".to_owned())),
            delete_fails: true,
            ..Default::default()
        };
        assert!(remove_tokens_with_store(&store, &fallback).is_err());
        assert!(store.value.lock().unwrap().is_some());
        let empty = TestSecretStore {
            delete_fails: true,
            ..Default::default()
        };
        assert!(remove_tokens_with_store(&empty, &fallback).is_ok());
    }

    #[test]
    fn secret_store_saves_migrates_and_falls_back_when_unavailable() {
        let dir = tempfile::tempdir().expect("tempdir");
        let fallback = dir.path().join("spotify-credentials.json");
        let tokens = SpotifyTokens {
            access_token: "acc-1".to_owned(),
            refresh_token: "ref-1".to_owned(),
            expires_at_unix_secs: 9999999999,
            scopes: vec!["user-read-playback-state".to_owned()],
        };

        // 1. Working secret store saves to store and does not leave plaintext file
        let store = TestSecretStore::default();
        write_tokens_with_store(&store, &fallback, &tokens).expect("write to store");
        assert!(store.value.lock().unwrap().is_some());
        assert!(!fallback.exists());
        assert_eq!(
            read_tokens_with_store(&store, &fallback),
            Some(tokens.clone())
        );

        // 2. Delete removes from store
        remove_tokens_with_store(&store, &fallback).expect("delete");
        assert!(store.value.lock().unwrap().is_none());
        assert_eq!(read_tokens_with_store(&store, &fallback), None);

        // 3. Broken secret store falls back to private file
        let broken = TestSecretStore {
            broken: true,
            ..Default::default()
        };
        write_tokens_with_store(&broken, &fallback, &tokens).expect("fallback write");
        assert!(fallback.exists());
        assert_eq!(
            read_tokens_with_store(&broken, &fallback),
            Some(tokens.clone())
        );

        // 4. First read with a working secret store migrates the legacy file and deletes it
        let fresh_store = TestSecretStore::default();
        assert_eq!(
            read_tokens_with_store(&fresh_store, &fallback),
            Some(tokens.clone())
        );
        assert!(fresh_store.value.lock().unwrap().is_some());
        assert!(!fallback.exists());
    }

    #[tokio::test]
    async fn empty_put_commands_send_content_length_zero_and_surface_http_status() {
        let _lock = TEST_LOCK.lock().await;
        reset_statics();
        let dir = tempfile::tempdir().expect("tempdir");
        let creds = dir.path().join("spotify-credentials.json");
        let store = test_store();
        write_tokens_with_store(
            store.as_ref(),
            &creds,
            &SpotifyTokens {
                access_token: "access-ok".to_owned(),
                refresh_token: "refresh-ok".to_owned(),
                expires_at_unix_secs: now_unix_secs() + 3600,
                scopes: vec!["user-modify-playback-state".to_owned()],
            },
        )
        .expect("write");

        let fail_next = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let fail_ref = Arc::clone(&fail_next);
        let seen_headers = Arc::new(std::sync::Mutex::new(String::new()));
        let seen_ref = Arc::clone(&seen_headers);

        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let fail_ref = Arc::clone(&fail_ref);
                let seen_ref = Arc::clone(&seen_ref);
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 8192];
                    let n = stream.read(&mut buf).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    let req = String::from_utf8_lossy(&buf[..n]).to_string();
                    *seen_ref.lock().expect("lock") = req.clone();
                    let resp = if fail_ref.load(Ordering::SeqCst) {
                        "HTTP/1.1 502 Bad Gateway\r\nContent-Length: 11\r\nConnection: close\r\n\r\nBad Gateway"
                    } else if req
                        .to_ascii_lowercase()
                        .contains("\r\ncontent-length: 0\r\n")
                    {
                        "HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    } else {
                        "HTTP/1.1 411 Length Required\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    };
                    let _ = stream.write_all(resp.as_bytes()).await;
                });
            }
        });

        let endpoints = SpotifyEndpoints {
            token_url: format!("http://{addr}/api/token"),
            api_base: format!("http://{addr}/v1"),
        };
        let cfg = SpotifyConfig {
            client_id: TEST_CLIENT_ID.to_owned(),
            preferred_device_id: None,
        };

        let ok = handle_command_with_endpoints(
            &cfg,
            &store,
            &creds,
            &endpoints,
            json!({ "type": "spotify", "action": "pause" }),
        )
        .await;
        assert_eq!(
            ok["ok"], true,
            "pause should send Content-Length: 0, got {ok}"
        );
        assert!(
            seen_headers
                .lock()
                .expect("lock")
                .to_ascii_lowercase()
                .contains("content-length: 0")
        );

        fail_next.store(true, Ordering::SeqCst);
        let err = handle_command_with_endpoints(
            &cfg,
            &store,
            &creds,
            &endpoints,
            json!({ "type": "spotify", "action": "pause" }),
        )
        .await;
        assert_eq!(err["type"], "error");
        assert!(
            err["message"]
                .as_str()
                .is_some_and(|m| m.contains("HTTP 502")),
            "expected HTTP status in error, got {err}"
        );
        server.abort();
    }
}

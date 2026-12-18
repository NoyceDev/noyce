//! Settings > Agents > "Use a long-lived Claude token for every Claude run in Noyce".
//!
//! The token from `claude setup-token` lives only in the system secret store (Credential
//! Manager through DPAPI, Keychain or Secret Service) and, while Noyce runs, in memory. The
//! settings database keeps only whether one is saved, whether it is on, the last test and why
//! it is failing. Nothing here ever returns, logs or stores the token itself: the app gets
//! `configured`, a four-character hint and the test result.
//!
//! When on, every Claude Code process Noyce starts gets it as `CLAUDE_CODE_OAUTH_TOKEN` (see
//! `noyce_pty::claude_token`). A run refused at start marks the token failing, so later runs
//! use the normal sign-in until a new token is saved or a test passes.

use crate::api::{AppState, validate_auth};
use axum::Json;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use noyce_core::profiles::{DEFAULT_PROFILE_ID, validate_profile_id};
use noyce_pty::claude_token as pty_token;
use noyce_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::Digest as _;
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio::sync::Mutex;

/// Settings database key for the non-secret state.
pub(crate) const PREF_KEY: &str = "claude_token";
/// Secret store entry name.
pub(crate) const SECRET_NAME: &str = "claude-oauth-token";
/// How long the Test button waits for Claude.
const TEST_LIMIT: Duration = Duration::from_secs(60);

/// Shown when Claude refuses the token.
pub(crate) const REJECTED: &str =
    "This token was rejected. Run claude setup-token again and paste the new token.";
/// Settings note when a run was refused at start.
pub(crate) const FAILING_REASON: &str = "Claude refused the token when a run started (401, invalid bearer token). Noyce is using your normal Claude sign-in until you save a new token or a test passes.";
/// A run's note when it was started again without the token.
pub(crate) const RUN_FALLBACK: &str = "Your long-lived Claude token was refused when this run started, so Noyce started it again with your normal Claude sign-in. To use the token again, run claude setup-token in a terminal, paste the new token in Settings > Agents, then choose Test.";

fn short_sha256_hex(input: &str, hex_chars: usize) -> String {
    use std::fmt::Write as _;
    let digest = sha2::Sha256::digest(input.as_bytes());
    let mut out = String::with_capacity(hex_chars);
    for byte in digest {
        let _ = write!(&mut out, "{byte:02x}");
        if out.len() >= hex_chars {
            out.truncate(hex_chars);
            break;
        }
    }
    out
}

/// Whose token: this computer's, one WSL distro's own (created with `claude setup-token`
/// inside that distro), or a non-default unified profile's host/WSL slot. Each keeps its own
/// secret store entry and settings; none is ever handed to another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Scope {
    Host,
    Wsl(String),
    ProfileHost(String),
    ProfileWsl(String, String),
}

impl Scope {
    /// A distro scope for a valid distro name in the default profile, or `None`.
    pub(crate) fn wsl(distro: &str) -> Option<Self> {
        noyce_core::wsl::valid_origin(&format!("wsl:{distro}"))
            .then(|| Self::Wsl(distro.to_owned()))
    }

    /// Resolves a scope for `(profile_id, distro)`, validating both identifiers.
    pub(crate) fn for_profile(profile_id: &str, distro: Option<&str>) -> Option<Self> {
        if profile_id == DEFAULT_PROFILE_ID {
            return match distro {
                Some(d) => Self::wsl(d),
                None => Some(Self::Host),
            };
        }
        validate_profile_id(profile_id).ok()?;
        match distro {
            Some(d) => noyce_core::wsl::valid_origin(&format!("wsl:{d}"))
                .then(|| Self::ProfileWsl(profile_id.to_owned(), d.to_owned())),
            None => Some(Self::ProfileHost(profile_id.to_owned())),
        }
    }

    /// Unified profile identifier that owns this scope.
    pub(crate) fn profile_id(&self) -> &str {
        match self {
            Self::Host | Self::Wsl(_) => DEFAULT_PROFILE_ID,
            Self::ProfileHost(pid) | Self::ProfileWsl(pid, _) => pid,
        }
    }

    /// WSL distro name for this scope, or `None` for a host scope.
    pub(crate) fn distro(&self) -> Option<&str> {
        match self {
            Self::Host | Self::ProfileHost(_) => None,
            Self::Wsl(d) | Self::ProfileWsl(_, d) => Some(d),
        }
    }

    fn key(&self) -> String {
        match self {
            Self::Host => String::new(),
            Self::Wsl(distro) => distro.clone(),
            Self::ProfileHost(pid) => format!("{pid}:"),
            Self::ProfileWsl(pid, distro) => format!("{pid}:{distro}"),
        }
    }

    fn pref_key(&self) -> String {
        match self {
            Self::Host => PREF_KEY.to_owned(),
            Self::Wsl(distro) => format!("{PREF_KEY}_wsl:{distro}"),
            Self::ProfileHost(pid) => noyce_core::profiles::pref_key(pid, PREF_KEY),
            Self::ProfileWsl(pid, distro) => {
                noyce_core::profiles::pref_key(pid, &format!("{PREF_KEY}_wsl:{distro}"))
            }
        }
    }

    pub(crate) fn secret_name(&self) -> String {
        match self {
            Self::Host => SECRET_NAME.to_owned(),
            Self::Wsl(distro) => {
                if distro
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                    && SECRET_NAME.len() + 5 + distro.len() <= 64
                {
                    format!("{SECRET_NAME}-wsl-{distro}")
                } else {
                    format!("claude-tok-wsl-{}", short_sha256_hex(distro, 16))
                }
            }
            Self::ProfileHost(pid) => noyce_core::profiles::secret_key(pid, SECRET_NAME),
            Self::ProfileWsl(pid, distro) => noyce_core::profiles::secret_key(
                pid,
                &format!("claude-wsl-{}", short_sha256_hex(distro, 12)),
            ),
        }
    }
}

/// The saved tokens, in memory only, by [`Scope::key`].
static SAVED: std::sync::Mutex<std::collections::BTreeMap<String, String>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());
/// The database, for failures reported from places that do not hold it.
static DB: OnceLock<Arc<Mutex<Database>>> = OnceLock::new();

type ApiError = (StatusCode, Json<Value>);

fn error(status: StatusCode, message: impl Into<String>) -> ApiError {
    (
        status,
        Json(json!({"ok": false, "message": message.into()})),
    )
}

const STORE_ERROR: &str = "Noyce could not read or save its settings database. Check that the disk has free space and the Noyce data folder is writable, then try again.";

fn secret_store_error(action: &str) -> ApiError {
    error(
        StatusCode::INTERNAL_SERVER_ERROR,
        format!(
            "Noyce could not {action} in your system's secure storage (Credential Manager, Keychain or Secret Service). Make sure it is available and unlocked, then try again. On Linux this needs secret-tool (the libsecret-tools package) and an unlocked keyring."
        ),
    )
}

/// What a test found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Outcome {
    Works,
    Rejected,
    NotInstalled,
    Error,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct TestResult {
    pub ok: bool,
    pub outcome: Outcome,
    pub message: String,
    pub at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Failing {
    pub reason: String,
    pub at: String,
}

/// The non-secret state kept in the settings database.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Prefs {
    pub configured: bool,
    pub enabled: bool,
    pub last_test: Option<TestResult>,
    pub failing: Option<Failing>,
}

/// Where the token is kept. The OS store in the app; a memory store in tests.
pub(crate) trait SecretStore: Send + Sync {
    fn load(&self) -> Result<Option<String>, ()>;
    fn save(&self, token: &str) -> Result<(), ()>;
    fn delete(&self) -> Result<(), ()>;
}

/// A shared store handle.
pub(crate) type Store = Arc<dyn SecretStore>;

/// The system secret store, under one entry name.
pub(crate) struct OsStore {
    name: String,
}

fn os_store(scope: &Scope) -> Store {
    Arc::new(OsStore {
        name: scope.secret_name(),
    })
}

/// Runs a store call off the async threads (the OS stores start a helper process).
async fn blocking<T: Send + 'static>(
    store: &Store,
    call: impl FnOnce(&dyn SecretStore) -> Result<T, ()> + Send + 'static,
) -> Result<T, ()> {
    let store = Arc::clone(store);
    tokio::task::spawn_blocking(move || call(store.as_ref()))
        .await
        .unwrap_or(Err(()))
}

impl SecretStore for OsStore {
    fn load(&self) -> Result<Option<String>, ()> {
        noyce_platform::secrets::load_secret(&self.name)
            .map(|value| value.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty()))
            .map_err(|_| ())
    }
    fn save(&self, token: &str) -> Result<(), ()> {
        noyce_platform::secrets::save_secret(&self.name, token).map_err(|_| ())
    }
    fn delete(&self) -> Result<(), ()> {
        noyce_platform::secrets::delete_secret(&self.name).map_err(|_| ())
    }
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

fn load_prefs(db: &Database) -> Result<Prefs, ApiError> {
    load_prefs_in(db, &Scope::Host)
}

fn load_prefs_in(db: &Database, scope: &Scope) -> Result<Prefs, ApiError> {
    let text = db
        .conn_query_pref(&scope.pref_key())
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, STORE_ERROR))?;
    Ok(text
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default())
}

fn save_prefs_in(db: &Database, scope: &Scope, prefs: &Prefs) -> Result<(), ApiError> {
    let text = serde_json::to_string(prefs)
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, STORE_ERROR))?;
    db.conn_execute_pref(&scope.pref_key(), &text)
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, STORE_ERROR))
}

fn saved_in(scope: &Scope) -> Option<String> {
    SAVED
        .lock()
        .ok()
        .and_then(|map| map.get(&scope.key()).cloned())
}

#[cfg(test)]
fn set_saved(token: Option<String>) {
    set_saved_in(&Scope::Host, token);
}

fn set_saved_in(scope: &Scope, token: Option<String>) {
    if let Ok(mut map) = SAVED.lock() {
        match token {
            Some(token) => map.insert(scope.key(), token),
            None => map.remove(&scope.key()),
        };
    }
}

/// The last four characters, for "Saved, ends in ...abcd".
fn hint(token: &str) -> String {
    let chars: Vec<char> = token.chars().collect();
    chars[chars.len().saturating_sub(4)..].iter().collect()
}

/// Whether new launches should get the token.
fn in_use(prefs: &Prefs) -> bool {
    prefs.configured && prefs.enabled && prefs.failing.is_none()
}

/// Hands the token to new Claude launches in `scope`, or stops doing so.
fn apply_in(scope: &Scope, prefs: &Prefs) {
    let token = if in_use(prefs) { saved_in(scope) } else { None };
    pty_token::set_for_profile(scope.profile_id(), scope.distro(), token);
}

/// The app's view: never the token, only whether one is saved and its last four characters.
pub(crate) fn view(prefs: &Prefs, token: Option<&str>) -> Value {
    json!({
        "configured": prefs.configured,
        "hint": token.filter(|_| prefs.configured).map(hint),
        "enabled": prefs.enabled,
        "in_use": in_use(prefs) && token.is_some(),
        "last_test": prefs.last_test,
        "failing": prefs.failing,
        "macos": cfg!(target_os = "macos"),
        "other_providers": crate::vendor_limits::other_long_lived_providers(),
    })
}

/// Checks a pasted token; the error says what is wrong and what to paste instead.
pub(crate) fn validate(raw: &str) -> Result<String, String> {
    let token = raw.trim();
    if token.is_empty() {
        return Err("Paste the token that claude setup-token printed, then choose Save.".into());
    }
    if token.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("That does not look like a Claude token: it has spaces or line breaks in the middle. Copy the token again as one line and paste it.".into());
    }
    if token.starts_with(&["sk", "ant", "api"].join("-")) {
        return Err("That is an Anthropic API key, not a sign-in token. Run claude setup-token in a terminal and paste the token it prints.".into());
    }
    if token.len() < 20 {
        return Err("That is too short to be a Claude token. Copy the whole line that claude setup-token printed and paste it again.".into());
    }
    if token.len() > 4096 || !token.is_ascii() {
        return Err("That does not look like a Claude token. Copy only the token line that claude setup-token printed and paste it again.".into());
    }
    Ok(token.to_owned())
}

/// Loads the saved token into memory at start and hands it out when on. Also keeps the
/// database for failures reported from headless runs.
pub(crate) async fn load_at_start(db: Arc<Mutex<Database>>) {
    let _ = DB.set(Arc::clone(&db));
    let prefs = match load_prefs(&*db.lock().await) {
        Ok(prefs) => prefs,
        Err(_) => return,
    };
    if prefs.configured {
        load_scope_at_start(&Scope::Host, &prefs).await;
    }
    let distros = tokio::task::spawn_blocking(noyce_platform::wsl::registered_distros)
        .await
        .unwrap_or_default();
    for scope in distros.iter().filter_map(|d| Scope::wsl(d)) {
        let Ok(prefs) = load_prefs_in(&*db.lock().await, &scope) else {
            continue;
        };
        if prefs.configured {
            load_scope_at_start(&scope, &prefs).await;
        }
    }
    let profile_ids: Vec<String> = {
        let guard = db.lock().await;
        guard
            .list_profiles()
            .unwrap_or_default()
            .into_iter()
            .filter(|p| p.id != DEFAULT_PROFILE_ID)
            .map(|p| p.id)
            .collect()
    };
    for pid in profile_ids {
        if let Some(scope) = Scope::for_profile(&pid, None)
            && let Ok(prefs) = load_prefs_in(&*db.lock().await, &scope)
            && prefs.configured
        {
            load_scope_at_start(&scope, &prefs).await;
        }
        for distro in &distros {
            if let Some(scope) = Scope::for_profile(&pid, Some(distro))
                && let Ok(prefs) = load_prefs_in(&*db.lock().await, &scope)
                && prefs.configured
            {
                load_scope_at_start(&scope, &prefs).await;
            }
        }
    }
}

async fn load_scope_at_start(scope: &Scope, prefs: &Prefs) {
    let store = os_store(scope);
    match tokio::task::spawn_blocking(move || store.load()).await {
        Ok(Ok(Some(token))) => set_saved_in(scope, Some(token)),
        _ => tracing::warn!("a saved Claude token could not be read from the secret store"),
    }
    apply_in(scope, prefs);
}

/// The scope a launch ran in. A launch that recorded a WSL distro or profile belongs exclusively
/// to that `(profile_id, environment)`: if either identifier is rejected there is no scope
/// (`None`), never the host's or the default profile's.
pub(crate) fn launch_scope(
    launched_profile: Option<&str>,
    launched_distro: Option<&str>,
    repo: &std::path::Path,
) -> Option<Scope> {
    let profile_id = launched_profile.unwrap_or(DEFAULT_PROFILE_ID);
    let distro = match launched_distro {
        Some(d) => Some(d.to_owned()),
        None => noyce_pty::wsl::target(repo).map(|(d, _)| d),
    };
    Scope::for_profile(profile_id, distro.as_deref())
}

/// [`mark_failing_in`] for the scope of a launch. A distro or profile rejected by scope parsing
/// changes nothing and is logged without any secret.
pub(crate) async fn mark_failing_for_launch(
    db: &Mutex<Database>,
    launched_profile: Option<&str>,
    launched_distro: Option<&str>,
    repo: &std::path::Path,
) {
    match launch_scope(launched_profile, launched_distro, repo) {
        Some(scope) => mark_failing_in(db, &scope).await,
        None => tracing::warn!(
            "Claude refused a token in a WSL distro or profile whose name is not valid; no token was changed"
        ),
    }
}

/// Records that Claude refused the token for `scope`, so later launches there use the normal sign-in.
pub(crate) async fn mark_failing_in(db: &Mutex<Database>, scope: &Scope) {
    let guard = db.lock().await;
    let Ok(mut prefs) = load_prefs_in(&guard, scope) else {
        return;
    };
    if prefs.failing.is_none() {
        prefs.failing = Some(Failing {
            reason: FAILING_REASON.to_owned(),
            at: now(),
        });
        let _ = save_prefs_in(&guard, scope, &prefs);
        tracing::warn!(scope = %scope.key(), "Claude refused the long-lived token; using the normal sign-in");
    }
    apply_in(scope, &prefs);
}

/// Records that Claude refused this computer's token, so later launches use the normal sign-in.
#[cfg(test)]
pub(crate) async fn mark_failing(db: &Mutex<Database>) {
    mark_failing_in(db, &Scope::Host).await;
}

/// [`mark_failing_in`] for callers without the database (headless runs), for the scope the run used.
pub(crate) fn report_failure(scope: Scope) {
    if let Some(db) = DB.get() {
        let db = Arc::clone(db);
        tokio::spawn(async move { report_failure_in(&db, scope).await });
    } else if scope == Scope::Host {
        pty_token::set(None);
    }
}

async fn report_failure_in(db: &Mutex<Database>, scope: Scope) {
    if scope == Scope::Host {
        pty_token::set(None);
    }
    mark_failing_in(db, &scope).await;
}

/// Watches Claude sessions started with the token: one refused at start marks it failing.
/// Workers and scheduled runs also start that run again themselves.
pub(crate) async fn watch(db: Arc<Mutex<Database>>) {
    let mut ticker = tokio::time::interval(Duration::from_secs(10));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        ticker.tick().await;
        for id in pty_token::recent_launches() {
            let Ok(record) = noyce_pty::load_session_record(&id) else {
                continue;
            };
            if noyce_pty::auth_failed(&record).await {
                mark_failing_for_launch(
                    &db,
                    pty_token::launched_profile(&id).as_deref(),
                    pty_token::launched_distro(&id).as_deref(),
                    std::path::Path::new(&record.repo_path),
                )
                .await;
            }
        }
    }
}

/// Whether a run refused at start gets its one start without the token: only a Claude run
/// that got the token, that Claude refused, and that was not already started again.
pub(crate) fn retry_due(
    agent: &str,
    used_token: bool,
    already_retried: bool,
    refused: bool,
) -> bool {
    pty_token::is_claude(agent) && used_token && !already_retried && refused
}

// ---- Operations (the handlers wrap these with the OS store) ----

#[derive(Debug, Default, Deserialize)]
pub(crate) struct SaveRequest {
    #[serde(default)]
    pub token: Option<String>,
    #[serde(default)]
    pub enabled: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct TestRequest {
    /// An unsaved token to try before saving; otherwise the saved one.
    #[serde(default)]
    pub token: Option<String>,
}

async fn ensure_loaded_in(prefs: &Prefs, store: &Store, scope: &Scope) -> Result<(), ApiError> {
    if prefs.configured && saved_in(scope).is_none() {
        let token = blocking(store, |s| s.load())
            .await
            .map_err(|()| secret_store_error("read the saved Claude token"))?;
        set_saved_in(scope, token);
    }
    Ok(())
}

pub(crate) async fn get_view_in(
    db: &Mutex<Database>,
    store: &Store,
    scope: &Scope,
) -> Result<Value, ApiError> {
    let prefs = load_prefs_in(&*db.lock().await, scope)?;
    let loaded = ensure_loaded_in(&prefs, store, scope).await;
    let mut out = view(&prefs, saved_in(scope).as_deref());
    out["profile_id"] = Value::from(scope.profile_id());
    if let Err((_, Json(body))) = loaded {
        out["store_error"] = body["message"].clone();
    }
    Ok(out)
}

pub(crate) async fn save_in(
    db: &Mutex<Database>,
    store: &Store,
    scope: &Scope,
    request: SaveRequest,
) -> Result<Value, ApiError> {
    let mut prefs = load_prefs_in(&*db.lock().await, scope)?;
    if let Some(raw) = request.token.as_deref() {
        let token = validate(raw).map_err(|m| error(StatusCode::BAD_REQUEST, m))?;
        let copy = token.clone();
        blocking(store, move |s| s.save(&copy))
            .await
            .map_err(|()| secret_store_error("save the Claude token"))?;
        let first = !prefs.configured;
        set_saved_in(scope, Some(token));
        prefs.configured = true;
        prefs.failing = None;
        prefs.last_test = None;
        // On macOS a Claude process given this token has been reported to remove the
        // Keychain sign-in when it exits, so there it stays off until turned on.
        prefs.enabled = request.enabled.unwrap_or(if first {
            !cfg!(target_os = "macos")
        } else {
            prefs.enabled
        });
        pty_token::clear_launches();
    } else if let Some(enabled) = request.enabled {
        if !prefs.configured {
            return Err(error(
                StatusCode::BAD_REQUEST,
                "Save a token first: run claude setup-token in a terminal, paste the token here and choose Save.",
            ));
        }
        prefs.enabled = enabled;
    } else {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "Paste the token that claude setup-token printed, then choose Save.",
        ));
    }
    save_prefs_in(&*db.lock().await, scope, &prefs)?;
    ensure_loaded_in(&prefs, store, scope).await?;
    apply_in(scope, &prefs);
    let mut out = view(&prefs, saved_in(scope).as_deref());
    out["profile_id"] = Value::from(scope.profile_id());
    Ok(out)
}

pub(crate) async fn remove_in(
    db: &Mutex<Database>,
    store: &Store,
    scope: &Scope,
) -> Result<Value, ApiError> {
    blocking(store, |s| s.delete())
        .await
        .map_err(|()| secret_store_error("remove the Claude token"))?;
    set_saved_in(scope, None);
    let prefs = Prefs::default();
    save_prefs_in(&*db.lock().await, scope, &prefs)?;
    pty_token::clear_launches();
    apply_in(scope, &prefs);
    let mut out = view(&prefs, None);
    out["profile_id"] = Value::from(scope.profile_id());
    Ok(out)
}

pub(crate) async fn test_in(
    db: &Mutex<Database>,
    store: &Store,
    scope: &Scope,
    request: TestRequest,
    command: impl FnOnce() -> std::process::Command,
) -> Result<Value, ApiError> {
    let mut prefs = load_prefs_in(&*db.lock().await, scope)?;
    let (token, is_saved) = match request.token.as_deref().filter(|t| !t.trim().is_empty()) {
        Some(raw) => (
            validate(raw).map_err(|m| error(StatusCode::BAD_REQUEST, m))?,
            false,
        ),
        None => {
            ensure_loaded_in(&prefs, store, scope).await?;
            let token = saved_in(scope).ok_or_else(|| {
                error(
                    StatusCode::BAD_REQUEST,
                    "There is no saved token to test. Run claude setup-token in a terminal, paste the token here, then choose Test.",
                )
            })?;
            (token, true)
        }
    };
    let result = run_test(command(), &token, TEST_LIMIT).await;
    if is_saved {
        prefs.last_test = Some(result.clone());
        if result.ok {
            prefs.failing = None;
        }
        save_prefs_in(&*db.lock().await, scope, &prefs)?;
        apply_in(scope, &prefs);
    }
    let mut out = view(&prefs, saved_in(scope).as_deref());
    out["profile_id"] = Value::from(scope.profile_id());
    out["result"] = serde_json::to_value(&result).unwrap_or(Value::Null);
    Ok(out)
}

/// Removes all host and WSL long-lived Claude tokens held for `profile_id`.
pub(crate) async fn clear_profile_tokens(db: &Mutex<Database>, profile_id: &str) {
    if let Some(host_scope) = Scope::for_profile(profile_id, None) {
        let configured = load_prefs_in(&*db.lock().await, &host_scope)
            .map(|p| p.configured)
            .unwrap_or(false);
        if configured || saved_in(&host_scope).is_some() {
            let _ = remove_in(db, &os_store(&host_scope), &host_scope).await;
        }
    }
    let distros = tokio::task::spawn_blocking(noyce_platform::wsl::registered_distros)
        .await
        .unwrap_or_default();
    for distro in distros {
        if let Some(scope) = Scope::for_profile(profile_id, Some(&distro)) {
            let configured = load_prefs_in(&*db.lock().await, &scope)
                .map(|p| p.configured)
                .unwrap_or(false);
            if configured || saved_in(&scope).is_some() {
                let _ = remove_in(db, &os_store(&scope), &scope).await;
            }
        }
    }
    pty_token::clear_profile(profile_id);
}

#[cfg(test)]
pub(crate) async fn get_view(db: &Mutex<Database>, store: &Store) -> Result<Value, ApiError> {
    get_view_in(db, store, &Scope::Host).await
}

#[cfg(test)]
pub(crate) async fn save(
    db: &Mutex<Database>,
    store: &Store,
    request: SaveRequest,
) -> Result<Value, ApiError> {
    save_in(db, store, &Scope::Host, request).await
}

#[cfg(test)]
pub(crate) async fn remove(db: &Mutex<Database>, store: &Store) -> Result<Value, ApiError> {
    remove_in(db, store, &Scope::Host).await
}

#[cfg(all(test, unix))]
pub(crate) async fn test(
    db: &Mutex<Database>,
    store: &Store,
    request: TestRequest,
    command: impl FnOnce() -> std::process::Command,
) -> Result<Value, ApiError> {
    test_in(db, store, &Scope::Host, request, command).await
}

/// The command the Test button runs: the installed Claude Code.
fn claude_command() -> std::process::Command {
    noyce_platform::executables::background_agent_command("claude")
}

/// The Test button's command for a distro: the Claude installed inside it, in a scratch home
/// there, with only `CLAUDE_CODE_OAUTH_TOKEN` (and the updater switch) passed in through
/// `WSLENV`. Nothing else from this computer's environment crosses.
/// `claude` is the distro's Claude by the path the shared scan found (see [`wsl_claude_path`]).
fn wsl_claude_command(distro: &str, claude: &str) -> std::process::Command {
    let mut command = std::process::Command::new("wsl.exe");
    command
        .args([
            "-d",
            distro,
            "--exec",
            "sh",
            "-lc",
            r#"c=$1; shift; case $c in */*) PATH="${c%/*}:$PATH" ;; esac; d=$(mktemp -d) && mkdir -p "$d/.claude" && cd "$d" && HOME="$d" CLAUDE_CONFIG_DIR="$d/.claude" exec "$c" "$@""#,
            "sh",
            claude,
        ])
        .env("WSLENV", format!("{}/u:DISABLE_AUTOUPDATER/u", pty_token::ENV));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(0x0800_0000);
    }
    command
}

/// The distro's Claude by the path the shared scan found (`~/.local/bin`, nvm, ...), else the bare
/// name. The scan runs `wsl.exe`, so it stays off the async workers that answer `/health`.
async fn wsl_claude_path(distro: String) -> String {
    tokio::task::spawn_blocking(move || {
        noyce_platform::wsl::agent_clis(&distro, true)
            .and_then(|scan| scan.get("claude").map(str::to_owned))
    })
    .await
    .ok()
    .flatten()
    .unwrap_or_else(|| "claude".to_owned())
}

/// Variables that would make the test use something other than the token.
const HIDDEN_CREDENTIALS: &[&str] = &[
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_BASE_URL",
    "ANTHROPIC_PROFILE",
    "ANTHROPIC_FEDERATION_RULE_ID",
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_VERTEX",
    "CLAUDE_CODE_USE_FOUNDRY",
];

/// Runs one tiny `claude -p` with only `token`, in a scratch home and Claude folder, so the
/// user's own sign-in is neither used nor touched (on macOS the Keychain entry Claude uses is
/// keyed to that scratch folder too).
pub(crate) async fn run_test(
    mut command: std::process::Command,
    token: &str,
    limit: Duration,
) -> TestResult {
    let finish = |outcome: Outcome, message: String| TestResult {
        ok: outcome == Outcome::Works,
        outcome,
        message: redact(&message, token),
        at: now(),
    };
    let scratch = match tempfile::Builder::new()
        .prefix("noyce-claude-test-")
        .tempdir()
    {
        Ok(dir) => dir,
        Err(error) => {
            return finish(
                Outcome::Error,
                format!(
                    "Noyce could not make a scratch folder for the test ({error}). Check that the disk has free space, then try again."
                ),
            );
        }
    };
    let home = scratch.path();
    let config = home.join(".claude");
    let _ = std::fs::create_dir_all(&config);
    for key in HIDDEN_CREDENTIALS {
        command.env_remove(key);
    }
    command
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("CLAUDE_CONFIG_DIR", &config)
        .env("DISABLE_AUTOUPDATER", "1")
        .env(pty_token::ENV, token)
        .current_dir(home)
        .args([
            "-p",
            "Reply with the word OK and nothing else.",
            "--output-format",
            "json",
            "--no-session-persistence",
            "--tools",
            "",
            "--strict-mcp-config",
            "--mcp-config",
            r#"{"mcpServers":{}}"#,
            "--settings",
            r#"{"disableAllHooks":true}"#,
        ])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut command = tokio::process::Command::from(command);
    command.kill_on_drop(true);
    let child = match command.spawn() {
        Ok(child) => child,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return finish(
                Outcome::NotInstalled,
                "Claude Code is not installed, or Noyce cannot find it. Install it (see the Claude Code steps above), then choose Test again.".into(),
            );
        }
        Err(error) => {
            return finish(
                Outcome::Error,
                format!(
                    "Claude Code could not start ({error}). Check that it runs in a terminal, then try again."
                ),
            );
        }
    };
    let output = match tokio::time::timeout(limit, child.wait_with_output()).await {
        Ok(Ok(output)) => output,
        Ok(Err(error)) => {
            return finish(
                Outcome::Error,
                format!("Claude Code stopped unexpectedly ({error}). Try again."),
            );
        }
        Err(_) => {
            return finish(
                Outcome::Error,
                format!(
                    "Claude Code did not answer within {} seconds. Check your internet connection and try again.",
                    limit.as_secs()
                ),
            );
        }
    };
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let parsed: Option<Value> = stdout
        .lines()
        .rev()
        .find_map(|line| serde_json::from_str(line.trim()).ok());
    let result_text = parsed
        .as_ref()
        .and_then(|v| v.get("result").and_then(Value::as_str))
        .unwrap_or("")
        .to_owned();
    let is_error = parsed
        .as_ref()
        .and_then(|v| v.get("is_error").and_then(Value::as_bool))
        .unwrap_or(true);
    if output.status.success() && !is_error && !result_text.trim().is_empty() {
        return finish(
            Outcome::Works,
            "The token works. Background runs will use it.".into(),
        );
    }
    let all = format!("{result_text}\n{stdout}\n{stderr}");
    if pty_token::is_auth_failure(&all) {
        return finish(Outcome::Rejected, REJECTED.into());
    }
    let detail = [result_text.as_str(), stderr.as_ref(), stdout.as_ref()]
        .iter()
        .flat_map(|text| text.lines())
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("it exited without a message")
        .chars()
        .take(300)
        .collect::<String>();
    finish(
        Outcome::Error,
        format!(
            "Claude Code could not finish the test: {detail}. Check that Claude Code runs in a terminal and that you are online, then try again."
        ),
    )
}

/// Removes the token from text that may echo it.
fn redact(text: &str, token: &str) -> String {
    if token.is_empty() {
        text.to_owned()
    } else {
        text.replace(token, "[token]")
    }
}

// ---- HTTP handlers ----

fn authorize(headers: &HeaderMap, state: &AppState) -> Result<(), ApiError> {
    validate_auth(headers, &state.bearer_token).map_err(|status| {
        error(
            status,
            "Noyce could not verify this request, so nothing was changed. Reload the app and try again.",
        )
    })
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ProfileQuery {
    #[serde(default)]
    pub profile_id: Option<String>,
}

async fn resolve_profile_scope(
    db: &Mutex<Database>,
    requested: Option<&str>,
    distro: Option<&str>,
) -> Result<Scope, ApiError> {
    let pid = match requested.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => {
            let exists = db
                .lock()
                .await
                .get_profile(raw)
                .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, STORE_ERROR))?
                .is_some();
            if !exists {
                return Err(error(
                    StatusCode::NOT_FOUND,
                    format!("Profile '{raw}' was not found."),
                ));
            }
            raw.to_owned()
        }
        None => DEFAULT_PROFILE_ID.to_owned(),
    };
    Scope::for_profile(&pid, distro).ok_or_else(|| {
        error(
            StatusCode::BAD_REQUEST,
            "That is not a WSL distro or profile name Noyce can use. Reload Settings and try again.",
        )
    })
}

pub(crate) async fn get_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Query(query): Query<ProfileQuery>,
) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    let scope = resolve_profile_scope(&state.db, query.profile_id.as_deref(), None).await?;
    get_view_in(&state.db, &os_store(&scope), &scope)
        .await
        .map(Json)
}

pub(crate) async fn save_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Query(query): Query<ProfileQuery>,
    Json(request): Json<SaveRequest>,
) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    let scope = resolve_profile_scope(&state.db, query.profile_id.as_deref(), None).await?;
    save_in(&state.db, &os_store(&scope), &scope, request)
        .await
        .map(Json)
}

pub(crate) async fn delete_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Query(query): Query<ProfileQuery>,
) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    let scope = resolve_profile_scope(&state.db, query.profile_id.as_deref(), None).await?;
    remove_in(&state.db, &os_store(&scope), &scope)
        .await
        .map(Json)
}

pub(crate) async fn test_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Query(query): Query<ProfileQuery>,
    Json(request): Json<TestRequest>,
) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    let scope = resolve_profile_scope(&state.db, query.profile_id.as_deref(), None).await?;
    test_in(
        &state.db,
        &os_store(&scope),
        &scope,
        request,
        claude_command,
    )
    .await
    .map(Json)
}

// ---- WSL distros: each its own token ----

/// Running distros where Claude Code has been used (a home has a `.claude` folder). Never boots
/// a stopped distro.
fn distros_with_claude() -> Vec<String> {
    noyce_platform::wsl::running_distros()
        .into_iter()
        .filter(|distro| {
            noyce_platform::wsl::distro_homes(&noyce_platform::wsl::distro_share(distro))
                .iter()
                .any(|home| home.join(".claude").is_dir())
        })
        .collect()
}

/// Each WSL distro with Claude Code, or with a saved token, with its own token state.
pub(crate) async fn wsl_list_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Query(query): Query<ProfileQuery>,
) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    let host_scope = resolve_profile_scope(&state.db, query.profile_id.as_deref(), None).await?;
    let profile_id = host_scope.profile_id().to_owned();
    let (registered, with_claude) = tokio::task::spawn_blocking(|| {
        (
            noyce_platform::wsl::registered_distros(),
            distros_with_claude(),
        )
    })
    .await
    .unwrap_or_default();
    let mut rows = Vec::new();
    for distro in &registered {
        let Some(scope) = Scope::for_profile(&profile_id, Some(distro)) else {
            continue;
        };
        let prefs = load_prefs_in(&*state.db.lock().await, &scope)?;
        if !prefs.configured && !with_claude.iter().any(|d| d == distro) {
            continue;
        }
        let mut row = get_view_in(&state.db, &os_store(&scope), &scope).await?;
        row["distro"] = Value::from(distro.as_str());
        rows.push(row);
    }
    Ok(Json(json!({ "distros": rows, "profile_id": profile_id })))
}

pub(crate) async fn wsl_get_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    axum::extract::Path(distro): axum::extract::Path<String>,
    Query(query): Query<ProfileQuery>,
) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    let scope =
        resolve_profile_scope(&state.db, query.profile_id.as_deref(), Some(&distro)).await?;
    get_view_in(&state.db, &os_store(&scope), &scope)
        .await
        .map(Json)
}

pub(crate) async fn wsl_save_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    axum::extract::Path(distro): axum::extract::Path<String>,
    Query(query): Query<ProfileQuery>,
    Json(request): Json<SaveRequest>,
) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    let scope =
        resolve_profile_scope(&state.db, query.profile_id.as_deref(), Some(&distro)).await?;
    save_in(&state.db, &os_store(&scope), &scope, request)
        .await
        .map(Json)
}

pub(crate) async fn wsl_delete_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    axum::extract::Path(distro): axum::extract::Path<String>,
    Query(query): Query<ProfileQuery>,
) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    let scope =
        resolve_profile_scope(&state.db, query.profile_id.as_deref(), Some(&distro)).await?;
    remove_in(&state.db, &os_store(&scope), &scope)
        .await
        .map(Json)
}

pub(crate) async fn wsl_test_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    axum::extract::Path(distro): axum::extract::Path<String>,
    Query(query): Query<ProfileQuery>,
    Json(request): Json<TestRequest>,
) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    let scope =
        resolve_profile_scope(&state.db, query.profile_id.as_deref(), Some(&distro)).await?;
    let claude = wsl_claude_path(distro.clone()).await;
    test_in(&state.db, &os_store(&scope), &scope, request, || {
        wsl_claude_command(&distro, &claude)
    })
    .await
    .map(Json)
}

#[cfg(test)]
#[path = "claude_token_tests.rs"]
mod tests;

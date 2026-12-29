//! Opt-in exact limits from provider APIs, using the agent's own local sign-in (ADR 0029).
//!
//! Tokens are read at fetch time, sent only to their provider (or loopback), and never
//! logged, stored or rewritten by Noyce. Only the official `claude` CLI refreshes the Claude
//! sign-in (ADR 0030). Disabled unless the user runs `noyce limits enable`.

use noyce_core::QuotaSnapshot;
use noyce_store::{Database, SourceCheckpoint};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;

/// Providers that can be opted in to API-based limits.
///
/// Each one is polled every minute whether or not its agent is running, so an idle
/// account still shows a fresh reading and an early provider reset.
pub const PROVIDERS: [&str; 3] = ["claude", "codex", "antigravity"];

/// One exact-limits source. Every provider goes through the same poll, the same signed-out
/// message and the same "fallback credential" answer; only these fields differ.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Source {
    /// Opt-in name (`noyce limits enable <id>`).
    pub id: &'static str,
    /// Name shown to people.
    pub name: &'static str,
    /// What to do when the agent's own sign-in is missing or refused.
    pub login: &'static str,
    /// Whether a second credential could read limits when the normal sign-in is gone, and why
    /// not. No provider has one today; see each entry.
    pub fallback: &'static str,
    /// Whether Noyce may ask the agent's own CLI to renew the sign-in before it expires.
    pub cli_refresh: bool,
    /// Where a long-lived credential for unattended runs is saved, when the provider has one.
    /// Each environment (this computer, each WSL distro) keeps its own.
    pub long_lived: Option<&'static str>,
}

/// The sources, in [`PROVIDERS`] order.
pub const SOURCES: [Source; 3] = [
    Source {
        id: "claude",
        name: "Claude",
        login: "Run `claude auth login` in a terminal",
        // Checked live 2026-12-06: the usage endpoint answers 403 `oauth_scope_insufficient`
        // (needs `user:profile`) to a `claude setup-token` token.
        fallback: "The long-lived token in Settings > Agents only starts runs and cannot read limits.",
        cli_refresh: true,
        long_lived: Some("Settings, Agents, Claude Code"),
    },
    Source {
        id: "codex",
        name: "Codex",
        login: "Run `codex login` in a terminal",
        fallback: "Codex has no second sign-in that can read limits.",
        cli_refresh: false,
        long_lived: None,
    },
    Source {
        id: "antigravity",
        name: "Antigravity",
        login: "Open Antigravity and sign in",
        fallback: "Antigravity has no second sign-in that can read limits.",
        cli_refresh: false,
        long_lived: None,
    },
];

/// Long-lived credential status for providers other than Claude Code, shown in Settings > Agents.
#[derive(Debug, Clone, Copy, serde::Serialize)]
pub(crate) struct LongLivedProvider {
    pub id: &'static str,
    pub name: &'static str,
    pub supported: bool,
    pub note: &'static str,
}

/// What each other provider offers for a per-launch long-lived sign-in token.
#[must_use]
pub(crate) fn other_long_lived_providers() -> Vec<LongLivedProvider> {
    vec![
        LongLivedProvider {
            id: "codex",
            name: "Codex",
            supported: false,
            note: "No per-launch long-lived sign-in token. codex login --with-api-key writes a separately billed OpenAI API key to Codex's own auth file, so Noyce uses your normal codex login sign-in.",
        },
        LongLivedProvider {
            id: "antigravity",
            name: "Antigravity",
            supported: false,
            note: "No long-lived sign-in token. Antigravity uses its own sign-in.",
        },
        LongLivedProvider {
            id: "opencode",
            name: "OpenCode",
            supported: false,
            note: "No single long-lived Noyce token. OpenCode uses the provider API keys or sign-in you set up in OpenCode.",
        },
    ]
}

/// The source for an opt-in name or a quota provider alias (`claude-code`, `agy`).
#[must_use]
pub fn source(id: &str) -> Option<&'static Source> {
    let id = match id {
        "claude-code" => "claude",
        "agy" => "antigravity",
        other => other,
    };
    SOURCES.iter().find(|source| source.id == id)
}

/// The one signed-out reason for every provider: what happened, the recovery step, and whether
/// another credential could have stood in.
#[must_use]
pub fn signed_out(id: &str) -> String {
    source(id).map_or_else(
        || "Signed out, so limits cannot refresh.".to_owned(),
        |source| {
            format!(
                "{} is signed out, so limits cannot refresh. {}; limits update within a minute. {}",
                source.name, source.login, source.fallback
            )
        },
    )
}

/// Why a run stopped when its agent's sign-in was refused, with the step that fixes it. The
/// same sentence for every agent; an agent without a source gets a general step.
#[must_use]
pub fn signed_out_run(agent: &str) -> String {
    source(agent).map_or_else(
        || {
            "The agent is signed out on this computer. Sign in to it again, then ask again."
                .to_owned()
        },
        |source| {
            format!(
                "{} is signed out on this computer. {}, then ask again.",
                source.name, source.login
            )
        },
    )
}

/// The one signed-out reason for an unattended run (bot, schedule, automation) that Noyce did
/// not start: what happened, the recovery step, and the lasting fix where there is one.
#[must_use]
pub fn signed_out_to_run(id: &str) -> String {
    signed_out_to_run_in(id, None)
}

/// [`signed_out_to_run`] for a run in a WSL distro, which keeps its own sign-in and its own
/// long-lived credential: the recovery step names the distro.
#[must_use]
pub fn signed_out_to_run_in(id: &str, distro: Option<&str>) -> String {
    let Some(source) = source(id) else {
        return "The agent is signed out, so this run did not start. Sign in to it on this computer, then ask again.".to_owned();
    };
    match (distro, source.long_lived) {
        (Some(distro), Some(setting)) => format!(
            "{} in WSL ({distro}) is signed out, so this run did not start. {} in WSL ({distro}), or save a long-lived token for it in {setting}, then ask again.",
            source.name,
            source.login.trim_end_matches(" in a terminal")
        ),
        (Some(distro), None) => format!(
            "{} in WSL ({distro}) is signed out, so this run did not start. {} in WSL ({distro}), then ask again.",
            source.name,
            source.login.trim_end_matches(" in a terminal")
        ),
        (None, Some(setting)) => format!(
            "{} is signed out, so this run did not start. {}, then ask again. Or save a long-lived token in {setting}, so bots and schedules keep working when the sign-in lapses.",
            source.name, source.login
        ),
        (None, None) => format!(
            "{} is signed out, so this run did not start. {}, then ask again.",
            source.name, source.login
        ),
    }
}

/// When each provider last stored a reading from its exact-limits source.
static LAST_OK: std::sync::Mutex<
    std::collections::BTreeMap<String, chrono::DateTime<chrono::Utc>>,
> = std::sync::Mutex::new(std::collections::BTreeMap::new());

/// Settings rows: the same fields for every provider.
#[must_use]
pub fn view() -> serde_json::Value {
    let last = LAST_OK.lock().map(|last| last.clone()).unwrap_or_default();
    serde_json::Value::Array(
        SOURCES
            .iter()
            .map(|source| {
                serde_json::json!({
                    "id": source.id,
                    "name": source.name,
                    "enabled": enabled(source.id),
                    "last_refreshed": last.get(source.id).map(chrono::DateTime::to_rfc3339),
                    "issue": issue(source.id),
                    "places": places_of(source.id).unwrap_or_default().into_iter().map(|(origin, state, text)| {
                        serde_json::json!({ "place": noyce_core::quota::place_name(&origin), "state": state, "text": text })
                    }).collect::<Vec<_>>(),
                    "fallback": source.fallback,
                })
            })
            .collect(),
    )
}

/// Fetches one provider now and stores the outcome (used right after it is turned on).
pub async fn refresh_now(db: &Arc<Mutex<Database>>, provider: &str) {
    record_poll_outcome(db, provider, check_detailed(provider).await).await;
}
const POLL: Duration = Duration::from_secs(60);

fn consent_path() -> PathBuf {
    noyce_platform::noyce_home().join("vendor-limits.json")
}

fn read_consent(path: &Path) -> Option<serde_json::Value> {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
}

pub(crate) fn enabled_in(path: &Path, provider: &str) -> bool {
    read_consent(path)
        .is_some_and(|value| value.get(provider) == Some(&serde_json::Value::Bool(true)))
}

fn set_flag_in(path: &Path, key: &str, on: bool) -> std::io::Result<()> {
    let mut value = read_consent(path)
        .filter(serde_json::Value::is_object)
        .unwrap_or_else(|| serde_json::json!({}));
    value[key] = serde_json::Value::Bool(on);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, value.to_string())
}

/// Returns whether the user opted in to API-based limits for `provider`.
#[must_use]
pub fn enabled(provider: &str) -> bool {
    enabled_in(&consent_path(), provider)
}

/// Records the user's opt-in choice for `provider`.
///
/// # Errors
/// Returns an I/O error if the consent file cannot be written.
pub fn set_enabled(provider: &str, on: bool) -> std::io::Result<()> {
    set_flag_in(&consent_path(), provider, on)
}

fn refresh_enabled_in(path: &Path, provider: &str) -> bool {
    source(provider).is_some_and(|source| source.cli_refresh)
        && enabled_in(path, provider)
        && read_consent(path)
            .and_then(|value| value.get("claude_refresh").cloned())
            .is_none_or(|flag| flag != serde_json::Value::Bool(false))
}

/// Returns whether Noyce may run the official `claude` CLI to refresh an expiring sign-in.
///
/// On by default once Claude limits are enabled; `noyce limits enable claude --no-refresh` turns it off.
#[must_use]
pub fn refresh_enabled(provider: &str) -> bool {
    refresh_enabled_in(&consent_path(), provider)
}

/// Records whether Noyce may refresh the Claude sign-in through the official CLI.
///
/// # Errors
/// Returns an I/O error if the consent file cannot be written.
pub fn set_refresh_enabled(on: bool) -> std::io::Result<()> {
    set_flag_in(&consent_path(), "claude_refresh", on)
}

/// Refresh when the token expires within this window.
const REFRESH_WINDOW_MS: i64 = 30 * 60 * 1000;
const REFRESH_EVERY: Duration = Duration::from_secs(15 * 60);
/// After a refresh that failed, try again at the next poll instead of waiting the full
/// interval: the usual cause is a laptop whose network is not up yet right after it starts.
const REFRESH_RETRY: Duration = Duration::from_secs(45);
const REFRESH_TIMEOUT: Duration = Duration::from_secs(30);

/// Keeps the Claude sign-in fresh by running the official CLI's `auth status`, which refreshes
/// `.credentials.json` itself without sending a model request (ADR 0030).
#[derive(Default)]
struct Refresher {
    last_attempt: Option<std::time::Instant>,
    last_failed: bool,
}

impl Refresher {
    /// Runs the CLI when the token is expired or expires within 30 minutes, at most once per
    /// 15 minutes. Returns whether the CLI ran and exited successfully. Any failure is only
    /// logged without output contents, so the stale-reading issue stays visible.
    async fn refresh_if_due(
        &mut self,
        dir: &Path,
        now_ms: i64,
        now: std::time::Instant,
        command: impl FnOnce() -> std::process::Command + Send + 'static,
        timeout: Duration,
    ) -> bool {
        let Some(expires_ms) = claude_oauth_in(dir).ok().map(|oauth| {
            oauth
                .get("expiresAt")
                .and_then(serde_json::Value::as_i64)
                .unwrap_or(0)
        }) else {
            return false;
        };
        if expires_ms - now_ms > REFRESH_WINDOW_MS {
            return false;
        }
        let wait = if self.last_failed {
            REFRESH_RETRY
        } else {
            REFRESH_EVERY
        };
        if self
            .last_attempt
            .is_some_and(|last| now.saturating_duration_since(last) < wait)
        {
            return false;
        }
        self.last_attempt = Some(now);
        // Building a WSL command may scan the distro (`wsl.exe`), so it is built off the workers.
        let refreshed =
            match tokio::task::spawn_blocking(move || run_hidden(command(), timeout)).await {
                Ok(Ok(())) => true,
                Ok(Err(reason)) => {
                    tracing::warn!("Claude sign-in refresh failed: {reason}");
                    false
                }
                Err(_) => false,
            };
        self.last_failed = !refreshed;
        refreshed
    }
}

/// Runs `command` with no input and discarded output, killing it at `timeout`.
fn run_hidden(mut command: std::process::Command, timeout: Duration) -> Result<(), &'static str> {
    use std::process::Stdio;
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "the CLI could not be started")?;
    let deadline = std::time::Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(_)) => return Err("the CLI exited with an error"),
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("the CLI timed out");
            }
            Err(_) => return Err("the CLI could not be monitored"),
        }
    }
}

pub(crate) fn claude_config_dir() -> PathBuf {
    noyce_core::env::user_dir("CLAUDE_CONFIG_DIR")
        .unwrap_or_else(|| noyce_platform::user_home_dir().join(".claude"))
}

/// Each place's `(origin, state, text)` from a provider's last poll. A place nobody used lately
/// is neutral, so a lapsed sign-in there never marks a provider that reads fine elsewhere.
type Place = (String, noyce_core::quota::PlaceState, String);
static PLACES: std::sync::Mutex<std::collections::BTreeMap<String, Vec<Place>>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

/// How long after its agent last wrote there a place still counts as in use.
const IN_USE: Duration = Duration::from_secs(24 * 60 * 60);

/// Whether the agent ran at a place lately: one of `paths` (its sign-in, history or
/// conversations) changed within [`IN_USE`].
pub(crate) fn used_lately(paths: &[PathBuf]) -> bool {
    paths.iter().any(|path| {
        std::fs::metadata(path)
            .and_then(|meta| meta.modified())
            .is_ok_and(|at| at.elapsed().is_ok_and(|age| age < IN_USE))
    })
}

fn claude_activity(dir: &Path) -> Vec<PathBuf> {
    vec![dir.join(".credentials.json"), dir.join("history.jsonl")]
}

/// Records `provider`'s places from one poll: `(origin, why it gave no reading, in use)`.
pub(crate) fn note_places(provider: &str, places: Vec<(String, Option<String>, bool)>) {
    let places = places
        .into_iter()
        .map(|(origin, failure, in_use)| {
            let state = noyce_core::quota::place_state(failure.as_deref(), in_use);
            let text = match (state, failure) {
                (noyce_core::quota::PlaceState::Idle, Some(reason))
                    if classify_auth_error(&reason).is_some() =>
                {
                    format!("Not signed in {}", place_phrase(&origin))
                }
                (noyce_core::quota::PlaceState::Idle, _) => {
                    format!("Not used lately {}", place_phrase(&origin))
                }
                (_, failure) => failure.unwrap_or_default(),
            };
            (origin, state, text)
        })
        .collect();
    if let Ok(mut map) = PLACES.lock() {
        map.insert(issue_key(provider).to_owned(), places);
    }
}

fn place_phrase(origin: &str) -> String {
    let on = if origin.is_empty() { "on" } else { "in" };
    format!("{on} {}", noyce_core::quota::place_name(origin))
}

fn places_of(provider: &str) -> Option<Vec<Place>> {
    PLACES.lock().ok()?.get(issue_key(provider)).cloned()
}

/// Whether a failure at `origin` is the person's to fix: not when nothing there used the agent.
fn place_matters(provider: &str, origin: &str) -> bool {
    places_of(provider).is_none_or(|places| {
        !places
            .iter()
            .any(|(o, state, _)| o == origin && *state == noyce_core::quota::PlaceState::Idle)
    })
}

/// The provider issue from its places, or `fallback` when this poll recorded none.
fn issue_from_places(provider: &str, fallback: Option<String>) -> Option<String> {
    match places_of(provider) {
        Some(places) => noyce_core::quota::places_issue(
            source(provider).map_or(provider, |source| source.name),
            &places,
        ),
        None => fallback,
    }
}

/// Why each provider's last poll produced no reading; cleared by the next good one.
static ISSUES: std::sync::Mutex<std::collections::BTreeMap<String, String>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

/// Per-`(provider, origin)` non-transient auth or subscription expiration state.
static ORIGIN_AUTH_ISSUES: std::sync::Mutex<
    std::collections::BTreeMap<(String, String), (noyce_core::quota::ProviderAuthState, String)>,
> = std::sync::Mutex::new(std::collections::BTreeMap::new());

/// `(pool, model)` pairs from the latest Antigravity pooled-summary reply, held until the poll's
/// rows are stored so exhausted-error cross-checks can map a model to its pool.
static POOL_MEMBERS: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());

/// Quota rows name Claude `claude-code`; the opt-in name is `claude`.
fn issue_key(provider: &str) -> &str {
    source(provider).map_or(provider, |source| source.id)
}

pub(crate) fn record_issue(provider: &str, reason: Option<String>) {
    if let Ok(mut issues) = ISSUES.lock() {
        match reason {
            Some(reason) => issues.insert(issue_key(provider).to_owned(), reason),
            None => issues.remove(issue_key(provider)),
        };
    }
}

/// Classifies a quota failure string as a permanent/actionable auth or subscription expiry
/// (`Expired` / `AuthRequired`), returning `None` for transient network or daemon-not-running errors.
#[must_use]
pub(crate) fn classify_auth_error(reason: &str) -> Option<noyce_core::quota::ProviderAuthState> {
    let lower = reason.to_ascii_lowercase();
    if [
        "expired",
        "subscription",
        "billing",
        "plan inactive",
        "account inactive",
        "deactivated",
        "revoked",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
    {
        return Some(noyce_core::quota::ProviderAuthState::Expired);
    }
    if ["is signed out", "not logged in", "unauthorized", "401"]
        .iter()
        .any(|needle| lower.contains(needle))
    {
        return Some(noyce_core::quota::ProviderAuthState::AuthRequired);
    }
    None
}

/// Records an auth or subscription issue for `(provider, origin)`.
pub(crate) fn record_auth_issue(
    provider: &str,
    origin: &str,
    state: noyce_core::quota::ProviderAuthState,
    reason: String,
) {
    if let Ok(mut map) = ORIGIN_AUTH_ISSUES.lock() {
        map.insert(
            (issue_key(provider).to_owned(), origin.to_owned()),
            (state, reason),
        );
    }
}

/// Clears any recorded auth issue for `(provider, origin)`.
pub(crate) fn clear_auth_issue(provider: &str, origin: &str) {
    if let Ok(mut map) = ORIGIN_AUTH_ISSUES.lock() {
        map.remove(&(issue_key(provider).to_owned(), origin.to_owned()));
    }
}

/// Returns the recorded auth issue state for `(provider, origin)`, if any.
#[must_use]
pub(crate) fn auth_state(
    provider: &str,
    origin: &str,
) -> Option<noyce_core::quota::ProviderAuthState> {
    ORIGIN_AUTH_ISSUES
        .lock()
        .ok()?
        .get(&(issue_key(provider).to_owned(), origin.to_owned()))
        .map(|(state, _)| *state)
}

/// Returns the recorded auth issue reason for `(provider, origin)`, if any.
#[must_use]
pub(crate) fn origin_issue(provider: &str, origin: &str) -> Option<String> {
    ORIGIN_AUTH_ISSUES
        .lock()
        .ok()?
        .get(&(issue_key(provider).to_owned(), origin.to_owned()))
        .map(|(_, reason)| reason.clone())
}

/// Returns the first recorded auth issue for `provider` across any origin.
#[must_use]
pub(crate) fn any_auth_issue(
    provider: &str,
) -> Option<(noyce_core::quota::ProviderAuthState, String)> {
    let key = issue_key(provider);
    ORIGIN_AUTH_ISSUES
        .lock()
        .ok()?
        .iter()
        .find(|((p, _), _)| p == key)
        .map(|(_, entry)| entry.clone())
}

/// Clears cached poll issues, auth states, and refresh timestamps for `provider` (and `origin`).
pub(crate) fn clear_provider_state(provider: &str, origin: Option<&str>) {
    let key = issue_key(provider);
    if let Ok(mut map) = ORIGIN_AUTH_ISSUES.lock() {
        match origin {
            Some(orig) => {
                map.remove(&(key.to_owned(), orig.to_owned()));
            }
            None => map.retain(|(p, _), _| p != key),
        }
    }
    if (origin.is_none() || origin == Some(""))
        && let Ok(mut issues) = ISSUES.lock()
    {
        issues.remove(key);
    }
    if origin.is_none()
        && let Ok(mut last) = LAST_OK.lock()
    {
        last.remove(key);
    }
    if origin.is_none()
        && let Ok(mut places) = PLACES.lock()
    {
        places.remove(key);
    }
}

/// Returns why the opt-in source for quota provider `provider` is not producing fresh readings.
///
/// The text is a fixed user-facing reason, never a credential or response body.
#[must_use]
pub fn issue(provider: &str) -> Option<String> {
    ISSUES.lock().ok()?.get(issue_key(provider)).cloned()
}

struct PollOutcome {
    snapshots: Vec<QuotaSnapshot>,
    origin_failures: Vec<(String, noyce_core::quota::ProviderAuthState, String)>,
}

struct PollFailure {
    message: String,
    origin_failures: Vec<(String, noyce_core::quota::ProviderAuthState, String)>,
}

/// Stores a poll's rows, or remembers why there are none so the API can say the reading is stale.
/// Stores a checked limits outcome through the daemon's normal persistence path.
pub async fn record_outcome(
    db: &Arc<Mutex<Database>>,
    provider: &str,
    outcome: Result<Vec<QuotaSnapshot>, String>,
) {
    let detailed = match outcome {
        Ok(snapshots) => Ok(PollOutcome {
            snapshots,
            origin_failures: Vec::new(),
        }),
        Err(message) => Err(PollFailure {
            message,
            origin_failures: Vec::new(),
        }),
    };
    record_poll_outcome(db, provider, detailed).await;
}

async fn record_poll_outcome(
    db: &Arc<Mutex<Database>>,
    provider: &str,
    outcome: Result<PollOutcome, PollFailure>,
) {
    let PollOutcome {
        snapshots: quota,
        origin_failures,
    } = match outcome {
        Ok(ok) => ok,
        Err(PollFailure {
            message: reason,
            origin_failures,
        }) => {
            let issue = issue_from_places(provider, Some(reason.clone()));
            if issue.is_some() {
                tracing::warn!("{provider} limits unavailable: {reason}");
            } else {
                tracing::debug!("{provider} limits unavailable: {reason}");
            }
            record_issue(provider, issue);
            let mut cleared_any = false;
            // A dead sign-in's old readings go either way; only a place in use gets the warning.
            if let Some(state) = classify_auth_error(&reason) {
                if place_matters(provider, "") {
                    record_auth_issue(provider, "", state, reason);
                }
                let _ = db.lock().await.clear_quota_snapshots(provider, Some(""));
                cleared_any = true;
            }
            for (origin, state, msg) in origin_failures {
                if place_matters(provider, &origin) {
                    record_auth_issue(provider, &origin, state, msg);
                }
                let _ = db
                    .lock()
                    .await
                    .clear_quota_snapshots(provider, Some(&origin));
                cleared_any = true;
            }
            if cleared_any {
                crate::changes::notify(&["limits"], Vec::new());
            }
            return;
        }
    };
    let now = chrono::Utc::now();
    let checkpoint = SourceCheckpoint {
        file_path: format!("vendor:{provider}"),
        last_read_offset: 0,
        file_size: 0,
        fingerprint: now.to_rfc3339(),
        last_ingested_at: now,
    };
    let stored = db
        .lock()
        .await
        .commit_batch(&[], &[], &[], &[], &quota, &checkpoint);
    if provider == "antigravity" {
        let members = POOL_MEMBERS
            .lock()
            .map(|mut members| std::mem::take(&mut *members))
            .unwrap_or_default();
        if let Err(error) = db
            .lock()
            .await
            .replace_quota_pool_members(provider, &members)
        {
            tracing::warn!("{provider} pool membership could not be stored: {error}");
        }
    }
    for (origin, state, msg) in origin_failures {
        if place_matters(provider, &origin) {
            record_auth_issue(provider, &origin, state, msg);
        }
        let _ = db
            .lock()
            .await
            .clear_quota_snapshots(provider, Some(&origin));
    }
    if stored.is_err() {
        tracing::warn!("{provider} limits could not be stored");
        record_issue(provider, Some("Limits could not be stored".to_owned()));
    } else {
        for snap in &quota {
            clear_auth_issue(provider, &snap.origin);
        }
        if let Ok(mut last) = LAST_OK.lock() {
            last.insert(issue_key(provider).to_owned(), now);
        }
        record_issue(provider, issue_from_places(provider, None));
        crate::changes::notify(&["limits"], Vec::new());
    }
}

fn claude_access_token() -> Result<String, String> {
    claude_access_token_in(&claude_config_dir(), chrono::Utc::now().timestamp_millis())
}

/// The usable access token in Claude Code's `claudeAiOauth`, or why there is none.
pub(crate) fn claude_token_of(oauth: &serde_json::Value, now_ms: i64) -> Result<String, String> {
    let expires_ms = oauth
        .get("expiresAt")
        .and_then(serde_json::Value::as_i64)
        .unwrap_or(0);
    // Noyce never refreshes the token itself: Claude Code rotates refresh tokens. The daemon
    // asks the official CLI to do it (`Refresher`); the Claude desktop app does not rewrite this file.
    if expires_ms <= now_ms {
        // Noyce retries with the official CLI, which fixes a token that merely lapsed
        // while the computer was off. A real sign-out needs the person, so say both.
        return Err(if refresh_enabled("claude") {
            "Claude limits credential expired; retrying through the official CLI. If Claude still works, restart its session before signing in again".to_owned()
        } else {
            "Claude limits credential expired; check `claude auth status` in a terminal".to_owned()
        });
    }
    oauth
        .get("accessToken")
        .and_then(serde_json::Value::as_str)
        .filter(|token| !token.trim().is_empty())
        .map(str::to_owned)
        // Claude Code blanks the token when it signs out; sending an empty bearer would only
        // come back as a vague HTTP error.
        .ok_or_else(|| signed_out("claude"))
}

/// This computer's own Claude token, to tell a copy of its sign-in on another machine.
pub(crate) fn claude_token_here() -> Option<String> {
    let oauth = claude_oauth_in(&claude_config_dir()).ok()?;
    let token = oauth.get("accessToken")?.as_str()?;
    (!token.is_empty()).then(|| token.to_owned())
}

fn claude_oauth_in(dir: &Path) -> Result<serde_json::Value, String> {
    let file = noyce_platform::read_from_offset(&dir.join(".credentials.json"), 0)
        .map_err(|_| signed_out("claude"))?
        .bytes;
    serde_json::from_slice::<serde_json::Value>(&file)
        .ok()
        .and_then(|value| value.get("claudeAiOauth").cloned())
        .ok_or_else(|| {
            "Claude sign-in has no OAuth login (API-key logins have no plan limits)".to_owned()
        })
}

fn claude_access_token_in(dir: &Path, now_ms: i64) -> Result<String, String> {
    claude_token_of(&claude_oauth_in(dir)?, now_ms)
}

/// Host reading plus one per signed-in account in each running WSL distro. A distro is its own
/// account (origin `wsl:<distro>`); before this, only its status line ever reported it, so an
/// idle WSL account stayed "waiting for a new reading" after every reset.
async fn fetch_claude_detailed(client: &reqwest::Client) -> Result<PollOutcome, PollFailure> {
    let host = fetch_claude_with(client, claude_access_token()).await;
    let now_ms = chrono::Utc::now().timestamp_millis();
    let mut wsl = Vec::new();
    let mut origin_failures = Vec::new();
    // reg.exe, wsl.exe and WSL file reads: off the async workers, which answer /health.
    let (host_used, dirs) = tokio::task::spawn_blocking(move || {
        let host_used = used_lately(&claude_activity(&claude_config_dir()));
        let dirs = wsl_claude_dirs()
            .into_iter()
            .map(|(origin, dir)| {
                let used = used_lately(&claude_activity(&dir));
                (origin, used, claude_access_token_in(&dir, now_ms))
            })
            .collect::<Vec<_>>();
        (host_used, dirs)
    })
    .await
    .unwrap_or_default();
    let mut places = vec![(String::new(), host.as_ref().err().cloned(), host_used)];
    for (origin, used, token) in dirs {
        let result = fetch_claude_with(client, token).await;
        places.push((origin.clone(), result.as_ref().err().cloned(), used));
        match result {
            Ok(rows) => wsl.extend(rows.into_iter().map(|mut q| {
                q.origin.clone_from(&origin);
                q
            })),
            Err(error) => {
                if let Some(state) = classify_auth_error(&error) {
                    origin_failures.push((origin.clone(), state, error.clone()));
                }
                tracing::debug!("{origin} Claude limits skipped: {error}");
            }
        }
    }
    note_places("claude", places);
    match host {
        Ok(mut rows) => {
            rows.extend(wsl);
            Ok(PollOutcome {
                snapshots: rows,
                origin_failures,
            })
        }
        Err(error) if !wsl.is_empty() => {
            // WSL readings still count; the host's problem is its own place's state.
            tracing::debug!("claude limits on this computer unavailable: {error}");
            if let Some(state) = classify_auth_error(&error) {
                origin_failures.push((String::new(), state, error.clone()));
            }
            Ok(PollOutcome {
                snapshots: wsl,
                origin_failures,
            })
        }
        Err(error) => Err(PollFailure {
            message: error,
            origin_failures,
        }),
    }
}

fn wsl_claude_dirs() -> Vec<(String, PathBuf)> {
    let mut dirs = Vec::new();
    for distro in noyce_platform::wsl::running_distros() {
        let origin = format!("wsl:{distro}");
        if !noyce_core::wsl::valid_origin(&origin) {
            continue;
        }
        let share = noyce_platform::wsl::distro_share(&distro);
        // One account per distro: the first home with a sign-in wins.
        if let Some(dir) = signed_in_claude_dir(noyce_platform::wsl::distro_homes(&share)) {
            dirs.push((origin, dir));
        }
    }
    dirs
}

fn signed_in_claude_dir(homes: Vec<PathBuf>) -> Option<PathBuf> {
    homes
        .into_iter()
        .map(|home| home.join(".claude"))
        .find(|dir| dir.join(".credentials.json").is_file())
}

pub(crate) async fn fetch_claude_with(
    client: &reqwest::Client,
    token: Result<String, String>,
) -> Result<Vec<QuotaSnapshot>, String> {
    let token = token?;
    let response = client
        .get("https://api.anthropic.com/api/oauth/usage".to_owned())
        .bearer_auth(token)
        .header("anthropic-beta", "oauth-2025-04-20")
        .header("Accept", "application/json")
        .header("User-Agent", concat!("noyce/", env!("CARGO_PKG_VERSION")))
        .send()
        .await
        .map_err(|error| format!("Claude limits request failed: {error}"))?;
    let status = response.status();
    if status == reqwest::StatusCode::UNAUTHORIZED {
        return Err(signed_out("claude"));
    }
    if status == reqwest::StatusCode::PAYMENT_REQUIRED || status == reqwest::StatusCode::FORBIDDEN {
        let body_text = response.text().await.unwrap_or_default();
        let lower = body_text
            .chars()
            .take(4096)
            .collect::<String>()
            .to_ascii_lowercase();
        if [
            "expired",
            "subscription",
            "billing",
            "inactive",
            "revoked",
            "oauth",
        ]
        .iter()
        .any(|needle| lower.contains(needle))
        {
            return Err(
                "Claude subscription or sign-in expired. Check your Claude plan or run `claude auth login` in a terminal."
                    .to_owned(),
            );
        }
        return Err(format!(
            "Claude limits request returned HTTP {}",
            status.as_u16()
        ));
    }
    if !status.is_success() {
        return Err(format!(
            "Claude limits request returned HTTP {}",
            status.as_u16()
        ));
    }
    let body = response
        .json::<serde_json::Value>()
        .await
        .map_err(|_| "Claude limits response was not JSON".to_owned())?;
    Ok(noyce_adapters::claude::parse_oauth_usage(
        &body,
        chrono::Utc::now(),
    ))
}

pub(crate) fn codex_home() -> PathBuf {
    noyce_core::env::user_dir("CODEX_HOME")
        .unwrap_or_else(|| noyce_platform::user_home_dir().join(".codex"))
}

/// `(access token, account id)` from Codex's own ChatGPT sign-in. Noyce never refreshes it:
/// Codex rotates its refresh token itself the next time it runs.
fn codex_credentials_in(dir: &Path) -> Result<(String, String), String> {
    let bytes = noyce_platform::read_from_offset(&dir.join("auth.json"), 0)
        .map_err(|_| signed_out("codex"))?
        .bytes;
    let auth =
        serde_json::from_slice::<serde_json::Value>(&bytes).map_err(|_| signed_out("codex"))?;
    codex_credentials_of(&auth)
}

/// `(access token, account id)` in the contents of Codex's `auth.json`.
pub(crate) fn codex_credentials_of(auth: &serde_json::Value) -> Result<(String, String), String> {
    let tokens = auth.get("tokens").filter(|tokens| tokens.is_object());
    if tokens.is_none()
        && auth
            .get("OPENAI_API_KEY")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|key| !key.is_empty())
    {
        return Err("Codex uses an API key, which has no plan limits".to_owned());
    }
    let field = |name: &str| {
        tokens
            .and_then(|tokens| tokens.get(name))
            .and_then(serde_json::Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .map(str::to_owned)
    };
    match (field("access_token"), field("account_id")) {
        (Some(token), Some(account)) => Ok((token, account)),
        _ => Err(signed_out("codex")),
    }
}

/// Reads Codex's 5-hour and weekly windows from its usage endpoint (a GET, never a model request).
async fn fetch_codex(client: &reqwest::Client) -> Result<Vec<QuotaSnapshot>, String> {
    fetch_codex_with(client, codex_credentials_in(&codex_home())?).await
}

pub(crate) async fn fetch_codex_with(
    client: &reqwest::Client,
    (token, account): (String, String),
) -> Result<Vec<QuotaSnapshot>, String> {
    let response = client
        .get("https://chatgpt.com/backend-api/wham/usage")
        .bearer_auth(token)
        .header("ChatGPT-Account-Id", account)
        .header("Accept", "application/json")
        .header("User-Agent", concat!("noyce/", env!("CARGO_PKG_VERSION")))
        .send()
        .await
        .map_err(|error| format!("Codex limits request failed: {error}"))?;
    let status = response.status();
    if status == reqwest::StatusCode::UNAUTHORIZED {
        return Err(signed_out("codex"));
    }
    if status == reqwest::StatusCode::PAYMENT_REQUIRED || status == reqwest::StatusCode::FORBIDDEN {
        let body_text = response.text().await.unwrap_or_default();
        let lower = body_text
            .chars()
            .take(4096)
            .collect::<String>()
            .to_ascii_lowercase();
        if [
            "expired",
            "subscription",
            "billing",
            "inactive",
            "deactivated",
            "revoked",
        ]
        .iter()
        .any(|needle| lower.contains(needle))
        {
            return Err(
                "Codex subscription or sign-in expired. Check your ChatGPT plan or run `codex login` in a terminal."
                    .to_owned(),
            );
        }
        return Err(format!(
            "Codex limits request returned HTTP {}",
            status.as_u16()
        ));
    }
    if !status.is_success() {
        return Err(format!(
            "Codex limits request returned HTTP {}",
            status.as_u16()
        ));
    }
    let body = response
        .json::<serde_json::Value>()
        .await
        .map_err(|_| "Codex limits response was not JSON".to_owned())?;
    let rows = noyce_adapters::codex::parse_wham_usage(&body, chrono::Utc::now());
    if rows.is_empty() {
        return Err("Codex limits response had no usage windows".to_owned());
    }
    Ok(rows)
}

pub(crate) fn gemini_home() -> PathBuf {
    noyce_core::env::user_dir("GEMINI_HOME")
        .unwrap_or_else(|| noyce_platform::user_home_dir().join(".gemini"))
}

/// Asks a running Antigravity language server (loopback only) for per-model quota.
async fn fetch_antigravity() -> Result<Vec<QuotaSnapshot>, String> {
    let gemini = gemini_home();
    let mut hubs: Vec<_> = ["antigravity", "antigravity-cli"]
        .into_iter()
        .flat_map(|name| {
            std::fs::read_dir(gemini.join(name).join("daemon"))
                .into_iter()
                .flatten()
        })
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("hub_"))
        .filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, entry.path())))
        .collect();
    hubs.sort_by_key(|hub| std::cmp::Reverse(hub.0));
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(4))
        .build()
        .map_err(|error| error.to_string())?;
    for (_, path) in hubs.into_iter().take(3) {
        let Some(hub) = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        else {
            continue;
        };
        let (Some(port), Some(csrf)) = (
            hub.get("httpPort").and_then(serde_json::Value::as_u64),
            hub.get("csrfToken").and_then(serde_json::Value::as_str),
        ) else {
            continue;
        };
        let call = async |method: &str| {
            client
                .post(format!(
                    "http://127.0.0.1:{port}{}{method}",
                    "/exa.language_server_pb.LanguageServerService/"
                ))
                .header("Connect-Protocol-Version", "1")
                .header("X-Codeium-Csrf-Token", csrf)
                .json(&serde_json::json!({
                    "metadata": {"ideName": "antigravity", "extensionName": "antigravity", "locale": "en"}
                }))
                .send()
                .await?
                .json::<serde_json::Value>()
                .await
        };
        // Prefer the pooled summary (5-hour and weekly per group); older servers only report per model.
        for method in ["RetrieveUserQuotaSummary", "GetUserStatus"] {
            let Ok(body) = call(method).await else {
                continue;
            };
            let now = chrono::Utc::now();
            let quota = if method == "GetUserStatus" {
                noyce_adapters::antigravity::parse_user_status(&body, now)
            } else {
                noyce_adapters::antigravity::parse_quota_summary(&body, now)
            };
            if !quota.is_empty() {
                if method != "GetUserStatus"
                    && let Ok(mut members) = POOL_MEMBERS.lock()
                {
                    *members = noyce_adapters::antigravity::parse_quota_pool_members(&body);
                }
                // The app keeps its own sign-in, which can differ from the CLI's.
                let status = if method == "GetUserStatus" {
                    Some(body)
                } else {
                    call("GetUserStatus").await.ok()
                };
                crate::agy_usage::note_app_reading(Some(status.and_then(|status| {
                    Some(status.pointer("/userStatus/email")?.as_str()?.to_owned())
                })));
                return Ok(quota);
            }
        }
    }
    crate::agy_usage::note_app_reading(None);
    Err("No running Antigravity agent; limits appear while one is running".into())
}

pub(crate) fn https_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .https_only(true)
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|error| error.to_string())
}

async fn check_detailed(provider: &str) -> Result<PollOutcome, PollFailure> {
    let client = https_client().map_err(|message| PollFailure {
        message,
        origin_failures: Vec::new(),
    })?;
    match provider {
        "claude" => fetch_claude_detailed(&client).await,
        "codex" => {
            let rows = fetch_codex(&client).await;
            let used = used_lately(&[
                codex_home().join("history.jsonl"),
                codex_home().join("auth.json"),
            ]);
            note_places(
                "codex",
                vec![(String::new(), rows.as_ref().err().cloned(), used)],
            );
            rows
        }
        .map(|snapshots| PollOutcome {
            snapshots,
            origin_failures: Vec::new(),
        })
        .map_err(|message| PollFailure {
            message,
            origin_failures: Vec::new(),
        }),
        "antigravity" => {
            {
                let host = crate::agy_usage::fallback(fetch_antigravity().await).await;
                let distros = crate::agy_usage::wsl().await;
                let mut places = vec![(
                    String::new(),
                    host.as_ref().err().cloned(),
                    used_lately(&crate::agy_usage::activity(&gemini_home())),
                )];
                places.extend(distros.iter().map(|(origin, used, rows)| {
                    (origin.clone(), rows.as_ref().err().cloned(), *used)
                }));
                note_places("antigravity", places);
                crate::agy_usage::merge_origins(
                    host,
                    distros
                        .into_iter()
                        .map(|(origin, _, rows)| (origin, rows))
                        .collect(),
                )
            }
            .map(|snapshots| PollOutcome {
                snapshots,
                origin_failures: Vec::new(),
            })
            .map_err(|message| PollFailure {
                message,
                origin_failures: Vec::new(),
            })
        }
        _ => Err(PollFailure {
            message: format!("unsupported provider {provider}"),
            origin_failures: Vec::new(),
        }),
    }
}

/// Fetches `provider`'s limits once, returning the rows or why they are unavailable.
///
/// # Errors
/// Returns a user-facing reason (signed out, expired, HTTP status, not running).
pub async fn check(provider: &str) -> Result<Vec<QuotaSnapshot>, String> {
    check_detailed(provider)
        .await
        .map(|outcome| outcome.snapshots)
        .map_err(|failure| failure.message)
}

/// Polls opted-in providers every minute and stores their quota rows. Each pass first
/// keeps the Claude sign-in fresh when Noyce depends on it (see [`keepalive_due`]).
pub fn spawn(db: Arc<Mutex<Database>>) -> tokio::task::JoinHandle<()> {
    // Its own task, so a slow machine never delays this computer's readings.
    tokio::spawn(crate::ssh_limits::run(db.clone()));
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(POLL);
        let mut refreshers: std::collections::BTreeMap<String, Refresher> =
            std::collections::BTreeMap::new();
        loop {
            ticker.tick().await;
            let unattended = crate::agent_ready::uses_claude_unattended(&*db.lock().await);
            // A refreshed token is picked up by the poll that follows in this same pass.
            if keepalive_due(refresh_enabled("claude"), unattended) {
                keep_claude_signed_in(&mut refreshers).await;
            }
            for provider in PROVIDERS {
                if !enabled(provider) {
                    clear_provider_state(provider, None);
                    continue;
                }
                record_poll_outcome(&db, provider, check_detailed(provider).await).await;
            }
        }
    })
}

/// Whether Noyce renews the Claude sign-in this pass: when exact limits for Claude are on with
/// renewal allowed, or when a bot, scheduled task or automation runs Claude unattended. The
/// renewal itself only runs when a signed-in Claude is found and its sign-in is close to expiry.
#[must_use]
pub(crate) fn keepalive_due(limits_refresh: bool, unattended_claude: bool) -> bool {
    limits_refresh || unattended_claude
}

/// `(origin, ~/.claude)` for this computer's Claude and each running WSL distro's.
fn claude_targets() -> Vec<(String, PathBuf)> {
    let mut targets = vec![(String::new(), claude_config_dir())];
    targets.extend(wsl_claude_dirs());
    targets
}

/// `claude auth status` for `origin` (empty for this computer, `wsl:<distro>` for a distro),
/// with no long-lived token in its environment so the CLI renews the stored sign-in.
fn auth_status_command(origin: &str) -> std::process::Command {
    let mut command = match origin.strip_prefix("wsl:") {
        Some(distro) => {
            // The distro's Claude by the path the shared scan found (`~/.local/bin`, nvm, ...).
            let inner = noyce_pty::LaunchCommand {
                executable: "claude".into(),
                arguments: vec!["auth".into(), "status".into()],
            };
            let mut command = std::process::Command::new("wsl.exe");
            match noyce_pty::wsl::wrap_with_env(distro, "/", &inner, &[]) {
                Ok(wrapped) => command.args(wrapped.arguments),
                // An unusable distro name: wsl.exe refuses it, so the check reads as unknown.
                Err(_) => command.args(["-d", distro, "--exec", "claude", "auth", "status"]),
            };
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt as _;
                command.creation_flags(0x0800_0000);
            }
            command
        }
        None => {
            let mut command = noyce_platform::executables::background_agent_command("claude");
            command.args(["auth", "status"]);
            command
        }
    };
    command.env_remove(noyce_pty::claude_token::ENV);
    command
}

/// Renews each signed-in Claude (this computer and running WSL distros) that is close to
/// expiry, through the official CLI only. Never sends a model request.
async fn keep_claude_signed_in(refreshers: &mut std::collections::BTreeMap<String, Refresher>) {
    // A place nobody used lately is left alone: its lapsed sign-in is not retried every minute.
    let targets = tokio::task::spawn_blocking(|| {
        claude_targets()
            .into_iter()
            .filter(|(_, dir)| used_lately(&claude_activity(dir)))
            .collect::<Vec<_>>()
    })
    .await
    .unwrap_or_default();
    for (origin, dir) in targets {
        let command_origin = origin.clone();
        refreshers
            .entry(origin)
            .or_default()
            .refresh_if_due(
                &dir,
                chrono::Utc::now().timestamp_millis(),
                std::time::Instant::now(),
                move || auth_status_command(&command_origin),
                REFRESH_TIMEOUT,
            )
            .await;
    }
}

/// Refreshes any opted-in provider whose latest stored quota is missing or older than `max_age`.
pub(crate) async fn refresh_if_stale(
    db: &Arc<Mutex<Database>>,
    quotas: &[QuotaSnapshot],
    max_age: chrono::Duration,
) -> bool {
    let now = chrono::Utc::now();
    let mut refreshed = false;
    for provider in PROVIDERS {
        if !enabled(provider) {
            continue;
        }
        let fresh = quotas.iter().any(|q| {
            crate::automation::provider(&q.provider) == crate::automation::provider(provider)
                && now - q.observed_at <= max_age
        });
        if !fresh {
            record_poll_outcome(db, provider, check_detailed(provider).await).await;
            refreshed = true;
        }
    }
    refreshed
}

#[cfg(test)]
mod place_tests {
    use super::*;

    #[test]
    fn a_lapsed_sign_in_nobody_uses_does_not_mark_a_working_provider() {
        note_places(
            "unit-places",
            vec![
                (
                    String::new(),
                    Some("Claude limits credential expired".into()),
                    false,
                ),
                ("wsl:Ubuntu".into(), None, true),
            ],
        );
        assert_eq!(issue_from_places("unit-places", Some("old".into())), None);
        assert!(!place_matters("unit-places", ""));
        assert!(place_matters("unit-places", "wsl:Ubuntu"));
        let places = places_of("unit-places").expect("places");
        assert_eq!(places[0].2, "Not signed in on this computer");
        note_places(
            "unit-places",
            vec![("wsl:Ubuntu".into(), Some("HTTP 500".into()), true)],
        );
        assert_eq!(
            issue_from_places("unit-places", None).as_deref(),
            Some("unit-places in WSL Ubuntu: HTTP 500")
        );
        assert_eq!(
            issue_from_places("unit-unrecorded", Some("x".into())).as_deref(),
            Some("x")
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use noyce_core::{QuotaWindow, TrustLevel};

    fn reading(provider: &str) -> QuotaSnapshot {
        QuotaSnapshot {
            provider: provider.to_owned(),
            limit_id: "unit".to_owned(),
            window: QuotaWindow::Weekly,
            used_pct: 2.0,
            resets_at: None,
            plan: None,
            basis: TrustLevel::Exact,
            observed_at: chrono::Utc::now(),
            origin: String::new(),
        }
    }

    #[tokio::test]
    async fn a_failed_poll_is_reported_until_the_next_good_reading() {
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("database")));
        record_outcome(&db, "unit-test", Err("sign-in expired".to_owned())).await;
        assert_eq!(issue("unit-test").as_deref(), Some("sign-in expired"));
        assert!(
            db.lock()
                .await
                .get_latest_quota_snapshots()
                .expect("rows")
                .is_empty()
        );
        record_outcome(&db, "unit-test", Ok(vec![reading("unit-test")])).await;
        assert_eq!(issue("unit-test"), None);
        assert_eq!(
            db.lock()
                .await
                .get_latest_quota_snapshots()
                .expect("rows")
                .len(),
            1
        );
        clear_provider_state("unit-test", None);
    }

    static AUTH_TEST_LOCK: Mutex<()> = Mutex::const_new(());

    #[tokio::test]
    async fn expired_and_transient_errors_differ_in_clearing_cached_snapshots() {
        let _guard = AUTH_TEST_LOCK.lock().await;
        clear_provider_state("claude", None);
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("database")));
        let mut snap = reading("claude-code");
        snap.limit_id = "claude".to_owned();
        snap.used_pct = 29.0;
        record_outcome(&db, "claude", Ok(vec![snap])).await;
        assert_eq!(
            db.lock()
                .await
                .get_latest_quota_snapshots()
                .expect("rows")
                .len(),
            1
        );

        // Transient failure leaves cached snapshot untouched and sets no auth state.
        record_outcome(
            &db,
            "claude",
            Err("Claude limits request returned HTTP 503".to_owned()),
        )
        .await;
        assert_eq!(auth_state("claude", ""), None);
        assert_eq!(
            db.lock()
                .await
                .get_latest_quota_snapshots()
                .expect("rows")
                .len(),
            1
        );

        // Expired failure clears cached host snapshot and records Expired auth state.
        record_outcome(
            &db,
            "claude",
            Err("Claude limits credential expired".to_owned()),
        )
        .await;
        assert_eq!(
            auth_state("claude", ""),
            Some(noyce_core::quota::ProviderAuthState::Expired)
        );
        assert!(
            db.lock()
                .await
                .get_latest_quota_snapshots()
                .expect("rows")
                .is_empty()
        );
        clear_provider_state("claude", None);
    }

    #[tokio::test]
    async fn partial_wsl_auth_failure_clears_only_expired_origin_snapshots() {
        let _guard = AUTH_TEST_LOCK.lock().await;
        clear_provider_state("claude", None);
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("database")));
        let mut host = reading("claude-code");
        host.limit_id = "claude".to_owned();
        let mut wsl = host.clone();
        wsl.origin = "wsl:Ubuntu".to_owned();
        wsl.used_pct = 29.0;
        record_outcome(&db, "claude", Ok(vec![host.clone(), wsl])).await;

        host.observed_at += chrono::Duration::seconds(1);
        record_poll_outcome(
            &db,
            "claude",
            Ok(PollOutcome {
                snapshots: vec![host],
                origin_failures: vec![(
                    "wsl:Ubuntu".to_owned(),
                    noyce_core::quota::ProviderAuthState::Expired,
                    "Claude limits credential expired".to_owned(),
                )],
            }),
        )
        .await;

        let remaining = db.lock().await.get_latest_quota_snapshots().expect("rows");
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].origin, "");
        assert_eq!(
            auth_state("claude", "wsl:Ubuntu"),
            Some(noyce_core::quota::ProviderAuthState::Expired)
        );
        assert_eq!(auth_state("claude", ""), None);
        clear_provider_state("claude", None);
    }

    const SIGNED_IN: &str = "claudeAiOauth";

    #[test]
    fn the_first_home_with_a_claude_sign_in_is_used() {
        let share = tempfile::tempdir().expect("tempdir");
        let root = share.path().join("root");
        let user = share.path().join("home").join("a");
        std::fs::create_dir_all(root.join(".claude")).expect("root");
        std::fs::create_dir_all(user.join(".claude")).expect("user");
        assert_eq!(signed_in_claude_dir(vec![root.clone(), user.clone()]), None);
        write_credentials(&user.join(".claude"), NOW_MS + MINUTE_MS);
        assert_eq!(
            signed_in_claude_dir(vec![root, user.clone()]),
            Some(user.join(".claude"))
        );
    }

    fn write_credentials(dir: &std::path::Path, expires_at: i64) {
        std::fs::write(
            dir.join(".credentials.json"),
            serde_json::json!({SIGNED_IN: {"accessToken": "test-token", "expiresAt": expires_at}})
                .to_string(),
        )
        .expect("credentials");
    }

    /// A stand-in for the official CLI that appends its arguments to `marker.txt` and exits.
    fn fake_cli(dir: &std::path::Path, hang: bool) -> PathBuf {
        #[cfg(windows)]
        let (name, body) = (
            "fake-claude.cmd",
            format!(
                "@echo off\r\necho %*>>\"%~dp0marker.txt\"\r\n{}",
                if hang {
                    "ping -n 30 127.0.0.1 >nul\r\n"
                } else {
                    ""
                }
            ),
        );
        #[cfg(not(windows))]
        let (name, body) = (
            "fake-claude.sh",
            format!(
                "#!/bin/sh\necho \"$@\" >> \"$(dirname \"$0\")/marker.txt\"\n{}",
                if hang { "sleep 30\n" } else { "" }
            ),
        );
        let path = dir.join(name);
        std::fs::write(&path, body).expect("script");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
                .expect("permissions");
        }
        path
    }

    fn runs(dir: &std::path::Path) -> usize {
        std::fs::read_to_string(dir.join("marker.txt")).map_or(0, |text| text.lines().count())
    }

    fn command(path: &std::path::Path) -> impl FnOnce() -> std::process::Command + Send + 'static {
        let path = path.to_owned();
        move || {
            let mut command = std::process::Command::new(path);
            command.args(["auth", "status"]);
            command
        }
    }

    const NOW_MS: i64 = 1_000_000_000_000;
    const MINUTE_MS: i64 = 60_000;

    #[tokio::test]
    async fn an_expired_sign_in_runs_the_cli_with_only_the_status_command() {
        let dir = tempfile::tempdir().expect("temp dir");
        write_credentials(dir.path(), NOW_MS - MINUTE_MS);
        let cli = fake_cli(dir.path(), false);
        let mut refresher = Refresher::default();
        let ran = refresher
            .refresh_if_due(
                dir.path(),
                NOW_MS,
                std::time::Instant::now(),
                command(&cli),
                Duration::from_secs(20),
            )
            .await;
        assert!(ran);
        assert_eq!(runs(dir.path()), 1);
        let args = std::fs::read_to_string(dir.path().join("marker.txt")).expect("marker");
        assert_eq!(args.trim(), "auth status");
    }

    #[tokio::test]
    async fn a_sign_in_expiring_within_thirty_minutes_is_refreshed_but_a_fresh_one_is_not() {
        let dir = tempfile::tempdir().expect("temp dir");
        let cli = fake_cli(dir.path(), false);
        let now = std::time::Instant::now();
        let mut refresher = Refresher::default();
        write_credentials(dir.path(), NOW_MS + 31 * MINUTE_MS);
        assert!(
            !refresher
                .refresh_if_due(
                    dir.path(),
                    NOW_MS,
                    now,
                    command(&cli),
                    Duration::from_secs(20)
                )
                .await
        );
        assert_eq!(runs(dir.path()), 0);
        write_credentials(dir.path(), NOW_MS + 29 * MINUTE_MS);
        assert!(
            refresher
                .refresh_if_due(
                    dir.path(),
                    NOW_MS,
                    now,
                    command(&cli),
                    Duration::from_secs(20)
                )
                .await
        );
        assert_eq!(runs(dir.path()), 1);
    }

    #[tokio::test]
    async fn refreshing_is_limited_to_once_every_fifteen_minutes() {
        let dir = tempfile::tempdir().expect("temp dir");
        write_credentials(dir.path(), NOW_MS - MINUTE_MS);
        let cli = fake_cli(dir.path(), false);
        let now = std::time::Instant::now();
        let mut refresher = Refresher::default();
        let mut attempt = async |at: std::time::Instant| {
            refresher
                .refresh_if_due(
                    dir.path(),
                    NOW_MS,
                    at,
                    command(&cli),
                    Duration::from_secs(20),
                )
                .await
        };
        assert!(attempt(now).await);
        assert!(!attempt(now + Duration::from_secs(14 * 60)).await);
        assert!(attempt(now + Duration::from_secs(15 * 60 + 1)).await);
        assert_eq!(runs(dir.path()), 2);
    }

    #[tokio::test]
    async fn a_hung_cli_is_stopped_at_the_timeout_and_counts_as_an_attempt() {
        let dir = tempfile::tempdir().expect("temp dir");
        write_credentials(dir.path(), NOW_MS - MINUTE_MS);
        let cli = fake_cli(dir.path(), true);
        let now = std::time::Instant::now();
        let mut refresher = Refresher::default();
        let started = std::time::Instant::now();
        let ran = refresher
            .refresh_if_due(
                dir.path(),
                NOW_MS,
                now,
                command(&cli),
                Duration::from_millis(500),
            )
            .await;
        assert!(!ran);
        assert!(started.elapsed() < Duration::from_secs(10));
        assert!(
            !refresher
                .refresh_if_due(
                    dir.path(),
                    NOW_MS,
                    now,
                    command(&cli),
                    Duration::from_millis(500)
                )
                .await
        );
    }

    #[tokio::test]
    async fn a_missing_cli_or_sign_in_is_not_an_error() {
        let dir = tempfile::tempdir().expect("temp dir");
        let now = std::time::Instant::now();
        let mut refresher = Refresher::default();
        let missing = dir.path().join("no-such-cli");
        assert!(
            !refresher
                .refresh_if_due(
                    dir.path(),
                    NOW_MS,
                    now,
                    command(&missing),
                    Duration::from_secs(5)
                )
                .await
        );
        write_credentials(dir.path(), NOW_MS - MINUTE_MS);
        assert!(
            !Refresher::default()
                .refresh_if_due(
                    dir.path(),
                    NOW_MS,
                    now,
                    command(&missing),
                    Duration::from_secs(5)
                )
                .await
        );
    }

    #[test]
    fn refresh_follows_the_opt_in_and_defaults_on_when_limits_are_enabled() {
        let dir = tempfile::tempdir().expect("temp dir");
        let consent = dir.path().join("vendor-limits.json");
        assert!(!refresh_enabled_in(&consent, "claude"), "no file");
        std::fs::write(&consent, r#"{"antigravity":true}"#).expect("consent");
        assert!(
            !refresh_enabled_in(&consent, "claude"),
            "limits not enabled"
        );
        std::fs::write(&consent, r#"{"claude":true}"#).expect("consent");
        assert!(refresh_enabled_in(&consent, "claude"), "default on");
        std::fs::write(&consent, r#"{"claude":true,"claude_refresh":false}"#).expect("consent");
        assert!(!refresh_enabled_in(&consent, "claude"), "turned off");
        assert!(!refresh_enabled_in(&consent, "antigravity"), "claude only");
        std::fs::write(&consent, r#"{"claude":false,"claude_refresh":true}"#).expect("consent");
        assert!(!refresh_enabled_in(&consent, "claude"), "limits disabled");
    }

    #[test]
    fn the_refresh_setting_is_written_beside_the_opt_in() {
        let dir = tempfile::tempdir().expect("temp dir");
        let consent = dir.path().join("vendor-limits.json");
        set_flag_in(&consent, "claude", true).expect("enable");
        set_flag_in(&consent, "claude_refresh", false).expect("no refresh");
        assert!(enabled_in(&consent, "claude"));
        assert!(!refresh_enabled_in(&consent, "claude"));
        set_flag_in(&consent, "claude_refresh", true).expect("refresh");
        assert!(refresh_enabled_in(&consent, "claude"));
    }

    #[test]
    fn issues_are_looked_up_by_quota_provider_id() {
        record_issue("claude", Some("expired".to_owned()));
        assert_eq!(issue("claude-code").as_deref(), Some("expired"));
        record_issue("claude", None);
        assert_eq!(issue("claude-code"), None);
    }

    #[test]
    fn an_expired_sign_in_names_the_fix_and_a_live_one_is_used() {
        let dir = tempfile::tempdir().expect("temp dir");
        let write = |expires_at: i64| {
            std::fs::write(
                dir.path().join(".credentials.json"),
                serde_json::json!({"claudeAiOauth": {"accessToken": "test-token", "expiresAt": expires_at}})
                    .to_string(),
            )
            .expect("credentials");
        };
        write(1_000);
        let expired = claude_access_token_in(dir.path(), 2_000).expect_err("expired");
        assert!(
            expired.starts_with("Claude limits credential expired")
                && (expired.contains("restart") || expired.contains("check `claude auth status`")),
            "the person is always told how to fix it themselves: {expired}"
        );
        write(3_000);
        assert_eq!(
            claude_access_token_in(dir.path(), 2_000),
            Ok("test-token".to_owned())
        );
    }

    #[test]
    fn a_missing_or_blank_claude_login_says_how_to_sign_in() {
        let dir = tempfile::tempdir().expect("temp dir");
        assert_eq!(
            claude_access_token_in(dir.path(), NOW_MS),
            Err(signed_out("claude"))
        );
        std::fs::write(
            dir.path().join(".credentials.json"),
            serde_json::json!({SIGNED_IN: {"accessToken": "", "expiresAt": NOW_MS + MINUTE_MS}})
                .to_string(),
        )
        .expect("credentials");
        let reason = claude_access_token_in(dir.path(), NOW_MS).expect_err("signed out");
        assert_eq!(reason, signed_out("claude"));
        assert!(reason.contains("claude auth login"));
    }

    #[test]
    fn codex_credentials_come_from_its_chatgpt_sign_in() {
        let dir = tempfile::tempdir().expect("temp dir");
        assert_eq!(codex_credentials_in(dir.path()), Err(signed_out("codex")));
        let write = |value: serde_json::Value| {
            std::fs::write(dir.path().join("auth.json"), value.to_string()).expect("auth");
        };
        write(serde_json::json!({"OPENAI_API_KEY": "sk-test", "tokens": null}));
        assert!(
            codex_credentials_in(dir.path())
                .expect_err("api key")
                .contains("API key")
        );
        write(serde_json::json!({"tokens": {"access_token": "", "account_id": "acct"}}));
        assert!(codex_credentials_in(dir.path()).is_err());
        write(serde_json::json!({"tokens": {"access_token": "test-token", "account_id": "acct"}}));
        assert_eq!(
            codex_credentials_in(dir.path()),
            Ok(("test-token".to_owned(), "acct".to_owned()))
        );
    }
}

#[cfg(test)]
mod source_tests {
    use super::*;

    #[test]
    fn a_signed_out_run_names_the_agent_and_the_sign_in_step() {
        assert_eq!(
            signed_out_run("claude-code"),
            "Claude is signed out on this computer. Run `claude auth login` in a terminal, then ask again."
        );
        assert!(signed_out_run("codex").contains("codex login"));
        assert!(signed_out_run("agy").contains("Antigravity"));
        assert!(signed_out_run("opencode").contains("Sign in to it again"));
    }

    #[test]
    fn every_provider_has_one_source_and_one_signed_out_shape() {
        assert_eq!(SOURCES.map(|source| source.id), PROVIDERS);
        for source in SOURCES {
            let message = signed_out(source.id);
            assert!(message.starts_with(&format!("{} is signed out", source.name)));
            assert!(message.contains(source.login) && message.ends_with(source.fallback));
            assert!(!message.contains('\u{2014}'));
        }
        assert_eq!(source("claude-code").map(|s| s.id), Some("claude"));
        assert_eq!(source("agy").map(|s| s.id), Some("antigravity"));
        let rows = view();
        assert_eq!(rows.as_array().map(Vec::len), Some(PROVIDERS.len()));
    }

    #[test]
    fn other_long_lived_providers_explain_each_provider_plainly() {
        let providers = other_long_lived_providers();
        let ids: Vec<&str> = providers.iter().map(|p| p.id).collect();
        assert_eq!(ids, ["codex", "antigravity", "opencode"]);
        for provider in providers {
            assert!(!provider.supported);
            assert!(!provider.note.is_empty());
            assert!(!provider.note.contains('\u{2014}'));
        }
    }
}

#[cfg(test)]
mod polling_tests {
    #[test]
    fn poll_finishes_before_readings_become_stale() {
        assert!(super::POLL < noyce_core::quota::STALE_AFTER.to_std().expect("positive"));
        assert!(super::POLL <= std::time::Duration::from_secs(60));
    }
}

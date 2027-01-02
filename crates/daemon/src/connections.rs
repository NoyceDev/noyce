//! Signed-in connections to GitHub, GitLab, Linear, Jira and Bitbucket.
//!
//! A person signs in with a button instead of pasting a token. The sign-in runs through the
//! noyce.dev sign-in service (`web/app/api/oauth`), which holds the app secrets: Noyce sends the
//! person's browser to the provider, the provider returns to the service, and the service sends
//! the browser back to this daemon at `/oauth/{provider}/finish`. The daemon then trades the
//! one-time code for tokens through the service, proving it started the sign-in with a PKCE
//! verifier only it knows.
//!
//! What is stored, per profile:
//! - The tokens, in the OS secret store under `p_{profile}__conn_{provider}`.
//! - A record without secrets (account, site, scopes, status) in the `connections` profile pref.
//!
//! [`access_token`] hands out a valid token, renewing it shortly before it expires. A pasted
//! token keeps working as before: callers ask for a connection first and fall back to it.
//!
//! The person's computers share the sign-ins of the default profile through their account, for
//! Jake and for everything else here. The rules are in [`crate::jake::sign_ins`].

use axum::{
    Json,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{Html, IntoResponse, Response},
};
use noyce_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

use crate::api::{AppState, validate_auth};
use crate::jake::sign_ins;

/// The profile pref that holds the connection records (never secrets).
pub(crate) const PREF_SCOPE: &str = "connections";

/// Renew a token this long before it expires.
const REFRESH_MARGIN_SECS: i64 = 120;

/// How long a started sign-in may take before it is forgotten.
const FLOW_TTL: Duration = Duration::from_secs(600);

/// A service Noyce can sign in to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum Provider {
    Github,
    Gitlab,
    Linear,
    Jira,
    Bitbucket,
}

impl Provider {
    pub(crate) const ALL: [Self; 5] = [
        Self::Github,
        Self::Gitlab,
        Self::Linear,
        Self::Jira,
        Self::Bitbucket,
    ];

    pub(crate) fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.id() == id)
    }

    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::Github => "github",
            Self::Gitlab => "gitlab",
            Self::Linear => "linear",
            Self::Jira => "jira",
            Self::Bitbucket => "bitbucket",
        }
    }

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Github => "GitHub",
            Self::Gitlab => "GitLab",
            Self::Linear => "Linear",
            Self::Jira => "Jira",
            Self::Bitbucket => "Bitbucket",
        }
    }

    /// The secret-store key of this provider's tokens (see `PROFILE_ALL_SECRET_KEYS`).
    pub(crate) const fn secret_key(self) -> &'static str {
        match self {
            Self::Github => "conn_github",
            Self::Gitlab => "conn_gitlab",
            Self::Linear => "conn_linear",
            Self::Jira => "conn_jira",
            Self::Bitbucket => "conn_bitbucket",
        }
    }
}

/// The account a connection signed in as.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Account {
    pub id: String,
    pub login: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// The Jira site (Atlassian cloud) a connection works with.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Site {
    pub url: String,
    pub cloud_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// What Noyce shows and remembers about a connection. Holds no secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Connection {
    pub provider: String,
    /// How the person signed in: `broker` (the noyce.dev sign-in service).
    pub method: String,
    pub account: Account,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub site: Option<Site>,
    /// Other Jira sites the sign-in can reach, so the person can switch without signing in again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub other_sites: Vec<Site>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scopes: Vec<String>,
    pub connected_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refreshed_at: Option<String>,
    /// Unix seconds when the access token expires, when the provider says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<i64>,
    /// `ok`, `needs_sign_in` (the provider no longer accepts it) or `error`.
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    /// How often it was renewed. Tells two copies of one sign-in apart whatever the clocks say.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub renewals: u32,
    /// The one the person's computers share, and not only this computer's.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shared: bool,
    /// When it was last left for the computer Jake is on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offered: Option<chrono::DateTime<chrono::Utc>>,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde passes a reference.
fn is_zero(count: &u32) -> bool {
    *count == 0
}

/// The secret part, kept in the OS secret store.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Tokens {
    pub access: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    refresh_expires_at: Option<i64>,
}

impl std::fmt::Debug for Tokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Tokens(..)")
    }
}

/// A token ready to use.
#[derive(Debug, Clone)]
pub(crate) struct Bearer {
    pub token: String,
}

/// Why a connection could not give a token. Every message says what happened and what to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ConnError {
    /// The provider no longer accepts the sign-in: the person must sign in again.
    NeedsSignIn(String),
    /// Renewing failed for now (network, service down); the old token has expired.
    Unavailable(String),
    /// Noyce could not read or write its own records.
    Storage(String),
}

impl std::fmt::Display for ConnError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NeedsSignIn(m) | Self::Unavailable(m) | Self::Storage(m) => f.write_str(m),
        }
    }
}

/// Where the sign-in service and the providers' APIs live. Tests point these at local fakes.
#[derive(Debug, Clone)]
pub(crate) struct Endpoints {
    pub broker: String,
    pub github_api: String,
    pub gitlab_api: String,
    pub linear_api: String,
    pub atlassian_api: String,
    pub bitbucket_api: String,
}

impl Endpoints {
    /// The real services. `NOYCE_OAUTH_BROKER` may point the sign-in service at a local copy
    /// (`http://127.0.0.1:...`) or another https origin, for development.
    pub(crate) fn live() -> Self {
        let broker = noyce_core::env::var("OAUTH_BROKER")
            .ok()
            .map(|v| v.trim().trim_end_matches('/').to_owned())
            .filter(|v| v.starts_with("https://") || v.starts_with("http://127.0.0.1:"))
            .unwrap_or_else(|| "https://noyce.dev".to_owned());
        Self {
            broker,
            github_api: "https://api.github.com".to_owned(),
            gitlab_api: "https://gitlab.com/api/v4".to_owned(),
            linear_api: "https://api.linear.app".to_owned(),
            atlassian_api: "https://api.atlassian.com".to_owned(),
            bitbucket_api: "https://api.bitbucket.org/2.0".to_owned(),
        }
    }
}

fn http() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .user_agent(concat!("Noyce/", env!("CARGO_PKG_VERSION")))
        .build()
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------------------------
// Records

fn load_records(db: &Database, profile: &str) -> BTreeMap<String, Connection> {
    db.get_profile_pref(profile, PREF_SCOPE)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

fn save_records(
    db: &Database,
    profile: &str,
    records: &BTreeMap<String, Connection>,
) -> Result<(), ConnError> {
    let raw = serde_json::to_string(records).map_err(|e| ConnError::Storage(e.to_string()))?;
    db.set_profile_pref(profile, PREF_SCOPE, &raw).map_err(|e| {
        ConnError::Storage(format!(
            "Noyce could not save the connection ({e}). Check disk space and try again."
        ))
    })
}

pub(crate) fn load_tokens(profile: &str, provider: Provider) -> Result<Option<Tokens>, ConnError> {
    let raw = crate::profiles::load_profile_secret_with(
        crate::profiles::integration_secrets(),
        profile,
        provider.secret_key(),
    )
    .map_err(|e| {
        ConnError::Storage(format!(
            "Noyce could not read the saved {} sign-in from the system keychain ({e}).",
            provider.name()
        ))
    })?;
    Ok(raw.and_then(|raw| serde_json::from_str(&raw).ok()))
}

pub(crate) fn save_tokens(
    profile: &str,
    provider: Provider,
    tokens: &Tokens,
) -> Result<(), ConnError> {
    let raw = serde_json::to_string(tokens).map_err(|e| ConnError::Storage(e.to_string()))?;
    crate::profiles::save_profile_secret_with(
        crate::profiles::integration_secrets(),
        profile,
        provider.secret_key(),
        &raw,
    )
    .map_err(|e| {
        ConnError::Storage(format!(
            "Noyce could not save the {} sign-in to the system keychain ({e}). Sign in again.",
            provider.name()
        ))
    })
}

pub(crate) fn delete_tokens(profile: &str, provider: Provider) -> Result<(), String> {
    crate::profiles::delete_profile_secret_with(
        crate::profiles::integration_secrets(),
        profile,
        provider.secret_key(),
    )
}

/// The connection record for `provider` in `profile`, if the person signed in.
pub(crate) fn connection(db: &Database, profile: &str, provider: Provider) -> Option<Connection> {
    load_records(db, profile).remove(provider.id())
}

/// Puts a connection record in, or takes it out.
pub(crate) fn set_connection(
    db: &Database,
    profile: &str,
    provider: Provider,
    record: Option<Connection>,
) -> Result<(), ConnError> {
    let mut records = load_records(db, profile);
    match record {
        Some(record) => records.insert(provider.id().to_owned(), record),
        None => records.remove(provider.id()),
    };
    save_records(db, profile, &records)
}

pub(crate) fn update_record(
    db: &Database,
    profile: &str,
    provider: Provider,
    change: impl FnOnce(&mut Connection),
) -> Result<(), ConnError> {
    let mut records = load_records(db, profile);
    if let Some(record) = records.get_mut(provider.id()) {
        change(record);
        save_records(db, profile, &records)?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Tokens

/// How a signed-in token travels through code that also takes pasted tokens: `oauth:<token>`.
/// The request builders send it as `Authorization: Bearer` (see `forge::ForgeAuth`).
pub(crate) const OAUTH_PREFIX: &str = "oauth:";

/// The access token inside an `oauth:` credential, or `None` for a pasted token.
pub(crate) fn split_oauth(token: &str) -> Option<&str> {
    token.strip_prefix(OAUTH_PREFIX).filter(|t| !t.is_empty())
}

/// The signed-in token for code that cannot wait on a renewal: read as stored, `None` when the
/// person has not signed in or the token has run out. [`spawn_refresher`] renews tokens ahead
/// of time, so this is fresh in practice.
pub(crate) fn current_token(profile: &str, provider: Provider) -> Option<String> {
    let tokens = load_tokens(profile, provider).ok()??;
    let now = chrono::Utc::now().timestamp();
    if tokens.expires_at.is_some_and(|at| at <= now + 15) {
        return None;
    }
    Some(tokens.access)
}

/// The active profile's signed-in GitHub token, which `gh` gets as `GH_TOKEN` when Noyce runs
/// it (see `worktree_session::run_env`). Updated when the profile changes, on sign-in and
/// sign-out, and after each background renewal.
static GITHUB_FOR_GH: LazyLock<std::sync::RwLock<Option<String>>> = LazyLock::new(Default::default);

/// The token `gh` should use, when the active profile signed in to GitHub in Noyce.
pub(crate) fn github_token_for_gh() -> Option<String> {
    GITHUB_FOR_GH.read().ok()?.clone()
}

/// Points `gh` at `profile`'s GitHub sign-in (or at its own login when there is none).
pub(crate) fn use_profile_for_gh(profile: &str) {
    if let Ok(mut slot) = GITHUB_FOR_GH.write() {
        *slot = current_token(profile, Provider::Github);
    }
}

pub(crate) async fn sync_gh(db: &Arc<Mutex<Database>>) {
    if let Ok(profile) = db.lock().await.active_profile_id() {
        use_profile_for_gh(&profile);
    }
}

/// Renews every signed-in token that expires within ten minutes, once a minute, for every
/// profile, so [`current_token`] keeps working for code that reads tokens without waiting. A
/// sign-in that changed in the person's account is looked at right away.
pub(crate) fn spawn_refresher(db: Arc<Mutex<Database>>) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(60));
        loop {
            tokio::select! {
                _ = tick.tick() => {}
                () = sign_ins::changed() => {}
            }
            refresh_due(&db, &Endpoints::live(), 600).await;
            sync_gh(&db).await;
        }
    })
}

async fn refresh_due(db: &Arc<Mutex<Database>>, endpoints: &Endpoints, within: i64) {
    let profiles = db.lock().await.list_profiles().unwrap_or_default();
    for profile in &profiles {
        sign_ins::look(db, &profile.id, endpoints, within).await;
    }
    let due: Vec<(String, Provider)> = {
        let guard = db.lock().await;
        let now = chrono::Utc::now().timestamp();
        profiles
            .iter()
            .flat_map(|p| {
                load_records(&guard, &p.id)
                    .into_values()
                    .filter(|r| {
                        r.status == "ok" && r.expires_at.is_some_and(|at| at - now <= within)
                    })
                    .filter_map(|r| Provider::parse(&r.provider))
                    .map(|provider| (p.id.clone(), provider))
                    .collect::<Vec<_>>()
            })
            .collect()
    };
    for (profile, provider) in due {
        if let Err(error) = token_within(db, &profile, provider, endpoints, within).await {
            tracing::warn!(provider = provider.id(), "connection renewal: {error}");
        }
    }
}

/// One lock per (profile, provider), so two requests that both find the token expiring renew it
/// once: a provider that rotates refresh tokens would reject the second renewal.
static REFRESH_LOCKS: LazyLock<std::sync::Mutex<HashMap<String, Arc<Mutex<()>>>>> =
    LazyLock::new(Default::default);

pub(crate) fn refresh_lock(profile: &str, provider: Provider) -> Arc<Mutex<()>> {
    let key = format!("{profile}\u{0}{}", provider.id());
    REFRESH_LOCKS
        .lock()
        .map(|mut locks| Arc::clone(locks.entry(key).or_default()))
        .unwrap_or_default()
}

/// A renewal that failed, and when: it is not asked for again until [`crate::sync::retry_wait`]
/// has passed.
struct FailedRenewal {
    /// How often in a row the sign-in service answered and refused. A request that did not reach
    /// it counts once and no more, so a computer that was offline is not kept waiting for an hour
    /// after it is back.
    failures: u32,
    at: Instant,
    /// What the service said, for the person.
    said: String,
}

/// The failed renewals by sign-in (see [`renewal_key`]). They are kept in memory only: after a
/// restart each is asked for once more.
#[derive(Default)]
struct FailedRenewals(HashMap<u64, FailedRenewal>);

static FAILED_RENEWALS: LazyLock<std::sync::Mutex<FailedRenewals>> =
    LazyLock::new(Default::default);

/// One sign-in: a new one, or the same one renewed by another computer, has another renewal
/// token and starts from nothing. The token itself is not kept.
fn renewal_key(profile: &str, provider: Provider, refresh: &str) -> u64 {
    use std::hash::{Hash as _, Hasher as _};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (profile, provider.id(), refresh).hash(&mut hasher);
    hasher.finish()
}

/// A renewal that is not asked for yet, because it failed a short while ago.
pub(crate) struct RenewalWaits {
    /// What the sign-in service said when it failed.
    pub said: String,
    left: Duration,
}

impl RenewalWaits {
    /// What the person is told meanwhile.
    pub(crate) fn message(&self, provider: Provider) -> String {
        let minutes = self.left.as_secs().div_ceil(60).max(1);
        format!(
            "Renewing the {} sign-in failed, so Noyce waits {minutes} {} before it asks again. The answer was: {}",
            provider.name(),
            if minutes == 1 { "minute" } else { "minutes" },
            self.said
        )
    }
}

impl FailedRenewals {
    /// Whether the renewal of this sign-in failed a short while ago and is not asked for yet.
    fn waits(&self, key: u64, now: Instant) -> Option<RenewalWaits> {
        let it = self.0.get(&key)?;
        let left = crate::sync::retry_wait(it.failures)
            .checked_sub(now.saturating_duration_since(it.at))
            .filter(|left| !left.is_zero())?;
        Some(RenewalWaits {
            said: it.said.clone(),
            left,
        })
    }

    /// Notes what came of a renewal asked for at `at`. Each refusal doubles the wait before the
    /// next one, from a minute to an hour. A renewal that worked ends it, and so does a sign-in
    /// the provider no longer accepts, which is not renewed again at all.
    fn ended(
        &mut self,
        key: u64,
        provider: Provider,
        outcome: &Result<Value, BrokerError>,
        at: Instant,
    ) {
        // A sign-in that was replaced is never asked for again: what is long past its wait goes.
        let old = crate::sync::retry_wait(u32::MAX).saturating_mul(2);
        self.0
            .retain(|_, it| at.saturating_duration_since(it.at) < old);
        let error = match outcome {
            Err(BrokerError::Rejected { code, .. }) if code == "invalid_grant" => None,
            Err(error) => Some(error),
            Ok(_) => None,
        };
        let Some(error) = error else {
            self.0.remove(&key);
            return;
        };
        let before = self.0.get(&key).map_or(0, |it| it.failures);
        let failures = match error {
            BrokerError::Rejected { .. } => before.saturating_add(1),
            BrokerError::Unreachable(_) => before.max(1),
        };
        let said = error.message(provider);
        self.0.insert(key, FailedRenewal { failures, at, said });
    }
}

/// Whether the renewal of this sign-in failed a short while ago and is not asked for again yet.
pub(crate) fn renewal_waits(
    profile: &str,
    provider: Provider,
    refresh: &str,
) -> Option<RenewalWaits> {
    let key = renewal_key(profile, provider, refresh);
    FAILED_RENEWALS.lock().ok()?.waits(key, Instant::now())
}

/// Asks the sign-in service to renew the sign-in with the renewal token `refresh`. A renewal
/// that failed is not asked for again before its wait is over (see [`renewal_waits`]): the
/// background renewal looks every minute, and every use of an expired sign-in comes here too.
pub(crate) async fn renew_post(
    endpoints: &Endpoints,
    profile: &str,
    provider: Provider,
    refresh: &str,
) -> Result<Value, BrokerError> {
    if let Some(waits) = renewal_waits(profile, provider, refresh) {
        return Err(BrokerError::Rejected {
            code: "waits".to_owned(),
            message: waits.message(provider),
        });
    }
    let at = Instant::now();
    let body = json!({"refresh_token": refresh});
    let reply = broker_post(endpoints, provider, "refresh", &body).await;
    if let Ok(mut failed) = FAILED_RENEWALS.lock() {
        let key = renewal_key(profile, provider, refresh);
        failed.ended(key, provider, &reply, at);
    }
    reply
}

/// A valid token for `provider` in `profile`, or `Ok(None)` when the person has not signed in
/// (callers then use a pasted token, as before).
pub(crate) async fn access_token(
    db: &Arc<Mutex<Database>>,
    profile: &str,
    provider: Provider,
) -> Result<Option<Bearer>, ConnError> {
    access_token_with(db, profile, provider, &Endpoints::live()).await
}

pub(crate) async fn access_token_with(
    db: &Arc<Mutex<Database>>,
    profile: &str,
    provider: Provider,
    endpoints: &Endpoints,
) -> Result<Option<Bearer>, ConnError> {
    token_within(db, profile, provider, endpoints, REFRESH_MARGIN_SECS).await
}

/// A token, renewed first when it expires within `margin` seconds.
async fn token_within(
    db: &Arc<Mutex<Database>>,
    profile: &str,
    provider: Provider,
    endpoints: &Endpoints,
    margin: i64,
) -> Result<Option<Bearer>, ConnError> {
    let lock = refresh_lock(profile, provider);
    let _held = lock.lock().await;
    let account = sign_ins::account(profile);
    if let Some(account) = &account {
        sign_ins::settle_quietly(db, &**account, profile, provider).await;
    }
    let Some(record) = connection(&*db.lock().await, profile, provider) else {
        return Ok(None);
    };
    if record.status == "needs_sign_in" {
        return Err(needs_sign_in(provider, record.last_error.as_deref()));
    }
    let Some(tokens) = load_tokens(profile, provider)? else {
        return Err(ConnError::NeedsSignIn(format!(
            "The {} sign-in is missing from the system keychain. Sign in again in Settings.",
            provider.name()
        )));
    };
    let now = chrono::Utc::now().timestamp();
    let expiring = tokens.expires_at.is_some_and(|at| at - now <= margin);
    if !expiring {
        return Ok(Some(Bearer {
            token: tokens.access,
        }));
    }
    if let Some(account) = account.filter(|_| record.shared)
        && account.standing() != sign_ins::Standing::Off
    {
        let old = tokens.clone();
        let renewed =
            sign_ins::renew_here(db, &*account, profile, provider, endpoints, record, tokens).await;
        return match renewed {
            Ok(fresh) => Ok(Some(Bearer {
                token: fresh.access,
            })),
            // The old token may still work for a little while: use it rather than fail.
            Err(ConnError::Unavailable(_)) if old.expires_at.is_some_and(|at| at > now) => {
                Ok(Some(Bearer { token: old.access }))
            }
            Err(error) => Err(error),
        };
    }
    let Some(refresh) = tokens.refresh.clone() else {
        // No way to renew: GitHub user tokens without expiry never reach here; a provider that
        // gave a short token and no refresh token needs a new sign-in.
        if tokens.expires_at.is_some_and(|at| at > now) {
            return Ok(Some(Bearer {
                token: tokens.access,
            }));
        }
        let reason = format!("The {} sign-in expired.", provider.name());
        mark(db, profile, provider, "needs_sign_in", Some(&reason)).await;
        return Err(needs_sign_in(provider, Some(&reason)));
    };
    if let Some(waits) = renewal_waits(profile, provider, &refresh) {
        // As after the renewal that failed, without asking the service again.
        if tokens.expires_at.is_some_and(|at| at > now) {
            return Ok(Some(Bearer {
                token: tokens.access,
            }));
        }
        if record.status == "ok" {
            mark(db, profile, provider, "error", Some(&waits.said)).await;
        }
        return Err(ConnError::Unavailable(waits.message(provider)));
    }
    match renew_post(endpoints, profile, provider, &refresh).await {
        Ok(reply) => {
            let fresh = tokens_from(&reply, now, Some(&tokens))?;
            save_tokens(profile, provider, &fresh)?;
            let guard = db.lock().await;
            update_record(&guard, profile, provider, |r| {
                r.refreshed_at = Some(chrono::Utc::now().to_rfc3339());
                r.expires_at = fresh.expires_at;
                r.status = "ok".to_owned();
                r.last_error = None;
                r.renewals = r.renewals.saturating_add(1);
            })?;
            Ok(Some(Bearer {
                token: fresh.access,
            }))
        }
        Err(BrokerError::Rejected { code, message }) if code == "invalid_grant" => {
            mark(db, profile, provider, "needs_sign_in", Some(&message)).await;
            Err(needs_sign_in(provider, Some(&message)))
        }
        Err(error) => {
            let message = error.message(provider);
            // The old token may still work for a little while: use it rather than fail.
            if tokens.expires_at.is_some_and(|at| at > now) {
                tracing::warn!(
                    provider = provider.id(),
                    "connection renewal failed: {message}"
                );
                return Ok(Some(Bearer {
                    token: tokens.access,
                }));
            }
            mark(db, profile, provider, "error", Some(&message)).await;
            Err(ConnError::Unavailable(message))
        }
    }
}

pub(crate) fn needs_sign_in(provider: Provider, reason: Option<&str>) -> ConnError {
    ConnError::NeedsSignIn(format!(
        "{}{}Sign in to {} again in Settings.",
        reason.unwrap_or(""),
        if reason.is_some() { " " } else { "" },
        provider.name()
    ))
}

async fn mark(
    db: &Arc<Mutex<Database>>,
    profile: &str,
    provider: Provider,
    status: &str,
    error: Option<&str>,
) {
    let guard = db.lock().await;
    let _ = update_record(&guard, profile, provider, |r| {
        r.status = status.to_owned();
        r.last_error = error.map(str::to_owned);
    });
}

pub(crate) fn tokens_from(
    reply: &Value,
    now: i64,
    previous: Option<&Tokens>,
) -> Result<Tokens, ConnError> {
    let access = reply["access_token"]
        .as_str()
        .filter(|t| !t.is_empty())
        .ok_or_else(|| {
            ConnError::Unavailable(
                "The sign-in service answered without a token. Try signing in again.".to_owned(),
            )
        })?
        .to_owned();
    let seconds = |key: &str| reply[key].as_i64().filter(|s| *s > 0).map(|s| now + s);
    Ok(Tokens {
        access,
        // A renewal that does not rotate the refresh token keeps the one we had.
        refresh: reply["refresh_token"]
            .as_str()
            .filter(|t| !t.is_empty())
            .map(str::to_owned)
            .or_else(|| previous.and_then(|p| p.refresh.clone())),
        expires_at: seconds("expires_in"),
        refresh_expires_at: seconds("refresh_expires_in")
            .or_else(|| previous.and_then(|p| p.refresh_expires_at)),
    })
}

// ---------------------------------------------------------------------------------------------
// Sign-in service

#[derive(Debug)]
pub(crate) enum BrokerError {
    /// The service or provider refused, with its error code and a readable message.
    Rejected { code: String, message: String },
    /// The service could not be reached.
    Unreachable(String),
}

impl BrokerError {
    pub(crate) fn message(&self, provider: Provider) -> String {
        match self {
            Self::Rejected { message, .. } => message.clone(),
            Self::Unreachable(detail) => format!(
                "Noyce could not reach its sign-in service for {} ({detail}). Check your internet connection and try again.",
                provider.name()
            ),
        }
    }
}

pub(crate) async fn broker_post(
    endpoints: &Endpoints,
    provider: Provider,
    op: &str,
    body: &Value,
) -> Result<Value, BrokerError> {
    let url = format!("{}/api/oauth/{}/{op}", endpoints.broker, provider.id());
    // No Origin header: the service refuses cross-origin browser posts.
    let response = http()
        .post(url)
        .json(body)
        .send()
        .await
        .map_err(|e| BrokerError::Unreachable(e.without_url().to_string()))?;
    let status = response.status();
    let reply: Value = response.json().await.unwrap_or(Value::Null);
    if status.is_success() {
        return Ok(reply);
    }
    let code = reply["error"]
        .as_str()
        .unwrap_or("upstream_error")
        .to_owned();
    let detail = reply["error_description"].as_str().unwrap_or("").to_owned();
    let message = match code.as_str() {
        "not_configured" => format!(
            "Signing in to {} is not set up on the Noyce sign-in service yet. Use a token in Settings instead.",
            provider.name()
        ),
        "invalid_grant" => format!(
            "{} no longer accepts this sign-in{}.",
            provider.name(),
            if detail.is_empty() {
                String::new()
            } else {
                format!(" ({detail})")
            }
        ),
        "invalid_client" => format!(
            "The Noyce app registration for {} was refused. This is a Noyce setup problem: report it from Settings.",
            provider.name()
        ),
        "rate_limited" | "upstream_rate_limited" => format!(
            "{} is limiting sign-ins right now. Wait a minute and try again.",
            provider.name()
        ),
        _ if !detail.is_empty() => format!("{} sign-in failed: {detail}", provider.name()),
        _ => format!(
            "{} sign-in failed ({code}, HTTP {}). Try again.",
            provider.name(),
            status.as_u16()
        ),
    };
    Err(BrokerError::Rejected { code, message })
}

/// Providers the sign-in service said it cannot sign in to, when the person last pressed Sign in.
/// Settings lists connections from this and the saved records only, so opening it contacts no
/// service: the sign-in service is asked only when the person presses Sign in.
static NOT_SET_UP: std::sync::Mutex<BTreeSet<&'static str>> =
    std::sync::Mutex::new(BTreeSet::new());

fn note_set_up(provider: Provider, set_up: bool) {
    if let Ok(mut not_set_up) = NOT_SET_UP.lock() {
        if set_up {
            not_set_up.remove(provider.id());
        } else {
            not_set_up.insert(provider.id());
        }
    }
}

/// The connections Settings lists for `records`: whether signing in can be offered (`false` only
/// after the sign-in service said it is not set up for that provider). Reads nothing remote.
fn listing(records: &BTreeMap<String, Connection>) -> Vec<Value> {
    let not_set_up = NOT_SET_UP.lock().map(|n| n.clone()).unwrap_or_default();
    Provider::ALL
        .into_iter()
        .map(|p| {
            json!({
                "provider": p.id(),
                "name": p.name(),
                "connection": records.get(p.id()),
                "sign_in_available": !not_set_up.contains(p.id()),
            })
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Sign-in flows

#[derive(Debug, Clone, PartialEq, Eq)]
enum FlowStatus {
    Pending,
    Done(String),
    Failed(String),
}

#[derive(Debug, Clone)]
struct Flow {
    provider: Provider,
    profile: String,
    verifier: String,
    state: String,
    started: Instant,
    status: FlowStatus,
}

static FLOWS: LazyLock<std::sync::Mutex<HashMap<String, Flow>>> = LazyLock::new(Default::default);

fn random_b64(bytes: usize) -> Result<String, String> {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).map_err(|e| e.to_string())?;
    Ok(b64url(&buf))
}

/// Unpadded base64url (RFC 4648 section 5), as PKCE uses.
fn b64url(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        let chars = chunk.len() + 1;
        for i in 0..chars {
            out.push(TABLE[((n >> (18 - 6 * i)) & 63) as usize] as char);
        }
    }
    out
}

fn pkce_challenge(verifier: &str) -> String {
    b64url(&Sha256::digest(verifier.as_bytes()))
}

fn constant_eq(a: &str, b: &str) -> bool {
    noyce_core::spotify::constant_time_eq(a.as_bytes(), b.as_bytes())
}

/// Starts a sign-in: asks the service for the provider's sign-in page. The browser comes back to
/// `http://127.0.0.1:{port}/oauth/{provider}/finish`. Returns the flow id and the page to open.
pub(crate) async fn start(
    db: &Arc<Mutex<Database>>,
    provider: Provider,
    port: u16,
    endpoints: &Endpoints,
) -> Result<(String, String), String> {
    let profile = db
        .lock()
        .await
        .active_profile_id()
        .map_err(|e| e.to_string())?;
    let verifier = random_b64(32)?;
    let reply = broker_post(
        endpoints,
        provider,
        "begin",
        &json!({"challenge": pkce_challenge(&verifier), "port": port}),
    )
    .await
    .map_err(|e| {
        if matches!(&e, BrokerError::Rejected { code, .. } if code == "not_configured") {
            note_set_up(provider, false);
        }
        e.message(provider)
    })?;
    note_set_up(provider, true);
    let (Some(url), Some(state)) = (reply["authorize_url"].as_str(), reply["state"].as_str())
    else {
        return Err(format!(
            "The sign-in service did not return a {} sign-in page. Try again.",
            provider.name()
        ));
    };
    let id = random_b64(12)?;
    let mut flows = FLOWS.lock().map_err(|e| e.to_string())?;
    flows.retain(|_, f| {
        f.started.elapsed() < FLOW_TTL
            // One pending sign-in per provider and profile: a new one replaces the old.
            && !(f.provider == provider && f.profile == profile && f.status == FlowStatus::Pending)
    });
    flows.insert(
        id.clone(),
        Flow {
            provider,
            profile,
            verifier,
            state: state.to_owned(),
            started: Instant::now(),
            status: FlowStatus::Pending,
        },
    );
    Ok((id, url.to_owned()))
}

fn flow_status(id: &str) -> Option<FlowStatus> {
    FLOWS
        .lock()
        .ok()?
        .get(id)
        .filter(|f| f.started.elapsed() < FLOW_TTL)
        .map(|f| f.status.clone())
}

fn set_flow(id: &str, status: FlowStatus) {
    if let Ok(mut flows) = FLOWS.lock()
        && let Some(flow) = flows.get_mut(id)
    {
        flow.status = status;
    }
}

/// Finishes the sign-in the browser came back with: checks the state, trades the code for
/// tokens, reads who signed in, and saves the connection. Returns a page for the browser.
pub(crate) async fn finish(
    db: &Arc<Mutex<Database>>,
    provider: Provider,
    params: &HashMap<String, String>,
    endpoints: &Endpoints,
) -> (StatusCode, String) {
    let state = params.get("state").map(String::as_str).unwrap_or("");
    let found = FLOWS.lock().ok().and_then(|flows| {
        flows
            .iter()
            .find(|(_, f)| {
                f.provider == provider
                    && f.status == FlowStatus::Pending
                    && f.started.elapsed() < FLOW_TTL
                    && !state.is_empty()
                    && constant_eq(&f.state, state)
            })
            .map(|(id, f)| (id.clone(), f.clone()))
    });
    let Some((id, flow)) = found else {
        return (
            StatusCode::BAD_REQUEST,
            page(
                "This sign-in link is no longer valid",
                &format!(
                    "It was already used, it expired, or Noyce restarted. Go back to Noyce and press Sign in with {} again.",
                    provider.name()
                ),
            ),
        );
    };
    if let Some(error) = params.get("error") {
        let detail = params
            .get("error_description")
            .cloned()
            .unwrap_or_else(|| error.clone());
        let message = if error == "access_denied" {
            format!("You cancelled the {} sign-in.", provider.name())
        } else {
            format!("{} refused the sign-in: {detail}", provider.name())
        };
        set_flow(&id, FlowStatus::Failed(message.clone()));
        return (
            StatusCode::OK,
            page(
                "Not signed in",
                &format!("{message} You can close this tab."),
            ),
        );
    }
    let Some(code) = params.get("code").filter(|c| !c.is_empty()) else {
        let message = format!("{} did not send a sign-in code.", provider.name());
        set_flow(&id, FlowStatus::Failed(message.clone()));
        return (StatusCode::BAD_REQUEST, page("Not signed in", &message));
    };
    match complete(db, &flow, code, endpoints).await {
        Ok(who) => {
            set_flow(&id, FlowStatus::Done(who.clone()));
            (
                StatusCode::OK,
                page(
                    &format!("Signed in to {}", provider.name()),
                    &format!("Connected as {who}. You can close this tab and go back to Noyce."),
                ),
            )
        }
        Err(message) => {
            set_flow(&id, FlowStatus::Failed(message.clone()));
            (
                StatusCode::OK,
                page(
                    "Not signed in",
                    &format!("{message} Go back to Noyce and try again."),
                ),
            )
        }
    }
}

async fn complete(
    db: &Arc<Mutex<Database>>,
    flow: &Flow,
    code: &str,
    endpoints: &Endpoints,
) -> Result<String, String> {
    let provider = flow.provider;
    let reply = broker_post(
        endpoints,
        provider,
        "token",
        &json!({"code": code, "state": flow.state, "verifier": flow.verifier}),
    )
    .await
    .map_err(|e| e.message(provider))?;
    let now = chrono::Utc::now().timestamp();
    let tokens = tokens_from(&reply, now, None).map_err(|e| e.to_string())?;
    let identity = identify(provider, &tokens.access, &reply, endpoints).await?;
    let scopes = reply["scope"]
        .as_str()
        .map(|s| {
            s.split([' ', ','])
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let who = identity.account.login.clone();
    let lock = refresh_lock(&flow.profile, provider);
    let _held = lock.lock().await;
    save_tokens(&flow.profile, provider, &tokens).map_err(|e| e.to_string())?;
    let mut record = Connection {
        provider: provider.id().to_owned(),
        method: "broker".to_owned(),
        account: identity.account,
        site: identity.sites.first().cloned(),
        other_sites: identity.sites.into_iter().skip(1).collect(),
        scopes,
        connected_at: chrono::Utc::now().to_rfc3339(),
        refreshed_at: None,
        expires_at: tokens.expires_at,
        status: "ok".to_owned(),
        last_error: None,
        renewals: 0,
        shared: false,
        offered: None,
    };
    let account = sign_ins::account(&flow.profile);
    let guard = db.lock().await;
    if let Some(account) = &account {
        sign_ins::before_sign_in(&guard, &**account, &flow.profile, provider, &mut record);
    }
    set_connection(&guard, &flow.profile, provider, Some(record)).map_err(|e| e.to_string())?;
    drop(guard);
    if let Some(account) = &account {
        sign_ins::settle_quietly(db, &**account, &flow.profile, provider).await;
    }
    sync_gh(db).await;
    Ok(who)
}

struct Identity {
    account: Account,
    sites: Vec<Site>,
}

/// Reads who signed in, so Settings can say "Connected as ..." and Jira knows its site.
async fn identify(
    provider: Provider,
    token: &str,
    reply: &Value,
    endpoints: &Endpoints,
) -> Result<Identity, String> {
    let client = http();
    let failed = |detail: String| {
        format!(
            "Signed in, but Noyce could not read your {} account ({detail}). Try again.",
            provider.name()
        )
    };
    let get = |url: String| {
        let request = client.get(url).bearer_auth(token);
        async move {
            let response = request
                .header(header::ACCEPT, "application/json")
                .send()
                .await
                .map_err(|e| e.without_url().to_string())?;
            let status = response.status();
            if !status.is_success() {
                return Err(format!("HTTP {}", status.as_u16()));
            }
            response
                .json::<Value>()
                .await
                .map_err(|e| e.without_url().to_string())
        }
    };
    let text = |v: &Value| v.as_str().map(str::to_owned);
    let id_text = |v: &Value| {
        v.as_str()
            .map(str::to_owned)
            .or_else(|| v.as_i64().map(|n| n.to_string()))
            .unwrap_or_default()
    };
    match provider {
        Provider::Github => {
            let me = get(format!("{}/user", endpoints.github_api))
                .await
                .map_err(failed)?;
            Ok(Identity {
                account: Account {
                    id: id_text(&me["id"]),
                    login: text(&me["login"]).unwrap_or_default(),
                    name: text(&me["name"]),
                },
                sites: Vec::new(),
            })
        }
        Provider::Gitlab => {
            let me = get(format!("{}/user", endpoints.gitlab_api))
                .await
                .map_err(failed)?;
            Ok(Identity {
                account: Account {
                    id: id_text(&me["id"]),
                    login: text(&me["username"]).unwrap_or_default(),
                    name: text(&me["name"]),
                },
                sites: Vec::new(),
            })
        }
        Provider::Bitbucket => {
            let me = get(format!("{}/user", endpoints.bitbucket_api))
                .await
                .map_err(failed)?;
            Ok(Identity {
                account: Account {
                    id: text(&me["uuid"]).unwrap_or_default(),
                    login: text(&me["username"])
                        .or_else(|| text(&me["nickname"]))
                        .unwrap_or_default(),
                    name: text(&me["display_name"]),
                },
                sites: Vec::new(),
            })
        }
        Provider::Linear => {
            let response = client
                .post(format!("{}/graphql", endpoints.linear_api))
                .bearer_auth(token)
                .json(&json!({"query": "{ viewer { id name displayName email } }"}))
                .send()
                .await
                .map_err(|e| failed(e.without_url().to_string()))?;
            let body: Value = response
                .json()
                .await
                .map_err(|e| failed(e.without_url().to_string()))?;
            let viewer = &body["data"]["viewer"];
            if viewer.is_null() {
                return Err(failed("no viewer in the answer".to_owned()));
            }
            Ok(Identity {
                account: Account {
                    id: id_text(&viewer["id"]),
                    login: text(&viewer["displayName"])
                        .or_else(|| text(&viewer["email"]))
                        .unwrap_or_default(),
                    name: text(&viewer["name"]),
                },
                sites: Vec::new(),
            })
        }
        Provider::Jira => {
            // The service passes the sites along; ask again if it could not.
            let resources = if reply["accessible_resources"].is_array() {
                reply["accessible_resources"].clone()
            } else {
                get(format!(
                    "{}/oauth/token/accessible-resources",
                    endpoints.atlassian_api
                ))
                .await
                .map_err(failed)?
            };
            let sites: Vec<Site> = resources
                .as_array()
                .map(|all| {
                    all.iter()
                        .filter_map(|r| {
                            Some(Site {
                                url: text(&r["url"])?,
                                cloud_id: text(&r["id"])?,
                                name: text(&r["name"]),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            let Some(first) = sites.first() else {
                return Err(
                    "Signed in, but this Atlassian account has no Jira site Noyce may use. Pick a site on the Atlassian consent page and try again."
                        .to_owned(),
                );
            };
            let me = get(format!(
                "{}/ex/jira/{}/rest/api/3/myself",
                endpoints.atlassian_api, first.cloud_id
            ))
            .await
            .map_err(failed)?;
            Ok(Identity {
                account: Account {
                    id: text(&me["accountId"]).unwrap_or_default(),
                    login: text(&me["emailAddress"])
                        .or_else(|| text(&me["displayName"]))
                        .unwrap_or_default(),
                    name: text(&me["displayName"]),
                },
                sites,
            })
        }
    }
}

/// Signs out: asks the provider to forget the token where it can, then deletes it here.
pub(crate) async fn disconnect(
    db: &Arc<Mutex<Database>>,
    profile: &str,
    provider: Provider,
    endpoints: &Endpoints,
) -> Result<Option<String>, String> {
    let lock = refresh_lock(profile, provider);
    let _held = lock.lock().await;
    let tokens = load_tokens(profile, provider).map_err(|e| e.to_string())?;
    let mut note = None;
    if let Some(tokens) = tokens {
        match broker_post(
            endpoints,
            provider,
            "revoke",
            &json!({"token": tokens.access}),
        )
        .await
        {
            Ok(_) => {}
            Err(BrokerError::Rejected { code, .. }) if code == "revoke_not_supported" => {
                note = Some(format!(
                    "{} cannot withdraw access from here. To remove Noyce completely, remove it in your {} account's connected apps.",
                    provider.name(),
                    provider.name()
                ));
            }
            Err(error) => {
                note = Some(format!(
                    "Signed out of Noyce, but {} could not be told ({}). Remove Noyce in your {} account's connected apps to be sure.",
                    provider.name(),
                    error.message(provider),
                    provider.name()
                ));
            }
        }
    }
    delete_tokens(profile, provider)?;
    let guard = db.lock().await;
    let record = connection(&guard, profile, provider);
    set_connection(&guard, profile, provider, None).map_err(|e| e.to_string())?;
    drop(guard);
    let everywhere = match (sign_ins::account(profile), record) {
        (Some(account), Some(record)) => {
            sign_ins::signed_out(db, &*account, profile, provider, &record).await
        }
        _ => None,
    };
    sync_gh(db).await;
    let notes: Vec<String> = everywhere.into_iter().chain(note).collect();
    Ok((!notes.is_empty()).then(|| notes.join(" ")))
}

fn page(title: &str, body: &str) -> String {
    let escape = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
    };
    format!(
        "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>{t} - Noyce</title><style>body{{font-family:system-ui,sans-serif;background:#000000;color:#F5EEE5;display:grid;place-items:center;min-height:100vh;margin:0}}main{{max-width:28rem;padding:2rem}}h1{{font-size:1.4rem}}p{{color:#ABA49B;line-height:1.5}}</style></head><body><main><h1>{t}</h1><p>{b}</p></main></body></html>",
        t = escape(title),
        b = escape(body)
    )
}

// ---------------------------------------------------------------------------------------------
// HTTP API

fn provider_or_404(id: &str) -> Result<Provider, (StatusCode, Json<Value>)> {
    Provider::parse(id).ok_or_else(|| {
        (
            StatusCode::NOT_FOUND,
            Json(json!({"message": format!("Noyce cannot sign in to '{id}'. Choose GitHub, GitLab, Linear, Jira or Bitbucket.")})),
        )
    })
}

/// `GET /api/v1/connections`: every provider with its connection (if any) for the active
/// profile, and whether signing in can be offered (see [`listing`]).
pub(crate) async fn list_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<Json<Value>, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let (profile, records) = {
        let guard = state.db.lock().await;
        let profile = guard
            .active_profile_id()
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let records = load_records(&guard, &profile);
        (profile, records)
    };
    Ok(Json(
        json!({"profile_id": profile, "items": listing(&records)}),
    ))
}

/// `GET /api/v1/connections/github/installations`: `{installations, install_url}`, where
/// `installations` is null when there is no GitHub sign-in or GitHub could not be asked.
pub(crate) async fn github_installations_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<Json<Value>, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let profile = state
        .db
        .lock()
        .await
        .active_profile_id()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let count =
        crate::repo_list::github_installations(&state.db, &profile, &Endpoints::live()).await;
    Ok(Json(json!({
        "installations": count,
        "install_url": crate::repo_list::GITHUB_APP_INSTALL_URL,
    })))
}

/// `POST /api/v1/connections/{provider}/start`: returns `{flow_id, url}`; the console opens the
/// page in the browser and polls the flow.
pub(crate) async fn start_handler(
    headers: HeaderMap,
    Path(provider): Path<String>,
    State(state): State<AppState>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    validate_auth(&headers, &state.bearer_token)
        .map_err(|s| (s, Json(json!({"message": "Not signed in to this Noyce."}))))?;
    let provider = provider_or_404(&provider)?;
    // The browser returns to this daemon on the port the console reached it on.
    let port = headers
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .and_then(|h| h.rsplit_once(':'))
        .and_then(|(_, p)| p.parse::<u16>().ok())
        .ok_or_else(|| {
            (
                StatusCode::BAD_REQUEST,
                Json(json!({"message": "Open Settings from this computer's Noyce to sign in."})),
            )
        })?;
    match start(&state.db, provider, port, &Endpoints::live()).await {
        Ok((flow_id, url)) => Ok(Json(json!({"flow_id": flow_id, "url": url}))),
        Err(message) => Err((StatusCode::BAD_GATEWAY, Json(json!({"message": message})))),
    }
}

/// `GET /api/v1/connections/flow/{id}`: `pending`, `done` (with who) or `failed` (with why).
pub(crate) async fn flow_handler(
    headers: HeaderMap,
    Path(id): Path<String>,
    State(state): State<AppState>,
) -> Result<Json<Value>, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    Ok(Json(match flow_status(&id) {
        Some(FlowStatus::Pending) => json!({"status": "pending"}),
        Some(FlowStatus::Done(who)) => json!({"status": "done", "account": who}),
        Some(FlowStatus::Failed(message)) => json!({"status": "failed", "message": message}),
        None => {
            json!({"status": "failed", "message": "This sign-in expired. Press Sign in again."})
        }
    }))
}

/// `DELETE /api/v1/connections/{provider}`: signs out of the provider in the active profile.
pub(crate) async fn delete_handler(
    headers: HeaderMap,
    Path(provider): Path<String>,
    State(state): State<AppState>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    validate_auth(&headers, &state.bearer_token)
        .map_err(|s| (s, Json(json!({"message": "Not signed in to this Noyce."}))))?;
    let provider = provider_or_404(&provider)?;
    let profile = state.db.lock().await.active_profile_id().map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"message": e.to_string()})),
        )
    })?;
    match disconnect(&state.db, &profile, provider, &Endpoints::live()).await {
        Ok(note) => Ok(Json(json!({"ok": true, "note": note}))),
        Err(message) => Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(
                json!({"message": format!("Could not sign out of {}: {message}", provider.name())}),
            ),
        )),
    }
}

/// `GET /oauth/{provider}/finish`: where the browser lands after signing in. It carries no
/// bearer token (it comes from the browser), so it acts only on a pending flow whose state
/// matches.
pub(crate) async fn finish_handler(
    Path(provider): Path<String>,
    Query(params): Query<HashMap<String, String>>,
    State(state): State<AppState>,
) -> Response {
    let Some(provider) = Provider::parse(&provider) else {
        return (
            StatusCode::NOT_FOUND,
            Html(page("Unknown sign-in", "Go back to Noyce and try again.")),
        )
            .into_response();
    };
    let (status, body) = finish(&state.db, provider, &params, &Endpoints::live()).await;
    (status, Html(body)).into_response()
}

/// Saves a signed-in connection directly, for tests of code that uses connections.
#[cfg(test)]
pub(crate) fn connect_for_test(
    db: &Database,
    profile: &str,
    provider: Provider,
    token: &str,
    login: &str,
    site: Option<Site>,
) {
    save_tokens(
        profile,
        provider,
        &Tokens {
            access: token.to_owned(),
            refresh: None,
            expires_at: None,
            refresh_expires_at: None,
        },
    )
    .expect("tokens");
    let mut records = load_records(db, profile);
    records.insert(
        provider.id().to_owned(),
        Connection {
            provider: provider.id().to_owned(),
            method: "broker".to_owned(),
            account: Account {
                id: "1".to_owned(),
                login: login.to_owned(),
                name: None,
            },
            site,
            other_sites: Vec::new(),
            scopes: Vec::new(),
            connected_at: chrono::Utc::now().to_rfc3339(),
            refreshed_at: None,
            expires_at: None,
            status: "ok".to_owned(),
            last_error: None,
            renewals: 0,
            shared: false,
            offered: None,
        },
    );
    save_records(db, profile, &records).expect("record");
}

#[cfg(test)]
#[path = "connections_tests.rs"]
mod tests;

//! One primary host per profile and bot connector (`Phase 2`).
//!
//! Two computers running the same Slack, Discord, GitHub, or Linear bot credentials would process
//! and answer the same requests twice. Hosts coordinate via the Noyce relay (`/lease/:key`),
//! which stores only an HMAC of the credential, a random per-install `host_id`, an encrypted
//! machine label, and a monotonic `epoch`.
//!
//! Monotonic epochs prevent split-brain reconnects: if a secondary host takes over (bumping
//! `epoch`), an older host returning after a disconnect carries its stale `epoch`, is rejected with
//! `409` (even if the old TTL expired), and drops to standby instead of reclaiming the socket.
//! Secondary hosts never auto-steal on transient disconnects; takeover requires an explicit action.

use crate::bots::ConnectorKind;
use aes_gcm::aead::Aead;
use aes_gcm::{Aes256Gcm, Nonce};
use hmac::{Hmac, KeyInit, Mac};
#[cfg(test)]
use noyce_core::profiles::DEFAULT_PROFILE_ID;
use noyce_store::Database;
use serde_json::{Value, json};
use sha2::Sha256;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex as StdMutex, PoisonError};
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

/// How often an active host renews (or a standby host checks) its bot lease.
pub(crate) const RENEW_EVERY: Duration = Duration::from_secs(15);
/// Longest a takeover waits for the previous holder to acknowledge loss on its next renew.
const HANDOFF_WAIT: Duration = Duration::from_secs(45);

/// Role this host holds for a `(profile_id, ConnectorKind)` lease.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum Role {
    /// Not yet checked against the relay.
    #[default]
    Unknown,
    /// This host holds the active lease.
    Active,
    /// Another host owns the lease (display name when decryptable, or host ID).
    Standby(String),
    /// No host currently holds an active lease, and this host is standing by until taken over.
    Free,
    /// Takeover sent; waiting briefly for the previous host to observe loss and yield.
    Switching(String),
}

type LeaseKey = (String, ConnectorKind);

#[derive(Debug, Default)]
struct LeaseState {
    role: Role,
    epoch: u64,
    other_host_id: Option<String>,
    trouble: Option<(String, String)>,
    takeover: bool,
    switching_since: Option<Instant>,
    took_over_at: Option<chrono::DateTime<chrono::Utc>>,
    seeded_from_db: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct LeasePersistence {
    primary_bot_host_id: Option<String>,
    bot_lease_epoch: u64,
}

static STATES: LazyLock<StdMutex<HashMap<LeaseKey, LeaseState>>> =
    LazyLock::new(|| StdMutex::new(HashMap::new()));

const fn all_kinds() -> [ConnectorKind; 4] {
    [
        ConnectorKind::Slack,
        ConnectorKind::Discord,
        ConnectorKind::Github,
        ConnectorKind::Linear,
    ]
}

fn kind_key(kind: ConnectorKind) -> &'static str {
    crate::bot_inbound::kind_name(kind)
}

fn kind_label(kind: ConnectorKind) -> &'static str {
    match kind {
        ConnectorKind::Github => "GitHub",
        ConnectorKind::Linear => "Linear",
        ConnectorKind::Slack => "Slack",
        ConnectorKind::Discord => "Discord",
    }
}

fn lease_purpose(kind: ConnectorKind) -> &'static [u8] {
    match kind {
        ConnectorKind::Discord => b"noyce discord lease v1",
        ConnectorKind::Slack => b"noyce slack lease v1",
        ConnectorKind::Github => b"noyce github lease v1",
        ConnectorKind::Linear => b"noyce linear lease v1",
    }
}

fn label_purpose(kind: ConnectorKind) -> &'static [u8] {
    match kind {
        ConnectorKind::Discord => b"noyce discord label v1",
        ConnectorKind::Slack => b"noyce slack label v1",
        ConnectorKind::Github => b"noyce github label v1",
        ConnectorKind::Linear => b"noyce linear label v1",
    }
}

fn with<T>(profile_id: &str, kind: ConnectorKind, f: impl FnOnce(&mut LeaseState) -> T) -> T {
    let mut guard = STATES.lock().unwrap_or_else(PoisonError::into_inner);
    let entry = guard.entry((profile_id.to_owned(), kind)).or_default();
    f(entry)
}

/// Whether this host actively owns the lease for `(profile_id, kind)`.
pub(crate) fn active(profile_id: &str, kind: ConnectorKind) -> bool {
    with(profile_id, kind, |state| state.role == Role::Active)
}

/// Whether this host may post replies for `(profile_id, kind)`.
///
/// Discord preserves strict `Role::Active` gating; non-Discord connectors also allow `Role::Unknown`
/// (direct unit tests or pre-lease loopback) while blocking `Standby`, `Free`, and `Switching`.
pub(crate) fn may_reply(profile_id: &str, kind: ConnectorKind) -> bool {
    with(profile_id, kind, |state| match kind {
        ConnectorKind::Discord => state.role == Role::Active,
        ConnectorKind::Slack | ConnectorKind::Github | ConnectorKind::Linear => {
            matches!(state.role, Role::Unknown | Role::Active)
        }
    })
}

/// When this host last took over `(profile_id, kind)`.
pub(crate) fn took_over_at(
    profile_id: &str,
    kind: ConnectorKind,
) -> Option<chrono::DateTime<chrono::Utc>> {
    with(profile_id, kind, |state| state.took_over_at)
}

/// Requests takeover for a single connector on `(profile_id, kind)`.
pub(crate) fn request_takeover(profile_id: &str, kind: ConnectorKind) {
    with(profile_id, kind, |state| state.takeover = true);
}

/// Requests takeover for one connector kind or all four connectors of `profile_id`.
pub(crate) fn request_profile_takeover(profile_id: &str, kind: Option<ConnectorKind>) {
    match kind {
        Some(k) => request_takeover(profile_id, k),
        None => {
            for k in all_kinds() {
                request_takeover(profile_id, k);
            }
        }
    }
}

/// Whether `(profile_id, kind)` has a pending takeover request.
pub(crate) fn takeover_pending(profile_id: &str, kind: ConnectorKind) -> bool {
    with(profile_id, kind, |state| state.takeover)
}

/// Resets in-memory lease state for `(profile_id, kind)`.
pub(crate) fn reset(profile_id: &str, kind: ConnectorKind) {
    let mut guard = STATES.lock().unwrap_or_else(PoisonError::into_inner);
    guard.remove(&(profile_id.to_owned(), kind));
}

/// Resets in-memory lease state for every connector in `profile_id`.
pub(crate) fn reset_profile(profile_id: &str) {
    let mut guard = STATES.lock().unwrap_or_else(PoisonError::into_inner);
    guard.retain(|(pid, _), _| pid != profile_id);
}

/// This host's display name.
pub(crate) fn machine_name() -> String {
    let name = noyce_platform::hostname();
    if name.trim().is_empty() {
        "this computer".to_owned()
    } else {
        name
    }
}

/// Stable per-install host ID kept under `<home>/discord-machine-id`.
pub(crate) fn host_id(home: &std::path::Path) -> String {
    let path = home.join("discord-machine-id");
    if let Ok(id) = std::fs::read_to_string(&path) {
        let id = id.trim();
        if id.len() >= 16 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return id.to_owned();
        }
    }
    let mut bytes = [0_u8; 16];
    let _ = getrandom::fill(&mut bytes);
    let id = format!("m-{}", crate::remote_trust::hex(&bytes));
    let _ = std::fs::create_dir_all(home);
    if let Err(error) = std::fs::write(&path, &id) {
        tracing::warn!("host lease id not saved: {error}");
    }
    id
}

/// Relay HTTP base address from `branding.json` or test override `NOYCE_TEST_LEASE_API`.
pub(crate) fn default_api() -> String {
    if let Ok(url) = std::env::var("NOYCE_TEST_LEASE_API")
        && url.starts_with("http://127.0.0.1:")
    {
        return url;
    }
    let relay = noyce_core::branding::branding()
        .map(|b| b.remote_relay_url.clone())
        .unwrap_or_else(|| "wss://relay.noyce.dev/relay".to_owned());
    let base = relay
        .replacen("wss://", "https://", 1)
        .replacen("ws://", "http://", 1);
    base.trim_end_matches('/')
        .trim_end_matches("/relay")
        .to_owned()
}

fn mac(token: &str, purpose: &[u8]) -> [u8; 32] {
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(token.trim().as_bytes()) else {
        return [0; 32];
    };
    mac.update(purpose);
    mac.finalize().into_bytes().into()
}

/// Computes the blind relay lease key (HMAC of the bot token) for `kind`.
pub(crate) fn lease_key(kind: ConnectorKind, token: &str) -> String {
    crate::remote_trust::hex(&mac(token, lease_purpose(kind)))
}

/// Seals `name` using a key derived from `(kind, token)`.
pub(crate) fn seal(kind: ConnectorKind, token: &str, name: &str) -> String {
    let key = mac(token, label_purpose(kind));
    let mut nonce = [0_u8; 12];
    let _ = getrandom::fill(&mut nonce);
    let Ok(cipher) = Aes256Gcm::new_from_slice(&key) else {
        return String::new();
    };
    match cipher.encrypt(&Nonce::from(nonce), name.as_bytes()) {
        Ok(sealed) => format!(
            "{}{}",
            crate::remote_trust::hex(&nonce),
            crate::remote_trust::hex(&sealed)
        ),
        Err(_) => String::new(),
    }
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok())
        .collect()
}

/// Decrypts a sealed host label created by [`seal`].
pub(crate) fn open(kind: ConnectorKind, token: &str, sealed: &str) -> Option<String> {
    let bytes = unhex(sealed)?;
    let (nonce, body) = bytes.split_at_checked(12)?;
    let nonce: [u8; 12] = nonce.try_into().ok()?;
    let cipher = Aes256Gcm::new_from_slice(&mac(token, label_purpose(kind))).ok()?;
    let plain = cipher.decrypt(&Nonce::from(nonce), body).ok()?;
    String::from_utf8(plain).ok()
}

/// JSON snapshot for a single `(profile_id, kind)` lease.
pub(crate) fn snapshot(profile_id: &str, kind: ConnectorKind) -> Value {
    with(profile_id, kind, |state| {
        let (role, other) = match &state.role {
            Role::Unknown => ("checking", None),
            Role::Active => ("active", None),
            Role::Standby(name) => ("standby", Some(name.clone())),
            Role::Free => ("free", None),
            Role::Switching(name) => ("switching", Some(name.clone())),
        };
        json!({
            "role": role,
            "machine": machine_name(),
            "other": other,
            "epoch": state.epoch,
            "message": state.trouble.as_ref().map(|t| t.0.clone()),
            "recovery": state.trouble.as_ref().map(|t| t.1.clone()),
        })
    })
}

/// Aggregated lease snapshot for a unified profile (`GET /api/v1/profiles/{id}/bots/lease`).
pub(crate) fn profile_snapshot(db: &Database, home: &std::path::Path, profile_id: &str) -> Value {
    let profile = db.get_profile(profile_id).ok().flatten();
    let connectors = serde_json::Map::from_iter(
        all_kinds()
            .into_iter()
            .map(|kind| (kind_key(kind).to_owned(), snapshot(profile_id, kind))),
    );
    json!({
        "profile_id": profile_id,
        "host_id": host_id(home),
        "machine": machine_name(),
        "primary_bot_host_id": profile.as_ref().and_then(|p| p.primary_bot_host_id.clone()),
        "bot_lease_epoch": profile.map_or(0, |p| p.bot_lease_epoch),
        "connectors": Value::Object(connectors),
    })
}

pub(crate) enum Answer {
    Lease(Value, bool),
    Unreachable(String),
}

pub(crate) async fn ask(
    client: &reqwest::Client,
    api: &str,
    key: &str,
    action: &str,
    holder: &str,
    label: &str,
    epoch: u64,
) -> Answer {
    let url = format!("{}/lease/{key}", api.trim_end_matches('/'));
    let mut body = json!({"action": action, "holder": holder, "label": label});
    if epoch > 0 {
        body["epoch"] = json!(epoch);
    }
    let sent =
        tokio::time::timeout(Duration::from_secs(8), client.post(url).json(&body).send()).await;
    let Ok(Ok(response)) = sent else {
        return Answer::Unreachable("the request failed".into());
    };
    let status = response.status().as_u16();
    if status == 404 {
        return Answer::Unreachable("the relay does not offer bot leases yet".into());
    }
    if status != 200 && status != 409 {
        return Answer::Unreachable(format!("the relay answered {status}"));
    }
    match response.json::<Value>().await {
        Ok(value) => Answer::Lease(value, status == 200),
        Err(_) => Answer::Unreachable("the relay sent an unexpected answer".into()),
    }
}

fn other_name(kind: ConnectorKind, token: &str, lease: &Value) -> String {
    lease["label"]
        .as_str()
        .and_then(|label| open(kind, token, label))
        .unwrap_or_else(|| "another computer".to_owned())
}

fn unreachable(kind: ConnectorKind, detail: &str) -> (String, String) {
    (
        format!(
            "Noyce could not check which computer runs this {} bot: {detail}.",
            kind_label(kind)
        ),
        "Check this computer's internet connection; Noyce checks again every 15 seconds. A computer that was running the bot keeps running it meanwhile.".to_owned(),
    )
}

fn apply_answer(
    state: &mut LeaseState,
    holder: &str,
    kind: ConnectorKind,
    token: &str,
    action: &str,
    answer: Answer,
) -> Option<LeasePersistence> {
    let prev_epoch = state.epoch;
    let prev_other = state.other_host_id.clone();
    let was_active = state.role == Role::Active;
    match answer {
        Answer::Unreachable(detail) => {
            state.trouble = Some(unreachable(kind, &detail));
            if state.role == Role::Unknown && !state.takeover {
                state.role = match state.other_host_id.clone().filter(|h| h != holder) {
                    Some(other) => Role::Standby(other),
                    None => Role::Active,
                };
            }
            if state.takeover {
                state.takeover = false;
                state.epoch = state.epoch.saturating_add(1);
                state.role = Role::Active;
                state.other_host_id = None;
                state.took_over_at = Some(chrono::Utc::now());
                return Some(LeasePersistence {
                    primary_bot_host_id: Some(holder.to_owned()),
                    bot_lease_epoch: state.epoch,
                });
            }
            None
        }
        Answer::Lease(lease, granted) => {
            state.trouble = None;
            let lease_epoch = lease["epoch"].as_u64().unwrap_or(0);
            let stale_epoch = lease["stale_epoch"].as_bool().unwrap_or(false);
            let holder_str = lease["holder"].as_str().map(str::to_owned);
            let mine = holder_str.as_deref() == Some(holder);
            if lease_epoch > state.epoch {
                state.epoch = lease_epoch;
            }
            if action == "take" {
                let prev_name = match &state.role {
                    Role::Standby(name) | Role::Switching(name) => name.clone(),
                    _ => "another computer".to_owned(),
                };
                state.takeover = false;
                if state.epoch == 0 {
                    state.epoch = 1;
                }
                state.took_over_at = Some(chrono::Utc::now());
                if lease["previous"].is_null() {
                    state.role = Role::Active;
                    state.other_host_id = None;
                } else {
                    state.role = Role::Switching(prev_name);
                    state.switching_since = Some(Instant::now());
                    state.other_host_id = None;
                }
                return Some(LeasePersistence {
                    primary_bot_host_id: Some(holder.to_owned()),
                    bot_lease_epoch: state.epoch,
                });
            }
            if action == "read" {
                if holder_str.is_none() {
                    state.role = Role::Free;
                    state.other_host_id = None;
                } else if mine {
                    state.role = Role::Active;
                    state.other_host_id = None;
                } else {
                    state.role = Role::Standby(other_name(kind, token, &lease));
                    state.other_host_id = holder_str.clone();
                }
                let holder_changed = match &state.role {
                    Role::Active => prev_other.is_some() || !was_active,
                    _ => state.other_host_id != prev_other,
                };
                if state.epoch > prev_epoch || holder_changed {
                    return Some(LeasePersistence {
                        primary_bot_host_id: holder_str,
                        bot_lease_epoch: state.epoch,
                    });
                }
                return None;
            }
            if granted && mine && !stale_epoch {
                let waiting = !lease["previous"].is_null()
                    && state
                        .switching_since
                        .is_some_and(|since| since.elapsed() < HANDOFF_WAIT);
                state.role = match (&state.role, waiting) {
                    (Role::Switching(name), true) => Role::Switching(name.clone()),
                    _ => Role::Active,
                };
                state.other_host_id = None;
                if !was_active || prev_other.is_some() || state.epoch > prev_epoch {
                    return Some(LeasePersistence {
                        primary_bot_host_id: Some(holder.to_owned()),
                        bot_lease_epoch: state.epoch,
                    });
                }
                None
            } else {
                if holder_str.is_none() {
                    state.role = Role::Free;
                    state.other_host_id = None;
                } else {
                    state.role = Role::Standby(other_name(kind, token, &lease));
                    state.other_host_id = holder_str.clone();
                }
                if state.epoch > prev_epoch || state.other_host_id != prev_other {
                    return Some(LeasePersistence {
                        primary_bot_host_id: holder_str,
                        bot_lease_epoch: state.epoch,
                    });
                }
                None
            }
        }
    }
}

/// Checks, renews, or takes over the lease for `(profile_id, kind)` and persists any update.
pub(crate) async fn tick(
    db: Option<&Arc<Mutex<Database>>>,
    client: &reqwest::Client,
    api: &str,
    home: &std::path::Path,
    profile_id: &str,
    kind: ConnectorKind,
    token: &str,
) {
    let holder = host_id(home);
    let already_seeded = with(profile_id, kind, |state| state.seeded_from_db);
    let seed = if !already_seeded && let Some(db) = db {
        db.lock()
            .await
            .get_profile(profile_id)
            .ok()
            .flatten()
            .map(|p| (p.bot_lease_epoch, p.primary_bot_host_id))
    } else {
        None
    };

    let (action, send_epoch) = with(profile_id, kind, |state| {
        if !state.seeded_from_db {
            state.seeded_from_db = true;
            if let Some((db_epoch, db_primary)) = seed {
                if db_epoch > state.epoch {
                    state.epoch = db_epoch;
                }
                if let Some(other) = db_primary.filter(|h| h != &holder) {
                    state.other_host_id = Some(other);
                }
            }
        }
        let action = if state.takeover {
            "take"
        } else {
            match &state.role {
                Role::Unknown if state.other_host_id.is_some() => "read",
                Role::Unknown | Role::Active | Role::Switching(_) => "renew",
                Role::Standby(_) | Role::Free => "read",
            }
        };
        (action, state.epoch)
    });

    let key = lease_key(kind, token);
    let label = seal(kind, token, &machine_name());
    let answer = ask(client, api, &key, action, &holder, &label, send_epoch).await;
    let persist = with(profile_id, kind, |state| {
        apply_answer(state, &holder, kind, token, action, answer)
    });
    if let (Some(persist), Some(db)) = (persist, db)
        && let Err(error) = db.lock().await.update_profile_bot_lease(
            profile_id,
            persist.primary_bot_host_id.as_deref(),
            persist.bot_lease_epoch,
        )
    {
        tracing::warn!("profile bot lease update failed: {error}");
    }
}

/// Releases `(profile_id, kind)`'s lease on the relay and resets local state. Best effort.
pub(crate) async fn release(
    client: &reqwest::Client,
    api: &str,
    home: &std::path::Path,
    profile_id: &str,
    kind: ConnectorKind,
    token: &str,
) {
    let _ = ask(
        client,
        api,
        &lease_key(kind, token),
        "release",
        &host_id(home),
        "",
        0,
    )
    .await;
    reset(profile_id, kind);
}

/// Forces `(profile_id, kind)`'s in-memory role in unit tests.
#[cfg(test)]
pub(crate) fn set_role(profile_id: &str, kind: ConnectorKind, role: Role) {
    with(profile_id, kind, |state| {
        state.role = role;
        state.seeded_from_db = true;
    });
}

/// Seeds `(profile_id, kind)` for tests targeting legacy default Discord paths.
#[cfg(test)]
pub(crate) fn reset_default_discord_for_role(role: Role) {
    with(DEFAULT_PROFILE_ID, ConnectorKind::Discord, |state| {
        *state = LeaseState {
            role,
            ..LeaseState::default()
        };
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        Router, extract::Path as AxumPath, extract::State, http::StatusCode, routing::post,
    };
    use noyce_core::profiles::Profile;

    use crate::bot_inbound::tests::SERIAL as TEST_SERIAL;

    #[derive(Clone)]
    struct StateSnapshot {
        role: Role,
        epoch: u64,
        other_host_id: Option<String>,
        takeover: bool,
        seeded_from_db: bool,
    }

    fn capture_state(profile_id: &str, kind: ConnectorKind) -> StateSnapshot {
        with(profile_id, kind, |s| StateSnapshot {
            role: s.role.clone(),
            epoch: s.epoch,
            other_host_id: s.other_host_id.clone(),
            takeover: s.takeover,
            seeded_from_db: s.seeded_from_db,
        })
    }

    fn restore_state(profile_id: &str, kind: ConnectorKind, snap: StateSnapshot) {
        with(profile_id, kind, |s| {
            s.role = snap.role;
            s.epoch = snap.epoch;
            s.other_host_id = snap.other_host_id;
            s.takeover = snap.takeover;
            s.seeded_from_db = snap.seeded_from_db;
            s.switching_since = None;
            s.trouble = None;
        });
    }

    fn work_profile(id: &str, host: Option<&str>, epoch: u64) -> Profile {
        let mut profile = Profile::default_personal("2026-12-13T00:00:00Z");
        profile.id = id.to_owned();
        profile.name = "Work".to_owned();
        profile.is_default = false;
        profile.primary_bot_host_id = host.map(str::to_owned);
        profile.bot_lease_epoch = epoch;
        profile
    }

    #[derive(Default)]
    struct MockLeaseEntry {
        holder: Option<String>,
        label: Option<String>,
        previous: Option<String>,
        epoch: u64,
        active: bool,
    }

    #[derive(Default)]
    struct MockRelay {
        entries: StdMutex<HashMap<String, MockLeaseEntry>>,
        actions: StdMutex<Vec<(String, String, Option<u64>)>>,
    }

    async fn spawn_mock_relay(state: Arc<MockRelay>) -> String {
        let app = Router::new()
            .route(
                "/lease/{key}",
                post(
                    |State(state): State<Arc<MockRelay>>,
                     AxumPath(key): AxumPath<String>,
                     axum::Json(body): axum::Json<Value>| async move {
                        let action = body["action"].as_str().unwrap_or_default().to_owned();
                        let holder = body["holder"].as_str().unwrap_or_default().to_owned();
                        let label = body["label"].as_str().unwrap_or_default().to_owned();
                        let req_epoch = body["epoch"].as_u64();
                        state.actions.lock().expect("actions").push((
                            key.clone(),
                            action.clone(),
                            req_epoch,
                        ));

                        let mut map = state.entries.lock().expect("entries");
                        let entry = map.entry(key).or_default();
                        let active_holder = entry.active.then(|| entry.holder.clone()).flatten();

                        let view = |e: &MockLeaseEntry, stale: bool| {
                            let h = e.active.then(|| e.holder.clone()).flatten();
                            let l = e.active.then(|| e.label.clone()).flatten();
                            let mut v = json!({
                                "holder": h,
                                "label": l,
                                "previous": e.previous,
                                "epoch": e.epoch,
                            });
                            if stale {
                                v["stale_epoch"] = json!(true);
                            }
                            v
                        };

                        match action.as_str() {
                            "read" => (StatusCode::OK, axum::Json(view(entry, false))),
                            "renew" => {
                                if let Some(req) = req_epoch
                                    && req < entry.epoch
                                {
                                    if entry.previous.as_deref() == Some(holder.as_str()) {
                                        entry.previous = None;
                                    }
                                    return (StatusCode::CONFLICT, axum::Json(view(entry, true)));
                                }
                                if let Some(curr) = active_holder.as_deref()
                                    && curr != holder
                                {
                                    if entry.previous.as_deref() == Some(holder.as_str()) {
                                        entry.previous = None;
                                    }
                                    return (StatusCode::CONFLICT, axum::Json(view(entry, false)));
                                }
                                entry.epoch = entry.epoch.max(req_epoch.unwrap_or(0)).max(1);
                                entry.holder = Some(holder);
                                entry.label = Some(label);
                                entry.active = true;
                                (StatusCode::OK, axum::Json(view(entry, false)))
                            }
                            "take" => {
                                entry.previous = active_holder.filter(|h| h != &holder);
                                entry.epoch = entry.epoch.max(req_epoch.unwrap_or(0)) + 1;
                                entry.holder = Some(holder);
                                entry.label = Some(label);
                                entry.active = true;
                                (StatusCode::OK, axum::Json(view(entry, false)))
                            }
                            _ => (StatusCode::BAD_REQUEST, axum::Json(json!({}))),
                        }
                    },
                ),
            )
            .with_state(state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        tokio::spawn(async move { axum::serve(listener, app).await.expect("serve") });
        format!("http://{addr}")
    }

    #[test]
    fn apply_answer_state_machine_covers_fresh_claim_unreachable_boot_take_and_stale_epoch() {
        // 1. Fresh renew claim -> Active + persist holder & epoch 1.
        let mut s = LeaseState::default();
        let p = apply_answer(
            &mut s,
            "host-a",
            ConnectorKind::Slack,
            "tok",
            "renew",
            Answer::Lease(
                json!({"holder": "host-a", "previous": null, "epoch": 1}),
                true,
            ),
        )
        .expect("persist");
        assert_eq!(s.role, Role::Active);
        assert_eq!(p.primary_bot_host_id.as_deref(), Some("host-a"));
        assert_eq!(p.bot_lease_epoch, 1);

        // 2. Non-primary boot receiving Unreachable stays Standby (never auto-steals).
        let mut secondary = LeaseState {
            other_host_id: Some("oracle-vm".to_owned()),
            seeded_from_db: true,
            ..LeaseState::default()
        };
        let p2 = apply_answer(
            &mut secondary,
            "laptop-b",
            ConnectorKind::Linear,
            "tok",
            "read",
            Answer::Unreachable("timeout".to_owned()),
        );
        assert!(p2.is_none());
        assert_eq!(secondary.role, Role::Standby("oracle-vm".to_owned()));

        // 3. Explicit take from Standby("Oracle VM") captures prior holder name (not self).
        let mut taking = LeaseState {
            role: Role::Standby("Oracle VM".to_owned()),
            other_host_id: Some("oracle-vm".to_owned()),
            epoch: 1,
            takeover: true,
            ..LeaseState::default()
        };
        let self_sealed = seal(ConnectorKind::Slack, "tok", &machine_name());
        let p3 = apply_answer(
            &mut taking,
            "laptop-b",
            ConnectorKind::Slack,
            "tok",
            "take",
            Answer::Lease(
                json!({"holder": "laptop-b", "label": self_sealed, "previous": "oracle-vm", "epoch": 2}),
                true,
            ),
        )
        .expect("persist take");
        assert_eq!(taking.role, Role::Switching("Oracle VM".to_owned()));
        assert_eq!(taking.epoch, 2);
        assert!(taking.took_over_at.is_some());
        assert_eq!(p3.primary_bot_host_id.as_deref(), Some("laptop-b"));
        assert_eq!(p3.bot_lease_epoch, 2);

        // 4. Stale-epoch 409 after lease expiry drops Active -> Free and bumps epoch.
        let mut stale = LeaseState {
            role: Role::Active,
            epoch: 1,
            ..LeaseState::default()
        };
        let p4 = apply_answer(
            &mut stale,
            "oracle-vm",
            ConnectorKind::Slack,
            "tok",
            "renew",
            Answer::Lease(
                json!({"holder": null, "previous": null, "epoch": 2, "stale_epoch": true}),
                false,
            ),
        )
        .expect("persist stale yield");
        assert_eq!(stale.role, Role::Free);
        assert_eq!(stale.epoch, 2);
        assert_eq!(p4.primary_bot_host_id, None);
        assert_eq!(p4.bot_lease_epoch, 2);
    }

    #[tokio::test]
    async fn epoch_aware_mock_relay_prevents_stale_reconnect_split_brain_and_isolates_profiles() {
        let _serial = TEST_SERIAL.lock().await;
        reset_profile("work");
        reset_profile("default");

        let home_a = tempfile::tempdir().expect("home a");
        let home_b = tempfile::tempdir().expect("home b");
        let hid_a = host_id(home_a.path());
        let hid_b = host_id(home_b.path());
        assert_ne!(hid_a, hid_b);

        let db_a = Arc::new(Mutex::new(Database::open_in_memory().expect("db a")));
        db_a.lock()
            .await
            .save_profile(&work_profile("work", None, 0))
            .expect("save work a");
        let db_b = Arc::new(Mutex::new(Database::open_in_memory().expect("db b")));

        let relay = Arc::new(MockRelay::default());
        let api = spawn_mock_relay(relay.clone()).await;
        let client = crate::bot_inbound::http();

        // Host A claims Slack + Linear for `work` and Slack for `default`.
        tick(
            Some(&db_a),
            &client,
            &api,
            home_a.path(),
            "work",
            ConnectorKind::Slack,
            "xapp-work",
        )
        .await;
        tick(
            Some(&db_a),
            &client,
            &api,
            home_a.path(),
            "work",
            ConnectorKind::Linear,
            "lin-work",
        )
        .await;
        tick(
            Some(&db_a),
            &client,
            &api,
            home_a.path(),
            "default",
            ConnectorKind::Slack,
            "xapp-personal",
        )
        .await;

        assert!(active("work", ConnectorKind::Slack));
        assert!(active("work", ConnectorKind::Linear));
        assert!(active("default", ConnectorKind::Slack));
        assert!(may_reply("work", ConnectorKind::Slack));
        assert!(may_reply("work", ConnectorKind::Linear));
        {
            let p = db_a
                .lock()
                .await
                .get_profile("work")
                .expect("get")
                .expect("work");
            assert_eq!(p.primary_bot_host_id.as_deref(), Some(hid_a.as_str()));
            assert_eq!(p.bot_lease_epoch, 1);
            db_b.lock().await.save_profile(&p).expect("seed db b");
        }
        let host_a_work_slack = capture_state("work", ConnectorKind::Slack);

        // Boot Host B from DB holding primary = Host A, epoch = 1: first tick reads, never steals.
        reset_profile("work");
        relay.actions.lock().expect("actions").clear();
        tick(
            Some(&db_b),
            &client,
            &api,
            home_b.path(),
            "work",
            ConnectorKind::Slack,
            "xapp-work",
        )
        .await;
        tick(
            Some(&db_b),
            &client,
            &api,
            home_b.path(),
            "work",
            ConnectorKind::Linear,
            "lin-work",
        )
        .await;
        assert!(!active("work", ConnectorKind::Slack));
        assert!(!active("work", ConnectorKind::Linear));
        assert!(!may_reply("work", ConnectorKind::Slack));
        let actions_boot = relay.actions.lock().expect("actions").clone();
        assert_eq!(actions_boot[0].1, "read");
        assert_eq!(actions_boot[1].1, "read");

        // Host B takes over `work`: relay bumps epoch to 2 and Host B persists it.
        request_profile_takeover("work", None);
        tick(
            Some(&db_b),
            &client,
            &api,
            home_b.path(),
            "work",
            ConnectorKind::Slack,
            "xapp-work",
        )
        .await;
        tick(
            Some(&db_b),
            &client,
            &api,
            home_b.path(),
            "work",
            ConnectorKind::Linear,
            "lin-work",
        )
        .await;
        assert_eq!(
            snapshot("work", ConnectorKind::Slack)["role"],
            json!("switching")
        );
        assert_eq!(snapshot("work", ConnectorKind::Slack)["epoch"], json!(2));
        assert_eq!(snapshot("work", ConnectorKind::Linear)["epoch"], json!(2));
        {
            let p = db_b
                .lock()
                .await
                .get_profile("work")
                .expect("get")
                .expect("work");
            assert_eq!(p.primary_bot_host_id.as_deref(), Some(hid_b.as_str()));
            assert_eq!(p.bot_lease_epoch, 2);
        }

        // Expire active lease holder on relay while keeping epoch = 2.
        {
            let slack_key = lease_key(ConnectorKind::Slack, "xapp-work");
            let mut entries = relay.entries.lock().expect("entries");
            let e = entries.get_mut(&slack_key).expect("slack entry");
            e.active = false;
            e.previous = None;
        }

        // Host A reconnects carrying stale state (Active, epoch = 1): gets 409, yields, persists 2.
        restore_state("work", ConnectorKind::Slack, host_a_work_slack);
        relay.actions.lock().expect("actions").clear();
        tick(
            Some(&db_a),
            &client,
            &api,
            home_a.path(),
            "work",
            ConnectorKind::Slack,
            "xapp-work",
        )
        .await;
        assert!(!active("work", ConnectorKind::Slack));
        assert!(!may_reply("work", ConnectorKind::Slack));
        assert_eq!(
            db_a.lock()
                .await
                .get_profile("work")
                .expect("get")
                .expect("work")
                .bot_lease_epoch,
            2
        );

        // Next Host A tick must read (not reclaim the expired lease).
        tick(
            Some(&db_a),
            &client,
            &api,
            home_a.path(),
            "work",
            ConnectorKind::Slack,
            "xapp-work",
        )
        .await;
        let recorded = relay.actions.lock().expect("actions").clone();
        assert_eq!(recorded[0].1, "renew");
        assert_eq!(recorded[0].2, Some(1));
        assert_eq!(recorded[1].1, "read");
        assert!(!active("work", ConnectorKind::Slack));
        assert!(!may_reply("work", ConnectorKind::Slack));

        // Concurrently, `default` Slack lease stayed Active and isolated from `work`.
        tick(
            Some(&db_a),
            &client,
            &api,
            home_a.path(),
            "default",
            ConnectorKind::Slack,
            "xapp-personal",
        )
        .await;
        assert!(active("default", ConnectorKind::Slack));
        assert!(may_reply("default", ConnectorKind::Slack));
        assert_ne!(
            profile_snapshot(&*db_a.lock().await, home_a.path(), "work")["bot_lease_epoch"],
            json!(0)
        );

        reset_profile("work");
        reset_profile("default");
    }
}

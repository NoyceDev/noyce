//! One computer per Discord bot. Two computers on one token would both answer every request, so
//! they share a lease kept by the Noyce relay. The relay sees only an HMAC of the token (only
//! someone with the token can find or change the lease), a random ID for this computer, and its
//! name sealed with a key also derived from the token. The token, the bot's ID and the computer's
//! name never leave this computer.
//!
//! The active computer renews the lease every 15 seconds. "Use on this machine" takes it over;
//! the other computer stops on its next renewal and only then does this one start, so the two
//! never answer at once. If the relay cannot be reached, a computer that was running keeps
//! running, and one that was standing by keeps standing by.

use aes_gcm::aead::Aead;
use aes_gcm::{Aes256Gcm, Nonce};
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Value, json};
use sha2::Sha256;
use std::sync::{Mutex as StdMutex, PoisonError};
use std::time::{Duration, Instant};

/// How often the lease is renewed or checked.
pub(crate) const RENEW_EVERY: Duration = Duration::from_secs(15);
/// Longest a takeover waits for the other computer to stop.
const HANDOFF_WAIT: Duration = Duration::from_secs(45);

/// Where this computer stands for the bot.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum Role {
    /// Not checked yet.
    #[default]
    Unknown,
    /// This computer runs the bot.
    Active,
    /// Another computer runs the bot (its name, when it could be read).
    Standby(String),
    /// No computer runs the bot, and this one was standing by.
    Free,
    /// Taking over: waiting for the other computer to stop.
    Switching(String),
}

#[derive(Debug, Default)]
struct State {
    role: Role,
    /// The relay could not be reached on the last check: `(message, recovery)`.
    trouble: Option<(String, String)>,
    takeover: bool,
    switching_since: Option<Instant>,
    /// When this computer last became active through a takeover; catch-up starts there so it
    /// never answers what the other computer already did.
    took_over_at: Option<chrono::DateTime<chrono::Utc>>,
}

static STATE: StdMutex<Option<State>> = StdMutex::new(None);

fn with<T>(f: impl FnOnce(&mut State) -> T) -> T {
    let mut guard = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    f(guard.get_or_insert_with(State::default))
}

/// Whether this computer may answer for the Discord bot.
pub(crate) fn active() -> bool {
    with(|state| state.role == Role::Active)
}

/// When this computer took the bot over from another, if it did.
pub(crate) fn took_over_at() -> Option<chrono::DateTime<chrono::Utc>> {
    with(|state| state.took_over_at)
}

/// Asks to run the bot here; the next check takes the lease.
pub(crate) fn request_takeover() {
    with(|state| state.takeover = true);
}

/// Whether a takeover waits to be sent, so the next loop does it at once.
pub(crate) fn takeover_pending() -> bool {
    with(|state| state.takeover)
}

/// Forgets everything, when the token is removed or replaced.
pub(crate) fn reset() {
    with(|state| *state = State::default());
}

/// This computer's display name.
pub(crate) fn machine_name() -> String {
    let name = noyce_platform::hostname();
    if name.trim().is_empty() {
        "this computer".to_owned()
    } else {
        name
    }
}

/// What Settings shows.
pub(crate) fn snapshot() -> Value {
    with(|state| {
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
            "message": state.trouble.as_ref().map(|t| t.0.clone()),
            "recovery": state.trouble.as_ref().map(|t| t.1.clone()),
        })
    })
}

fn mac(token: &str, purpose: &[u8]) -> [u8; 32] {
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(token.trim().as_bytes()) else {
        return [0; 32];
    };
    mac.update(purpose);
    mac.finalize().into_bytes().into()
}

/// The lease key: an HMAC of the token, so the relay never sees the token or the bot's ID.
pub(crate) fn lease_key(token: &str) -> String {
    crate::remote_trust::hex(&mac(token, b"noyce discord lease v1"))
}

/// Seals this computer's name so only computers with the token can read it.
pub(crate) fn seal(token: &str, name: &str) -> String {
    let key = mac(token, b"noyce discord label v1");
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

/// Opens a name sealed by [`seal`]; `None` when it was sealed with another token.
pub(crate) fn open(token: &str, sealed: &str) -> Option<String> {
    let bytes = unhex(sealed)?;
    let (nonce, body) = bytes.split_at_checked(12)?;
    let nonce: [u8; 12] = nonce.try_into().ok()?;
    let cipher = Aes256Gcm::new_from_slice(&mac(token, b"noyce discord label v1")).ok()?;
    let plain = cipher.decrypt(&Nonce::from(nonce), body).ok()?;
    String::from_utf8(plain).ok()
}

/// This computer's random lease ID, kept in the Noyce folder so a restart keeps the lease.
pub(crate) fn machine_id(home: &std::path::Path) -> String {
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
    if let Err(error) = std::fs::write(&path, &id) {
        tracing::warn!("discord machine id not saved: {error}");
    }
    id
}

/// The relay's lease address, from the Remote relay address.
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

enum Answer {
    /// The lease, and whether the action was granted.
    Lease(Value, bool),
    /// The relay could not be asked.
    Unreachable(String),
}

async fn ask(
    client: &reqwest::Client,
    api: &str,
    key: &str,
    action: &str,
    holder: &str,
    label: &str,
) -> Answer {
    let url = format!("{}/lease/{key}", api.trim_end_matches('/'));
    let body = json!({"action": action, "holder": holder, "label": label});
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

fn other_name(token: &str, lease: &Value) -> String {
    lease["label"]
        .as_str()
        .and_then(|label| open(token, label))
        .unwrap_or_else(|| "another computer".to_owned())
}

fn unreachable(detail: &str) -> (String, String) {
    (
        format!("Noyce could not check which computer runs this Discord bot: {detail}."),
        "Check this computer's internet connection; Noyce checks again every 15 seconds. A computer that was running the bot keeps running it meanwhile.".to_owned(),
    )
}

/// One check: claim, renew, take over or just look, and update the role.
pub(crate) async fn tick(client: &reqwest::Client, api: &str, home: &std::path::Path, token: &str) {
    let key = lease_key(token);
    let holder = machine_id(home);
    let label = seal(token, &machine_name());
    let (role, takeover) = with(|state| (state.role.clone(), state.takeover));
    let action = match (&role, takeover) {
        (_, true) => "take",
        (Role::Unknown | Role::Active, false) => "renew",
        (Role::Switching(_), false) => "renew",
        (Role::Standby(_) | Role::Free, false) => "read",
    };
    let answer = ask(client, api, &key, action, &holder, &label).await;
    with(|state| {
        let lease = match answer {
            Answer::Unreachable(detail) => {
                state.trouble = Some(unreachable(&detail));
                // Not knowing is not a reason to stop or start: a computer that has never
                // seen another keeps the bot running here.
                if state.role == Role::Unknown {
                    state.role = Role::Active;
                }
                if state.takeover {
                    state.takeover = false;
                    state.role = Role::Active;
                    state.took_over_at = Some(chrono::Utc::now());
                }
                return;
            }
            Answer::Lease(lease, granted) => (lease, granted),
        };
        state.trouble = None;
        let (lease, granted) = lease;
        let mine = lease["holder"].as_str() == Some(holder.as_str());
        if action == "take" {
            state.takeover = false;
            if lease["previous"].is_null() {
                state.role = Role::Active;
            } else {
                state.role = Role::Switching(other_name(token, &lease));
                state.switching_since = Some(Instant::now());
            }
            state.took_over_at = Some(chrono::Utc::now());
            return;
        }
        if action == "read" {
            state.role = if lease["holder"].is_null() {
                Role::Free
            } else if mine {
                Role::Active
            } else {
                Role::Standby(other_name(token, &lease))
            };
            return;
        }
        if granted && mine {
            let waiting = !lease["previous"].is_null()
                && state
                    .switching_since
                    .is_some_and(|since| since.elapsed() < HANDOFF_WAIT);
            state.role = match (&state.role, waiting) {
                (Role::Switching(name), true) => Role::Switching(name.clone()),
                _ => Role::Active,
            };
        } else {
            state.role = Role::Standby(other_name(token, &lease));
        }
    });
}

/// Gives the lease up, when the token is removed. Best effort.
pub(crate) async fn release(
    client: &reqwest::Client,
    api: &str,
    home: &std::path::Path,
    token: &str,
) {
    let _ = ask(
        client,
        api,
        &lease_key(token),
        "release",
        &machine_id(home),
        "",
    )
    .await;
    reset();
}

/// Puts this computer in a role directly, for tests that are not about the lease.
#[cfg(test)]
pub(crate) fn set_role(role: Role) {
    with(|state| state.role = role);
}

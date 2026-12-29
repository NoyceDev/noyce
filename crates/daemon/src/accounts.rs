//! Signed-in account per quota origin (ADR 0060 amendment: per-account limits).
//!
//! Limits belong to the account that is signed in, and a WSL distro can hold a different account
//! than Windows. This resolves which account an origin (`""` for the host, `wsl:<distro>`) uses
//! for a provider. Only account ids and the email are kept, in memory; tokens are never kept,
//! logged or sent. An account that cannot be read stays separate: two are never merged on a guess.

use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const TTL: Duration = Duration::from_secs(60);

/// The account a quota origin is signed in as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Account {
    /// Merge key: the account id, else the lowercase email, else the origin (`local` for the host).
    pub(crate) key: String,
    /// Display label: the email when known, else where the account lives.
    pub(crate) label: String,
}

type CacheEntry = (String, String, Instant, Account);

static CACHE: Mutex<Vec<CacheEntry>> = Mutex::new(Vec::new());

/// `(provider, ssh:<address>)` to the account its last reading there was for.
static SSH: Mutex<BTreeMap<(String, String), Account>> = Mutex::new(BTreeMap::new());

pub(crate) fn note_ssh(provider: &str, origin: &str, who: &Identity) {
    SSH.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(
            (provider.to_owned(), origin.to_owned()),
            account_of(who, origin),
        );
}

/// Builds an [`Account`] from an optional email and the origin it was read at.
pub(crate) fn account_from(email: Option<&str>, origin: &str) -> Account {
    let email = email.map(str::trim).filter(|e| !e.is_empty());
    let place = || match origin.strip_prefix("wsl:") {
        Some(distro) => noyce_core::wsl::distro_label(distro),
        None => origin.strip_prefix("ssh:").map_or_else(
            || "This computer".to_owned(),
            |address| format!("SSH: {address}"),
        ),
    };
    Account {
        key: email.map_or_else(
            || {
                if origin.is_empty() {
                    "local".to_owned()
                } else {
                    origin.to_owned()
                }
            },
            str::to_lowercase,
        ),
        label: email.map_or_else(place, str::to_owned),
    }
}

/// [`account_from`], keyed by the account's own id when the agent records one: one email can hold
/// a personal plan and a team seat, each with its own limits.
fn account_of(who: &Identity, origin: &str) -> Account {
    let mut account = account_from(who.email.as_deref(), origin);
    if let Some(id) = &who.id {
        account.key.clone_from(id);
    }
    account
}

/// Account signed in for `provider` at `origin`, cached for about a minute. Only running distros
/// are read; a stopped WSL distro keeps its last known account, and one never seen falls back to
/// its origin. Does blocking file IO: call from a blocking thread.
pub(crate) fn account_for(provider: &str, origin: &str) -> Account {
    if origin.starts_with("ssh:") {
        // Known from the last reading there; a machine is never asked from here.
        let accounts = SSH
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        return accounts
            .get(&(provider.to_owned(), origin.to_owned()))
            .cloned()
            .unwrap_or_else(|| account_from(None, origin));
    }
    if let Ok(cache) = CACHE.lock()
        && let Some((_, _, at, account)) = cache
            .iter()
            .find(|(p, o, _, _)| p == provider && o == origin)
        && at.elapsed() < TTL
    {
        return account.clone();
    }
    let who = read_identity(provider, origin);
    let mut account = account_of(&who, origin);
    if who == Identity::default()
        && origin.starts_with("wsl:")
        && let Ok(cache) = CACHE.lock()
        && let Some((_, _, _, last)) = cache
            .iter()
            .find(|(p, o, _, _)| p == provider && o == origin)
    {
        // A stopped distro cannot be read; keep the last known account rather than flipping
        // the label to the bare distro name.
        account = last.clone();
    }
    if let Ok(mut cache) = CACHE.lock() {
        cache.retain(|(p, o, _, _)| !(p == provider && o == origin));
        cache.push((
            provider.to_owned(),
            origin.to_owned(),
            Instant::now(),
            account.clone(),
        ));
    }
    account
}

/// Who is signed in: an id no other account shares (account plus organization or user) and the
/// email. Either is `None` when the agent does not record it.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Identity {
    pub(crate) id: Option<String>,
    pub(crate) email: Option<String>,
}

/// Who is signed in on this computer.
pub(crate) fn identity_here(provider: &str) -> Identity {
    read_identity(provider, "")
}

fn read_identity(provider: &str, origin: &str) -> Identity {
    let home = match origin.strip_prefix("wsl:") {
        None if origin.is_empty() => None,
        Some(distro)
            if noyce_platform::wsl::running_distros()
                .iter()
                .any(|running| running.eq_ignore_ascii_case(distro)) =>
        {
            let Some(home) = crate::onboarding::wsl_home(distro) else {
                return Identity::default();
            };
            Some(home)
        }
        _ => return Identity::default(),
    };
    match provider {
        "claude-code" | "claude" => {
            let config = home
                .is_none()
                .then(|| noyce_core::env::user_dir("CLAUDE_CONFIG_DIR"))
                .flatten();
            let home = home.unwrap_or_else(noyce_platform::user_home_dir);
            claude_identity(&noyce_core::integration::claude_user_config_path(
                config.as_deref(),
                &home,
            ))
        }
        "codex" => {
            let dir =
                home.map_or_else(crate::vendor_limits::codex_home, |home| home.join(".codex"));
            std::fs::read(dir.join("auth.json"))
                .map_or_else(|_| Identity::default(), |auth| codex_identity(&auth))
        }
        "antigravity" => Identity {
            id: None,
            email: match home {
                Some(home) => crate::agy_usage::cli_email(&home.join(".gemini")),
                None => crate::agy_usage::host_email(&crate::vendor_limits::gemini_home()),
            },
        },
        _ => Identity::default(),
    }
}

fn claude_identity(profile: &Path) -> Identity {
    let Ok(bytes) = std::fs::read(profile) else {
        return Identity::default();
    };
    Identity {
        id: crate::credential_sync::account_of("claude-code", b"", Some(&bytes)),
        email: serde_json::from_slice::<Value>(&bytes)
            .ok()
            .and_then(|file| text(file.pointer("/oauthAccount/emailAddress"))),
    }
}

/// Codex names its account only in `auth.json`; the ids and email are taken, the tokens dropped.
pub(crate) fn codex_identity(auth: &[u8]) -> Identity {
    Identity {
        id: crate::credential_sync::account_of("codex", auth, None),
        email: serde_json::from_slice::<Value>(auth)
            .ok()
            .and_then(|file| crate::credential_sync::codex_claims(&file))
            .and_then(|claims| text(claims.get("email"))),
    }
}

fn text(value: Option<&Value>) -> Option<String> {
    value.and_then(Value::as_str).map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_homes_signed_in_to_one_account_share_a_key_and_others_do_not() {
        // Header and signature are junk; the claims are {"sub":"u1"|"u2","email":"Dev@x.com"}.
        let home = |account: &str, claims: &str| {
            let auth = serde_json::json!({"tokens": {"account_id": account,
                "access_token": "SECRET", "id_token": format!("e30.{claims}.sig")}});
            codex_identity(auth.to_string().as_bytes())
        };
        let u1 = "eyJzdWIiOiJ1MSIsImVtYWlsIjoiRGV2QHguY29tIn0";
        let u2 = "eyJzdWIiOiJ1MiIsImVtYWlsIjoiRGV2QHguY29tIn0";
        let host = account_of(&home("acct", u1), "");
        let distro = account_of(&home("acct", u1), "wsl:Ubuntu");
        assert_eq!(host, distro);
        assert_eq!(host.label, "Dev@x.com");
        assert!(!format!("{host:?}").contains("SECRET"));
        for (account, claims) in [("other", u1), ("acct", u2)] {
            assert_ne!(
                host.key,
                account_of(&home(account, claims), "wsl:Ubuntu").key
            );
        }
        assert_eq!(codex_identity(b""), Identity::default());
    }

    #[test]
    fn one_claude_email_in_two_organizations_is_two_accounts() {
        let dir = tempfile::tempdir().expect("dir");
        let key = |org: &str| {
            let path = dir.path().join(".claude.json");
            std::fs::write(
                &path,
                serde_json::json!({"oauthAccount": {"accountUuid": "a", "organizationUuid": org,
                    "emailAddress": "dev@x.com"}})
                .to_string(),
            )
            .expect("profile");
            let account = account_of(&claude_identity(&path), "");
            assert_eq!(account.label, "dev@x.com");
            account.key
        };
        assert_eq!(key("team"), key("team"));
        assert_ne!(key("team"), key("personal"));
    }

    #[test]
    fn key_is_lowercase_email_or_origin_and_label_is_readable() {
        let a = account_from(Some("Dev@Example.com"), "");
        assert_eq!(
            (a.key.as_str(), a.label.as_str()),
            ("dev@example.com", "Dev@Example.com")
        );
        let b = account_from(None, "");
        assert_eq!(
            (b.key.as_str(), b.label.as_str()),
            ("local", "This computer")
        );
        let c = account_from(None, "wsl:Ubuntu");
        assert_eq!(
            (c.key.as_str(), c.label.as_str()),
            ("wsl:Ubuntu", "WSL: Ubuntu")
        );
        assert_eq!(account_from(Some(" "), "wsl:Ubuntu").key, "wsl:Ubuntu");
    }
}

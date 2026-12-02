//! Signed-in account per quota origin (ADR 0060 amendment: per-account limits).
//!
//! Limits belong to the account that is signed in, and a WSL distro can hold a different account
//! than Windows. This resolves which account an origin (`""` for the host, `wsl:<distro>`) uses
//! for a provider, reading only the non-secret email field and never a token.

use std::sync::Mutex;
use std::time::{Duration, Instant};

const TTL: Duration = Duration::from_secs(60);

/// The account a quota origin is signed in as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Account {
    /// Merge key: lowercase email when known, else the origin (`local` for the host).
    pub(crate) key: String,
    /// Display label: the email when known, else where the account lives.
    pub(crate) label: String,
}

type CacheEntry = (String, String, Instant, Account);

static CACHE: Mutex<Vec<CacheEntry>> = Mutex::new(Vec::new());

/// Builds an [`Account`] from an optional email and the origin it was read at.
pub(crate) fn account_from(email: Option<&str>, origin: &str) -> Account {
    let email = email.map(str::trim).filter(|e| !e.is_empty());
    let place = || match origin.strip_prefix("wsl:") {
        Some(distro) => gnomcode_core::wsl::distro_label(distro),
        None => "This computer".to_owned(),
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

/// Account signed in for `provider` at `origin`, cached for about a minute. Only running distros
/// are read; a stopped WSL distro keeps its last known account, and one never seen falls back to
/// its origin. Does blocking file IO: call from a blocking thread.
pub(crate) fn account_for(provider: &str, origin: &str) -> Account {
    if let Ok(cache) = CACHE.lock()
        && let Some((_, _, at, account)) = cache
            .iter()
            .find(|(p, o, _, _)| p == provider && o == origin)
        && at.elapsed() < TTL
    {
        return account.clone();
    }
    let email = read_email(provider, origin);
    let mut account = account_from(email.as_deref(), origin);
    if email.is_none()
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

/// Email of the signed-in account, when the CLI records one in a non-secret field. Codex and
/// Antigravity keep none outside their credential files, so they resolve to no email.
fn read_email(provider: &str, origin: &str) -> Option<String> {
    if provider != "claude-code" && provider != "claude" {
        return None;
    }
    match origin.strip_prefix("wsl:") {
        None if origin.is_empty() => crate::onboarding::claude_account_at(
            &crate::vendor_limits::claude_config_dir(),
            &gnomcode_platform::user_home_dir(),
        ),
        None => None,
        Some(distro) => {
            if !gnomcode_platform::wsl::running_distros()
                .iter()
                .any(|running| running.eq_ignore_ascii_case(distro))
            {
                return None;
            }
            let home = crate::onboarding::wsl_home(distro)?;
            crate::onboarding::claude_account_at(&home.join(".claude"), &home)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::account_from;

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

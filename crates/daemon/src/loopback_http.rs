//! Test-only escape that lets the account clients talk plain http to a local Supabase.
//!
//! Production keeps `https_only(true)`. The escape needs both `NOYCE_TEST_ALLOW_LOOPBACK_HTTP=1`
//! and a service URL whose host is loopback, and it exists only in debug and test builds: a
//! release binary always enforces HTTPS, whatever the environment says.

/// Environment switch for the test escape; any value other than `1` leaves HTTPS enforced.
const SWITCH: &str = "NOYCE_TEST_ALLOW_LOOPBACK_HTTP";

fn host_of(url: &str) -> Option<&str> {
    let rest = url.strip_prefix("http://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.contains('@') {
        return None;
    }
    if let Some(v6) = authority.strip_prefix('[') {
        return v6.split(']').next();
    }
    authority.split(':').next()
}

fn is_loopback_host(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "localhost" | "::1")
}

fn allows(switch_on: bool, url: &str) -> bool {
    switch_on && host_of(url).is_some_and(is_loopback_host)
}

/// The switch counts only in builds that compile the escape in.
fn switch_on(compiled: bool, value: Option<&str>) -> bool {
    compiled && value == Some("1")
}

/// Whether a client for `url` must refuse plain http. True unless the test escape applies.
pub(crate) fn https_only_for(url: &str) -> bool {
    let value = std::env::var(SWITCH).ok();
    !allows(
        switch_on(cfg!(any(debug_assertions, test)), value.as_deref()),
        url,
    )
}

/// Builds an account client: HTTPS only, except under the test escape, where redirects are
/// refused so a local service cannot bounce the client to another host.
pub(crate) fn client_builder() -> reqwest::ClientBuilder {
    let https_only = https_only();
    let builder = reqwest::Client::builder().https_only(https_only);
    if https_only {
        builder
    } else {
        builder.redirect(reqwest::redirect::Policy::none())
    }
}

/// [`https_only_for`] for the configured account service.
pub(crate) fn https_only() -> bool {
    https_only_for(&crate::sync::cloud_config().0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_loopback_http_only_with_the_switch() {
        for url in [
            "http://127.0.0.1:54321",
            "http://localhost:54321/auth/v1",
            "http://[::1]:54321",
        ] {
            assert!(allows(true, url), "{url}");
            assert!(!allows(false, url), "{url} without switch");
        }
    }

    #[test]
    fn release_builds_ignore_the_switch() {
        assert!(!switch_on(false, Some("1")));
        assert!(switch_on(true, Some("1")));
        assert!(!switch_on(true, Some("0")));
        assert!(!switch_on(true, None));
    }

    #[test]
    fn refuses_non_loopback_and_tricky_hosts() {
        for url in [
            "http://example.com",
            "http://127.0.0.1.evil.com",
            "http://localhost.evil.com",
            "http://user@127.0.0.1",
            "http://192.168.1.5:54321",
            "https://127.0.0.1",
            "ftp://127.0.0.1",
            "",
        ] {
            assert!(!allows(true, url), "{url}");
        }
    }
}

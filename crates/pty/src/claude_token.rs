//! The long-lived Claude token (from `claude setup-token`) for the Claude Code processes Noyce
//! starts.
//!
//! Claude's sign-in refresh tokens are single-use. When several Claude processes share one
//! sign-in and refresh at the same moment, the losers are signed out. A long-lived token never
//! refreshes, so Claude processes that use it cannot take part in that race.
//!
//! The daemon keeps the token in the system secret store and hands it here, in memory only.
//! It reaches a Claude process through that process's environment and nothing else: never a
//! command-line argument, a file, a session record or a log line. Other agents and terminals
//! never get it.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, RwLock};
use std::time::{Duration, Instant};

/// The variable Claude Code reads the long-lived token from.
pub const ENV: &str = "CLAUDE_CODE_OAUTH_TOKEN";

/// How long after a launch an auth failure still counts as "failed at start".
pub const START_WINDOW: Duration = Duration::from_secs(5 * 60);

/// Variables that make Claude use a different account or credential. A launch that sets any
/// of them (a profile with its own config folder, an API key, a cloud provider) keeps it.
const OWN_CREDENTIALS: &[&str] = &[
    ENV,
    "CLAUDE_CONFIG_DIR",
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_BASE_URL",
    "ANTHROPIC_PROFILE",
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_VERTEX",
    "CLAUDE_CODE_USE_FOUNDRY",
];

static TOKEN: RwLock<Option<String>> = RwLock::new(None);
/// Each WSL distro's own long-lived token, by distro name. A distro keeps its own sign-in:
/// it never gets this computer's token, and this computer never gets a distro's.
static DISTRO_TOKENS: RwLock<Option<HashMap<String, String>>> = RwLock::new(None);
/// Per-profile `(profile_id, distro)` long-lived tokens for non-default unified profiles.
type ProfileTokenMap = HashMap<(String, Option<String>), String>;
static PROFILE_TOKENS: RwLock<Option<ProfileTokenMap>> = RwLock::new(None);
static SKIP: Mutex<Option<HashSet<String>>> = Mutex::new(None);
type LaunchRecord = (Instant, Option<String>, String);
static USED: Mutex<Option<HashMap<String, LaunchRecord>>> = Mutex::new(None);

/// Whether `agent` is Claude Code.
#[must_use]
pub fn is_claude(agent: &str) -> bool {
    matches!(agent, "claude" | "claude-code")
}

/// Sets the token new Claude launches get, or `None` to stop handing one out.
pub fn set(token: Option<String>) {
    let token = token.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty());
    if let Ok(mut slot) = TOKEN.write() {
        *slot = token;
    }
}

/// Sets the token Claude launches in WSL distro `distro` get, or `None` to stop.
pub fn set_distro(distro: &str, token: Option<String>) {
    let token = token.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty());
    if let Ok(mut slot) = DISTRO_TOKENS.write() {
        let map = slot.get_or_insert_with(HashMap::new);
        match token {
            Some(token) => map.insert(distro.to_owned(), token),
            None => map.remove(distro),
        };
    }
}

/// Sets the token handed to Claude launches for `(profile_id, distro)`, or `None` to clear.
///
/// The built-in `"default"` profile delegates to the legacy host and distro slots; non-default
/// profiles remain strictly isolated and never fall back to `"default"`.
pub fn set_for_profile(profile_id: &str, distro: Option<&str>, token: Option<String>) {
    if profile_id == noyce_core::profiles::DEFAULT_PROFILE_ID {
        match distro {
            Some(d) => set_distro(d, token),
            None => set(token),
        }
        return;
    }
    let clean = token.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty());
    if let Ok(mut slot) = PROFILE_TOKENS.write() {
        let map = slot.get_or_insert_with(HashMap::new);
        let key = (profile_id.to_owned(), distro.map(str::to_owned));
        match clean {
            Some(tok) => map.insert(key, tok),
            None => map.remove(&key),
        };
    }
}

/// Returns the long-lived token configured for `(profile_id, distro)` if set and active.
///
/// Never falls back from a non-default profile to `"default"`, or from WSL to the host.
#[must_use]
pub fn profile_token(profile_id: &str, distro: Option<&str>) -> Option<String> {
    if profile_id == noyce_core::profiles::DEFAULT_PROFILE_ID {
        return match distro {
            Some(d) => distro_token(d),
            None => TOKEN.read().ok().and_then(|slot| slot.clone()),
        };
    }
    PROFILE_TOKENS.read().ok().and_then(|slot| {
        slot.as_ref().and_then(|map| {
            map.get(&(profile_id.to_owned(), distro.map(str::to_owned)))
                .cloned()
        })
    })
}

/// Clears all in-memory host and WSL tokens held for `profile_id`.
pub fn clear_profile(profile_id: &str) {
    if profile_id == noyce_core::profiles::DEFAULT_PROFILE_ID {
        set(None);
        if let Ok(mut slot) = DISTRO_TOKENS.write() {
            *slot = None;
        }
        return;
    }
    if let Ok(mut slot) = PROFILE_TOKENS.write()
        && let Some(map) = slot.as_mut()
    {
        map.retain(|(pid, _), _| pid != profile_id);
    }
}

/// The token handed to Claude launches in `distro`, if one is saved and on.
#[must_use]
pub fn distro_token(distro: &str) -> Option<String> {
    DISTRO_TOKENS
        .read()
        .ok()
        .and_then(|slot| slot.as_ref().and_then(|map| map.get(distro).cloned()))
}

/// Whether new Claude launches currently get the token.
#[must_use]
pub fn active() -> bool {
    TOKEN.read().is_ok_and(|slot| slot.is_some())
}

/// The token a Claude process gets, given the launch's own environment overrides and the
/// value the user's environment already has. Pure, so the rules can be tested.
#[must_use]
pub fn token_for(
    agent: &str,
    env_overrides: &[(String, String)],
    inherited: Option<&str>,
    token: Option<&str>,
) -> Option<String> {
    if !is_claude(agent) {
        return None;
    }
    // The user set their own token for every Claude: theirs stays.
    if inherited.is_some_and(|value| !value.is_empty()) {
        return None;
    }
    if env_overrides
        .iter()
        .any(|(key, _)| OWN_CREDENTIALS.contains(&key.as_str()))
    {
        return None;
    }
    token.map(str::to_owned)
}

/// The token for one launch, recording that the session got it. A session marked with
/// [`skip_next_launch`] launches once without it. A launch in WSL distro `distro` gets only
/// that distro's own token, never this computer's.
#[must_use]
pub fn for_launch(
    session_id: &str,
    agent: &str,
    env_overrides: &[(String, String)],
    distro: Option<&str>,
) -> Option<String> {
    if !is_claude(agent) {
        return None;
    }
    let skipped = SKIP
        .lock()
        .ok()
        .and_then(|mut set| set.as_mut().map(|s| s.remove(session_id)))
        .unwrap_or(false);
    if skipped {
        forget(session_id);
        return None;
    }
    let launch_profile = env_overrides
        .iter()
        .find(|(k, _)| k == noyce_core::profiles::PROFILE_ENV_VAR)
        .map(|(_, v)| v.trim())
        .filter(|v| !v.is_empty())
        .unwrap_or(noyce_core::profiles::DEFAULT_PROFILE_ID);
    let (distro_scope, chosen) = if launch_profile != noyce_core::profiles::DEFAULT_PROFILE_ID {
        let tok = profile_token(launch_profile, distro);
        let inherited = if distro.is_none() {
            std::env::var(ENV).ok()
        } else {
            None
        };
        let blocked_by_inherited = inherited.as_deref().is_some_and(|v| !v.is_empty());
        // Non-default profiles frequently set CLAUDE_CONFIG_DIR via Isolated/CustomPath, so
        // only block if another explicit credential override (API key, Bedrock, Vertex, etc.) is set.
        let blocked_by_own = env_overrides
            .iter()
            .any(|(key, _)| key != "CLAUDE_CONFIG_DIR" && OWN_CREDENTIALS.contains(&key.as_str()));
        let selected = if blocked_by_inherited || blocked_by_own {
            None
        } else {
            tok
        };
        (distro.map(str::to_owned), selected)
    } else if let Some(distro) = distro {
        (
            Some(distro.to_owned()),
            token_for(agent, env_overrides, None, distro_token(distro).as_deref()),
        )
    } else {
        let inherited = std::env::var(ENV).ok();
        let token = TOKEN.read().ok().and_then(|slot| slot.clone());
        (
            None,
            token_for(agent, env_overrides, inherited.as_deref(), token.as_deref()),
        )
    };
    if chosen.is_some() {
        if let Ok(mut used) = USED.lock() {
            used.get_or_insert_with(HashMap::new).insert(
                session_id.to_owned(),
                (Instant::now(), distro_scope, launch_profile.to_owned()),
            );
        }
    } else {
        forget(session_id);
    }
    chosen
}

/// The token for a headless Claude run the daemon starts itself (`claude -p`), with no
/// launch overrides of its own.
#[must_use]
pub fn for_headless(agent: &str) -> Option<String> {
    let inherited = std::env::var(ENV).ok();
    let token = TOKEN.read().ok().and_then(|slot| slot.clone());
    token_for(agent, &[], inherited.as_deref(), token.as_deref())
}

/// Forgets every recorded launch, so a refusal of an older token is not blamed on a new one.
pub fn clear_launches() {
    if let Ok(mut used) = USED.lock() {
        *used = None;
    }
}

/// The next launch of `session_id` uses the normal Claude sign-in, not the token.
pub fn skip_next_launch(session_id: &str) {
    if let Ok(mut set) = SKIP.lock() {
        set.get_or_insert_with(HashSet::new)
            .insert(session_id.to_owned());
    }
}

/// Whether `session_id` was started with the token within the start window.
#[must_use]
pub fn launched_with(session_id: &str) -> bool {
    USED.lock().is_ok_and(|used| {
        used.as_ref()
            .and_then(|map| map.get(session_id))
            .is_some_and(|(at, _, _)| at.elapsed() < START_WINDOW)
    })
}

/// The WSL distro whose token started `session_id`, if it was a distro launch within the start window.
#[must_use]
pub fn launched_distro(session_id: &str) -> Option<String> {
    USED.lock().ok().and_then(|used| {
        used.as_ref()
            .and_then(|map| map.get(session_id))
            .filter(|(at, _, _)| at.elapsed() < START_WINDOW)
            .and_then(|(_, distro, _)| distro.clone())
    })
}

/// The unified profile whose token started `session_id`, if within the start window.
#[must_use]
pub fn launched_profile(session_id: &str) -> Option<String> {
    USED.lock().ok().and_then(|used| {
        used.as_ref()
            .and_then(|map| map.get(session_id))
            .filter(|(at, _, _)| at.elapsed() < START_WINDOW)
            .map(|(_, _, profile_id)| profile_id.clone())
    })
}

/// Sessions started with the token whose start window is still open; older ones are dropped.
#[must_use]
pub fn recent_launches() -> Vec<String> {
    let Ok(mut used) = USED.lock() else {
        return Vec::new();
    };
    let map = used.get_or_insert_with(HashMap::new);
    map.retain(|_, (at, _, _)| at.elapsed() < START_WINDOW);
    map.keys().cloned().collect()
}

/// Stops tracking `session_id`.
pub fn forget(session_id: &str) {
    if let Ok(mut used) = USED.lock()
        && let Some(map) = used.as_mut()
    {
        map.remove(session_id);
    }
}

/// What agents say when their credential was refused, in lower case.
const REFUSALS: [&str; 14] = [
    "invalid bearer token",
    "authentication_error",
    "api error: 401",
    "401 unauthorized",
    "oauth token has expired",
    "oauth token has been revoked",
    "invalid api key",
    "failed to authenticate",
    "authentication required",
    "please run /login",
    "login expired",
    "not logged in",
    "not signed in",
    "please run codex login",
];

/// Whether an agent's error says its credential was refused (401, invalid bearer token, sign in
/// again). For an error text or a `-p` result; a screen also shows these words in answers and
/// commands, see [`refused_on_screen`].
#[must_use]
pub fn is_auth_failure(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    REFUSALS.iter().any(|marker| lower.contains(marker))
}

/// Whether the screen of a terminal agent that is not working says that its sign-in was refused:
/// the last thing on it is that error. Older lines, an answer with the same words and what
/// Antigravity shows while it signs in are not.
#[must_use]
pub fn refused_on_screen(agent: &str, rows: &[String]) -> bool {
    let said = noyce_core::quota::last_words_shown(rows);
    if matches!(agent, "agy" | "antigravity") {
        // Its greeting says "not signed in" also while the saved sign-in is being read.
        let greets = |line: &&str| line.trim().starts_with("Welcome to");
        return !said.first().is_some_and(greets) && is_auth_failure(&said.join(" "));
    }
    // The error of Claude Code and Codex begins its line; an answer has these words within one.
    let own = is_claude(agent) || agent == "codex";
    (0..said.len()).any(|at| {
        let text = said[at..].join(" ").to_ascii_lowercase();
        if !own {
            return is_auth_failure(&text);
        }
        let text = text.trim_start_matches(|c: char| !c.is_ascii_alphanumeric());
        let text = text.strip_prefix("unexpected status ").unwrap_or(text);
        let error = text.strip_prefix("error: ").unwrap_or(text);
        REFUSALS.iter().any(|marker| {
            error.starts_with(marker)
                || (error.starts_with("api error: 40") && error.contains(marker))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake() -> String {
        // Built from parts so no token-shaped string sits in the source.
        ["fake", "claude", "token", "abcd"].join("-")
    }

    fn env(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[test]
    fn claude_launches_get_the_token_when_set() {
        let token = fake();
        assert_eq!(
            token_for("claude-code", &[], None, Some(&token)).as_deref(),
            Some(token.as_str())
        );
        assert_eq!(
            token_for("claude", &env(&[("NOYCE_X", "1")]), None, Some(&token)).as_deref(),
            Some(token.as_str())
        );
    }

    #[test]
    fn other_agents_and_terminals_never_get_it() {
        let token = fake();
        for agent in [
            "codex",
            "antigravity",
            "opencode",
            "terminal",
            "generic-cli",
            "",
        ] {
            assert_eq!(token_for(agent, &[], None, Some(&token)), None, "{agent}");
        }
    }

    #[test]
    fn nothing_is_added_when_not_set_or_disabled() {
        assert_eq!(token_for("claude-code", &[], None, None), None);
    }

    #[test]
    fn a_profile_or_user_credential_keeps_its_own_account() {
        let token = fake();
        for key in OWN_CREDENTIALS {
            assert_eq!(
                token_for("claude-code", &env(&[(key, "x")]), None, Some(&token)),
                None,
                "{key}"
            );
        }
        assert_eq!(
            token_for("claude-code", &[], Some("theirs"), Some(&token)),
            None
        );
    }

    #[test]
    fn auth_failures_are_recognised_and_limits_are_not() {
        assert!(is_auth_failure(
            r#"API Error: 401 {"type":"error","error":{"type":"authentication_error","message":"Invalid bearer token"}}"#
        ));
        assert!(is_auth_failure(
            "OAuth token has expired. Please run /login"
        ));
        assert!(!is_auth_failure("You've hit your limit · resets 3pm"));
        assert!(!is_auth_failure("OK"));
    }

    #[test]
    fn launch_tracking_records_skips_once_and_ignores_other_agents() {
        // One test owns the globals, so parallel tests cannot race on them.
        let token = fake();
        set(Some(token.clone()));
        assert!(active());
        // A WSL distro gets only its own token: never this computer's, and the reverse.
        let ubuntu = ["fake", "ubuntu", "token", "uuuu"].join("-");
        set_distro("Ubuntu", Some(ubuntu.clone()));
        assert_eq!(
            for_launch("wsl-a", "claude-code", &[], Some("Ubuntu")).as_deref(),
            Some(ubuntu.as_str())
        );
        assert!(
            launched_with("wsl-a"),
            "distro launches are tracked for the start-refusal fallback"
        );
        assert_eq!(launched_distro("wsl-a").as_deref(), Some("Ubuntu"));
        skip_next_launch("wsl-a");
        assert_eq!(
            for_launch("wsl-a", "claude-code", &[], Some("Ubuntu")),
            None
        );
        assert!(!launched_with("wsl-a"));
        assert!(for_launch("wsl-a", "claude-code", &[], Some("Ubuntu")).is_some());
        forget("wsl-a");
        assert_eq!(
            for_launch("wsl-b", "claude-code", &[], Some("Debian")),
            None
        );
        assert_eq!(for_launch("wsl-c", "codex", &[], Some("Ubuntu")), None);
        if std::env::var(ENV).is_err() {
            assert_ne!(
                for_launch("host-a", "claude-code", &[], None).as_deref(),
                Some(ubuntu.as_str())
            );
            forget("host-a");
        }
        set_distro("Ubuntu", None);
        assert_eq!(
            for_launch("wsl-d", "claude-code", &[], Some("Ubuntu")),
            None
        );
        assert_eq!(for_launch("tok-a", "codex", &[], None), None);
        assert!(!launched_with("tok-a"));
        if std::env::var(ENV).is_err() {
            assert_eq!(
                for_launch("tok-b", "claude-code", &[], None).as_deref(),
                Some(token.as_str())
            );
            assert!(launched_with("tok-b"));
            assert!(recent_launches().contains(&"tok-b".to_owned()));
            skip_next_launch("tok-b");
            assert_eq!(for_launch("tok-b", "claude-code", &[], None), None);
            assert!(!launched_with("tok-b"));
            // The skip is used up: the launch after it gets the token again.
            assert!(for_launch("tok-b", "claude-code", &[], None).is_some());
            forget("tok-b");
        }
        set(None);
        assert!(!active());
        assert_eq!(for_launch("tok-c", "claude-code", &[], None), None);

        // Per-profile isolation: work profile never sees default tokens, allows CLAUDE_CONFIG_DIR,
        // and records launched_profile.
        let work_tok = ["fake", "work", "token", "1111"].join("-");
        let work_wsl = ["fake", "work", "wsl", "2222"].join("-");
        set(Some(token.clone()));
        set_for_profile("work", None, Some(work_tok.clone()));
        set_for_profile("work", Some("Ubuntu"), Some(work_wsl.clone()));
        assert_eq!(profile_token("other", None), None);
        assert_eq!(profile_token("work", Some("Debian")), None);
        assert_eq!(
            profile_token("work", None).as_deref(),
            Some(work_tok.as_str())
        );
        assert_eq!(
            profile_token("work", Some("Ubuntu")).as_deref(),
            Some(work_wsl.as_str())
        );

        let work_env = env(&[
            (noyce_core::profiles::PROFILE_ENV_VAR, "work"),
            ("CLAUDE_CONFIG_DIR", "/tmp/work-claude"),
        ]);
        if std::env::var(ENV).is_err() {
            assert_eq!(
                for_launch("work-host", "claude-code", &work_env, None).as_deref(),
                Some(work_tok.as_str())
            );
            assert_eq!(launched_profile("work-host").as_deref(), Some("work"));
            assert_eq!(launched_distro("work-host"), None);
            forget("work-host");
        }
        assert_eq!(
            for_launch("work-wsl", "claude-code", &work_env, Some("Ubuntu")).as_deref(),
            Some(work_wsl.as_str())
        );
        assert_eq!(launched_profile("work-wsl").as_deref(), Some("work"));
        assert_eq!(launched_distro("work-wsl").as_deref(), Some("Ubuntu"));
        forget("work-wsl");

        // Explicit API key override still blocks injecting long-lived token even for work profile.
        let work_api_env = env(&[
            (noyce_core::profiles::PROFILE_ENV_VAR, "work"),
            ("ANTHROPIC_API_KEY", "sk-override"),
        ]);
        assert_eq!(
            for_launch("work-api", "claude-code", &work_api_env, None),
            None
        );

        // Other non-default profile never falls back to default host token.
        let other_env = env(&[(noyce_core::profiles::PROFILE_ENV_VAR, "client")]);
        assert_eq!(
            for_launch("other-host", "claude-code", &other_env, None),
            None
        );

        clear_profile("work");
        assert_eq!(profile_token("work", None), None);
        assert_eq!(profile_token("work", Some("Ubuntu")), None);
        set(None);
    }
}

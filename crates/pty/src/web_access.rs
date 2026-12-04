//! "Let agents use the web" (Settings > Agents): whether an agent Noyce starts may search the
//! web and read web pages. Checked against the CLIs themselves (claude 2.1.240, codex 0.172,
//! agy 1.5.24) by real runs:
//!
//! - Claude Code has `WebSearch` and `WebFetch` built in. A chat someone watches keeps the
//!   person's own permission settings; a run nobody watches (`dontAsk`) refuses every tool it
//!   was not given, so the two are added to its allowed tools. Off removes both tools.
//! - Codex has a `web_search` setting (`live`, `cached`, `disabled`; it searches cached results
//!   by default). On asks for live results, as `codex --search` does; the setting also works
//!   for `codex exec`, `codex resume` and the app server, which have no `--search`. Off turns
//!   the tool off and also the ChatGPT apps (`features.apps`), whose built-in search service
//!   still searched the web with `web_search` disabled.
//! - Antigravity searches the web (`search_web`) and reads pages by default, and its
//!   permission rules do not cover search, so Noyce cannot turn it off. OpenCode uses its own
//!   settings. Noyce adds nothing for either.
//!
//! With the web off, Noyce's own browser pane tool (`noyce mcp-server`) opens only local pages.
//!
//! Claude Code's tool lists take several values, so its arguments use the `--flag=a,b` form: a
//! message or option that follows can never be read as a tool name.

use std::sync::atomic::{AtomicBool, Ordering};

/// Environment key a launch sets to `off` to start its agent without the web, whatever the
/// setting says (a bot request allowed only because its channel is open to everyone). Any other
/// value leaves the setting in charge: a launch can turn the web off, never on.
pub const WEB_ACCESS_ENV: &str = "NOYCE_WEB_ACCESS";

static SETTING: AtomicBool = AtomicBool::new(true);

/// Records the "Let agents use the web" setting for launches from this process. On until set,
/// so an unreadable setting keeps the default.
pub fn set_web_enabled(on: bool) {
    SETTING.store(on, Ordering::Relaxed);
}

/// The setting as this process last recorded it.
#[must_use]
pub fn web_enabled() -> bool {
    SETTING.load(Ordering::Relaxed)
}

/// Whether a launch with `env` may use the web: `setting`, unless the launch set
/// [`WEB_ACCESS_ENV`] to `off`.
#[must_use]
pub fn web_allowed(setting: bool, env: &[(String, String)]) -> bool {
    setting
        && !env
            .iter()
            .any(|(key, value)| key == WEB_ACCESS_ENV && value.trim().eq_ignore_ascii_case("off"))
}

/// The launch environment for a run that must stay off the web (`allow` false); empty when the
/// setting should decide.
#[must_use]
pub fn web_access_env(allow: bool) -> Vec<(String, String)> {
    if allow {
        Vec::new()
    } else {
        vec![(WEB_ACCESS_ENV.to_owned(), "off".to_owned())]
    }
}

/// Agent arguments that let `agent` search the web and read pages (`allow`) or keep it off the
/// web. `unattended` is a run nobody watches (a scheduled task or a bot), which cannot answer a
/// permission prompt. Agents Noyce cannot steer get nothing.
#[must_use]
pub fn web_args(agent: &str, unattended: bool, allow: bool) -> Vec<String> {
    let args: &[&str] = match (agent, allow) {
        ("claude" | "claude-code", true) if unattended => &["--allowedTools=WebSearch,WebFetch"],
        ("claude" | "claude-code", true) => &[],
        ("claude" | "claude-code", false) => &["--disallowedTools=WebSearch,WebFetch"],
        ("codex", true) => &["-c", "web_search=\"live\""],
        ("codex", false) => &["-c", "web_search=\"disabled\"", "-c", "features.apps=false"],
        _ => &[],
    };
    args.iter().map(|arg| (*arg).to_owned()).collect()
}

/// A launch with [`web_args`] for the setting and this launch's environment.
pub(crate) fn with_web_access(
    mut launch: crate::LaunchCommand,
    agent: &str,
    unattended: bool,
    env: &[(String, String)],
) -> crate::LaunchCommand {
    launch
        .arguments
        .extend(web_args(agent, unattended, web_allowed(web_enabled(), env)));
    launch
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(key: &str, value: &str) -> (String, String) {
        (key.to_owned(), value.to_owned())
    }

    #[test]
    fn claude_gets_the_web_tools_only_where_nobody_can_answer_a_prompt() {
        assert_eq!(
            web_args("claude", true, true),
            ["--allowedTools=WebSearch,WebFetch"]
        );
        assert_eq!(
            web_args("claude-code", true, true),
            web_args("claude", true, true)
        );
        // Someone watching keeps their own permission settings.
        assert!(web_args("claude", false, true).is_empty());
        for unattended in [false, true] {
            assert_eq!(
                web_args("claude", unattended, false),
                ["--disallowedTools=WebSearch,WebFetch"]
            );
        }
        // One argument each: a first message after them is never read as a tool name.
        for unattended in [false, true] {
            for allow in [false, true] {
                assert!(web_args("claude", unattended, allow).len() <= 1);
            }
        }
    }

    #[test]
    fn codex_searches_live_or_not_at_all() {
        for unattended in [false, true] {
            assert_eq!(
                web_args("codex", unattended, true),
                ["-c", "web_search=\"live\""]
            );
            assert_eq!(
                web_args("codex", unattended, false),
                ["-c", "web_search=\"disabled\"", "-c", "features.apps=false"]
            );
        }
    }

    #[test]
    fn other_agents_keep_their_own_settings() {
        for agent in [
            "agy",
            "antigravity",
            "opencode",
            "generic-cli:aider",
            "terminal",
        ] {
            for unattended in [false, true] {
                for allow in [false, true] {
                    assert!(web_args(agent, unattended, allow).is_empty(), "{agent}");
                }
            }
        }
    }

    #[test]
    fn a_launch_can_turn_the_web_off_but_never_on() {
        assert!(web_allowed(true, &[]));
        assert!(!web_allowed(false, &[]));
        assert!(!web_allowed(true, &[pair(WEB_ACCESS_ENV, "off")]));
        assert!(!web_allowed(true, &[pair(WEB_ACCESS_ENV, " OFF ")]));
        assert!(web_allowed(true, &[pair(WEB_ACCESS_ENV, "on")]));
        assert!(!web_allowed(false, &[pair(WEB_ACCESS_ENV, "on")]));
        assert!(web_allowed(true, &[pair("OTHER", "off")]));
        assert_eq!(web_access_env(false), [pair(WEB_ACCESS_ENV, "off")]);
        assert!(web_access_env(true).is_empty());
        assert!(!web_allowed(true, &web_access_env(false)));
        // A WSL agent's Noyce tools get the variable through `WSLENV` (agent_tools).
        assert_eq!(
            format!("{}:{WEB_ACCESS_ENV}", crate::agent_tools::SESSION_ENV),
            "NOYCE_HOST_SESSION_ID:NOYCE_WEB_ACCESS"
        );
    }

    #[test]
    fn launches_follow_the_setting_and_their_environment() {
        let base = crate::LaunchCommand {
            executable: "codex".into(),
            arguments: vec!["--model".into(), "m".into()],
        };
        // The process default is on; a launch environment can still turn it off.
        let on = with_web_access(base.clone(), "codex", false, &[]);
        assert_eq!(on.arguments[2..], ["-c", "web_search=\"live\""]);
        let off = with_web_access(base, "codex", false, &web_access_env(false));
        assert_eq!(off.arguments[2..4], ["-c", "web_search=\"disabled\""]);
    }
}

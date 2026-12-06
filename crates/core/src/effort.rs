//! Thinking effort: which values an agent accepts, how a saved choice falls back when the
//! chosen model cannot use it, and the plain-words error when someone asks for one anyway.
//!
//! One check for every agent. The model catalog's `reasoningEffort` levels win when the model
//! is known; otherwise the agent's launch flag decides (the same list the terminal launcher
//! validates). Agents without an effort flag accept none.

/// Effort values an agent's launch flag accepts, whatever the model.
#[must_use]
pub fn agent_levels(agent: &str) -> &'static [&'static str] {
    match agent {
        "claude" | "claude-code" => &["low", "medium", "high", "xhigh", "max"],
        "codex" => &[
            "none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra",
        ],
        _ => &[],
    }
}

/// Whether `effort` is one of `levels`, or of the agent's own list when the model's levels
/// are unknown (`None`).
#[must_use]
pub fn supports(agent: &str, model_levels: Option<&[String]>, effort: &str) -> bool {
    match model_levels {
        Some(levels) => {
            levels.iter().any(|level| level == effort) && agent_levels(agent).contains(&effort)
        }
        None => agent_levels(agent).contains(&effort),
    }
}

/// The first non-empty candidate the agent and model support, in order of precedence.
/// `None` means the agent's own default: a saved choice never makes a run fail.
#[must_use]
pub fn resolve<'a>(
    agent: &str,
    model_levels: Option<&[String]>,
    candidates: impl IntoIterator<Item = Option<&'a str>>,
) -> Option<String> {
    candidates
        .into_iter()
        .flatten()
        .map(str::trim)
        .filter(|effort| !effort.is_empty())
        .find(|effort| supports(agent, model_levels, effort))
        .map(str::to_owned)
}

/// Plain name of an agent for messages.
#[must_use]
pub fn agent_name(agent: &str) -> &str {
    match agent {
        "claude" | "claude-code" => "Claude Code",
        "codex" => "Codex",
        "antigravity" | "agy" => "Antigravity",
        "opencode" => "OpenCode",
        "" => "This agent",
        other => other.strip_prefix("cli:").unwrap_or(other),
    }
}

/// Where the effort was chosen, so the message says where to change it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffortPlace {
    /// The chat composer.
    Chat,
    /// A bot in Automations, Bots.
    Bot,
}

/// What happened and how to fix it, for an effort the agent cannot use.
#[must_use]
pub fn unsupported_message(agent: &str, effort: &str, place: EffortPlace) -> String {
    let shown = if !effort.is_empty()
        && effort.len() <= 16
        && effort
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        format!("{effort} thinking effort")
    } else {
        "that thinking effort".to_owned()
    };
    let fix = match place {
        EffortPlace::Chat => "Pick another effort in the composer, or leave it on Default.",
        EffortPlace::Bot => "Pick another effort in Automations, Bots, or leave it on Default.",
    };
    format!("{} cannot use {shown}. {fix}", agent_name(agent))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn levels(values: &[&str]) -> Vec<String> {
        values.iter().map(|v| (*v).to_owned()).collect()
    }

    #[test]
    fn claude_code_keeps_supported_and_falls_back_otherwise() {
        assert_eq!(
            resolve("claude-code", None, [Some("low")]),
            Some("low".into())
        );
        assert_eq!(resolve("claude-code", None, [Some("minimal")]), None);
        // A model whose catalog entry lists no `low` drops it for the agent default.
        let opus = levels(&["medium", "high"]);
        assert_eq!(resolve("claude-code", Some(&opus), [Some("low")]), None);
        assert_eq!(
            resolve("claude-code", Some(&opus), [Some("low"), Some("high")]),
            Some("high".into())
        );
        // A model with no effort support takes none at all.
        assert_eq!(resolve("claude-code", Some(&[]), [Some("high")]), None);
    }

    #[test]
    fn codex_accepts_its_flag_values() {
        assert_eq!(resolve("codex", None, [Some("low")]), Some("low".into()));
        assert_eq!(
            resolve("codex", None, [Some(""), Some("minimal")]),
            Some("minimal".into())
        );
        let mini = levels(&["medium", "high"]);
        assert_eq!(resolve("codex", Some(&mini), [Some("low")]), None);
        assert_eq!(resolve("codex", None, [Some("high --yolo")]), None);
    }

    #[test]
    fn agents_without_an_effort_flag_use_their_default() {
        for agent in ["antigravity", "opencode", "cli:custom", "something-new", ""] {
            assert_eq!(resolve(agent, None, [Some("low"), Some("high")]), None);
            // Even a catalog that claims a level cannot pass a flag the launcher lacks.
            let claimed = levels(&["low"]);
            assert_eq!(resolve(agent, Some(&claimed), [Some("low")]), None);
        }
    }

    #[test]
    fn messages_say_what_happened_and_how_to_fix_it() {
        assert_eq!(
            unsupported_message("claude-code", "minimal", EffortPlace::Bot),
            "Claude Code cannot use minimal thinking effort. Pick another effort in Automations, Bots, or leave it on Default."
        );
        assert_eq!(
            unsupported_message("antigravity", "high", EffortPlace::Chat),
            "Antigravity cannot use high thinking effort. Pick another effort in the composer, or leave it on Default."
        );
        let odd = unsupported_message("opencode", "high --yolo", EffortPlace::Chat);
        assert!(odd.starts_with("OpenCode cannot use that thinking effort."));
        assert!(!odd.contains('\u{2014}'));
    }
}

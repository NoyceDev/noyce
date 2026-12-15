//! One place that says what each agent can do from Noyce, so the daemon, the console and the
//! phone stop keeping their own lists with their own alias spellings. The static part comes
//! from the agent and how the chat runs it (its protocol or its own terminal); the daemon adds
//! what only the running agent can report (plan mode, a native queue) when it serves a chat.

use serde::Serialize;

/// The canonical id for an agent alias (`claude` is `claude-code`, `agy` is `antigravity`);
/// any other agent keeps its own id.
#[must_use]
pub fn canonical(agent: &str) -> &str {
    crate::canonical_profile_agent(agent).unwrap_or(agent)
}

/// What an agent supports from Noyce in a chat that runs it `protocol` (its app-server or ACP)
/// or in its own terminal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Capabilities {
    /// Canonical agent id.
    pub agent: String,
    /// The chat runs the agent through its protocol rather than its own terminal.
    pub protocol: bool,
    /// The model can change inside the running agent (`/model`), keeping the conversation.
    pub model_in_place: bool,
    /// A model chosen while a turn runs is held and applied when the turn ends.
    pub model_mid_turn: bool,
    /// Noyce can ask the agent to compact its context.
    pub compact: bool,
    /// Effort levels the agent takes (a model may take fewer).
    pub efforts: &'static [&'static str],
    /// Permission prompts can be answered on a card.
    pub permission_card: bool,
    /// Questions can be answered on a card.
    pub question_card: bool,
    /// Why anything without a card is answered in the agent's terminal.
    pub fallback_reason: Option<&'static str>,
}

/// The static capabilities of `agent` as the chat runs it.
#[must_use]
pub fn capabilities(agent: &str, protocol: bool) -> Capabilities {
    let id = canonical(agent);
    let route = crate::question::route_for(id, protocol);
    let model_in_place = match id {
        "codex" | "claude-code" => true,
        "antigravity" => protocol,
        _ => false,
    };
    Capabilities {
        agent: id.to_owned(),
        protocol,
        model_in_place,
        // A protocol host queues `/model` behind the running turn; a terminal does not.
        model_mid_turn: model_in_place && protocol,
        compact: supports_compact(id),
        efforts: crate::effort::agent_levels(id),
        permission_card: route.permission_card,
        question_card: route.question_card,
        fallback_reason: route.fallback_reason,
    }
}

/// Whether Noyce can ask the agent to compact its context. OpenCode is not offered it: its screen
/// does not run a typed `/compact`.
#[must_use]
pub fn supports_compact(agent: &str) -> bool {
    matches!(canonical(agent), "claude-code" | "codex" | "antigravity")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliases_share_one_entry_and_the_run_mode_decides_live_controls() {
        assert_eq!(capabilities("agy", true), capabilities("antigravity", true));
        assert_eq!(
            capabilities("claude", false),
            capabilities("claude-code", false)
        );
        assert!(capabilities("codex", true).model_mid_turn);
        assert!(!capabilities("codex", false).model_mid_turn);
        assert!(capabilities("codex", false).model_in_place);
        assert!(!capabilities("antigravity", false).model_in_place);
        assert!(!capabilities("opencode", false).compact);
        assert!(!capabilities("generic-cli:aider", false).question_card);
        assert_eq!(
            capabilities("generic-cli:aider", false).agent,
            "generic-cli:aider"
        );
    }
}

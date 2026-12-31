//! Which model a chat shows: the one the person last picked, or the one the agent's transcript
//! reports, whichever is newer.

use chrono::{DateTime, Utc};

/// Claude Code's picker lists model families by alias (`opus`, `sonnet`, `haiku`, `fable`, with
/// `[1m]` for the long context); transcripts carry the full id (`claude-opus-4-5-20251101`).
const CLAUDE_FAMILIES: [&str; 4] = ["opus", "sonnet", "haiku", "fable"];

/// The picker alias a full Claude id runs under: `claude-opus-4-5[1m]` -> `opus[1m]`.
fn claude_alias(id: &str) -> Option<String> {
    let (base, wide) = id
        .strip_suffix("[1m]")
        .map_or((id, ""), |base| (base, "[1m]"));
    let family = base.strip_prefix("claude-")?.split('-').next()?;
    CLAUDE_FAMILIES
        .contains(&family)
        .then(|| format!("{family}{wide}"))
}

/// True when two model ids name the same model, including a Claude picker alias and the full id
/// it runs (`opus` and `claude-opus-4-5`). The agent's default (`default`, `@default`) matches
/// only itself: which model it is depends on the account.
#[must_use]
pub fn same_model(a: &str, b: &str) -> bool {
    let (a, b) = (a.trim().to_ascii_lowercase(), b.trim().to_ascii_lowercase());
    a == b || claude_alias(&a).is_some_and(|x| x == b) || claude_alias(&b).is_some_and(|x| x == a)
}

/// The model a chat shows. A model picked after the transcript's model last changed shows at once
/// (the agent reports it only with its next turn); a later change in the transcript (a `/model`
/// typed in the agent's own terminal) wins over an older pick. `requested: None` with a time is a
/// pick of the agent's default, which is unknown until the agent reports it. With no time for the
/// pick (chats from before it was recorded), the transcript wins.
#[must_use]
pub fn shown_model<'a>(
    observed: Option<&'a str>,
    observed_changed_at: Option<DateTime<Utc>>,
    requested: Option<&'a str>,
    requested_at: Option<DateTime<Utc>>,
) -> Option<&'a str> {
    let picked_later =
        requested_at.is_some_and(|picked| observed_changed_at.is_none_or(|seen| picked > seen));
    if !picked_later {
        return observed.or(requested);
    }
    match (requested, observed) {
        // The full id is the better name for the same model.
        (Some(picked), Some(seen)) if same_model(picked, seen) => Some(seen),
        (picked, _) => picked,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(minute: u32) -> Option<DateTime<Utc>> {
        DateTime::parse_from_rfc3339(&format!("2026-12-18T10:{minute:02}:00Z"))
            .ok()
            .map(|t| t.to_utc())
    }

    #[test]
    fn claude_aliases_match_their_full_ids() {
        assert!(same_model("opus", "claude-opus-4-5-20251101"));
        assert!(same_model("claude-sonnet-4-5", "Sonnet"));
        assert!(same_model("fable", "claude-fable-5-2"));
        assert!(same_model("opus[1m]", "claude-opus-4-6[1m]"));
        assert!(!same_model("opus", "claude-opus-4-6[1m]"));
        assert!(!same_model("opus", "claude-sonnet-4-5"));
        // Two versions of one family are different models; only the alias spans them.
        assert!(!same_model("claude-opus-4-1", "claude-opus-4-5"));
        assert!(!same_model("default", "claude-opus-4-5"));
        assert!(!same_model("@default", "gpt-5.1-codex"));
        assert!(same_model("gpt-5.1-codex", "gpt-5.1-codex"));
        assert!(!same_model("gpt-5.1-codex", "gpt-5.1-codex-max"));
    }

    #[test]
    fn the_newer_of_the_pick_and_the_transcript_shows() {
        let seen = Some("claude-sonnet-4-5");
        // Picked after the transcript last changed: shows before the next turn (#703).
        assert_eq!(shown_model(seen, at(1), Some("opus"), at(2)), Some("opus"));
        // The transcript changed after the pick (`/model haiku` in the terminal): it wins.
        assert_eq!(
            shown_model(Some("claude-haiku-4-5"), at(3), Some("opus"), at(2)),
            Some("claude-haiku-4-5")
        );
        // The pick is the model already running: the full id names it.
        assert_eq!(
            shown_model(Some("claude-opus-4-5"), at(1), Some("opus"), at(2)),
            Some("claude-opus-4-5")
        );
        // The agent's default was picked: not known until the agent reports it.
        assert_eq!(shown_model(seen, at(1), None, at(2)), None);
        // No transcript yet (a new chat, or a switch to another agent): the pick.
        assert_eq!(
            shown_model(None, None, Some("gpt-5.1-codex"), at(2)),
            Some("gpt-5.1-codex")
        );
        // A transcript model from before change times were stored still loses to a newer pick.
        assert_eq!(shown_model(seen, None, Some("opus"), at(2)), Some("opus"));
        // A pick from before pick times were stored: the transcript first, as before.
        assert_eq!(shown_model(seen, at(1), Some("opus"), None), seen);
        assert_eq!(shown_model(None, None, Some("opus"), None), Some("opus"));
    }
}

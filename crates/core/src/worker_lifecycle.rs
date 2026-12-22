//! Provider-neutral worker turn evidence from the shared terminal/protocol transcript.

/// Evidence about the most recent worker turn; idle by itself is unknown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnOutcome {
    /// No terminal outcome was reported.
    Unknown,
    /// The agent explicitly finished its turn successfully.
    Completed,
    /// The turn failed.
    Failed,
    /// The turn was cancelled or interrupted.
    Cancelled,
    /// The provider rejected the turn because of a limit.
    Limited,
}

/// Reads outcome markers without using an agent name or assuming idle means success.
#[must_use]
pub fn turn_outcome(lines: &[String]) -> TurnOutcome {
    let last_success = lines.iter().rposition(|line| {
        matches!(
            line.trim(),
            "[DONE] turn complete" | "[DONE] end_turn" | "[DONE] done"
        )
    });
    let current = &lines[last_success.map_or(0, |index| index + 1)..];
    // A limit is an error line or what the screen ends with, not the same words in a reply or
    // a command earlier in the turn.
    if current.iter().any(|line| {
        line.trim_start().starts_with("[ERROR]")
            && crate::quota::terminal_limit_message(line).is_some()
    }) || crate::quota::live_terminal_limit(current).is_some()
    {
        return TurnOutcome::Limited;
    }
    for line in current.iter().rev() {
        let line = line.trim();
        if line.starts_with("[CANCEL]") || line == "[DONE] cancelled" {
            return TurnOutcome::Cancelled;
        }
        if line.starts_with("[ERROR]") {
            return TurnOutcome::Failed;
        }
    }
    if last_success.is_some()
        && current
            .iter()
            .all(|line| matches!(line.trim(), "" | ">" | "$" | "\u{276f}"))
    {
        TurnOutcome::Completed
    } else {
        TurnOutcome::Unknown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latest_turn_outcome_wins_over_old_errors() {
        for (text, expected) in [
            (
                "[ERROR] usage limit reached\n[ERROR] turn failed",
                TurnOutcome::Limited,
            ),
            ("RESOURCE_EXHAUSTED", TurnOutcome::Limited),
            ("[ERROR] You've hit your usage limit", TurnOutcome::Limited),
            ("[ERROR] turn failed", TurnOutcome::Failed),
            ("[CANCEL] turn interrupted", TurnOutcome::Cancelled),
            ("[DONE] cancelled", TurnOutcome::Cancelled),
            (
                "[ERROR] usage limit reached\nAnswer\n[DONE] turn complete",
                TurnOutcome::Completed,
            ),
            ("[DONE] end_turn", TurnOutcome::Completed),
            ("[DONE] done", TurnOutcome::Completed),
            ("[DONE] max_tokens", TurnOutcome::Unknown),
            ("[DONE] turn complete\nnew work", TurnOutcome::Unknown),
            ("[DONE] context compacted", TurnOutcome::Unknown),
            ("waiting for approval", TurnOutcome::Unknown),
            (
                "You've hit your limit \u{b7} resets 11pm\n>",
                TurnOutcome::Limited,
            ),
            (
                "You've hit your limit \u{b7} resets 11pm\n\u{276f} 1. Stop and wait for limit to reset\n  2. Switch to extra usage",
                TurnOutcome::Limited,
            ),
            (
                "\u{25a0} You've hit your usage limit.\n\u{203a} \n  ? for shortcuts",
                TurnOutcome::Limited,
            ),
            (
                "grep -rn resource_exhausted crates\nNo matches, the code is fine.",
                TurnOutcome::Unknown,
            ),
        ] {
            assert_eq!(
                turn_outcome(&text.lines().map(str::to_owned).collect::<Vec<_>>()),
                expected,
                "{text}"
            );
        }
    }
}

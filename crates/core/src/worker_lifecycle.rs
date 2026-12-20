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
    if crate::quota::terminal_limit_message(&current.join("\n")).is_some() {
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
        ] {
            assert_eq!(
                turn_outcome(&text.lines().map(str::to_owned).collect::<Vec<_>>()),
                expected,
                "{text}"
            );
        }
    }
}

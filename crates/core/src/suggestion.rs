//! The next message an agent suggests by itself when it has finished. Noyce never writes one: it
//! shows the agent's own words, and only while the agent still offers them.
//!
//! Claude Code hands the text to its `SubagentStop` hook (the helper that writes it is an unnamed
//! subagent), but so does every other unnamed helper, `/btw` included. The text is therefore
//! offered only while the agent's own message box shows the same words with the cursor still at
//! the start: a typed or accepted text moves the cursor, and a placeholder never came by the hook.

use serde_json::Value;

/// Longer than any suggestion; anything above it is some other helper's answer.
const MAX_CHARS: usize = 500;

/// `text` with every run of spaces and line breaks as one space.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What a Claude Code hook says about the suggested message: `Some` when an unnamed helper has
/// finished, with its text (empty when it had nothing to suggest), and `None` for every other
/// event.
#[must_use]
pub fn from_claude_hook(payload: &Value) -> Option<String> {
    if payload["hook_event_name"] != "SubagentStop" || payload["agent_type"] != "" {
        return None;
    }
    let text = one_line(payload["last_assistant_message"].as_str().unwrap_or(""));
    let usable = text.chars().count() <= MAX_CHARS && !text.chars().any(char::is_control);
    Some(if usable { text } else { String::new() })
}

/// Whether the agent's message box, on the screen `rows` with the cursor at `cursor` (row, column),
/// offers `text`: the box holds those words, cut with an ellipsis in a narrow terminal, and the
/// cursor is before them.
#[must_use]
pub fn is_offered(rows: &[String], cursor: (u16, u16), text: &str) -> bool {
    let Some(row) = rows.get(usize::from(cursor.0)) else {
        return false;
    };
    let before: String = row.chars().take(usize::from(cursor.1)).collect();
    let after: String = row.chars().skip(usize::from(cursor.1)).collect();
    if text.is_empty() || !matches!(before.trim(), "❯" | ">") {
        return false;
    }
    let shown = one_line(&after);
    match shown.strip_suffix('…') {
        Some(start) if !start.trim().is_empty() => text.starts_with(start.trim_end()),
        _ => shown == text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rows(input: &str) -> Vec<String> {
        vec!["────".to_owned(), input.to_owned(), "────".to_owned()]
    }

    /// Recorded from Claude Code 2.1.358: a finished turn without a suggestion, one with it, and
    /// the answer to `/btw`, which looks the same and is told apart by the screen.
    #[test]
    fn the_hook_names_the_suggestion_and_nothing_else() {
        let recorded =
            include_str!("../../../fixtures/claude-code/v2.1.358/subagent-stop-hooks.jsonl");
        let texts: Vec<_> = recorded
            .lines()
            .map(|line| from_claude_hook(&serde_json::from_str(line).expect("payload")))
            .collect();
        assert_eq!(
            texts,
            [
                Some(String::new()),
                Some("now add cherries at the end".to_owned()),
                Some("four".to_owned())
            ]
        );
        for other in [
            json!({"hook_event_name": "Stop", "agent_type": "", "last_assistant_message": "Done."}),
            json!({"hook_event_name": "SubagentStop", "agent_type": "Explore", "last_assistant_message": "Found."}),
            // Versions that do not name the helper cannot be told apart.
            json!({"hook_event_name": "SubagentStop", "last_assistant_message": "Found."}),
            json!("SubagentStop"),
        ] {
            assert_eq!(from_claude_hook(&other), None, "{other}");
        }
    }

    #[test]
    fn long_or_odd_text_is_no_suggestion() {
        let of = |text: &str| {
            from_claude_hook(
                &json!({"hook_event_name": "SubagentStop", "agent_type": "", "last_assistant_message": text}),
            )
        };
        assert_eq!(of(" run\n the  tests ").as_deref(), Some("run the tests"));
        assert_eq!(of(&"word ".repeat(200)).as_deref(), Some(""));
        assert_eq!(of("run \u{1b}[31mthis").as_deref(), Some(""));
    }

    #[test]
    fn only_the_same_words_after_the_cursor_are_offered() {
        let text = "make baskets.txt with three basket sizes";
        let start = (1, 2);
        assert!(is_offered(&rows(&format!("❯\u{a0}{text}")), start, text));
        // A narrow terminal cuts it.
        assert!(is_offered(
            &rows("❯ make baskets.txt with three bas…"),
            start,
            text
        ));
        // Typed or taken over in the terminal: the cursor is behind it.
        assert!(!is_offered(&rows(&format!("❯ {text}")), (1, 42), text));
        // Something else is in the box: a placeholder, other words, nothing, a menu choice.
        for other in [
            "❯ Try \"fix lint errors\"",
            "❯ make tea…",
            "❯ …",
            "❯ ",
            "  1. Yes",
        ] {
            assert!(!is_offered(&rows(other), start, text), "{other}");
        }
        assert!(!is_offered(&rows("❯ "), start, ""));
        assert!(!is_offered(&[], start, text));
    }
}

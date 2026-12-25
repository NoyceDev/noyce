//! The message an agent is writing right now, the same for every agent: its text so far and a
//! position number that rises with every change a reader may see. It lives in memory only and is
//! never the truth: the finished message comes from the agent's own log and takes its place.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// Longer than any reply worth showing while it grows; more is left to the finished message.
const MAX_BYTES: usize = 256 * 1024;
/// From here on only whole lines are given out, so a long reply is not sent again per sentence.
const LONG: usize = 2_000;

/// One piece of a message, as an agent hands it over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Piece {
    /// The agent's own name for the message.
    pub message: String,
    /// Which piece of it this is; `None` where pieces arrive in order.
    pub index: Option<u64>,
    /// The text it adds.
    pub delta: String,
    /// The message ends with this piece.
    pub last: bool,
}

/// The piece a Claude Code `MessageDisplay` hook reports, if `payload` is one.
#[must_use]
pub fn from_claude_hook(payload: &Value) -> Option<Piece> {
    if payload["hook_event_name"] != "MessageDisplay" {
        return None;
    }
    Some(Piece {
        message: payload["message_id"].as_str()?.to_owned(),
        index: Some(payload["index"].as_u64()?),
        delta: payload["delta"].as_str()?.to_owned(),
        last: payload["final"] == true,
    })
}

/// The message being written.
#[derive(Debug, Default)]
pub struct Writing {
    message: String,
    /// The message before it, whose pieces may still come late.
    before: String,
    /// Pieces that came before the ones ahead of them: hooks run side by side.
    early: BTreeMap<u64, (String, bool)>,
    next: u64,
    text: String,
    shown: usize,
    at: u64,
}

impl Writing {
    /// Adds a piece. One of another message starts that message; one already taken is ignored.
    pub fn add(&mut self, piece: Piece) {
        if piece.message != self.message {
            if piece.message == self.before {
                return;
            }
            self.start(&piece.message);
        }
        let index = piece.index.unwrap_or(self.next);
        if index < self.next {
            return;
        }
        self.early.insert(index, (piece.delta, piece.last));
        let mut last = false;
        while let Some((delta, end)) = self.early.remove(&self.next) {
            if self.text.len() + delta.len() <= MAX_BYTES {
                self.text.push_str(&delta);
            }
            self.next += 1;
            last = end;
        }
        self.show(last);
    }

    /// Replaces the whole text, for an agent whose text is read rather than handed over.
    pub fn set(&mut self, message: &str, text: &str, last: bool) {
        if message != self.message {
            self.start(message);
        }
        if text.len() <= MAX_BYTES && text != self.text {
            let kept = self.text.get(..self.shown) == text.get(..self.shown);
            text.clone_into(&mut self.text);
            if !kept {
                // Something already shown reads differently now.
                self.shown = 0;
                self.at += 1;
            }
        }
        self.show(last);
    }

    /// Nothing is being written any more.
    pub fn clear(&mut self) {
        if !self.message.is_empty() {
            self.start("");
            // Its name may be used again: not every agent names its messages.
            self.before.clear();
        }
    }

    fn start(&mut self, message: &str) {
        if self.shown > 0 {
            self.at += 1;
        }
        self.before = std::mem::replace(&mut self.message, message.to_owned());
        self.early.clear();
        self.next = 0;
        self.text.clear();
        self.shown = 0;
    }

    fn show(&mut self, last: bool) {
        let shown = if last {
            self.text.len()
        } else {
            released(&self.text)
        };
        if shown > self.shown {
            self.shown = shown;
            self.at += 1;
        }
    }

    /// The position number: it rises whenever [`Self::text`] changes.
    #[must_use]
    pub fn at(&self) -> u64 {
        self.at
    }

    /// The text that may be shown: up to the end of a paragraph, line or sentence.
    #[must_use]
    pub fn text(&self) -> &str {
        self.text.get(..self.shown).unwrap_or_default()
    }
}

/// How much of `text` ends at a paragraph, line or sentence.
#[must_use]
pub fn released(text: &str) -> usize {
    let line = text.rfind('\n').map_or(0, |at| at + 1);
    let rest = &text[line..];
    let fenced = text[..line]
        .lines()
        .filter(|line| line.trim_start().starts_with("```"))
        .count()
        % 2
        == 1;
    // A table row, a heading or code is shown when its line is complete.
    if text.len() > LONG || fenced || rest.trim_start().starts_with(['|', '#', '`']) {
        return line;
    }
    let mut end = 0;
    let mut chars = rest.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let after = at + c.len_utf8();
        let ends = match c {
            '。' | '！' | '？' => true,
            '.' | '!' | '?' => {
                chars.peek().is_some_and(|(_, next)| next.is_whitespace())
                    // The number of a list item, not a sentence.
                    && !rest[..at].trim().chars().all(|c| c.is_ascii_digit())
            }
            _ => false,
        };
        // Not inside bold or code that is still open.
        if ends
            && rest[..after].matches("**").count().is_multiple_of(2)
            && rest[..after].matches('`').count().is_multiple_of(2)
        {
            end = after;
        }
    }
    line + end
}

/// Whether `stored`, a message from the agent's log, is the one `writing` shows the start of.
/// Letters and digits only, without the language of a code block: a screen draws Markdown and
/// wraps lines, the log does not.
#[must_use]
pub fn is_stored(writing: &str, stored: &str) -> bool {
    fn words(text: &str) -> impl Iterator<Item = char> + '_ {
        text.lines()
            .filter(|line| !line.trim_start().starts_with("```"))
            .flat_map(str::chars)
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
    }
    let mut log = words(stored);
    let mut any = false;
    words(writing).all(|c| {
        any = true;
        log.next() == Some(c)
    }) && any
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn piece(message: &str, index: u64, delta: &str, last: bool) -> Piece {
        Piece {
            message: message.into(),
            index: Some(index),
            delta: delta.into(),
            last,
        }
    }

    /// Recorded from Claude Code 2.1.358: the pieces are the message its log holds, byte for byte.
    #[test]
    fn claudes_pieces_make_the_message_in_any_order() {
        let recorded =
            include_str!("../../../fixtures/claude-code/v2.1.358/message-display-hooks.jsonl");
        let pieces: Vec<Piece> = recorded
            .lines()
            .map(|line| {
                from_claude_hook(&serde_json::from_str(line).expect("json")).expect("piece")
            })
            .collect();
        assert!(pieces.len() > 5);
        let whole: String = pieces.iter().map(|piece| piece.delta.as_str()).collect();
        let mut in_order = Writing::default();
        let mut seen = 0;
        for piece in &pieces {
            in_order.add(piece.clone());
            assert!(whole.starts_with(in_order.text()));
            assert!(in_order.at() >= seen);
            seen = in_order.at();
        }
        assert_eq!(in_order.text(), whole);
        let mut swapped = pieces.clone();
        swapped.swap(1, 2);
        swapped.swap(4, 5);
        let mut writing = Writing::default();
        for piece in swapped {
            writing.add(piece);
            assert!(whole.starts_with(writing.text()));
        }
        assert_eq!(writing.text(), whole);
        assert_eq!(from_claude_hook(&json!({"hook_event_name": "Stop"})), None);
    }

    #[test]
    fn another_message_starts_anew_and_late_pieces_are_ignored() {
        let mut writing = Writing::default();
        writing.add(piece("a", 0, "One.\n", false));
        writing.add(piece("a", 1, "Two.", true));
        assert_eq!(writing.text(), "One.\nTwo.");
        let at = writing.at();
        writing.add(piece("a", 1, "Two.", true));
        assert_eq!((writing.text(), writing.at()), ("One.\nTwo.", at));
        writing.add(piece("b", 0, "Next.\n", false));
        assert_eq!(writing.text(), "Next.\n");
        assert!(writing.at() > at);
        writing.add(piece("a", 2, "late", false));
        assert_eq!(writing.text(), "Next.\n");
        writing.clear();
        assert_eq!(writing.text(), "");
        let at = writing.at();
        writing.clear();
        assert_eq!(writing.at(), at);
    }

    #[test]
    fn text_is_released_at_ends_only() {
        for (text, shown) in [
            ("The sky is", ""),
            ("The sky is blue. It", "The sky is blue."),
            ("Version 2.5", ""),
            ("1. First", ""),
            ("Intro.\n\n12. Second one", "Intro.\n\n"),
            ("A **bold. still", ""),
            ("Run `a. b", ""),
            ("Text.\n```\nlet a = 1. ", "Text.\n```\n"),
            ("| a. b | c", ""),
            ("空は青い。それ", "空は青い。"),
        ] {
            assert_eq!(&text[..released(text)], shown, "{text}");
        }
        let long = format!("{}\nOne. Two", "word ".repeat(500));
        assert!(long[..released(&long)].ends_with('\n'));
    }

    /// What is shown never grows without the position rising, and a rewrite counts as a change.
    #[test]
    fn the_position_rises_with_every_change_a_reader_sees() {
        let mut writing = Writing::default();
        writing.set("1", "One. Tw", false);
        assert_eq!((writing.text(), writing.at()), ("One.", 1));
        writing.set("1", "One. Two", false);
        assert_eq!(writing.at(), 1);
        writing.set("1", "One. Two. ", false);
        assert_eq!((writing.text(), writing.at()), ("One. Two.", 2));
        writing.set("1", "**One.** Two. ", false);
        assert_eq!(writing.text(), "**One.** Two.");
        assert!(writing.at() > 2);
        let at = writing.at();
        writing.set("2", "", false);
        assert_eq!(writing.text(), "");
        assert!(writing.at() > at);
    }

    #[test]
    fn the_stored_message_is_known_by_its_words() {
        let log = "Hi! I can **fix bugs**.\n\n- `run` tests";
        assert!(is_stored("Hi! I can fix\nbugs.", log));
        assert!(is_stored(log, log));
        assert!(is_stored("```\nlet a", "```rust\nlet a = 1;\n```"));
        assert!(!is_stored("I can fix bugs", log));
        assert!(!is_stored("", log));
        assert!(!is_stored(&format!("{log} and more"), log));
    }
}

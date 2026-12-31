//! What a background task has printed, made ready to read: whole lines without terminal codes or
//! secrets, and the line still being written. Nothing here is stored.

use crate::redact::redact_chat_content;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Where a task's output is kept. It comes from the agent's own log and never leaves the daemon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskOutput {
    /// A file the agent writes while the task runs.
    File(String),
    /// The number of a Codex terminal session, whose output its host hears.
    Session(u64),
    /// Beside the agent's log, under the task's own name (Antigravity).
    BesideLog,
}

/// The most output kept and read of one task: its end matters.
pub const KEPT_BYTES: usize = 256 * 1024;
/// The most of an unfinished line that is shown.
const LINE_BYTES: usize = 8 * 1024;

/// How many commands of one agent keep their output.
const KEPT_COMMANDS: usize = 32;

/// The output of the commands an agent runs, for one that tells it only while it is written
/// (Codex). In memory only.
#[derive(Debug, Default)]
pub struct CommandOutputs(Vec<CommandOutput>);

/// One command's output as far as it is kept.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandOutput {
    item: String,
    session: Option<u64>,
    /// The position of the first byte of `text`.
    pub start: u64,
    /// The end of what the command has printed.
    pub text: String,
    /// The command has ended.
    pub ended: bool,
}

impl CommandOutput {
    /// The position after the last byte.
    #[must_use]
    pub fn end(&self) -> u64 {
        self.start + self.text.len() as u64
    }
}

impl CommandOutputs {
    /// Hears one of Codex's app-server messages.
    pub fn hear_codex(&mut self, method: &str, params: &Value) {
        let item = |at: &str| params.pointer(at).and_then(Value::as_str);
        match method {
            "item/started" if item("/item/type") == Some("commandExecution") => {
                if let Some(id) = item("/item/id") {
                    let session = item("/item/processId").and_then(|id| id.parse().ok());
                    self.started(id, session);
                }
            }
            "item/commandExecution/outputDelta" => {
                if let (Some(id), Some(delta)) = (item("/itemId"), item("/delta"))
                    && let Some(command) = self.0.iter_mut().rfind(|it| it.item == id)
                {
                    command.add(delta);
                }
            }
            "item/completed" => {
                if let Some(id) = item("/item/id")
                    && let Some(command) = self.0.iter_mut().rfind(|it| it.item == id)
                {
                    command.ended = true;
                }
            }
            _ => {}
        }
    }

    fn started(&mut self, item: &str, session: Option<u64>) {
        if self.0.len() >= KEPT_COMMANDS {
            // The oldest that ended goes first: one that runs may still be read.
            let oldest = self.0.iter().position(|it| it.ended).unwrap_or(0);
            self.0.remove(oldest);
        }
        self.0.push(CommandOutput {
            item: item.to_owned(),
            session,
            ..CommandOutput::default()
        });
    }

    /// The output of the terminal session `number`: Codex may give a number again.
    #[must_use]
    pub fn of_session(&self, number: u64) -> Option<&CommandOutput> {
        self.0.iter().rfind(|it| it.session == Some(number))
    }
}

impl CommandOutput {
    fn add(&mut self, delta: &str) {
        self.text.push_str(delta);
        // Dropped in larger steps, so a busy command does not move its whole text each time.
        if self.text.len() > KEPT_BYTES + KEPT_BYTES / 4 {
            let mut drop = self.text.len() - KEPT_BYTES;
            while !self.text.is_char_boundary(drop) {
                drop += 1;
            }
            self.text.drain(..drop);
            self.start += drop as u64;
        }
    }
}

/// A piece of a task's output for one reader.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OutputPiece {
    /// Whole lines after what the reader has, each with its line end.
    pub text: String,
    /// The line being written. It replaces the one from before.
    pub line: String,
    /// The position after `text`: what the reader has next time.
    pub next: u64,
    /// `text` starts afresh: the reader drops what it has.
    pub fresh: bool,
    /// Earlier output is not in `text`.
    pub cut: bool,
}

/// The lines of `bytes` a reader who has everything up to `after` still needs. `start` is the
/// position of the first byte: what came before it is not kept.
#[must_use]
pub fn piece(bytes: &[u8], start: u64, after: Option<u64>) -> OutputPiece {
    let end = start + bytes.len() as u64;
    let after = after.filter(|at| (start..=end).contains(at));
    let mut out = OutputPiece {
        next: after.unwrap_or(start),
        fresh: after.is_none(),
        cut: start > 0,
        ..OutputPiece::default()
    };
    let mut at = start;
    let mut before = String::new();
    let mut in_key = false;
    for (index, raw) in bytes.split_inclusive(|byte| *byte == b'\n').enumerate() {
        let whole = raw.ends_with(b"\n");
        let begins = at;
        at += raw.len() as u64;
        // What is left of a line whose start is gone says nothing, and may be half a secret.
        if index == 0 && start > 0 {
            out.next = out.next.max(if whole { at } else { start });
            continue;
        }
        let line = plain(if whole { raw } else { last_part(raw) });
        let hidden = in_key;
        if line.contains("-----BEGIN") && line.contains("PRIVATE KEY") {
            in_key = true;
        } else if line.contains("-----END") {
            in_key = false;
        }
        if whole && begins < out.next {
            before = line;
            continue;
        }
        // The word that announces a secret can end the line before it.
        let pair = redact_chat_content(&format!("{before}\n{line}"));
        let shown = match pair.rsplit_once('\n') {
            _ if hidden && in_key => "<REDACTED>",
            Some((_, shown)) => shown,
            None => "",
        };
        if whole {
            out.text.push_str(shown);
            out.text.push('\n');
            out.next = at;
            before = line;
        } else {
            shown.clone_into(&mut out.line);
        }
    }
    out
}

/// The end of a line too long to show whole, from the start of a word.
fn last_part(raw: &[u8]) -> &[u8] {
    if raw.len() <= LINE_BYTES {
        return raw;
    }
    let end = &raw[raw.len() - LINE_BYTES..];
    end.iter()
        .position(|byte| byte.is_ascii_whitespace() || *byte == b'\r')
        .map_or(&end[end.len()..], |space| &end[space + 1..])
}

/// A line as a terminal leaves it: no codes, and only what was drawn last over the same place.
fn plain(raw: &[u8]) -> String {
    let text = String::from_utf8_lossy(raw);
    let text = text.trim_end_matches(['\n', '\r']);
    let mut line = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(character) = chars.next() {
        match character {
            '\u{1b}' => skip_code(&mut chars),
            '\r' => line.clear(),
            '\u{8}' => {
                line.pop();
            }
            '\t' => line.push('\t'),
            other if other.is_control() => {}
            other => line.push(other),
        }
    }
    line
}

/// Skips the terminal code that starts here, its escape character already taken.
fn skip_code(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    match chars.next() {
        // Colours, moves and erasing end with a letter or one of `@`..`~`.
        Some('[') => {
            for character in chars.by_ref() {
                if ('@'..='~').contains(&character) {
                    break;
                }
            }
        }
        // A title or a link ends with a bell or `ESC \\`.
        Some(']' | 'P' | '_' | '^') => {
            while let Some(character) = chars.next() {
                if character == '\u{7}' {
                    break;
                }
                if character == '\u{1b}' {
                    chars.next_if_eq(&'\\');
                    break;
                }
            }
        }
        // Choosing a character set names it in one more character.
        Some('(' | ')') => {
            chars.next();
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reader_gets_whole_lines_once_and_the_unfinished_one_each_time() {
        let first = piece(b"one\ntwo\nthr", 0, None);
        assert_eq!(
            (first.text.as_str(), first.line.as_str()),
            ("one\ntwo\n", "thr")
        );
        assert_eq!((first.next, first.fresh, first.cut), (8, true, false));
        let second = piece(b"one\ntwo\nthree\nfo", 0, Some(first.next));
        assert_eq!(
            (second.text.as_str(), second.line.as_str()),
            ("three\n", "fo")
        );
        assert_eq!((second.next, second.fresh, second.cut), (14, false, false));
        let same = piece(b"one\ntwo\nthree\nfo", 0, Some(14));
        assert_eq!((same.text.as_str(), same.next), ("", 14));
    }

    #[test]
    fn output_that_was_dropped_or_replaced_starts_afresh() {
        // The first line may be half a line.
        let late = piece(b"alf\nnew\n", 100, None);
        assert_eq!(late.text, "new\n");
        assert!(late.fresh && late.cut);
        assert_eq!(late.next, 108);
        // The reader has less than what is still kept.
        let behind = piece(b"alf\nnew\n", 100, Some(40));
        assert!(behind.fresh && behind.cut);
        // The file is shorter than before: the task wrote it anew.
        let anew = piece(b"again\n", 0, Some(500));
        assert_eq!((anew.text.as_str(), anew.fresh), ("again\n", true));
    }

    #[test]
    fn terminal_codes_go_and_a_redrawn_line_shows_its_last_state() {
        let text = piece(
            b"\x1b[1;32mok\x1b[0m done\r\n\x1b]0;title\x07 10%\r 50%\r100%\nab\x08c\n\x1b[2K",
            0,
            None,
        );
        assert_eq!(text.text, "ok done\n100%\nac\n");
        assert_eq!(text.line, "");
        // A progress line that ends in a return is still what the person sees.
        assert_eq!(piece(b" 10%\r 50%\r", 0, None).line, " 50%");
        // Bytes that are no text do no harm.
        assert_eq!(piece(b"a\xff\xfeb\n", 0, None).text, "a\u{fffd}\u{fffd}b\n");
    }

    #[test]
    fn secrets_stay_hidden_however_the_output_arrives() {
        let key = "sk-ant-REDACTED";
        let all = format!(
            "start {key}\nlogin --password\nhunter2 x\n-----BEGIN RSA PRIVATE KEY-----\nMIIEabc\nxyz12\n-----END RSA PRIVATE KEY-----\nend\n"
        );
        let whole = piece(all.as_bytes(), 0, None).text;
        for secret in [key, "hunter2", "MIIEabc", "xyz12"] {
            assert!(!whole.contains(secret), "{secret} in {whole}");
        }
        assert!(whole.starts_with("start ") && whole.ends_with("\nend\n"));
        // Read one line at a time, nothing more shows than when read at once.
        let mut read = String::new();
        let mut after = None;
        for (at, byte) in all.bytes().enumerate() {
            let now = piece(&all.as_bytes()[..=at], 0, after);
            assert!(!now.line.contains("hunter2") && !now.line.contains("MIIEabc"));
            read.push_str(&now.text);
            after = Some(now.next);
            let _ = byte;
        }
        assert_eq!(read, whole);
    }

    #[test]
    fn a_codex_command_is_heard_while_it_runs_and_after_the_turn() {
        use serde_json::json;
        let mut heard = CommandOutputs::default();
        let start = |id: &str, session: &str| json!({"item":{"type":"commandExecution","id":id,"processId":session}});
        heard.hear_codex("item/started", &start("a", "7"));
        heard.hear_codex(
            "item/started",
            &json!({"item":{"type":"agentMessage","id":"m"}}),
        );
        for delta in ["tick 1", "\r\n", "ti"] {
            heard.hear_codex(
                "item/commandExecution/outputDelta",
                &json!({"itemId":"a","delta":delta}),
            );
        }
        let now = heard.of_session(7).expect("kept").clone();
        assert_eq!(
            (now.text.as_str(), now.end(), now.ended),
            ("tick 1\r\nti", 10, false)
        );
        heard.hear_codex(
            "item/completed",
            &json!({"item":{"type":"commandExecution","id":"a"}}),
        );
        assert!(heard.of_session(7).expect("kept").ended);
        assert_eq!(heard.of_session(8), None);
        // The number is used again: the newest command is meant.
        heard.hear_codex("item/started", &start("b", "7"));
        assert_eq!(heard.of_session(7).expect("kept").text, "");
        // Only the end of a long output stays, and its position goes on.
        let line = "é".repeat(500) + "\n";
        for _ in 0..1_000 {
            heard.hear_codex(
                "item/commandExecution/outputDelta",
                &json!({"itemId":"b","delta":line}),
            );
        }
        let long = heard.of_session(7).expect("kept");
        assert_eq!(long.end(), 1_001_000);
        assert!(long.text.len() >= KEPT_BYTES && long.text.len() <= KEPT_BYTES * 5 / 4);
        // A running command outlives those that ended.
        for n in 0..100 {
            heard.hear_codex("item/started", &start(&format!("c{n}"), "9"));
            heard.hear_codex("item/completed", &json!({"item":{"id":format!("c{n}")}}));
        }
        assert!(heard.of_session(7).is_some());
        assert!(heard.0.len() <= KEPT_COMMANDS);
    }

    #[test]
    fn a_very_long_line_shows_its_end() {
        let long = "x ".repeat(LINE_BYTES);
        let line = piece(long.as_bytes(), 0, None).line;
        assert!(line.len() <= LINE_BYTES && line.len() > LINE_BYTES / 2);
    }
}

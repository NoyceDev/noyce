//! Reads the reply Codex is writing from its terminal screen. Codex hands its text to nobody else
//! while it writes: it has no hook for it, and its own log gets it many seconds late.
//!
//! The rules were taken from Codex 0.179 at several window sizes. What does not follow them is not
//! shown: the finished message then appears from the log, as it always did.

use crate::writing::{is_stored, released};

/// What colour a run of text has, as far as it says what the text is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ink {
    /// The terminal's own colour.
    Plain,
    /// One of the theme's colours: bold, a link, a bullet.
    Theme,
    /// An exact colour: code.
    Exact,
}

/// A run of text drawn one way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    /// The text.
    pub text: String,
    /// Drawn bold.
    pub bold: bool,
    /// Its colour.
    pub ink: Ink,
}

/// One row of the screen.
pub type Row = Vec<Run>;

/// What a screen says about the reply.
#[derive(Debug, PartialEq, Eq)]
pub enum Seen {
    /// Not readable now (a menu, a redraw): what was known still holds.
    Unclear,
    /// The agent is not writing a message.
    Nothing,
    /// The reply so far, in Markdown. The number changes with every message.
    Reply(u64, String),
}

/// Follows one reply from screen to screen, also after its start has scrolled away.
#[derive(Debug, Default)]
pub struct ScreenReply {
    rows: Vec<Row>,
    number: u64,
    /// Rows went by unseen: nothing more is added to this message.
    lost: bool,
    /// The part given out to be shown, and how many screens in a row contradicted it.
    said: String,
    doubts: u8,
    /// The text of the screen before.
    before: String,
}

/// How much of `text` the screen before said too, by its letters and digits.
fn agreed(text: &str, before: &str) -> usize {
    let mut known = before.chars().filter(|c| c.is_alphanumeric());
    text.char_indices()
        .find(|(_, c)| c.is_alphanumeric() && known.next() != Some(*c))
        .map_or(text.len(), |(at, _)| at)
}

fn plain(row: &Row) -> String {
    let text: String = row.iter().map(|run| run.text.as_str()).collect();
    text.trim_end().to_owned()
}

/// Steps Codex draws with the bullet it also gives a message, in bold.
const STEPS: [&str; 16] = [
    "Ran",
    "Running",
    "Explored",
    "Exploring",
    "Edited",
    "Editing",
    "Added",
    "Deleted",
    "Called",
    "Calling",
    "Updated",
    "Proposed",
    "Searched",
    "Searching",
    "Waited",
    "Viewed",
];

fn starts_message(row: &Row) -> bool {
    let text = plain(row);
    let Some(rest) = text.strip_prefix("• ") else {
        return false;
    };
    let first = rest.split_whitespace().next().unwrap_or("");
    let bold = row
        .iter()
        .find(|run| run.text.chars().any(char::is_alphanumeric))
        .is_some_and(|run| run.bold);
    !(rest.contains("esc to interrupt") || bold && STEPS.contains(&first))
}

/// The status rows Codex keeps between the reply and its message box.
fn is_status(text: &str) -> bool {
    let text = text.trim_start();
    text.is_empty()
        || text.starts_with('⚠')
        || text.starts_with("Worked for ")
        || (text.starts_with(['•', '◦']) && text.contains("esc to interrupt"))
}

impl ScreenReply {
    /// Takes the screen as it is now, `cols` wide.
    pub fn read(&mut self, screen: &[Row], cols: usize) -> Seen {
        let text: Vec<String> = screen.iter().map(plain).collect();
        // The message box is the last row that starts with the prompt mark.
        let Some(end) = text.iter().rposition(|row| row.starts_with('›')) else {
            return Seen::Unclear;
        };
        let end = text[..end]
            .iter()
            .rposition(|row| !is_status(row))
            .map_or(0, |at| at + 1);
        let start = screen[..end]
            .iter()
            .rposition(|row| plain(row).starts_with("• "));
        let after = start.unwrap_or(0);
        // A step or a question below the last message: that message is finished.
        let finished = |row: &String| {
            let said = row.trim_start();
            row.starts_with('›') || said.starts_with("▸ ") || said.starts_with("└ ")
        };
        if start.is_some() && text[after..end].iter().any(finished) {
            self.rows.clear();
            return Seen::Nothing;
        }
        match start {
            Some(at) if starts_message(&screen[at]) => {
                let (old, new) = (self.rows.first().map(plain), &text[at]);
                let same = old.is_some_and(|old| old.starts_with(new) || new.starts_with(&old));
                if !same {
                    self.number += 1;
                    self.said.clear();
                    self.before.clear();
                    self.doubts = 0;
                }
                self.rows = screen[at..end].to_vec();
                self.lost = false;
            }
            Some(_) => {
                self.rows.clear();
                return Seen::Nothing;
            }
            None if self.rows.is_empty() || end == 0 => return Seen::Unclear,
            None => self.follow(&screen[..end]),
        }
        let text = markdown(&self.rows, cols);
        let before = std::mem::replace(&mut self.before, text.clone());
        // Codex leaves rows out for a moment while it moves them up. One screen that takes back
        // what was shown is not believed; several in a row are.
        let holds = self.said.is_empty() || is_stored(&self.said, &text);
        if !holds && self.doubts < 3 {
            self.doubts += 1;
            return Seen::Unclear;
        }
        self.doubts = 0;
        // It also draws new rows before the ones above them: only what two screens say counts.
        let both = &text[..agreed(&text, &before)];
        let shown = &both[..released(both)];
        if holds && shown.len() < self.said.len() {
            return Seen::Unclear;
        }
        shown.clone_into(&mut self.said);
        Seen::Reply(self.number, both.to_owned())
    }

    /// Joins a screen that no longer shows the start to the rows known so far.
    fn follow(&mut self, body: &[Row]) {
        /// Rows at the top that may be the person's own message, which Codex keeps in view.
        const PINNED: usize = 8;
        const BACK: usize = 250;
        if self.lost {
            return;
        }
        let mut best = (0, 0, 0);
        for skip in 0..body.len().min(PINNED) {
            for from in self.rows.len().saturating_sub(BACK)..self.rows.len() {
                let same = self.rows[from..]
                    .iter()
                    .zip(&body[skip..])
                    .take_while(|(old, new)| plain(old) == plain(new))
                    .count();
                let said = body[skip..skip + same]
                    .iter()
                    .filter(|row| !plain(row).trim().is_empty())
                    .count();
                if said >= 2 && (same, from) > (best.0, best.1) {
                    best = (same, from, skip);
                }
            }
        }
        let (same, from, skip) = best;
        if same == 0 {
            self.lost = true;
            return;
        }
        self.rows.truncate(from);
        self.rows.extend_from_slice(&body[skip..]);
    }
}

fn is_wide(c: char) -> bool {
    matches!(u32::from(c), 0x1100..=0x115F | 0x2E80..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF
        | 0xFE30..=0xFE6F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6 | 0x1F300..=0x1F64F | 0x1F900..=0x1F9FF
        | 0x20000..=0x3FFFD)
}

fn width(text: &str) -> usize {
    text.chars().map(|c| if is_wide(c) { 2 } else { 1 }).sum()
}

/// Whether `next` goes on in the paragraph of `row`: its first word had no room there.
fn wrapped(row: &str, next: &str, cols: usize) -> bool {
    let word = next.split_whitespace().next().unwrap_or("");
    let first = word.chars().next().unwrap_or(' ');
    let need = if is_wide(first) { 2 } else { 1 + width(word) };
    width(row) + need > cols.saturating_sub(1)
}

/// `text` so that Markdown shows its characters as they are.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for word in text.split_inclusive(' ') {
        let address = word.contains("://");
        for c in word.chars() {
            if !address && matches!(c, '\\' | '`' | '*' | '_' | '<' | '[' | ']' | '~' | '|') {
                out.push('\\');
            }
            out.push(c);
        }
    }
    out
}

/// A row's text in Markdown, without its first `skip` characters.
fn inline(row: &Row, skip: usize) -> String {
    let mut out = String::new();
    let mut left = skip;
    for run in row {
        let text: String = run.text.chars().skip(left).collect();
        left = left.saturating_sub(run.text.chars().count());
        let said = text.trim();
        if said.is_empty() || !run.bold {
            out.push_str(&escape(&text));
            continue;
        }
        let lead = text.len() - text.trim_start().len();
        out.push_str(&text[..lead]);
        out.push_str(&format!("**{}**", escape(said)));
        out.push_str(&text[lead + said.len()..]);
    }
    out.trim_end().to_owned()
}

/// Whether every word of the row is code.
fn is_code(row: &Row) -> bool {
    let mut said = row
        .iter()
        .filter(|run| !run.text.trim().is_empty())
        .peekable();
    said.peek().is_some() && said.all(|run| run.ink == Ink::Exact)
}

fn is_rule(text: &str) -> bool {
    let text = text.trim();
    !text.is_empty() && text.chars().all(|c| matches!(c, '━' | '─' | '┼' | ' '))
}

/// The rows of a message in Markdown. Codex draws every row two columns in, the first after its
/// bullet.
fn markdown(rows: &[Row], cols: usize) -> String {
    let text: Vec<String> = rows
        .iter()
        .map(|row| plain(row).chars().skip(2).collect())
        .collect();
    let mut out = String::new();
    let mut at = 0;
    while at < rows.len() {
        if text[at].trim().is_empty() {
            at += 1;
            continue;
        }
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        // Code, blank rows between its parts included, and tables: as drawn.
        let block = text[at..]
            .iter()
            .position(|row| row.trim().is_empty())
            .map_or(rows.len(), |len| at + len);
        let code = is_code(&rows[at]);
        if code || text[at..block].iter().any(|row| is_rule(row)) {
            let mut to = block;
            while code {
                let Some(next) = (to..rows.len()).find(|at| !text[*at].trim().is_empty()) else {
                    break;
                };
                if !is_code(&rows[next]) {
                    break;
                }
                to = (next..rows.len())
                    .find(|at| text[*at].trim().is_empty())
                    .unwrap_or(rows.len());
            }
            out.push_str("```\n");
            for row in &text[at..to] {
                out.push_str(row);
                out.push('\n');
            }
            // Closed once something follows it, so a line still being written stays inside.
            if to < rows.len() {
                out.push_str("```");
            }
            at = to;
            continue;
        }
        for row in at..block {
            let body = text[row].trim_start();
            let indent = text[row].chars().count() - body.chars().count();
            let bullet = body.starts_with("• ");
            let heading = body.trim_start_matches('#').starts_with(' ') && body.starts_with('#');
            let item = bullet || heading || {
                let digits = body.chars().take_while(char::is_ascii_digit).count();
                (1..=3).contains(&digits) && body[digits..].starts_with(". ")
            };
            if row > at {
                let next = body.strip_prefix("> ").unwrap_or(body);
                let goes_on = !item && wrapped(&plain(&rows[row - 1]), next, cols);
                let joined = goes_on
                    && text[row - 1].chars().last().is_some_and(is_wide)
                    && body.chars().next().is_some_and(is_wide);
                out.push_str(match (item, goes_on, joined) {
                    (_, _, true) => "",
                    (_, true, _) => " ",
                    (true, ..) => "\n",
                    _ => "  \n",
                });
                if goes_on {
                    // The mark of a quote stands on each of its rows.
                    let quoted =
                        body.starts_with("> ") && text[row - 1].trim_start().starts_with("> ");
                    let skip = if quoted { 4 } else { 2 };
                    out.push_str(&inline(&rows[row], skip + indent));
                    continue;
                }
            }
            out.push_str(&" ".repeat(indent));
            if bullet {
                out.push_str("- ");
                out.push_str(&inline(&rows[row], 4 + indent));
            } else if heading {
                out.push_str(&escape(body));
            } else {
                out.push_str(&inline(&rows[row], 2 + indent));
            }
        }
        at = block;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(text: &str) -> Row {
        vec![Run {
            text: text.into(),
            bold: false,
            ink: Ink::Plain,
        }]
    }

    fn screen(rows: &[&str]) -> Vec<Row> {
        rows.iter().map(|text| row(text)).collect()
    }

    fn reply(seen: Seen) -> (u64, String) {
        match seen {
            Seen::Reply(number, text) => (number, text),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_reply_is_followed_after_its_start_scrolled_away() {
        let mut reader = ScreenReply::default();
        let first = [
            "› Go",
            "",
            "• One two",
            "  three",
            "",
            "  Second.",
            "",
            "› Ask",
        ];
        let (number, text) = twice(&mut reader, &first, 12);
        assert_eq!(text, "One two three\n\nSecond.");
        let next = [
            "› Go",
            "  three",
            "",
            "  Second.",
            "",
            "  Third.",
            "",
            "› Ask",
        ];
        assert_eq!(
            twice(&mut reader, &next, 12),
            (number, "One two three\n\nSecond.\n\nThird.".into())
        );
        // Rows went by unseen: the text stays as it was, also when known rows come back.
        let gap = ["› Go", "  Ninth.", "", "  Tenth.", "", "› Ask"];
        let held = twice(&mut reader, &gap, 12);
        assert_eq!(held.1, "One two three\n\nSecond.\n\nThird.");
        assert_eq!(reply(reader.read(&screen(&next), 12)), held);
        // The next message is read again.
        let other = ["› Go", "• Other", "", "› Ask"];
        assert_eq!(twice(&mut reader, &other, 12), (number + 1, "Other".into()));
    }

    /// What the reader says when it has seen the screen twice.
    fn twice(reader: &mut ScreenReply, rows: &[&str], cols: usize) -> (u64, String) {
        reader.read(&screen(rows), cols);
        reply(reader.read(&screen(rows), cols))
    }

    /// Codex 0.179 left four rows out for one frame while it moved them up.
    #[test]
    fn one_screen_that_takes_text_back_is_not_believed() {
        let mut reader = ScreenReply::default();
        let whole = ["• Start.", "  One is here.", "  Two is here.", "", "› Ask"];
        let gap = ["• Start.", "  Two is here.", "", "› Ask"];
        let (number, text) = twice(&mut reader, &whole, 80);
        assert_eq!(reader.read(&screen(&gap), 80), Seen::Unclear);
        // The text stays as it is until two screens say all of it again.
        assert_eq!(reader.read(&screen(&whole), 80), Seen::Unclear);
        assert_eq!(reply(reader.read(&screen(&whole), 80)), (number, text));
        for _ in 0..3 {
            assert_eq!(reader.read(&screen(&gap), 80), Seen::Unclear);
        }
        assert_eq!(
            reply(reader.read(&screen(&gap), 80)),
            (number, "Start.  \nTwo is here.".into())
        );
    }

    /// Codex 0.179 drew the next paragraph for one frame without the one before it.
    #[test]
    fn a_row_drawn_before_the_one_above_it_is_not_shown() {
        let mut reader = ScreenReply::default();
        let start = ["• Start.", "", "› Ask"];
        let (number, text) = twice(&mut reader, &start, 80);
        assert_eq!(text, "Start.");
        let early = ["• Start.", "", "  Third.", "", "› Ask"];
        let shown = reply(reader.read(&screen(&early), 80));
        assert_eq!((shown.0, shown.1.trim()), (number, "Start."));
        let whole = ["• Start.", "", "  Second.", "", "  Third.", "", "› Ask"];
        let shown = reply(reader.read(&screen(&whole), 80));
        assert_eq!((shown.0, shown.1.trim()), (number, "Start."));
        // A reply that grows on every screen is shown one screen late.
        let more = [
            "• Start.",
            "",
            "  Second.",
            "",
            "  Third.",
            "",
            "  Fourth.",
            "",
            "› Ask",
        ];
        let shown = reply(reader.read(&screen(&more), 80));
        assert_eq!(shown.1.trim(), "Start.\n\nSecond.\n\nThird.");
    }

    #[test]
    fn steps_and_menus_are_no_reply() {
        let mut bold = row("• ");
        bold.push(Run {
            text: "Ran".into(),
            bold: true,
            ink: Ink::Plain,
        });
        bold.push(Run {
            text: " cargo test".into(),
            bold: false,
            ink: Ink::Plain,
        });
        let mut reader = ScreenReply::default();
        assert_eq!(
            reader.read(&[bold, row(""), row("› Ask")], 80),
            Seen::Nothing
        );
        let step = ["• I look first.", "", "    ▸ Ran echo one", "", "› Ask"];
        assert_eq!(reader.read(&screen(&step), 80), Seen::Nothing);
        let asked = ["• The last reply.", "", "› Next question", "", "› Ask"];
        assert_eq!(reader.read(&screen(&asked), 80), Seen::Nothing);
        let working = ["• Working (2s • esc to interrupt)", "", "› Ask"];
        assert_eq!(reader.read(&screen(&working), 80), Seen::Unclear);
        assert_eq!(reader.read(&screen(&["a menu"]), 80), Seen::Unclear);
    }

    /// Codex 0.179 drew these replies itself, from a scripted model: a step, then a long reply with
    /// every kind of block, at three window sizes. Each screen must show the start of the message
    /// the model sent, and the last one all of it.
    #[test]
    fn recorded_replies_are_read_as_they_were_written() {
        let sent = include_str!("../../../fixtures/codex/v0.179/growing-reply.md");
        for (name, recorded) in [
            (
                "24x80",
                include_str!("../../../fixtures/codex/v0.179/growing-reply-24x80.jsonl"),
            ),
            (
                "40x120",
                include_str!("../../../fixtures/codex/v0.179/growing-reply-40x120.jsonl"),
            ),
            (
                "30x50",
                include_str!("../../../fixtures/codex/v0.179/growing-reply-30x50.jsonl"),
            ),
        ] {
            let cols = name
                .split_once('x')
                .and_then(|(_, cols)| cols.parse().ok())
                .expect("size");
            let mut reader = ScreenReply::default();
            let (mut last, mut steps) = (String::new(), 0);
            for line in recorded.lines() {
                let rows: Vec<Vec<(String, u8)>> = serde_json::from_str(line).expect("json");
                let rows: Vec<Row> = rows
                    .into_iter()
                    .map(|row| {
                        row.into_iter()
                            .map(|(text, kind)| Run {
                                text,
                                bold: kind >= 10,
                                ink: [Ink::Plain, Ink::Theme, Ink::Exact][usize::from(kind % 10)],
                            })
                            .collect()
                    })
                    .collect();
                if let Seen::Reply(_, text) = reader.read(&rows, cols) {
                    let shown = &text[..released(&text)];
                    let known = shown.is_empty()
                        || is_stored(shown, sent)
                        || is_stored(
                            shown,
                            "I'll look at the folder first, then explain the build.",
                        );
                    assert!(known, "{name}: {shown}");
                    steps += usize::from(shown.len() > last.len());
                    if !shown.is_empty() {
                        shown.clone_into(&mut last);
                    }
                }
            }
            assert!(steps > 10, "{name} grew {steps} times");
            assert!(last.len() > sent.len() * 8 / 10, "{name}: {last}");
            for part in [
                "You need **three things** on the computer",
                "- A first point that is long enough to be wrapped over more than one line in a normal",
                "    - A nested point",
                "```\ndef build(name, clean=False):\n    if clean:",
                "2 \\* 3 \\* 4 = 24, snake\\_case\\_names, \\<angle",
                "日本語のテキスト",
            ] {
                assert!(last.contains(part), "{name} lacks {part}: {last}");
            }
        }
    }
}

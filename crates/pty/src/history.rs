//! The lines that left a terminal's screen at the top. The screen library keeps none that can be
//! read back, so a terminal opened late had nothing to scroll to.

use crate::reflow;
use std::collections::VecDeque;
use vt100::Parser;

/// The most lines, and bytes of them, that are kept.
const LINES: usize = 2000;
const BYTES: usize = 256 * 1024;

#[derive(Debug, Default)]
enum State {
    #[default]
    Text,
    Escape,
    /// `ESC [` and what followed it.
    Sequence(Vec<u8>),
    /// A title, a link or another string that is not shown.
    Hidden,
}

#[derive(Debug, Default)]
pub(crate) struct History {
    /// Each line with its colors, and whether it goes on in the next one.
    lines: VecDeque<(Vec<u8>, bool)>,
    bytes: usize,
    state: State,
    /// The rows that scroll, from 0, when the program set them.
    region: Option<(u16, u16)>,
}

impl History {
    /// Draws `data` on `parser`, and keeps each line that this moves out at the top.
    pub(crate) fn feed(&mut self, parser: &mut Parser, data: &[u8]) {
        // What `parser` has not drawn yet starts here.
        let mut from = 0;
        let mut at = 0;
        while at < data.len() {
            let byte = data[at];
            if matches!(byte, 0x18 | 0x1a) {
                self.state = State::Text;
                at += 1;
                continue;
            }
            match &mut self.state {
                State::Text if byte == 0x1b => self.state = State::Escape,
                State::Text if matches!(byte, 0x0a..=0x0c) => {
                    parser.process(&data[from..at]);
                    from = at;
                    self.keep(parser, 1);
                }
                State::Text if byte >= 0x20 && byte != 0x7f => {
                    parser.process(&data[from..at]);
                    at += self.write(parser, &data[at..]);
                    from = at;
                    continue;
                }
                State::Text => {}
                State::Escape => {
                    self.state = match byte {
                        b'[' => State::Sequence(Vec::new()),
                        b']' | b'P' | b'X' | b'^' | b'_' => State::Hidden,
                        // More of the same sequence is to come.
                        0x1b | 0x20..=0x2f => State::Escape,
                        b'c' => {
                            *self = Self::default();
                            State::Text
                        }
                        _ => State::Text,
                    };
                }
                State::Sequence(params) => match byte {
                    0x1b => self.state = State::Escape,
                    0x20..=0x3f => {
                        // Longer ones are nothing this has to understand.
                        if params.len() < 32 {
                            params.push(byte);
                        }
                    }
                    0x40..=0x7e => {
                        let params = std::mem::take(params);
                        self.state = State::Text;
                        parser.process(&data[from..at]);
                        from = at;
                        self.sequence(parser, &params, byte);
                    }
                    _ => {}
                },
                State::Hidden => match byte {
                    0x07 => self.state = State::Text,
                    0x1b => self.state = State::Escape,
                    _ => {}
                },
            }
            at += 1;
        }
        parser.process(&data[from..]);
    }

    /// Draws the text `data` starts with up to the end of the row, and says how long that was.
    fn write(&mut self, parser: &mut Parser, data: &[u8]) -> usize {
        let screen = parser.screen();
        let (_, before) = screen.cursor_position();
        let room = usize::from(screen.size().1.saturating_sub(before));
        let plain = data
            .iter()
            .take(room)
            .take_while(|byte| (0x20..0x7f).contains(*byte))
            .count();
        if plain > 0 {
            parser.process(&data[..plain]);
            return plain;
        }
        // One letter that may take two places, or may start the next row.
        let more = data[1..]
            .iter()
            .take_while(|byte| (0x80..0xc0).contains(*byte));
        let letter = if data[0] < 0x80 { 1 } else { 1 + more.count() };
        let leaving = if room < 2 {
            self.leaving(parser, 1)
        } else {
            Vec::new()
        };
        parser.process(&data[..letter]);
        if parser.screen().cursor_position().1 < before {
            self.extend(leaving);
        }
        letter
    }

    fn sequence(&mut self, parser: &Parser, params: &[u8], end: u8) {
        let text = String::from_utf8_lossy(params);
        let mut numbers = text.split(';').map(|it| it.parse::<u16>().ok());
        let first = numbers.next().flatten().filter(|it| *it > 0);
        match end {
            b'J' if first == Some(3) => {
                self.lines.clear();
                self.bytes = 0;
            }
            b'S' if !text.starts_with('?') => {
                let (rows, _) = parser.screen().size();
                let kept = self.leaving_at(parser, first.unwrap_or(1).min(rows));
                self.extend(kept);
            }
            b'r' if !text.starts_with('?') => {
                let (rows, _) = parser.screen().size();
                let top = first.unwrap_or(1) - 1;
                let bottom = numbers.next().flatten().filter(|it| *it > 0);
                let bottom = bottom.unwrap_or(rows).min(rows) - 1;
                self.region =
                    (top < bottom && (top, bottom) != (0, rows - 1)).then_some((top, bottom));
            }
            _ => {}
        }
    }

    /// Keeps the top row if a line feed moves it out.
    fn keep(&mut self, parser: &Parser, rows: u16) {
        let kept = self.leaving(parser, rows);
        self.extend(kept);
    }

    /// The first `rows` rows, when the cursor is where a new line makes them leave.
    fn leaving(&self, parser: &Parser, rows: u16) -> Vec<(Vec<u8>, bool)> {
        let screen = parser.screen();
        let bottom = self
            .region
            .map_or(u16::MAX, |(_, bottom)| bottom)
            .min(screen.size().0 - 1);
        if screen.cursor_position().0 != bottom {
            return Vec::new();
        }
        self.leaving_at(parser, rows)
    }

    /// The first `rows` rows, unless what scrolls is below them or belongs to a program that has
    /// the whole screen.
    fn leaving_at(&self, parser: &Parser, rows: u16) -> Vec<(Vec<u8>, bool)> {
        let screen = parser.screen();
        if screen.alternate_screen() || self.region.is_some_and(|(top, _)| top > 0) {
            return Vec::new();
        }
        (0..rows)
            .map(|row| (reflow::line(screen, row), screen.row_wrapped(row)))
            .collect()
    }

    fn extend(&mut self, lines: Vec<(Vec<u8>, bool)>) {
        for line in lines {
            self.bytes += line.0.len();
            self.lines.push_back(line);
        }
        while self.lines.len() > LINES || self.bytes > BYTES {
            let Some((line, _)) = self.lines.pop_front() else {
                break;
            };
            self.bytes -= line.len();
        }
    }

    /// Takes over the lines another one kept: those of a screen that was wrapped again.
    pub(crate) fn resized(&mut self, other: Self) {
        self.region = None;
        self.extend(other.lines.into());
    }

    /// Writes the lines on a terminal of `rows` rows, and moves them out of its screen.
    pub(crate) fn drawn(&self, rows: u16) -> Vec<u8> {
        if self.lines.is_empty() {
            return Vec::new();
        }
        let mut data = Vec::with_capacity(self.bytes + self.lines.len() * 5);
        for (line, wrapped) in &self.lines {
            data.extend_from_slice(b"\x1b[m");
            data.extend_from_slice(line);
            if !wrapped {
                data.extend_from_slice(b"\x1b[m\r\n");
            }
        }
        data.extend_from_slice(b"\x1b[m");
        if self.lines.back().is_some_and(|(_, wrapped)| *wrapped) {
            data.extend_from_slice(b"\r\n");
        }
        data.extend(b"\r\n".repeat(usize::from(rows.saturating_sub(1))));
        data
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(rows: u16, cols: u16, data: &[u8]) -> (Vec<String>, Parser) {
        // The same however the bytes arrive.
        let mut parser = Parser::new(rows, cols, 0);
        let mut history = History::default();
        history.feed(&mut parser, data);
        let mut single = Parser::new(rows, cols, 0);
        let mut one = History::default();
        for byte in data {
            one.feed(&mut single, &[*byte]);
        }
        let mut plain = Parser::new(rows, cols, 0);
        plain.process(data);
        let state = |it: &Parser| it.screen().state_formatted();
        assert_eq!(
            state(&parser),
            state(&plain),
            "the screen is drawn as without this"
        );
        assert_eq!(state(&single), state(&plain));
        assert_eq!(one.lines, history.lines);
        let lines = history.lines.iter().map(|(line, _)| {
            let mut row = Parser::new(1, cols, 0);
            row.process(line);
            row.screen().contents()
        });
        (lines.collect(), parser)
    }

    #[test]
    fn lines_that_scroll_out_are_kept_with_their_colors() {
        let (lines, _) = kept(3, 20, b"\x1b[31mone\x1b[m\r\ntwo\r\nthree\r\nfour\r\nfive");
        assert_eq!(lines, ["one", "two"]);
        let mut parser = Parser::new(2, 20, 0);
        let mut history = History::default();
        history.feed(&mut parser, b"\x1b[31mred\x1b[m\r\na\r\nb");
        assert!(history.lines[0].0.starts_with(b"\x1b[0;38;5;1m"));
    }

    #[test]
    fn a_long_line_scrolls_out_in_rows_that_join_again() {
        let (lines, _) = kept(2, 5, b"abcdefghijklmnop");
        assert_eq!(lines, ["abcde", "fghij"]);
        let mut parser = Parser::new(2, 5, 0);
        let mut history = History::default();
        history.feed(&mut parser, b"abcdefghijklmnop");
        assert!(history.lines.iter().all(|(_, wrapped)| *wrapped));
        // Letters of two places leave at the right moment too.
        let (lines, _) = kept(
            2,
            5,
            "\u{4f60}\u{597d}\u{4f60}\u{597d}\u{4f60}\u{597d}".as_bytes(),
        );
        assert_eq!(lines, ["\u{4f60}\u{597d}"]);
    }

    /// Codex puts finished lines above its message box by scrolling only the rows over it.
    #[test]
    fn rows_that_scroll_above_a_box_are_kept_and_those_below_a_header_are_not() {
        let codex = b"a\r\nb\r\nc\r\nbox\x1b[1;3r\x1b[3;1H\r\nd\r\ne\x1b[r\x1b[4;4H";
        let (lines, parser) = kept(4, 20, codex);
        assert_eq!(lines, ["a", "b"]);
        assert_eq!(parser.screen().contents(), "c\nd\ne\nbox");
        let (lines, _) = kept(4, 20, b"head\r\na\r\nb\r\nc\x1b[2;4r\x1b[4;1H\r\nd\r\ne");
        assert!(lines.is_empty());
        let (lines, _) = kept(3, 20, b"a\r\nb\r\nc\x1b[2S");
        assert_eq!(lines, ["a", "b"]);
    }

    #[test]
    fn a_full_screen_program_leaves_nothing_and_clearing_clears() {
        let (lines, _) = kept(2, 20, b"a\r\nb\r\nc\x1b[?1049h1\r\n2\r\n3\r\n4\x1b[?1049l");
        assert_eq!(lines, ["a"]);
        // Claude Code clears everything, the lines above too, before it draws anew.
        let (lines, _) = kept(2, 20, b"a\r\nb\r\nc\r\n\x1b[2J\x1b[3J\x1b[Hx\r\ny\r\nz");
        assert_eq!(lines, ["x"]);
        // A title is not text.
        let (lines, _) = kept(2, 20, b"\x1b]0;one\ntwo\x07a\r\nb\r\nc");
        assert_eq!(lines, ["a"]);
    }

    #[test]
    fn only_so_much_is_kept() {
        let mut parser = Parser::new(2, 20, 0);
        let mut history = History::default();
        for number in 0..LINES + 50 {
            history.feed(&mut parser, format!("{number}\r\n").as_bytes());
        }
        assert_eq!(history.lines.len(), LINES);
        assert_eq!(
            history.bytes,
            history
                .lines
                .iter()
                .map(|(line, _)| line.len())
                .sum::<usize>()
        );
        let mut wide = Parser::new(2, 500, 0);
        for _ in 0..1000 {
            history.feed(&mut wide, &[b"x".repeat(499), b"\r\n".to_vec()].concat());
        }
        assert!(history.bytes <= BYTES);
    }
}

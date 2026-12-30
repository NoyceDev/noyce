//! Wraps a shell's screen again when its terminal changes size. The screen library cuts each row
//! at the new width and drops the rows below the new height, so a command or its output could not
//! be read to its end on a phone.

use crate::history::History;
use vt100::{Cell, Color, Parser, Screen};

/// Whether nobody repaints this host's screen after a resize: a shell's old output, and the text
/// Noyce writes itself for an agent it speaks a protocol with. An agent that draws its own screen
/// redraws it, and counts on its rows staying where they are.
pub(crate) fn needed(session_id: &str, agent: &str, protocol: bool) -> bool {
    protocol
        || matches!(agent, "terminal" | "shell")
        || ["workspace-terminal-", "machine-terminal-"]
            .iter()
            .any(|shell| session_id.starts_with(shell))
}

/// `screen` drawn for `rows` by `cols`: long lines wrap, wrapped ones join again when there is
/// room, and what no longer fits leaves at the top, into the history given back.
pub(crate) fn resized(screen: &Screen, rows: u16, cols: u16) -> (Parser, History) {
    let mut parser = Parser::new(rows, cols, 0);
    let mut left = History::default();
    let mut draw = |data: &[u8]| left.feed(&mut parser, data);
    let (height, _) = screen.size();
    let (cursor_row, cursor_col) = screen.cursor_position();
    let last = (0..height)
        .rev()
        .find(|row| filled(screen, *row) > 0)
        .unwrap_or(0)
        .max(cursor_row);
    let mut style = String::new();
    for row in 0..=last {
        let cursor = (row == cursor_row).then_some(cursor_col);
        draw(&drawn(screen, row, cursor, &mut style));
        if row < last && !screen.row_wrapped(row) {
            draw(b"\r\n");
        }
    }
    draw(b"\x1b[0m\x1b8");
    draw(&screen.input_mode_formatted());
    if screen.hide_cursor() {
        draw(b"\x1b[?25l");
    }
    (parser, left)
}

/// How many places of a row hold something.
fn filled(screen: &Screen, row: u16) -> u16 {
    (0..screen.size().1)
        .rev()
        .find(|col| screen.cell(row, *col).is_some_and(Cell::has_contents))
        .map_or(0, |col| col + 1)
}

/// One row with its colors, to be written at the start of a line.
pub(crate) fn line(screen: &Screen, row: u16) -> Vec<u8> {
    drawn(screen, row, None, &mut "\x1b[0m".to_owned())
}

/// One row, going on from `style`. The place of the cursor in it is saved as it is written.
fn drawn(screen: &Screen, row: u16, cursor: Option<u16>, style: &mut String) -> Vec<u8> {
    let mut data = Vec::new();
    let end = filled(screen, row).max(cursor.unwrap_or(0).min(screen.size().1));
    for col in 0..end {
        if cursor == Some(col) {
            data.extend_from_slice(b"\x1b7");
        }
        let Some(cell) = screen
            .cell(row, col)
            .filter(|it| !it.is_wide_continuation())
        else {
            continue;
        };
        let next = style_of(cell);
        if next != *style {
            data.extend_from_slice(next.as_bytes());
            *style = next;
        }
        let text = cell.contents();
        data.extend_from_slice(if text.is_empty() {
            b" "
        } else {
            text.as_bytes()
        });
    }
    if cursor.is_some_and(|col| col >= end) {
        data.extend_from_slice(b"\x1b7");
    }
    data
}

/// The escape code that draws like `cell`.
fn style_of(cell: &Cell) -> String {
    let mut code = "\x1b[0".to_owned();
    for (on, number) in [
        (cell.bold(), ";1"),
        (cell.italic(), ";3"),
        (cell.underline(), ";4"),
        (cell.inverse(), ";7"),
    ] {
        if on {
            code.push_str(number);
        }
    }
    for (color, base) in [(cell.fgcolor(), 38), (cell.bgcolor(), 48)] {
        match color {
            Color::Default => {}
            Color::Idx(index) => code.push_str(&format!(";{base};5;{index}")),
            Color::Rgb(r, g, b) => code.push_str(&format!(";{base};2;{r};{g};{b}")),
        }
    }
    code.push('m');
    code
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(parser: &Parser) -> Vec<String> {
        let (_, cols) = parser.screen().size();
        let mut rows: Vec<String> = parser
            .screen()
            .rows(0, cols)
            .map(|row| row.trim_end().to_owned())
            .collect();
        while rows.last().is_some_and(String::is_empty) {
            rows.pop();
        }
        rows
    }

    /// What a phone showed: the install terminal starts at 80 columns, the page then asks for 32.
    #[test]
    fn a_narrow_screen_shows_the_whole_command_and_its_output() {
        let mut parser = Parser::new(24, 80, 0);
        parser.process(b"$ npm install -g @openai/codex\r\n\x1b[31mfake npm got:\x1b[0m install -g @openai/codex\r\n$ ");
        let narrow = resized(parser.screen(), 24, 20).0;
        assert_eq!(
            lines(&narrow),
            [
                "$ npm install -g @op",
                "enai/codex",
                "fake npm got: instal",
                "l -g @openai/codex",
                "$"
            ]
        );
        assert_eq!(narrow.screen().cursor_position(), (4, 2));
        let red = narrow.screen().cell(2, 0).expect("cell").fgcolor();
        assert_eq!(red, Color::Idx(1));
        // Turned to the side, or opened on a laptop again: the lines are whole again.
        let wide = resized(narrow.screen(), 24, 80).0;
        assert_eq!(
            lines(&wide),
            [
                "$ npm install -g @openai/codex",
                "fake npm got: install -g @openai/codex",
                "$"
            ]
        );
        assert_eq!(wide.screen().cursor_position(), (2, 2));
    }

    /// A phone's keyboard takes half the height: the newest lines and the prompt stay.
    #[test]
    fn a_low_screen_keeps_the_newest_lines() {
        let mut parser = Parser::new(6, 20, 0);
        parser.process(b"one\r\ntwo\r\nthree\r\nfour\r\nfive\r\n$ ");
        let low = resized(parser.screen(), 3, 20).0;
        assert_eq!(lines(&low), ["four", "five", "$"]);
        assert_eq!(low.screen().cursor_position(), (2, 2));
    }

    #[test]
    fn gaps_wide_letters_the_cursor_and_modes_survive() {
        let mut parser = Parser::new(5, 20, 0);
        parser.process("a\tb \u{4f60}\u{597d}\r\n\r\n\x1b[?2004hedit me\x1b[3D".as_bytes());
        let narrow = resized(parser.screen(), 8, 10).0;
        assert_eq!(
            lines(&narrow),
            ["a       b", "\u{4f60}\u{597d}", "", "edit me"]
        );
        assert_eq!(narrow.screen().cursor_position(), (3, 4));
        assert!(narrow.screen().bracketed_paste());
    }

    #[test]
    fn only_screens_nobody_repaints_are_wrapped_again() {
        for (id, agent, protocol) in [
            ("workspace-terminal-ab", "terminal", false),
            ("workspace-terminal-ab", "generic-cli", false),
            ("machine-terminal-ab", "generic-cli", false),
            ("codex-1", "codex", true),
        ] {
            assert!(needed(id, agent, protocol), "{id} {agent}");
        }
        for agent in [
            "claude-code",
            "codex",
            "antigravity",
            "opencode",
            "generic-cli",
        ] {
            assert!(!needed("chat-1", agent, false), "{agent}");
        }
    }
}

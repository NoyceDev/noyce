//! Rows with something between their cells: commas, semicolons, tabs or bars.

use super::Unreadable;
use super::text::decode;
use noyce_core::document::{Cell, Document, Part, PartKind, Row, plain};

/// Most cells kept; the rows after them are counted.
const MAX_CELLS: usize = 100_000;
/// Most columns shown of a row.
const MAX_COLUMNS: usize = 200;

/// The cells of `text`, row by row, where quotes keep separators and line ends in a cell.
fn rows(text: &str, separator: char) -> impl Iterator<Item = Vec<String>> {
    let mut rest = text.chars().peekable();
    std::iter::from_fn(move || {
        rest.peek()?;
        let (mut row, mut cell, mut quoted) = (Vec::new(), String::new(), false);
        while let Some(it) = rest.next() {
            match it {
                '"' if quoted && rest.next_if_eq(&'"').is_some() => cell.push('"'),
                '"' if quoted => quoted = false,
                '"' if cell.is_empty() => quoted = true,
                it if quoted => cell.push(it),
                '\r' if rest.peek() == Some(&'\n') => {}
                '\n' => break,
                it if it == separator => row.push(std::mem::take(&mut cell)),
                it => cell.push(it),
            }
        }
        row.push(cell);
        Some(row)
    })
}

/// What stands between the cells: what gives the first rows the same number of cells, and the
/// most of them.
fn separator(text: &str) -> char {
    let fit = |it: char| {
        let widths: Vec<_> = rows(text, it).take(20).map(|row| row.len()).collect();
        let first = widths.first().copied().unwrap_or(1);
        let same = widths.iter().filter(|it| **it == first).count();
        // The last one may be cut.
        if first == 1 {
            0
        } else {
            same * 1_000 / widths.len() * 1_000 + first.min(999)
        }
    };
    // A tie goes to the last one.
    let all = ['|', '\t', ';', ','];
    all.into_iter().max_by_key(|it| fit(*it)).unwrap_or(',')
}

pub(super) fn read(bytes: &[u8]) -> Result<Document, Unreadable> {
    let (text, encoding) = decode(bytes);
    // Excel writes the separator in the first line when somebody asks for it.
    let said = text.strip_prefix("sep=").and_then(|it| it.split_once('\n'));
    let said = said.and_then(|(line, rest)| Some((line.chars().next()?, rest)));
    let (separator, text) = match said {
        Some(said) => said,
        None => {
            let head = text
                .char_indices()
                .nth(64 * 1024)
                .map_or(&*text, |it| &text[..it.0]);
            (separator(head), &*text)
        }
    };
    let (mut grid, mut cells, mut wide, mut count) = (Vec::new(), 0, false, 0u32);
    for row in rows(text, separator) {
        count = count.saturating_add(1);
        if cells >= MAX_CELLS {
            continue;
        }
        wide |= row.len() > MAX_COLUMNS;
        let row = row.iter().zip(1..).take(MAX_COLUMNS);
        let row = row.filter(|(text, _)| !text.is_empty());
        let row: Vec<_> = row
            .map(|(text, column)| Cell {
                column,
                text: plain(text),
                ..Cell::default()
            })
            .collect();
        cells += row.len().max(1);
        if !row.is_empty() {
            grid.push(Row {
                number: count,
                cells: row,
            });
        }
    }
    let mut notes = Vec::new();
    if let Some(name) = encoding {
        notes.push(format!(
            "This file is not in UTF-8. Noyce read it as {name}."
        ));
    }
    if wide {
        notes.push(format!("Only the first {MAX_COLUMNS} columns are here."));
    }
    let more = cells >= MAX_CELLS && grid.last().is_some_and(|it| it.number < count);
    Ok(Document {
        notes,
        parts: vec![Part {
            kind: PartKind::Sheet,
            rows: more.then_some(u64::from(count)),
            grid,
            ..Part::default()
        }],
        ..Document::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_separator_is_found_and_quotes_keep_what_is_in_them() {
        assert_eq!(separator("a,b\n1,2\n"), ',');
        assert_eq!(separator("a;b\n1,5;2\n"), ';');
        assert_eq!(separator("a\tb\n1, 2\t3\n"), '\t');
        assert_eq!(separator("one\ntwo\n"), ',');
        let all: Vec<_> = rows("a,\"b, \"\"c\"\"\r\nd\"\r\n,\r\n\r\nlast", ',').collect();
        assert_eq!(all[0], ["a", "b, \"c\"\r\nd"]);
        assert_eq!(all[1], ["", ""]);
        assert_eq!((all.len(), &*all[3][0]), (4, "last"));
    }

    #[test]
    fn a_long_file_says_how_many_rows_it_has() {
        let long = "1,2,3\n".repeat(200_000);
        let read = read(long.as_bytes()).unwrap();
        assert_eq!(read.parts[0].rows, Some(200_000));
        assert!(read.parts[0].grid.len() < 40_000);
    }
}

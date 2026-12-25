//! What a document (PDF, Word, PowerPoint, Excel) says, in one shape for every format.
//!
//! A parser turns a file into a [`Document`]; agents get it as Markdown ([`Document::text`]) and
//! the console draws the same structure, a page at a time ([`Document::view`]). A new format needs
//! only a parser: both sides follow. Pure: reading files and parsing them is in `noyce-daemon`.

use serde::{Deserialize, Serialize};
use std::fmt::Write as _;

/// Most characters one paragraph or cell keeps; Excel's own limit for a cell is 32,767.
const LONGEST: usize = 50_000;

/// A file that was read.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Document {
    /// Said about the whole file in plain sentences, such as that it was cut.
    #[serde(default)]
    pub notes: Vec<String>,
    /// What is known about the file besides its contents: bookmarks, named ranges.
    #[serde(default)]
    pub facts: Vec<Fact>,
    /// Its pages, slides or sheets in order; one part for a text without pages.
    #[serde(default)]
    pub parts: Vec<Part>,
}

/// One line of a list about the file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fact {
    /// The list it is in, such as "Bookmarks".
    pub group: String,
    /// What it is called.
    pub name: String,
    /// What it says.
    pub value: String,
}

/// What a part of a document is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PartKind {
    /// The running text of a file without pages.
    #[default]
    Text,
    /// A page.
    Page,
    /// A slide.
    Slide,
    /// A sheet: its cells are in [`Part::grid`].
    Sheet,
    /// A table of a database or data file: [`Part::columns`] names what is in [`Part::grid`].
    Table,
}

/// A column of a [`PartKind::Table`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Column {
    /// What it is called.
    pub name: String,
    /// What it holds, as the file says it: "INTEGER, primary key".
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub holds: String,
}

/// A page, slide or sheet, or the whole text.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    /// What it is.
    pub kind: PartKind,
    /// "Page 3", "Slide 3" or the sheet's name.
    pub name: String,
    /// The file hides it from whoever opens it.
    #[serde(default, skip_serializing_if = "is_default")]
    pub hidden: bool,
    /// The columns of a table.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub columns: Vec<Column>,
    /// How many rows the file has, when that is more than were read into `grid`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<u64>,
    /// The cells of a sheet; rows and cells that are empty are left out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub grid: Vec<Row>,
    /// What it says, in reading order.
    #[serde(default)]
    pub blocks: Vec<Block>,
    /// What belongs to all of it: speaker notes, headers, form fields.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asides: Vec<Aside>,
    /// The first row or block that is here, set by [`Document::view`].
    #[serde(default)]
    pub from: usize,
    /// How many rows or blocks there are, set by [`Document::view`].
    #[serde(default)]
    pub total: usize,
}

/// A paragraph, table or picture with what is said beside it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Block {
    /// The thing itself.
    #[serde(flatten)]
    pub body: Body,
    /// Comments and footnotes on it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asides: Vec<Aside>,
}

/// What a block is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Body {
    /// A heading, level 1 to 9.
    Heading {
        /// 1 is the highest.
        level: u8,
        /// The words.
        text: Vec<Run>,
    },
    /// A paragraph.
    Text {
        /// The words.
        text: Vec<Run>,
    },
    /// An item of a list.
    Item {
        /// 0 is the outermost list.
        level: u8,
        /// In a numbered list.
        ordered: bool,
        /// The words.
        text: Vec<Run>,
    },
    /// A table, or the numbers behind a chart.
    Table {
        /// Said above it; empty for none.
        title: String,
        /// Its rows.
        rows: Vec<Row>,
    },
    /// Code, or what a program printed: spaces and lines count.
    Code {
        /// Said above it, such as "In \[3\]"; empty for none.
        title: String,
        /// Its language for the colours; empty for none.
        language: String,
        /// The code.
        text: String,
    },
    /// Text written in Markdown.
    Markdown {
        /// As it was written.
        text: String,
    },
    /// A file inside the file: in an archive, or attached to an email.
    File {
        /// What it is called, with its folders.
        name: String,
        /// How to ask for it.
        entry: String,
        /// Its size in bytes, when the file says.
        size: Option<u64>,
    },
    /// A picture inside the file.
    Picture {
        /// Its description for people who cannot see it; empty for none.
        alt: String,
        /// What it is called inside the file, to ask for it.
        entry: String,
    },
}

/// Words, plain or marked as a tracked change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Run {
    /// Words as they stand.
    Plain(String),
    /// Words somebody added or took out with changes tracked.
    Changed {
        /// Added or taken out.
        change: Change,
        /// Who did; empty when the file does not say.
        by: String,
        /// The words.
        text: String,
    },
}

/// A tracked change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    /// Added.
    Inserted,
    /// Taken out.
    Deleted,
}

/// A row with its number in the sheet or table, from 1.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    /// Counts from 1.
    pub number: u32,
    /// Its cells that are not empty.
    pub cells: Vec<Cell>,
}

/// A cell.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cell {
    /// Counts from 1.
    pub column: u32,
    /// What it shows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub text: Vec<Run>,
    /// How it is worked out, with its `=`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub formula: Option<String>,
    /// How many more columns it covers.
    #[serde(default, skip_serializing_if = "is_default")]
    pub across: u32,
    /// How many more rows it covers.
    #[serde(default, skip_serializing_if = "is_default")]
    pub down: u32,
    /// Comments on it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asides: Vec<Aside>,
}

/// Something said beside the text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Aside {
    /// What it is.
    pub kind: AsideKind,
    /// Who wrote it; empty when the file does not say.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub by: String,
    /// The words it is about, the number of a footnote or the name of a field.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub on: String,
    /// What it says.
    pub text: String,
}

/// What an [`Aside`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AsideKind {
    /// A comment somebody made.
    Comment,
    /// A footnote or endnote.
    Footnote,
    /// What the speaker says to a slide.
    Notes,
    /// Repeated at the top of the pages.
    Header,
    /// Repeated at the bottom of the pages.
    Footer,
    /// A form field and what is filled in.
    Field,
}

/// Which piece of a document to take.
#[derive(Debug, Clone, Copy)]
pub struct View {
    /// Only this part, or as many as fit.
    pub part: Option<usize>,
    /// The first row (of a sheet) or block of that part.
    pub from: usize,
    /// Most rows of one sheet.
    pub rows: usize,
    /// Most bytes in all.
    pub bytes: usize,
}

fn is_default<T: Default + PartialEq>(it: &T) -> bool {
    *it == T::default()
}

/// The letters of a column, from 1: 1 is A, 28 is AB.
#[must_use]
pub fn column_name(mut column: u32) -> String {
    let mut out = Vec::new();
    while column > 0 {
        column -= 1;
        out.push(char::from(b'A' + (column % 26) as u8));
        column /= 26;
    }
    out.iter().rev().collect()
}

/// Plain words, cut with a remark when there are far too many.
#[must_use]
pub fn plain(text: &str) -> Vec<Run> {
    if text.is_empty() {
        Vec::new()
    } else {
        vec![Run::Plain(clip(text))]
    }
}

/// At most the characters one paragraph or cell keeps, saying so when there were more.
#[must_use]
pub fn clip(text: &str) -> String {
    match text.char_indices().nth(LONGEST) {
        Some((end, _)) => format!("{} (cut here, it is too long)", &text[..end]),
        None => text.to_owned(),
    }
}

impl From<Body> for Block {
    fn from(body: Body) -> Self {
        Self {
            body,
            asides: Vec::new(),
        }
    }
}

fn weight(it: &impl Serialize) -> usize {
    serde_json::to_string(it).map_or(0, |it| it.len())
}

/// Leaves of `items` what starts at `from` and fits in `bytes`, but not fewer than `least`.
fn keep<T: Serialize>(
    items: &mut Vec<T>,
    from: usize,
    (least, most): (usize, usize),
    bytes: &mut usize,
) {
    items.drain(..from.min(items.len()));
    let mut fits = 0;
    for item in items.iter().take(most) {
        let size = weight(item);
        if size > *bytes && fits >= least {
            *bytes = 0;
        }
        if *bytes == 0 {
            break;
        }
        *bytes = bytes.saturating_sub(size);
        fits += 1;
    }
    items.truncate(fits);
}

impl Document {
    /// Whether anything in it can be read as words.
    #[must_use]
    pub fn has_words(&self) -> bool {
        self.parts.iter().any(|part| {
            !part.grid.is_empty()
                || !part.asides.is_empty()
                || part
                    .blocks
                    .iter()
                    .any(|it| !matches!(it.body, Body::Picture { .. }))
        })
    }

    /// The piece `view` asks for. Every part stays in the list, with `from` and `total` telling
    /// what of it is here.
    #[must_use]
    pub fn view(mut self, view: View) -> Self {
        let mut bytes = view.bytes;
        for (at, part) in self.parts.iter_mut().enumerate() {
            let sheet = !part.grid.is_empty();
            part.total = if sheet {
                part.grid.len()
            } else {
                part.blocks.len()
            };
            if view.part.is_some_and(|it| it != at) || bytes == 0 {
                (part.grid, part.blocks, part.asides) = Default::default();
                continue;
            }
            part.from = view.part.map_or(0, |_| view.from);
            bytes = bytes.saturating_sub(weight(&part.asides)).max(1);
            // Or nobody would get past something very large.
            let least = usize::from(at == view.part.unwrap_or(0));
            if sheet {
                keep(&mut part.grid, part.from, (least, view.rows), &mut bytes);
                if part.from > 0 {
                    part.blocks.clear();
                }
                keep(&mut part.blocks, 0, (0, usize::MAX), &mut bytes);
            } else {
                keep(&mut part.blocks, part.from, (least, usize::MAX), &mut bytes);
            }
        }
        self
    }

    /// Leaves out what is past `bytes` and says so.
    #[must_use]
    pub fn cut(self, bytes: usize) -> Self {
        let sizes = |it: &Self| -> Vec<_> {
            let size = |it: &Part| (it.grid.len(), it.blocks.len());
            it.parts.iter().map(size).collect()
        };
        let before = sizes(&self);
        let mut out = self.view(View {
            part: None,
            from: 0,
            rows: usize::MAX,
            bytes,
        });
        let after = sizes(&out);
        if let Some(first) = (0..after.len()).find(|&at| before[at] != after[at]) {
            let name = &out.parts[first].name;
            let place = if name.is_empty() {
                String::new()
            } else {
                format!(" from {name} on")
            };
            let note = format!(
                "This file holds more text than Noyce reads. What is missing{place} was left out: open the file itself for the rest."
            );
            out.notes.push(note);
            let some = after[first] != (0, 0);
            out.parts.truncate(first + usize::from(some));
        }
        for part in &mut out.parts {
            part.total = 0;
        }
        out
    }

    /// The document for an agent, as Markdown.
    #[must_use]
    pub fn text(&self, name: &str) -> String {
        let mut out = format!("# {name}\n\nWhat Noyce read in this file.\n");
        for note in &self.notes {
            let _ = write!(out, "\nNote: {note}\n");
        }
        let mut group = "";
        for fact in &self.facts {
            if fact.group != group {
                group = &fact.group;
                let _ = write!(out, "\n## {group}\n\n");
            }
            let _ = writeln!(out, "- {}: {}", fact.name, fact.value);
        }
        for part in &self.parts {
            if !part.name.is_empty() {
                let what = match part.kind {
                    PartKind::Sheet => "Sheet ",
                    PartKind::Table => "Table ",
                    _ => "",
                };
                let hidden = if part.hidden { " (hidden)" } else { "" };
                let _ = write!(out, "\n## {what}{}{hidden}\n", part.name);
            }
            if !part.columns.is_empty() {
                out.push_str("\nColumns:\n");
                for Column { name, holds } in &part.columns {
                    let colon = if holds.is_empty() { "" } else { ": " };
                    let _ = writeln!(out, "- {name}{colon}{holds}");
                }
            }
            if let Some(rows) = part.rows {
                let here = counted(part.grid.len() as u64);
                let _ = write!(out, "\nThe first {here} of {} rows.\n", counted(rows));
            }
            if !part.grid.is_empty() {
                out.push('\n');
                if part.kind == PartKind::Table {
                    table(&mut out, &part.with_names(), false);
                } else {
                    table(&mut out, &part.grid, true);
                }
            }
            let mut in_list = false;
            for block in &part.blocks {
                let item = matches!(block.body, Body::Item { .. });
                if !(item && in_list) {
                    out.push('\n');
                }
                in_list = item && block.asides.is_empty();
                block_text(&mut out, &block.body);
                beside(&mut out, &block.asides);
            }
            beside(&mut out, &part.asides);
        }
        out
    }
}

impl Part {
    /// The rows of a table under a row of the names of its columns.
    fn with_names(&self) -> Vec<Row> {
        let name = |(at, it): (u32, &Column)| Cell {
            column: at,
            text: plain(&it.name),
            ..Cell::default()
        };
        let names = Row {
            number: 0,
            cells: (1..).zip(&self.columns).map(name).collect(),
        };
        std::iter::once(names).chain(self.grid.clone()).collect()
    }
}

/// A number with commas: 48,000.
#[must_use]
pub fn counted(number: u64) -> String {
    let digits = number.to_string();
    let mut out = String::new();
    for (at, digit) in digits.char_indices() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// Words with tracked changes said in brackets.
#[must_use]
pub fn words(runs: &[Run]) -> String {
    let mut out = String::new();
    for run in runs {
        match run {
            Run::Plain(text) => out.push_str(text),
            Run::Changed { change, by, text } => {
                let how = match change {
                    Change::Inserted => "inserted",
                    Change::Deleted => "deleted",
                };
                let by = said_by(by);
                let _ = write!(out, "[{how}{by}: {text}]");
            }
        }
    }
    out
}

/// A size for people: `15 KB`, `3.2 MB`.
#[must_use]
pub fn bytes_said(bytes: u64) -> String {
    let (unit, name) = match bytes {
        0..1_000 => return format!("{bytes} bytes"),
        1_000..1_000_000 => (1_000, "KB"),
        1_000_000..1_000_000_000 => (1_000_000, "MB"),
        _ => (1_000_000_000, "GB"),
    };
    let tenths = bytes / (unit / 10);
    if tenths >= 100 {
        format!("{} {name}", counted(tenths / 10))
    } else {
        format!("{}.{} {name}", tenths / 10, tenths % 10)
    }
}

fn said_by(by: &str) -> String {
    if by.is_empty() {
        String::new()
    } else {
        format!(" by {by}")
    }
}

fn block_text(out: &mut String, body: &Body) {
    let _ = match body {
        // The file's name and its parts have the first two levels.
        Body::Heading { level, text } => {
            let marks = "#".repeat(usize::from(*level).clamp(1, 4) + 2);
            writeln!(out, "{marks} {}", words(text))
        }
        Body::Text { text } => writeln!(out, "{}", words(text)),
        Body::Item {
            level,
            ordered,
            text,
        } => {
            let mark = if *ordered { "1." } else { "-" };
            let indent = "   ".repeat(usize::from(*level));
            writeln!(out, "{indent}{mark} {}", words(text))
        }
        Body::Table { title, rows } => {
            if !title.is_empty() {
                let _ = write!(out, "{title}\n\n");
            }
            table(out, rows, false);
            Ok(())
        }
        Body::Code {
            title,
            language,
            text,
        } => {
            if !title.is_empty() {
                let _ = write!(out, "{title}\n\n");
            }
            let ticks = text.split(|it| it != '`').map(str::len).max().unwrap_or(0);
            let fence = "`".repeat(ticks.max(2) + 1);
            writeln!(out, "{fence}{language}\n{}\n{fence}", text.trim_end())
        }
        Body::Markdown { text } => writeln!(out, "{}", text.trim_end()),
        Body::File { name, size, .. } => {
            let size = size.map(|it| format!(" ({})", bytes_said(it)));
            writeln!(out, "- File: {name}{}", size.unwrap_or_default())
        }
        Body::Picture { alt, entry } if entry.is_empty() => writeln!(out, "[Picture: {alt}]"),
        Body::Picture { alt, entry } if alt.is_empty() => writeln!(out, "[Picture: {entry}]"),
        Body::Picture { alt, entry } => writeln!(out, "[Picture: {alt} ({entry})]"),
    };
}

fn beside(out: &mut String, asides: &[Aside]) {
    for aside in asides {
        let text = aside.text.trim().replace('\n', "\n> ");
        let _ = write!(out, "\n> {}: {text}\n", label(aside));
    }
}

/// What an aside is and what it is about, such as `Comment by Ana on "the price"`.
fn label(aside: &Aside) -> String {
    let (by, on) = (said_by(&aside.by), &aside.on);
    match aside.kind {
        AsideKind::Comment if on.is_empty() => format!("Comment{by}"),
        AsideKind::Comment => format!("Comment{by} on \"{on}\""),
        AsideKind::Footnote => format!("Footnote {on}"),
        AsideKind::Notes => "Speaker notes".to_owned(),
        AsideKind::Header => "Page header".to_owned(),
        AsideKind::Footer => "Page footer".to_owned(),
        AsideKind::Field => format!("Form field \"{on}\""),
    }
}

/// A Markdown table. A `sheet` keeps its column letters and row numbers, which formulas name.
fn table(out: &mut String, rows: &[Row], sheet: bool) {
    let cells = || rows.iter().flat_map(|row| &row.cells);
    let last = cells().map(|it| it.column).max().unwrap_or(0);
    let first = if sheet {
        cells().map(|it| it.column).min().unwrap_or(1)
    } else {
        1
    };
    let line = |out: &mut String, start: &str, cell: &dyn Fn(u32) -> String| {
        out.push('|');
        if sheet {
            let _ = write!(out, " {start} |");
        }
        for column in first..=last {
            let _ = write!(out, " {} |", cell(column));
        }
        out.push('\n');
    };
    let mut asides = Vec::new();
    // A few cells far apart would be mostly empty columns: name each cell instead.
    let size = rows.len() * usize::try_from(last - first.min(last)).unwrap_or(0);
    let far_apart = size > 2_000 + 20 * cells().count();
    if sheet && !far_apart {
        line(out, "", &column_name);
        line(out, "---", &|_| "---".to_owned());
    }
    for (at, row) in rows.iter().enumerate() {
        let find = |column: u32| {
            let at = row.cells.binary_search_by_key(&column, |it| it.column);
            at.map_or_else(|_| String::new(), |at| cell_text(&row.cells[at]))
        };
        if !far_apart {
            line(out, &row.number.to_string(), &find);
            if at == 0 && !sheet {
                line(out, "", &|_| "---".to_owned());
            }
        }
        for cell in &row.cells {
            let place = format!("{}{}", column_name(cell.column), row.number);
            if far_apart {
                let _ = writeln!(out, "- {place}: {}", cell_text(cell));
            }
            asides.extend(cell.asides.iter().map(|it| {
                let mut it = it.clone();
                if sheet {
                    it.on = place.clone();
                }
                it
            }));
        }
    }
    beside(out, &asides);
}

fn cell_text(cell: &Cell) -> String {
    let mut out = words(&cell.text);
    if let Some(formula) = &cell.formula {
        if out.is_empty() {
            out.push_str("not worked out yet");
        }
        let _ = write!(out, " ({formula})");
    }
    if cell.across > 0 || cell.down > 0 {
        let (across, down) = (cell.across + 1, cell.down + 1);
        let _ = write!(out, " [merged, {across} wide and {down} high]");
    }
    out.trim().replace('|', "\\|").replace('\n', " / ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sheet(rows: u32) -> Part {
        let row = |number| Row {
            number,
            cells: vec![Cell {
                column: 2,
                text: plain(&number.to_string()),
                ..Cell::default()
            }],
        };
        Part {
            kind: PartKind::Sheet,
            name: "Data".to_owned(),
            grid: (1..=rows).map(row).collect(),
            ..Part::default()
        }
    }

    fn page(number: usize, words: &str) -> Part {
        Part {
            kind: PartKind::Page,
            name: format!("Page {number}"),
            blocks: vec![Body::Text { text: plain(words) }.into()],
            ..Part::default()
        }
    }

    #[test]
    fn columns_are_named_like_in_excel() {
        for (column, name) in [(1, "A"), (26, "Z"), (27, "AA"), (702, "ZZ"), (703, "AAA")] {
            assert_eq!(column_name(column), name);
        }
    }

    #[test]
    fn a_view_is_a_piece_that_says_where_it_is() {
        let all = Document {
            parts: vec![sheet(450), sheet(3)],
            ..Document::default()
        };
        let view = |part, from, bytes| {
            let rows = 200;
            all.clone().view(View {
                part,
                from,
                rows,
                bytes,
            })
        };
        let first = view(None, 0, 1_000_000);
        assert_eq!(
            (first.parts[0].grid.len(), first.parts[0].total),
            (200, 450)
        );
        assert_eq!(first.parts[1].grid.len(), 3);
        let last = view(Some(0), 400, 1_000_000);
        assert_eq!(
            (last.parts[0].from, last.parts[0].grid[0].number),
            (400, 401)
        );
        assert_eq!(last.parts[0].grid.len(), 50);
        assert_eq!((last.parts[1].grid.len(), last.parts[1].total), (0, 3));
        // Too small for anything still gives something, or nobody would get any further.
        let tight = view(Some(0), 7, 1);
        assert_eq!(tight.parts[0].grid.len(), 1);
        assert!(
            view(Some(9), 0, 9)
                .parts
                .iter()
                .all(|it| it.grid.is_empty())
        );
        assert!(view(Some(0), usize::MAX, 9).parts[0].grid.is_empty());
    }

    #[test]
    fn cells_far_apart_are_named_and_not_drawn_as_empty_columns() {
        let mut part = sheet(300);
        part.grid[299].cells[0].column = 200;
        let all = Document {
            parts: vec![part],
            ..Document::default()
        };
        let text = all.text("a.xlsx");
        assert!(text.contains("- B7: 7\n") && text.contains("- GR300: 300\n"));
        assert!(text.len() < 5_000, "{}", text.len());
    }

    #[test]
    fn a_long_file_is_cut_and_says_from_where() {
        let pages = (1..=9).map(|it| page(it, &"word ".repeat(100))).collect();
        let all = Document {
            parts: pages,
            ..Document::default()
        };
        assert_eq!(all.clone().cut(1_000_000).notes, Vec::<String>::new());
        let cut = all.cut(1_500);
        assert_eq!(cut.parts.len(), 2);
        assert!(cut.notes[0].contains("from Page 3 on"), "{:?}", cut.notes);
        let long = clip(&"\u{e9}".repeat(LONGEST + 1));
        assert!(long.ends_with("(cut here, it is too long)"));
    }

    #[test]
    fn a_table_has_its_columns_and_says_how_many_rows_there_are() {
        let mut part = sheet(2);
        part.kind = PartKind::Table;
        part.rows = Some(48_000);
        part.columns = ["id", "name"]
            .map(String::from)
            .map(|name| Column {
                name,
                holds: String::new(),
            })
            .into();
        let all = Document {
            parts: vec![part],
            ..Document::default()
        };
        let text = all.text("a.db");
        assert!(text.contains("The first 2 of 48,000 rows."), "{text}");
        assert!(
            text.contains("| id | name |\n| --- | --- |\n|  | 1 |"),
            "{text}"
        );
        assert_eq!(
            (counted(7), counted(1_234_567)),
            ("7".into(), "1,234,567".into())
        );
    }

    #[test]
    fn code_with_a_fence_in_it_stays_in_its_own() {
        let mut out = String::new();
        let code = Body::Code {
            title: "In [1]".to_owned(),
            language: "python".to_owned(),
            text: "a = '```'\n".to_owned(),
        };
        block_text(&mut out, &code);
        assert_eq!(out, "In [1]\n\n````python\na = '```'\n````\n");
    }

    #[test]
    fn a_document_survives_the_way_to_the_daemon() {
        let mut all = Document {
            parts: vec![sheet(2), page(1, "a")],
            ..Document::default()
        };
        all.parts[1].blocks.push(
            Body::Text {
                text: vec![Run::Changed {
                    change: Change::Deleted,
                    by: "Ana".to_owned(),
                    text: "old".to_owned(),
                }],
            }
            .into(),
        );
        let sent = serde_json::to_string(&all).unwrap();
        assert_eq!(serde_json::from_str::<Document>(&sent).unwrap(), all);
        assert!(all.text("a.pdf").contains("[deleted by Ana: old]"));
    }
}

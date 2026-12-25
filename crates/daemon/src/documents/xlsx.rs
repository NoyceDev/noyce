//! Excel: every sheet, also the hidden ones, with the values next to the formulas they come from.

use super::Unreadable;
use super::package::{Package, Rel, attr, child, is, on, parse, texts};
use chrono::{Duration, NaiveDate};
use noyce_core::document::{
    Aside, AsideKind, Cell, Document, Fact, Part, PartKind, Row, clip, column_name, plain,
};
use roxmltree::Node;
use std::collections::HashMap;

/// Most cells of all sheets together; each sheet gets its share.
const MAX_CELLS: usize = 100_000;
/// Most columns of a sheet.
const MAX_COLUMNS: u32 = 200;
/// Most bytes read of the XML of one sheet, far more than its share of the cells needs.
const MAX_SHEET: u64 = 16 * 1024 * 1024;
/// Most named ranges.
const MAX_NAMES: usize = 500;

/// How a number is shown, as far as it changes what it means.
#[derive(Clone, Copy, PartialEq)]
enum Format {
    Number,
    Date,
    Time,
    DateTime,
}

struct Book {
    strings: Vec<String>,
    formats: Vec<Format>,
    /// Days are counted from 1904, as old Excel for Mac did.
    from_1904: bool,
    people: HashMap<String, String>,
}

pub(super) fn read(package: &mut Package<'_>, main: &str) -> Result<Document, Unreadable> {
    let rels = package.rels(main)?;
    let target = |kind: &str| rels.iter().find(|it| it.kind == kind).map(|it| &*it.target);
    let mut notes = Vec::new();
    let mut strings = Vec::new();
    if let Some(name) = target("sharedStrings") {
        let (text, cut) = package.long_xml(name, 2 * MAX_SHEET, "</si>", "</sst>")?;
        if cut {
            notes.push("This file holds more words than Noyce reads, so some cells are empty here that are not empty in the file.".to_owned());
        }
        if !text.is_empty() {
            let xml = parse(&text)?;
            let all = xml.root_element().children().filter(|it| is(*it, "si"));
            strings = all.map(rich).collect();
        }
    }
    let formats = match target("styles") {
        Some(name) => read_formats(&package.xml(name)?)?,
        None => Vec::new(),
    };
    let mut people = HashMap::new();
    if let Some(name) = target("person") {
        for it in parse(&package.xml(name)?)?.descendants() {
            if let (Some(id), Some(name)) = (attr(it, "id"), attr(it, "displayName")) {
                people.insert(id.to_owned(), name.to_owned());
            }
        }
    }
    let text = package.xml(main)?;
    let xml = parse(&text)?;
    let all = |name| xml.descendants().filter(move |it| is(*it, name));
    let book = Book {
        strings,
        formats,
        from_1904: all("workbookPr").any(|it| on(attr(it, "date1904"))),
        people,
    };
    let sheets: Vec<_> = all("sheet").collect();
    let share = MAX_CELLS / sheets.len().max(1);
    let mut parts = Vec::new();
    for sheet in sheets {
        let name = attr(sheet, "name").unwrap_or_default();
        let id = super::package::rel_attr(sheet, "id");
        let rel = rels.iter().find(|it| Some(&*it.id) == id);
        let mut part = Part {
            kind: PartKind::Sheet,
            name: name.to_owned(),
            hidden: matches!(attr(sheet, "state"), Some("hidden" | "veryHidden")),
            ..Part::default()
        };
        // A sheet that holds only a chart has the same shape, without cells.
        if let Some(rel) = rel {
            read_sheet(package, &rel.target, &book, share, &mut part, &mut notes)?;
        }
        parts.push(part);
    }
    let named = all("definedName").filter(|it| !on(attr(*it, "hidden")));
    let mut facts: Vec<_> = named
        .filter_map(|it| {
            // Excel's own, such as the area that is printed.
            let name = attr(it, "name").filter(|it| !it.starts_with("_xlnm."))?;
            Some(Fact {
                group: "Named ranges".to_owned(),
                name: name.to_owned(),
                value: clip(it.text().unwrap_or_default()),
            })
        })
        .take(MAX_NAMES + 1)
        .collect();
    if facts.len() > MAX_NAMES {
        facts.truncate(MAX_NAMES);
        notes.push(format!(
            "Only the first {MAX_NAMES} named ranges are listed."
        ));
    }
    Ok(Document {
        notes,
        facts,
        parts,
    })
}

/// The words of a text in pieces, without the reading aids of Japanese.
fn rich(node: Node<'_, '_>) -> String {
    let pieces = node.children().filter(|it| !is(*it, "rPh"));
    pieces.map(|it| texts(it, &["t"])).collect()
}

fn read_formats(text: &str) -> Result<Vec<Format>, Unreadable> {
    if text.is_empty() {
        return Ok(Vec::new());
    }
    let xml = parse(text)?;
    let custom: HashMap<&str, &str> = xml
        .descendants()
        .filter(|it| is(*it, "numFmt"))
        .filter_map(|it| Some((attr(it, "numFmtId")?, attr(it, "formatCode")?)))
        .collect();
    let of = |it: Node<'_, '_>| {
        let id = attr(it, "numFmtId").unwrap_or_default();
        if let Some(code) = custom.get(id) {
            return format_of(code);
        }
        match id.parse().unwrap_or(0) {
            14..=17 | 27..=31 | 36 | 50..=58 => Format::Date,
            18..=21 | 32..=35 | 45..=47 => Format::Time,
            22 => Format::DateTime,
            _ => Format::Number,
        }
    };
    let used = xml.descendants().find(|it| is(*it, "cellXfs"));
    let used = used.into_iter().flat_map(|it| it.children());
    Ok(used.filter(|it| is(*it, "xf")).map(of).collect())
}

/// Reads a format such as `dd/mm/yyyy hh:mm`, leaving out what is quoted or in brackets.
fn format_of(code: &str) -> Format {
    let mut until = None;
    let mut letters = code.chars();
    let (mut date, mut time) = (false, false);
    while let Some(it) = letters.next() {
        match (until, it) {
            (Some(end), it) if end == it => until = None,
            (Some(_), _) => {}
            (None, '"') => until = Some('"'),
            (None, '[') => until = Some(']'),
            (None, '\\' | '_' | '*') => drop(letters.next()),
            // Only what positive numbers look like.
            (None, ';') => break,
            (None, 'y' | 'd' | 'Y' | 'D') => date = true,
            (None, 'h' | 's' | 'H' | 'S') => time = true,
            _ => {}
        }
    }
    match (date, time) {
        (true, true) => Format::DateTime,
        (true, false) => Format::Date,
        (false, true) => Format::Time,
        (false, false) if code.to_lowercase().starts_with("mmm") => Format::Date,
        (false, false) => Format::Number,
    }
}

/// `B12` as column 2 and row 12.
fn place(name: &str) -> Option<(u32, u32)> {
    let letters = name.bytes().take_while(u8::is_ascii_alphabetic);
    let (count, column) = letters.fold((0, 0_u32), |(count, column), it| {
        let it = u32::from(it.to_ascii_uppercase() - b'A') + 1;
        (count + 1, column.saturating_mul(26).saturating_add(it))
    });
    Some((column, name.get(count..)?.parse().ok()?)).filter(|it| it.0 > 0)
}

fn read_sheet(
    package: &mut Package<'_>,
    name: &str,
    book: &Book,
    share: usize,
    part: &mut Part,
    notes: &mut Vec<String>,
) -> Result<(), Unreadable> {
    let rels = package.rels(name)?;
    let (text, mut cut) =
        package.long_xml(name, MAX_SHEET, "</row>", "</sheetData></worksheet>")?;
    let xml = parse(&text)?;
    let root = xml.root_element();
    // What the file says about its own size; only said, never relied on.
    let size = child(root, "dimension").and_then(|it| attr(it, "ref"));
    let mut last = size
        .and_then(|it| place(it.rsplit(':').next()?))
        .map_or(0, |it| it.1);
    let mut wide = false;
    let mut count = 0;
    let mut shared: HashMap<&str, (String, String)> = HashMap::new();
    let mut number = 0_u32;
    let rows = child(root, "sheetData")
        .into_iter()
        .flat_map(|it| it.children());
    for row in rows.filter(|it| is(*it, "row")) {
        // Both numbers may be left out: then it is the next one.
        let next = number.saturating_add(1);
        number = attr(row, "r")
            .and_then(|it| it.parse().ok())
            .unwrap_or(next);
        last = last.max(number);
        if count >= share {
            cut = true;
            continue;
        }
        let mut cells: Vec<Cell> = Vec::new();
        let mut column = 0_u32;
        for it in row.children().filter(|it| is(*it, "c")) {
            let next = column.saturating_add(1);
            column = attr(it, "r").and_then(place).map_or(next, |it| it.0);
            if column > MAX_COLUMNS {
                wide = true;
                continue;
            }
            let at = || format!("{}{number}", column_name(column));
            let formula = child(it, "f").and_then(|f| {
                let (text, group) = (f.text().unwrap_or_default(), attr(f, "si"));
                match (text, group.and_then(|it| shared.get(it))) {
                    ("", Some((from, text))) => Some(format!("like {from}: {text}")),
                    ("", None) => None,
                    (text, _) => {
                        let text = clip(&format!("={text}"));
                        if let Some(group) = group {
                            shared.insert(group, (at(), text.clone()));
                        }
                        Some(text)
                    }
                }
            });
            let text = plain(&shown(it, book));
            if !text.is_empty() || formula.is_some() {
                cells.push(Cell {
                    column,
                    text,
                    formula,
                    ..Cell::default()
                });
            }
        }
        if !cells.is_empty() {
            count += cells.len();
            // In order, whatever a strange file does: places are looked up in it.
            cells.sort_by_key(|it| it.column);
            part.grid.push(Row { number, cells });
        }
    }
    part.grid.sort_by_key(|it| it.number);
    let read = part.grid.last().map_or(0, |it| it.number);
    if cut {
        notes.push(format!(
            "Sheet {}: the first {read} of {last} rows are here. Open the file itself for the rest.",
            part.name
        ));
    }
    if wide {
        notes.push(format!(
            "Sheet {}: only its first {MAX_COLUMNS} columns are here. Open the file itself for the rest.",
            part.name
        ));
    }
    for it in child(root, "mergeCells")
        .into_iter()
        .flat_map(|it| it.children())
    {
        let ends = attr(it, "ref").and_then(|it| it.split_once(':'));
        let ends = ends.and_then(|(from, to)| Some((place(from)?, place(to)?)));
        if let Some((from, to)) = ends
            && let Some(cell) = cell_at(part, from)
        {
            cell.across = to.0.saturating_sub(from.0).min(MAX_COLUMNS);
            cell.down = to.1.saturating_sub(from.1);
        }
    }
    comments(package, &rels, book, part)?;
    if let Some(it) = rels.iter().find(|it| it.kind == "drawing") {
        let drawing = package.xml(&it.target)?;
        let rels = package.rels(&it.target)?;
        if !drawing.is_empty() {
            part.blocks = package.drawn(parse(&drawing)?.root(), &rels)?;
        }
    }
    Ok(())
}

/// What a cell shows.
fn shown(cell: Node<'_, '_>, book: &Book) -> String {
    let value = child(cell, "v")
        .and_then(|it| it.text())
        .unwrap_or_default();
    match attr(cell, "t") {
        Some("s") => {
            let at = value.parse::<usize>().ok();
            at.and_then(|it| book.strings.get(it))
                .cloned()
                .unwrap_or_default()
        }
        Some("inlineStr") => child(cell, "is").map(rich).unwrap_or_default(),
        Some("b") => if value == "1" { "TRUE" } else { "FALSE" }.to_owned(),
        Some("str" | "e" | "d") => value.to_owned(),
        _ => {
            let format = attr(cell, "s").and_then(|it| book.formats.get(it.parse::<usize>().ok()?));
            number(value, *format.unwrap_or(&Format::Number), book.from_1904)
        }
    }
}

/// A number as Excel shows it: 15 digits, and a date as a date.
fn number(value: &str, format: Format, from_1904: bool) -> String {
    let Ok(number) = value.parse::<f64>() else {
        return value.to_owned();
    };
    if format != Format::Number
        && let Some(date) = date(number, format, from_1904)
    {
        return date;
    }
    let round = format!("{number:.14e}").parse::<f64>().unwrap_or(number);
    round.to_string()
}

fn date(number: f64, format: Format, from_1904: bool) -> Option<String> {
    // Past the year 9999 Excel shows no date either.
    // A length of time past a day is no time of the day.
    let most = if format == Format::Time {
        1.0
    } else {
        2_958_466.0
    };
    if !(0.0..most).contains(&number) {
        return None;
    }
    // Excel counts a 29 February 1900 that never was.
    let start = match (from_1904, number < 60.0) {
        (true, _) => NaiveDate::from_ymd_opt(1904, 1, 1),
        (_, true) => NaiveDate::from_ymd_opt(1899, 12, 31),
        _ => NaiveDate::from_ymd_opt(1899, 12, 30),
    }?;
    let seconds = (number * 86_400.0).round() as i64;
    let at = start
        .and_hms_opt(0, 0, 0)?
        .checked_add_signed(Duration::seconds(seconds))?;
    let how = match format {
        Format::Time => "%H:%M:%S",
        Format::Date => "%Y-%m-%d",
        _ => "%Y-%m-%d %H:%M:%S",
    };
    Some(at.format(how).to_string())
}

/// The cell at a place, made when it is empty, if its row or a later one was read.
fn cell_at(part: &mut Part, (column, number): (u32, u32)) -> Option<&mut Cell> {
    if column > MAX_COLUMNS || part.grid.last().is_none_or(|it| it.number < number) {
        return None;
    }
    let row = match part.grid.binary_search_by_key(&number, |it| it.number) {
        Ok(at) => at,
        Err(at) => {
            let cells = Vec::new();
            part.grid.insert(at, Row { number, cells });
            at
        }
    };
    let cells = &mut part.grid[row].cells;
    let at = match cells.binary_search_by_key(&column, |it| it.column) {
        Ok(at) => at,
        Err(at) => {
            let cell = Cell {
                column,
                ..Cell::default()
            };
            cells.insert(at, cell);
            at
        }
    };
    cells.get_mut(at)
}

fn comments(
    package: &mut Package<'_>,
    rels: &[Rel],
    book: &Book,
    part: &mut Part,
) -> Result<(), Unreadable> {
    // A conversation is also kept as one old comment that only says so.
    let of = |kind: &str| rels.iter().find(|it| it.kind == kind);
    let Some(rel) = of("threadedComment").or_else(|| of("comments")) else {
        return Ok(());
    };
    let text = package.xml(&rel.target)?;
    let xml = parse(&text)?;
    let authors: Vec<_> = xml.descendants().filter(|it| is(*it, "author")).collect();
    let all = xml.descendants();
    for it in all.filter(|it| is(*it, "comment") || is(*it, "threadedComment")) {
        let by = match (attr(it, "personId"), attr(it, "authorId")) {
            (Some(id), _) => book.people.get(id).map(String::as_str),
            (_, Some(at)) => at
                .parse::<usize>()
                .ok()
                .and_then(|it| authors.get(it)?.text()),
            _ => None,
        };
        let by = by.unwrap_or_default().to_owned();
        let Some(text) = child(it, "text") else {
            continue;
        };
        let said = if child(text, "t").or_else(|| child(text, "r")).is_some() {
            rich(text)
        } else {
            text.text().unwrap_or_default().to_owned()
        };
        let place_name = attr(it, "ref").unwrap_or_default();
        let aside = Aside {
            kind: AsideKind::Comment,
            by,
            on: place_name.to_owned(),
            text: clip(said.trim()),
        };
        // One on a cell below the last row read, or on an empty sheet, is said under the sheet.
        match place(place_name).and_then(|it| cell_at(part, it)) {
            Some(cell) => cell.asides.push(aside),
            None => part.asides.push(aside),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_and_formats_are_read_as_excel_means_them() {
        assert_eq!(place("AB12"), Some((28, 12)));
        for bad in [
            "",
            "12",
            "A",
            "A1B",
            "\u{e9}1",
            "ZZZZZZZZZZZZZZ99999999999999",
        ] {
            assert_eq!(place(bad), None, "{bad}");
        }
        assert!(format_of("dd/mm/yyyy") == Format::Date);
        assert!(format_of("yyyy-mm-dd hh:mm") == Format::DateTime);
        assert!(format_of("[Red]0.00\" days\"") == Format::Number);
        assert!(format_of("#,##0\\d") == Format::Number);
        assert!(format_of("mmm-yy") == Format::Date);
    }

    #[test]
    fn numbers_and_dates_are_shown_as_in_the_sheet() {
        assert_eq!(number("0.30000000000000004", Format::Number, false), "0.3");
        assert_eq!(number("1250", Format::Number, false), "1250");
        assert_eq!(number("46381", Format::Date, false), "2026-12-25");
        assert_eq!(number("1", Format::Date, false), "1900-01-01");
        assert_eq!(
            number("46381.5", Format::DateTime, false),
            "2026-12-25 12:00:00"
        );
        assert_eq!(number("0.75", Format::Time, false), "18:00:00");
        assert_eq!(number("0", Format::Date, true), "1904-01-01");
        assert_eq!(number("1e300", Format::Date, false).len(), 301);
        assert_eq!(number("not a number", Format::Date, false), "not a number");
    }
}

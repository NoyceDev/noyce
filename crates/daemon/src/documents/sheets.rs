//! Spreadsheets of Excel 97 to 2003 (xls), its binary format (xlsb) and OpenDocument (ods).

use super::Unreadable;
use calamine::{Data, Reader, SheetVisible, open_workbook_auto_from_rs};
use noyce_core::document::{Cell, Document, Part, PartKind, Row, plain};
use std::io::Cursor;

/// Most cells of all sheets together.
const MAX_CELLS: usize = 100_000;

fn shown(value: &Data) -> String {
    match value {
        Data::Empty => String::new(),
        Data::Bool(it) => it.to_string().to_uppercase(),
        Data::DateTime(it) if it.is_datetime() => {
            let date = it.as_datetime();
            date.map_or_else(
                || it.as_f64().to_string(),
                |it| {
                    let text = it.format("%Y-%m-%d %H:%M:%S").to_string();
                    text.strip_suffix(" 00:00:00").unwrap_or(&text).to_owned()
                },
            )
        }
        value => value.to_string(),
    }
}

/// A formula as people write it; OpenDocument puts the cells it names in brackets.
fn formula_of(text: &str) -> String {
    match text.strip_prefix("of:=") {
        Some(it) => format!(
            "={}",
            it.replace("[.", "")
                .replace(":.", ":")
                .replace(['[', ']'], "")
        ),
        None => format!("={}", text.trim_start_matches('=')),
    }
}

/// calamine can panic on a damaged file. A release build has no way back from that, which is one
/// reason files are read in a process of their own; any other build gives the same answer here.
pub(super) fn read(bytes: &[u8]) -> Result<Document, Unreadable> {
    std::panic::catch_unwind(|| book(bytes)).unwrap_or(Err(Unreadable::Damaged))
}

fn book(bytes: &[u8]) -> Result<Document, Unreadable> {
    use calamine::Error::{Ods, Xls, Xlsb};
    let why = |error: calamine::Error| match error {
        Xls(calamine::XlsError::Password)
        | Ods(calamine::OdsError::Password)
        | Xlsb(calamine::XlsbError::Password) => Unreadable::Locked,
        _ => Unreadable::Damaged,
    };
    let mut book = open_workbook_auto_from_rs(Cursor::new(bytes)).map_err(why)?;
    let mut out = Document::default();
    let mut left = MAX_CELLS;
    for sheet in book.sheets_metadata().to_owned() {
        let mut part = Part {
            kind: PartKind::Sheet,
            name: sheet.name.clone(),
            hidden: sheet.visible != SheetVisible::Visible,
            ..Part::default()
        };
        // A chart on a sheet of its own has no cells.
        let values = book.worksheet_range(&sheet.name).unwrap_or_default();
        let formulas = book.worksheet_formula(&sheet.name).unwrap_or_default();
        let start = values.start().unwrap_or_default();
        let end = values.end().unwrap_or_default();
        for (row, number) in values.rows().zip(start.0..) {
            let mut cells = Vec::new();
            for (value, column) in row.iter().zip(start.1..) {
                let formula = formulas
                    .get_value((number, column))
                    .filter(|it| !it.is_empty());
                let text = shown(value);
                if text.is_empty() && formula.is_none() {
                    continue;
                }
                cells.push(Cell {
                    column: column + 1,
                    text: plain(&text),
                    formula: formula.map(|it| formula_of(it)),
                    ..Cell::default()
                });
            }
            if cells.is_empty() {
                continue;
            }
            if left < cells.len() {
                part.rows = Some(u64::from(end.0) + 1);
                break;
            }
            left -= cells.len();
            part.grid.push(Row {
                number: number + 1,
                cells,
            });
        }
        out.parts.push(part);
    }
    if out.parts.is_empty() {
        return Err(Unreadable::Damaged);
    }
    Ok(out)
}

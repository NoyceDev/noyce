//! Jupyter notebooks: the cells in order, with what running them gave.

use super::text::decode;
use super::{Unreadable, html};
use crate::plugins::decode_base64;
use noyce_core::document::{Block, Body, Document, Part, plain};
use serde_json::Value;

/// Most lines and characters kept of one output.
const MAX_LINES: usize = 200;
const MAX_OUTPUT: usize = 20_000;
/// Most cells.
const MAX_CELLS: usize = 5_000;
/// The kinds of picture an output holds, and the ends of their names here.
const PICTURES: [(&str, &str); 4] = [
    ("image/png", "png"),
    ("image/jpeg", "jpg"),
    ("image/gif", "gif"),
    ("image/svg+xml", "svg"),
];

/// Text, which notebooks write whole or as a list of lines.
fn joined(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(lines) => lines.iter().filter_map(Value::as_str).collect(),
        _ => String::new(),
    }
}

/// Without the colors for a terminal, and cut when a loop printed far too much.
fn output(text: &str) -> String {
    let mut clean = String::with_capacity(text.len().min(MAX_OUTPUT * 2));
    let mut chars = text.chars();
    while let Some(it) = chars.next() {
        if it == '\u{1b}' {
            // Up to the letter that ends it.
            let _ = chars.find(|it| it.is_ascii_alphabetic());
        } else {
            clean.push(it);
        }
    }
    // How it started and how it ended say the most.
    let lines: Vec<&str> = clean.lines().collect();
    let mut kept = if lines.len() > MAX_LINES {
        let more = lines.len() - MAX_LINES;
        let more = noyce_core::document::counted(more as u64);
        let (start, end) = (&lines[..MAX_LINES - 50], &lines[lines.len() - 50..]);
        let (start, end) = (start.join("\n"), end.join("\n"));
        format!("{start}\n... {more} lines are left out here ...\n{end}")
    } else {
        lines.join("\n")
    };
    if let Some((end, _)) = kept.char_indices().nth(MAX_OUTPUT) {
        kept.truncate(end);
        kept.push_str("\n... the rest of this output is left out");
    }
    kept
}

fn open(bytes: &[u8]) -> Result<Value, Unreadable> {
    let book: Value = serde_json::from_str(&decode(bytes).0).map_err(|_| Unreadable::Damaged)?;
    Ok(book)
}

/// The cells, also of the notebooks of before 2015.
fn cells(book: &Value) -> Result<&Vec<Value>, Unreadable> {
    let cells = book["cells"].as_array();
    let old = || book["worksheets"][0]["cells"].as_array();
    cells.or_else(old).ok_or(Unreadable::Damaged)
}

/// What an output says, best first: a table, a picture, words.
fn shown(output_: &Value, title: String, entry: &str) -> Vec<Block> {
    let printed = |title: String, text: &str| -> Vec<Block> {
        let text = output(text);
        let language = String::new();
        if text.trim().is_empty() {
            return Vec::new();
        }
        vec![
            Body::Code {
                title,
                language,
                text,
            }
            .into(),
        ]
    };
    match output_["output_type"].as_str() {
        Some("stream") => {
            let printed_as = match output_["name"].as_str() {
                Some("stderr") => "Printed as an error",
                _ => "Printed",
            };
            printed(printed_as.to_owned(), &joined(&output_["text"]))
        }
        Some("error" | "pyerr") => {
            let trace = joined(&output_["traceback"]);
            let short = format!(
                "{}: {}",
                output_["ename"].as_str().unwrap_or("Error"),
                output_["evalue"].as_str().unwrap_or_default()
            );
            let trace = match output_["traceback"].as_array() {
                Some(lines) if !trace.is_empty() => {
                    let lines = lines.iter().filter_map(Value::as_str);
                    lines.collect::<Vec<_>>().join("\n")
                }
                _ => short,
            };
            printed("Error".to_owned(), &trace)
        }
        _ => {
            let data = &output_["data"];
            if let Some((_, end)) = PICTURES.iter().find(|it| !data[it.0].is_null()) {
                let (alt, entry) = (title, format!("{entry}.{end}"));
                return vec![Body::Picture { alt, entry }.into()];
            }
            let page = joined(&data["text/html"]);
            let mut blocks = html::blocks(&page);
            if blocks
                .iter()
                .any(|it| matches!(it.body, Body::Table { .. }))
            {
                for block in &mut blocks {
                    if let Body::Table { title: name, rows } = &mut block.body {
                        if name.is_empty() {
                            name.clone_from(&title);
                        }
                        rows.truncate(MAX_LINES);
                    }
                }
                return blocks;
            }
            let markdown = joined(&data["text/markdown"]);
            if !markdown.is_empty() {
                return vec![
                    Body::Markdown {
                        text: output(&markdown),
                    }
                    .into(),
                ];
            }
            printed(title, &joined(&data["text/plain"]))
        }
    }
}

pub(super) fn read(bytes: &[u8]) -> Result<Document, Unreadable> {
    let book = open(bytes)?;
    let cells = cells(&book)?;
    let meta = &book["metadata"];
    let language = meta["language_info"]["name"].as_str();
    let language = language.or_else(|| meta["kernelspec"]["language"].as_str());
    let language = language.unwrap_or("python").to_lowercase();
    let mut blocks = Vec::new();
    for (cell, number) in cells.iter().take(MAX_CELLS).zip(1..) {
        let source = &cell["source"];
        let text = joined(if source.is_null() {
            &cell["input"]
        } else {
            source
        });
        match cell["cell_type"].as_str() {
            Some("markdown") => blocks.push(
                Body::Markdown {
                    text: noyce_core::document::clip(&text),
                }
                .into(),
            ),
            Some("heading") => {
                let level = u8::try_from(cell["level"].as_u64().unwrap_or(1)).unwrap_or(1);
                blocks.push(
                    Body::Heading {
                        level,
                        text: plain(&text),
                    }
                    .into(),
                );
            }
            Some("code") => {
                let count = cell["execution_count"].as_u64();
                let count = count.or_else(|| cell["prompt_number"].as_u64());
                let ran = count.map_or("not run".to_owned(), |it| it.to_string());
                let title = format!("In [{ran}]");
                let (language, text) = (language.clone(), noyce_core::document::clip(&text));
                blocks.push(
                    Body::Code {
                        title,
                        language,
                        text,
                    }
                    .into(),
                );
                for (it, at) in cell["outputs"].as_array().into_iter().flatten().zip(1..) {
                    blocks.extend(shown(
                        it,
                        format!("Out [{ran}]"),
                        &format!("cell-{number}-output-{at}"),
                    ));
                }
            }
            _ if text.trim().is_empty() => {}
            _ => {
                let (title, language) = Default::default();
                let text = noyce_core::document::clip(&text);
                blocks.push(
                    Body::Code {
                        title,
                        language,
                        text,
                    }
                    .into(),
                );
            }
        }
    }
    let mut notes = Vec::new();
    if cells.len() > MAX_CELLS {
        let all = cells.len();
        notes.push(format!("Showing the first {MAX_CELLS} cells of {all}."));
    }
    Ok(Document {
        notes,
        parts: vec![Part {
            blocks,
            ..Part::default()
        }],
        ..Document::default()
    })
}

/// The picture called `entry`, such as `cell-3-output-1.png`.
pub(super) fn picture(bytes: &[u8], entry: &str) -> Result<Vec<u8>, Unreadable> {
    let find = || {
        let (name, end) = entry.strip_prefix("cell-")?.rsplit_once('.')?;
        let (cell, output) = name.split_once("-output-")?;
        let at = |it: &str| it.parse::<usize>().ok()?.checked_sub(1);
        let book = open(bytes).ok()?;
        let output = cells(&book).ok()?.get(at(cell)?)?["outputs"].get(at(output)?)?;
        let (kind, _) = PICTURES.iter().find(|it| it.1 == end)?;
        let data = joined(&output["data"][kind]);
        if end == "svg" {
            return Some(data.into_bytes());
        }
        decode_base64(&data)
    };
    find().ok_or(Unreadable::Damaged)
}

//! OpenDocument texts and presentations (odt, odp). Spreadsheets are in `sheets.rs`.

use super::Unreadable;
use super::package::{MAX_DEPTH, Package, attr, child, is, parse};
use noyce_core::document::{
    Aside, AsideKind, Block, Body, Cell, Change, Document, Part, PartKind, Row, Run,
};
use roxmltree::Node;

/// Most empty rows or spaces one element stands for.
const MAX_REPEAT: u32 = 200;

/// Whether the file has a password.
pub(super) fn is_locked(package: &mut Package<'_>) -> Result<bool, Unreadable> {
    Ok(package
        .xml("META-INF/manifest.xml")?
        .contains("encryption-data"))
}

#[derive(Default)]
struct Words {
    runs: Vec<Run>,
    asides: Vec<Aside>,
    /// Pictures and text boxes that stand in the paragraph.
    after: Vec<Block>,
}

impl Words {
    fn push(&mut self, text: &str) {
        match self.runs.last_mut() {
            Some(Run::Plain(last)) => last.push_str(text),
            _ => self.runs.push(Run::Plain(text.to_owned())),
        }
    }
}

fn times(node: Node<'_, '_>, name: &str) -> u32 {
    let number = attr(node, name).and_then(|it| it.parse().ok());
    number.unwrap_or(1).clamp(1, MAX_REPEAT)
}

/// Everything below a node as one line.
fn flat(node: Node<'_, '_>) -> String {
    let texts = node.descendants().filter(|it| it.is_text());
    let texts: Vec<_> = texts
        .filter_map(|it| it.text())
        .map(str::trim)
        .filter(|it| !it.is_empty())
        .collect();
    texts.join(" ")
}

fn words(node: Node<'_, '_>, out: &mut Words, depth: usize) {
    if depth > MAX_DEPTH {
        return;
    }
    for it in node.children() {
        if let Some(text) = it.text().filter(|_| it.is_text()) {
            out.push(text);
            continue;
        }
        match it.tag_name().name() {
            "s" => out.push(&" ".repeat(times(it, "c") as usize)),
            "tab" => out.push("\t"),
            "line-break" => out.push("\n"),
            "annotation" => {
                let said = it.children().filter(|it| is(*it, "p") || is(*it, "list"));
                let said: Vec<_> = said.map(flat).collect();
                out.asides.push(Aside {
                    kind: AsideKind::Comment,
                    by: child(it, "creator").map(flat).unwrap_or_default(),
                    on: String::new(),
                    text: said.join("\n"),
                });
            }
            "note" => {
                let mark = child(it, "note-citation").map(flat).unwrap_or_default();
                out.push(&format!("[{mark}]"));
                out.asides.push(Aside {
                    kind: AsideKind::Footnote,
                    by: String::new(),
                    on: mark,
                    text: child(it, "note-body").map(flat).unwrap_or_default(),
                });
            }
            "frame" => blocks(it, 0, &mut out.after, depth + 1),
            "annotation-end" | "tracked-changes" => {}
            _ => words(it, out, depth + 1),
        }
    }
}

fn table(node: Node<'_, '_>, depth: usize) -> Block {
    let mut rows = Vec::new();
    let mut asides = Vec::new();
    // Not the rows of a table inside a cell.
    let own = |it: &Node<'_, '_>| it.ancestors().skip(1).find(|it| is(*it, "table")) == Some(node);
    for row in node
        .descendants()
        .filter(|it| is(*it, "table-row"))
        .filter(own)
    {
        let mut cells = Vec::new();
        let mut column = 1;
        for cell in row.children().filter(Node::is_element) {
            let again = times(cell, "number-columns-repeated");
            if is(cell, "table-cell") {
                let mut inside = Vec::new();
                blocks(cell, 0, &mut inside, depth + 1);
                let mut text = Vec::new();
                for block in inside {
                    let said = match block.body {
                        Body::Heading { text, .. }
                        | Body::Text { text }
                        | Body::Item { text, .. } => text,
                        Body::Picture { alt, .. } => vec![Run::Plain(format!("[Picture: {alt}]"))],
                        _ => Vec::new(),
                    };
                    if !text.is_empty() && !said.is_empty() {
                        text.push(Run::Plain("\n".to_owned()));
                    }
                    text.extend(said);
                    asides.extend(block.asides);
                }
                let span = |name| times(cell, name) - 1;
                cells.push(Cell {
                    column,
                    text,
                    across: span("number-columns-spanned"),
                    down: span("number-rows-spanned"),
                    ..Cell::default()
                });
            }
            column += again;
        }
        rows.push(Row {
            number: u32::try_from(rows.len() + 1).unwrap_or(u32::MAX),
            cells,
        });
    }
    Block {
        body: Body::Table {
            title: String::new(),
            rows,
        },
        asides,
    }
}

/// The blocks below a node; `list` counts the lists around them.
fn blocks(node: Node<'_, '_>, list: u8, out: &mut Vec<Block>, depth: usize) {
    if depth > MAX_DEPTH {
        return;
    }
    for it in node.children().filter(Node::is_element) {
        match it.tag_name().name() {
            name @ ("h" | "p") => {
                let mut said = Words::default();
                words(it, &mut said, depth + 1);
                let text = said.runs;
                let level = attr(it, "outline-level").and_then(|it| it.parse().ok());
                let body = match (name, list) {
                    ("h", _) => Body::Heading {
                        level: level.unwrap_or(1),
                        text,
                    },
                    (_, 0) => Body::Text { text },
                    _ => Body::Item {
                        level: list - 1,
                        ordered: false,
                        text,
                    },
                };
                if !noyce_core::document::words(match &body {
                    Body::Heading { text, .. } | Body::Text { text } | Body::Item { text, .. } => {
                        text
                    }
                    _ => &[],
                })
                .trim()
                .is_empty()
                    || !said.asides.is_empty()
                {
                    out.push(Block {
                        body,
                        asides: said.asides,
                    });
                }
                out.append(&mut said.after);
            }
            "list" => blocks(it, list.saturating_add(1), out, depth + 1),
            "table" => out.push(table(it, depth)),
            "image" => {
                let place = attr(it, "href")
                    .unwrap_or_default()
                    .trim_start_matches("./");
                let frame = it.parent();
                let named = frame
                    .and_then(|it| child(it, "desc").or_else(|| child(it, "title")))
                    .map(flat);
                let alt =
                    named.or_else(|| frame.and_then(|it| attr(it, "name")).map(str::to_owned));
                // One on the web is not fetched, and one of a program's own kind has a picture beside it.
                if !place.is_empty()
                    && !place.contains("://")
                    && !place.starts_with("ObjectReplacements")
                {
                    out.push(
                        Body::Picture {
                            alt: alt.unwrap_or_default(),
                            entry: place.to_owned(),
                        }
                        .into(),
                    );
                }
            }
            "tracked-changes" => {
                for change in it.children().filter(|it| is(*it, "changed-region")) {
                    let Some(gone) = child(change, "deletion") else {
                        continue;
                    };
                    let by = gone.descendants().find(|it| is(*it, "creator")).map(flat);
                    let texts = gone
                        .children()
                        .filter(|it| !is(*it, "change-info"))
                        .map(flat);
                    let text = Run::Changed {
                        change: Change::Deleted,
                        by: by.unwrap_or_default(),
                        text: texts.collect::<Vec<_>>().join("\n"),
                    };
                    out.push(Body::Text { text: vec![text] }.into());
                }
            }
            "notes" | "sequence-decls" | "forms" | "annotation" => {}
            _ => blocks(it, list, out, depth + 1),
        }
    }
}

/// Reads an odt or odp.
pub(super) fn read(package: &mut Package<'_>) -> Result<Document, Unreadable> {
    if is_locked(package)? {
        return Err(Unreadable::Locked);
    }
    let text = package.xml("content.xml")?;
    let xml = parse(&text)?;
    let body = xml
        .descendants()
        .find(|it| is(*it, "body"))
        .ok_or(Unreadable::Damaged)?;
    let mut out = Document::default();
    if let Some(slides) = child(body, "presentation") {
        for (slide, at) in slides.children().filter(|it| is(*it, "page")).zip(1..) {
            let mut part = Part {
                kind: PartKind::Slide,
                name: format!("Slide {at}"),
                ..Part::default()
            };
            blocks(slide, 0, &mut part.blocks, 0);
            let mut notes = Vec::new();
            if let Some(it) = child(slide, "notes") {
                blocks(it, 0, &mut notes, 0);
            }
            let notes: Vec<_> = notes
                .iter()
                .filter_map(|it| match &it.body {
                    Body::Text { text } | Body::Item { text, .. } => {
                        Some(noyce_core::document::words(text))
                    }
                    _ => None,
                })
                .collect();
            if !notes.is_empty() {
                part.asides.push(Aside {
                    kind: AsideKind::Notes,
                    by: String::new(),
                    on: String::new(),
                    text: notes.join("\n"),
                });
            }
            out.parts.push(part);
        }
    } else {
        let mut part = Part::default();
        blocks(body, 0, &mut part.blocks, 0);
        out.parts.push(part);
    }
    Ok(out)
}

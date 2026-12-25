//! PowerPoint: the slides in the order they are shown, with speaker notes and comments.

use super::Unreadable;
use super::package::{Package, attr, child, is, parse, rel_attr, within};
use noyce_core::document::{
    Aside, AsideKind, Block, Body, Cell, Document, Part, PartKind, Row, clip, plain,
};
use roxmltree::Node;
use std::collections::HashMap;

pub(super) fn read(package: &mut Package<'_>, main: &str) -> Result<Document, Unreadable> {
    let rels = package.rels(main)?;
    let mut people = HashMap::new();
    for rel in rels
        .iter()
        .filter(|it| matches!(&*it.kind, "commentAuthors" | "authors"))
    {
        let text = package.xml(&rel.target)?;
        for it in parse(&text)?.descendants() {
            if let (Some(id), Some(name)) = (attr(it, "id"), attr(it, "name")) {
                people.insert(id.to_owned(), name.to_owned());
            }
        }
    }
    let text = package.xml(main)?;
    let xml = parse(&text)?;
    let order = xml.descendants().filter(|it| is(*it, "sldId"));
    let slides = order.filter_map(|it| {
        let id = rel_attr(it, "id")?;
        rels.iter().find(|it| it.id == id)
    });
    let mut parts = Vec::new();
    for (slide, number) in slides.zip(1..) {
        parts.push(read_slide(package, &slide.target, number, &people)?);
    }
    Ok(Document {
        parts,
        ..Document::default()
    })
}

fn read_slide(
    package: &mut Package<'_>,
    name: &str,
    number: usize,
    people: &HashMap<String, String>,
) -> Result<Part, Unreadable> {
    let rels = package.rels(name)?;
    let text = package.xml(name)?;
    let xml = parse(&text)?;
    let mut blocks = Vec::new();
    for it in within(xml.root()) {
        match it.tag_name().name() {
            "sp" => shape(it, &mut blocks),
            "pic" | "chart" => blocks.extend(package.drawn(it, &rels)?),
            "tbl" => {
                let (title, rows) = (String::new(), table_rows(it));
                blocks.push(Body::Table { title, rows }.into());
            }
            // A diagram (SmartArt) keeps its words in a part of its own.
            "relIds" => {
                let diagram = rel_attr(it, "dm");
                if let Some(rel) = rels.iter().find(|it| Some(&*it.id) == diagram) {
                    let text = package.xml(&rel.target)?;
                    if !text.is_empty() {
                        paragraphs(parse(&text)?.root(), true, &mut blocks);
                    }
                }
            }
            _ => {}
        }
    }
    // The title is read first, wherever it lies on the slide.
    blocks.sort_by_key(|it: &Block| !matches!(it.body, Body::Heading { level: 1, .. }));
    let mut asides = Vec::new();
    for rel in &rels {
        match &*rel.kind {
            "notesSlide" => {
                let text = package.xml(&rel.target)?;
                let xml = parse(&text)?;
                let body = |it: &Node<'_, '_>| is(*it, "sp") && placeholder(*it) == Some("body");
                let said = within(xml.root()).filter(body).map(lines);
                let text = said.collect::<Vec<_>>().join("\n");
                if !text.trim().is_empty() {
                    asides.push(aside(AsideKind::Notes, String::new(), &text));
                }
            }
            "comments" => {
                let text = package.xml(&rel.target)?;
                let xml = parse(&text)?;
                // `text` in the older kind of comment, `txBody` in the newer, whose replies
                // are elements of their own.
                let is_comment = |it: &Node<'_, '_>| is(*it, "cm") || is(*it, "reply");
                for it in within(xml.root()).filter(is_comment) {
                    let by = attr(it, "authorId").and_then(|it| people.get(it));
                    let text = match (child(it, "text"), child(it, "txBody")) {
                        (Some(text), _) => text.text().unwrap_or_default().to_owned(),
                        (_, Some(body)) => lines(body),
                        _ => continue,
                    };
                    asides.push(aside(
                        AsideKind::Comment,
                        by.cloned().unwrap_or_default(),
                        &text,
                    ));
                }
            }
            _ => {}
        }
    }
    Ok(Part {
        kind: PartKind::Slide,
        name: format!("Slide {number}"),
        hidden: matches!(attr(xml.root_element(), "show"), Some("0" | "false")),
        blocks,
        asides,
        ..Part::default()
    })
}

fn aside(kind: AsideKind, by: String, text: &str) -> Aside {
    let (on, text) = (String::new(), clip(text.trim()));
    Aside { kind, by, on, text }
}

/// What a shape is there for: `title`, `body`; `None` for one the author drew.
fn placeholder<'a>(shape: Node<'a, '_>) -> Option<&'a str> {
    let it = within(shape).find(|it| is(*it, "ph"))?;
    // One without a type is the main text of its layout.
    Some(attr(it, "type").unwrap_or("body"))
}

fn shape(shape: Node<'_, '_>, out: &mut Vec<Block>) {
    let kind = placeholder(shape);
    // The number, date and footer that every slide repeats.
    if matches!(kind, Some("sldNum" | "dt" | "ftr" | "hdr")) {
        return;
    }
    let Some(body) = child(shape, "txBody") else {
        let named = within(shape).find(|it| is(*it, "cNvPr"));
        let alt = named.and_then(|it| attr(it, "descr")).unwrap_or_default();
        if !alt.is_empty() {
            let text = plain(&format!("[Shape: {alt}]"));
            out.push(Body::Text { text }.into());
        }
        return;
    };
    let level = match kind {
        Some("title" | "ctrTitle") => 1,
        Some("subTitle") => 2,
        _ => return paragraphs(body, kind == Some("body"), out),
    };
    let text = plain(lines(body).trim());
    if !text.is_empty() {
        out.push(Body::Heading { level, text }.into());
    }
}

/// The words of one paragraph.
fn line(paragraph: Node<'_, '_>) -> String {
    let parts = within(paragraph).map(|it| match it.tag_name().name() {
        "t" => it.text().unwrap_or_default(),
        "br" => "\n",
        _ => "",
    });
    parts.collect()
}

fn lines(node: Node<'_, '_>) -> String {
    let all = within(node).filter(|it| is(*it, "p")).map(line);
    all.collect::<Vec<_>>().join("\n")
}

fn paragraphs(node: Node<'_, '_>, listed: bool, out: &mut Vec<Block>) {
    for it in within(node).filter(|it| is(*it, "p")) {
        let text = plain(line(it).trim());
        if text.is_empty() {
            continue;
        }
        let properties = child(it, "pPr");
        let has = |name| properties.is_some_and(|it| child(it, name).is_some());
        let level = properties.and_then(|it| attr(it, "lvl")?.parse::<u8>().ok());
        let level = level.unwrap_or(0).min(8);
        let ordered = has("buAutoNum");
        let item = (listed && !has("buNone")) || level > 0 || ordered || has("buChar");
        out.push(if item {
            Body::Item {
                level,
                ordered,
                text,
            }
            .into()
        } else {
            Body::Text { text }.into()
        });
    }
}

fn table_rows(table: Node<'_, '_>) -> Vec<Row> {
    let rows = table.children().filter(|it| is(*it, "tr"));
    let cell = |(it, column): (Node<'_, '_>, u32)| {
        // The cells a merged one covers are still there, marked.
        if attr(it, "hMerge").or_else(|| attr(it, "vMerge")).is_some() {
            return None;
        }
        let more = |name| attr(it, name).and_then(|it| it.parse::<u32>().ok());
        let more = |name| more(name).unwrap_or(1).clamp(1, 1_000) - 1;
        Some(Cell {
            column,
            text: plain(lines(it).trim()),
            across: more("gridSpan"),
            down: more("rowSpan"),
            ..Cell::default()
        })
    };
    let row = |(it, number): (Node<'_, '_>, u32)| Row {
        number,
        cells: it
            .children()
            .filter(|it| is(*it, "tc"))
            .zip(1..)
            .filter_map(cell)
            .collect(),
    };
    rows.zip(1..).map(row).collect()
}

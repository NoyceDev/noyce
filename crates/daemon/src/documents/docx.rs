//! Word: the text with its headings, lists, tables and tracked changes, and beside it the
//! comments, footnotes, headers and footers.

use super::Unreadable;
use super::package::{MAX_DEPTH, Package, Rel, attr, child, is, parse, texts, within};
use noyce_core::document::{
    Aside, AsideKind, Block, Body, Cell, Change, Document, Part, Row, Run, clip, words,
};
use roxmltree::Node;
use std::collections::HashMap;

/// A paragraph style: what it is called decides whether it is a heading.
#[derive(Default)]
struct Style {
    based: Option<String>,
    level: Option<u8>,
    list: Option<(String, u8)>,
}

struct Reader<'p, 'b> {
    package: &'p mut Package<'b>,
    rels: Vec<Rel>,
    styles: HashMap<String, Style>,
    /// The lists and levels that count instead of having bullets.
    ordered: Vec<(String, u8)>,
    comments: HashMap<String, (String, String)>,
    /// By element: `footnoteReference` or `endnoteReference`, and the id.
    footnotes: HashMap<(&'static str, String), String>,
    /// How many footnotes the text has named.
    named: usize,
    /// Comments whose words are being read, with the words so far.
    open: Vec<(String, String)>,
    too_deep: bool,
}

/// A paragraph while it is read.
#[derive(Default)]
struct Paragraph {
    runs: Vec<Run>,
    asides: Vec<Aside>,
    /// Pictures, charts and text boxes in it.
    after: Vec<Block>,
}

type Changed<'c> = Option<(Change, &'c str)>;

pub(super) fn read(package: &mut Package<'_>, main: &str) -> Result<Document, Unreadable> {
    let rels = package.rels(main)?;
    let one = |kind: &str| rels.iter().find(|it| it.kind == kind);
    let mut part = |kind: &str| {
        let name = one(kind).map(|it| it.target.clone());
        name.map_or(Ok(String::new()), |it| package.xml(&it))
    };
    let (styles, numbering) = (part("styles")?, part("numbering")?);
    let (comments, footnotes) = (part("comments")?, part("footnotes")?);
    let endnotes = part("endnotes")?;
    let mut asides = Vec::new();
    for (name, kind) in [("header", AsideKind::Header), ("footer", AsideKind::Footer)] {
        for rel in rels.iter().filter(|it| it.kind == name) {
            let text = package.xml(&rel.target)?;
            let text = parse(&text).map(|it| paragraphs(it.root()))?;
            let aside = said(kind, text);
            // Word writes one for the first page, the odd and the even ones.
            if !aside.text.is_empty() && !asides.contains(&aside) {
                asides.push(aside);
            }
        }
    }
    let mut notes = HashMap::new();
    for (name, list) in [
        ("footnoteReference", footnotes),
        ("endnoteReference", endnotes),
    ] {
        for (id, text) in listed(&list, "id")? {
            notes.insert((name, id), text.1);
        }
    }
    let text = package.xml(main)?;
    let xml = parse(&text)?;
    let mut reader = Reader {
        rels,
        styles: read_styles(&styles)?,
        ordered: read_numbering(&numbering)?,
        comments: listed(&comments, "id")?.into_iter().collect(),
        footnotes: notes,
        named: 0,
        open: Vec::new(),
        too_deep: false,
        package,
    };
    let mut blocks = Vec::new();
    let body = child(xml.root_element(), "body").ok_or(Unreadable::Damaged)?;
    reader.blocks(body, 0, &mut blocks)?;
    let mut notes = Vec::new();
    if reader.too_deep {
        notes.push("Text inside very many nested boxes or tables was left out.".to_owned());
    }
    Ok(Document {
        notes,
        parts: vec![Part {
            blocks,
            asides,
            ..Part::default()
        }],
        ..Document::default()
    })
}

fn said(kind: AsideKind, text: String) -> Aside {
    let (by, on) = Default::default();
    Aside { kind, by, on, text }
}

/// The words of the paragraphs in `node`, one to a line.
fn paragraphs(node: Node<'_, '_>) -> String {
    let lines = within(node).filter(|it| is(*it, "p"));
    let lines = lines.map(|it| texts(it, &["t"]));
    clip(lines.collect::<Vec<_>>().join("\n").trim())
}

/// The id of a comment or footnote, who wrote it and what it says.
type Said = (String, (String, String));

/// Comments, footnotes and endnotes: by id, who wrote each and what it says.
fn listed(text: &str, id: &str) -> Result<Vec<Said>, Unreadable> {
    if text.is_empty() {
        return Ok(Vec::new());
    }
    let xml = parse(text)?;
    let all = xml.root_element().children().filter(Node::is_element);
    Ok(all
        .filter_map(|it| {
            let by = attr(it, "author").unwrap_or_default().to_owned();
            Some((attr(it, id)?.to_owned(), (by, paragraphs(it))))
        })
        .collect())
}

fn val<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    attr(child(node, name)?, "val")
}

/// The list a paragraph or style is in, and how deep.
fn list_of(properties: Node<'_, '_>) -> Option<(String, u8)> {
    let list = child(properties, "numPr")?;
    let level = val(list, "ilvl").and_then(|it| it.parse().ok());
    Some((val(list, "numId")?.to_owned(), level.unwrap_or(0).min(8)))
}

fn outline(properties: Node<'_, '_>) -> Option<u8> {
    let level: u8 = val(properties, "outlineLvl")?.parse().ok()?;
    (level < 9).then_some(level + 1)
}

fn read_styles(text: &str) -> Result<HashMap<String, Style>, Unreadable> {
    if text.is_empty() {
        return Ok(HashMap::new());
    }
    let xml = parse(text)?;
    let styles = xml.descendants().filter(|it| is(*it, "style"));
    Ok(styles
        .filter_map(|it| {
            let name = val(it, "name").unwrap_or_default().to_lowercase();
            let named = match name.strip_prefix("heading ") {
                Some(level) => level.parse().ok(),
                None => (name == "title").then_some(1),
            };
            let properties = child(it, "pPr");
            let style = Style {
                based: val(it, "basedOn").map(str::to_owned),
                level: named.or_else(|| outline(properties?)),
                list: properties.and_then(list_of),
            };
            Some((attr(it, "styleId")?.to_owned(), style))
        })
        .collect())
}

fn read_numbering(text: &str) -> Result<Vec<(String, u8)>, Unreadable> {
    if text.is_empty() {
        return Ok(Vec::new());
    }
    let xml = parse(text)?;
    let all = |name| xml.descendants().filter(move |it| is(*it, name));
    let mut counted = Vec::new();
    for list in all("abstractNum") {
        for level in list.children().filter(|it| is(*it, "lvl")) {
            let bullets = matches!(val(level, "numFmt"), None | Some("bullet" | "none"));
            let depth = attr(level, "ilvl").and_then(|it| it.parse::<u8>().ok());
            if let (false, Some(depth), Some(id)) = (bullets, depth, attr(list, "abstractNumId")) {
                counted.push((id, depth));
            }
        }
    }
    let mut out = Vec::new();
    for list in all("num") {
        let of = val(list, "abstractNumId");
        let id = attr(list, "numId").unwrap_or_default();
        let levels = counted.iter().filter(|it| Some(it.0) == of);
        out.extend(levels.map(|it| (id.to_owned(), it.1)));
    }
    Ok(out)
}

/// What only wraps what is inside it.
const WRAPS: [&str; 11] = [
    "sdt",
    "sdtContent",
    "customXml",
    "smartTag",
    "ins",
    "del",
    "moveFrom",
    "moveTo",
    "AlternateContent",
    "Choice",
    "txbxContent",
];

/// The rows of a table or the cells of a row, also when something is wrapped around them.
fn inside<'a, 'i>(node: Node<'a, 'i>, name: &str, depth: usize) -> Vec<Node<'a, 'i>> {
    let mut out = Vec::new();
    for it in node.children() {
        if is(it, name) {
            out.push(it);
        } else if it.is_element() && WRAPS.contains(&it.tag_name().name()) && depth < MAX_DEPTH {
            out.extend(inside(it, name, depth + 1));
        }
    }
    out
}

impl Reader<'_, '_> {
    fn blocks(
        &mut self,
        node: Node<'_, '_>,
        depth: usize,
        out: &mut Vec<Block>,
    ) -> Result<(), Unreadable> {
        if depth > MAX_DEPTH {
            self.too_deep = true;
            return Ok(());
        }
        for it in node.children().filter(Node::is_element) {
            match it.tag_name().name() {
                "p" => self.paragraph(it, depth, out)?,
                "tbl" => {
                    let rows = self.table(it, depth)?;
                    let title = String::new();
                    out.push(Body::Table { title, rows }.into());
                }
                name if WRAPS.contains(&name) => self.blocks(it, depth + 1, out)?,
                _ => {}
            }
        }
        Ok(())
    }

    fn paragraph(
        &mut self,
        node: Node<'_, '_>,
        depth: usize,
        out: &mut Vec<Block>,
    ) -> Result<(), Unreadable> {
        let mut read = Paragraph::default();
        self.inline(node, None, depth, &mut read)?;
        for (_, words) in &mut self.open {
            words.push(' ');
        }
        let (level, list) = self.look(child(node, "pPr"));
        let text = read.runs;
        if !words(&text).trim().is_empty() || !read.asides.is_empty() {
            let body = if let Some(level) = level {
                Body::Heading { level, text }
            } else if let Some(list) = list {
                let ordered = self.ordered.contains(&list);
                let level = list.1;
                Body::Item {
                    level,
                    ordered,
                    text,
                }
            } else {
                Body::Text { text }
            };
            let asides = read.asides;
            out.push(Block { body, asides });
        }
        out.append(&mut read.after);
        Ok(())
    }

    /// Whether a paragraph is a heading, and the list it is in: said by itself or by its style.
    fn look(&self, properties: Option<Node<'_, '_>>) -> (Option<u8>, Option<(String, u8)>) {
        let Some(properties) = properties else {
            return (None, None);
        };
        let (mut level, mut list) = (outline(properties), list_of(properties));
        let mut name = val(properties, "pStyle").map(str::to_owned);
        // A style can be based on another one; a file can make that a circle.
        for _ in 0..10 {
            let Some(style) = name.and_then(|it| self.styles.get(&it)) else {
                break;
            };
            level = level.or(style.level);
            list = list.or_else(|| style.list.clone());
            name = style.based.clone();
        }
        // List 0 takes a paragraph out of the list its style puts it in.
        (level, list.filter(|it| it.0 != "0"))
    }

    fn inline(
        &mut self,
        node: Node<'_, '_>,
        changed: Changed<'_>,
        depth: usize,
        out: &mut Paragraph,
    ) -> Result<(), Unreadable> {
        if depth > MAX_DEPTH {
            self.too_deep = true;
            return Ok(());
        }
        for it in node.children().filter(Node::is_element) {
            let id = || attr(it, "id").unwrap_or_default().to_owned();
            let by = || attr(it, "author").unwrap_or_default();
            match it.tag_name().name() {
                "t" | "delText" => self.say(it.text().unwrap_or_default(), changed, out),
                "tab" => self.say("\t", changed, out),
                "br" if matches!(attr(it, "type"), Some("page" | "column")) => {}
                "br" | "cr" => self.say("\n", changed, out),
                "noBreakHyphen" => self.say("-", changed, out),
                "ins" | "moveTo" => {
                    self.inline(it, Some((Change::Inserted, by())), depth + 1, out)?;
                }
                "del" | "moveFrom" => {
                    self.inline(it, Some((Change::Deleted, by())), depth + 1, out)?;
                }
                "commentRangeStart" => self.open.push((id(), String::new())),
                "commentReference" => {
                    let at = self.open.iter().position(|open| open.0 == id());
                    let on = at.map(|at| self.open.remove(at).1).unwrap_or_default();
                    if let Some((by, text)) = self.comments.get(&id()).cloned() {
                        let on = clip(on.trim());
                        let kind = AsideKind::Comment;
                        out.asides.push(Aside { kind, by, on, text });
                    }
                }
                name @ ("footnoteReference" | "endnoteReference") => {
                    let foot = name == "footnoteReference";
                    let name = if foot {
                        "footnoteReference"
                    } else {
                        "endnoteReference"
                    };
                    if let Some(text) = self.footnotes.get(&(name, id())).cloned() {
                        self.named += 1;
                        let on = self.named.to_string();
                        self.say(&format!("[{on}]"), changed, out);
                        let mut aside = said(AsideKind::Footnote, text);
                        aside.on = on;
                        out.asides.push(aside);
                    }
                }
                "drawing" | "pict" | "object" => self.drawing(it, depth, out)?,
                "pPr" | "rPr" | "sdtPr" | "sdtEndPr" => {}
                "AlternateContent" => {
                    let shown = child(it, "Choice").or_else(|| child(it, "Fallback"));
                    if let Some(shown) = shown {
                        self.inline(shown, changed, depth + 1, out)?;
                    }
                }
                _ => self.inline(it, changed, depth + 1, out)?,
            }
        }
        Ok(())
    }

    fn drawing(
        &mut self,
        node: Node<'_, '_>,
        depth: usize,
        out: &mut Paragraph,
    ) -> Result<(), Unreadable> {
        out.after.extend(self.package.drawn(node, &self.rels)?);
        // The outermost boxes: one inside another is read with the text around it.
        for text in within(node).filter(|it| is(*it, "txbxContent")) {
            let nested = text.ancestors().skip(1).take_while(|it| *it != node);
            if !nested.into_iter().any(|it| is(it, "txbxContent")) {
                self.blocks(text, depth + 1, &mut out.after)?;
            }
        }
        Ok(())
    }

    fn say(&mut self, text: &str, changed: Changed<'_>, out: &mut Paragraph) {
        for (_, words) in &mut self.open {
            words.push_str(text);
        }
        let new = match changed {
            None => Run::Plain(text.to_owned()),
            Some((change, by)) => Run::Changed {
                change,
                by: by.to_owned(),
                text: text.to_owned(),
            },
        };
        // Word splits a sentence at every spelling mark: say it in one piece again.
        match (out.runs.last_mut(), new) {
            (Some(Run::Plain(last)), Run::Plain(_)) => last.push_str(text),
            (
                Some(Run::Changed {
                    change,
                    by,
                    text: last,
                }),
                Run::Changed {
                    change: now,
                    by: who,
                    ..
                },
            ) if *change == now && *by == who => last.push_str(text),
            (_, new) => out.runs.push(new),
        }
    }

    fn table(&mut self, node: Node<'_, '_>, depth: usize) -> Result<Vec<Row>, Unreadable> {
        let mut rows: Vec<Row> = Vec::new();
        for (row, number) in inside(node, "tr", 0).into_iter().zip(1..) {
            let mut cells: Vec<Cell> = Vec::new();
            let mut column = 1;
            for it in inside(row, "tc", 0) {
                // Word itself stops at 63.
                if column > 1_000 {
                    break;
                }
                let properties = child(it, "tcPr");
                let span = properties.and_then(|it| val(it, "gridSpan")?.parse::<u32>().ok());
                let span = span.unwrap_or(1).clamp(1, 1_000);
                let merge = properties.and_then(|it| child(it, "vMerge"));
                if merge.is_some_and(|it| attr(it, "val") != Some("restart")) {
                    // Goes on from the cell above.
                    let above = rows
                        .iter_mut()
                        .rev()
                        .find_map(|row| row.cells.iter_mut().find(|it| it.column == column));
                    if let Some(above) = above {
                        above.down += 1;
                    }
                } else {
                    let mut blocks = Vec::new();
                    self.blocks(it, depth + 1, &mut blocks)?;
                    let (text, asides) = flat(blocks);
                    cells.push(Cell {
                        column,
                        text,
                        asides,
                        across: span - 1,
                        ..Cell::default()
                    });
                }
                column += span;
            }
            rows.push(Row { number, cells });
        }
        Ok(rows)
    }
}

/// Everything in a table cell as words.
fn flat(blocks: Vec<Block>) -> (Vec<Run>, Vec<Aside>) {
    let (mut runs, mut asides) = (Vec::new(), Vec::new());
    for block in blocks {
        if !runs.is_empty() {
            runs.push(Run::Plain("\n".to_owned()));
        }
        match block.body {
            Body::Heading { text, .. } | Body::Text { text } | Body::Item { text, .. } => {
                runs.extend(text);
            }
            Body::Table { rows, .. } => {
                for row in rows {
                    for cell in row.cells {
                        runs.extend(cell.text);
                        runs.push(Run::Plain(" ; ".to_owned()));
                        asides.extend(cell.asides);
                    }
                }
            }
            Body::Code { text, .. } | Body::Markdown { text } => runs.push(Run::Plain(text)),
            Body::File { name, .. } => runs.push(Run::Plain(name)),
            Body::Picture { alt, entry } => {
                let name = if alt.is_empty() { entry } else { alt };
                runs.push(Run::Plain(format!("[Picture: {name}]")));
            }
        }
        asides.extend(block.asides);
    }
    (runs, asides)
}

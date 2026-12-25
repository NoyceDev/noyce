//! What a web page says: headings, paragraphs, lists, tables and code, without what it looks
//! like. Scripts and styles are left out and nothing it names is fetched. Never fails: a page is
//! read as far as it can be, like browsers do.

use noyce_core::document::{Block, Body, Cell, Row, plain};
use std::collections::HashMap;

/// Most blocks of one page.
const MAX_BLOCKS: usize = 50_000;
/// Most columns or rows a cell covers.
const MAX_SPAN: u32 = 200;

/// Elements whose contents nobody reads.
const HIDDEN: [&str; 7] = [
    "script", "style", "head", "template", "noscript", "svg", "iframe",
];

/// Turns `&amp;` and its like into what they stand for.
pub(super) fn unescape(text: &str) -> String {
    const NAMES: [(&str, &str); 24] = [
        ("amp", "&"),
        ("lt", "<"),
        ("gt", ">"),
        ("quot", "\""),
        ("apos", "'"),
        ("nbsp", " "),
        ("ndash", "\u{2013}"),
        ("mdash", "\u{2014}"),
        ("hellip", "\u{2026}"),
        ("lsquo", "\u{2018}"),
        ("rsquo", "\u{2019}"),
        ("ldquo", "\u{201c}"),
        ("rdquo", "\u{201d}"),
        ("bull", "\u{2022}"),
        ("middot", "\u{b7}"),
        ("copy", "\u{a9}"),
        ("reg", "\u{ae}"),
        ("trade", "\u{2122}"),
        ("euro", "\u{20ac}"),
        ("pound", "\u{a3}"),
        ("deg", "\u{b0}"),
        ("times", "\u{d7}"),
        ("shy", ""),
        ("zwnj", ""),
    ];
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.bytes().take(12).position(|it| it == b';');
        let named = end.and_then(|end| {
            let name = &rest[1..end];
            let number = name
                .strip_prefix('#')
                .and_then(|it| match it.strip_prefix(['x', 'X']) {
                    Some(hex) => u32::from_str_radix(hex, 16).ok(),
                    None => it.parse().ok(),
                });
            let known = NAMES
                .iter()
                .find(|it| it.0 == name)
                .map(|it| it.1.to_owned());
            let letter = || number.and_then(char::from_u32).map(String::from);
            Some((known.or_else(letter)?, end + 1))
        });
        let (letter, len) = named.unwrap_or_else(|| ("&".to_owned(), 1));
        out.push_str(&letter);
        rest = &rest[len..];
    }
    out + rest
}

/// A tag: its name in lower case, whether it closes, and its attributes.
struct Tag<'a> {
    name: String,
    closes: bool,
    inside: &'a str,
}

impl Tag<'_> {
    fn attr(&self, name: &str) -> Option<String> {
        let mut rest = self.inside;
        loop {
            rest = rest.trim_start_matches(|it: char| it.is_whitespace() || it == '/');
            let end = rest.find(|it: char| it.is_whitespace() || it == '=' || it == '/');
            let (this, after) = rest.split_at(end.unwrap_or(rest.len()));
            if this.is_empty() && after.is_empty() {
                return None;
            }
            rest = after.trim_start();
            let mut value = "";
            if let Some(after) = rest.strip_prefix('=') {
                let after = after.trim_start();
                let quote = after.chars().next().filter(|it| matches!(it, '"' | '\''));
                let (it, left) = match quote {
                    Some(quote) => after[1..].split_once(quote).unwrap_or((&after[1..], "")),
                    None => after.split_at(after.find(char::is_whitespace).unwrap_or(after.len())),
                };
                (value, rest) = (it, left);
            }
            if this.eq_ignore_ascii_case(name) {
                return Some(unescape(value));
            }
        }
    }
}

/// The next tag and the text before it. Comments and declarations are tags without a name.
fn next<'a>(rest: &mut &'a str) -> Option<(&'a str, Tag<'a>)> {
    let page = *rest;
    let mut from = 0;
    let at = loop {
        let at = from + page[from..].find('<')?;
        // "a < b" is no tag.
        if page[at + 1..]
            .starts_with(|it: char| it.is_ascii_alphabetic() || matches!(it, '/' | '!' | '?'))
        {
            break at;
        }
        from = at + 1;
    };
    let (text, tag) = (&page[..at], &page[at + 1..]);
    if let Some(comment) = tag.strip_prefix("!--") {
        *rest = comment.split_once("-->").map_or("", |it| it.1);
        let (name, inside) = (String::new(), "");
        return Some((
            text,
            Tag {
                name,
                closes: false,
                inside,
            },
        ));
    }
    let mut quote = None;
    // Not to the end of the page for every quote that is never closed.
    let end = tag.char_indices().take(64 * 1024).find(|(_, it)| {
        match (quote, it) {
            (None, '"' | '\'') => quote = Some(*it),
            (Some(open), it) if open == *it => quote = None,
            _ => {}
        }
        *it == '>' && quote.is_none()
    });
    let end = end.map_or_else(|| tag.find('>').unwrap_or(tag.len()), |it| it.0);
    *rest = tag.get(end + 1..).unwrap_or("");
    let tag = &tag[..end];
    let (closes, tag) = tag.strip_prefix('/').map_or((false, tag), |it| (true, it));
    let name = tag
        .find(|it: char| it.is_whitespace() || it == '/')
        .unwrap_or(tag.len());
    let (name, inside) = tag.split_at(name);
    // Word and Outlook write o:p for a paragraph of their own.
    let name = name.to_ascii_lowercase();
    Some((
        text,
        Tag {
            name,
            closes,
            inside,
        },
    ))
}

/// Text as a browser runs it together: any space is one space.
fn flow(out: &mut String, text: &str) {
    for it in text.chars() {
        let space = it.is_ascii_whitespace();
        if !space {
            out.push(it);
        } else if !out.is_empty() && !out.ends_with(char::is_whitespace) {
            out.push(' ');
        }
    }
}

/// A table that is being read.
#[derive(Default)]
struct Table {
    title: String,
    rows: Vec<Row>,
    /// Places in later rows a cell above lies over.
    covered: HashMap<(usize, u32), ()>,
}

impl Table {
    fn cell(&mut self, tag: &Tag<'_>) {
        let span = |name| {
            let said = tag.attr(name).and_then(|it| it.trim().parse::<u32>().ok());
            said.unwrap_or(1).clamp(1, MAX_SPAN) - 1
        };
        if self.rows.is_empty() {
            self.row();
        }
        let at = self.rows.len() - 1;
        let row = &mut self.rows[at];
        let mut column = row
            .cells
            .last()
            .map_or(1, |it: &Cell| it.column + it.across + 1);
        while self.covered.contains_key(&(at, column)) {
            column += 1;
        }
        let (across, down) = (span("colspan"), span("rowspan"));
        for under in 1..=down as usize {
            for over in column..=column + across {
                self.covered.insert((at + under, over), ());
            }
        }
        row.cells.push(Cell {
            column,
            across,
            down,
            ..Cell::default()
        });
    }

    fn row(&mut self) {
        let number = u32::try_from(self.rows.len() + 1).unwrap_or(u32::MAX);
        self.rows.push(Row {
            number,
            cells: Vec::new(),
        });
    }
}

/// A page that is being read.
#[derive(Default)]
struct Page {
    blocks: Vec<Block>,
    /// The words since the last block.
    text: String,
    heading: u8,
    /// The lists it is in: whether each is numbered.
    lists: Vec<bool>,
    item: bool,
    code: bool,
    /// The tables it is in. Only the outermost becomes one; words of the others stay in its cells.
    tables: Vec<Table>,
    caption: bool,
    link: Option<(String, usize)>,
}

impl Page {
    /// Ends the paragraph, heading or item.
    fn end(&mut self) {
        if let Some(table) = self.tables.first_mut() {
            // Inside a cell: its paragraphs become lines.
            let words = self.text.trim();
            if self.caption {
                table.title = words.to_owned();
            } else if let Some(cell) = table.rows.last_mut().and_then(|it| it.cells.last_mut())
                && !words.is_empty()
            {
                let old = noyce_core::document::words(&cell.text);
                let old = if old.is_empty() { old } else { old + "\n" };
                cell.text = plain(&(old + words));
            }
            self.text.clear();
            return;
        }
        let text = std::mem::take(&mut self.text);
        let words = plain(text.trim());
        if self.code {
            if !text.trim().is_empty() {
                let (title, language) = Default::default();
                let text = noyce_core::document::clip(text.trim_matches('\n'));
                self.blocks.push(
                    Body::Code {
                        title,
                        language,
                        text,
                    }
                    .into(),
                );
            }
        } else if !words.is_empty() {
            let level = u8::try_from(self.lists.len().saturating_sub(1).min(8)).unwrap_or(8);
            let body = if self.heading > 0 {
                Body::Heading {
                    level: self.heading,
                    text: words,
                }
            } else if self.item {
                let ordered = self.lists.last() == Some(&true);
                Body::Item {
                    level,
                    ordered,
                    text: words,
                }
            } else {
                Body::Text { text: words }
            };
            self.blocks.push(body.into());
        }
        self.item = false;
    }

    fn tag(&mut self, tag: &Tag<'_>) {
        let name = &*tag.name;
        match name {
            "br" if self.code || !self.text.is_empty() => self.text.push('\n'),
            "a" if !tag.closes => {
                let to = tag
                    .attr("href")
                    .filter(|it| it.starts_with("http") || it.starts_with("mailto:"));
                self.link = to.map(|it| (it, self.text.len()));
            }
            "a" => {
                if let Some((to, from)) = self.link.take()
                    && let Some(words) = self.text.get(from..)
                    && !words.trim().is_empty()
                    && !to.ends_with(words.trim())
                {
                    let to = format!(" ({to})");
                    self.text.push_str(&to);
                }
            }
            "img" => {
                let alt = tag.attr("alt").unwrap_or_default();
                if self.tables.is_empty() {
                    self.end();
                    let (alt, entry) = (alt.trim().to_owned(), tag.attr("src").unwrap_or_default());
                    self.blocks.push(Body::Picture { alt, entry }.into());
                } else if !alt.trim().is_empty() {
                    flow(&mut self.text, &format!("[Picture: {}]", alt.trim()));
                }
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.end();
                self.heading = if tag.closes {
                    0
                } else {
                    name.as_bytes()[1] - b'0'
                };
            }
            "ul" | "ol" | "menu" => {
                self.end();
                if tag.closes {
                    self.lists.pop();
                } else if self.lists.len() < 64 {
                    self.lists.push(name == "ol");
                }
            }
            "li" => {
                self.end();
                self.item = !tag.closes;
            }
            "pre" => {
                self.end();
                self.code = !tag.closes;
            }
            "table" => {
                if !tag.closes {
                    // Words before an inner table are its cell's.
                    self.end();
                    self.tables.push(Table::default());
                    return;
                }
                self.end();
                let Some(table) = self.tables.pop() else {
                    return;
                };
                if self.tables.is_empty() {
                    let Table {
                        title, mut rows, ..
                    } = table;
                    rows.retain(|it| !it.cells.is_empty());
                    // One cell is how old pages and mails lay things out, not a table.
                    let alone = rows.len() == 1 && rows[0].cells.len() == 1;
                    let body = if alone {
                        let text = rows.remove(0).cells.remove(0).text;
                        (!text.is_empty()).then_some(Body::Text { text })
                    } else {
                        (!rows.is_empty()).then_some(Body::Table { title, rows })
                    };
                    self.blocks.extend(body.map(Block::from));
                }
            }
            "caption" => {
                self.end();
                self.caption = !tag.closes;
            }
            "tr" | "td" | "th" => {
                self.end();
                if let ([table], false) = (&mut self.tables[..], tag.closes) {
                    match name {
                        "tr" => table.row(),
                        _ => table.cell(tag),
                    }
                }
            }
            "p" | "div" | "section" | "article" | "header" | "footer" | "main" | "aside"
            | "nav" | "blockquote" | "address" | "figure" | "figcaption" | "dl" | "dt" | "dd"
            | "hr" | "form" | "fieldset" | "body" | "tbody" | "thead" | "tfoot" | "title" => {
                let item = self.item && !self.text.trim().is_empty() || !self.item;
                if item {
                    self.end();
                }
            }
            _ => {}
        }
    }
}

/// The blocks of a page or a piece of one, whose pictures are not at hand.
pub(super) fn blocks(html: &str) -> Vec<Block> {
    with_pictures(html, |_| None)
}

/// The blocks of a page. `find` tells what a picture it names is called in the file the page is
/// from; of the others only their description is kept.
pub(super) fn with_pictures(html: &str, find: impl Fn(&str) -> Option<String>) -> Vec<Block> {
    let found = every_block(html).into_iter().filter_map(|mut it| {
        if let Body::Picture { alt, entry } = &mut it.body {
            match find(entry) {
                Some(name) => *entry = name,
                None if alt.is_empty() => return None,
                None => {
                    let text = plain(&format!("[Picture: {alt}]"));
                    it.body = Body::Text { text };
                }
            }
        }
        Some(it)
    });
    found.collect()
}

fn every_block(html: &str) -> Vec<Block> {
    let mut page = Page::default();
    let mut rest = html;
    let mut hidden: Option<String> = None;
    loop {
        let found = next(&mut rest);
        let text = found.as_ref().map_or(rest, |it| it.0);
        if hidden.is_none() {
            let text = unescape(text);
            if page.code {
                page.text.push_str(&text);
            } else {
                flow(&mut page.text, &text);
            }
        }
        let Some((_, tag)) = found else { break };
        match &hidden {
            Some(name) if tag.closes && tag.name == *name => hidden = None,
            // A head nobody closed ends where the body starts.
            Some(name) if name == "head" && tag.name == "body" => hidden = None,
            Some(_) => {}
            None if !tag.closes && HIDDEN.contains(&&*tag.name) => {
                hidden = (!tag.inside.trim_end().ends_with('/')).then(|| tag.name.clone());
            }
            None => page.tag(&tag),
        }
        if page.blocks.len() > MAX_BLOCKS {
            let text = plain("The rest of this page is left out: it is too long.");
            page.blocks.push(Body::Text { text }.into());
            return page.blocks;
        }
    }
    page.end();
    // A table nobody closed.
    while !page.tables.is_empty() {
        page.tag(&Tag {
            name: "table".to_owned(),
            closes: true,
            inside: "",
        });
    }
    page.blocks
}

#[cfg(test)]
mod tests {
    use super::*;
    use noyce_core::document::{Document, Part};

    fn text(html: &str) -> String {
        let part = Part {
            blocks: blocks(html),
            ..Part::default()
        };
        let all = Document {
            parts: vec![part],
            ..Document::default()
        };
        let text = all.text("a");
        text.split_once("in this file.\n")
            .unwrap()
            .1
            .trim()
            .to_owned()
    }

    #[test]
    fn a_page_is_read_as_it_is_seen() {
        assert_eq!(
            text("a &lt; b &#8364; &#x41; &nope; x < y"),
            "a < b \u{20ac} A &nope; x < y"
        );
        assert_eq!(text("<p>one<br>two<p>three</p>"), "one\ntwo\n\nthree");
        assert_eq!(
            text("<head><title>no</title><body>yes<script>if (a < b) '</p>'</script>"),
            "yes"
        );
        assert_eq!(text("<li><p>first</p></li><li>second"), "- first\n- second");
        assert_eq!(
            text("<a href=\"https://a.example/?q=1&amp;b\">here</a>"),
            "here (https://a.example/?q=1&b)"
        );
        assert_eq!(text("<table><tr><td>all in one</table>"), "all in one");
        assert_eq!(
            text("<table><tr><td rowspan=2>a<td>b<tr><td>c</table>"),
            "| a [merged, 1 wide and 2 high] | b |\n| --- | --- |\n|  | c |"
        );
    }

    #[test]
    fn no_page_does_harm() {
        let all = "<table><tr><td colspan=999999999 rowspan=x>a</td><li><pre> b</pre><a href=>c</a><!-- d --><img alt='e";
        for end in 0..=all.len() {
            let _ = blocks(&all[..end]);
        }
        assert!(blocks(&"<div><table><tr><td><ul><li>x".repeat(20_000)).len() <= MAX_BLOCKS + 1);
        let _ = blocks(&"<".repeat(100_000));
        let _ = blocks(&"<a '".repeat(10_000));
    }
}

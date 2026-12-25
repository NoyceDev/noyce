//! PDF: the text layer page by page, with bookmarks, comments and what is filled in in forms.

use super::{Unreadable, scan};
use lopdf::content::Content;
use lopdf::{Dictionary, Encoding, Object};
use noyce_core::document::{Aside, AsideKind, Body, Document, Fact, Part, PartKind, clip, plain};
use std::collections::HashMap;

/// Most bookmarks.
const MAX_BOOKMARKS: usize = 500;
/// Most bytes unpacked of one page, font or form.
const MAX_STREAM: usize = 32 * 1024 * 1024;
/// How deep forms are drawn inside forms.
const MAX_FORMS: usize = 5;

pub(super) fn read(bytes: &[u8]) -> Result<Document, Unreadable> {
    let file = lopdf::Document::load_mem(bytes).map_err(|error| match error {
        lopdf::Error::InvalidPassword => Unreadable::Locked,
        lopdf::Error::Decompress(_) => Unreadable::TooLarge,
        _ => Unreadable::Damaged,
    })?;
    if file.is_encrypted() && !file.was_encrypted() {
        return Err(Unreadable::Locked);
    }
    let pages = file.get_pages();
    if pages.is_empty() {
        return Err(Unreadable::Damaged);
    }
    let mut parts = Vec::new();
    let mut empty = Vec::new();
    let mut fonts = HashMap::new();
    let mut lost = false;
    for (number, id) in &pages {
        let mut pen = Pen {
            file: &file,
            fonts: &mut fonts,
            text: String::new(),
            end: None,
            lost: false,
        };
        let (own, shared) = file.get_page_resources(*id).unwrap_or_default();
        let shared = shared.iter().filter_map(|it| file.get_dictionary(*it).ok());
        let resources: Vec<_> = own.into_iter().chain(shared).collect();
        match file.get_page_content_with_limit(*id, MAX_STREAM) {
            Ok(content) => pen.write(&content, &resources, IDENTITY, 0),
            Err(_) => pen.lost = true,
        }
        lost |= pen.lost;
        let words = tidy(&pen.text);
        if words.is_empty() {
            empty.push((parts.len(), *id, number.to_string()));
        }
        let text = plain(&words);
        let page = file.get_page_annotations(*id).unwrap_or_default();
        parts.push(Part {
            kind: PartKind::Page,
            name: format!("Page {number}"),
            blocks: if text.is_empty() {
                Vec::new()
            } else {
                vec![Body::Text { text }.into()]
            },
            asides: page.iter().filter_map(|it| aside(&file, it)).collect(),
            ..Part::default()
        });
    }
    let asked: Vec<_> = empty.iter().take(scan::PAGES).map(|it| it.1).collect();
    let read = scan::pages(&file, &asked);
    let scanned: Vec<_> = read.pages.iter().map(|it| empty[it.0].0).collect();
    for ((_, words), at) in read.pages.iter().zip(&scanned) {
        let text = plain(words);
        parts[*at].blocks.push(Body::Text { text }.into());
    }
    let (from, empty): (Vec<_>, Vec<_>) = empty.into_iter().partition(|it| scanned.contains(&it.0));
    let list = |pages: &[(usize, lopdf::ObjectId, String)]| {
        let more = if pages.len() > 20 { " and more" } else { "" };
        let pages: Vec<_> = pages.iter().take(20).map(|it| &*it.2).collect();
        format!("{}{more}", pages.join(", "))
    };
    let mut notes = Vec::new();
    if !from.is_empty() {
        notes.push(format!("{}: pages {}.", scan::NOTE, list(&from)));
    }
    let tail = &bytes[bytes.len().saturating_sub(2048)..];
    if !tail.windows(5).any(|it| it == b"%%EOF") {
        notes.push("The end of this file is missing, so pages may be missing too. Get the file again if you can.".to_owned());
    }
    if lost {
        notes.push("Some words in this PDF could not be read: their font does not say which letters they are.".to_owned());
    }
    if read.no_tool {
        notes.push(format!(
            "{} {}",
            if from.is_empty() && empty.len() == parts.len() {
                "This PDF has no text in it: its pages are pictures, such as a scan."
            } else {
                "Some pages are pictures, such as a scan."
            },
            Unreadable::NoReader
        ));
    } else if !empty.is_empty() {
        let mut why = "they are empty or their pictures have no words that Noyce finds".to_owned();
        if read.foreign {
            why = "some are pictures packed as JPEG 2000 or JBIG2, which Noyce does not open. Print the file to a new PDF and use that".to_owned();
        } else if read.late || asked.len() < from.len() + empty.len() {
            why = format!(
                "Noyce reads up to {} scanned pages, as far as it gets in {} seconds. Split the file to read the others",
                scan::PAGES,
                scan::PATIENCE.as_secs()
            );
        }
        notes.push(format!(
            "No text on these pages: {}. The reason: {why}.",
            list(&empty)
        ));
    }
    let toc = file.get_toc().map(|it| it.toc).unwrap_or_default();
    if toc.len() > MAX_BOOKMARKS {
        notes.push(format!(
            "Only the first {MAX_BOOKMARKS} bookmarks are listed."
        ));
    }
    let facts = toc.into_iter().take(MAX_BOOKMARKS).map(|it| Fact {
        group: "Bookmarks".to_owned(),
        name: clip(&it.title),
        value: format!("page {}", it.page),
    });
    Ok(Document {
        notes,
        facts: facts.collect(),
        parts,
    })
}

/// A place and direction on the page: `[a b c d e f]` as PDF writes it.
type Matrix = [f64; 6];
const IDENTITY: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// `a`, then `b`.
fn then(a: Matrix, b: Matrix) -> Matrix {
    [
        a[0] * b[0] + a[1] * b[2],
        a[0] * b[1] + a[1] * b[3],
        a[2] * b[0] + a[3] * b[2],
        a[2] * b[1] + a[3] * b[3],
        a[4] * b[0] + a[5] * b[2] + b[4],
        a[4] * b[1] + a[5] * b[3] + b[5],
    ]
}

fn moved(x: f64, y: f64, by: Matrix) -> Matrix {
    then([1.0, 0.0, 0.0, 1.0, x, y], by)
}

struct Font<'f> {
    encoding: Option<Encoding<'f>>,
    /// Letters are two bytes.
    wide: bool,
    /// In thousandths of the font size.
    widths: HashMap<u32, f64>,
    other: f64,
}

fn numbers(it: &Object) -> Vec<f64> {
    let all = it.as_array().map(Vec::as_slice).unwrap_or_default();
    all.iter()
        .map(|it| it.as_float_f64().unwrap_or(0.0))
        .collect()
}

impl<'f> Font<'f> {
    fn new(file: &'f lopdf::Document, it: &'f Dictionary) -> Self {
        let get = |it: &'f Dictionary, key: &[u8]| it.get_deref(key, file).ok();
        let mut widths = HashMap::new();
        let mut other = 500.0;
        let inner = get(it, b"DescendantFonts").and_then(|it| it.as_array().ok()?.first());
        let inner = inner.and_then(|it| file.dereference(it).ok()?.1.as_dict().ok());
        if let Some(inner) = inner {
            let default = get(inner, b"DW").and_then(|it| it.as_float_f64().ok());
            other = default.unwrap_or(1_000.0);
            // `first [widths]` or `first last width`, one after the other.
            let all = get(inner, b"W").and_then(|it| it.as_array().ok());
            let mut all = all
                .into_iter()
                .flatten()
                .filter_map(|it| Some(file.dereference(it).ok()?.1));
            while let (Some(first), Some(next)) = (all.next(), all.next()) {
                let first = first.as_float_f64().unwrap_or(0.0) as u32;
                if next.as_array().is_ok() {
                    widths.extend((first..).zip(numbers(next)));
                } else if let (Ok(last), Some(width)) = (next.as_float_f64(), all.next()) {
                    let width = width.as_float_f64().unwrap_or(other);
                    let last = (last as u32).min(0xffff);
                    widths.extend((first..=last).map(|it| (it, width)));
                }
            }
        } else if let Some(all) = get(it, b"Widths") {
            let first = get(it, b"FirstChar").and_then(|it| it.as_float_f64().ok());
            widths.extend((first.unwrap_or(0.0) as u32..).zip(numbers(all)));
        }
        Self {
            encoding: it.get_font_encoding_with_limit(file, MAX_STREAM).ok(),
            wide: inner.is_some(),
            widths,
            other,
        }
    }
}

/// Follows how a page is drawn and writes down its words. A PDF only says where each piece of
/// text goes: lines and the spaces between words are worked out from the places.
struct Pen<'p, 'f> {
    file: &'f lopdf::Document,
    fonts: &'p mut HashMap<*const Dictionary, Font<'f>>,
    text: String,
    /// Where the last letter ended.
    end: Option<(f64, f64)>,
    lost: bool,
}

/// What `q` keeps and `Q` brings back.
#[derive(Clone, Copy)]
struct Look<'f> {
    page: Matrix,
    font: Option<&'f Dictionary>,
    size: f64,
    letter: f64,
    word: f64,
    stretch: f64,
    leading: f64,
}

impl<'f> Pen<'_, 'f> {
    fn write(&mut self, content: &[u8], resources: &[&'f Dictionary], page: Matrix, depth: usize) {
        let Ok(content) = Content::decode(content) else {
            self.lost = true;
            return;
        };
        let file = self.file;
        let named = |kind: &[u8], name: &Object| {
            let name = name.as_name().ok()?;
            resources.iter().find_map(|it| {
                let all = it.get_deref(kind, file).ok()?.as_dict().ok()?;
                all.get_deref(name, file).ok()
            })
        };
        let mut look = Look {
            page,
            font: None,
            size: 1.0,
            letter: 0.0,
            word: 0.0,
            stretch: 1.0,
            leading: 0.0,
        };
        let mut kept = Vec::new();
        let (mut line, mut at) = (IDENTITY, IDENTITY);
        for it in &content.operations {
            let number = |at: usize| {
                let it = it.operands.get(at).and_then(|it| it.as_float_f64().ok());
                it.unwrap_or(0.0)
            };
            let matrix = || std::array::from_fn(number);
            let first = it.operands.first();
            match &*it.operator {
                "q" if kept.len() < 1_000 => kept.push(look),
                "Q" => look = kept.pop().unwrap_or(look),
                "cm" => look.page = then(matrix(), look.page),
                "BT" => (line, at) = (IDENTITY, IDENTITY),
                "Tf" => {
                    let font = first.and_then(|it| named(b"Font", it)?.as_dict().ok());
                    (look.font, look.size) = (font, number(1));
                }
                "Tc" => look.letter = number(0),
                "Tw" => look.word = number(0),
                "Tz" => look.stretch = number(0) / 100.0,
                "TL" => look.leading = number(0),
                "Tm" => (line, at) = (matrix(), matrix()),
                "Td" | "TD" => {
                    if it.operator == "TD" {
                        look.leading = -number(1);
                    }
                    line = moved(number(0), number(1), line);
                    at = line;
                }
                "T*" | "'" | "\"" => {
                    line = moved(0.0, -look.leading, line);
                    at = line;
                    if it.operator == "\"" {
                        (look.word, look.letter) = (number(0), number(1));
                    }
                    if let Some(Object::String(text, _)) = it.operands.last() {
                        self.show(text, &look, &mut at);
                    }
                }
                "Tj" | "TJ" => {
                    let pieces = match first {
                        Some(Object::Array(all)) => all,
                        _ => &it.operands,
                    };
                    for piece in pieces {
                        if let Object::String(text, _) = piece {
                            self.show(text, &look, &mut at);
                        } else if let Ok(back) = piece.as_float_f64() {
                            at = moved(-back / 1_000.0 * look.size * look.stretch, 0.0, at);
                        }
                    }
                }
                "Do" if depth < MAX_FORMS => {
                    let form = first.and_then(|it| named(b"XObject", it)?.as_stream().ok());
                    let form = form.filter(|it| {
                        let kind = it.dict.get(b"Subtype").and_then(Object::as_name);
                        kind.is_ok_and(|it| it == b"Form")
                    });
                    let Some(form) = form else { continue };
                    let Ok(content) = form.decompressed_content_with_limit(MAX_STREAM) else {
                        self.lost = true;
                        continue;
                    };
                    let place = form.dict.get_deref(b"Matrix", file).map(numbers);
                    let place = place.ok().and_then(|it| Matrix::try_from(it).ok());
                    let own = form.dict.get_deref(b"Resources", file);
                    let own = own.ok().and_then(|it| it.as_dict().ok()).map(|it| vec![it]);
                    let page = then(place.unwrap_or(IDENTITY), look.page);
                    self.write(
                        &content,
                        own.as_deref().unwrap_or(resources),
                        page,
                        depth + 1,
                    );
                }
                _ => {}
            }
        }
    }

    fn show(&mut self, bytes: &[u8], look: &Look<'f>, at: &mut Matrix) {
        let Some(font) = look.font else {
            self.lost = true;
            return;
        };
        let file = self.file;
        let font = self
            .fonts
            .entry(font)
            .or_insert_with(|| Font::new(file, font));
        let text = font.encoding.as_ref();
        let text = text.and_then(|it| lopdf::Document::decode_text(it, bytes).ok());
        self.lost |= text.is_none();
        let text = text.unwrap_or_default();
        let place = then(*at, look.page);
        let scale = place[0].hypot(place[1]);
        let size = (look.size * scale).abs();
        if let Some((x, y)) = self.end
            && size > 0.0
        {
            // Along the line and away from it, whichever way the text runs.
            let (x, y) = (place[4] - x, place[5] - y);
            let along = (x * place[0] + y * place[1]) / scale / size;
            let away = ((y * place[0] - x * place[1]) / scale / size).abs();
            let space = if away > 2.0 {
                "\n\n"
            } else if away > 0.4 {
                "\n"
            } else if !(-1.0..1.5).contains(&along) {
                "\t"
            } else if along > 0.15 {
                " "
            } else {
                ""
            };
            if !self.text.ends_with(char::is_whitespace) || space.starts_with('\n') {
                self.text.push_str(space);
            }
        }
        self.text.push_str(&text);
        let step = if font.wide { 2 } else { 1 };
        for code in bytes.chunks(step) {
            let code = code.iter().fold(0, |sum, it| (sum << 8) | u32::from(*it));
            let width = font.widths.get(&code).unwrap_or(&font.other) / 1_000.0;
            let word = if step == 1 && code == 32 {
                look.word
            } else {
                0.0
            };
            let by = (width * look.size + look.letter + word) * look.stretch;
            *at = moved(by, 0.0, *at);
        }
        let place = then(*at, look.page);
        self.end = Some((place[4], place[5]));
    }
}

/// Letters that are drawn as one, which nobody searches for.
const JOINED: [(char, &str); 5] = [
    ('\u{fb00}', "ff"),
    ('\u{fb01}', "fi"),
    ('\u{fb02}', "fl"),
    ('\u{fb03}', "ffi"),
    ('\u{fb04}', "ffl"),
];

/// Without joined letters and spaces at the ends of lines, and with at most one empty line in a row.
fn tidy(text: &str) -> String {
    let mut text = text.replace(char::from(0), "");
    for (joined, letters) in JOINED {
        text = text.replace(joined, letters);
    }
    let mut out = String::new();
    for line in text.lines().map(str::trim_end) {
        if !(line.is_empty() && (out.is_empty() || out.ends_with("\n\n"))) {
            out.push_str(line);
            out.push('\n');
        }
    }
    out.trim_end().to_owned()
}

/// A comment, or a form field with what is in it.
fn aside(file: &lopdf::Document, it: &Dictionary) -> Option<Aside> {
    let words = |it: &Dictionary, key: &[u8]| said(it.get_deref(key, file).ok()?);
    let kind = it.get_deref(b"Subtype", file).ok()?.as_name().ok()?;
    if kind == b"Widget" {
        // The name and value can be on the field that this one is a part of.
        let (mut name, mut value) = (Vec::new(), None);
        let mut field = Some(it);
        for _ in 0..10 {
            let Some(it) = field else { break };
            name.extend(words(it, b"T"));
            value = value.or_else(|| words(it, b"V"));
            field = it
                .get_deref(b"Parent", file)
                .ok()
                .and_then(|it| it.as_dict().ok());
        }
        name.reverse();
        return Some(Aside {
            kind: AsideKind::Field,
            by: String::new(),
            on: name.join("."),
            text: clip(&value.unwrap_or_else(|| "empty".to_owned())),
        });
    }
    // A pop-up repeats the comment it belongs to, and a link says nothing.
    if matches!(kind, b"Popup" | b"Link") {
        return None;
    }
    let text = words(it, b"Contents").filter(|it| !it.trim().is_empty())?;
    Some(Aside {
        kind: AsideKind::Comment,
        by: words(it, b"T").unwrap_or_default(),
        on: String::new(),
        text: clip(text.trim()),
    })
}

fn said(it: &Object) -> Option<String> {
    match it {
        Object::String(..) => lopdf::decode_text_string(it).ok(),
        Object::Name(name) => Some(String::from_utf8_lossy(name).into_owned()),
        Object::Array(all) => {
            let all: Vec<_> = all.iter().filter_map(said).collect();
            Some(all.join(", "))
        }
        _ => None,
    }
    .filter(|it| !it.is_empty())
}

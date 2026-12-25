//! The words of Word and PowerPoint files from 97 to 2003. They are read out of the places where
//! those programs keep them; pictures, looks and the lines of tables are not.

use super::Unreadable;
use super::cfb_file::Storage;
use noyce_core::document::{Aside, AsideKind, Block, Body, Document, Part, PartKind, plain};
use std::collections::HashMap;

const WORD_NOTE: &str = "This is a file of Word 97 to 2003. Noyce reads its words; pictures are left out and a row of a table is one line. Save it as docx to see all of it.";
const SLIDES_NOTE: &str = "This is a file of PowerPoint 97 to 2003. Noyce reads its words and notes; pictures and charts are left out. Save it as pptx to see all of it.";

fn short(bytes: &[u8], at: usize) -> Option<u16> {
    let it = bytes.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes(it.try_into().ok()?))
}

fn long(bytes: &[u8], at: usize) -> Option<usize> {
    let it = bytes.get(at..at.checked_add(4)?)?;
    usize::try_from(u32::from_le_bytes(it.try_into().ok()?)).ok()
}

fn wide(bytes: &[u8]) -> String {
    encoding_rs::UTF_16LE
        .decode_without_bom_handling(bytes)
        .0
        .into_owned()
}

fn narrow(bytes: &[u8]) -> String {
    encoding_rs::WINDOWS_1252
        .decode_without_bom_handling(bytes)
        .0
        .into_owned()
}

/// The whole text of a Word file: the pieces it is kept in, put together.
fn pieces(main: &[u8], table: &[u8]) -> Option<Vec<char>> {
    let (from, len) = (long(main, 0x01a2)?, long(main, 0x01a6)?);
    let mut list = table.get(from..from.checked_add(len)?)?;
    // Settings that pieces share come first.
    while *list.first()? == 1 {
        list = list.get(3 + usize::from(short(list, 1)?)..)?;
    }
    let size = long(list, 1)?;
    let list = list.get(5..5_usize.checked_add(size)?)?;
    let count = size.checked_sub(4)? / 12;
    let mut out = Vec::new();
    for at in 0..count {
        let chars = long(list, at * 4 + 4)?.checked_sub(long(list, at * 4)?)?;
        let place = long(list, (count + 1) * 4 + at * 8 + 2)?;
        // One byte for a character, or two.
        let text = if place & 0x4000_0000 != 0 {
            let from = (place & 0x3fff_ffff) / 2;
            narrow(main.get(from..from.checked_add(chars)?)?)
        } else {
            wide(main.get(place..place.checked_add(chars.checked_mul(2)?)?)?)
        };
        out.extend(text.chars());
    }
    Some(out)
}

/// The paragraphs of a piece of Word's text, without what stands for something else in it.
fn paragraphs(text: &[char]) -> Vec<String> {
    let mut out = vec![String::new()];
    // How deep in the part of a field that says how it is worked out.
    let mut fields = Vec::new();
    let mut text = text.iter().peekable();
    while let Some(it) = text.next() {
        match it {
            '\u{13}' => fields.push(true),
            '\u{14}' => fields
                .iter_mut()
                .last()
                .into_iter()
                .for_each(|it| *it = false),
            '\u{15}' => drop(fields.pop()),
            _ if fields.contains(&true) => {}
            // The end of a cell, and right after one the end of the row.
            '\u{7}' if text.peek() == Some(&&'\u{7}') => {
                text.next();
                out.push(String::new());
            }
            '\u{7}' => out
                .iter_mut()
                .last()
                .into_iter()
                .for_each(|it| it.push('\t')),
            '\r' | '\u{c}' => out.push(String::new()),
            '\u{b}' => out
                .iter_mut()
                .last()
                .into_iter()
                .for_each(|it| it.push('\n')),
            '\u{1e}' => out
                .iter_mut()
                .last()
                .into_iter()
                .for_each(|it| it.push('-')),
            it if (*it as u32) < 0x20 && *it != '\t' => {}
            it => out
                .iter_mut()
                .last()
                .into_iter()
                .for_each(|last| last.push(*it)),
        }
    }
    out.retain(|it| !it.trim().is_empty());
    out.into_iter().map(|it| it.trim_end().to_owned()).collect()
}

fn text_block(text: &str) -> Block {
    Body::Text { text: plain(text) }.into()
}

fn word(file: &Storage<'_>) -> Result<Document, Unreadable> {
    let main = file.read("WordDocument").ok_or(Unreadable::Damaged)?;
    let flags = short(&main, 0x0a).ok_or(Unreadable::Damaged)?;
    if flags & 0x0100 != 0 {
        return Err(Unreadable::Locked);
    }
    if short(&main, 2).is_none_or(|it| it < 0xc1) {
        return Err(Unreadable::Old);
    }
    let table = if flags & 0x0200 == 0 {
        "0Table"
    } else {
        "1Table"
    };
    let table = file.read(table).ok_or(Unreadable::Damaged)?;
    let text = pieces(&main, &table).ok_or(Unreadable::Damaged)?;
    let mut text = &text[..];
    let mut part = Part::default();
    // The text, then each of what belongs to it, one after the other.
    for (at, what) in [
        (0x4c, None),
        (0x50, Some(AsideKind::Footnote)),
        (0x54, None),
        (0x58, None),
        (0x5c, Some(AsideKind::Comment)),
        (0x60, Some(AsideKind::Footnote)),
        (0x64, None),
    ] {
        let len = long(&main, at).unwrap_or(0).min(text.len());
        let (here, rest) = text.split_at(len);
        text = rest;
        let said = paragraphs(here);
        match what {
            Some(kind) => part.asides.extend(said.into_iter().map(|text| Aside {
                kind,
                by: String::new(),
                on: String::new(),
                text,
            })),
            // Headers repeat on every page; they are left out. Text boxes come after the text.
            None if at == 0x4c || at == 0x64 => {
                part.blocks.extend(said.iter().map(|it| text_block(it)))
            }
            None => {}
        }
    }
    Ok(Document {
        notes: vec![WORD_NOTE.to_owned()],
        parts: vec![part],
        ..Document::default()
    })
}

/// A record of a PowerPoint file: its kind, its place in its list and what is in it.
struct Record<'a> {
    kind: u16,
    instance: u16,
    holds: bool,
    data: &'a [u8],
}

fn records(mut bytes: &[u8]) -> impl Iterator<Item = Record<'_>> {
    std::iter::from_fn(move || {
        let (first, kind, len) = (short(bytes, 0)?, short(bytes, 2)?, long(bytes, 4)?);
        let end = len.checked_add(8)?.min(bytes.len());
        let data = &bytes[8..end];
        bytes = &bytes[end..];
        Some(Record {
            kind,
            instance: first >> 4,
            holds: first & 0xf == 0xf,
            data,
        })
    })
}

/// The texts anywhere in a record, each with whether it is a title.
fn texts(bytes: &[u8], title: &mut bool, out: &mut Vec<(bool, String)>, depth: usize) {
    for it in records(bytes) {
        let text = match it.kind {
            3999 => {
                *title = matches!(long(it.data, 0), Some(0 | 6));
                continue;
            }
            4000 => wide(it.data),
            4008 => narrow(it.data),
            _ if it.holds && depth < 32 => {
                texts(it.data, title, out, depth + 1);
                continue;
            }
            _ => continue,
        };
        let text = text.replace('\u{b}', "\n");
        let lines = text
            .split('\r')
            .map(str::trim)
            .filter(|it| !it.is_empty() && *it != "*");
        out.extend(lines.map(|it| (*title, it.to_owned())));
    }
}

/// Where the newest edition of each part of the file is.
fn places(file: &Storage<'_>, all: &[u8]) -> Option<HashMap<usize, usize>> {
    let user = file.read("Current User")?;
    // In place of the usual mark when there is a password.
    if long(&user, 12)? == 0xf3d1_c4df {
        return None;
    }
    let mut edit = long(&user, 16)?;
    let mut out = HashMap::new();
    for _ in 0..10_000 {
        let it = records(all.get(edit..)?)
            .next()
            .filter(|it| it.kind == 4085)?;
        let list = records(all.get(long(it.data, 12)?..)?)
            .next()
            .filter(|it| it.kind == 6002)?;
        let mut at = 0;
        while let Some(head) = long(list.data, at) {
            at += 4;
            for id in 0..head >> 20 {
                let Some(place) = long(list.data, at) else {
                    break;
                };
                at += 4;
                out.entry((head & 0xf_ffff) + id).or_insert(place);
            }
        }
        let before = long(it.data, 8)?;
        // Every edit is further back than the one after it.
        if before == 0 || before >= edit {
            break;
        }
        edit = before;
    }
    Some(out)
}

fn slides(file: &Storage<'_>) -> Result<Document, Unreadable> {
    let all = file
        .read("PowerPoint Document")
        .ok_or(Unreadable::Damaged)?;
    let places = places(file, &all).ok_or(Unreadable::Locked)?;
    let place = |id: usize| records(all.get(*places.get(&id)?..)?).next();
    let main = records(&all).filter(|it| it.kind == 1000).last();
    // The document itself is one of the parts; the first in the file may be an old one.
    let main = places
        .keys()
        .filter_map(|it| place(*it))
        .find(|it| it.kind == 1000)
        .or(main);
    let main = main.ok_or(Unreadable::Damaged)?;
    // The slide a page of notes belongs to, and its words.
    let mut notes: HashMap<usize, Vec<String>> = HashMap::new();
    let mut parts = Vec::new();
    let mut lists: Vec<_> = records(main.data).filter(|it| it.kind == 4080).collect();
    lists.sort_by_key(|it| it.instance != 2);
    for list in lists.iter().filter(|it| matches!(it.instance, 0 | 2)) {
        let mut title = false;
        let mut current: Option<(usize, Part)> = None;
        let mut own = Vec::new();
        for it in records(list.data) {
            if it.kind != 1011 {
                let mut said = Vec::new();
                if matches!(it.kind, 3999 | 4000 | 4008) {
                    // One record of a list, read as a list of one.
                    let mut one = vec![0, 0];
                    one.extend(it.kind.to_le_bytes());
                    one.extend(u32::try_from(it.data.len()).unwrap_or(0).to_le_bytes());
                    one.extend(it.data);
                    texts(&one, &mut title, &mut said, 0);
                }
                own.extend(said);
                continue;
            }
            finish(&mut current, &mut own, &mut parts);
            let (Some(id), Some(slide)) = (long(it.data, 0), long(it.data, 12)) else {
                continue;
            };
            let Some(page) = place(id) else { continue };
            let mut said = Vec::new();
            texts(page.data, &mut false, &mut said, 0);
            if list.instance == 2 {
                let slide = records(page.data)
                    .find(|it| it.kind == 1009)
                    .and_then(|it| long(it.data, 0));
                let lines = said.into_iter().map(|it| it.1);
                notes.entry(slide.unwrap_or(0)).or_default().extend(lines);
                continue;
            }
            let number = parts.len() + 1;
            let mut part = Part {
                kind: PartKind::Slide,
                name: format!("Slide {number}"),
                ..Part::default()
            };
            part.blocks
                .extend(said.into_iter().map(|it| text_block(&it.1)));
            if let Some(notes) = notes.remove(&slide).filter(|it| !it.is_empty()) {
                part.asides.push(Aside {
                    kind: AsideKind::Notes,
                    by: String::new(),
                    on: String::new(),
                    text: notes.join("\n"),
                });
            }
            current = Some((slide, part));
        }
        finish(&mut current, &mut own, &mut parts);
    }
    Ok(Document {
        notes: vec![SLIDES_NOTE.to_owned()],
        parts,
        ..Document::default()
    })
}

/// Puts the title and text of a slide, which are kept in the list, before what is on it.
fn finish(
    current: &mut Option<(usize, Part)>,
    own: &mut Vec<(bool, String)>,
    parts: &mut Vec<Part>,
) {
    let own = std::mem::take(own);
    if let Some((_, mut part)) = current.take() {
        let first = own.into_iter().map(|(title, text)| {
            let text = plain(&text);
            if title {
                Body::Heading { level: 1, text }.into()
            } else {
                Body::Text { text }.into()
            }
        });
        part.blocks = first.chain(part.blocks).collect();
        parts.push(part);
    }
}

/// Whether an Excel file says near its start that the rest is locked.
fn has_password(book: &[u8]) -> bool {
    let mut at = 0;
    for _ in 0..32 {
        let (Some(kind), Some(len)) = (short(book, at), short(book, at + 2)) else {
            return false;
        };
        if kind == 0x2f {
            return true;
        }
        at += 4 + usize::from(len);
    }
    false
}

/// Reads a file of Word, Excel or PowerPoint 97 to 2003.
pub(super) fn read(bytes: &[u8]) -> Result<Document, Unreadable> {
    let file = Storage::open(bytes).ok_or(Unreadable::Damaged)?;
    if file.has("WordDocument") {
        word(&file)
    } else if file.has("PowerPoint Document") {
        slides(&file)
    } else if let Some(book) = file.read("Workbook").or_else(|| file.read("Book")) {
        if has_password(&book) {
            return Err(Unreadable::Locked);
        }
        super::sheets::read(bytes)
    } else {
        Err(Unreadable::Damaged)
    }
}

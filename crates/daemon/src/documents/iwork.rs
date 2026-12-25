//! Pages, Numbers and Keynote. Apple does not say how these are written. What a file has for other
//! programs is used: the PDF or picture in it, and beside that the words that are found.

use super::Unreadable;
use super::package::{Package, is, parse};
use noyce_core::document::{Body, Document, Part, plain};

/// Most bytes of one part.
const MAX_PART: u64 = 32 * 1024 * 1024;

/// A number of a protocol buffer.
fn number(bytes: &mut &[u8]) -> Option<u64> {
    let mut out = 0;
    for shift in (0..64).step_by(7) {
        let (first, rest) = bytes.split_first()?;
        *bytes = rest;
        out |= u64::from(first & 0x7f) << shift;
        if first & 0x80 == 0 {
            return Some(out);
        }
    }
    None
}

fn take<'a>(bytes: &mut &'a [u8], len: u64) -> Option<&'a [u8]> {
    let (first, rest) = bytes.split_at_checked(usize::try_from(len).ok()?)?;
    *bytes = rest;
    Some(first)
}

/// The fields of a protocol buffer: numbers, or bytes.
fn fields(mut bytes: &[u8]) -> impl Iterator<Item = (u64, u64, &[u8])> {
    std::iter::from_fn(move || {
        let key = number(&mut bytes)?;
        let (mut value, mut data) = (0, &[][..]);
        match key & 7 {
            0 => value = number(&mut bytes)?,
            1 => data = take(&mut bytes, 8)?,
            2 => {
                let len = number(&mut bytes)?;
                data = take(&mut bytes, len)?;
            }
            5 => data = take(&mut bytes, 4)?,
            _ => return None,
        }
        Some((key >> 3, value, data))
    })
}

/// A part is packed in pieces: a zero, the length in three bytes, and Snappy without its frame.
fn unpacked(mut bytes: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    while let [0, a, b, c, rest @ ..] = bytes {
        let len = usize::from(*a) | usize::from(*b) << 8 | usize::from(*c) << 16;
        let (piece, rest) = rest.split_at_checked(len)?;
        let size = snap::raw::decompress_len(piece).ok()?;
        if out.len() + size > usize::try_from(MAX_PART).ok()? {
            return None;
        }
        out.extend(snap::raw::Decoder::new().decompress_vec(piece).ok()?);
        bytes = rest;
    }
    Some(out)
}

/// The words in one part: texts, and the words in the cells of tables.
fn words(part: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = part;
    while !rest.is_empty() {
        let head = number(&mut rest).and_then(|len| take(&mut rest, len));
        let Some(head) = head else { break };
        for (_, _, info) in fields(head).filter(|it| it.0 == 2) {
            let find = |field| fields(info).find(|it| it.0 == field).map_or(0, |it| it.1);
            let Some(data) = take(&mut rest, find(3)) else {
                return out;
            };
            let text = |it: &[u8]| String::from_utf8_lossy(it).into_owned();
            match find(1) {
                2001 => out.extend(fields(data).filter(|it| it.0 == 3).map(|it| text(it.2))),
                6005 => {
                    let cells = fields(data).filter(|it| it.0 == 3);
                    let cells = cells.flat_map(|it| fields(it.2).filter(|it| it.0 == 3));
                    let cells: Vec<_> = cells
                        .map(|it| text(it.2))
                        .filter(|it| !it.is_empty())
                        .collect();
                    if !cells.is_empty() {
                        out.push(format!("Words in a table: {}", cells.join("; ")));
                    }
                }
                _ => {}
            }
        }
    }
    out
}

pub(super) fn read(package: &mut Package<'_>) -> Result<Document, Unreadable> {
    let names: Vec<_> = package.entries.iter().map(|it| it.name.clone()).collect();
    if names
        .iter()
        .any(|it| it.ends_with(".iwph") || it.ends_with(".iwpv2"))
    {
        return Err(Unreadable::Locked);
    }
    if let Some(pdf) = names
        .iter()
        .find(|it| it.ends_with("QuickLook/Preview.pdf"))
    {
        let pdf = package.bytes(pdf, super::MAX_FILE)?.unwrap_or_default();
        return super::pdf::read(&pdf);
    }
    let mut blocks = Vec::new();
    let preview = names
        .iter()
        .find(|it| matches!(&***it, "preview.jpg" | "QuickLook/Thumbnail.jpg"));
    blocks.extend(preview.map(|it| {
        Body::Picture {
            alt: "The first page as Apple's app saved it".to_owned(),
            entry: it.clone(),
        }
        .into()
    }));
    // Templates hold words that nobody wrote.
    let parts = |names: &[String]| -> Vec<String> {
        let parts = names.iter().filter(|it| it.ends_with(".iwa"));
        parts
            .filter(|it| !it.contains("Template") && !it.contains("MasterSlide"))
            .cloned()
            .collect()
    };
    let mut said = Vec::new();
    // Until 2013 the whole file was one XML.
    if let Some(index) = names
        .iter()
        .find(|it| matches!(&***it, "index.apxl" | "index.xml"))
    {
        let index = package.bytes(index, super::MAX_FILE)?.unwrap_or_default();
        if !index.trim_ascii_start().starts_with(b"<") {
            return Err(Unreadable::Locked);
        }
        let index = String::from_utf8_lossy(&index);
        let index = parse(&index)?;
        let lines = index.descendants().filter(|it| is(*it, "p"));
        // The words of the designs a slide or page can be made from.
        let own = |it: &roxmltree::Node<'_, '_>| {
            let design = ["master-slide", "theme", "stylesheet", "prototype"];
            !it.ancestors()
                .any(|it| design.contains(&it.tag_name().name()))
        };
        said.extend(lines.filter(own).map(|it| {
            let texts = it.descendants().filter(|it| it.is_text());
            texts.filter_map(|it| it.text()).collect::<String>()
        }));
    } else if let Some(index) = names.iter().find(|it| it.ends_with("Index.zip")) {
        let index = package.bytes(index, super::MAX_FILE)?.unwrap_or_default();
        let mut index = Package::open(&index)?;
        let names: Vec<_> = index.entries.iter().map(|it| it.name.clone()).collect();
        for name in parts(&names) {
            let part = index.bytes(&name, MAX_PART)?.unwrap_or_default();
            said.extend(words(&unpacked(&part).unwrap_or_default()));
        }
    } else {
        for name in parts(&names) {
            let part = package.bytes(&name, MAX_PART)?.unwrap_or_default();
            said.extend(words(&unpacked(&part).unwrap_or_default()));
        }
    }
    let lines = said
        .iter()
        .flat_map(|it| it.split(['\n', '\u{2029}', '\u{4}', '\u{5}']));
    // Marks that stand for pictures, notes and the like.
    let lines = lines.map(|it| {
        it.replace(
            |it: char| it == '\u{fffc}' || (it.is_control() && it != '\t'),
            "",
        )
    });
    let lines: Vec<_> = lines.filter(|it| !it.trim().is_empty()).collect();
    if blocks.is_empty() && lines.is_empty() {
        return Err(Unreadable::Damaged);
    }
    blocks.extend(lines.iter().map(|it| {
        Body::Text {
            text: plain(it.trim()),
        }
        .into()
    }));
    Ok(Document {
        notes: vec!["Apple does not publish how these files are written. Noyce shows the preview in the file and the words it finds, maybe not all and not in order. Numbers in tables are missing. For everything, export the file as PDF, Word, Excel or PowerPoint.".to_owned()],
        parts: vec![Part {
            blocks,
            ..Part::default()
        }],
        ..Document::default()
    })
}

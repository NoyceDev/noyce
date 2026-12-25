//! Files Noyce has no parser for: text as it is, a picture as a picture, and of anything else
//! what kind of file it is, how large and its SHA-256, so nobody has to guess.

use super::Unreadable;
use noyce_core::document::{Block, Body, Cell, Document, Part, Row, bytes_said, counted, plain};
use noyce_core::file_preview::{PreviewKind, classify};
use sha2::{Digest as _, Sha256};
use std::io::Read;

/// Most characters of a text shown at once.
const TEXT: usize = 400_000;

/// How files of a kind begin, and what people call them.
const KINDS: &[(usize, &[u8], &str)] = &[
    (0, b"\x7fELF", "Program for Linux"),
    (0, b"MZ", "Program for Windows"),
    (0, b"\xcf\xfa\xed\xfe", "Program for macOS"),
    (
        0,
        b"\xca\xfe\xba\xbe",
        "Program for macOS, or compiled Java",
    ),
    (0, b"\0asm", "WebAssembly program"),
    (0, b"Rar!\x1a\x07", "RAR archive"),
    (0, b"\xfd7zXZ\0", "xz archive"),
    (0, b"BZh", "bzip2 archive"),
    (0, b"\x28\xb5\x2f\xfd", "Zstandard archive"),
    (0, b"7z\xbc\xaf\x27\x1c", "7z archive"),
    (0, b"PK\x03\x04", "Zip archive"),
    (0, b"\x1f\x8b", "gzip archive"),
    (0, b"\xd0\xcf\x11\xe0", "File of an older Microsoft program"),
    (0, b"wOFF", "Web font"),
    (0, b"wOF2", "Web font"),
    (0, b"\0\x01\0\0\0", "TrueType font"),
    (0, b"OTTO", "OpenType font"),
    (0, b"ID3", "MP3 audio"),
    (0, b"OggS", "Ogg audio or video"),
    (0, b"fLaC", "FLAC audio"),
    (0, b"\x1a\x45\xdf\xa3", "Matroska or WebM video"),
    (4, b"ftyp", "MP4 or QuickTime media"),
    (8, b"WAVE", "WAV audio"),
    (8, b"AVI ", "AVI video"),
    (0, b"\x80\x02", "Python pickle"),
    (0, b"\x89HDF", "HDF5 data"),
    (0, b"\x93NUMPY", "NumPy array"),
    (0, b"GGUF", "Language model weights"),
    (257, b"ustar", "tar archive"),
];

fn one(blocks: Vec<Block>) -> Document {
    Document {
        parts: vec![Part {
            blocks,
            ..Part::default()
        }],
        ..Document::default()
    }
}

/// What can be said about any file: its type, its size and its SHA-256.
pub(super) fn about(mut file: impl Read) -> Result<Document, Unreadable> {
    let (mut hash, mut size, mut head) = (Sha256::new(), 0_u64, Vec::new());
    let mut chunk = vec![0; 256 * 1024];
    loop {
        let read = file.read(&mut chunk).map_err(|_| Unreadable::Damaged)?;
        if read == 0 {
            break;
        }
        if head.len() < BYTES {
            head.extend_from_slice(&chunk[..read.min(BYTES)]);
        }
        hash.update(&chunk[..read]);
        size += read as u64;
    }
    let kind = KINDS.iter().find(|(at, magic, _)| {
        let there = head.get(*at..);
        there.is_some_and(|it| it.starts_with(magic))
    });
    let hash = hash.finalize().iter().fold(String::new(), |mut out, it| {
        use std::fmt::Write as _;
        let _ = write!(out, "{it:02x}");
        out
    });
    let size = match size {
        0 => "Empty".to_owned(),
        1..1_000 => bytes_said(size),
        _ => format!("{} ({} bytes)", bytes_said(size), counted(size)),
    };
    let facts = [
        ("Type", kind.map_or("Not known", |it| it.2).to_owned()),
        ("Size", size),
        ("SHA-256", hash),
    ];
    let cell = |(column, text): (u32, &str)| Cell {
        column,
        text: plain(text),
        ..Cell::default()
    };
    let rows = facts.iter().zip(1..).map(|((name, value), number)| Row {
        number,
        cells: [(1, *name), (2, &**value)].map(cell).to_vec(),
    });
    let table = Body::Table {
        title: String::new(),
        rows: rows.collect(),
    };
    let mut out = one(vec![table.into()]);
    out.notes.push("Noyce cannot read what is in this kind of file. The agent has the file and can use its own tools on it.".to_owned());
    Ok(out)
}

/// Bytes looked at to tell what a file is.
const BYTES: usize = 1_024;

/// A text or a picture as a document, or [`about`] it.
pub(super) fn read(bytes: &[u8], name: &str) -> Result<Document, Unreadable> {
    let policy = classify(name, bytes);
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    match policy.kind {
        PreviewKind::Image if !bytes.is_empty() => Ok(one(vec![
            Body::Picture {
                alt: base.to_owned(),
                entry: String::new(),
            }
            .into(),
        ])),
        PreviewKind::Text
        | PreviewKind::Code
        | PreviewKind::Json
        | PreviewKind::Markdown
        | PreviewKind::Csv => {
            let (mut text, encoding) = super::text::decode(bytes);
            let mut notes: Vec<_> = encoding
                .map(|it| format!("This file is not in UTF-8. Noyce read it as {it}."))
                .into_iter()
                .collect();
            if let Some((end, _)) = text.char_indices().nth(TEXT) {
                text.truncate(end);
                notes.push(format!(
                    "Showing the first {} characters of this file.",
                    counted(TEXT as u64)
                ));
            }
            let body = if policy.kind == PreviewKind::Markdown {
                Body::Markdown { text }
            } else {
                Body::Code {
                    title: String::new(),
                    language: policy.language.to_owned(),
                    text,
                }
            };
            let mut out = one(vec![body.into()]);
            out.notes = notes;
            Ok(out)
        }
        // Its name says it is one of the formats, and it is not.
        PreviewKind::Document | PreviewKind::Pdf => Err(Unreadable::Damaged),
        _ => about(bytes),
    }
}

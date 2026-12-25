//! Rich Text Format: the words and tables, without pictures and looks.

use super::Unreadable;
use encoding_rs::{Encoding, WINDOWS_1252};
use noyce_core::document::{Block, Body, Cell, Document, Part, Row, plain};

/// Most groups inside each other.
const MAX_GROUPS: usize = 1_000;

/// Groups that hold no words of the text.
const SKIPPED: [&str; 24] = [
    "fonttbl",
    "colortbl",
    "stylesheet",
    "info",
    "pict",
    "object",
    "header",
    "headerl",
    "headerr",
    "headerf",
    "footer",
    "footerl",
    "footerr",
    "footerf",
    "listtable",
    "listoverridetable",
    "rsidtbl",
    "generator",
    "themedata",
    "datastore",
    "latentstyles",
    "xmlnstbl",
    "fldinst",
    "filetbl",
];

#[derive(Clone, Copy)]
struct Group {
    skipped: bool,
    /// Characters that stand after `\u` for programs that do not know it.
    fallback: usize,
}

struct Reader {
    blocks: Vec<Block>,
    text: String,
    /// Characters of the file's own encoding that are not turned into text yet.
    bytes: Vec<u8>,
    encoding: &'static Encoding,
    cells: Vec<String>,
    rows: Vec<Row>,
    pictures: bool,
    /// The first half of a character that `\u` writes in two.
    half: Option<u16>,
}

impl Reader {
    fn settle(&mut self) {
        if !self.bytes.is_empty() {
            let (text, _) = self.encoding.decode_without_bom_handling(&self.bytes);
            self.text.push_str(&text);
            self.bytes.clear();
        }
    }

    fn push(&mut self, it: char) {
        self.settle();
        self.text.push(it);
    }

    fn unit(&mut self, unit: u16) {
        let pair: Vec<u16> = self.half.take().into_iter().chain([unit]).collect();
        if (0xd800..0xdc00).contains(&unit) {
            self.half = Some(unit);
            return;
        }
        self.settle();
        self.text.push_str(&String::from_utf16_lossy(&pair));
    }

    fn end_table(&mut self) {
        if !self.rows.is_empty() {
            let rows = std::mem::take(&mut self.rows);
            let title = String::new();
            self.blocks.push(Body::Table { title, rows }.into());
        }
    }

    fn paragraph(&mut self, in_table: bool) {
        self.settle();
        if in_table {
            self.text.push('\n');
            return;
        }
        let text = std::mem::take(&mut self.text);
        // The text of a cell whose row never ended.
        let cells = std::mem::take(&mut self.cells);
        self.end_table();
        for text in cells.iter().map(String::as_str).chain([&*text]) {
            if !text.trim().is_empty() {
                self.blocks.push(
                    Body::Text {
                        text: plain(text.trim()),
                    }
                    .into(),
                );
            }
        }
    }

    fn row(&mut self) {
        let cells = std::mem::take(&mut self.cells);
        let cells = cells.iter().zip(1..).map(|(text, column)| Cell {
            column,
            text: plain(text.trim()),
            ..Cell::default()
        });
        let number = u32::try_from(self.rows.len() + 1).unwrap_or(u32::MAX);
        self.rows.push(Row {
            number,
            cells: cells.collect(),
        });
    }
}

pub(super) fn is(bytes: &[u8]) -> bool {
    bytes.starts_with(b"{\\rtf")
}

fn encoding(page: i64) -> &'static Encoding {
    let name = match page {
        932 => "shift_jis".to_owned(),
        936 => "gbk".to_owned(),
        949 => "euc-kr".to_owned(),
        950 => "big5".to_owned(),
        65001 => "utf-8".to_owned(),
        10000 => "macintosh".to_owned(),
        page => format!("windows-{page}"),
    };
    Encoding::for_label(name.as_bytes()).unwrap_or(WINDOWS_1252)
}

pub(super) fn read(bytes: &[u8]) -> Result<Document, Unreadable> {
    let mut out = Reader {
        blocks: Vec::new(),
        text: String::new(),
        bytes: Vec::new(),
        encoding: WINDOWS_1252,
        cells: Vec::new(),
        rows: Vec::new(),
        pictures: false,
        half: None,
    };
    let mut groups = Vec::new();
    let mut now = Group {
        skipped: false,
        fallback: 1,
    };
    let (mut at, mut skip, mut in_table) = (0, 0_usize, false);
    while let Some(&byte) = bytes.get(at) {
        at += 1;
        match byte {
            b'{' => {
                if groups.len() >= MAX_GROUPS {
                    return Err(Unreadable::Damaged);
                }
                groups.push(now);
                skip = 0;
            }
            b'}' => {
                now = groups.pop().unwrap_or(now);
                skip = 0;
            }
            b'\r' | b'\n' => {}
            b'\\' => {
                let Some(&next) = bytes.get(at) else { break };
                if !next.is_ascii_alphabetic() {
                    at += 1;
                    let hex = bytes
                        .get(at..at + 2)
                        .and_then(|it| std::str::from_utf8(it).ok());
                    let special = match next {
                        b'\'' => {
                            at += 2;
                            hex.and_then(|it| u8::from_str_radix(it, 16).ok())
                        }
                        b'\\' | b'{' | b'}' => Some(next),
                        b'~' => Some(b' '),
                        b'_' => Some(b'-'),
                        b'*' => {
                            now.skipped = true;
                            None
                        }
                        b'\r' | b'\n' if !now.skipped => {
                            out.paragraph(in_table);
                            None
                        }
                        _ => None,
                    };
                    if skip > 0 && special.is_some() {
                        skip -= 1;
                    } else if !now.skipped {
                        out.bytes.extend(special);
                    }
                    continue;
                }
                let rest = &bytes[at..];
                let word = rest
                    .iter()
                    .take(32)
                    .take_while(|it| it.is_ascii_alphabetic())
                    .count();
                let name = std::str::from_utf8(&rest[..word]).unwrap_or_default();
                let digits = rest[word..].iter().take(12).enumerate();
                let digits = digits
                    .take_while(|(at, it)| it.is_ascii_digit() || (*at == 0 && **it == b'-'))
                    .count();
                let number = std::str::from_utf8(&rest[word..word + digits]).unwrap_or_default();
                let number: Option<i64> = number.parse().ok();
                at += word + digits;
                if bytes.get(at) == Some(&b' ') {
                    at += 1;
                }
                if name == "bin" {
                    at = at.saturating_add(usize::try_from(number.unwrap_or(0)).unwrap_or(0));
                    continue;
                }
                out.pictures |= name == "pict";
                if SKIPPED.contains(&name) {
                    now.skipped = true;
                }
                match name {
                    "ansicpg" => out.encoding = encoding(number.unwrap_or(1252)),
                    "uc" => {
                        now.fallback = usize::try_from(number.unwrap_or(1)).unwrap_or(1).min(16)
                    }
                    _ if now.skipped => {}
                    "u" => {
                        // Written as a signed number of 16 bits.
                        let unit = number.unwrap_or(0).rem_euclid(65_536);
                        out.unit(u16::try_from(unit).unwrap_or(0xfffd));
                        skip = now.fallback;
                    }
                    "pard" => in_table = false,
                    "intbl" => in_table = true,
                    "par" | "sect" | "page" => out.paragraph(in_table),
                    "line" => out.push('\n'),
                    "tab" => out.push('\t'),
                    "cell" | "nestcell" => {
                        out.settle();
                        let text = std::mem::take(&mut out.text);
                        out.cells.push(text);
                    }
                    "row" => out.row(),
                    "emdash" => out.push('\u{2014}'),
                    "endash" => out.push('\u{2013}'),
                    "bullet" => out.push('\u{2022}'),
                    "lquote" => out.push('\u{2018}'),
                    "rquote" => out.push('\u{2019}'),
                    "ldblquote" => out.push('\u{201c}'),
                    "rdblquote" => out.push('\u{201d}'),
                    _ => {}
                }
            }
            _ if skip > 0 => skip -= 1,
            _ if !now.skipped => out.bytes.push(byte),
            _ => {}
        }
    }
    out.paragraph(false);
    let mut notes = Vec::new();
    if out.pictures {
        notes.push("There are pictures in this file that Noyce does not show.".to_owned());
    }
    if !groups.is_empty() {
        notes.push("The end of this file is missing, so some of its text may be too.".to_owned());
    }
    Ok(Document {
        notes,
        parts: vec![Part {
            blocks: out.blocks,
            ..Part::default()
        }],
        ..Document::default()
    })
}

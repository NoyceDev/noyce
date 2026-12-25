//! Emails: eml, Outlook's msg, and mht, a web page saved as an email. Their words and who they
//! are from and to, and the files attached to them, each of which is opened on its own.

use super::cfb_file::Storage;
use super::{Unreadable, html};
use mail_parser::{
    Address, Encoding, Message, MessageParser, MessagePart, MimeHeaders as _, PartType,
};
use noyce_core::document::{Block, Body, Document, Fact, Part, clip, plain};

/// Most files attached to one email that are listed.
const ATTACHED: usize = 500;

/// A file attached to an email.
struct Attached {
    name: String,
    /// What the email's page calls it.
    id: String,
    bytes: Vec<u8>,
}

struct Mail {
    facts: Vec<(&'static str, String)>,
    html: String,
    text: String,
    files: Vec<Attached>,
}

fn people(all: Option<&Address<'_>>) -> String {
    let one = |it: &mail_parser::Addr<'_>| match (it.name(), it.address()) {
        (Some(name), Some(address)) => format!("{name} <{address}>"),
        (name, address) => name.or(address).unwrap_or_default().to_owned(),
    };
    let all: Vec<_> = all
        .map(|it| it.iter().map(one).collect())
        .unwrap_or_default();
    all.join(", ")
}

/// The bytes of a part as they were attached: a text may have an encoding that nothing names.
fn bytes_of(mail: &Message<'_>, part: &MessagePart<'_>) -> Vec<u8> {
    use mail_parser::decoders::{base64, quoted_printable};
    let range = part.offset_body as usize..part.offset_end as usize;
    let raw = mail.raw_message.get(range).unwrap_or_default();
    let bytes = match (&part.body, part.encoding) {
        (PartType::Binary(_) | PartType::InlineBinary(_), _) => None,
        (_, Encoding::None) => Some(raw.to_vec()),
        (_, Encoding::Base64) => base64::base64_decode(raw),
        (_, Encoding::QuotedPrintable) => quoted_printable::quoted_printable_decode(raw),
    };
    bytes.unwrap_or_else(|| part.contents().to_vec())
}

fn eml(bytes: &[u8]) -> Option<Mail> {
    let mail = MessageParser::default().parse(bytes)?;
    // Any text reads as an email without a head.
    mail.parts.first().filter(|it| !it.headers.is_empty())?;
    let file = |(part, at): (&MessagePart<'_>, usize)| {
        let end = match (&part.body, part.content_type()) {
            (PartType::Message(_), _) => ".eml".to_owned(),
            (_, Some(it)) if it.ctype() == "image" => {
                let kind = it.subtype().unwrap_or("png");
                format!(".{}", kind.split('+').next().unwrap_or(kind))
            }
            (PartType::Html(_), _) => ".html".to_owned(),
            (PartType::Text(_), _) => ".txt".to_owned(),
            _ => String::new(),
        };
        let subject = match &part.body {
            PartType::Message(it) => it.subject().map(|it| format!("{it}.eml")),
            _ => None,
        };
        let named = part.attachment_name().map(str::to_owned).or(subject);
        let place = part.content_location().unwrap_or_default();
        let last = place.rsplit('/').next().unwrap_or_default();
        let last = (last.contains('.') && last.len() < 200).then(|| last.to_owned());
        Attached {
            name: named.or(last).unwrap_or_else(|| format!("File {at}{end}")),
            id: part.content_id().unwrap_or(place).to_owned(),
            bytes: bytes_of(&mail, part),
        }
    };
    let part = |body: &PartType<'_>, html: bool| match body {
        PartType::Html(it) if html => it.to_string(),
        PartType::Text(it) if !html => it.to_string(),
        _ => String::new(),
    };
    let bodies = |html: bool| -> String {
        let all: Vec<_> = if html {
            mail.html_bodies().map(|it| part(&it.body, true)).collect()
        } else {
            mail.text_bodies().map(|it| part(&it.body, false)).collect()
        };
        all.join("\n")
    };
    Some(Mail {
        facts: vec![
            ("Subject", mail.subject().unwrap_or_default().to_owned()),
            ("From", people(mail.from())),
            ("To", people(mail.to())),
            ("Copy to", people(mail.cc())),
            (
                "Date",
                mail.date().map(ToString::to_string).unwrap_or_default(),
            ),
        ],
        html: bodies(true),
        text: bodies(false),
        files: mail
            .attachments()
            .zip(1..)
            .take(ATTACHED)
            .map(file)
            .collect(),
    })
}

/// A text of an Outlook message: its number says which one.
fn text_of(from: &Storage<'_>, folder: &str, number: &str) -> String {
    let path = |kind: &str| format!("{folder}__substg1.0_{number}{kind}");
    if let Some(it) = from.read(&path("001F")) {
        return encoding_rs::UTF_16LE
            .decode(&it)
            .0
            .trim_end_matches('\0')
            .to_owned();
    }
    let old = from
        .read(&path("001E"))
        .or_else(|| from.read(&path("0102")));
    let old = old.map(|it| super::text::decode(&it).0).unwrap_or_default();
    old.trim_end_matches('\0').to_owned()
}

/// When an Outlook message was sent.
fn sent(from: &Storage<'_>) -> Option<String> {
    let all = from.read("__properties_version1.0")?;
    let find = |id: u8| {
        let mut all = all.get(32..)?.as_chunks::<16>().0.iter();
        all.find(|it| it[..4] == [0x40, 0, id, if id == 0x39 { 0 } else { 0x0e }])
    };
    let it = find(0x39).or_else(|| find(0x06))?;
    let ticks = i64::from_le_bytes(it[8..16].try_into().ok()?);
    // Tenths of a microsecond since 1601.
    let seconds = ticks / 10_000_000 - 11_644_473_600;
    let date = chrono::DateTime::from_timestamp(seconds, 0)?;
    Some(date.format("%Y-%m-%dT%H:%M:%SZ").to_string())
}

fn msg(bytes: &[u8]) -> Option<Mail> {
    let all = Storage::open(bytes)?;
    let text = |number| text_of(&all, "", number);
    let (name, address) = (text("0C1A"), text("5D01"));
    let address = if address.is_empty() {
        text("0C1F")
    } else {
        address
    };
    let from = match (&*name, &*address) {
        ("", it) | (it, "") => it.to_owned(),
        (name, address) if name == address => address.to_owned(),
        _ => format!("{name} <{address}>"),
    };
    let mut files = Vec::new();
    for folder in all
        .folders("__attach_version1.0_")
        .into_iter()
        .take(ATTACHED)
    {
        let folder = format!("{folder}/");
        let long = text_of(&all, &folder, "3707");
        let name = if long.is_empty() {
            text_of(&all, &folder, "3704")
        } else {
            long
        };
        let bytes = all.read(&format!("{folder}__substg1.0_37010102"));
        files.push(Attached {
            name: if name.is_empty() {
                format!("File {}", files.len() + 1)
            } else {
                name
            },
            id: text_of(&all, &folder, "3712"),
            bytes: bytes.unwrap_or_default(),
        });
    }
    Some(Mail {
        facts: vec![
            ("Subject", text("0037")),
            ("From", from),
            ("To", text("0E04")),
            ("Copy to", text("0E03")),
            ("Date", sent(&all).unwrap_or_default()),
        ],
        html: text("1013"),
        text: text("1000"),
        files,
    })
}

pub(super) fn is_msg(bytes: &[u8]) -> bool {
    Storage::open(bytes).is_some_and(|it| it.read("__properties_version1.0").is_some())
}

fn open(bytes: &[u8]) -> Result<Mail, Unreadable> {
    let mail = if super::cfb_file::is(bytes) {
        msg(bytes)
    } else {
        eml(bytes)
    };
    mail.ok_or(Unreadable::Damaged)
}

/// What an email says, and the list of the files attached to it.
pub(super) fn read(bytes: &[u8]) -> Result<Document, Unreadable> {
    let mail = open(bytes)?;
    let entry = |src: &str| {
        let src = src.strip_prefix("cid:").unwrap_or(src);
        let at = mail
            .files
            .iter()
            .position(|it| !src.is_empty() && it.id == src)?;
        Some((at + 1).to_string())
    };
    let facts = mail.facts.iter().filter(|it| !it.1.trim().is_empty());
    let mut blocks: Vec<Block> = facts
        .map(|(name, value)| {
            Body::Text {
                text: plain(&format!("{name}: {}", clip(value.trim()))),
            }
            .into()
        })
        .collect();
    if mail.html.trim().is_empty() {
        let text = mail.text.replace("\r\n", "\n");
        let said = text
            .split("\n\n")
            .map(str::trim)
            .filter(|it| !it.is_empty());
        blocks.extend(said.map(|it| Block::from(Body::Text { text: plain(it) })));
    } else {
        blocks.extend(html::with_pictures(&mail.html, entry));
    }
    if !mail.files.is_empty() {
        let text = plain("Attached files");
        blocks.push(Body::Heading { level: 1, text }.into());
    }
    for (file, at) in mail.files.iter().zip(1..) {
        let body = Body::File {
            name: clip(&file.name),
            entry: at.to_string(),
            size: Some(file.bytes.len() as u64),
        };
        blocks.push(body.into());
    }
    let subject = mail.facts.iter().find(|it| it.0 == "Subject");
    Ok(Document {
        facts: Vec::<Fact>::new(),
        notes: Vec::new(),
        parts: vec![Part {
            name: subject.map(|it| clip(&it.1)).unwrap_or_default(),
            blocks,
            ..Part::default()
        }],
    })
}

/// The file `entry` attached to an email, with its name.
pub(super) fn entry(bytes: &[u8], entry: &str) -> Result<(Vec<u8>, String), Unreadable> {
    let at = entry.parse::<usize>().ok().and_then(|it| it.checked_sub(1));
    let file = at.and_then(|at| open(bytes).ok()?.files.into_iter().nth(at));
    file.map(|it| (it.bytes, it.name))
        .ok_or(Unreadable::Damaged)
}

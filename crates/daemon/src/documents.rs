//! Reads what people attach and open: PDF, Office files, notebooks, data files and pictures.
//!
//! One way for every format: a file goes in, a [`Document`] comes out ([`extract`]). An attachment
//! gets its text beside it for the agent ([`save_text`]) and the console asks for the same
//! structure to draw ([`reply`]). A picture agents cannot open gets a copy they can. A parser gets bytes and returns a `Document`; it reads no other
//! file, starts nothing and fetches nothing.
//!
//! Files come from strangers and a release build ends at a panic, so they are parsed only in a
//! process of their own (`noyce read-document`), which is given up on when it takes too long.

mod csv;
mod data;
mod docx;
mod html;
mod notebook;
mod package;
mod pdf;
mod pictures;
mod pptx;
pub(crate) mod text;
mod xlsx;

use noyce_core::document::{Document, Part, View};
use noyce_core::file_preview::{PreviewKind, agents_open, classify, encode_base64};
use serde_json::{Value, json};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

/// Longest a file is read.
const PATIENCE: Duration = Duration::from_secs(30);
/// Largest file that is read.
pub(crate) const MAX_FILE: u64 = 50 * 1024 * 1024;
/// Most text kept of a file, for agents and the console alike.
const MAX_TEXT: usize = 4 * 1024 * 1024;
/// Largest picture out of a file that is shown.
const MAX_PICTURE: u64 = 4 * 1024 * 1024;
/// What the console gets at once: it has to fit on the way to a phone.
const VIEW_BYTES: usize = 600 * 1024;
const VIEW_ROWS: usize = 200;
/// Added to an attachment's name for the text an agent reads.
pub(crate) const TEXT_SUFFIX: &str = ".noyce.md";

/// Why a file cannot be read, in words for the person.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Unreadable {
    /// Encrypted.
    #[error(
        "It is protected with a password. Open it in its own app, save a copy without the password, and use that."
    )]
    Locked,
    /// Broken, cut short or not what its name says.
    #[error("It is damaged or incomplete. Get the file again, or open and save it in its own app.")]
    Damaged,
    /// Word 97 and the like.
    #[error(
        "It is in the format of Office 97 to 2003. Open it in its own app and save it as docx, pptx or xlsx."
    )]
    Old,
    /// A limit was reached.
    #[error("It is larger than what Noyce reads. Split it, or open it in its own app.")]
    TooLarge,
    /// Not one of the formats.
    #[error("It is not a kind of file that Noyce reads.")]
    Unknown,
    /// A picture that only a tool this computer does not have can open.
    #[error(
        "Nothing on this computer opens HEIC, HEIF and AVIF pictures. {}",
        noyce_platform::pictures::HOW_TO_OPEN
    )]
    NoTool,
    /// Reading it took too long.
    #[error("Reading it took too long, so Noyce stopped. Split it, or open it in its own app.")]
    Slow,
}

/// The end of a file's name, in lower case.
fn end_of(name: &str) -> String {
    let end = Path::new(name).extension().unwrap_or_default();
    end.to_string_lossy().to_lowercase()
}

/// Parses a file by what is in it; text by what it is called.
fn parse(bytes: &[u8], name: &str) -> Result<Document, Unreadable> {
    match &*end_of(name) {
        "ipynb" => return notebook::read(bytes),
        "csv" | "tsv" => return csv::read(bytes),
        "svg" => return pictures::words(bytes),
        "html" | "htm" => {
            let blocks = html::blocks(&text::decode(bytes).0);
            let part = Part {
                blocks,
                ..Part::default()
            };
            return Ok(Document {
                parts: vec![part],
                ..Document::default()
            });
        }
        _ => {}
    }
    // Office puts a file with a password in the container that Office 97 used.
    if bytes.starts_with(b"\xD0\xCF\x11\xE0") {
        let wide: Vec<u8> = "EncryptedPackage".bytes().flat_map(|it| [it, 0]).collect();
        let locked = bytes.windows(wide.len()).any(|it| it == wide);
        return Err(if locked {
            Unreadable::Locked
        } else {
            Unreadable::Old
        });
    }
    let head = &bytes[..bytes.len().min(1024)];
    if head.windows(5).any(|it| it == b"%PDF-") {
        return pdf::read(bytes);
    }
    if !bytes.starts_with(b"PK") {
        return Err(Unreadable::Damaged);
    }
    let mut package = package::Package::open(bytes)?;
    let main = package.main()?;
    match main.split('/').next() {
        Some("word") => docx::read(&mut package, &main),
        Some("ppt") => pptx::read(&mut package, &main),
        Some("xl") => xlsx::read(&mut package, &main),
        _ => Err(Unreadable::Unknown),
    }
}

/// The picture `entry` inside a file.
fn picture(bytes: &[u8], name: &str, entry: &str) -> Result<Vec<u8>, Unreadable> {
    let picture = if end_of(name) == "ipynb" {
        notebook::picture(bytes, entry)?
    } else {
        let mut package = package::Package::open(bytes)?;
        let picture = package.bytes(entry, MAX_PICTURE)?;
        picture.ok_or(Unreadable::Damaged)?
    };
    if pictures::mime_type(&picture).is_some() || end_of(entry) == "svg" {
        return Ok(picture);
    }
    // One of Word's older kinds may still be one that can be drawn.
    pictures::made(&picture, entry, false)
}

/// What `noyce read-document` prints.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Piece<'a> {
    /// A [`Document`] or why there is none, as JSON.
    Words,
    /// The bytes of a picture inside the file.
    Entry(&'a str),
    /// The file is a picture: a PNG or JPEG of it.
    Shown,
    /// The same for an agent, and nothing when it can open the file itself.
    Copy,
}

fn whole(file: &Path) -> Result<Vec<u8>, Unreadable> {
    let small = std::fs::metadata(file).is_ok_and(|it| it.len() <= MAX_FILE);
    if !small {
        return Err(Unreadable::TooLarge);
    }
    std::fs::read(file).map_err(|_| Unreadable::Damaged)
}

fn words(file: &Path, name: &str) -> Result<Document, Unreadable> {
    let mut head = Vec::new();
    let open = std::fs::File::open(file).map_err(|_| Unreadable::Damaged)?;
    let _ = open.take(16).read_to_end(&mut head);
    // These are looked into where they are, however large.
    if head.starts_with(b"SQLite format 3\0") {
        data::sqlite(file)
    } else if head.starts_with(b"PAR1") {
        data::parquet(file)
    } else {
        parse(&whole(file)?, name)
    }
}

/// Reads a file, in the process that [`apart`] starts.
///
/// # Errors
/// Returns why a picture cannot be shown.
pub fn extract(file: &Path, piece: Piece<'_>) -> Result<Vec<u8>, Unreadable> {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    match piece {
        Piece::Entry(entry) => picture(&whole(file)?, &name, entry),
        Piece::Shown => pictures::made(&whole(file)?, &name, false),
        Piece::Copy => pictures::made(&whole(file)?, &name, true),
        Piece::Words => {
            let read = words(file, &name).map(|it| it.cut(MAX_TEXT));
            let read = read.map_err(|error| error.to_string());
            serde_json::to_vec(&read).map_err(|_| Unreadable::Damaged)
        }
    }
}

/// [`extract`] in a process of its own. What it cannot do it says on the last line of its errors.
async fn apart(file: &Path, piece: Piece<'_>) -> Result<Vec<u8>, String> {
    if cfg!(test) {
        return extract(file, piece).map_err(|why| why.to_string());
    }
    let damaged = || Unreadable::Damaged.to_string();
    let me = std::env::current_exe().map_err(|_| damaged())?;
    let mut command = noyce_platform::executables::background_command(me);
    command.arg("read-document").arg(file);
    match piece {
        Piece::Words => {}
        Piece::Entry(entry) => drop(command.arg(format!("--entry={entry}"))),
        Piece::Shown => drop(command.arg("--shown")),
        Piece::Copy => drop(command.arg("--copy")),
    }
    let mut command = tokio::process::Command::from(command);
    command.stdin(Stdio::null()).kill_on_drop(true);
    let out = tokio::time::timeout(PATIENCE, command.output()).await;
    let out = out.map_err(|_| Unreadable::Slow.to_string())?;
    let out = out.map_err(|_| damaged())?;
    if out.status.success() {
        return Ok(out.stdout);
    }
    let said = String::from_utf8_lossy(&out.stderr);
    let why = said.lines().find_map(|it| it.split_once(CANNOT));
    Err(why.map_or_else(damaged, |it| it.1.to_owned()))
}

/// Said before the reason a picture cannot be shown, by the process that reads files.
pub const CANNOT: &str = "Cannot read this file: ";

/// What `file` says, or why that cannot be read.
pub(crate) async fn read(file: &Path) -> Result<Document, String> {
    let read = apart(file, Piece::Words).await?;
    let read = serde_json::from_slice::<Result<Document, String>>(&read);
    read.unwrap_or_else(|_| Err(Unreadable::Damaged.to_string()))
}

/// The picture in `file` as an agent can open it, with its MIME type.
pub(crate) async fn picture_for_agents(file: &Path) -> Result<(Vec<u8>, &'static str), String> {
    let own = classify(&file.to_string_lossy(), b"").mime_type;
    match apart(file, Piece::Copy).await {
        Ok(copy) if !copy.is_empty() => {
            let kind = pictures::mime_type(&copy).unwrap_or(own);
            Ok((copy, kind))
        }
        Err(why) if !agents_open(own) => Err(why),
        _ => {
            let bytes = tokio::fs::read(file).await;
            Ok((bytes.map_err(|_| Unreadable::Damaged.to_string())?, own))
        }
    }
}

/// Whether Noyce reads files of this name for agents.
pub(crate) fn reads(name: &str) -> bool {
    use PreviewKind::{Document, Pdf, Svg};
    let page = matches!(&*end_of(name), "html" | "htm");
    page || matches!(classify(name, b"").kind, Document | Pdf | Svg)
}

/// Text for an agent. Nothing that looks like a password or key stays in it, as in everything
/// Noyce keeps.
fn clean(text: String) -> String {
    let clean = noyce_core::redact::redact_chat_content(&text);
    if clean == text {
        text
    } else {
        format!("{clean}\nNote: what looks like a password or key is <REDACTED> here.\n")
    }
}

/// What Noyce makes of an attachment for the agent, each with what is added to the file's name.
pub(crate) type Made = Vec<(&'static str, Vec<u8>)>;

/// The words of `file`, called `name`, and a copy of a picture, where an agent cannot get them
/// from the file itself. One that cannot be read says why.
pub(crate) async fn made(file: &Path, name: &str) -> Made {
    let mut out = Made::new();
    let cannot = |why: &str| format!("# {name}\n\nNoyce could not read this file. {why}\n");
    let kind = classify(name, b"");
    if matches!(kind.kind, PreviewKind::Image | PreviewKind::Svg) {
        match apart(file, Piece::Copy).await {
            Ok(copy) if copy.is_empty() => {}
            Ok(copy) => {
                let jpeg = pictures::mime_type(&copy) == Some("image/jpeg");
                out.push((if jpeg { ".noyce.jpg" } else { ".noyce.png" }, copy));
            }
            // The others an agent opens itself.
            Err(why) if !agents_open(kind.mime_type) && !reads(name) => {
                out.push((TEXT_SUFFIX, cannot(&why).into_bytes()));
            }
            Err(_) => {}
        }
    }
    if reads(name) {
        let text = match read(file).await {
            Ok(document) => document.text(name),
            Err(why) => cannot(&why),
        };
        out.push((TEXT_SUFFIX, clean(text).into_bytes()));
    } else if !kind.is_inline_binary()
        && let Ok(bytes) = tokio::fs::read(file).await
        && let (text, Some(encoding)) = text::decode(&bytes)
    {
        let note = format!(
            "# {name}\n\nThis file is in {encoding}, not UTF-8. This is its text:\n\n{text}"
        );
        out.push((TEXT_SUFFIX, clean(note).into_bytes()));
    }
    out
}

/// Writes what Noyce makes of an attachment beside it and returns the ends of their names.
pub(crate) async fn save_made(file: &Path) -> Vec<&'static str> {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let mut saved = Vec::new();
    for (end, bytes) in made(file, &name).await {
        let mut path = file.as_os_str().to_owned();
        path.push(end);
        if tokio::fs::write(PathBuf::from(path), bytes).await.is_ok() {
            saved.push(end);
        }
    }
    saved
}

/// Says in the answer to an upload where the agent finds the words and the picture.
pub(crate) fn name_made(reply: &mut Value, made: &[String]) {
    for path in made {
        let what = if path.ends_with(TEXT_SUFFIX) {
            "text_path"
        } else {
            "picture_path"
        };
        reply[what] = json!(path);
    }
}

/// Keeps bytes from another machine in a file of their own until they are read. `name` says what
/// kind of file they are.
pub(crate) async fn keep(bytes: Vec<u8>, name: &str) -> Option<tempfile::NamedTempFile> {
    let end = format!(".{}", end_of(name));
    let kept = tokio::task::spawn_blocking(move || {
        let mut file = tempfile::Builder::new().suffix(&end).tempfile()?;
        std::io::Write::write_all(&mut file, &bytes)?;
        Ok::<_, std::io::Error>(file)
    });
    kept.await.ok()?.ok()
}

/// What part of a long text the console asks for.
pub(crate) fn window_ask(request: &Value) -> text::Ask {
    text::Ask {
        from: request["from"].as_u64().unwrap_or(1).max(1),
        find: request["find"].as_str().unwrap_or_default().to_owned(),
    }
}

/// Answers `read_document` for the console: a piece of the document (`part`, `from`), the picture
/// `picture` in it (the file itself when that is empty), or with `text` some lines of a long text
/// (`from`), those with the words `find`.
pub(crate) async fn reply(file: &Path, request: &Value) -> Value {
    let fail = |why: String| json!({"type": "error", "message": why});
    if request["text"] == true {
        let (file, ask) = (file.to_owned(), window_ask(request));
        let window =
            tokio::task::spawn_blocking(move || text::window(std::fs::File::open(file)?, &ask));
        return match window.await {
            Ok(Ok(window)) => json!({"type": "document", "window": window}),
            _ => fail("Noyce could not read this file. Check that it is still there.".to_owned()),
        };
    }
    if let Some(entry) = request["picture"].as_str() {
        let kind = classify(entry, b"").kind;
        let piece = match kind {
            _ if entry.is_empty() => Piece::Shown,
            PreviewKind::Image | PreviewKind::Svg => Piece::Entry(entry),
            _ => return fail("Noyce cannot show this kind of picture.".to_owned()),
        };
        return match apart(file, piece).await {
            Ok(bytes) => {
                let kind = pictures::mime_type(&bytes).unwrap_or("image/svg+xml");
                let data = encode_base64(&bytes);
                json!({"type": "document", "picture": format!("data:{kind};base64,{data}")})
            }
            Err(why) => fail(why),
        };
    }
    let number = |key: &str| usize::try_from(request[key].as_u64()?).ok();
    let view = View {
        part: number("part"),
        from: number("from").unwrap_or(0),
        rows: VIEW_ROWS,
        bytes: VIEW_BYTES,
    };
    match read(file).await {
        Ok(document) => json!({"type": "document", "document": document.view(view)}),
        Err(why) => fail(why),
    }
}

#[cfg(test)]
pub(crate) mod tests;

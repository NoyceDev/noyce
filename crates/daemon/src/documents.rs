//! Reads what people attach and open: PDF, Office files, notebooks, data files and pictures.
//!
//! One way for every format: a file goes in, a [`Document`] comes out ([`extract`]). An attachment
//! gets its text beside it for the agent ([`made`]) and the console asks for the same
//! structure to draw ([`reply`]). A picture agents cannot open gets a copy they can. A parser gets
//! bytes and returns a `Document`; it reads no other file, runs nothing in the file and fetches
//! nothing. What is inside an archive or attached to an email is opened the same way, one at a time.
//!
//! Files come from strangers and a release build ends at a panic, so they are parsed only in a
//! process of their own (`noyce read-document`), which is given up on when it takes too long.

mod archive;
mod cfb_file;
mod csv;
mod data;
mod design;
mod docx;
mod epub;
mod html;
mod iwork;
mod legacy;
mod mail;
mod notebook;
mod odf;
mod other;
mod package;
mod pdf;
mod pictures;
mod pptx;
mod rtf;
mod scan;
mod sheets;
pub(crate) mod text;
mod xlsx;

use noyce_core::document::{Document, Part, View};
use noyce_core::file_preview::{PreviewKind, agents_open, classify, encode_base64};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Longest a file is read: a scan takes a while.
const PATIENCE: Duration = Duration::from_secs(90);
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
    /// Older than Word 97.
    #[error(
        "It is in a format from before Office 97. Open it in its own app and save it as docx, pptx or xlsx."
    )]
    Old,
    /// A limit was reached.
    #[error("It is larger than what Noyce reads. Split it, or open it in its own app.")]
    TooLarge,
    /// Packed with a method Noyce does not have.
    #[error("It is packed in a way that Noyce does not open. Unpack it with its own app.")]
    Packed,
    /// A picture that only a tool this computer does not have can open.
    #[error(
        "Nothing on this computer opens HEIC, HEIF and AVIF pictures. {}",
        noyce_platform::pictures::HOW_TO_OPEN
    )]
    NoTool,
    /// Words in a picture that nothing on this computer reads.
    #[error(
        "Nothing on this computer reads the words in pictures. {}",
        noyce_platform::ocr::HOW_TO_READ
    )]
    NoReader,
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
    let end = end_of(name);
    match &*end {
        "eml" | "mht" | "mhtml" => return mail::read(bytes),
        "ipynb" => return notebook::read(bytes),
        "csv" | "tsv" => return csv::read(bytes),
        "svg" => return pictures::words(bytes),
        "drawio" | "dio" => return design::read_drawing(bytes),
        "fig" | "sketch" | "psd" | "psb" => return design::read(bytes, &end),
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
    if cfb_file::is(bytes) {
        if mail::is_msg(bytes) {
            return mail::read(bytes);
        }
        let wide: Vec<u8> = "EncryptedPackage".bytes().flat_map(|it| [it, 0]).collect();
        let locked = bytes.windows(wide.len()).any(|it| it == wide);
        if locked {
            return Err(Unreadable::Locked);
        }
        return legacy::read(bytes);
    }
    if rtf::is(bytes) {
        return rtf::read(bytes);
    }
    let head = &bytes[..bytes.len().min(1024)];
    if head.windows(5).any(|it| it == b"%PDF-") {
        return pdf::read(bytes);
    }
    if archive::is_archive(bytes) || (bytes.starts_with(b"PK") && !is_office(&end)) {
        return archive::list(bytes, name);
    }
    if !bytes.starts_with(b"PK") {
        return other::read(bytes, name);
    }
    let mut package = package::Package::open(bytes)?;
    match &*end {
        "odt" | "odp" => return odf::read(&mut package),
        "ods" if odf::is_locked(&mut package)? => return Err(Unreadable::Locked),
        "ods" | "xlsb" => return sheets::read(bytes),
        "epub" => return epub::read(&mut package),
        "pages" | "numbers" | "key" => return iwork::read(&mut package),
        _ => {}
    }
    let main = package.main()?.ok_or(Unreadable::Damaged)?;
    match main.split('/').next() {
        Some("word") => docx::read(&mut package, &main),
        Some("ppt") => pptx::read(&mut package, &main),
        Some("xl") => xlsx::read(&mut package, &main),
        _ => Err(Unreadable::Damaged),
    }
}

/// Zip files that are read as one document.
fn is_office(end: &str) -> bool {
    matches!(
        end,
        "docx"
            | "pptx"
            | "xlsx"
            | "xlsb"
            | "odt"
            | "ods"
            | "odp"
            | "epub"
            | "pages"
            | "numbers"
            | "key"
    )
}

/// The file `entry` inside an archive or attached to an email, with its name.
fn inside(bytes: &[u8], name: &str, entry: &str) -> Result<(Vec<u8>, String), Unreadable> {
    let mail = matches!(&*end_of(name), "eml" | "mht" | "mhtml") || mail::is_msg(bytes);
    if mail {
        return mail::entry(bytes, entry);
    }
    Ok((archive::entry(bytes, entry)?, entry.to_owned()))
}

/// The picture `entry` inside a file.
fn picture(bytes: &[u8], name: &str, entry: &str) -> Result<Vec<u8>, Unreadable> {
    let picture = if end_of(name) == "ipynb" {
        notebook::picture(bytes, entry)?
    } else if entry.parse::<usize>().is_ok() {
        mail::entry(bytes, entry)?.0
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
    let open = || std::fs::File::open(file).map_err(|_| Unreadable::Damaged);
    let _ = open()?.take(16).read_to_end(&mut head);
    // These are looked into where they are, however large.
    if head.starts_with(b"SQLite format 3\0") {
        data::sqlite(file)
    } else if head.starts_with(b"PAR1") {
        data::parquet(file)
    } else {
        match whole(file) {
            // What it is can be said of a file of any size.
            Err(Unreadable::TooLarge) if classify(name, &head).kind == PreviewKind::Binary => {
                other::about(open()?)
            }
            bytes => parse(&bytes?, name),
        }
    }
}

/// Most files that are inside each other.
const DEEPEST: usize = 5;

/// Reads a file, in the process that [`apart`] starts.
///
/// # Errors
/// Returns why a picture cannot be shown.
pub fn extract(file: &Path, within: &[String], piece: Piece<'_>) -> Result<Vec<u8>, Unreadable> {
    take(file, within, piece, false)
}

/// [`extract`]; `kept` for a file out of another one.
fn take(
    file: &Path,
    within: &[String],
    piece: Piece<'_>,
    kept: bool,
) -> Result<Vec<u8>, Unreadable> {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    if let Some((first, more)) = within.split_first() {
        if more.len() >= DEEPEST {
            return Err(Unreadable::TooLarge);
        }
        let (mut bytes, mut name) = inside(&whole(file)?, &name, first)?;
        for entry in more {
            (bytes, name) = inside(&bytes, &name, entry)?;
        }
        // Some formats are read from a file.
        let file = Kept::new(&bytes, &name).map_err(|_| Unreadable::Damaged)?;
        return take(file.path(), &[], piece, true);
    }
    match piece {
        Piece::Entry(entry) => picture(&whole(file)?, &name, entry),
        Piece::Shown => pictures::made(&whole(file)?, &name, false),
        Piece::Copy => pictures::made(&whole(file)?, &name, true),
        Piece::Words => {
            // The words in a picture take a while, so only somebody who opens it for them waits;
            // one inside another file is shown.
            let picture = !kept && classify(&name, b"").kind == PreviewKind::Image;
            let read = if picture {
                whole(file).and_then(|it| pictures::read(&it))
            } else {
                words(file, &name)
            };
            let read = read.map(|it| it.cut(MAX_TEXT));
            let read = read.map_err(|error| error.to_string());
            serde_json::to_vec(&read).map_err(|_| Unreadable::Damaged)
        }
    }
}

/// [`extract`] in a process of its own. What it cannot do it says on the last line of its errors.
async fn apart(file: &Path, within: &[String], piece: Piece<'_>) -> Result<Vec<u8>, String> {
    if cfg!(test) {
        return extract(file, within, piece).map_err(|why| why.to_string());
    }
    let damaged = || Unreadable::Damaged.to_string();
    let me = noyce_platform::executables::own_program().map_err(|error| error.to_string())?;
    let mut command = noyce_platform::executables::background_command(me);
    command.arg("read-document").arg(file);
    command.args(within.iter().map(|it| format!("--in={it}")));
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
    read_inside(file, &[]).await
}

/// The same of a file inside it.
async fn read_inside(file: &Path, within: &[String]) -> Result<Document, String> {
    if let Some(read) = remembered(file, within).await {
        return Ok(read);
    }
    let started = Instant::now();
    let read = apart(file, within, Piece::Words).await?;
    let read = serde_json::from_slice::<Result<Document, String>>(&read);
    let read = read.unwrap_or_else(|_| Err(Unreadable::Damaged.to_string()))?;
    if started.elapsed() > SLOW
        && let Some(key) = key(file, within).await
    {
        let mut slow = SLOW_ONES.lock().unwrap_or_else(PoisonError::into_inner);
        slow.truncate(REMEMBERED - 1);
        slow.push_front((key, read.clone()));
    }
    Ok(read)
}

/// A file that takes longer than this, such as a scan, is not read again for its next page.
const SLOW: Duration = Duration::from_secs(1);
/// How many of those are kept, in memory only.
const REMEMBERED: usize = 4;
/// What is in a file and what was asked of it.
type Key = (Vec<u8>, String, Vec<String>);
static SLOW_ONES: Mutex<VecDeque<(Key, Document)>> = Mutex::new(VecDeque::new());

async fn key(file: &Path, within: &[String]) -> Option<Key> {
    let name = file.file_name()?.to_string_lossy().into_owned();
    let path = file.to_owned();
    // By what is in it: a file from another machine is a new one here every time.
    let bytes = tokio::task::spawn_blocking(move || whole(&path))
        .await
        .ok()?
        .ok()?;
    let hash = <sha2::Sha256 as sha2::Digest>::digest(&bytes).to_vec();
    Some((hash, name, within.to_vec()))
}

async fn remembered(file: &Path, within: &[String]) -> Option<Document> {
    if SLOW_ONES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .is_empty()
    {
        return None;
    }
    let key = key(file, within).await?;
    let slow = SLOW_ONES.lock().unwrap_or_else(PoisonError::into_inner);
    Some(slow.iter().find(|it| it.0 == key)?.1.clone())
}

/// The picture in `file` as an agent can open it, with its MIME type.
pub(crate) async fn picture_for_agents(file: &Path) -> Result<(Vec<u8>, &'static str), String> {
    let own = classify(&file.to_string_lossy(), b"").mime_type;
    match apart(file, &[], Piece::Copy).await {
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

/// Whether agents get the words of a file: `kind` is what it is shown as.
fn reads(name: &str, kind: PreviewKind) -> bool {
    use PreviewKind::{Binary, Document, Pdf, Svg};
    let page = matches!(&*end_of(name), "html" | "htm");
    page || matches!(kind, Binary | Document | Pdf | Svg)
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
    let mut head = Vec::new();
    if let Ok(open) = std::fs::File::open(file) {
        let _ = open.take(8 * 1024).read_to_end(&mut head);
    }
    let kind = classify(name, &head);
    let design = matches!(&*end_of(name), "psd" | "psb" | "sketch" | "fig");
    if design || matches!(kind.kind, PreviewKind::Image | PreviewKind::Svg) {
        match apart(file, &[], Piece::Copy).await {
            Ok(copy) if copy.is_empty() => {}
            Ok(copy) => {
                let jpeg = pictures::mime_type(&copy) == Some("image/jpeg");
                out.push((if jpeg { ".noyce.jpg" } else { ".noyce.png" }, copy));
            }
            // The others an agent opens itself.
            Err(why) if !agents_open(kind.mime_type) && !reads(name, kind.kind) => {
                out.push((TEXT_SUFFIX, cannot(&why).into_bytes()));
            }
            Err(_) => {}
        }
    }
    if reads(name, kind.kind) {
        let text = match read(file).await {
            Ok(document) => document.text(name) + &files_inside(file, name, &document).await,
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

/// Most files attached to an email whose words are added to its text.
const WITH_MAIL: usize = 20;

/// For an agent: the words of the files attached to an email, and how to get at one file in an
/// archive.
async fn files_inside(file: &Path, name: &str, document: &Document) -> String {
    use noyce_core::document::Body::File;
    let blocks = document.parts.iter().flat_map(|it| &it.blocks);
    let mut files = blocks.filter_map(|it| match &it.body {
        File { name, entry, .. } => Some((name, entry)),
        _ => None,
    });
    if !matches!(&*end_of(name), "eml" | "msg" | "mht" | "mhtml") {
        let one = files.next().map(|_| "\nNothing was unpacked. To read one file without unpacking the others, print it, for example with `tar -xOf ARCHIVE NAME`, or `unzip -p ARCHIVE NAME` for a zip.\n");
        return one.unwrap_or_default().to_owned();
    }
    let mut out = String::new();
    for (name, entry) in files.take(WITH_MAIL) {
        let said = match read_inside(file, std::slice::from_ref(entry)).await {
            Ok(it) => it.text(name),
            Err(why) => format!("# {name}\n\nNoyce could not read this file. {why}\n"),
        };
        out.push_str("\n---\n\nAttached to this email:\n\n");
        out.push_str(&said);
        if out.len() > MAX_TEXT {
            out.push_str("\nThe other attached files are left out here.\n");
            break;
        }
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

/// Bytes in a file of their own, in a folder that goes when this does. Its name is the last part
/// of the one it had, so nothing gets out of the folder, and people read it in what is shown.
pub(crate) struct Kept {
    _folder: tempfile::TempDir,
    path: PathBuf,
}

impl Kept {
    fn new(bytes: &[u8], name: &str) -> std::io::Result<Self> {
        let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
        let keep = |it: char| it.is_alphanumeric() || matches!(it, '.' | '-' | '_' | ' ');
        let last: Vec<char> = last
            .chars()
            .map(|it| if keep(it) { it } else { '_' })
            .collect();
        // Its end says what kind of file it is.
        let last: String = last[last.len().saturating_sub(60)..].iter().collect();
        let folder = tempfile::tempdir()?;
        let path = folder.path().join(format!(
            "{}{last}",
            if last.starts_with('.') || last.is_empty() {
                "file"
            } else {
                ""
            }
        ));
        std::fs::write(&path, bytes)?;
        Ok(Self {
            _folder: folder,
            path,
        })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

/// Keeps bytes from another machine until they are read.
pub(crate) async fn keep(bytes: Vec<u8>, name: &str) -> Option<Kept> {
    let name = name.to_owned();
    let kept = tokio::task::spawn_blocking(move || Kept::new(&bytes, &name));
    kept.await.ok()?.ok()
}

pub(crate) fn text_path(file: &Path) -> PathBuf {
    let mut path = file.as_os_str().to_owned();
    path.push(TEXT_SUFFIX);
    PathBuf::from(path)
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
    let within = request["inside"].as_array();
    let within = within.map(|it| it.iter().filter_map(Value::as_str).map(str::to_owned));
    let within: Vec<_> = within.into_iter().flatten().collect();
    if let Some(entry) = request["picture"].as_str() {
        let piece = match &*end_of(entry) {
            _ if entry.is_empty() => Piece::Shown,
            "emf" | "wmf" | "emz" | "wmz" => {
                return fail("Noyce cannot show this kind of picture.".to_owned());
            }
            _ => Piece::Entry(entry),
        };
        return match apart(file, &within, piece).await {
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
    match read_inside(file, &within).await {
        Ok(document) => json!({"type": "document", "document": document.view(view)}),
        Err(why) => fail(why),
    }
}

#[cfg(test)]
pub(crate) mod tests;

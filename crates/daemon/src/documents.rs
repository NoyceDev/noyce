//! Reads what people attach and open: PDF, Word, PowerPoint and Excel.
//!
//! One way for every format: a file goes in, a [`Document`] comes out ([`extract`]). An attachment
//! gets its text beside it for the agent ([`save_text`]) and the console asks for the same
//! structure to draw ([`reply`]). A parser gets bytes and returns a `Document`; it reads no other
//! file, starts nothing and fetches nothing.
//!
//! Files come from strangers and a release build ends at a panic, so they are parsed only in a
//! process of their own (`noyce read-document`), which is given up on when it takes too long.

mod docx;
mod package;
mod pdf;
mod pptx;
mod xlsx;

use noyce_core::document::{Document, View};
use noyce_core::file_preview::{PreviewKind, classify, encode_base64};
use serde_json::{Value, json};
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
    #[error("It is not a PDF, Word, PowerPoint or Excel file.")]
    Unknown,
    /// Reading it took too long.
    #[error("Reading it took too long, so Noyce stopped. Split it, or open it in its own app.")]
    Slow,
}

/// Parses a file by what is in it, whatever it is called.
fn parse(bytes: &[u8]) -> Result<Document, Unreadable> {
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
fn picture(bytes: &[u8], entry: &str) -> Result<Vec<u8>, Unreadable> {
    let mut package = package::Package::open(bytes)?;
    package
        .bytes(entry, MAX_PICTURE)?
        .ok_or(Unreadable::Damaged)
}

/// What `noyce read-document` prints: a [`Document`] or why there is none as JSON, or the bytes of
/// the picture `entry` inside the file.
///
/// # Errors
/// Returns why the picture cannot be read.
pub fn extract(file: &Path, entry: Option<&str>) -> Result<Vec<u8>, Unreadable> {
    let small = std::fs::metadata(file).is_ok_and(|it| it.len() <= MAX_FILE);
    let bytes = if small {
        std::fs::read(file).map_err(|_| Unreadable::Damaged)
    } else {
        Err(Unreadable::TooLarge)
    };
    if let Some(entry) = entry {
        return picture(&bytes?, entry);
    }
    let read = bytes.and_then(|it| parse(&it)).map(|it| it.cut(MAX_TEXT));
    let read = read.map_err(|error| error.to_string());
    serde_json::to_vec(&read).map_err(|_| Unreadable::Damaged)
}

/// [`extract`] in a process of its own.
async fn apart(file: &Path, entry: Option<&str>) -> Result<Vec<u8>, Unreadable> {
    if cfg!(test) {
        return extract(file, entry);
    }
    let me = std::env::current_exe().map_err(|_| Unreadable::Damaged)?;
    let mut command = noyce_platform::executables::background_command(me);
    command.arg("read-document").arg(file).args(entry);
    let mut command = tokio::process::Command::from(command);
    command.stdin(Stdio::null()).kill_on_drop(true);
    let out = tokio::time::timeout(PATIENCE, command.output()).await;
    let out = out.map_err(|_| Unreadable::Slow)?;
    let out = out.ok().filter(|out| out.status.success());
    out.map(|out| out.stdout).ok_or(Unreadable::Damaged)
}

/// What `file` says, or why that cannot be read.
pub(crate) async fn read(file: &Path) -> Result<Document, String> {
    let read = apart(file, None).await.map_err(|error| error.to_string())?;
    let read = serde_json::from_slice::<Result<Document, String>>(&read);
    read.unwrap_or_else(|_| Err(Unreadable::Damaged.to_string()))
}

/// Whether Noyce reads files of this name for agents.
pub(crate) fn reads(name: &str) -> bool {
    matches!(
        classify(name, b"").kind,
        PreviewKind::Pdf | PreviewKind::Document
    )
}

/// The text of `file` for an agent, called `name`. Nothing that looks like a password or key stays
/// in it, as in everything Noyce keeps. One that cannot be read says why.
pub(crate) async fn text(file: &Path, name: &str) -> String {
    let text = match read(file).await {
        Ok(document) => document.text(name),
        Err(why) => format!("# {name}\n\nNoyce could not read this file. {why}\n"),
    };
    let clean = noyce_core::redact::redact_chat_content(&text);
    if clean == text {
        text
    } else {
        format!("{clean}\nNote: what looks like a password or key is <REDACTED> here.\n")
    }
}

/// Writes the text of an attachment beside it. False when there is nothing to write: the agent
/// then has the file alone.
pub(crate) async fn save_text(file: &Path) -> bool {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    if !reads(&name) {
        return false;
    }
    let text = text(file, &name).await;
    tokio::fs::write(text_path(file), text).await.is_ok()
}

/// Keeps bytes from another machine in a file of their own until they are read.
pub(crate) async fn keep(bytes: Vec<u8>) -> Option<tempfile::NamedTempFile> {
    let kept = tokio::task::spawn_blocking(move || {
        let mut file = tempfile::NamedTempFile::new()?;
        std::io::Write::write_all(&mut file, &bytes)?;
        Ok::<_, std::io::Error>(file)
    });
    kept.await.ok()?.ok()
}

pub(crate) fn text_path(file: &Path) -> PathBuf {
    let mut path = file.as_os_str().to_owned();
    path.push(TEXT_SUFFIX);
    PathBuf::from(path)
}

/// Answers `read_document` for the console: a piece of the document (`part`, `from`), or the
/// picture `picture` in it.
pub(crate) async fn reply(file: &Path, request: &Value) -> Value {
    let fail = |why: String| json!({"type": "error", "message": why});
    if let Some(entry) = request["picture"].as_str() {
        let policy = classify(entry, b"");
        if !matches!(policy.kind, PreviewKind::Image | PreviewKind::Svg) {
            return fail("Noyce cannot show this kind of picture.".to_owned());
        }
        return match apart(file, Some(entry)).await {
            Ok(bytes) => {
                let data = encode_base64(&bytes);
                json!({"type": "document", "picture": format!("data:{};base64,{data}", policy.mime_type)})
            }
            Err(why) => fail(why.to_string()),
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

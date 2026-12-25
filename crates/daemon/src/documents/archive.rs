//! Archives: zip, tar, tar.gz, gz and 7z. What is in one is listed, and one file at a time is
//! unpacked, in memory only. Nothing is ever written to the disk under a name from the archive,
//! so a name like `../../x` leads nowhere, and how much is unpacked has a limit.

use super::package::Package;
use super::{MAX_FILE, Unreadable};
use noyce_core::document::{Body, Document, Part, bytes_said, clip, counted, plain};
use std::io::{Cursor, Read};

/// Most files that are listed.
const LISTED: usize = 5_000;
/// Most bytes that are unpacked to find out what a `tar.gz` holds.
const UNPACKED: u64 = 256 * 1024 * 1024;
const BLOCK: usize = 512;

struct Item {
    name: String,
    size: u64,
    locked: bool,
}

pub(super) fn is_gzip(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0x1f, 0x8b, 8])
}

pub(super) fn is_7z(bytes: &[u8]) -> bool {
    bytes.starts_with(b"7z\xbc\xaf\x27\x1c")
}

/// Whether these bytes start a tar: the sum of its first header is right.
pub(super) fn is_tar(bytes: &[u8]) -> bool {
    bytes.get(..BLOCK).is_some_and(|it| {
        let sum = |(at, byte): (usize, &u8)| {
            let own = (148..156).contains(&at);
            u64::from(if own { b' ' } else { *byte })
        };
        it[0] != 0 && octal(&it[148..156]) == it.iter().enumerate().map(sum).sum::<u64>()
    })
}

/// A number in a tar header: octal digits, or bytes when the first bit is set.
fn octal(field: &[u8]) -> u64 {
    if field[0] & 0x80 != 0 {
        let first = u64::from(field[0] & 0x7f);
        return field[1..].iter().fold(first, |sum, it| {
            sum.saturating_mul(256).saturating_add(u64::from(*it))
        });
    }
    let digits = field.iter().filter(|it| (b'0'..=b'7').contains(it));
    digits.fold(0, |sum, it| {
        sum.saturating_mul(8).saturating_add(u64::from(it - b'0'))
    })
}

fn until_zero(field: &[u8]) -> String {
    let end = field.iter().position(|it| *it == 0);
    String::from_utf8_lossy(&field[..end.unwrap_or(field.len())]).into_owned()
}

/// Goes through a tar and gives `each` the files in it, until it says to stop. False when the end
/// of the tar is missing.
fn tar(mut from: impl Read, mut each: impl FnMut(&str, u64, &mut dyn Read) -> bool) -> bool {
    let mut long = None;
    let mut head = [0; BLOCK];
    loop {
        if from.read_exact(&mut head).is_err() {
            return false;
        }
        if head[0] == 0 {
            return true;
        }
        if !is_tar(&head) {
            return false;
        }
        let size = octal(&head[124..136]);
        let mut data = from.by_ref().take(size);
        match head[156] {
            // The name of the next file, when it is too long for its header.
            b'L' | b'x' => {
                let mut text = Vec::new();
                let _ = data.by_ref().take(64 * 1024).read_to_end(&mut text);
                if head[156] == b'L' {
                    long = Some(until_zero(&text));
                } else {
                    let text = String::from_utf8_lossy(&text);
                    let path = text.lines().find_map(|it| it.split_once(" path="));
                    long = path.map(|it| it.1.to_owned()).or(long);
                }
            }
            0 | b'0' | b'7' => {
                let folder = until_zero(&head[345..500]);
                let short = until_zero(&head[..100]);
                let ustar = &head[257..262] == b"ustar" && !folder.is_empty();
                let short = if ustar {
                    format!("{folder}/{short}")
                } else {
                    short
                };
                if !each(&long.take().unwrap_or(short), size, &mut data) {
                    return true;
                }
            }
            _ => long = None,
        }
        let fill = (BLOCK as u64 - size % BLOCK as u64) % BLOCK as u64;
        let left = data.limit() + fill;
        let skipped = std::io::copy(&mut from.by_ref().take(left), &mut std::io::sink());
        if skipped.ok() != Some(left) {
            return false;
        }
    }
}

/// The unpacked bytes of a gzip file, up to a limit.
fn unzipped(bytes: &[u8]) -> impl Read {
    flate2::read::MultiGzDecoder::new(bytes).take(UNPACKED)
}

fn holds_tar(gzip: &[u8]) -> bool {
    let mut head = Vec::new();
    let _ = unzipped(gzip).take(BLOCK as u64).read_to_end(&mut head);
    is_tar(&head)
}

/// What a `name.gz` with one file in it is called inside.
fn unzipped_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let stem = base
        .strip_suffix(".gz")
        .or_else(|| base.strip_suffix(".GZ"));
    stem.filter(|it| !it.is_empty())
        .unwrap_or("file")
        .to_owned()
}

fn seven(bytes: &[u8]) -> Result<sevenz_rust2::ArchiveReader<Cursor<&[u8]>>, Unreadable> {
    use sevenz_rust2::Error;
    let open =
        sevenz_rust2::ArchiveReader::new(Cursor::new(bytes), sevenz_rust2::Password::empty());
    open.map_err(|error| match error {
        Error::PasswordRequired | Error::MaybeBadPassword(_) => Unreadable::Locked,
        Error::UnsupportedCompressionMethod(_) | Error::ExternalUnsupported => Unreadable::Packed,
        _ => Unreadable::Damaged,
    })
}

/// Whether these bytes are an archive that [`list`] opens, other than a zip.
pub(super) fn is_archive(bytes: &[u8]) -> bool {
    is_gzip(bytes) || is_7z(bytes) || is_tar(bytes)
}

/// What is in an archive.
pub(super) fn list(bytes: &[u8], name: &str) -> Result<Document, Unreadable> {
    let mut items = Vec::new();
    let mut notes = Vec::new();
    let mut each = |name: &str, size, _: &mut dyn Read| {
        items.push(Item {
            name: name.to_owned(),
            size,
            locked: false,
        });
        items.len() <= super::package::MAX_ENTRIES
    };
    let mut whole = true;
    if is_7z(bytes) {
        for it in seven(bytes)?
            .archive()
            .files
            .iter()
            .filter(|it| !it.is_directory())
        {
            each(it.name(), it.size(), &mut std::io::empty());
        }
    } else if is_tar(bytes) {
        whole = tar(bytes, each);
    } else if is_gzip(bytes) && holds_tar(bytes) {
        whole = tar(unzipped(bytes), each);
    } else if is_gzip(bytes) {
        let size = std::io::copy(&mut unzipped(bytes), &mut std::io::sink());
        whole = size.is_ok();
        let size = size.unwrap_or_default();
        each(&unzipped_name(name), size, &mut std::io::empty());
    } else {
        for it in Package::open(bytes)?.entries {
            if !it.name.ends_with(['/', '\\']) {
                items.push(Item {
                    name: it.name,
                    size: it.size,
                    locked: it.locked,
                });
            }
        }
    }
    if !whole {
        notes.push("The end of this archive is missing or too far in to read, so there may be more files in it than these.".to_owned());
    }
    if items.iter().any(|it| it.locked) {
        notes.push(
            "Some files in it are protected with a password. Noyce shows their names only."
                .to_owned(),
        );
    }
    let (count, all) = (
        items.len(),
        items
            .iter()
            .fold(0_u64, |sum, it| sum.saturating_add(it.size)),
    );
    if count > LISTED {
        notes.push(format!(
            "Showing the first {} of {} files.",
            counted(LISTED as u64),
            counted(count as u64)
        ));
    }
    let files = if count == 1 { "file" } else { "files" };
    let sum = format!(
        "{} {files}, {} unpacked.",
        counted(count as u64),
        bytes_said(all)
    );
    let mut blocks = vec![Body::Text { text: plain(&sum) }.into()];
    blocks.extend(items.into_iter().take(LISTED).map(|it| {
        let locked = if it.locked { " (password)" } else { "" };
        Body::File {
            name: format!("{}{locked}", clip(&it.name)),
            entry: it.name,
            size: Some(it.size),
        }
        .into()
    }));
    Ok(Document {
        notes,
        parts: vec![Part {
            blocks,
            ..Part::default()
        }],
        ..Document::default()
    })
}

/// Reads one file, when it is not too large.
fn take(from: &mut dyn Read) -> Result<Vec<u8>, Unreadable> {
    let mut out = Vec::new();
    let read = from.take(MAX_FILE + 1).read_to_end(&mut out);
    if out.len() as u64 > MAX_FILE {
        return Err(Unreadable::TooLarge);
    }
    read.map_err(|_| Unreadable::Damaged)?;
    Ok(out)
}

/// The file called `entry` in an archive.
pub(super) fn entry(bytes: &[u8], entry: &str) -> Result<Vec<u8>, Unreadable> {
    let mut found = Err(Unreadable::Damaged);
    let mut each = |name: &str, _, data: &mut dyn Read| {
        if name == entry {
            found = take(data);
        }
        name != entry
    };
    if is_7z(bytes) {
        let read = seven(bytes)?.for_each_entries(|it, data| {
            let more = each(it.name(), it.size(), data);
            if more {
                // Files packed together come one after the other.
                std::io::copy(&mut data.take(UNPACKED), &mut std::io::sink())?;
            }
            Ok(more)
        });
        if read.is_err() && found.is_err() {
            return Err(Unreadable::Damaged);
        }
    } else if is_tar(bytes) {
        tar(bytes, each);
    } else if is_gzip(bytes) && holds_tar(bytes) {
        tar(unzipped(bytes), each);
    } else if is_gzip(bytes) {
        return take(&mut unzipped(bytes));
    } else {
        let mut package = Package::open(bytes)?;
        return package.bytes(entry, MAX_FILE)?.ok_or(Unreadable::Damaged);
    }
    found
}

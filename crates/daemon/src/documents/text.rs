//! Text in any encoding, and a window on text that is too long to load: some lines from anywhere
//! in it, or the lines that hold some words.

use chardetng::{EncodingDetector, Iso2022JpDetection, Utf8Detection};
use encoding_rs::{Encoding, UTF_8};
use noyce_core::document::counted;
use serde::Serialize;
use std::io::Read;
use std::time::{Duration, Instant};

/// Bytes the encoding is guessed from.
const HEAD: usize = 64 * 1024;
/// Lines in one window.
const LINES: usize = 1_000;
/// Characters of one line that are shown.
const LINE: usize = 4_000;
/// Characters in one window, in all: it has to fit on the way to a phone.
const WINDOW: usize = 400_000;
/// Lines one search finds before it says where to go on.
const FOUND: usize = 200;
/// Longest a file is gone through at once.
const PATIENCE: Duration = Duration::from_secs(15);

/// The encoding `head` is in: what its first bytes say, UTF-8, or the best guess.
fn encoding_of(head: &[u8]) -> &'static Encoding {
    if let Some((said, _)) = Encoding::for_bom(head) {
        return said;
    }
    match std::str::from_utf8(head) {
        // Cut in the middle of a letter.
        Err(error) if error.error_len().is_some() => {}
        _ => return UTF_8,
    }
    let mut detector = EncodingDetector::new(Iso2022JpDetection::Deny);
    detector.feed(head, false);
    detector.guess(None, Utf8Detection::Deny)
}

/// `bytes` as text, and the encoding they were in unless that is UTF-8.
pub(crate) fn decode(bytes: &[u8]) -> (String, Option<&'static str>) {
    let encoding = encoding_of(&bytes[..bytes.len().min(HEAD)]);
    let (text, encoding, _) = encoding.decode(bytes);
    let other = (encoding != UTF_8).then(|| encoding.name());
    (text.into_owned(), other)
}

/// A piece of a text, or what a search found in it.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub(crate) struct Window {
    /// The lines with their numbers, from 1.
    pub(crate) lines: Vec<(u64, String)>,
    /// How many lines there are; none when nobody counted to the end.
    pub(crate) total: Option<u64>,
    /// Where the next piece starts.
    pub(crate) next: Option<u64>,
}

/// What of a text to take.
#[derive(Debug, Clone, Default)]
pub(crate) struct Ask {
    /// The first line, from 1.
    pub(crate) from: u64,
    /// Only lines with these words, however they are written.
    pub(crate) find: String,
}

impl Window {
    /// Takes a line, unless the window is full.
    fn add(&mut self, number: u64, line: &str, left: &mut usize, most: usize) -> bool {
        let line = line.strip_suffix('\r').unwrap_or(line);
        let shown = match line.char_indices().nth(LINE) {
            Some((end, _)) => {
                let more = counted(line.len() as u64);
                format!("{} (cut here, this line has {more} bytes)", &line[..end])
            }
            None => line.to_owned(),
        };
        if self.lines.len() == most || (shown.len() > *left && !self.lines.is_empty()) {
            self.next.get_or_insert(number);
            return false;
        }
        *left = left.saturating_sub(shown.len());
        self.lines.push((number, shown));
        true
    }
}

/// Goes through `text` once without keeping more of it than the window.
pub(crate) fn window(mut text: impl Read, ask: &Ask) -> std::io::Result<Window> {
    let started = Instant::now();
    let find = ask.find.to_lowercase();
    let most = if find.is_empty() { LINES } else { FOUND };
    let mut head = Vec::new();
    text.by_ref().take(HEAD as u64).read_to_end(&mut head)?;
    let mut decoder = encoding_of(&head).new_decoder();
    let mut out = Window::default();
    let (mut left, mut number) = (WINDOW, 0);
    let mut line = String::new();
    let mut chunk = head;
    let mut full = false;
    let mut take = |line: &str, number: u64, out: &mut Window| {
        let wanted = number >= ask.from && line.to_lowercase().contains(&find);
        !wanted || out.add(number, line, &mut left, most)
    };
    loop {
        let last = chunk.is_empty();
        let mut piece =
            String::with_capacity(decoder.max_utf8_buffer_length(chunk.len()).unwrap_or(0));
        let _ = decoder.decode_to_string(&chunk, &mut piece, last);
        let mut rest = piece.as_str();
        while let Some((start, after)) = rest.split_once('\n') {
            number += 1;
            // Once it is full the lines are only counted.
            if !full {
                line.push_str(start);
                full = !take(&line, number, &mut out);
            }
            line.clear();
            rest = after;
        }
        // One line of gigabytes is not kept whole.
        if line.len() < 1024 * 1024 {
            line.push_str(rest);
        }
        if last {
            if !line.is_empty() {
                number += 1;
                if !full {
                    take(&line, number, &mut out);
                }
            }
            out.total = Some(number);
            return Ok(out);
        }
        if (full && !find.is_empty()) || started.elapsed() > PATIENCE {
            out.next.get_or_insert(number + 1);
            return Ok(out);
        }
        chunk.resize(256 * 1024, 0);
        let got = text.read(&mut chunk)?;
        chunk.truncate(got);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(from: u64, find: &str) -> Ask {
        let find = find.to_owned();
        Ask { from, find }
    }

    #[test]
    fn text_is_read_whatever_its_encoding() {
        assert_eq!(decode("Zo\u{eb}".as_bytes()), ("Zo\u{eb}".into(), None));
        assert_eq!(decode(b"\xef\xbb\xbfday").0, "day");
        assert_eq!(
            decode(b"\xff\xfed\0a\0y\0"),
            ("day".into(), Some("UTF-16LE"))
        );
        let (text, encoding) = decode(b"M\xfcnchen und K\xf6ln, sch\xf6ne Gr\xfc\xdfe");
        assert_eq!(
            (&*text, encoding),
            (
                "M\u{fc}nchen und K\u{f6}ln, sch\u{f6}ne Gr\u{fc}\u{df}e",
                Some("windows-1252")
            )
        );
        // Cut in the middle of a letter it is still UTF-8.
        assert_eq!(decode(&"caf\u{e9}".as_bytes()[..4]).1, None);
    }

    #[test]
    fn a_long_text_comes_in_pieces_and_is_searched() {
        let log: String = (1..=250_000)
            .map(|at| {
                format!(
                    "line {at} {}\r\n",
                    if at % 1000 == 0 { "ERROR" } else { "ok" }
                )
            })
            .collect();
        let first = window(log.as_bytes(), &ask(1, "")).unwrap();
        assert_eq!(
            (first.lines.len(), first.total, first.next),
            (1_000, Some(250_000), Some(1_001))
        );
        assert_eq!(first.lines[1], (2, "line 2 ok".to_owned()));
        let last = window(log.as_bytes(), &ask(249_999, "")).unwrap();
        assert_eq!((last.lines.len(), last.next), (2, None));
        let found = window(log.as_bytes(), &ask(1, "error")).unwrap();
        assert_eq!(
            (found.lines.len(), found.lines[0].0, found.next),
            (200, 1_000, Some(201_000))
        );
        let rest = window(log.as_bytes(), &ask(201_000, "error")).unwrap();
        assert_eq!(
            (rest.lines.len(), rest.next, rest.total),
            (50, None, Some(250_000))
        );
    }

    #[test]
    fn a_line_without_an_end_and_an_empty_text_do_no_harm() {
        let long = "x".repeat(3 * 1024 * 1024);
        let cut = window(long.as_bytes(), &ask(1, "")).unwrap();
        assert!(cut.lines[0].1.contains("cut here"));
        assert_eq!((cut.lines.len(), cut.total), (1, Some(1)));
        assert_eq!(window(&b""[..], &ask(1, "")).unwrap().total, Some(0));
        let wide: Vec<u8> = "\u{feff}one\ntwo"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!(
            window(&wide[..], &ask(2, "")).unwrap().lines,
            [(2, "two".to_owned())]
        );
    }
}

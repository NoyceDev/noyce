//! Cutting a picture to the part asked for, and reading the text in it with Tesseract when it
//! is installed. Nothing is written to disk.

use std::collections::BTreeMap;
use std::io::{Read as _, Write as _};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use noyce_core::desktop::Rect;

use crate::Error;
use crate::desktop::{OcrLine, Picture};
use crate::executables::{background_command, resolve_terminal_executable};

/// Said on Wayland, which lets no program look at one window of another.
pub(super) const NO_PICTURE: Error = Error::DesktopPermission(
    "Wayland does not let Noyce take a picture of one window. Use the window's controls, or sign in to an X11 session.",
);

/// Longest Tesseract may take; the caller waits for eight seconds.
const OCR_TIMEOUT: Duration = Duration::from_secs(6);

/// Cuts `region` (from the picture's top left) out. Also says where the cut begins.
pub(super) fn crop(picture: Picture, region: Option<Rect>) -> Result<(Picture, i32, i32), Error> {
    let Some(r) = region else {
        return Ok((picture, 0, 0));
    };
    let within = |v: i64, most: u32| v.clamp(0, most.into()) as u32;
    let (width, height) = (picture.width, picture.height);
    let x0 = within(r.x.into(), width);
    let y0 = within(r.y.into(), height);
    let x1 = within(i64::from(r.x) + i64::from(r.w), width);
    let y1 = within(i64::from(r.y) + i64::from(r.h), height);
    if x1 <= x0 || y1 <= y0 {
        return Err(Error::DesktopOs {
            call: "capture (empty region)",
            code: 0,
        });
    }
    let line = width as usize * 4;
    let (from, to) = (x0 as usize * 4, x1 as usize * 4);
    let rgba = picture
        .rgba
        .chunks_exact(line)
        .take(y1 as usize)
        .skip(y0 as usize)
        .flat_map(|row| &row[from..to])
        .copied()
        .collect();
    let cut = Picture {
        rgba,
        width: x1 - x0,
        height: y1 - y0,
    };
    Ok((cut, x0 as i32, y0 as i32))
}

/// Draws `over` into a picture with its top left corner at (`left`, `top`), as much of it as
/// fits. Where it is see-through (the shadow around a menu), the picture shows through: the
/// display keeps such colours already multiplied by how solid they are.
pub(super) fn paste(into: &mut Picture, over: &Picture, left: i32, top: i32) {
    let span = |at: i32, size: u32, most: u32| {
        let from = i64::from(at).clamp(0, most.into());
        let to = (i64::from(at) + i64::from(size)).clamp(from, most.into());
        (from as usize, to as usize)
    };
    let (x0, x1) = span(left, over.width, into.width);
    let (y0, y1) = span(top, over.height, into.height);
    // Wholly to the left or right: nothing of it fits.
    if x1 <= x0 {
        return;
    }
    let len = (x1 - x0) * 4;
    for y in y0..y1 {
        let row = (y as i64 - i64::from(top)) as usize * over.width as usize;
        let src = (row + (x0 as i64 - i64::from(left)) as usize) * 4;
        let dst = (y * into.width as usize + x0) * 4;
        let (Some(from), Some(to)) = (
            over.rgba.get(src..src + len),
            into.rgba.get_mut(dst..dst + len),
        ) else {
            return;
        };
        let pixels = to.as_chunks_mut::<4>().0.iter_mut();
        for (under, px) in pixels.zip(from.as_chunks::<4>().0) {
            let clear = 255 - u32::from(px[3]);
            for (low, high) in under.iter_mut().zip(px) {
                *low = (u32::from(*high) + u32::from(*low) * clear / 255).min(255) as u8;
            }
        }
    }
}

/// The picture in the plainest format Tesseract reads from a pipe.
fn ppm(picture: &Picture) -> Vec<u8> {
    let mut out = format!("P6\n{} {}\n255\n", picture.width, picture.height).into_bytes();
    for px in picture.rgba.as_chunks::<4>().0 {
        out.extend_from_slice(&px[..3]);
    }
    out
}

/// The lines in Tesseract's table, one row per word:
/// level, page, block, paragraph, line, word, left, top, width, height, confidence, text.
fn lines(table: &str, left: i32, top: i32) -> Vec<OcrLine> {
    let mut found: BTreeMap<[u32; 4], (String, Rect)> = BTreeMap::new();
    for row in table.lines() {
        let fields: Vec<&str> = row.splitn(12, '\t').collect();
        let [level, page, block, paragraph, line, _, x, y, w, h, _, word] = fields.as_slice()
        else {
            continue;
        };
        let word = word.trim();
        if *level != "5" || word.is_empty() {
            continue;
        }
        let key = [page, block, paragraph, line].map(|n| n.parse().unwrap_or(0));
        let [Ok(x), Ok(y), Ok(w), Ok(h)] = [x, y, w, h].map(|n| n.parse::<i32>()) else {
            continue;
        };
        let (text, at) = found
            .entry(key)
            .or_insert_with(|| (String::new(), Rect { x, y, w, h }));
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(word);
        let (right, bottom) = ((at.x + at.w).max(x + w), (at.y + at.h).max(y + h));
        at.x = at.x.min(x);
        at.y = at.y.min(y);
        at.w = right - at.x;
        at.h = bottom - at.y;
    }
    found
        .into_values()
        .map(|(text, at)| OcrLine {
            text,
            bounds: Rect {
                x: at.x + left,
                y: at.y + top,
                ..at
            },
        })
        .collect()
}

/// The text in a picture that begins at `left`, `top` of its window.
pub(super) fn ocr(picture: &Picture, left: i32, top: i32) -> Result<Vec<OcrLine>, Error> {
    const MISSING: Error = Error::DesktopPermission(
        "Reading text in pictures needs Tesseract. Install it (Debian and Ubuntu: sudo apt install tesseract-ocr; Fedora: sudo dnf install tesseract).",
    );
    let tool = resolve_terminal_executable("tesseract").ok_or(MISSING)?;
    let table = ask(background_command(tool), ppm(picture), OCR_TIMEOUT)?;
    Ok(lines(&table, left, top))
}

/// Gives the picture to Tesseract and reads its table, all through pipes.
fn ask(mut tool: Command, picture: Vec<u8>, longest: Duration) -> Result<String, Error> {
    const FAILED: Error = Error::DesktopOs {
        call: "tesseract",
        code: 0,
    };
    let mut child = tool
        .args(["stdin", "stdout", "--psm", "11", "tsv"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| FAILED)?;
    let (stdin, stdout) = (child.stdin.take(), child.stdout.take());
    // Written and read at the same time: with both pipes full, neither side would move.
    let writer = std::thread::spawn(move || {
        if let Some(mut stdin) = stdin {
            let _ = stdin.write_all(&picture);
        }
    });
    let reader = std::thread::spawn(move || {
        let mut out = Vec::new();
        if let Some(mut stdout) = stdout {
            let _ = stdout.read_to_end(&mut out);
        }
        out
    });
    let until = Instant::now() + longest;
    let done = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(10)),
            _ => break None,
        }
    };
    let Some(status) = done else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(Error::DesktopTimeout);
    };
    let _ = writer.join();
    let out = reader.join().map_err(|_| FAILED)?;
    if !status.success() {
        return Err(FAILED);
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 4 x 2 pixels, each pixel's first byte is its index.
    fn picture() -> Picture {
        Picture {
            rgba: (0..8u8).flat_map(|i| [i, 0, 0, 255]).collect(),
            width: 4,
            height: 2,
        }
    }

    #[test]
    fn a_part_is_cut_out() {
        let (all, x, y) = crop(picture(), None).unwrap();
        assert_eq!((all.width, all.height, x, y), (4, 2, 0, 0));
        let region = Rect {
            x: 1,
            y: 1,
            w: 2,
            h: 5,
        };
        let (cut, x, y) = crop(picture(), Some(region)).unwrap();
        assert_eq!((cut.width, cut.height, x, y), (2, 1, 1, 1));
        assert_eq!([cut.rgba[0], cut.rgba[4]], [5, 6]);
        for (x, w) in [(9, 2), (i32::MAX, i32::MAX), (-5, 2)] {
            let outside = Rect { x, y: 0, w, h: 2 };
            assert!(crop(picture(), Some(outside)).is_err());
        }
    }

    #[test]
    fn a_menu_is_drawn_over_the_window_and_cut_at_its_edges() {
        let solid = |value: u8, width: u32, height: u32| Picture {
            rgba: [value, value, value, 255].repeat((width * height) as usize),
            width,
            height,
        };
        let firsts = |p: &Picture| -> Vec<u8> { p.rgba.iter().step_by(4).copied().collect() };
        // A 3x2 picture pasted at (2, -1) of a 4x3 one.
        let mut base = solid(0, 4, 3);
        paste(&mut base, &solid(1, 3, 2), 2, -1);
        assert_eq!(firsts(&base), [0, 0, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0]);
        // Wholly outside, on every side: nothing changes, nothing panics.
        for (left, top) in [(10, 10), (-5, -5), (10, 0), (-10, 1), (i32::MAX, i32::MIN)] {
            paste(&mut base, &solid(9, 2, 2), left, top);
        }
        assert!(!base.rgba.contains(&9));
        // A picture that is shorter than it says is not read past its end.
        let mut short = solid(9, 2, 2);
        short.rgba.truncate(8);
        paste(&mut base, &short, 0, 1);
        assert_eq!(firsts(&base)[4..], [9, 9, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn a_shadow_lets_the_window_show_through() {
        let mut base = Picture {
            rgba: vec![200, 100, 0, 255, 200, 100, 0, 255, 200, 100, 0, 255],
            width: 3,
            height: 1,
        };
        // Nothing at all, black at half strength, and solid white.
        let over = Picture {
            rgba: vec![0, 0, 0, 0, 0, 0, 0, 128, 255, 255, 255, 255],
            width: 3,
            height: 1,
        };
        paste(&mut base, &over, 0, 0);
        assert_eq!(base.rgba[..4], [200, 100, 0, 255]);
        assert_eq!(base.rgba[4..8], [99, 49, 0, 255]);
        assert_eq!(base.rgba[8..], [255, 255, 255, 255]);
    }

    #[test]
    fn a_picture_is_handed_over_without_its_alpha() {
        let out = ppm(&picture());
        assert!(out.starts_with(b"P6\n4 2\n255\n"));
        assert_eq!(out.len(), 11 + 8 * 3);
        assert_eq!(out[11 + 3], 1);
    }

    /// Runs a script in the place of Tesseract.
    fn stand_in(script: &str, picture: Vec<u8>) -> Result<String, Error> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tesseract.sh");
        std::fs::write(&path, script).unwrap();
        let mut tool = background_command("sh");
        tool.arg(&path);
        ask(tool, picture, Duration::from_millis(500))
    }

    #[test]
    fn a_picture_goes_through_the_tool() {
        // More than a pipe holds, both ways.
        let picture = vec![b'x'; 300_000];
        let told = stand_in("echo \"$@\"; cat", picture).unwrap();
        assert!(
            told.starts_with("stdin stdout --psm 11 tsv\n"),
            "{told:.60}"
        );
        assert_eq!(told.len(), 26 + 300_000);
        // One that does not read its input, fails, or never ends.
        assert_eq!(stand_in("echo done", vec![0; 300_000]).unwrap(), "done\n");
        assert!(matches!(
            stand_in("exit 3", Vec::new()),
            Err(Error::DesktopOs { .. })
        ));
        assert!(matches!(
            stand_in("exec sleep 5", Vec::new()),
            Err(Error::DesktopTimeout)
        ));
    }

    #[test]
    fn words_become_lines() {
        let table = "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n\
            1\t1\t0\t0\t0\t0\t0\t0\t400\t300\t-1\t\n\
            5\t1\t1\t1\t1\t1\t10\t20\t30\t10\t96\tProxy\n\
            5\t1\t1\t1\t1\t2\t45\t18\t50\t14\t95\taddress\n\
            5\t1\t2\t1\t1\t1\t10\t60\t30\t10\t91\tSave\n\
            5\t1\t3\t1\t1\t1\t10\t60\t30\t10\t91\t \n\
            broken\trow\n";
        let read = lines(table, 100, 200);
        assert_eq!(read.len(), 2, "{read:?}");
        assert_eq!(read[0].text, "Proxy address");
        assert_eq!(
            read[0].bounds,
            Rect {
                x: 110,
                y: 218,
                w: 85,
                h: 14
            }
        );
        assert_eq!(read[1].text, "Save");
    }
}

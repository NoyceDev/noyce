//! A picture of a window, and the text in it, for apps whose controls say too little.
//! Taken only when asked, kept only in memory.

use noyce_core::desktop::Rect;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
    DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject,
};
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};

use super::list::{bounds, minimized, on_top_of};
use crate::Error;
use crate::desktop::{OcrLine, Picture};

/// Draws the whole window even when part of it is covered or drawn by the compositor.
const PW_RENDERFULLCONTENT: PRINT_WINDOW_FLAGS = PRINT_WINDOW_FLAGS(2);

fn failed(call: &'static str) -> Error {
    Error::DesktopOs { call, code: 0 }
}

/// The window's pixels as BGRA, top row first, with what its program shows on top of it (a
/// dialog, an open menu, a floating panel) drawn in: the picture is what the person sees of
/// the app, and nothing of another app.
fn grab(hwnd: HWND) -> Result<(Vec<u8>, u32, u32), Error> {
    let (mut pixels, width, height) = grab_one(hwnd)?;
    let base = bounds(hwnd);
    for over in on_top_of(hwnd) {
        let place = bounds(over);
        // One that cannot be drawn is left out; the window itself is still worth having.
        if let Ok((top, w, h)) = grab_steady(over) {
            paste(
                &mut pixels,
                width,
                height,
                &top,
                w,
                h,
                place.x - base.x,
                place.y - base.y,
            );
        }
    }
    Ok((pixels, width, height))
}

/// A dialog's pixels. Some programs (Photoshop's own dialogs) now and then hand back a dialog
/// with its controls not drawn, so two pictures are taken; when they differ a third is, and
/// the one that shows the most wins.
fn grab_steady(hwnd: HWND) -> Result<(Vec<u8>, u32, u32), Error> {
    let first = grab_one(hwnd)?;
    let Ok(second) = grab_one(hwnd) else {
        return Ok(first);
    };
    if first.0 == second.0 {
        return Ok(first);
    }
    let mut tries = vec![first, second];
    tries.extend(grab_one(hwnd));
    tries
        .into_iter()
        .max_by_key(|(pixels, ..)| detail(pixels))
        .ok_or(Error::DesktopWindowGone)
}

/// How much a picture shows: the number of different colours among a sample of its pixels.
/// A dialog whose controls were not drawn is nearly one colour.
fn detail(pixels: &[u8]) -> usize {
    pixels
        .as_chunks::<4>()
        .0
        .iter()
        .step_by(7)
        .collect::<std::collections::HashSet<_>>()
        .len()
}

/// Copies a picture into another at (`left`, `top`), as much of it as fits.
#[allow(clippy::too_many_arguments)]
fn paste(
    into: &mut [u8],
    width: u32,
    height: u32,
    from: &[u8],
    w: u32,
    h: u32,
    left: i32,
    top: i32,
) {
    let x0 = left.clamp(0, width as i32);
    let x1 = (left + w as i32).clamp(x0, width as i32);
    // Wholly to the left or right (a panel on another screen): nothing of it fits.
    if x1 <= x0 {
        return;
    }
    for y in top.max(0)..(top + h as i32).min(height as i32) {
        let len = ((x1 - x0) * 4) as usize;
        let src = (((y - top) as u32 * w + (x0 - left) as u32) * 4) as usize;
        let dst = ((y as u32 * width + x0 as u32) * 4) as usize;
        into[dst..dst + len].copy_from_slice(&from[src..src + len]);
    }
}

/// One window's pixels as BGRA, top row first.
fn grab_one(hwnd: HWND) -> Result<(Vec<u8>, u32, u32), Error> {
    if minimized(hwnd) {
        return Err(Error::DesktopNoSession(
            "The window is minimized, so there is nothing to take a picture of.",
        ));
    }
    let size = bounds(hwnd);
    if size.w <= 0 || size.h <= 0 {
        return Err(Error::DesktopWindowGone);
    }
    let (width, height) = (size.w as u32, size.h as u32);
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size.w,
            // Negative: the first row is the top one.
            biHeight: -size.h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..BITMAPINFOHEADER::default()
        },
        ..BITMAPINFO::default()
    };
    // SAFETY: GDI objects are created, used and freed in this block; `bits` points into the
    // bitmap, which lives until DeleteObject, and is copied out before that.
    unsafe {
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let bitmap = CreateDIBSection(Some(screen), &info, DIB_RGB_COLORS, &mut bits, None, 0);
        let result = match bitmap {
            Ok(bitmap) if !bits.is_null() => {
                let old = SelectObject(memory, bitmap.into());
                let drawn = PrintWindow(hwnd, memory, PW_RENDERFULLCONTENT).as_bool();
                let len = width as usize * height as usize * 4;
                let pixels = std::slice::from_raw_parts(bits.cast::<u8>(), len).to_vec();
                SelectObject(memory, old);
                let _ = DeleteObject(bitmap.into());
                if drawn {
                    Ok((pixels, width, height))
                } else {
                    Err(failed("PrintWindow"))
                }
            }
            _ => Err(failed("CreateDIBSection")),
        };
        let _ = DeleteDC(memory);
        ReleaseDC(None, screen);
        result
    }
}

/// Cuts `region` (from the picture's top left) out of 4-byte pixels.
fn crop(
    pixels: &[u8],
    width: u32,
    height: u32,
    region: Option<Rect>,
) -> (Vec<u8>, u32, u32, i32, i32) {
    let Some(r) = region else {
        return (pixels.to_vec(), width, height, 0, 0);
    };
    let x0 = r.x.clamp(0, width as i32) as u32;
    let y0 = r.y.clamp(0, height as i32) as u32;
    let x1 = (r.x + r.w).clamp(x0 as i32, width as i32) as u32;
    let y1 = (r.y + r.h).clamp(y0 as i32, height as i32) as u32;
    let mut out = Vec::with_capacity(((x1 - x0) * (y1 - y0) * 4) as usize);
    for y in y0..y1 {
        let start = ((y * width + x0) * 4) as usize;
        out.extend_from_slice(&pixels[start..start + ((x1 - x0) * 4) as usize]);
    }
    (out, x1 - x0, y1 - y0, x0 as i32, y0 as i32)
}

pub(super) fn capture(hwnd: HWND, region: Option<Rect>) -> Result<Picture, Error> {
    let (bgra, width, height) = grab(hwnd)?;
    let (mut rgba, width, height, _, _) = crop(&bgra, width, height, region);
    if width == 0 || height == 0 {
        return Err(failed("capture (empty region)"));
    }
    for px in rgba.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
        px[3] = 255;
    }
    Ok(Picture {
        rgba,
        width,
        height,
    })
}

/// Every `step`-th pixel in both directions.
fn thin(pixels: &[u8], width: u32, height: u32, step: u32) -> (Vec<u8>, u32, u32) {
    if step <= 1 {
        return (pixels.to_vec(), width, height);
    }
    let (w, h) = (width / step, height / step);
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let at = ((y * step * width + x * step) * 4) as usize;
            out.extend_from_slice(&pixels[at..at + 4]);
        }
    }
    (out, w, h)
}

pub(super) fn ocr(hwnd: HWND, region: Option<Rect>) -> Result<Vec<OcrLine>, Error> {
    const NO_LANGUAGE: Error =
        Error::DesktopPermission("Windows has no text recognition language installed.");
    let win = |call: &'static str| {
        move |e: windows::core::Error| Error::DesktopOs {
            call,
            code: e.code().0,
        }
    };
    let (bgra, width, height) = grab(hwnd)?;
    let (bgra, width, height, left, top) = crop(&bgra, width, height, region);
    if width == 0 || height == 0 {
        return Err(failed("ocr (empty region)"));
    }
    let engine = OcrEngine::TryCreateFromUserProfileLanguages().map_err(|_| NO_LANGUAGE)?;
    let limit = OcrEngine::MaxImageDimension().unwrap_or(2_600).max(1);
    let step = width.max(height).div_ceil(limit);
    let (bgra, width, height) = thin(&bgra, width, height, step);
    let writer = DataWriter::new().map_err(win("DataWriter"))?;
    writer.WriteBytes(&bgra).map_err(win("WriteBytes"))?;
    let buffer = writer.DetachBuffer().map_err(win("DetachBuffer"))?;
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
        &buffer,
        BitmapPixelFormat::Bgra8,
        width as i32,
        height as i32,
    )
    .map_err(win("SoftwareBitmap"))?;
    let result = engine
        .RecognizeAsync(&bitmap)
        .and_then(|op| op.get())
        .map_err(win("RecognizeAsync"))?;
    let mut lines = Vec::new();
    for line in result.Lines().map_err(win("Lines"))? {
        let text = line.Text().map(|t| t.to_string()).unwrap_or_default();
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, 0f32, 0f32);
        for word in line.Words().map_err(win("Words"))? {
            if let Ok(r) = word.BoundingRect() {
                x0 = x0.min(r.X);
                y0 = y0.min(r.Y);
                x1 = x1.max(r.X + r.Width);
                y1 = y1.max(r.Y + r.Height);
            }
        }
        if text.trim().is_empty() || x1 <= x0 {
            continue;
        }
        let scale = step as f32;
        lines.push(OcrLine {
            text,
            bounds: Rect {
                x: left + (x0 * scale) as i32,
                y: top + (y0 * scale) as i32,
                w: ((x1 - x0) * scale) as i32,
                h: ((y1 - y0) * scale) as i32,
            },
        });
    }
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dialog_is_drawn_over_the_window_and_cut_at_its_edges() {
        // A 4x3 picture of zeros; a 3x2 picture of ones pasted at (2, -1).
        let mut base = vec![0u8; 4 * 3 * 4];
        paste(&mut base, 4, 3, &[1u8; 3 * 2 * 4], 3, 2, 2, -1);
        let rows: Vec<Vec<u8>> = base
            .chunks(16)
            .map(|row| row.iter().step_by(4).copied().collect())
            .collect();
        assert_eq!(rows, [vec![0, 0, 1, 1], vec![0, 0, 0, 0], vec![0, 0, 0, 0]]);
        // Wholly outside: nothing changes, nothing panics.
        paste(&mut base, 4, 3, &[9u8; 4], 1, 1, 10, 10);
        paste(&mut base, 4, 3, &[9u8; 4], 1, 1, -5, -5);
        // Beside it on the same rows, right and left.
        paste(&mut base, 4, 3, &[9u8; 2 * 2 * 4], 2, 2, 10, 0);
        paste(&mut base, 4, 3, &[9u8; 2 * 2 * 4], 2, 2, -10, 1);
        assert!(!base.contains(&9));
    }

    #[test]
    fn a_picture_with_controls_drawn_shows_more_than_a_blank_one() {
        let blank = vec![80u8; 4 * 700];
        let drawn: Vec<u8> = (0..4 * 700).map(|i| (i / 4 % 251) as u8).collect();
        assert_eq!(detail(&blank), 1);
        assert!(detail(&drawn) > detail(&blank));
    }

    #[test]
    fn crop_and_thin() {
        // 4 x 2 pixels, each pixel's first byte is its index.
        let pixels: Vec<u8> = (0..8u8).flat_map(|i| [i, 0, 0, 0]).collect();
        let (all, w, h, ..) = crop(&pixels, 4, 2, None);
        assert_eq!((all.len(), w, h), (32, 4, 2));
        let region = Rect {
            x: 1,
            y: 1,
            w: 2,
            h: 5,
        };
        let (cut, w, h, left, top) = crop(&pixels, 4, 2, Some(region));
        assert_eq!((w, h, left, top), (2, 1, 1, 1));
        assert_eq!([cut[0], cut[4]], [5, 6]);
        let outside = Rect {
            x: 9,
            y: 9,
            w: 2,
            h: 2,
        };
        assert_eq!(crop(&pixels, 4, 2, Some(outside)).1, 0);
        let (half, w, h) = thin(&pixels, 4, 2, 2);
        assert_eq!((w, h, half[0], half[4]), (2, 1, 0, 2));
    }
}

//! Pictures in formats that agents and browsers do not open, that lie on their side or that are
//! far too large: a PNG or JPEG copy of them. And the words in a drawing (SVG).

use super::Unreadable;
use super::package::{MAX_NODES, is};
use super::{design, scan};
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder as _, ImageFormat, ImageReader, Limits};
use noyce_core::document::{Body, Document, Fact, Part, clip, plain};
use resvg::{tiny_skia, usvg};
use std::io::Cursor;
use std::path::Path;

/// Longest side of a copy: what agents use of a picture.
const SIDE: u32 = 2_048;
/// Longest side of a picture agents get as it is, and the most bytes: they refuse larger ones.
const LARGE: u32 = 4_096;
const HEAVY: usize = 3_750_000;
/// A small drawing is made this large, so its words can be read.
const DRAWING: f32 = 1_024.0;
/// Most memory for the points of one picture.
const MEMORY: u64 = 1024 * 1024 * 1024;

/// What a picture is made from: pictures the system has to open first name their end here.
fn foreign(bytes: &[u8]) -> Option<&'static str> {
    let brand = bytes.get(4..12)?.strip_prefix(b"ftyp")?;
    match brand {
        b"avif" | b"avis" => Some("avif"),
        b"heic" | b"heix" | b"hevc" | b"hevx" | b"heim" | b"heis" | b"mif1" | b"msf1" => {
            Some("heic")
        }
        _ => None,
    }
}

/// The picture, turned the way it is meant to be seen.
pub(super) fn decoded(bytes: &[u8]) -> Result<DynamicImage, Unreadable> {
    let mut reader = ImageReader::new(Cursor::new(bytes));
    let mut limits = Limits::default();
    limits.max_alloc = Some(MEMORY);
    reader.limits(limits);
    let reader = reader
        .with_guessed_format()
        .map_err(|_| Unreadable::Damaged)?;
    let why = |error| match error {
        image::ImageError::Limits(_) => Unreadable::TooLarge,
        _ => Unreadable::Damaged,
    };
    let mut decoder = reader.into_decoder().map_err(why)?;
    let turn = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut picture = DynamicImage::from_decoder(decoder).map_err(why)?;
    picture.apply_orientation(turn);
    Ok(picture)
}

/// A copy no larger than agents use.
fn copy(picture: DynamicImage) -> Result<Vec<u8>, Unreadable> {
    let picture = if picture.width().max(picture.height()) > SIDE {
        picture.resize(SIDE, SIDE, image::imageops::FilterType::CatmullRom)
    } else {
        picture
    };
    let write = |picture: &DynamicImage, format| {
        let mut out = Cursor::new(Vec::new());
        let done = picture.write_to(&mut out, format);
        done.map(|()| out.into_inner())
            .map_err(|_| Unreadable::Damaged)
    };
    let png = write(
        &DynamicImage::ImageRgba8(picture.to_rgba8()),
        ImageFormat::Png,
    )?;
    // A drawing or a screen stays sharp; a photo would be many times larger as a PNG.
    if png.len() <= 1_000_000 {
        return Ok(png);
    }
    // What can be seen through becomes white, not black.
    let mut ground =
        image::RgbaImage::from_pixel(picture.width(), picture.height(), image::Rgba([255; 4]));
    image::imageops::overlay(&mut ground, &picture.to_rgba8(), 0, 0);
    write(
        &DynamicImage::ImageRgba8(ground).to_rgb8().into(),
        ImageFormat::Jpeg,
    )
}

/// The picture at `bytes` as the system's own tools open it.
fn by_the_system(bytes: &[u8], end: &str) -> Result<Vec<u8>, Unreadable> {
    let folder = tempfile::tempdir().map_err(|_| Unreadable::Damaged)?;
    let (picture, png) = (
        folder.path().join(format!("a.{end}")),
        folder.path().join("a.png"),
    );
    std::fs::write(&picture, bytes).map_err(|_| Unreadable::Damaged)?;
    if !noyce_platform::pictures::to_png(&picture, &png) {
        return Err(Unreadable::NoTool);
    }
    std::fs::read(&png).map_err(|_| Unreadable::Damaged)
}

/// Draws an SVG. Pictures it names on this computer or the web are not loaded.
fn draw(bytes: &[u8]) -> Result<Vec<u8>, Unreadable> {
    let options = usvg::Options {
        font_family: "sans-serif".to_owned(),
        ..usvg::Options::default()
    };
    let fonts = usvg::FontdbResolver::system();
    let mut resolvers = usvg::Resolvers {
        font: &fonts,
        ..usvg::Resolvers::default()
    };
    resolvers.image_href.resolve_string = Box::new(|_, _, _| None);
    let tree =
        usvg::Tree::from_data(bytes, &options, &resolvers).map_err(|_| Unreadable::Damaged)?;
    let (width, height) = (tree.size().width(), tree.size().height());
    let long = width.max(height);
    #[allow(clippy::cast_precision_loss)]
    let scale = (DRAWING / long).max(1.0).min(SIDE as f32 / long);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let side = |it: f32| ((it * scale).round() as u32).max(1);
    let canvas = tiny_skia::Pixmap::new(side(width), side(height));
    let mut canvas = canvas.ok_or(Unreadable::TooLarge)?;
    // Black words on nothing are black on black for whoever shows it on black.
    canvas.fill(tiny_skia::Color::WHITE);
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut canvas.as_mut(),
    );
    canvas.encode_png().map_err(|_| Unreadable::Damaged)
}

fn is_svg(name: &str) -> bool {
    Path::new(name)
        .extension()
        .is_some_and(|it| it.eq_ignore_ascii_case("svg"))
}

/// A PNG or JPEG of the picture called `name`. For the console every picture becomes one; for an
/// agent (`needed`) only those it cannot open well itself, and nothing comes back for the others.
pub(super) fn made(bytes: &[u8], name: &str, needed: bool) -> Result<Vec<u8>, Unreadable> {
    if is_svg(name) {
        return draw(bytes);
    }
    // Of the zips only designs come here, for the preview in them.
    if design::is_photoshop(bytes) || bytes.starts_with(b"PK") {
        return copy(design::preview(bytes)?);
    }
    if let Some(end) = foreign(bytes) {
        return copy(decoded(&by_the_system(bytes, end)?)?);
    }
    if needed {
        let known = [
            ImageFormat::Png,
            ImageFormat::Jpeg,
            ImageFormat::Gif,
            ImageFormat::WebP,
        ];
        let format = image::guess_format(bytes).map_err(|_| Unreadable::Damaged)?;
        let reader = ImageReader::with_format(Cursor::new(bytes), format);
        let mut decoder = reader.into_decoder().map_err(|_| Unreadable::Damaged)?;
        let (width, height) = decoder.dimensions();
        let upright = decoder
            .orientation()
            .is_ok_and(|it| it == Orientation::NoTransforms);
        let small = width.max(height) <= LARGE && bytes.len() <= HEAVY;
        if known.contains(&format) && upright && small {
            return Ok(Vec::new());
        }
    }
    copy(decoded(bytes)?)
}

/// The words in a picture that is not a drawing.
pub(super) fn read(bytes: &[u8]) -> Result<Document, Unreadable> {
    let picture = match foreign(bytes) {
        Some(end) => decoded(&by_the_system(bytes, end)?)?,
        None => decoded(bytes)?,
    };
    let words = scan::picture(picture).ok_or(Unreadable::NoReader)?;
    let (note, blocks) = if words.trim().is_empty() {
        (
            "Noyce found no words in this picture.".to_owned(),
            Vec::new(),
        )
    } else {
        let text = plain(&words);
        (format!("{}.", scan::NOTE), vec![Body::Text { text }.into()])
    };
    Ok(Document {
        notes: vec![note],
        parts: vec![Part {
            blocks,
            ..Part::default()
        }],
        ..Document::default()
    })
}

/// The words in a drawing.
pub(super) fn words(bytes: &[u8]) -> Result<Document, Unreadable> {
    let text = super::text::decode(bytes).0;
    let options = roxmltree::ParsingOptions {
        // Drawing programs write one; roxmltree bounds what its entities become.
        allow_dtd: true,
        nodes_limit: MAX_NODES,
        ..Default::default()
    };
    let xml =
        roxmltree::Document::parse_with_options(&text, options).map_err(|_| Unreadable::Damaged)?;
    let root = xml.root_element();
    if !is(root, "svg") {
        return Err(Unreadable::Damaged);
    }
    let mut facts = Vec::new();
    for (name, tag) in [("Title", "title"), ("Description", "desc")] {
        let said = root
            .children()
            .find(|it| is(*it, tag))
            .and_then(|it| it.text());
        let said = said.map(str::trim).filter(|it| !it.is_empty());
        facts.extend(said.map(|it| Fact {
            group: "Drawing".to_owned(),
            name: name.to_owned(),
            value: clip(it),
        }));
    }
    let texts = root
        .descendants()
        .filter(|it| is(*it, "text") || is(*it, "foreignObject"));
    let words = texts.map(|it| {
        let all: String = it
            .descendants()
            .filter(|it| it.is_text())
            .filter_map(|it| it.text())
            .collect();
        all.split_whitespace().collect::<Vec<_>>().join(" ")
    });
    let blocks = words
        .filter(|it| !it.is_empty())
        .map(|it| Body::Text { text: plain(&it) }.into());
    let blocks: Vec<_> = blocks.collect();
    let mut notes = Vec::new();
    if blocks.is_empty() {
        notes.push("There are no words in this drawing that can be read as text.".to_owned());
    }
    Ok(Document {
        notes,
        facts,
        parts: vec![Part {
            blocks,
            ..Part::default()
        }],
    })
}

/// The MIME type of a PNG or another picture that browsers show; `None` for other bytes.
pub(super) fn mime_type(bytes: &[u8]) -> Option<&'static str> {
    match image::guess_format(bytes).ok()? {
        ImageFormat::Png => Some("image/png"),
        ImageFormat::Jpeg => Some("image/jpeg"),
        ImageFormat::Gif => Some("image/gif"),
        ImageFormat::WebP => Some("image/webp"),
        _ => None,
    }
}

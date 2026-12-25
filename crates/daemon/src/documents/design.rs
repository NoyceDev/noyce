//! Drawings and designs: diagrams.net (draw.io), Photoshop, Sketch and Figma. The flattened
//! picture a file keeps of itself, and the words and layers in it.

use super::Unreadable;
use super::package::{Package, attr, child, is, parse};
use image::{DynamicImage, RgbaImage};
use noyce_core::document::{Block, Body, Document, Part, plain, words};
use serde_json::Value;
use std::collections::HashMap;
use std::io::Read as _;

/// Most layers listed.
const LAYERS: usize = 5_000;
/// Longest side Photoshop allows in a psd, and most points Noyce unpacks.
const POINTS: u64 = 200_000_000;
/// Most bytes of one page of a drawing.
const PAGE: u64 = 64 * 1024 * 1024;

pub(super) fn is_photoshop(bytes: &[u8]) -> bool {
    bytes.starts_with(b"8BPS")
}

/// Numbers and pieces from the start of what is left.
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let (first, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        Some(first)
    }

    fn number(&mut self, len: usize) -> Option<usize> {
        let bytes = self.take(len)?;
        bytes.iter().try_fold(0_usize, |out, it| {
            out.checked_mul(256)?.checked_add(usize::from(*it))
        })
    }

    /// A piece that says its own length first.
    fn piece(&mut self, len: usize) -> Option<&'a [u8]> {
        let len = self.number(len)?;
        self.take(len)
    }
}

/// The parts of a Photoshop file.
struct Photoshop<'a> {
    /// Bytes of a length: 4, or 8 in a large file (psb).
    long: usize,
    channels: usize,
    width: usize,
    height: usize,
    depth: usize,
    mode: usize,
    palette: &'a [u8],
    resources: &'a [u8],
    layers: &'a [u8],
    picture: &'a [u8],
}

fn photoshop(bytes: &[u8]) -> Option<Photoshop<'_>> {
    let mut rest = Bytes(bytes);
    rest.take(4)?;
    let long = if rest.number(2)? == 2 { 8 } else { 4 };
    rest.take(6)?;
    let channels = rest.number(2)?;
    let (height, width) = (rest.number(4)?, rest.number(4)?);
    let (depth, mode) = (rest.number(2)?, rest.number(2)?);
    let palette = rest.piece(4)?;
    let resources = rest.piece(4)?;
    let layers = rest.piece(long)?;
    Some(Photoshop {
        long,
        channels,
        width,
        height,
        depth,
        mode,
        palette,
        resources,
        layers,
        picture: rest.0,
    })
}

/// One of the settings beside the picture.
fn resource(all: &[u8], wanted: usize) -> Option<&[u8]> {
    let mut rest = Bytes(all);
    loop {
        rest.take(4)?;
        let id = rest.number(2)?;
        // A name, with its length filled up to an even number.
        let name = rest.number(1)?;
        rest.take(name + (name + 1) % 2)?;
        let len = rest.number(4)?;
        let data = rest.take(len)?;
        if id == wanted {
            return Some(data);
        }
        let _ = rest.take(len % 2);
    }
}

/// Undoes the packing of one row: a count, then so many bytes or one byte so many times.
fn unpack(row: &[u8], out: &mut [u8]) -> Option<()> {
    let (mut rest, mut at) = (Bytes(row), 0);
    while at < out.len() {
        let count = usize::from(*rest.take(1)?.first()?);
        match count {
            0..=127 => {
                let same = rest.take(count + 1)?;
                out.get_mut(at..=at + count)?.copy_from_slice(same);
                at += count + 1;
            }
            128 => {}
            _ => {
                let len = 257 - count;
                let one = *rest.take(1)?.first()?;
                out.get_mut(at..at + len)?.fill(one);
                at += len;
            }
        }
    }
    Some(())
}

/// The picture of all layers together, as Photoshop saved it.
fn flattened(file: &Photoshop<'_>) -> Option<DynamicImage> {
    let (width, height) = (
        u32::try_from(file.width).ok()?,
        u32::try_from(file.height).ok()?,
    );
    let points = u64::from(width) * u64::from(height);
    let wide = match file.depth {
        8 => 1,
        16 => 2,
        _ => return None,
    };
    // Colors before any mask or transparency.
    let colors = match file.mode {
        1 | 2 | 8 => 1,
        3 => 3,
        4 => 4,
        _ => return None,
    };
    if points == 0 || points > POINTS || file.channels < colors {
        return None;
    }
    let row = file.width * wide;
    let mut planes = vec![vec![0; row * file.height]; colors];
    let mut rest = Bytes(file.picture);
    match rest.number(2)? {
        0 => {
            for plane in &mut planes {
                plane.copy_from_slice(rest.take(row * file.height)?);
            }
        }
        1 => {
            let size = file.long / 2;
            let mut lengths = Bytes(rest.take(file.channels.checked_mul(file.height)? * size)?);
            for plane in &mut planes {
                for line in plane.chunks_mut(row) {
                    unpack(rest.take(lengths.number(size)?)?, line)?;
                }
            }
        }
        _ => return None,
    }
    let mut out = RgbaImage::new(width, height);
    for (at, point) in out.pixels_mut().enumerate() {
        let mut it = planes
            .iter()
            .map(|plane| plane.get(at * wide).copied().unwrap_or(0));
        let first = it.next()?;
        let color = match file.mode {
            2 => {
                let part = |of: usize| file.palette.get(of * 256 + usize::from(first)).copied();
                [part(0)?, part(1)?, part(2)?]
            }
            3 => [first, it.next()?, it.next()?],
            // Ink is written the other way around: 255 is none.
            4 => {
                let (green, blue, black) = (it.next()?, it.next()?, u16::from(it.next()?));
                [first, green, blue]
                    .map(|it| u8::try_from(u16::from(it) * black / 255).unwrap_or(255))
            }
            _ => [first; 3],
        };
        point.0 = [color[0], color[1], color[2], 255];
    }
    Some(DynamicImage::ImageRgba8(out))
}

/// Whether Photoshop says that it left the picture of all layers out.
fn left_out(file: &Photoshop<'_>) -> bool {
    resource(file.resources, 1057).and_then(|it| it.get(4)) == Some(&0)
}

/// The preview a design keeps of itself.
pub(super) fn preview(bytes: &[u8]) -> Result<DynamicImage, Unreadable> {
    if !is_photoshop(bytes) {
        let picture = preview_of(&mut Package::open(bytes)?)?;
        let picture = picture.ok_or(Unreadable::Damaged)?.1;
        return image::load_from_memory(&picture).map_err(|_| Unreadable::Damaged);
    }
    let file = photoshop(bytes).ok_or(Unreadable::Damaged)?;
    if left_out(&file) {
        return Err(Unreadable::Damaged);
    }
    if let Some(picture) = flattened(&file) {
        return Ok(picture);
    }
    // In a color or packing not read here there is still the small one for file managers.
    let small = resource(file.resources, 1036).and_then(|it| it.get(28..));
    let small = small.ok_or(Unreadable::Damaged)?;
    image::load_from_memory(small).map_err(|_| Unreadable::Damaged)
}

fn preview_of(package: &mut Package<'_>) -> Result<Option<(String, Vec<u8>)>, Unreadable> {
    for name in ["previews/preview.png", "thumbnail.png"] {
        if let Some(it) = package.bytes(name, super::MAX_PICTURE)? {
            return Ok(Some((name.to_owned(), it)));
        }
    }
    Ok(None)
}

fn whole_file(alt: &str) -> Block {
    Body::Picture {
        alt: alt.to_owned(),
        entry: String::new(),
    }
    .into()
}

fn item(level: u8, text: &str) -> Block {
    Body::Item {
        level,
        ordered: false,
        text: plain(text),
    }
    .into()
}

fn heading(level: u8, text: &str) -> Block {
    Body::Heading {
        level,
        text: plain(text),
    }
    .into()
}

fn wide(bytes: &[u8]) -> String {
    let text = encoding_rs::UTF_16BE.decode_without_bom_handling(bytes).0;
    text.trim_end_matches('\0').replace('\r', "\n")
}

struct Layer {
    name: String,
    text: Option<String>,
    hidden: bool,
    /// 1 and 2 begin a group, 3 ends it.
    group: usize,
}

fn layer(rest: &mut Bytes<'_>, long: usize) -> Option<Layer> {
    rest.take(16)?;
    let channels = rest.number(2)?;
    rest.take(channels.checked_mul(2 + long)?)?;
    // How it mixes with those below: a mark, a name, how much, and then its settings.
    let flags = *rest.take(12)?.get(10)?;
    let mut more = Bytes(rest.piece(4)?);
    more.piece(4)?;
    more.piece(4)?;
    let len = more.number(1)?;
    let name = String::from_utf8_lossy(more.take(len)?).into_owned();
    more.take((4 - (len + 1) % 4) % 4)?;
    let mut out = Layer {
        name,
        text: None,
        hidden: flags & 2 != 0,
        group: 0,
    };
    while let Some(mark) = more.take(4) {
        let key = more.take(4)?;
        // Some have a long length in a large file.
        let large = [
            b"LMsk", b"Lr16", b"Lr32", b"Layr", b"Mt16", b"Mt32", b"Mtrn", b"Alph", b"FMsk",
            b"lnk2", b"FEid", b"FXid", b"PxSD",
        ];
        let long = mark == b"8B64" || (long == 8 && large.iter().any(|it| *it == key));
        let data = more.piece(if long { 8 } else { 4 })?;
        let _ = more.take(data.len() % 2);
        match key {
            b"luni" => out.name = wide(data.get(4..)?),
            b"lsct" | b"lsdk" => out.group = Bytes(data).number(4)?,
            b"TySh" => {
                let mark = b"Txt TEXT";
                let at = data.windows(mark.len()).position(|it| it == mark);
                let mut text = Bytes(data.get(at? + mark.len()..)?);
                let len = text.number(4)?.checked_mul(2)?;
                out.text = Some(wide(text.take(len)?));
            }
            _ => {}
        }
    }
    Some(out)
}

/// The layers from the top one down.
fn layers(file: &Photoshop<'_>) -> Vec<Layer> {
    let all = |file: &Photoshop<'_>| {
        let mut rest = Bytes(Bytes(file.layers).piece(file.long)?);
        // Below zero when the picture is transparent.
        let count = i16::from_be_bytes(rest.take(2)?.try_into().ok()?).unsigned_abs();
        let count = usize::from(count).min(LAYERS);
        let layers = std::iter::from_fn(|| layer(&mut rest, file.long));
        Some(layers.take(count).collect())
    };
    let mut out: Vec<Layer> = all(file).unwrap_or_default();
    out.reverse();
    out
}

fn read_photoshop(bytes: &[u8]) -> Result<Document, Unreadable> {
    let file = photoshop(bytes).ok_or(Unreadable::Damaged)?;
    let mut blocks = Vec::new();
    let mut notes = Vec::new();
    if left_out(&file) {
        notes.push("There is no flattened picture in this file. In Photoshop, turn on Maximize Compatibility and save it again, or export it as PNG.".to_owned());
    } else if preview(bytes).is_err() {
        notes.push("The flattened picture in this file is damaged, incomplete or in a color mode Noyce does not read.".to_owned());
    } else {
        blocks.push(whole_file("All layers together"));
    }
    blocks.push(
        Body::Text {
            text: plain(&format!("{} by {} points.", file.width, file.height)),
        }
        .into(),
    );
    let layers = layers(&file);
    if !layers.is_empty() {
        blocks.push(heading(2, "Layers"));
    }
    let mut level = 0_u8;
    for it in &layers {
        if it.group == 3 {
            level = level.saturating_sub(1);
            continue;
        }
        let hidden = if it.hidden { " (hidden)" } else { "" };
        blocks.push(match &it.text {
            Some(text) => item(level, &format!("Text{hidden}: {}", line(text))),
            None => item(level, &format!("{}{hidden}", it.name)),
        });
        if it.group != 0 {
            level = level.saturating_add(1);
        }
    }
    Ok(one(blocks, notes))
}

fn one(blocks: Vec<Block>, notes: Vec<String>) -> Document {
    Document {
        notes,
        parts: vec![Part {
            blocks,
            ..Part::default()
        }],
        ..Document::default()
    }
}

/// The names and words of a layer of Sketch and those in it.
fn sketch_layer(it: &Value, level: u8, out: &mut Vec<Block>) {
    if out.len() >= LAYERS || level > 60 {
        return;
    }
    let text = |key: &str| it[key].as_str().unwrap_or_default();
    let hidden = if it["isVisible"] == false {
        " (hidden)"
    } else {
        ""
    };
    let inside = it["layers"].as_array();
    let deeper = match text("_class") {
        "artboard" | "symbolMaster" => {
            out.push(heading(2, &format!("{}{hidden}", text("name"))));
            0
        }
        "text" => {
            let said = it["attributedString"]["string"].as_str();
            out.push(item(
                level,
                &format!("Text{hidden}: {}", line(said.unwrap_or(text("name")))),
            ));
            0
        }
        // The shapes a picture is drawn from say nothing.
        "shapeGroup" => {
            out.push(item(level, &format!("{}{hidden}", text("name"))));
            return;
        }
        _ => {
            out.push(item(level, &format!("{}{hidden}", text("name"))));
            level + 1
        }
    };
    for layer in inside.into_iter().flatten() {
        sketch_layer(layer, deeper, out);
    }
}

/// Reads a Sketch or Figma file.
pub(super) fn read(bytes: &[u8], end: &str) -> Result<Document, Unreadable> {
    if is_photoshop(bytes) {
        return read_photoshop(bytes);
    }
    // Figma's own format in a file by itself, as it was before it came in a zip.
    if bytes.starts_with(b"fig-") {
        return Ok(one(Vec::new(), vec![FIGMA.to_owned()]));
    }
    let mut package = Package::open(bytes)?;
    let has_preview = preview_of(&mut package)?.is_some();
    let front = has_preview.then(|| whole_file("The preview in the file"));
    if end == "fig" {
        return Ok(one(front.into_iter().collect(), vec![FIGMA.to_owned()]));
    }
    let names = package.entries.iter().map(|it| it.name.clone());
    let mut names: Vec<_> = names
        .filter(|it| it.starts_with("pages/") && it.ends_with(".json"))
        .collect();
    // The order of the pages is in the document.
    let order = package.bytes("document.json", PAGE)?.unwrap_or_default();
    let order: Value = serde_json::from_slice(&order).unwrap_or_default();
    let order: Vec<_> = order["pages"].as_array().into_iter().flatten().collect();
    let place = |name: &String| {
        order.iter().position(|it| {
            it["_ref"]
                .as_str()
                .is_some_and(|it| format!("{it}.json") == *name)
        })
    };
    names.sort_by_key(|it| place(it).unwrap_or(usize::MAX));
    let mut out = Document::default();
    for name in names {
        let page = package.bytes(&name, PAGE)?.unwrap_or_default();
        let page: Value = serde_json::from_slice(&page).map_err(|_| Unreadable::Damaged)?;
        let mut blocks = Vec::new();
        for it in page["layers"].as_array().into_iter().flatten() {
            sketch_layer(it, 0, &mut blocks);
        }
        out.parts.push(Part {
            name: page["name"].as_str().unwrap_or("Page").to_owned(),
            blocks,
            ..Part::default()
        });
    }
    if out.parts.is_empty() {
        return Err(Unreadable::Damaged);
    }
    out.parts[0].blocks.splice(0..0, front);
    Ok(out)
}

const FIGMA: &str = "Figma does not publish how its files are written, so Noyce shows only the preview in it, if there is one. To give an agent the design, export its frames from Figma as PNG, SVG or PDF.";

/// A text on one line.
fn line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The words of a label, which may be HTML.
fn label(text: &str) -> String {
    if !text.contains('<') && !text.contains('&') {
        return line(text);
    }
    let lines = super::html::blocks(text)
        .into_iter()
        .filter_map(|it| match it.body {
            Body::Text { text } | Body::Heading { text, .. } | Body::Item { text, .. } => {
                Some(words(&text))
            }
            _ => None,
        });
    line(&lines.collect::<Vec<_>>().join(" "))
}

/// The shapes and connections of a page of draw.io.
fn drawing(model: roxmltree::Node<'_, '_>) -> Vec<Block> {
    struct Shape<'a> {
        id: &'a str,
        label: String,
        cell: roxmltree::Node<'a, 'a>,
    }
    let cells = model.descendants().filter(|it| is(*it, "mxCell"));
    let cells = cells.take(LAYERS).filter_map(|cell| {
        // With more settings than a label the cell is in an object that has the label and name.
        let object = cell
            .parent()
            .filter(|it| is(*it, "object") || is(*it, "UserObject"));
        let text = object.map_or(attr(cell, "value"), |it| attr(it, "label"));
        Some(Shape {
            id: object.and_then(|it| attr(it, "id")).or(attr(cell, "id"))?,
            label: label(text.unwrap_or_default()),
            cell,
        })
    });
    let cells: Vec<_> = cells.collect();
    let names: HashMap<_, _> = cells.iter().map(|it| (it.id, &*it.label)).collect();
    let (mut shapes, mut lines) = (Vec::new(), Vec::new());
    for it in &cells {
        if attr(it.cell, "edge") == Some("1") {
            let end = |key| {
                let name = attr(it.cell, key).and_then(|id| names.get(id).copied());
                name.filter(|it| !it.is_empty())
                    .unwrap_or("a shape without words")
            };
            // The words on a line are a cell of their own in it.
            let on = cells
                .iter()
                .filter(|on| attr(on.cell, "parent") == Some(it.id));
            let said: Vec<_> = std::iter::once(&*it.label)
                .chain(on.map(|on| &*on.label))
                .filter(|it| !it.is_empty())
                .collect();
            let said = if said.is_empty() {
                String::new()
            } else {
                format!(": {}", said.join(", "))
            };
            lines.push(item(
                0,
                &format!("{} -> {}{said}", end("source"), end("target")),
            ));
        } else if !it.label.is_empty() {
            let parent = attr(it.cell, "parent").and_then(|id| cells.iter().find(|it| it.id == id));
            if parent.is_some_and(|it| attr(it.cell, "edge") == Some("1")) {
                continue;
            }
            let within = parent.map(|it| &*it.label).filter(|it| !it.is_empty());
            let within = within.map(|it| format!(" (in {it})"));
            shapes.push(item(
                0,
                &format!("{}{}", it.label, within.unwrap_or_default()),
            ));
        }
    }
    let mut out = Vec::new();
    for (name, all) in [("Shapes", shapes), ("Connections", lines)] {
        if !all.is_empty() {
            out.push(heading(2, name));
            out.extend(all);
        }
    }
    out
}

/// A page that is packed: base64 of deflate of text with percent signs.
fn unpacked(text: &str) -> Option<String> {
    let packed = crate::plugins::decode_base64(text.trim())?;
    let mut out = String::new();
    let pack = flate2::read::DeflateDecoder::new(&packed[..]);
    pack.take(PAGE).read_to_string(&mut out).ok()?;
    crate::workspace_files::percent_decode(&out)
}

/// Reads a drawing of diagrams.net (draw.io).
pub(super) fn read_drawing(bytes: &[u8]) -> Result<Document, Unreadable> {
    let (text, _) = super::text::decode(bytes);
    let xml = parse(&text)?;
    let mut out = Document {
        notes: vec!["Noyce lists the shapes and connections of this drawing. To see it drawn, export it from draw.io as SVG or PNG.".to_owned()],
        ..Document::default()
    };
    let pages: Vec<_> = xml.descendants().filter(|it| is(*it, "diagram")).collect();
    for (page, number) in pages.iter().zip(1..) {
        let blocks = if let Some(model) = child(*page, "mxGraphModel") {
            drawing(model)
        } else {
            let packed = page.text().unwrap_or_default();
            if packed.trim().is_empty() {
                Vec::new()
            } else {
                let text = unpacked(packed).ok_or(Unreadable::Damaged)?;
                drawing(parse(&text)?.root())
            }
        };
        let name = attr(*page, "name").map(str::to_owned);
        out.parts.push(Part {
            name: name.unwrap_or_else(|| format!("Page {number}")),
            blocks,
            ..Part::default()
        });
    }
    if pages.is_empty() {
        let model = xml.descendants().find(|it| is(*it, "mxGraphModel"));
        out.parts.push(Part {
            blocks: drawing(model.ok_or(Unreadable::Damaged)?),
            ..Part::default()
        });
    }
    Ok(out)
}

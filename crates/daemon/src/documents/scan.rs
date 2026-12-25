//! Words out of pictures: the pages of a scanned PDF and single pictures. The computer's own text
//! recognition reads them (see `noyce_platform::ocr`).

use image::{DynamicImage, GrayImage, Luma};
use lopdf::{Dictionary, Object, Stream};
use std::time::{Duration, Instant};

/// Most pages of a PDF read this way, and the longest that takes.
pub(super) const PAGES: usize = 20;
pub(super) const PATIENCE: Duration = Duration::from_secs(45);
/// Pictures read by one start of the system's tool.
const TOGETHER: usize = 4;
/// Smaller ones are lines and logos.
const POINTS: u64 = 40_000;
const MOST_POINTS: u64 = 100_000_000;
/// Most pictures of one page; some scanners cut a page in strips.
const STRIPS: usize = 12;

/// Said with everything read out of pictures.
pub(super) const NOTE: &str = "Read from a scan, may contain mistakes";

/// Unit tests say the size and brightness of a picture in place of its words, so that they are
/// the same on every computer.
#[cfg(test)]
fn tool(pictures: &[DynamicImage]) -> Option<Vec<String>> {
    let said = pictures.iter().map(|it| {
        let gray = it.to_luma8();
        let dark = gray.pixels().filter(|it| it.0[0] < 128).count();
        format!(
            "{} by {}, {}% dark",
            it.width(),
            it.height(),
            dark * 100 / gray.len()
        )
    });
    Some(said.collect())
}

#[cfg(not(test))]
fn tool(pictures: &[DynamicImage]) -> Option<Vec<String>> {
    let folder = tempfile::tempdir().ok()?;
    let paths: Vec<_> = (0..pictures.len())
        .map(|it| folder.path().join(format!("{it}.png")))
        .collect();
    for (picture, path) in pictures.iter().zip(&paths) {
        let most = noyce_platform::ocr::SIDE;
        let small = (picture.width().max(picture.height()) > most)
            .then(|| picture.resize(most, most, image::imageops::FilterType::Triangle));
        small
            .as_ref()
            .unwrap_or(picture)
            .to_luma8()
            .save(path)
            .ok()?;
    }
    noyce_platform::ocr::words(&paths.iter().map(|it| &**it).collect::<Vec<_>>())
}

/// The words in one picture; `None` when this computer has nothing that reads them.
pub(super) fn picture(picture: DynamicImage) -> Option<String> {
    tool(&[picture])?.pop()
}

/// What came of reading the pages of a scan.
#[derive(Default)]
pub(super) struct Read {
    /// The page's place in what was asked, and its words.
    pub(super) pages: Vec<(usize, String)>,
    /// Pages with a picture that could not be taken out.
    pub(super) foreign: bool,
    /// Whether time ran out before the end.
    pub(super) late: bool,
    pub(super) no_tool: bool,
}

/// Reads the pictures on these pages.
pub(super) fn pages(file: &lopdf::Document, pages: &[lopdf::ObjectId]) -> Read {
    let started = Instant::now();
    let mut out = Read::default();
    let mut waiting: Vec<(usize, DynamicImage)> = Vec::new();
    for (at, id) in pages.iter().enumerate() {
        let (pictures, foreign) = on_page(file, *id);
        out.foreign |= foreign;
        waiting.extend(pictures.into_iter().map(|it| (at, it)));
        if waiting.len() < TOGETHER && at + 1 < pages.len() || waiting.is_empty() {
            continue;
        }
        if started.elapsed() > PATIENCE {
            out.late = true;
            break;
        }
        let (places, pictures): (Vec<_>, Vec<_>) = waiting.drain(..).unzip();
        let Some(read) = tool(&pictures) else {
            out.no_tool = true;
            break;
        };
        for (place, words) in places.into_iter().zip(read) {
            match out.pages.last_mut() {
                Some((last, all)) if *last == place => {
                    all.push('\n');
                    all.push_str(&words);
                }
                _ => out.pages.push((place, words)),
            }
        }
    }
    out.pages.retain(|it| !it.1.trim().is_empty());
    out
}

/// The pictures on a page the way it is turned, and whether there are any not read here.
fn on_page(file: &lopdf::Document, page: lopdf::ObjectId) -> (Vec<DynamicImage>, bool) {
    let (own, shared) = file.get_page_resources(page).unwrap_or_default();
    let shared = shared.iter().filter_map(|it| file.get_dictionary(*it).ok());
    let mut found = Vec::new();
    for it in own.into_iter().chain(shared) {
        streams(file, it, &mut found, 0);
    }
    let mut foreign = false;
    let pictures = found.into_iter().filter_map(|it| {
        let read = decoded(file, it);
        foreign |= read.is_none();
        read
    });
    let mut pictures: Vec<_> = pictures.collect();
    let turned = turn(file, page);
    for it in &mut pictures {
        *it = match turned {
            90 => it.rotate90(),
            180 => it.rotate180(),
            270 => it.rotate270(),
            _ => continue,
        };
    }
    (pictures, foreign)
}

/// How far a page is turned; a page has what those above it say.
fn turn(file: &lopdf::Document, page: lopdf::ObjectId) -> i64 {
    let mut at = file.get_dictionary(page).ok();
    for _ in 0..32 {
        let Some(it) = at else { break };
        if let Ok(turn) = it.get_deref(b"Rotate", file).and_then(Object::as_i64) {
            return turn.rem_euclid(360);
        }
        at = it.get_deref(b"Parent", file).and_then(Object::as_dict).ok();
    }
    0
}

fn number(file: &lopdf::Document, it: &Dictionary, key: &[u8]) -> Option<u32> {
    u32::try_from(it.get_deref(key, file).ok()?.as_i64().ok()?).ok()
}

/// The pictures in these resources, and in the forms among them.
fn streams<'f>(
    file: &'f lopdf::Document,
    resources: &'f Dictionary,
    out: &mut Vec<&'f Stream>,
    depth: usize,
) {
    let all = resources
        .get_deref(b"XObject", file)
        .and_then(Object::as_dict);
    for (_, it) in all.into_iter().flat_map(Dictionary::iter) {
        let Ok(it) = file.dereference(it).and_then(|it| it.1.as_stream()) else {
            continue;
        };
        if out.len() >= STRIPS {
            return;
        }
        match it.dict.get(b"Subtype").and_then(Object::as_name) {
            Ok(b"Image") => {
                let points = |it: &Dictionary| {
                    Some(
                        u64::from(number(file, it, b"Width")?)
                            * u64::from(number(file, it, b"Height")?),
                    )
                };
                if points(&it.dict).is_some_and(|it| (POINTS..MOST_POINTS).contains(&it)) {
                    out.push(it);
                }
            }
            Ok(b"Form") if depth < 4 => {
                if let Ok(it) = it
                    .dict
                    .get_deref(b"Resources", file)
                    .and_then(Object::as_dict)
                {
                    streams(file, it, out, depth + 1);
                }
            }
            _ => {}
        }
    }
}

/// A picture of a PDF. `None` for the packings of few files: JPEG 2000 and JBIG2.
fn decoded(file: &lopdf::Document, it: &Stream) -> Option<DynamicImage> {
    let (width, height) = (
        number(file, &it.dict, b"Width")?,
        number(file, &it.dict, b"Height")?,
    );
    let filters: Vec<Vec<u8>> = it
        .filters()
        .unwrap_or_default()
        .into_iter()
        .map(<[u8]>::to_vec)
        .collect();
    let last = filters.last().map(Vec::as_slice).unwrap_or_default();
    let most = usize::try_from(MOST_POINTS).ok()? * 4;
    // What was packed before the picture's own packing, as some writers do.
    let inner = || {
        if filters.len() == 1 {
            return Some(it.content.clone());
        }
        let mut dict = it.dict.clone();
        let before = filters[..filters.len() - 1].iter();
        dict.set(
            "Filter",
            before
                .map(|it| Object::Name(it.clone()))
                .collect::<Vec<_>>(),
        );
        dict.remove(b"DecodeParms");
        Stream::new(dict, it.content.clone())
            .decompressed_content_with_limit(most)
            .ok()
    };
    match last {
        b"DCTDecode" | b"DCT" => return super::pictures::decoded(&inner()?).ok(),
        b"CCITTFaxDecode" | b"CCF" => return fax(file, it, &inner()?, width, height),
        b"JPXDecode" | b"JBIG2Decode" => return None,
        _ => {}
    }
    let bytes = it.get_plain_content_with_limit(most).ok()?;
    let depth = number(file, &it.dict, b"BitsPerComponent").unwrap_or(1);
    let space = it.dict.get_deref(b"ColorSpace", file).ok();
    let list = space.and_then(|it| it.as_array().ok());
    let name = space.and_then(|it| it.as_name().ok());
    let name = name
        .or_else(|| list?.first()?.as_name().ok())
        .unwrap_or(b"DeviceGray");
    let part = |at: usize| Some(file.dereference(list?.get(at)?).ok()?.1);
    let mut palette = None;
    let colors = match name {
        b"DeviceRGB" | b"CalRGB" | b"RGB" | b"Lab" => 3,
        b"DeviceCMYK" | b"CMYK" => 4,
        b"ICCBased" => {
            usize::try_from(number(file, &part(1)?.as_stream().ok()?.dict, b"N")?).ok()?
        }
        b"Indexed" | b"I" => {
            let table = part(3)?;
            let table = match table.as_stream() {
                Ok(it) => it.get_plain_content_with_limit(4_096).ok()?,
                Err(_) => table.as_str().ok()?.to_vec(),
            };
            // How many bytes a color has follows from how many colors there are.
            let count = usize::try_from(part(2)?.as_i64().ok()?).ok()? + 1;
            palette = Some((table.len() / count.max(1), table));
            1
        }
        _ => 1,
    };
    if !matches!(depth, 1 | 2 | 4 | 8 | 16) || !(1..=4).contains(&colors) {
        return None;
    }
    let decode = it
        .dict
        .get_deref(b"Decode", file)
        .and_then(Object::as_array)
        .ok();
    let first = decode.and_then(|it| it.first()?.as_float_f64().ok());
    let turned = palette.is_none() && first.is_some_and(|it| it > 0.5);
    let bits = usize::try_from(depth).ok()?;
    let row = (usize::try_from(width).ok()? * colors * bits).div_ceil(8);
    let most = (1_usize << bits.min(8)) - 1;
    let value = |x: usize, y: usize, color: usize| -> usize {
        let at = (x * colors + color) * bits;
        let byte = bytes.get(y * row + at / 8).copied().unwrap_or(255);
        if bits >= 8 {
            usize::from(byte)
        } else {
            (usize::from(byte) >> (8 - bits - at % 8)) & most
        }
    };
    let light = |of: &[usize]| match *of {
        [gray] => gray,
        [red, green, blue] => (red * 3 + green * 6 + blue) / 10,
        [cyan, magenta, yellow, black] => {
            255_usize.saturating_sub((cyan * 3 + magenta * 6 + yellow) / 10 + black)
        }
        _ => 255,
    };
    let out = GrayImage::from_fn(width, height, |x, y| {
        let (x, y) = (x as usize, y as usize);
        let level = if let Some((size, table)) = &palette {
            let at = value(x, y, 0) * size;
            let color = table.get(at..at + size).unwrap_or_default();
            light(&color.iter().map(|it| usize::from(*it)).collect::<Vec<_>>())
        } else {
            let mut all = [0; 4];
            for (color, out) in all.iter_mut().enumerate().take(colors) {
                *out = value(x, y, color) * 255 / most;
            }
            light(&all[..colors])
        };
        let level = u8::try_from(level).unwrap_or(255);
        Luma([if turned { 255 - level } else { level }])
    });
    Some(DynamicImage::ImageLuma8(out))
}

/// The packing of fax machines, which most scanners use for black and white.
fn fax(
    file: &lopdf::Document,
    it: &Stream,
    bytes: &[u8],
    width: u32,
    height: u32,
) -> Option<DynamicImage> {
    let how = it.dict.get_deref(b"DecodeParms", file).ok();
    // One for each packing, or only one.
    let how = how.and_then(|it| {
        it.as_dict().ok().or_else(|| {
            file.dereference(it.as_array().ok()?.last()?)
                .ok()?
                .1
                .as_dict()
                .ok()
        })
    });
    let get = |key: &[u8]| how.and_then(|it| it.get_deref(key, file).ok());
    let kind = get(b"K").and_then(|it| it.as_i64().ok()).unwrap_or(0);
    let columns = get(b"Columns")
        .and_then(|it| it.as_i64().ok())
        .unwrap_or(1_728);
    if u32::try_from(columns).ok()? != width {
        return None;
    }
    let turned = get(b"BlackIs1")
        .and_then(|it| it.as_bool().ok())
        .unwrap_or(false);
    let decode = it
        .dict
        .get_deref(b"Decode", file)
        .and_then(Object::as_array)
        .ok();
    let first = decode.and_then(|it| it.first()?.as_float_f64().ok());
    // Both at once say the same as neither.
    let turned = turned != first.is_some_and(|it| it > 0.5);
    let mut out = GrayImage::from_pixel(width, height, Luma([255]));
    let mut y = 0;
    let columns = u16::try_from(width).ok()?;
    let line = |changes: &[u16]| {
        if y < height {
            for (x, color) in (0..width).zip(fax::decoder::pels(changes, columns)) {
                if color == fax::Color::Black {
                    out.put_pixel(x, y, Luma([0]));
                }
            }
        }
        y += 1;
    };
    if kind < 0 {
        fax::decoder::decode_g4(
            bytes.iter().copied(),
            columns,
            u16::try_from(height).ok(),
            line,
        )?;
    } else if kind == 0 {
        // A page without the mark for its end still has its lines.
        let _ = fax::decoder::decode_g3(bytes.iter().copied(), line);
    } else {
        return None;
    }
    let mut out = DynamicImage::ImageLuma8(out);
    if turned {
        out.invert();
    }
    Some(out)
}

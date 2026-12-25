//! The inside of a Word, PowerPoint or Excel file: a zip archive of XML parts that name each
//! other through relationships. The file is a stranger's, so everything read out of it is counted.
//! Elements are matched by their local names, which are the same in every edition of the format.

use super::Unreadable;
use noyce_core::document::{Block, Body, Cell, Row, plain};
use roxmltree::Node;
use std::collections::HashMap;
use std::io::Read as _;

/// Most files inside one file.
pub(super) const MAX_ENTRIES: usize = 20_000;
/// Most bytes one part of XML unpacks to.
const MAX_XML: u64 = 32 * 1024 * 1024;
/// Most bytes everything read out of one file unpacks to.
const MAX_UNPACKED: u64 = 192 * 1024 * 1024;
/// Most elements and texts of one part. Together with [`MAX_XML`] this bounds the memory.
pub(super) const MAX_NODES: u32 = 3_000_000;
/// Most levels anything is followed down.
pub(super) const MAX_DEPTH: usize = 40;

pub(super) struct Entry {
    /// As it is written in the file.
    pub(super) name: String,
    pub(super) size: u64,
    pub(super) locked: bool,
    at: usize,
    packed: usize,
    method: usize,
}

/// An opened file.
pub(super) struct Package<'a> {
    bytes: &'a [u8],
    /// In the order of the file's own list.
    pub(super) entries: Vec<Entry>,
    names: HashMap<String, usize>,
    left: u64,
}

/// What one part names: a part of the file, never an address outside it.
#[derive(Debug, Clone)]
pub(super) struct Rel {
    pub(super) id: String,
    /// The last word of its type: `slide`, `comments`, `image`.
    pub(super) kind: String,
    pub(super) target: String,
}

fn number(bytes: &[u8], at: usize, len: usize) -> Option<usize> {
    let bytes = bytes.get(at..at.checked_add(len)?)?;
    Some(
        bytes
            .iter()
            .rev()
            .fold(0, |sum, it| sum << 8 | usize::from(*it)),
    )
}

impl<'a> Package<'a> {
    /// Reads the list at the end of the archive. Zip64 is only for files past 4 GB.
    pub(super) fn open(bytes: &'a [u8]) -> Result<Self, Unreadable> {
        Self::list(bytes).ok_or(Unreadable::Damaged)?
    }

    fn list(bytes: &'a [u8]) -> Option<Result<Self, Unreadable>> {
        // The list's own place is in the last record, which a comment of up to 64 KB may follow.
        let tail = bytes.len().saturating_sub(65_557);
        let end = bytes[tail..]
            .windows(4)
            .rposition(|it| it == b"PK\x05\x06")?
            + tail;
        let count = number(bytes, end + 10, 2)?;
        if count > MAX_ENTRIES {
            return Some(Err(Unreadable::TooLarge));
        }
        let mut at = number(bytes, end + 16, 4)?;
        let (mut entries, mut names) = (Vec::new(), HashMap::new());
        for _ in 0..count {
            if bytes.get(at..at + 4)? != b"PK\x01\x02" {
                return None;
            }
            let (name, extra) = (number(bytes, at + 28, 2)?, number(bytes, at + 30, 2)?);
            let comment = number(bytes, at + 32, 2)?;
            let start = at + 46;
            let named = super::text::decode(bytes.get(start..start + name)?).0;
            names.insert(named.trim_start_matches('/').to_lowercase(), entries.len());
            entries.push(Entry {
                name: named,
                size: number(bytes, at + 24, 4)? as u64,
                locked: number(bytes, at + 8, 2)? & 1 == 1,
                at: number(bytes, at + 42, 4)?,
                packed: number(bytes, at + 20, 4)?,
                method: number(bytes, at + 10, 2)?,
            });
            at = start + name + extra + comment;
        }
        Some(Ok(Self {
            bytes,
            entries,
            names,
            left: MAX_UNPACKED,
        }))
    }

    /// Up to `most` bytes of a part, and whether there were more. `None` when there is no such part.
    fn start_of(&mut self, name: &str, most: u64) -> Result<Option<(Vec<u8>, bool)>, Unreadable> {
        // Two names may differ only in their case; Office does not mind how it writes one.
        let exact = self.entries.iter().position(|it| it.name == name);
        let at = exact.or_else(|| self.names.get(&name.to_lowercase()).copied());
        let Some(entry) = at.and_then(|it| self.entries.get(it)) else {
            return Ok(None);
        };
        if entry.locked {
            return Err(Unreadable::Locked);
        }
        let head = |at| number(self.bytes, entry.at + at, 2).ok_or(Unreadable::Damaged);
        let start = entry.at + 30 + head(26)? + head(28)?;
        let packed = self.bytes.get(start..start + entry.packed);
        let packed = packed.ok_or(Unreadable::Damaged)?;
        let mut out = Vec::new();
        let most = most.min(self.left);
        if entry.method == 8 {
            let unpack = flate2::read::DeflateDecoder::new(packed);
            unpack.take(most + 1).read_to_end(&mut out)
        } else if entry.method == 0 {
            packed.take(most + 1).read_to_end(&mut out)
        } else {
            return Err(Unreadable::Packed);
        }
        .map_err(|_| Unreadable::Damaged)?;
        let more = out.len() as u64 > most;
        out.truncate(usize::try_from(most).unwrap_or(usize::MAX));
        self.left -= out.len() as u64;
        Ok(Some((out, more)))
    }

    /// A whole part, such as a picture.
    pub(super) fn bytes(&mut self, name: &str, most: u64) -> Result<Option<Vec<u8>>, Unreadable> {
        match self.start_of(name, most)? {
            Some((_, true)) => Err(Unreadable::TooLarge),
            part => Ok(part.map(|it| it.0)),
        }
    }

    /// A part as XML; empty when the file has none.
    pub(super) fn xml(&mut self, name: &str) -> Result<String, Unreadable> {
        let bytes = self.bytes(name, MAX_XML)?.unwrap_or_default();
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// A part that is one long list: past `most` bytes it ends after its last whole `item`, and
    /// `close` closes what is open. Says whether it was cut.
    pub(super) fn long_xml(
        &mut self,
        name: &str,
        most: u64,
        item: &str,
        close: &str,
    ) -> Result<(String, bool), Unreadable> {
        let (bytes, more) = self.start_of(name, most)?.unwrap_or_default();
        let mut text = String::from_utf8_lossy(&bytes).into_owned();
        if more {
            let end = text.rfind(item).ok_or(Unreadable::TooLarge)?;
            text.truncate(end + item.len());
            text.push_str(close);
        }
        Ok((text, more))
    }

    /// What `part` names; `""` is the file itself.
    pub(super) fn rels(&mut self, part: &str) -> Result<Vec<Rel>, Unreadable> {
        let (folder, file) = part.rsplit_once('/').unwrap_or(("", part));
        let text = self.xml(format!("{folder}/_rels/{file}.rels").trim_start_matches('/'))?;
        if text.is_empty() {
            return Ok(Vec::new());
        }
        let xml = parse(&text)?;
        let named = xml.descendants().filter(|it| is(*it, "Relationship"));
        let inside = named.filter(|it| attr(*it, "TargetMode") != Some("External"));
        Ok(inside
            .filter_map(|it| {
                Some(Rel {
                    id: attr(it, "Id")?.to_owned(),
                    kind: attr(it, "Type")?.rsplit('/').next()?.to_owned(),
                    target: resolve(folder, attr(it, "Target")?),
                })
            })
            .collect())
    }

    /// The part the whole file is about, such as `word/document.xml`.
    pub(super) fn main(&mut self) -> Result<Option<String>, Unreadable> {
        let rels = self.rels("")?;
        let main = rels.into_iter().find(|it| it.kind == "officeDocument");
        Ok(main.map(|it| it.target))
    }

    /// The numbers behind a chart, as a table: one row for each category.
    pub(super) fn chart(&mut self, part: &str) -> Result<Option<Block>, Unreadable> {
        let text = self.xml(part)?;
        if text.is_empty() {
            return Ok(None);
        }
        let xml = parse(&text)?;
        let find = |node: Node<'_, '_>, name: &str| -> Option<String> {
            let found = node.children().find(|it| is(*it, name))?;
            let text = texts(found, &["t", "v"]);
            // Written by a program that did not work the numbers out: say which cells they are.
            Some(if text.is_empty() {
                texts(found, &["f"])
            } else {
                text
            })
        };
        let chart = xml.descendants().find(|it| is(*it, "chart"));
        let title = chart.and_then(|it| find(it, "title")).unwrap_or_default();
        let mut head = vec![(1, String::new())];
        let mut rows: Vec<Vec<(u32, String)>> = Vec::new();
        let mut unread = Vec::new();
        for (at, series) in xml.descendants().filter(|it| is(*it, "ser")).enumerate() {
            let column = u32::try_from(at + 2).unwrap_or(u32::MAX);
            head.push((column, find(series, "tx").unwrap_or_default()));
            for (names, column) in [
                (["cat", "xVal"], (at == 0).then_some(1)),
                (["val", "yVal"], Some(column)),
            ] {
                let values = series
                    .children()
                    .find(|it| names.iter().any(|name| is(*it, name)));
                if let (0, Some(column), Some(values)) = (rows.len(), column, values) {
                    let cells = texts(values, &["f"]);
                    if !values.descendants().any(|it| is(it, "pt")) && !cells.is_empty() {
                        unread.push((column, cells));
                    }
                }
                let points = values.into_iter().flat_map(|it| it.descendants());
                for point in points.filter(|it| is(*it, "pt")) {
                    let row = attr(point, "idx").and_then(|it| it.parse().ok());
                    let (Some(row), Some(column)) = (row.filter(|it| *it < 5_000), column) else {
                        continue;
                    };
                    if rows.len() <= row {
                        rows.resize_with(row + 1, Vec::new);
                    }
                    rows[row].push((column, texts(point, &["v"])));
                }
            }
        }
        rows.insert(0, head);
        if !unread.is_empty() {
            rows.push(unread);
        }
        let cell = |(column, text): (u32, String)| Cell {
            column,
            text: plain(&text),
            ..Cell::default()
        };
        let row = |(cells, number): (Vec<_>, u32)| Row {
            number,
            cells: cells.into_iter().map(cell).collect(),
        };
        let name = if title.is_empty() { "" } else { ": " };
        Ok(Some(
            Body::Table {
                title: format!("Chart{name}{title}"),
                rows: rows.into_iter().zip(1..).map(row).collect(),
            }
            .into(),
        ))
    }

    /// The pictures and charts in a drawing, in order. `rels` are those of the part it is in.
    pub(super) fn drawn(
        &mut self,
        drawing: Node<'_, '_>,
        rels: &[Rel],
    ) -> Result<Vec<Block>, Unreadable> {
        let mut out = Vec::new();
        let mut alt = String::new();
        let target = |id: Option<&str>| rels.iter().find(|it| Some(&*it.id) == id);
        for node in within(drawing) {
            match node.tag_name().name() {
                // docPr in Word, cNvPr in PowerPoint and Excel, before the picture itself.
                "docPr" | "cNvPr" => alt = attr(node, "descr").unwrap_or_default().to_owned(),
                "blip" | "imagedata" => {
                    let id = rel_attr(node, "embed").or_else(|| rel_attr(node, "id"));
                    if let Some(it) = target(id) {
                        let (alt, entry) = (std::mem::take(&mut alt), it.target.clone());
                        out.push(Body::Picture { alt, entry }.into());
                    }
                }
                "chart" => {
                    if let Some(it) = target(rel_attr(node, "id")) {
                        out.extend(self.chart(&it.target)?);
                    }
                }
                _ => {}
            }
        }
        Ok(out)
    }
}

/// `target` as `folder` means it: `../media/a.png` or `/ppt/media/a.png`.
pub(super) fn resolve(folder: &str, target: &str) -> String {
    let mut path: Vec<&str> = if target.starts_with('/') {
        Vec::new()
    } else {
        folder.split('/').filter(|it| !it.is_empty()).collect()
    };
    for step in target.split('/') {
        match step {
            "" | "." => {}
            ".." => drop(path.pop()),
            step => path.push(step),
        }
    }
    path.join("/")
}

/// Parses a part. One that declares entities (a DTD) is refused: Office never writes any, and
/// they are how a few bytes become gigabytes.
pub(super) fn parse(text: &str) -> Result<roxmltree::Document<'_>, Unreadable> {
    let options = roxmltree::ParsingOptions {
        allow_dtd: false,
        nodes_limit: MAX_NODES,
        ..Default::default()
    };
    let text = text.trim_start_matches('\u{feff}');
    roxmltree::Document::parse_with_options(text, options).map_err(|error| match error {
        roxmltree::Error::NodesLimitReached => Unreadable::TooLarge,
        _ => Unreadable::Damaged,
    })
}

pub(super) fn is(node: Node<'_, '_>, name: &str) -> bool {
    node.is_element() && node.tag_name().name() == name
}

pub(super) fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|it| is(*it, name))
}

/// An attribute by its local name, but not one that names a relationship.
pub(super) fn attr<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    let mut all = node.attributes();
    all.find(|it| it.name() == name && !is_rel(it))
        .map(|it| it.value())
}

/// `r:id`, `r:embed`: names one of the part's relationships.
pub(super) fn rel_attr<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    let mut all = node.attributes();
    all.find(|it| it.name() == name && is_rel(it))
        .map(|it| it.value())
}

fn is_rel(it: &roxmltree::Attribute<'_, '_>) -> bool {
    it.namespace()
        .is_some_and(|it| it.ends_with("/relationships"))
}

/// Whether a switch such as `<w:b/>` or `hidden="1"` is on.
pub(super) fn on(value: Option<&str>) -> bool {
    matches!(value, Some("1" | "true" | "on"))
}

/// The elements in `node`, without the copy for older programs that repeats what is there.
pub(super) fn within<'a, 'i>(node: Node<'a, 'i>) -> impl Iterator<Item = Node<'a, 'i>> {
    let mut next = vec![node];
    std::iter::from_fn(move || {
        let node = next.pop()?;
        let inner = node
            .children()
            .filter(|it| it.is_element() && !is(*it, "Fallback"));
        let from = next.len();
        next.extend(inner);
        next[from..].reverse();
        Some(node)
    })
}

/// The text of every element called one of `names` in `node`.
pub(super) fn texts(node: Node<'_, '_>, names: &[&str]) -> String {
    let named = within(node).filter(|it| names.contains(&it.tag_name().name()));
    named.filter_map(|it| it.text()).collect()
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A zip archive of these files, packed.
    pub(in crate::documents) fn zip(files: &[(&str, &str)]) -> Vec<u8> {
        let files: Vec<_> = files.iter().map(|it| (it.0, it.1.as_bytes())).collect();
        zip_of(&files)
    }

    pub(in crate::documents) fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
        use std::io::Write as _;
        let (mut out, mut list) = (Vec::new(), Vec::new());
        for (name, text) in files {
            let mut pack = flate2::write::DeflateEncoder::new(Vec::new(), Default::default());
            pack.write_all(text).unwrap();
            let packed = pack.finish().unwrap();
            let at = u32::try_from(out.len()).unwrap();
            let mut head = vec![20, 0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 0, 0, 0];
            head.extend(u32::try_from(packed.len()).unwrap().to_le_bytes());
            head.extend(u32::try_from(text.len()).unwrap().to_le_bytes());
            head.extend(u16::try_from(name.len()).unwrap().to_le_bytes());
            head.extend([0, 0]);
            out.extend(b"PK\x03\x04");
            out.extend(&head);
            out.extend(name.as_bytes());
            out.extend(packed);
            list.extend(b"PK\x01\x02\x14\x00");
            list.extend(&head);
            list.extend([0; 10]);
            list.extend(at.to_le_bytes());
            list.extend(name.as_bytes());
        }
        let count = u16::try_from(files.len()).unwrap().to_le_bytes();
        let at = u32::try_from(out.len()).unwrap();
        let size = u32::try_from(list.len()).unwrap();
        out.extend(list);
        out.extend(b"PK\x05\x06\0\0\0\0");
        out.extend(count);
        out.extend(count);
        out.extend(size.to_le_bytes());
        out.extend(at.to_le_bytes());
        out.extend([0, 0]);
        out
    }

    #[test]
    fn names_are_found_from_where_they_are_written() {
        assert_eq!(resolve("ppt/slides", "../media/a.png"), "ppt/media/a.png");
        assert_eq!(resolve("ppt/slides", "/ppt/b.xml"), "ppt/b.xml");
        assert_eq!(resolve("", "../../../etc/passwd"), "etc/passwd");
    }

    #[test]
    fn what_unpacks_to_too_much_is_stopped_while_it_unpacks() {
        let huge = " ".repeat(usize::try_from(MAX_XML).unwrap() + 1);
        let bomb = zip(&[("a.xml", &huge)]);
        assert!(bomb.len() < 100_000);
        let mut package = Package::open(&bomb).unwrap();
        assert_eq!(package.xml("a.xml"), Err(Unreadable::TooLarge));
        // Many parts, each small enough: the sum counts.
        let mut read = || package.start_of("a.xml", MAX_XML).unwrap().unwrap().0.len();
        assert!((0..10).map(|_| read()).sum::<usize>() < usize::try_from(MAX_UNPACKED).unwrap());
        assert_eq!(read(), 0);
    }

    #[test]
    fn entities_and_deep_nesting_do_no_harm() {
        let entities = "<!DOCTYPE a [<!ENTITY b \"bbbb\"><!ENTITY c \"&b;&b;&b;\">]><a>&c;</a>";
        assert!(parse(entities).is_err());
        let deep = format!("{}x{}", "<a>".repeat(200_000), "</a>".repeat(200_000));
        assert_eq!(texts(parse(&deep).unwrap().root(), &["a"]), "x");
    }

    #[test]
    fn a_torn_archive_is_refused_and_never_read_past_its_end() {
        let whole = zip(&[("a.xml", "<a>words</a>"), ("b.xml", "<b/>")]);
        assert_eq!(
            Package::open(&whole).unwrap().xml("a.xml").unwrap(),
            "<a>words</a>"
        );
        // The last two bytes only say how long the comment is.
        for end in 0..whole.len() - 2 {
            assert!(Package::open(&whole[..end]).is_err());
        }
        for at in 0..whole.len() {
            let mut bent = whole.clone();
            bent[at] = 0xff;
            if let Ok(mut it) = Package::open(&bent) {
                let _ = it.xml("a.xml");
            }
        }
    }
}

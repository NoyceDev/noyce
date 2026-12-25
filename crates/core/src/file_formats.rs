//! Every kind of file Noyce opens, in one list.
//!
//! What can be attached, how a file is shown, the composer's file picker and the page of
//! supported formats in the docs all come from [`FORMATS`]. The website and the console read it
//! as `web/file-formats.json`, which a test here writes and compares, so none of them goes stale.

use crate::file_preview::PreviewKind::{
    self, Audio, Code, Csv, Document, Image, Json, Markdown, Pdf, Svg, Text, Video,
};
use serde::Serialize;

/// Files that are opened the same way.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Format {
    /// The list it is in, for people.
    pub group: &'static str,
    /// What people call it.
    pub name: &'static str,
    /// The ends of such file names, in lower case and without the dot.
    pub extensions: &'static [&'static str],
    /// How the console shows it.
    pub kind: PreviewKind,
    /// Its MIME type.
    #[serde(skip)]
    pub mime_type: &'static str,
    /// What of it agents and the viewer get.
    pub reads: &'static str,
}

const fn row(
    group: &'static str,
    name: &'static str,
    extensions: &'static [&'static str],
    kind: PreviewKind,
    mime_type: &'static str,
    reads: &'static str,
) -> Format {
    Format {
        group,
        name,
        extensions,
        kind,
        mime_type,
        reads,
    }
}

const TEXT: &str = "Text and code";
const DOCUMENTS: &str = "Documents";
const DATA: &str = "Data and notebooks";
const MAIL: &str = "Email and archives";
const PICTURES: &str = "Pictures";
const MEDIA: &str = "Video and sound";
const DESIGNS: &str = "Drawings and designs";
const PLAIN: &str = "text/plain";

/// Every format, in the order the docs list them.
#[rustfmt::skip]
pub const FORMATS: &[Format] = &[
    row(TEXT, "Plain text, logs and subtitles", &["txt", "log", "srt", "vtt"], Text, PLAIN,
        "The text, in any common encoding. A large one is searched and shown in pieces."),
    row(TEXT, "Markdown", &["md"], Markdown, "text/markdown", "The text; the viewer draws it."),
    row(TEXT, "JSON and JSON Lines", &["json", "jsonl", "ndjson"], Json, "application/json", "The text."),
    row(TEXT, "XML, YAML, TOML and SQL", &["xml", "yaml", "yml", "toml", "sql"], Code, PLAIN, "The text, with colors in the viewer."),
    row(TEXT, "Web pages", &["html", "htm"], Code, PLAIN,
        "The source, and for agents also its headings, lists and tables as text. Nothing in it runs or loads."),
    row(DOCUMENTS, "PDF", &["pdf"], Pdf, "application/pdf", "Pages, bookmarks, form fields and comments. Pages that are pictures, such as a scan, are read with the text recognition of the computer."),
    row(DOCUMENTS, "Word", &["docx"], Document, "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "Text, tables, pictures, comments, footnotes and tracked changes."),
    row(DOCUMENTS, "PowerPoint", &["pptx"], Document, "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "Slides with their notes, tables, charts and pictures."),
    row(DOCUMENTS, "Excel", &["xlsx"], Document, "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "Every sheet with values, formulas and comments."),
    row(DOCUMENTS, "Word and PowerPoint 97 to 2003", &["doc", "ppt"], Document, "application/x-ole-storage",
        "The words, comments and speaker notes. Pictures are left out."),
    row(DOCUMENTS, "Excel 97 to 2003 and binary Excel", &["xls", "xlsb"], Document, "application/vnd.ms-excel",
        "Every sheet with values and formulas."),
    row(DOCUMENTS, "OpenDocument", &["odt", "ods", "odp"], Document, "application/vnd.oasis.opendocument.text",
        "Text, tables, pictures, comments and footnotes, sheets with formulas, and slides with their notes."),
    row(DOCUMENTS, "Rich Text", &["rtf"], Document, "application/rtf", "Text and tables. Pictures are left out."),
    row(DOCUMENTS, "Electronic books", &["epub"], Document, "application/epub+zip", "The chapters in order, with their pictures."),
    row(DOCUMENTS, "Apple Pages, Numbers and Keynote", &["pages", "numbers", "key"], Document, "application/x-iwork",
        "The preview in the file and the words Noyce finds, which may be incomplete. Export as PDF or Office for all of it."),
    row(DATA, "Jupyter notebooks", &["ipynb"], Document, "application/x-ipynb+json",
        "Cells in order with their numbers, code, text, tables and plots. Very long outputs are cut."),
    row(DATA, "CSV and TSV", &["csv", "tsv"], Csv, "text/csv",
        "A table. The separator and the encoding are found by themselves."),
    row(DATA, "SQLite", &["db", "sqlite", "sqlite3"], Document, "application/vnd.sqlite3",
        "Tables, their columns and definitions, and the first 200 rows of each. The file is never changed."),
    row(DATA, "Parquet", &["parquet"], Document, "application/vnd.apache.parquet", "The columns and the first 200 rows."),
    row(MAIL, "Email", &["eml", "msg"], Document, "message/rfc822",
        "Who it is from and to, its text, and the files attached to it. Each one opens on its own."),
    row(MAIL, "Saved web pages", &["mht", "mhtml"], Document, "multipart/related", "The text and pictures of the page."),
    row(MAIL, "Archives", &["zip", "tar", "tgz", "gz", "7z"], Document, "application/zip",
        "The list of files in it. One file at a time is opened; nothing is unpacked to the disk."),
    row(PICTURES, "PNG, JPEG, WebP and GIF", &["png", "jpg", "jpeg", "webp", "gif"], Image, "",
        "The picture, and the words in it with Text. Agents get a smaller copy of a very large one, and one that is turned the right way."),
    row(PICTURES, "SVG", &["svg"], Svg, "image/svg+xml", "The drawing, a PNG of it for agents, and the words in it."),
    row(PICTURES, "BMP and ICO", &["bmp", "ico"], Image, "", "The picture, with a PNG or JPEG copy for agents."),
    row(PICTURES, "TIFF", &["tif", "tiff"], Image, "image/tiff", "The first page, with a PNG or JPEG copy for agents."),
    row(PICTURES, "HEIC, HEIF and AVIF", &["heic", "heif", "avif"], Image, "",
        "The picture, with a PNG or JPEG copy for agents. The computer's own tools open it: see below the list."),
    row(MEDIA, "Video", &["mp4", "mov", "webm", "mkv", "avi"], Video, "",
        "Pictures of its frames with their times, what changes on the picture, and what is said. Needs ffmpeg: see below the list."),
    row(MEDIA, "Sound", &["mp3", "wav", "m4a", "ogg", "flac"], Audio, "",
        "What is said, with the times. Needs ffmpeg: see below the list."),
    row(DESIGNS, "Photoshop", &["psd", "psb"], Document, "image/vnd.adobe.photoshop",
        "The flattened picture, also as a PNG for agents, and the layers with their names and texts."),
    row(DESIGNS, "Sketch", &["sketch"], Document, "application/x-sketch",
        "The preview in the file, also for agents, and the pages with their layers and texts."),
    row(DESIGNS, "Figma", &["fig"], Document, "application/x-figma",
        "The preview in the file. Export frames as PNG, SVG or PDF for the rest: Figma does not publish its format."),
    row(DESIGNS, "draw.io", &["drawio", "dio"], Document, "application/vnd.jgraph.mxfile",
        "Every page with its shapes, their words and what is connected to what."),
    row(DESIGNS, "Mermaid and PlantUML", &["mmd", "mermaid", "puml", "plantuml", "pu"], Code, PLAIN, "The source."),
];

/// The format of files whose names end in `extension`, which is in lower case.
#[must_use]
pub fn by_extension(extension: &str) -> Option<&'static Format> {
    FORMATS.iter().find(|it| it.extensions.contains(&extension))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_preview::classify;

    #[test]
    fn every_format_is_shown_the_way_the_list_says() {
        let mut seen = std::collections::HashSet::new();
        for format in FORMATS {
            for extension in format.extensions {
                assert!(seen.insert(extension), "{extension} is listed twice");
                let policy = classify(&format!("a.{extension}"), b"");
                assert_eq!(policy.kind, format.kind, "{extension}");
            }
        }
    }

    /// Run with `UPDATE_FORMATS=1` after changing the list.
    #[test]
    fn the_website_and_the_console_have_the_same_list() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../web/file-formats.json");
        let list = serde_json::to_string_pretty(FORMATS).unwrap() + "\n";
        if std::env::var_os("UPDATE_FORMATS").is_some() {
            std::fs::write(path, &list).unwrap();
        }
        let there = std::fs::read_to_string(path).unwrap_or_default();
        assert!(
            there.replace("\r\n", "\n") == list,
            "web/file-formats.json is out of date: run this test with UPDATE_FORMATS=1, then node scripts/build-local-console.mjs"
        );
    }
}

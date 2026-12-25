//! Electronic books: the chapters of an epub in the order they are read.

use super::package::{Package, attr, is, parse};
use super::{Unreadable, html};
use noyce_core::document::{Body, Document, Fact, Part, clip, words};
use std::collections::HashMap;

/// Most chapters.
const CHAPTERS: usize = 2_000;

/// `link` as the page in `folder` means it.
fn place(folder: &str, link: &str) -> Option<String> {
    let link = link.split(['#', '?']).next().unwrap_or_default();
    if link.is_empty() || link.contains(':') {
        return None;
    }
    let link = crate::workspace_files::percent_decode(link)?;
    Some(super::package::resolve(folder, &link))
}

pub(super) fn read(package: &mut Package<'_>) -> Result<Document, Unreadable> {
    let container = package.xml("META-INF/container.xml")?;
    let container = parse(&container)?;
    let main = container.descendants().find(|it| is(*it, "rootfile"));
    let main = main
        .and_then(|it| attr(it, "full-path"))
        .ok_or(Unreadable::Damaged)?;
    let folder = main.rsplit_once('/').map_or("", |it| it.0);
    let text = package.xml(main)?;
    let xml = parse(&text)?;
    // Shops lock books with this; one that only hides its fonts reads as any other.
    let locked = package
        .entries
        .iter()
        .any(|it| it.name.eq_ignore_ascii_case("META-INF/rights.xml"));
    if locked {
        return Err(Unreadable::Locked);
    }
    let mut out = Document::default();
    for (name, tag) in [
        ("Title", "title"),
        ("Author", "creator"),
        ("Language", "language"),
    ] {
        let said = xml
            .descendants()
            .filter(|it| is(*it, tag))
            .filter_map(|it| it.text());
        out.facts.extend(said.map(|it| Fact {
            group: "Book".to_owned(),
            name: name.to_owned(),
            value: clip(it.trim()),
        }));
    }
    let items = xml.descendants().filter(|it| is(*it, "item"));
    let items: HashMap<_, _> = items
        .filter_map(|it| Some((attr(it, "id")?, attr(it, "href")?)))
        .collect();
    let order = xml.descendants().filter(|it| is(*it, "itemref"));
    let mut missing = 0;
    for id in order.filter_map(|it| attr(it, "idref")).take(CHAPTERS) {
        let page = items.get(id).and_then(|it| place(folder, it));
        let Some(page) = page.filter(|it| package.entries.iter().any(|entry| entry.name == *it))
        else {
            missing += 1;
            continue;
        };
        let text = package.xml(&page)?;
        let folder = page.rsplit_once('/').map_or("", |it| it.0);
        let blocks = html::with_pictures(&text, |src| place(folder, src));
        if blocks.is_empty() {
            continue;
        }
        let heading = blocks.iter().find_map(|it| match &it.body {
            Body::Heading { text, .. } => Some(clip(&words(text))),
            _ => None,
        });
        let number = out.parts.len() + 1;
        out.parts.push(Part {
            name: heading.unwrap_or_else(|| format!("Section {number}")),
            blocks,
            ..Part::default()
        });
    }
    if missing > 0 {
        out.notes
            .push(format!("Chapters missing in this file: {missing}."));
    }
    if out.parts.is_empty() {
        return Err(Unreadable::Damaged);
    }
    Ok(out)
}

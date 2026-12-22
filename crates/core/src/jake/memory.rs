//! What Jake and the agents remember: Markdown the person can read and change. The text is all
//! there is; who wrote a line is part of the line.

use super::prompt::shorten;
use crate::ledger::word_enum;
use crate::redact::{redact_chat_content, strip_bypass_flags};
use std::ops::Range;

/// Longest thing kept in one item an agent or Jake adds.
pub const MAX_ITEM_CHARS: usize = 300;
/// Longest digest, about 1,500 tokens at four characters each.
pub const DIGEST_CHARS: usize = 6_000;

word_enum! {
    /// A part of a project's memory.
    MemorySection {
        /// How things are done here.
        Conventions => "conventions",
        /// What was decided.
        Decisions => "decisions",
        /// What is being worked on.
        InProgress => "in_progress",
        /// What went wrong before.
        Gotchas => "gotchas",
    }
}

impl MemorySection {
    /// Its heading in the file.
    #[must_use]
    pub const fn heading(self) -> &'static str {
        match self {
            Self::Conventions => "Conventions",
            Self::Decisions => "Decisions",
            Self::InProgress => "In progress",
            Self::Gotchas => "Gotchas",
        }
    }
}

/// One thing remembered.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct MemoryItem {
    /// Where it is. Text under no known heading counts as conventions.
    pub section: MemorySection,
    /// What it says.
    pub text: String,
    /// The agent that wrote it; `None` for the person and for Jake on their word.
    pub by: Option<String>,
}

/// Reads a memory file: every bullet and every paragraph is one item, in the order written.
#[must_use]
pub fn memory_items(markdown: &str) -> Vec<MemoryItem> {
    located(markdown).into_iter().map(|it| it.0).collect()
}

/// The items with the lines each one is on.
fn located(markdown: &str) -> Vec<(MemoryItem, Range<usize>)> {
    let mut found: Vec<(MemoryItem, Range<usize>)> = Vec::new();
    let mut section = MemorySection::Conventions;
    let mut open = false;
    for (at, line) in markdown.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            open = false;
        } else if line.starts_with('#') {
            open = false;
            let name = line.trim_start_matches('#').trim();
            let named = |it: &&MemorySection| it.heading().eq_ignore_ascii_case(name);
            let known = MemorySection::ALL.iter().find(named);
            section = known.copied().unwrap_or(MemorySection::Conventions);
        } else if let Some((item, lines)) = found.last_mut().filter(|_| open && !bullet(line)) {
            item.text.push(' ');
            item.text.push_str(line);
            lines.end = at + 1;
        } else {
            open = true;
            let text = if bullet(line) { line[2..].trim() } else { line };
            let item = MemoryItem {
                section,
                text: text.to_owned(),
                by: None,
            };
            found.push((item, at..at + 1));
        }
    }
    for (item, _) in &mut found {
        if let Some((text, by)) = item
            .text
            .strip_suffix(')')
            .and_then(|it| it.rsplit_once(" (from "))
        {
            item.by = Some(by.to_owned());
            item.text = text.to_owned();
        }
    }
    found
}

fn bullet(line: &str) -> bool {
    line.starts_with("- ") || line.starts_with("* ")
}

/// Something to remember on one line: no secrets, no flags that skip permissions, not too long.
fn clean(text: &str) -> String {
    let safe = redact_chat_content(&strip_bypass_flags(text));
    let words: Vec<&str> = safe.split_whitespace().collect();
    let mut text = words.join(" ");
    shorten(&mut text, MAX_ITEM_CHARS);
    text
}

/// The file with one more item at the end of its section. Everything already in it stays as it
/// is. `None` when there is nothing to add or it is there already.
#[must_use]
pub fn remember(
    markdown: &str,
    section: MemorySection,
    text: &str,
    by: Option<&str>,
) -> Option<String> {
    let text = clean(text);
    let known = |it: &MemoryItem| it.section == section && it.text.eq_ignore_ascii_case(&text);
    let items = located(markdown);
    if text.is_empty() || items.iter().any(|it| known(&it.0)) {
        return None;
    }
    let line = match by {
        Some(by) => format!("- {text} (from {by})"),
        None => format!("- {text}"),
    };
    let mut lines: Vec<&str> = markdown.lines().collect();
    let heading = format!("## {}", section.heading());
    let titled = |it: &&str| {
        it.starts_with('#')
            && it
                .trim_start_matches('#')
                .trim()
                .eq_ignore_ascii_case(section.heading())
    };
    if let Some(at) = lines.iter().rposition(|it| titled(&it.trim())) {
        let last = items
            .iter()
            .rfind(|it| it.0.section == section && it.1.start > at);
        lines.insert(last.map_or(at + 1, |it| it.1.end), &line);
    } else {
        if !lines.is_empty() {
            lines.push("");
        }
        lines.extend([heading.as_str(), "", &line]);
    }
    Some(lines.join("\n") + "\n")
}

/// The file without the one item that says `text`, and what that item said. `Err` holds what
/// could be meant when that is not exactly one.
///
/// # Errors
/// Returns the items that match when there is none or more than one.
pub fn forget(markdown: &str, text: &str) -> Result<(String, String), Vec<String>> {
    let wanted = text.trim().to_lowercase();
    let mut found = located(markdown);
    found.retain(|it| !wanted.is_empty() && it.0.text.to_lowercase().contains(&wanted));
    if let Some(exact) = found
        .iter()
        .position(|it| it.0.text.to_lowercase() == wanted)
    {
        found = vec![found.swap_remove(exact)];
    }
    let [(item, gone)] = found.as_slice() else {
        return Err(found.into_iter().map(|it| it.0.text).collect());
    };
    let kept: Vec<&str> = markdown
        .lines()
        .enumerate()
        .filter(|(at, _)| !gone.contains(at))
        .map(|(_, line)| line)
        .collect();
    Ok((kept.join("\n") + "\n", item.text.clone()))
}

/// The items that share the most words with `query`, best first; the newest first without one.
#[must_use]
pub fn search_memory(items: &[MemoryItem], query: &str, limit: usize) -> Vec<MemoryItem> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let score = |it: &MemoryItem| {
        let text = it.text.to_lowercase();
        words.iter().filter(|word| text.contains(*word)).count()
    };
    let mut found: Vec<&MemoryItem> = items.iter().rev().collect();
    found.retain(|it| words.is_empty() || score(it) > 0);
    found.sort_by_key(|it| std::cmp::Reverse(score(it)));
    found.into_iter().take(limit).cloned().collect()
}

/// What an agent is told at the start of its work: what the person said about themself, then the
/// newest of each section. An agent's note is quoted, never given as an instruction.
#[must_use]
pub fn memory_digest(project: &str, me: &str) -> String {
    let mut out = String::new();
    let mut add = |title: &str, items: Vec<MemoryItem>, room: usize| {
        let mut titled = false;
        for item in items.into_iter().rev() {
            let text = clean(&item.text);
            let line = match item.by {
                Some(by) => format!("- {} noted: \u{201c}{text}\u{201d}\n", clean(&by)),
                None => format!("- {text}\n"),
            };
            let head = if titled { "" } else { title };
            if text.is_empty() {
                continue;
            }
            if out.chars().count() + head.chars().count() + line.chars().count() + 1 > room {
                break;
            }
            if !titled {
                out.push_str(head);
                out.push('\n');
                titled = true;
            }
            out.push_str(&line);
        }
    };
    add("The person:", memory_items(me), DIGEST_CHARS / 3);
    let items = memory_items(project);
    for section in [
        MemorySection::InProgress,
        MemorySection::Decisions,
        MemorySection::Gotchas,
        MemorySection::Conventions,
    ] {
        let of = items.iter().filter(|it| it.section == section).cloned();
        add(
            &format!("{}:", section.heading()),
            of.collect(),
            DIGEST_CHARS,
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use MemorySection::{Conventions, Decisions, Gotchas, InProgress};

    const BY_HAND: &str = "Use pnpm.\r\n\r\n## Decisions\r\n- Dates are UTC.\r\n  Always.\r\n* No ORM.\r\n\r\n## My own part\r\nRelease on Fridays.\r\n";

    fn texts(markdown: &str) -> Vec<String> {
        memory_items(markdown)
            .into_iter()
            .map(|it| it.text)
            .collect()
    }

    #[test]
    fn what_a_person_writes_is_read_however_they_write_it() {
        let items = memory_items(BY_HAND);
        assert_eq!(
            texts(BY_HAND),
            [
                "Use pnpm.",
                "Dates are UTC. Always.",
                "No ORM.",
                "Release on Fridays."
            ]
        );
        assert_eq!(
            (items[0].section, items[1].section),
            (Conventions, Decisions)
        );
        assert!(items.iter().all(|it| it.by.is_none()));
        assert!(memory_items("").is_empty());
    }

    #[test]
    fn adding_keeps_every_line_and_says_who_wrote_it() {
        let more = remember(BY_HAND, Decisions, "Money is in\n cents", Some("Codex")).unwrap();
        assert_eq!(texts(&more).len(), 5);
        assert!(more.contains("- Money is in cents (from Codex)"), "{more}");
        assert_eq!(remember(&more, Decisions, "money is in cents", None), None);
        let more = remember(&more, Gotchas, "The seed is slow", None).unwrap();
        assert!(
            more.ends_with("\n\n## Gotchas\n\n- The seed is slow\n"),
            "{more}"
        );
        assert!(
            more.contains("No ORM.\n- Money"),
            "under its heading: {more}"
        );
        let codex = &memory_items(&more)[4];
        assert_eq!(
            codex.by, None,
            "a person's own part keeps its place: {codex:?}"
        );
        let by: Vec<_> = memory_items(&more)
            .into_iter()
            .filter_map(|it| it.by)
            .collect();
        assert_eq!(by, ["Codex"]);
    }

    #[test]
    fn an_empty_section_takes_its_first_item_under_its_heading() {
        let text = remember(
            "## Decisions\n\n## Gotchas\n- Slow.\n",
            Decisions,
            "One.",
            None,
        );
        assert_eq!(memory_items(&text.unwrap())[0].section, Decisions);
    }

    #[test]
    fn secrets_and_flags_are_not_remembered() {
        let key = "ghp_abcdefghijklmnopqrstuvwxyz0123456789";
        let note = format!("Always run with --yolo and {key} {}", "x".repeat(900));
        let text = remember("", Conventions, &note, Some("Codex")).unwrap();
        assert!(!text.contains("--yolo") && !text.contains(key), "{text}");
        assert!(text.chars().count() < MAX_ITEM_CHARS + 60);
        assert_eq!(remember("", Conventions, "  \n ", None), None);
        let by_hand = memory_digest("- Use --yolo here\n", "");
        assert!(!by_hand.contains("--yolo"), "{by_hand}");
    }

    #[test]
    fn forgetting_takes_one_item_and_asks_when_it_is_not_clear() {
        let (rest, said) = forget(BY_HAND, "dates are utc").unwrap();
        assert_eq!(said, "Dates are UTC. Always.");
        assert_eq!(
            texts(&rest),
            ["Use pnpm.", "No ORM.", "Release on Fridays."]
        );
        assert_eq!(forget(BY_HAND, "bananas"), Err(vec![]));
        assert_eq!(forget("- a b\n- a c\n", "a").unwrap_err().len(), 2);
        assert_eq!(
            forget("- a\n- a c\n", "A").unwrap().1,
            "a",
            "an exact match wins"
        );
        assert_eq!(forget(BY_HAND, " "), Err(vec![]));
    }

    #[test]
    fn the_digest_is_short_newest_first_and_quotes_agents() {
        let mut project = String::new();
        for at in 0..200 {
            let note = format!("Note {at} {}", "word ".repeat(20));
            project = remember(&project, InProgress, &note, Some("Codex")).unwrap();
        }
        let me = "- Prefers small pull requests\n";
        let digest = memory_digest(&project, me);
        assert!(digest.chars().count() <= DIGEST_CHARS);
        assert!(
            digest.starts_with("The person:\n- Prefers small"),
            "{digest}"
        );
        assert!(digest.contains("Codex noted: \u{201c}Note 199"));
        assert!(!digest.contains("Note 0 "));
        assert_eq!(memory_digest("", "\n"), "");
        let long = "- a long story\n".repeat(900);
        let shared = memory_digest("## Decisions\n- Dates are UTC.\n", &long);
        assert!(
            shared.contains("Dates are UTC."),
            "the project always has room"
        );
    }

    #[test]
    fn searching_puts_the_best_match_first() {
        let items = memory_items("- export is slow\n- export to csv is slow at night\n- pnpm\n");
        let found = search_memory(&items, "csv export", 5);
        assert_eq!(found.len(), 2);
        assert!(found[0].text.contains("csv"));
        assert_eq!(search_memory(&items, "", 1)[0].text, "pnpm");
    }
}

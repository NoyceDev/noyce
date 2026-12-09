//! Chat titles and previews derived from the person's own words.
//!
//! Prompts sent from IDE extensions and agent harnesses often start with wrapper blocks: the
//! open file, the selection, pasted text, system reminders or slash-command records. Those are
//! context, not what the person asked, so they never become a chat's title or preview. This only
//! shapes labels; the transcript and what the agent receives are unchanged.

/// Longest title or preview, in characters, including a trailing `...` when shortened.
pub const MAX_TITLE_CHARS: usize = 72;

/// Wrapper blocks that carry harness or IDE context, removed whole. Tags starting with `ide_`
/// (`ide_selection`, `ide_opened_file`, `ide_diagnostics`, ...) are context too.
const CONTEXT_TAGS: [&str; 15] = [
    "system-reminder",
    "local-command-caveat",
    "local-command-stdout",
    "local-command-stderr",
    "bash-stdout",
    "bash-stderr",
    "task-notification",
    "agent-message",
    "user-prompt-submit-hook",
    "environment_context",
    "user_instructions",
    "spawnt_context",
    "noyce_side_chat",
    "noyce_tools",
    "command-message",
];

/// Derives a one-line title from a user prompt, or `None` when it holds no words of the person's.
///
/// Wrapper tags count only where they open a line, so a tag named mid-sentence stays as written.
/// Context blocks are dropped whole. A slash-command record reads as the command typed, and a
/// `!` shell or `#` memory prompt reads as `! <command>` or `# <note>`. Pasted
/// text gives way to the person's own words around it; a message that is only a paste uses
/// its first meaningful line. Whitespace collapses and long titles end at a word.
#[must_use]
pub fn title_from_prompt(text: &str) -> Option<String> {
    derive(text).0
}

/// Cleans a stored or native title for display, so titles saved before this cleanup existed
/// (or labels a source app derived from a wrapped prompt) read cleanly without a repair step.
/// A title without wrapper markup is kept as saved, apart from surrounding whitespace.
#[must_use]
pub fn clean_title(title: Option<&str>) -> Option<String> {
    let title = title?;
    match derive(title) {
        (shown, true) => shown,
        (_, false) => Some(title.trim().to_owned()).filter(|title| !title.is_empty()),
    }
}

/// The title and whether any wrapper markup was removed to reach it.
fn derive(original: &str) -> (Option<String>, bool) {
    let text = crate::redact::clean_user_text(original).trim_start();
    let mut wrapped = text.len() != original.trim_start().len();
    wrapped |=
        text.starts_with("Pasted text:") || text.lines().next().is_some_and(title_boilerplate);
    let text = if text.starts_with("# Files pasted by the user:")
        || text.starts_with("# Files mentioned by the user:")
    {
        wrapped = true;
        text.split_once("## My request:")
            .map_or("", |(_, request)| request)
    } else {
        text
    };
    let (text, images) = crate::redact::strip_image_tags(text);
    wrapped |= !images.is_empty();
    let mut words = String::with_capacity(text.len());
    let mut paste = None;
    let mut command = None;
    let mut args = None;
    let mut typed = None;
    let mut rest = text.as_str();
    while let Some(at) = rest.find('<') {
        words.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let name_len = after
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
            .unwrap_or(after.len());
        let name = &after[..name_len];
        let bounded = matches!(
            after[name_len..].chars().next(),
            None | Some('>' | '/' | ' ' | '\t' | '\r' | '\n')
        );
        let known = name.starts_with("ide_")
            || matches!(
                name,
                "pasted_content"
                    | "command-name"
                    | "command-args"
                    | "bash-input"
                    | "user-memory-input"
            )
            || CONTEXT_TAGS.contains(&name);
        // Wrappers open a line; a tag name inside a sentence is the person's own words.
        let line_start = words
            .rsplit('\n')
            .next()
            .is_none_or(|line| line.trim().is_empty());
        if !known || !bounded || !line_start {
            words.push('<');
            rest = after;
            continue;
        }
        // A block cut off by a bounded history read runs to the end of the text.
        let Some(open_end) = after.find('>') else {
            if words.trim().is_empty() {
                wrapped = true;
                rest = "";
                break;
            }
            words.push('<');
            rest = after;
            continue;
        };
        let inside = &after[open_end + 1..];
        let close = format!("</{name}>");
        let (body, next) = if after[..open_end].ends_with('/') {
            ("", inside)
        } else if let Some(end) = inside.find(&close) {
            (&inside[..end], &inside[end + close.len()..])
        } else if words.trim().is_empty() && !inside.starts_with(' ') {
            // Only a block that opens the text can be one cut off by a bounded history read;
            // `<tag> word` with a space reads as prose about the tag.
            (inside, "")
        } else {
            words.push('<');
            rest = after;
            continue;
        };
        wrapped = true;
        match name {
            "pasted_content" if paste.is_none() => paste = first_line(body),
            "command-name" => command = first_line(body),
            "command-args" => args = first_line(body),
            "bash-input" => typed = first_line(body).map(|line| format!("! {line}")),
            "user-memory-input" => typed = first_line(body).map(|line| format!("# {line}")),
            _ => {}
        }
        words.push('\n');
        rest = next;
    }
    words.push_str(rest);
    let title = first_line(&words)
        .or_else(|| {
            command.map(|name| {
                let name = if name.starts_with('/') {
                    name
                } else {
                    format!("/{name}")
                };
                args.map_or_else(|| name.clone(), |args| format!("{name} {args}"))
            })
        })
        .or(typed)
        .or(paste);
    (title.map(|title| shorten(&title)), wrapped)
}

/// The first nonblank line with its whitespace collapsed.
fn first_line(text: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .map(|line| line.strip_prefix("Pasted text:").unwrap_or(line).trim())
        .filter(|line| !title_boilerplate(line))
        .map(|line| line.trim_start_matches('#').trim())
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .find(|line| !line.is_empty())
}

fn title_boilerplate(line: &str) -> bool {
    let lower = line.trim().to_ascii_lowercase();
    lower.starts_with("you are a ")
        || lower.starts_with("you are an ")
        || (lower.starts_with("read ")
            && (lower.contains(".md ") || lower.contains(".txt "))
            && (lower.contains(" and execute")
                || lower.contains(" and implement")
                || lower.contains(" and complete")))
}

/// Bounds a title to [`MAX_TITLE_CHARS`], ending at a word where one ends late enough.
fn shorten(title: &str) -> String {
    if title.chars().count() <= MAX_TITLE_CHARS {
        return title.to_owned();
    }
    let keep = MAX_TITLE_CHARS - 3;
    let prefix: String = title.chars().take(keep).collect();
    let cut = match prefix.rfind(' ') {
        Some(space) if prefix[..space].chars().count() >= keep / 2 => &prefix[..space],
        _ => prefix.as_str(),
    };
    format!(
        "{}...",
        cut.trim_end_matches(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | ':' | '-'))
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn title(text: &str) -> Option<String> {
        title_from_prompt(text)
    }

    #[test]
    fn ide_selection_gives_way_to_the_question() {
        let prompt = "<ide_selection>The user selected the lines 12 to 15 from c:\\Users\\dev\\shop\\src\\cart.ts:\nexport function total(items: Item[]) {\n  return items.reduce((sum, i) => sum + i.price, 0);\n}\n\nThis may or may not be related to the current task.</ide_selection>\nwhy does total() ignore the quantity field?";
        assert_eq!(
            title(prompt).as_deref(),
            Some("why does total() ignore the quantity field?")
        );
    }

    #[test]
    fn opened_file_and_selection_together_are_skipped() {
        let prompt = "<ide_opened_file>The user opened the file c:\\Users\\dev\\shop\\src\\cart.ts in the IDE. This may or may not be related to the current task.</ide_opened_file>\n<ide_selection>The user selected the lines 3 to 4 from c:\\Users\\dev\\shop\\src\\cart.ts:\nconst tax = 0.2;\n</ide_selection>\n\nAdd a unit test for the cart total";
        assert_eq!(
            title(prompt).as_deref(),
            Some("Add a unit test for the cart total")
        );
    }

    #[test]
    fn a_paste_alone_is_named_by_its_first_line() {
        let prompt = "<pasted_content id=\"p1\" lines=\"42\">\nerror[E0382]: borrow of moved value: `config`\n  --> src/main.rs:14:20\n   |\n12 |     let config = load();\n</pasted_content>";
        assert_eq!(
            title(prompt).as_deref(),
            Some("error[E0382]: borrow of moved value: `config`")
        );
    }

    #[test]
    fn boilerplate_gives_way_to_the_first_meaningful_heading() {
        assert_eq!(title("Pasted text: You are an experienced developer.\n\n# Fix queue ordering\nKeep each turn separate").as_deref(), Some("Fix queue ordering"));
        assert_eq!(
            title("Read .noyce/worker/TASK.md and execute all items.\n## Backend queue fixes")
                .as_deref(),
            Some("Backend queue fixes")
        );
        assert_eq!(
            title("Read .noyce/worker/TASK.md and execute all items."),
            None
        );
        assert_eq!(
            title("Pasted text: Repair the parser").as_deref(),
            Some("Repair the parser")
        );
    }

    #[test]
    fn words_around_a_paste_win_over_the_paste() {
        let prompt = "Can you explain this stack trace?\n<pasted_content id=\"p2\">\nTraceback (most recent call last):\n  File \"app.py\", line 3\n</pasted_content>";
        assert_eq!(
            title(prompt).as_deref(),
            Some("Can you explain this stack trace?")
        );
        let after =
            "<pasted_content id=\"p3\">KeyError: 'user'</pasted_content>\n\nfix   this\tplease";
        assert_eq!(title(after).as_deref(), Some("fix this please"));
    }

    #[test]
    fn system_reminder_first_is_skipped() {
        let prompt = "<system-reminder>\nThe user's IDE reports 2 diagnostics in src/config.ts.\n</system-reminder>\nRename the helper to parseConfig";
        assert_eq!(
            title(prompt).as_deref(),
            Some("Rename the helper to parseConfig")
        );
    }

    #[test]
    fn slash_command_reads_as_the_command_typed() {
        let prompt = "<command-message>review</command-message>\n<command-name>/review</command-name>\n<command-args>the payment retry logic</command-args>";
        assert_eq!(
            title(prompt).as_deref(),
            Some("/review the payment retry logic")
        );
        assert_eq!(
            title("<command-name>compact</command-name><command-args></command-args>").as_deref(),
            Some("/compact")
        );
    }

    #[test]
    fn long_titles_end_at_a_word() {
        let prompt = "Please refactor the websocket reconnect logic so that it backs off exponentially and resets after success";
        let shown = title(prompt).expect("title");
        assert_eq!(
            shown,
            "Please refactor the websocket reconnect logic so that it backs off..."
        );
        assert!(shown.chars().count() <= MAX_TITLE_CHARS);
        let word = "x".repeat(100);
        assert_eq!(
            title(&word).map(|t| t.chars().count()),
            Some(MAX_TITLE_CHARS)
        );
    }

    #[test]
    fn context_only_or_cut_off_wrappers_give_no_title() {
        assert_eq!(
            title("<ide_opened_file>The user opened the file a.ts in the IDE.</ide_opened_file>"),
            None
        );
        // History reads are capped, so a long selection can lose its closing tag.
        assert_eq!(
            title("<ide_selection>The user selected the lines 1 to 900"),
            None
        );
        assert_eq!(title("<pasted_content id=\"x\">"), None);
        assert_eq!(title("   \n  "), None);
    }

    #[test]
    fn ordinary_text_and_inline_markup_are_kept() {
        assert_eq!(
            title("Use <b>bold</b> in the header").as_deref(),
            Some("Use <b>bold</b> in the header")
        );
        assert_eq!(
            title("First line\nsecond line").as_deref(),
            Some("First line")
        );
        assert_eq!(
            title(
                "# Files pasted by the user:\nattachment metadata\n## My request:\nFix reconnect"
            )
            .as_deref(),
            Some("Fix reconnect")
        );
        assert_eq!(
            title("<spawnt_context>\nhistory\n</spawnt_context>\n\nWhat did I ask?").as_deref(),
            Some("What did I ask?")
        );
        assert_eq!(
            title("<noyce_side_chat main=\"Fix the cart\">\nnote\n<main-chat-brief>\nbrief\n</main-chat-brief>\n</noyce_side_chat>\n\nWhy this test?").as_deref(),
            Some("Why this test?")
        );
    }

    #[test]
    fn tag_names_mentioned_in_a_sentence_are_kept() {
        for text in [
            "Why does the <system-reminder> block show up in my output?",
            "explain <command-name> handling",
            "<ide_selection> parsing is broken",
            "Fix the <pasted_content> parser",
        ] {
            assert_eq!(title(text).as_deref(), Some(text));
            assert_eq!(clean_title(Some(text)).as_deref(), Some(text));
        }
        assert_eq!(
            title(
                "Compare these
see <ide_selection> docs"
            )
            .as_deref(),
            Some("Compare these")
        );
    }

    #[test]
    fn shell_and_memory_prompts_read_as_typed() {
        assert_eq!(
            title("<bash-input>git status</bash-input>").as_deref(),
            Some("! git status")
        );
        assert_eq!(
            title("<user-memory-input>always use pnpm</user-memory-input>").as_deref(),
            Some("# always use pnpm")
        );
    }

    #[test]
    fn stored_titles_are_cleaned_on_read() {
        assert_eq!(
            clean_title(Some(
                "<pasted_content id=\"a1\">\nnpm ERR! code ERESOLVE\n</pasted_content>"
            ))
            .as_deref(),
            Some("npm ERR! code ERESOLVE")
        );
        assert_eq!(
            clean_title(Some("Native app title")).as_deref(),
            Some("Native app title")
        );
        let long = "A native label that the source app saved and that runs past the title length";
        assert_eq!(clean_title(Some(long)).as_deref(), Some(long));
        assert_eq!(clean_title(Some("  ")), None);
        assert_eq!(clean_title(None), None);
    }
}

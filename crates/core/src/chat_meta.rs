//! Separates harness-injected entries from real user text in user-role chat entries.
//!
//! Agent transcripts store task notifications, reminders, slash-command records, subagent
//! reports, compact summaries and interrupt markers as user-role lines. They are not text the
//! user typed, so they become system events with a subtype.

/// Stands in for one image in a chat message; the image itself stays in the agent's own log.
pub const IMAGE_MARKER: &str = "[Image]";

/// Appends one [`IMAGE_MARKER`] line per image to message text (images are never stored).
#[must_use]
pub fn with_image_markers(text: String, images: usize) -> String {
    if images == 0 {
        return text;
    }
    let markers = vec![IMAGE_MARKER; images].join("\n");
    if text.trim().is_empty() {
        markers
    } else {
        format!("{text}\n\n{markers}")
    }
}

/// A user-role entry classified as real user text or a system event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UserEntry {
    /// Text the user typed, with harness tags stripped.
    User(String),
    /// A harness-injected event.
    System {
        /// Stable subtype: `task_notification`, `reminder`, `command`, `subagent_report`,
        /// `compact_summary` or `interrupt`.
        subtype: &'static str,
        /// One-line summary shown collapsed.
        summary: String,
        /// Optional expandable detail.
        detail: String,
    },
}

const TAGS: [&str; 8] = [
    "task-notification",
    "system-reminder",
    "local-command-caveat",
    "local-command-stdout",
    "command-name",
    "command-message",
    "command-args",
    "agent-message",
];

/// Removes every `<tag ...>...</tag>` block, returning the remaining text and the blocks found.
fn strip_tags(text: &str) -> (String, Vec<(&'static str, String)>) {
    let mut rest = text.to_owned();
    let mut found = Vec::new();
    for tag in TAGS {
        let open = format!("<{tag}");
        let close = format!("</{tag}>");
        while let Some(start) = rest.find(&open) {
            let after = &rest[start + open.len()..];
            if !after.starts_with(['>', ' ', '\n', '\t', '\r']) {
                break;
            }
            let Some(body_start) = after.find('>').map(|i| start + open.len() + i + 1) else {
                break;
            };
            let (inner, end) = match rest[body_start..].find(&close) {
                Some(i) => (
                    rest[body_start..body_start + i].to_owned(),
                    body_start + i + close.len(),
                ),
                None => (rest[body_start..].to_owned(), rest.len()),
            };
            found.push((tag, inner.trim().to_owned()));
            rest.replace_range(start..end, "");
        }
    }
    (rest.trim().to_owned(), found)
}

fn inner<'a>(blocks: &'a [(&'static str, String)], tag: &str) -> Option<&'a str> {
    blocks
        .iter()
        .find(|(t, _)| *t == tag)
        .map(|(_, v)| v.as_str())
}

fn child(body: &str, tag: &str) -> Option<String> {
    let start = body.find(&format!("<{tag}>"))? + tag.len() + 2;
    let end = body[start..].find(&format!("</{tag}>"))? + start;
    Some(body[start..end].trim().to_owned()).filter(|s| !s.is_empty())
}

fn one_line(text: &str) -> String {
    let line = text.lines().next().unwrap_or("").trim();
    if line.chars().count() > 120 {
        format!("{}...", line.chars().take(117).collect::<String>())
    } else {
        line.to_owned()
    }
}

/// Classifies a user-role entry. `is_meta` and `is_compact_summary` come from the source line.
#[must_use]
pub fn classify_user_entry(text: &str, is_meta: bool, is_compact_summary: bool) -> UserEntry {
    let trimmed = crate::redact::clean_user_text(text).trim();
    if is_compact_summary
        || trimmed.starts_with("This session is being continued from a previous conversation")
    {
        return UserEntry::System {
            subtype: "compact_summary",
            summary: "Conversation compacted".to_owned(),
            detail: trimmed.to_owned(),
        };
    }
    if trimmed.starts_with("[Request interrupted by user") {
        return UserEntry::System {
            subtype: "interrupt",
            summary: "Interrupted by you".to_owned(),
            detail: String::new(),
        };
    }
    let (rest, blocks) = strip_tags(trimmed);
    if !rest.is_empty() && !is_meta {
        return UserEntry::User(rest);
    }
    if let Some(name) = inner(&blocks, "command-name") {
        let name = name.trim();
        let command = if name.starts_with('/') {
            name.to_owned()
        } else {
            format!("/{name}")
        };
        let args = inner(&blocks, "command-args").unwrap_or("").trim();
        return UserEntry::System {
            subtype: "command",
            summary: format!("Ran {command}"),
            detail: if args.is_empty() {
                String::new()
            } else {
                format!("{command} {args}")
            },
        };
    }
    if let Some(body) = inner(&blocks, "task-notification") {
        let label = child(body, "summary").or_else(|| child(body, "description"));
        return UserEntry::System {
            subtype: "task_notification",
            summary: label.map_or_else(
                || "Background task finished".to_owned(),
                |l| format!("Background task finished: {}", one_line(&l)),
            ),
            detail: child(body, "result").unwrap_or_default(),
        };
    }
    if let Some(body) = inner(&blocks, "agent-message") {
        return UserEntry::System {
            subtype: "subagent_report",
            summary: "Subagent report".to_owned(),
            detail: body.to_owned(),
        };
    }
    if let Some(body) = inner(&blocks, "local-command-stdout") {
        return UserEntry::System {
            subtype: "command",
            summary: "Command output".to_owned(),
            detail: body.to_owned(),
        };
    }
    UserEntry::System {
        subtype: "reminder",
        summary: "System context".to_owned(),
        detail: String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn subtype(entry: &UserEntry) -> &str {
        match entry {
            UserEntry::System { subtype, .. } => subtype,
            UserEntry::User(_) => "user",
        }
    }

    #[test]
    fn task_notification_becomes_a_summary_chip() {
        let entry = classify_user_entry(
            "<task-notification>\n<task-id>a1</task-id>\n<summary>Chat rendering done</summary>\n<result>ok</result>\n</task-notification>",
            false,
            false,
        );
        assert_eq!(
            entry,
            UserEntry::System {
                subtype: "task_notification",
                summary: "Background task finished: Chat rendering done".into(),
                detail: "ok".into()
            }
        );
    }

    #[test]
    fn every_tag_type_is_classified() {
        for (text, expected) in [
            ("<system-reminder>be brief</system-reminder>", "reminder"),
            (
                "<local-command-caveat>Caveat</local-command-caveat>",
                "reminder",
            ),
            (
                "<local-command-stdout>done</local-command-stdout>",
                "command",
            ),
            (
                "<command-name>/compact</command-name><command-message>compact</command-message><command-args></command-args>",
                "command",
            ),
            (
                "<agent-message from=\"x\">report</agent-message>",
                "subagent_report",
            ),
            ("[Request interrupted by user]", "interrupt"),
            (
                "This session is being continued from a previous conversation that ran out",
                "compact_summary",
            ),
        ] {
            assert_eq!(
                subtype(&classify_user_entry(text, false, false)),
                expected,
                "{text}"
            );
        }
        assert_eq!(
            subtype(&classify_user_entry("hello", true, false)),
            "reminder"
        );
        assert_eq!(
            subtype(&classify_user_entry("x", false, true)),
            "compact_summary"
        );
    }

    #[test]
    fn command_shows_slash_name() {
        assert!(matches!(
            classify_user_entry("<command-name>compact</command-name>", false, false),
            UserEntry::System { summary, .. } if summary == "Ran /compact"
        ));
    }

    #[test]
    fn mixed_user_text_keeps_text_and_strips_tags() {
        assert_eq!(
            classify_user_entry(
                "<system-reminder>ctx</system-reminder>\nFix the bug",
                false,
                false
            ),
            UserEntry::User("Fix the bug".into())
        );
        assert_eq!(
            classify_user_entry("Use <b>bold</b> please", false, false),
            UserEntry::User("Use <b>bold</b> please".into())
        );
    }
}

/// What a coding agent is doing right now, read from its terminal screen: the newest step line
/// (Claude Code "⏺ Bash(npm test)", Codex "• Running tests"), without the bullet, skipping the
/// spinner and status lines. Returns `None` when the screen shows no step, or when the newest
/// bulleted line is the agent's own reply (Claude Code and Codex draw prose with the same
/// bullet): `replies` are the newest assistant messages, already shown as the reply.
#[must_use]
pub fn activity_from_screen(screen: &str, replies: &[&str]) -> Option<String> {
    const BULLETS: [char; 6] = ['⏺', '●', '•', '◦', '▸', '→'];
    // Letters and digits only: the screen renders markdown and wraps lines, the transcript does not.
    let words = |text: &str| -> String {
        text.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect()
    };
    // Lines under the input prompt are the agent's footer (Claude Code's status line shows
    // the branch as "● main"), never a step. Only a prompt near the bottom is the input box.
    let lines: Vec<&str> = screen.lines().collect();
    let prompt = lines
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, line)| !line.trim().is_empty())
        .take(6)
        .find(|(_, line)| {
            line.trim_start_matches(['│', ' '])
                .starts_with(['>', '❯', '›'])
        })
        .map_or(lines.len(), |(at, _)| at);
    let step: String = lines[..prompt].iter().rev().find_map(|line| {
        let line = line.trim();
        let rest = line.strip_prefix(BULLETS)?.trim();
        let lower = rest.to_ascii_lowercase();
        let status = lower.contains("esc to interrupt")
            || lower.contains("ctrl+c")
            || lower.starts_with("working");
        (!status && rest.chars().count() >= 3).then(|| rest.chars().take(160).collect())
    })?;
    let said = words(&step);
    (!replies.iter().any(|reply| words(reply).contains(&said))).then_some(step)
}

#[cfg(test)]
mod activity_tests {
    use super::activity_from_screen;

    #[test]
    fn picks_the_newest_step_and_skips_spinners() {
        let claude = "⏺ Read(src/app.ts)\n  ⎿  Read 40 lines\n⏺ Bash(npm test)\n\n✻ Cooking… (12s · esc to interrupt)\n> ";
        assert_eq!(
            activity_from_screen(claude, &[]).as_deref(),
            Some("Bash(npm test)")
        );
        let codex = "• Ran cargo test\n• Working (5s • esc to interrupt)\n›";
        assert_eq!(
            activity_from_screen(codex, &[]).as_deref(),
            Some("Ran cargo test")
        );
        assert_eq!(activity_from_screen("PS C:> ", &[]), None);
    }

    /// Claude Code's footer under the prompt shows the branch as "● main"; it is not a step.
    #[test]
    fn the_footer_under_the_prompt_is_never_the_step() {
        let claude = "⏺ Bash(npm test)\n\n✻ Waiting for 4 background agents to finish\n────\n> \n────\n  ⏵⏵ auto mode on (shift+tab to cycle)\n  ● main";
        assert_eq!(
            activity_from_screen(claude, &[]).as_deref(),
            Some("Bash(npm test)")
        );
        let idle = "> hi\n\n────\n❯ \n────\n  ● main";
        assert_eq!(activity_from_screen(idle, &[]), None);
    }

    /// The reply already shows as the reply: its bulleted first line is not the working step
    /// (#710). Screens as each agent's terminal draws them.
    #[test]
    fn the_newest_reply_is_never_the_working_step() {
        let reply = "Hi! What would you like to work on?\n\nI can **fix bugs** or `run tests`.";
        for (agent, screen) in [
            (
                "claude-code",
                "> hi\n\n⏺ Hi! What would you like to work on?\n\n  I can fix bugs or run tests.\n\n> ",
            ),
            (
                "codex",
                "› hi\n\n• Hi! What would you like to work on?\n\n  I can fix bugs or run tests.\n\n› Find and fix a bug",
            ),
            (
                "antigravity",
                "> hi\n\n✦ Hi! What would you like to work on?\n  I can fix bugs or run tests.\n> ",
            ),
            (
                "opencode",
                "┃ hi\n\n● Hi! What would you like to work on?\n  I can fix bugs or run tests.\n┃",
            ),
            (
                "claude-code wrapped",
                "⏺ Bash(npm test)\n  ⎿  ok\n⏺ Hi! What would you like to work on? I can fix\n  bugs or run tests.\n> ",
            ),
        ] {
            assert_eq!(activity_from_screen(screen, &[reply]), None, "{agent}");
        }
        // A tool step after the reply still shows; one the reply does not contain is kept too.
        let after = "⏺ Hi! What would you like to work on?\n⏺ Bash(cargo test)\n";
        assert_eq!(
            activity_from_screen(after, &[reply]).as_deref(),
            Some("Bash(cargo test)")
        );
        assert_eq!(
            activity_from_screen("• Ran cargo test\n", &[reply]).as_deref(),
            Some("Ran cargo test")
        );
    }
}

/// A short excerpt of `text` around the first case-insensitive match of `needle`, with `...`
/// where it was cut, on one line. `None` when the text does not contain it.
#[must_use]
pub fn search_snippet(text: &str, needle: &str, radius: usize) -> Option<String> {
    let needle = needle.trim().to_lowercase();
    if needle.is_empty() {
        return None;
    }
    let chars: Vec<char> = text.chars().collect();
    let lower: Vec<char> = text
        .chars()
        .map(|c| c.to_lowercase().next().unwrap_or(c))
        .collect();
    let target: Vec<char> = needle.chars().collect();
    let at = lower
        .windows(target.len())
        .position(|w| w == target.as_slice())?;
    let start = at.saturating_sub(radius);
    let end = (at + target.len() + radius).min(chars.len());
    let body: String = chars[start..end]
        .iter()
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    Some(format!(
        "{}{body}{}",
        if start > 0 { "..." } else { "" },
        if end < chars.len() { "..." } else { "" }
    ))
}

#[cfg(test)]
mod search_tests {
    use super::search_snippet;

    #[test]
    fn a_snippet_centres_on_the_match_and_marks_cuts() {
        let text = format!(
            "{} the Retry path is broken {}",
            "a ".repeat(100),
            "b ".repeat(100)
        );
        let s = search_snippet(&text, "RETRY PATH", 10).expect("match");
        assert!(s.starts_with("...") && s.ends_with("..."));
        assert!(s.contains("the Retry path is"));
        assert_eq!(
            search_snippet("short text", "text", 50).as_deref(),
            Some("short text")
        );
        assert_eq!(search_snippet("nothing here", "zzz", 10), None);
        assert_eq!(search_snippet("x", "  ", 10), None);
    }
}

//! What an agent did, in a line: the tool called and what it acted on.
//!
//! Only a short description is kept, read from a fixed list of keys that describe an action (a
//! description, a command, a path, a query). Content-bearing keys (file bodies, patches, prompts)
//! and tool results are never read, and the line goes through the chat redactor and a length cap
//! before it is stored.

use noyce_core::{ChatEvent, ChatRole, redact::redact_chat_content};
use serde_json::Value;

/// Keys whose value says what a call did, most telling first.
const DESCRIBING_KEYS: &[&str] = &[
    "description",
    "Description",
    "intention",
    "Intention",
    "command",
    "Command",
    "CommandLine",
    "commandLine",
    "cmd",
    "file_path",
    "filePath",
    "FilePath",
    "AbsolutePath",
    "TargetFile",
    "notebook_path",
    "path",
    "Path",
    "pattern",
    "query",
    "Query",
    "url",
    "Url",
    "Uri",
];

/// The longest summary kept.
const MAX_SUMMARY: usize = 140;

/// Describes a call's arguments in one short line, or an empty string when nothing fits.
pub(crate) fn summarize_arguments(arguments: &Value) -> String {
    let Value::Object(map) = arguments else {
        return String::new();
    };
    for key in DESCRIBING_KEYS {
        let text = match map.get(*key) {
            Some(Value::String(text)) => text.clone(),
            Some(Value::Array(parts)) => parts
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(" "),
            _ => continue,
        };
        let text = unquoted(&text);
        let line = text
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or("");
        if !line.is_empty() {
            return clip(line);
        }
    }
    String::new()
}

/// Some agents send the description already JSON-quoted. Only quotes around the whole of it go:
/// those of a command, as in `echo "a"` or `"my tool" "a"`, are part of it.
fn unquoted(text: &str) -> std::borrow::Cow<'_, str> {
    let text = text.trim();
    // `"C:\temp\new.exe"` is a path in quotes, not JSON with a tab and a line break in it.
    if let Ok(said) = serde_json::from_str::<String>(text)
        && !said.contains(char::is_control)
    {
        return said.into();
    }
    match text.strip_prefix('"').and_then(|it| it.strip_suffix('"')) {
        Some(inside) if !inside.contains('"') => inside.into(),
        _ => text.into(),
    }
}

/// Describes a patch given as plain text by the files it touches (`*** Update File: path`).
pub(crate) fn summarize_patch(patch: &str) -> String {
    let files: Vec<&str> = patch
        .lines()
        .filter_map(|line| {
            ["*** Update File:", "*** Add File:", "*** Delete File:"]
                .iter()
                .find_map(|prefix| line.trim().strip_prefix(prefix))
        })
        .map(str::trim)
        .collect();
    if files.is_empty() {
        patch
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .map(clip)
            .unwrap_or_default()
    } else {
        clip(&files.join(", "))
    }
}

/// Describes a script-style call: a patch by its files, a script by the shell command it runs
/// (`cmd: "..."`), otherwise by nothing (the tool's name stands alone).
pub(crate) fn summarize_script(name: &str, input: &str) -> String {
    if name.contains("patch") || input.contains("*** Begin Patch") {
        return summarize_patch(input);
    }
    for key in ["cmd", "command"] {
        let marker = format!("{key}:");
        let Some(at) = input.find(&marker) else {
            continue;
        };
        let rest = input[at + marker.len()..].trim_start();
        if let Some(quoted) = rest.strip_prefix('"') {
            let mut out = String::new();
            let mut chars = quoted.chars();
            while let Some(c) = chars.next() {
                match c {
                    '"' => return clip(out.lines().next().unwrap_or("").trim()),
                    '\\' => {
                        if let Some(next) = chars.next() {
                            out.push(next);
                        }
                    }
                    _ => out.push(c),
                }
            }
        }
    }
    String::new()
}

fn clip(line: &str) -> String {
    let mut out: String = line.chars().take(MAX_SUMMARY).collect();
    if line.chars().count() > MAX_SUMMARY {
        out.push('\u{2026}');
    }
    out
}

/// How many pictures a message carries, anywhere in its content (a pasted image, or a screenshot
/// inside a tool result). Claude Code stores `{"type":"image"}`, Codex `{"type":"input_image"}`.
pub(crate) fn count_images(value: &Value) -> usize {
    match value {
        Value::Object(map) => {
            if matches!(
                map.get("type").and_then(Value::as_str),
                Some("image" | "input_image")
            ) {
                1
            } else {
                map.values().map(count_images).sum()
            }
        }
        Value::Array(items) => items.iter().map(count_images).sum(),
        _ => 0,
    }
}

/// [`count_images`] for a JSON object's fields (a Codex payload is handed over as a map).
pub(crate) fn count_images_in(map: &serde_json::Map<String, Value>) -> usize {
    if matches!(
        map.get("type").and_then(Value::as_str),
        Some("image" | "input_image")
    ) {
        1
    } else {
        map.values().map(count_images).sum()
    }
}

/// A tool step as a chat event: the tool's name in `tool_name`, the redacted summary as content.
pub(crate) fn tool_event(
    session_id: &str,
    key: &str,
    offset: i64,
    name: &str,
    summary: &str,
    created_at: chrono::DateTime<chrono::Utc>,
) -> ChatEvent {
    ChatEvent {
        event_id: format!("{session_id}:{key}"),
        session_id: session_id.to_owned(),
        turn_index: offset,
        role: ChatRole::Tool,
        content: redact_chat_content(summary),
        tool_name: Some(name.chars().take(80).collect()),
        status: None,
        // Just after the step's text, so a step reads: thought, reply, then what it called.
        created_at: created_at + chrono::Duration::milliseconds(1),
    }
}

/// The longest thought kept.
const MAX_THOUGHT: usize = 1500;

/// What the agent said while thinking (Claude Code `thinking` blocks, Codex reasoning summaries,
/// Antigravity `thinking`). Kept as a system event marked "thinking", so it never reaches a
/// handoff, a title or an artifact, and shown in a quieter style in the chat.
pub(crate) fn thought_event(
    session_id: &str,
    key: &str,
    offset: i64,
    text: &str,
    created_at: chrono::DateTime<chrono::Utc>,
) -> ChatEvent {
    let trimmed = text.trim();
    let mut kept: String = trimmed.chars().take(MAX_THOUGHT).collect();
    if trimmed.chars().count() > MAX_THOUGHT {
        kept.push('\u{2026}');
    }
    ChatEvent {
        event_id: format!("{session_id}:{key}"),
        session_id: session_id.to_owned(),
        turn_index: offset,
        role: ChatRole::System,
        content: redact_chat_content(&kept),
        tool_name: None,
        status: Some("thinking".to_owned()),
        // Just before the step's text, so a step reads: thought, reply, then what it called.
        created_at: created_at - chrono::Duration::milliseconds(2),
    }
}

/// A step that only carries pictures from a tool result, as one marker per picture.
pub(crate) fn image_event(
    session_id: &str,
    key: &str,
    offset: i64,
    images: usize,
    created_at: chrono::DateTime<chrono::Utc>,
) -> ChatEvent {
    let markers = noyce_core::chat_meta::with_image_markers(String::new(), images);
    tool_event(session_id, key, offset, "image", &markers, created_at)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn text_typed_in_the_browser_pane_is_never_kept() {
        let summary = summarize_arguments(&json!({
            "action": "type", "tab_id": "t1", "ref": "e2", "text": "hunter2", "submit": true
        }));
        assert!(!summary.contains("hunter2"), "{summary}");
    }

    #[test]
    fn a_summary_names_what_a_call_acted_on_and_never_reads_content() {
        assert_eq!(
            summarize_arguments(
                &json!({"command": "cargo test --workspace\nmore", "description": "Run the tests"})
            ),
            "Run the tests"
        );
        assert_eq!(
            summarize_arguments(&json!({"command": "cargo test --workspace\nmore"})),
            "cargo test --workspace"
        );
        assert_eq!(
            summarize_arguments(&json!({"command": ["powershell", "-Command", "ls"]})),
            "powershell -Command ls"
        );
        assert_eq!(
            summarize_arguments(
                &json!({"file_path": "src/app.ts", "old_string": "SECRET", "new_string": "SECRET2"})
            ),
            "src/app.ts"
        );
        assert_eq!(
            summarize_arguments(&json!({"content": "file body", "text": "x"})),
            ""
        );
        assert_eq!(summarize_arguments(&json!("not an object")), "");
        assert!(
            summarize_arguments(&json!({"command": "x".repeat(300)}))
                .chars()
                .count()
                <= 141
        );
    }

    #[test]
    fn only_quotes_around_the_whole_description_go() {
        let said = |command: &str| summarize_arguments(&json!({ "command": command }));
        for own in [
            r#"grep --filter "belt (north)""#,
            r#""my tool" --all"#,
            r#""my tool" "a""#,
        ] {
            assert_eq!(said(own), own);
        }
        assert_eq!(said(r#""npm run \"build\"""#), r#"npm run "build""#);
        for path in [r"C:\Users\a\x.ts", r"C:\temp\new.exe"] {
            assert_eq!(said(&format!("\"{path}\"")), path);
        }
        assert_eq!(said(r#""""#), "");
    }

    #[test]
    fn a_patch_is_described_by_its_files() {
        let patch = "*** Begin Patch\n*** Update File: src/a.rs\n@@\n-old\n+secret\n*** Add File: docs/b.md\n*** End Patch";
        assert_eq!(summarize_patch(patch), "src/a.rs, docs/b.md");
    }

    #[test]
    fn a_script_call_is_described_by_the_command_it_runs() {
        assert_eq!(
            summarize_script(
                "exec",
                r#"const r = await tools.exec_command({cmd:"Get-Content C:\\x.txt", workdir:"C:/"});"#
            ),
            r"Get-Content C:\x.txt"
        );
        assert_eq!(
            summarize_script(
                "apply_patch",
                "*** Begin Patch
*** Update File: a.rs
*** End Patch"
            ),
            "a.rs"
        );
        assert_eq!(summarize_script("exec", "doSomething()"), "");
    }

    #[test]
    fn pictures_are_counted_wherever_they_are() {
        let line = json!({"message": {"content": [
            {"type": "text", "text": "hi"},
            {"type": "image", "source": {"type": "base64", "data": "AAA"}},
            {"type": "tool_result", "content": [{"type": "text", "text": "ok"}, {"type": "image", "source": {}}]},
            {"type": "input_image", "image_url": "data:image/png;base64,AAA"}
        ]}});
        assert_eq!(count_images(&line), 3);
    }

    #[test]
    fn a_thought_is_a_system_event_marked_thinking_and_kept_short() {
        let now = chrono::Utc::now();
        let event = thought_event("codex:s", "9:th", 9, "  Checking the retry path  ", now);
        assert_eq!(event.role, ChatRole::System);
        assert_eq!(event.status.as_deref(), Some("thinking"));
        assert_eq!(event.content, "Checking the retry path");
        assert!(event.created_at < now);
        assert!(
            thought_event("codex:s", "9:th", 9, &"x".repeat(5000), now)
                .content
                .chars()
                .count()
                <= 1501
        );
    }

    #[test]
    fn a_tool_step_keeps_a_redacted_summary_and_the_tool_name() {
        let event = tool_event(
            "claude-code:s",
            "u1:t0",
            42,
            "Bash",
            "curl -H 'Authorization: Bearer sk-ant-api03-abcdefghijklmnopqrstuvwxyz0123456789' x",
            chrono::Utc::now(),
        );
        assert_eq!(event.role, ChatRole::Tool);
        assert_eq!(event.tool_name.as_deref(), Some("Bash"));
        assert!(!event.content.contains("abcdefghijklmnop"));
    }
}

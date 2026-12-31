//! Jira's rich text (Atlassian Document Format) as Markdown, for the Tasks preview and for the
//! prompt an agent starts from. Unknown nodes keep the text inside them.
//!
//! Text is not escaped: people paste Markdown into Jira and Noyce writes it there
//! ([`crate::jira::build_adf_comment`]), so what is written as Markdown reads as Markdown. The
//! console escapes any HTML.

use serde_json::Value;

/// `value`, an ADF document or the plain string an older Jira sends, as Markdown.
pub(crate) fn to_markdown(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        _ => block(value).trim().to_owned(),
    }
}

fn kind(node: &Value) -> &str {
    node["type"].as_str().unwrap_or("")
}

fn children(node: &Value) -> &[Value] {
    node["content"].as_array().map_or(&[], Vec::as_slice)
}

fn attr<'a>(node: &'a Value, name: &str) -> &'a str {
    node["attrs"][name].as_str().unwrap_or("")
}

fn is_inline(node: &Value) -> bool {
    matches!(
        kind(node),
        "text" | "hardBreak" | "mention" | "emoji" | "inlineCard" | "date" | "status"
    )
}

/// The blocks inside a node, a blank line apart. Loose inline nodes among them stay on one line.
fn blocks(node: &Value) -> String {
    let content = children(node);
    if content.iter().any(is_inline) {
        return inline(content);
    }
    let parts: Vec<String> = content
        .iter()
        .map(block)
        .filter(|b| !b.is_empty())
        .collect();
    parts.join("\n\n")
}

fn block(node: &Value) -> String {
    match kind(node) {
        "heading" => {
            let level = node["attrs"]["level"].as_u64().unwrap_or(1).clamp(1, 6);
            let text = one_line(&inline(children(node)));
            if text.is_empty() {
                return text;
            }
            format!("{} {text}", "#".repeat(usize::try_from(level).unwrap_or(1)))
        }
        "bulletList" | "decisionList" => list(node, |_, _| "- ".to_owned()),
        "orderedList" => {
            let first = node["attrs"]["order"].as_u64().unwrap_or(1);
            list(node, |index, _| {
                format!("{}. ", first.saturating_add(index as u64))
            })
        }
        "taskList" => list(node, |_, item| {
            if attr(item, "state") == "DONE" {
                "- [x] ".to_owned()
            } else {
                "- [ ] ".to_owned()
            }
        }),
        "blockquote" | "panel" => prefixed(&blocks(node), "> ", "> "),
        "codeBlock" => {
            let code: String = children(node)
                .iter()
                .filter_map(|text| text["text"].as_str())
                .collect();
            let fence = "`".repeat(longest_run(&code).max(2) + 1);
            format!("{fence}{}\n{code}\n{fence}", attr(node, "language"))
        }
        "rule" => "---".to_owned(),
        "table" => table(node),
        "expand" | "nestedExpand" => {
            let title = one_line(attr(node, "title"));
            let title = marked(&title, "**");
            [title, blocks(node)]
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join("\n\n")
        }
        "blockCard" | "embedCard" => attr(node, "url").to_owned(),
        "media" => one_line(attr(node, "alt")),
        _ if is_inline(node) => inline(std::slice::from_ref(node)),
        _ => blocks(node),
    }
}

/// A list, one line an item; what else is in an item is indented under it.
fn list(node: &Value, marker: impl Fn(usize, &Value) -> String) -> String {
    let mut lines = Vec::new();
    for item in children(node) {
        if kind(item) == kind(node) {
            // A nested task list stands beside its item, not in it.
            lines.push(prefixed(&block(item), "  ", "  "));
            continue;
        }
        let marker = marker(lines.len(), item);
        let indent = " ".repeat(
            marker
                .trim_end_matches("[ ] ")
                .trim_end_matches("[x] ")
                .len(),
        );
        let mut text = String::new();
        if children(item).iter().any(is_inline) {
            text = blocks(item);
        } else {
            for child in children(item) {
                let part = block(child);
                if part.is_empty() {
                    continue;
                }
                if !text.is_empty() {
                    // A list right under its item keeps the item tight.
                    text.push_str(if kind(child).ends_with("List") {
                        "\n"
                    } else {
                        "\n\n"
                    });
                }
                text.push_str(&part);
            }
        }
        lines.push(prefixed(&text, &marker, &indent));
    }
    lines.join("\n")
}

fn table(node: &Value) -> String {
    let rows: Vec<Vec<String>> = children(node)
        .iter()
        .map(|row| {
            children(row)
                .iter()
                .map(|cell| one_line(&blocks(cell)).replace('|', "\\|"))
                .collect()
        })
        .collect();
    let width = rows.iter().map(Vec::len).max().unwrap_or(0);
    if width == 0 {
        return String::new();
    }
    let mut lines = Vec::with_capacity(rows.len() + 1);
    for (index, mut row) in rows.into_iter().enumerate() {
        row.resize(width, String::new());
        lines.push(format!("| {} |", row.join(" | ")));
        // Markdown has no table without a header, so the first row is one.
        if index == 0 {
            lines.push(format!("|{}", " --- |".repeat(width)));
        }
    }
    lines.join("\n")
}

fn inline(nodes: &[Value]) -> String {
    nodes
        .iter()
        .map(|node| match kind(node) {
            "text" => text(node),
            "hardBreak" => "\n".to_owned(),
            "inlineCard" => attr(node, "url").to_owned(),
            "emoji" if attr(node, "text").is_empty() => attr(node, "shortName").to_owned(),
            "mention" | "emoji" | "status" => attr(node, "text").to_owned(),
            "date" => attr(node, "timestamp")
                .parse()
                .ok()
                .and_then(chrono::DateTime::from_timestamp_millis)
                .map(|at| at.format("%Y-%m-%d").to_string())
                .unwrap_or_default(),
            _ => inline(children(node)),
        })
        .collect()
}

fn text(node: &Value) -> String {
    let mut out = node["text"].as_str().unwrap_or("").to_owned();
    let marks = node["marks"].as_array().map_or(&[][..], Vec::as_slice);
    let mark = |name: &str| marks.iter().find(|mark| kind(mark) == name);
    if mark("code").is_some() && !out.trim().is_empty() {
        let ticks = "`".repeat(longest_run(&out) + 1);
        let pad = if out.starts_with('`') || out.ends_with('`') {
            " "
        } else {
            ""
        };
        out = format!("{ticks}{pad}{out}{pad}{ticks}");
    }
    for (name, sign) in [("strike", "~~"), ("em", "*"), ("strong", "**")] {
        if mark(name).is_some() {
            out = marked(&out, sign);
        }
    }
    match mark("link").map(|link| attr(link, "href")) {
        Some(href) if !href.is_empty() && href != out && !out.trim().is_empty() => {
            // Brackets hold an address with spaces or parentheses together.
            if href.contains([' ', '(', ')']) {
                format!("[{out}](<{href}>)")
            } else {
                format!("[{out}]({href})")
            }
        }
        _ => out,
    }
}

/// `text` between `sign`s, with the spaces around it left outside: `**bold **` is not bold.
fn marked(text: &str, sign: &str) -> String {
    let word = text.trim();
    if word.is_empty() {
        return text.to_owned();
    }
    let start = text.len() - text.trim_start().len();
    let (before, after) = (&text[..start], &text[start + word.len()..]);
    format!("{before}{sign}{word}{sign}{after}")
}

/// `text` with `first` before its first line and `rest` before the others, blank ones bare.
fn prefixed(text: &str, first: &str, rest: &str) -> String {
    text.lines()
        .enumerate()
        .map(|(index, line)| {
            format!("{}{line}", if index == 0 { first } else { rest })
                .trim_end()
                .to_owned()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn longest_run(text: &str) -> usize {
    text.split(|c| c != '`').map(str::len).max().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::to_markdown;
    use serde_json::{Value, json};

    fn doc(content: Value) -> String {
        to_markdown(&json!({"type": "doc", "version": 1, "content": content}))
    }

    fn para(text: &str) -> Value {
        json!({"type": "paragraph", "content": [{"type": "text", "text": text}]})
    }

    #[test]
    fn text_keeps_its_marks_and_links() {
        let marked =
            |text: &str, marks: Value| json!({"type": "text", "text": text, "marks": marks});
        let line = doc(json!([{"type": "paragraph", "content": [
            marked("Must ", json!([{"type": "strong"}])),
            {"type": "text", "text": "call "},
            marked("retry()", json!([{"type": "code"}])),
            {"type": "text", "text": ", "},
            marked("soon", json!([{"type": "em"}, {"type": "underline"}])),
            {"type": "hardBreak"},
            marked("the docs", json!([{"type": "link", "attrs": {"href": "https://example.com/a"}}])),
            {"type": "text", "text": " "},
            marked("odd", json!([{"type": "link", "attrs": {"href": "https://example.com/a (b)"}}])),
        ]}]));
        assert_eq!(
            line,
            "**Must** call `retry()`, *soon*\n[the docs](https://example.com/a) [odd](<https://example.com/a (b)>)"
        );
    }

    #[test]
    fn blocks_become_markdown_blocks() {
        let item = |content: Value| json!({"type": "listItem", "content": content});
        let text = doc(json!([
            {"type": "heading", "attrs": {"level": 2}, "content": [{"type": "text", "text": "Steps"}]},
            {"type": "orderedList", "attrs": {"order": 3}, "content": [
                item(json!([para("Open"), {"type": "bulletList", "content": [item(json!([para("the app")]))]}])),
                item(json!([para("Wait"), para("a while")])),
            ]},
            {"type": "codeBlock", "attrs": {"language": "rust"}, "content": [{"type": "text", "text": "let v: Vec<u8> = vec![];\n\nok()"}]},
            {"type": "panel", "attrs": {"panelType": "note"}, "content": [para("One"), para("Two")]},
            {"type": "rule"},
            {"type": "taskList", "content": [
                {"type": "taskItem", "attrs": {"state": "DONE"}, "content": [{"type": "text", "text": "Written"}]},
                {"type": "taskItem", "attrs": {"state": "TODO"}, "content": [{"type": "text", "text": "Tested"}]},
            ]},
        ]));
        assert_eq!(
            text,
            "## Steps\n\n3. Open\n   - the app\n4. Wait\n\n   a while\n\n```rust\nlet v: Vec<u8> = vec![];\n\nok()\n```\n\n> One\n>\n> Two\n\n---\n\n- [x] Written\n- [ ] Tested"
        );
    }

    #[test]
    fn a_table_has_a_header_and_equal_rows() {
        let row = |kind: &str, cells: &[&str]| json!({"type": "tableRow", "content": cells.iter().map(|c| json!({"type": kind, "content": [para(c)]})).collect::<Vec<_>>()});
        assert_eq!(
            doc(
                json!([{"type": "table", "content": [row("tableHeader", &["Key", "a|b"]), row("tableCell", &["1"])]}])
            ),
            "| Key | a\\|b |\n| --- | --- |\n| 1 |  |"
        );
    }

    #[test]
    fn other_nodes_keep_what_they_say() {
        assert_eq!(
            doc(json!([
                {"type": "paragraph", "content": [
                    {"type": "mention", "attrs": {"id": "1", "text": "@Ada"}}, {"type": "text", "text": " by "},
                    {"type": "date", "attrs": {"timestamp": "1798588800000"}}, {"type": "text", "text": " "},
                    {"type": "status", "attrs": {"text": "BLOCKED"}}, {"type": "text", "text": " "},
                    {"type": "inlineCard", "attrs": {"url": "https://example.com/x"}},
                ]},
                {"type": "expand", "attrs": {"title": "Logs"}, "content": [para("line")]},
                {"type": "layoutSection", "content": [{"type": "layoutColumn", "content": [para("Left")]}]},
                {"type": "somethingNew", "content": [para("Kept")]},
            ])),
            "@Ada by 2026-12-30 BLOCKED https://example.com/x\n\n**Logs**\n\nline\n\nLeft\n\nKept"
        );
    }

    #[test]
    fn odd_input_is_empty_or_as_it_came() {
        assert_eq!(
            to_markdown(&json!("h2. Old wiki text")),
            "h2. Old wiki text"
        );
        for odd in [
            json!(null),
            json!(7),
            json!([]),
            json!({}),
            json!({"type": "doc", "content": "x"}),
        ] {
            assert_eq!(to_markdown(&odd), "");
        }
        assert_eq!(
            doc(json!([para(""), {"type": "heading"}, {"type": "table"}])),
            ""
        );
    }
}

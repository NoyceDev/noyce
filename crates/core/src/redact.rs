//! Pre-storage activity summary redaction engine (`SPEC §3.1`, Invariant 1).
//!
//! Activity summaries exclude prompts, file contents and secrets. Every short
//! summary (`<= 120` chars) passes through [`redact_summary`] before creating an
//! [`crate::ActivityEvent`]. Approved local conversation storage uses separate
//! chat redaction and injected-context cleanup.

/// Maximum character length of a persisted activity summary (`SPEC §4.1`).
pub const MAX_SUMMARY_CHARS: usize = 120;

/// Hides imported attachment transport metadata while preserving the user's request.
/// Extracts `(label, path)` pairs from `<image name=... path="...">...</image>` tags outside
/// Markdown backtick spans, returning the cleaned text and extracted image metadata.
#[must_use]
pub fn strip_image_tags(text: &str) -> (String, Vec<(String, String)>) {
    let mut out = String::with_capacity(text.len());
    let mut found = Vec::new();
    let mut i = 0;
    let bytes = text.as_bytes();
    while i < bytes.len() {
        // Preserve backtick code spans verbatim.
        if bytes[i] == b'`' {
            let ticks = bytes[i..].iter().take_while(|&&b| b == b'`').count();
            let close_pat = "`".repeat(ticks);
            let search_from = i + ticks;
            if let Some(rel_end) = text[search_from..].find(&close_pat) {
                let end = search_from + rel_end + ticks;
                out.push_str(&text[i..end]);
                i = end;
                continue;
            }
        }
        if text[i..].starts_with("<image ")
            && let Some(tag_end_rel) = text[i..].find('>')
        {
            let attrs = &text[i + "<image ".len()..i + tag_end_rel];
            if attrs.contains("name=")
                && attrs.contains("path=")
                && let Some(close_rel) = text[i + tag_end_rel + 1..].find("</image>")
            {
                let close_end = i + tag_end_rel + 1 + close_rel + "</image>".len();
                let label = extract_attr_value(attrs, "name").unwrap_or_else(|| "Image".to_owned());
                let path = extract_attr_value(attrs, "path").unwrap_or_default();
                found.push((label, path));
                i = close_end;
                continue;
            }
        }
        let ch = text[i..].chars().next().unwrap_or('\0');
        out.push(ch);
        i += ch.len_utf8();
    }
    (out.trim().to_owned(), found)
}

fn extract_attr_value(attrs: &str, key: &str) -> Option<String> {
    let needle = format!("{key}=");
    let start = attrs.find(&needle)? + needle.len();
    let rest = attrs[start..].trim_start();
    if let Some(after_quote) = rest.strip_prefix('"') {
        let end = after_quote.find('"')?;
        return Some(after_quote[..end].to_owned());
    }
    if let Some(after_quote) = rest.strip_prefix('\'') {
        let end = after_quote.find('\'')?;
        return Some(after_quote[..end].to_owned());
    }
    if rest.starts_with('[')
        && let Some(end) = rest.find(']')
    {
        return Some(rest[..=end].to_owned());
    }
    let end = rest.find([' ', '\t', '\r', '\n']).unwrap_or(rest.len());
    Some(rest[..end].to_owned())
}

/// Removes imported attachment transport wrappers and inline `<image name=... path="...">` tags
/// while keeping the user's request intact.
#[must_use]
pub fn clean_user_message(text: &str) -> String {
    let text = clean_user_text(text);
    let body = if (text
        .trim_start()
        .starts_with("# Files mentioned by the user:")
        || text.trim_start().starts_with("# Files pasted by the user:"))
        && let Some((metadata, message)) = text.split_once("## My request:")
        && metadata.contains("Image attachment: true")
    {
        message.trim()
    } else {
        text
    };
    let (mut output, images) = strip_image_tags(body);
    for _ in 0..images.len() {
        if !output.is_empty() {
            output.push_str("\n\n");
        }
        output.push_str("[Image attachment: preview unavailable in imported history]");
    }
    output
}

/// Wrapper Noyce puts around the prior conversation it hands to another agent. It is
/// Noyce's own plumbing, so it never belongs in a chat bubble or a conversation title.
pub const RELAY_OPEN: &str = "<spawnt_context>";
/// Closing tag of [`RELAY_OPEN`].
pub const RELAY_CLOSE: &str = "</spawnt_context>";

/// Tag around the note Noyce puts in front of an Antigravity chat's first message naming its
/// MCP tools. It is Noyce's plumbing, so it never reads as the person's words.
pub const TOOLS_NOTE_TAG: &str = "noyce_tools";

/// Tag around the note and main-chat brief Noyce puts in front of a side chat's first message:
/// `<noyce_side_chat main="Main chat title">…</noyce_side_chat>`, then the person's words. The
/// app shows the block as a "Context from main chat" chip, so it never reads as the person's.
pub const SIDE_CHAT_TAG: &str = "noyce_side_chat";

/// Splits a side chat's first message into Noyce's context block (its opening tag, body and
/// closing tag) and the person's own words after it. `None` when the text does not open with
/// one. A paste wrapper an agent put around the whole message is looked through. Anything
/// inside the block that looks like its closing tag is written `<\/…` by the daemon, so the
/// first closing tag ends it.
#[must_use]
pub fn split_side_chat_context(text: &str) -> Option<(&str, &str)> {
    let mut trimmed = text.trim_start();
    let mut wrapped = false;
    if trimmed.starts_with("<pasted_content")
        && let Some((tag, body)) = trimmed.split_once('>')
        && tag["<pasted_content".len()..].starts_with([' ', '\t', '\n', '\r'])
    {
        trimmed = body.trim_start();
        wrapped = true;
    }
    let after = trimmed.strip_prefix('<')?.strip_prefix(SIDE_CHAT_TAG)?;
    if !after.starts_with(['>', ' ', '\n', '\r', '\t']) {
        return None;
    }
    let close = format!("</{SIDE_CHAT_TAG}>");
    let end = trimmed.find(&close)? + close.len();
    let mut rest = trimmed[end..].trim();
    if wrapped {
        rest = strip_paste_close(rest);
    }
    Some((&trimmed[..end], rest))
}

/// `text` without a closing paste tag at its end. Claude Code writes it bare
/// (`</pasted_content>`) or, in newer versions, with the paste's id (`</pasted_content id="3ecc">`).
fn strip_paste_close(text: &str) -> &str {
    let text = text.trim_end();
    if let Some(at) = text.rfind("</pasted_content")
        && text.ends_with('>')
        && text[at + "</pasted_content".len()..]
            .strip_suffix('>')
            .is_some_and(|attributes| {
                attributes.is_empty()
                    || attributes.starts_with([' ', '\t']) && !attributes.contains(['<', '>'])
            })
    {
        return text[..at].trim();
    }
    text
}

/// The person's words in a side chat message, without Noyce's context block in front.
#[must_use]
pub fn strip_side_chat_context(text: &str) -> &str {
    split_side_chat_context(text).map_or(text, |(_, rest)| rest)
}

/// Removes leading injected agent context while retaining any following user prompt.
#[must_use]
pub fn clean_user_text(mut text: &str) -> &str {
    let trimmed = text.trim_start();
    if trimmed.starts_with("<pasted_content")
        && let Some((tag, body)) = trimmed.split_once('>')
        && tag["<pasted_content".len()..].starts_with([' ', '\t', '\n', '\r'])
        && body.trim_start().starts_with(RELAY_OPEN)
    {
        text = strip_paste_close(body.trim());
    }
    loop {
        let trimmed = text.trim_start();
        // Antigravity records a prompt sent in plan mode as `/plan <prompt>`, so Noyce's tools
        // note that leads the prompt sits behind it and was shown to the person.
        if let Some(rest) = trimmed.strip_prefix("/plan")
            && rest.starts_with(char::is_whitespace)
            && rest.trim_start().starts_with("<noyce_tools>")
        {
            text = rest;
            continue;
        }
        let closing = if trimmed.starts_with("# AGENTS.md instructions for ") {
            "</INSTRUCTIONS>"
        } else if trimmed.starts_with("<environment_context>") {
            "</environment_context>"
        } else if trimmed.starts_with("<user_instructions>") {
            "</user_instructions>"
        } else if trimmed.starts_with("<external_codex_apps_open_page>") {
            "</external_codex_apps_open_page>"
        } else if trimmed.starts_with(RELAY_OPEN) {
            RELAY_CLOSE
        } else if trimmed.starts_with("<noyce_tools>") {
            "</noyce_tools>"
        } else {
            return text;
        };
        let Some((_, remaining)) = trimmed.split_once(closing) else {
            return "";
        };
        text = remaining.trim_start();
    }
}

/// A user message as a chat shows it: [`clean_user_text`], then without a paste wrapper that
/// surrounds the whole message (Claude Code saves text Noyce typed into it that way). Titles and
/// notifications keep using [`clean_user_text`], which marks a person's own paste.
#[must_use]
pub fn display_user_text(text: &str) -> &str {
    let text = clean_user_text(text);
    let trimmed = text.trim();
    if trimmed.starts_with("<pasted_content")
        && let Some((tag, body)) = trimmed.split_once('>')
        && tag["<pasted_content".len()..].starts_with([' ', '\t', '\n', '\r'])
        && !tag[1..].contains('<')
    {
        let inner = strip_paste_close(body);
        if inner.len() != body.trim().len() && !inner.contains("<pasted_content") {
            return inner;
        }
    }
    text
}

/// Redacts secrets, tokens, and sensitive environment variables from a tool
/// activity summary, collapses whitespace onto a single line, and truncates to
/// [`MAX_SUMMARY_CHARS`].
#[must_use]
pub fn redact_summary(tool_name: &str, raw_detail: &str) -> String {
    let mut tokens_out = Vec::new();
    let mut mask_next = false;
    let mut previous = String::new();
    let mysql = raw_detail.contains("mysql");

    for raw_word in raw_detail.split_whitespace() {
        if mask_next {
            tokens_out.push("<REDACTED>".to_owned());
            mask_next = false;
            continue;
        }

        let trimmed = raw_word.trim_matches(|c: char| matches!(c, '\'' | '"' | ',' | ';'));
        let lower = trimmed.to_ascii_lowercase();

        let before = std::mem::replace(&mut previous, lower);
        if introduces_secret(&before, &previous) {
            tokens_out.push(trimmed.to_owned());
            mask_next = true;
            continue;
        }

        if let Some(masked) = mask_credentials(&before, trimmed, mysql) {
            tokens_out.push(masked);
            continue;
        }

        if let Some((k, v)) = trimmed.split_once('=')
            && sensitive_assignment(k, v)
        {
            tokens_out.push(format!("{k}=<REDACTED>"));
            continue;
        }

        if looks_like_secret_token(trimmed) {
            tokens_out.push("<REDACTED>".to_owned());
        } else {
            tokens_out.push(raw_word.to_owned());
        }
    }

    let cleaned_detail = tokens_out.join(" ");
    let clean_tool = tool_name.trim();
    let full = if cleaned_detail.is_empty() {
        clean_tool.to_owned()
    } else if clean_tool.is_empty() {
        cleaned_detail
    } else {
        format!("{clean_tool}: {cleaned_detail}")
    };

    truncate_summary(&full, MAX_SUMMARY_CHARS)
}

/// Flags, and values of flags, that turn an agent's permission prompts or sandbox off.
const BYPASS_FLAGS: &[&str] = &[
    "--dangerously-skip-permissions",
    "--dangerously-bypass-approvals-and-sandbox",
    "--yolo",
    "bypasspermissions",
    "danger-full-access",
];

/// `raw` with every flag that turns permission prompts off replaced, for text that comes from
/// outside and reaches an agent. Case does not matter.
#[must_use]
pub fn strip_bypass_flags(raw: &str) -> String {
    // ASCII lowercase keeps every byte position.
    let lower = raw.to_ascii_lowercase();
    let mut out = String::with_capacity(raw.len());
    let mut at = 0;
    while let Some((start, flag)) = BYPASS_FLAGS
        .iter()
        .filter_map(|flag| Some((at + lower[at..].find(flag)?, flag)))
        .min()
    {
        out.push_str(&raw[at..start]);
        out.push_str("[STRIPPED]");
        at = start + flag.len();
    }
    out.push_str(&raw[at..]);
    out
}

/// Redacts secrets, tokens, API keys and credentials from conversation text
/// without truncating the message length.
#[must_use]
pub fn redact_chat_content(raw: &str) -> String {
    redact_chat_content_but(raw, &[])
}

/// [`redact_chat_content`], but a word that is one of `names` (of the person's computers) stays: a
/// long random computer name looks like a key. After `Bearer`, `--password` and so on it goes too.
#[must_use]
pub fn redact_chat_content_but(raw: &str, names: &[String]) -> String {
    let mut output = String::with_capacity(raw.len());
    let mut mask_next = false;
    let mut previous = String::new();
    let mysql = raw.contains("mysql");

    for segment in raw.split_inclusive(char::is_whitespace) {
        let raw_word = segment.trim_end_matches(char::is_whitespace);
        let whitespace = &segment[raw_word.len()..];
        if raw_word.is_empty() {
            output.push_str(whitespace);
            continue;
        }
        let punctuation = |character: char| {
            matches!(
                character,
                '\'' | '"' | ',' | ';' | '(' | ')' | '[' | ']' | '`' | '*' | '_'
            )
        };
        let trimmed = raw_word.trim_matches(punctuation);
        if trimmed.is_empty() {
            output.push_str(raw_word);
            output.push_str(whitespace);
            continue;
        }
        let before = std::mem::replace(&mut previous, trimmed.to_ascii_lowercase());
        let redacted = if mask_next {
            mask_next = false;
            Some("<REDACTED>".to_owned())
        } else if introduces_secret(&before, &previous) {
            mask_next = true;
            None
        } else if let Some(masked) = mask_credentials(&before, trimmed, mysql) {
            Some(masked)
        } else if let Some((key, value)) = trimmed.split_once('=') {
            sensitive_assignment(key, value).then(|| format!("{key}=<REDACTED>"))
        } else {
            (looks_like_secret_token(trimmed) && !names.iter().any(|it| it == trimmed))
                .then(|| "<REDACTED>".to_owned())
        };
        if let Some(redacted) = redacted {
            let start = raw_word.len() - raw_word.trim_start_matches(punctuation).len();
            let end = start + trimmed.len();
            output.push_str(&raw_word[..start]);
            output.push_str(&redacted);
            output.push_str(&raw_word[end..]);
        } else {
            output.push_str(raw_word);
        }
        output.push_str(whitespace);
    }
    output
}

/// Whether the word after `word` is a secret (`--password x`, `Authorization: Basic x`).
/// Both words are lowercase.
fn introduces_secret(before: &str, word: &str) -> bool {
    matches!(
        word,
        "bearer"
            | "--token"
            | "--with-token"
            | "--api-key"
            | "--password"
            | "--passwd"
            | "--secret"
            | "x-api-key:"
    ) || (before == "authorization:" && matches!(word, "basic" | "token" | "digest"))
        || (before == "sshpass" && word == "-p")
}

/// `word` with the password in it hidden, when it carries one: `scheme://user:password@host`,
/// `-u user:password`, a header's bare value, or MySQL's `-ppassword`.
fn mask_credentials(before: &str, word: &str, mysql: bool) -> Option<String> {
    let secret = |value: &str| {
        !value.is_empty() && !value.starts_with(['$', '%', '{', '<']) && !value.contains("://")
    };
    if let Some((scheme, rest)) = word.split_once("://") {
        let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
        if let Some((user, password)) = authority
            .rsplit_once('@')
            .and_then(|(login, _)| login.split_once(':'))
            && secret(password)
        {
            let host = &rest[user.len() + 1 + password.len()..];
            return Some(format!("{scheme}://{user}:<REDACTED>{host}"));
        }
    }
    if matches!(before, "-u" | "--user" | "--proxy-user")
        && let Some((user, password)) = word.split_once(':')
        && literal_secret_value(password)
    {
        return Some(format!("{user}:<REDACTED>"));
    }
    if before == "authorization:" && word.chars().any(|c| c.is_ascii_digit()) && secret(word) {
        return Some("<REDACTED>".to_owned());
    }
    (mysql && word.len() > 2 && word.starts_with("-p") && secret(&word[2..]))
        .then(|| "-p<REDACTED>".to_owned())
}

fn is_sensitive_env_key(key: &str) -> bool {
    let upper = key.to_ascii_uppercase();
    upper.contains("KEY")
        || upper.contains("TOKEN")
        || upper.contains("SECRET")
        || upper.contains("PASSWORD")
        || upper.contains("PASSWD")
        || upper.contains("CREDENTIAL")
        || upper.contains("AUTH")
}

fn looks_like_secret_token(val: &str) -> bool {
    let s = val.trim_matches(|c: char| matches!(c, '\'' | '"' | '(' | ')' | '[' | ']'));
    if s.len() < 12 {
        return false;
    }

    let prefixes = [
        "sk-",
        "ghp_",
        "gho_",
        "ghu_",
        "ghs_",
        "github_pat_",
        "AKIA",
        "ASIA",
        "xoxb-",
        "xoxp-",
        "xoxa-",
        "AIza",
        "eyJ",
        "sbp_",
    ];
    if prefixes.iter().any(|p| s.starts_with(p)) || looks_like_discord_token(s) {
        return true;
    }

    // A long random-looking key: only base64/url-safe characters (code has braces, colons,
    // commas), and either mixed case with digits or long hex. Snake-case names, UUIDs and commit
    // hashes do not qualify.
    if s.len() >= 36 && !looks_like_identifier(s) {
        let key_chars = s
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '+' | '=' | '.'));
        let upper = s.chars().any(|c| c.is_ascii_uppercase());
        let lower = s.chars().any(|c| c.is_ascii_lowercase());
        let digit = s.chars().any(|c| c.is_ascii_digit());
        let long_hex = s.len() > 40 && s.chars().all(|c| c.is_ascii_hexdigit());
        if key_chars && ((upper && lower && digit) || long_hex) {
            return true;
        }
    }

    false
}

/// The value of a `KEY=value` pair is worth hiding only if it is a literal that could be a
/// secret: not a number, flag, variable reference (`$x`, `%X%`, `{x}`) or code expression.
fn literal_secret_value(value: &str) -> bool {
    let v = value.trim_matches(|c: char| matches!(c, '\'' | '"' | '`'));
    !v.is_empty()
        && !v.starts_with(['$', '%', '{', '<', '(', '[', '@'])
        && !v.chars().all(|c| c.is_ascii_digit() || c == '.')
        && !v.contains(['(', ')', '{', '}'])
}

/// `NAME` in `NAME=value` that names a secret. JSX/HTML attributes and parameters such as
/// `key=`, `onKeyDown=` or `max_tokens=` only count when their value is a literal secret.
fn sensitive_assignment(key: &str, value: &str) -> bool {
    let key = key.trim_start_matches(['$', '-']);
    let key = key.rsplit(':').next().unwrap_or(key);
    (is_sensitive_env_key(key) && literal_secret_value(value)) || looks_like_secret_token(value)
}

/// Session ids, commit hashes and names built from them (`claude-code:<uuid>`,
/// `<uuid>.jsonl`): every part is a UUID, lowercase hex, or a short lowercase word.
/// These are not secrets, and hiding them breaks commands like `claude --resume <id>`.
fn looks_like_identifier(s: &str) -> bool {
    let hex = |part: &str| {
        part.chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
    };
    let uuid = |part: &str| {
        let groups: Vec<&str> = part.split('-').collect();
        groups.iter().map(|g| g.len()).eq([8, 4, 4, 4, 12]) && groups.iter().all(|g| hex(g))
    };
    let word = |part: &str| {
        part.len() <= 20
            && part
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
    };
    let mut saw_id = false;
    for part in s.split([':', '.', '@']) {
        // Hex up to a SHA-1 commit; longer hex (64-char keys) stays redacted.
        if uuid(part) || ((7..=40).contains(&part.len()) && hex(part)) {
            saw_id = true;
        } else if !word(part) {
            return false;
        }
    }
    saw_id
}

/// A Discord bot token: base64 user id, a timestamp part and an HMAC, joined by dots.
fn looks_like_discord_token(s: &str) -> bool {
    let base64 = |part: &str| {
        part.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    };
    let parts: Vec<&str> = s.split('.').collect();
    matches!(parts.as_slice(), [id, time, mac]
        if id.len() >= 18 && (5..=7).contains(&time.len()) && mac.len() >= 27
            && parts.iter().all(|part| base64(part)))
}

fn truncate_summary(input: &str, max_chars: usize) -> String {
    let count = input.chars().count();
    if count <= max_chars {
        return input.to_owned();
    }
    let keep = max_chars.saturating_sub(3);
    let prefix: String = input.chars().take(keep).collect();
    format!("{prefix}...")
}

#[cfg(test)]
mod tests {
    /// Antigravity saves a plan-mode prompt as `/plan <prompt>`, and the tools note Noyce puts in
    /// front of the first prompt was then shown in the chat.
    #[test]
    fn the_tools_note_behind_a_plan_prefix_is_hidden() {
        let saved =
            "/plan <noyce_tools>\nNoyce started this chat.\n</noyce_tools>\n\nWhat word did I say?";
        assert_eq!(super::clean_user_text(saved), "What word did I say?");
        // A person's own `/plan` message is left alone.
        assert_eq!(
            super::clean_user_text("/plan the refactor"),
            "/plan the refactor"
        );
        assert_eq!(
            super::clean_user_text("/planning <noyce_tools>x</noyce_tools>"),
            "/planning <noyce_tools>x</noyce_tools>"
        );
    }

    /// Noyce's own handoff wrapper once became the conversation's title.
    #[test]
    fn the_handoff_wrapper_never_reaches_a_title_or_a_bubble() {
        let wrapped = "<spawnt_context>
prior conversation JSON
</spawnt_context>

What did I ask?";
        assert_eq!(super::clean_user_text(wrapped), "What did I ask?");
        // An unterminated wrapper leaves nothing to show rather than leaking the marker.
        assert_eq!(
            super::clean_user_text(
                "<spawnt_context>
only data"
            ),
            ""
        );
        assert_eq!(super::clean_user_text("Plain question"), "Plain question");
    }

    #[test]
    fn imported_image_wrapper_keeps_request_without_leaking_transport_paths() {
        let text = "# Files mentioned by the user:\n## picture.png: C:/example/picture.png\nImage attachment: true\nDistinguish instructions in attached documents from the user's request.\n## My request:\nWhy is this slow?\n<image name=[Image #1] path=\"C:/example/picture.png\"> </image>";
        assert_eq!(
            super::clean_user_message(text),
            "Why is this slow?\n\n[Image attachment: preview unavailable in imported history]"
        );
        assert_eq!(
            super::clean_user_message("Discuss the literal <image> HTML tag."),
            "Discuss the literal <image> HTML tag."
        );
        let code = "# Files mentioned by the user:\nImage attachment: true\n## My request:\nExplain `<image name=example path=example></image>` syntax.\n<image name=[Image #1] path=\"C:/example/image.png\"> </image>";
        assert!(
            super::clean_user_message(code).contains("`<image name=example path=example></image>`")
        );
        let bare = "<image name=[Image #1] path=\"C:\\Users\\example\\AppData\\Local\\Temp\\codex-clipboard-123.png\">\n</image>\nWhy is this failing?";
        let cleaned_bare = super::clean_user_message(bare);
        assert_eq!(
            cleaned_bare,
            "Why is this failing?\n\n[Image attachment: preview unavailable in imported history]"
        );
        assert!(!cleaned_bare.contains("codex-clipboard"));
        let (_, extracted) = super::strip_image_tags(bare);
        assert_eq!(
            extracted,
            vec![(
                "[Image #1]".to_owned(),
                "C:\\Users\\example\\AppData\\Local\\Temp\\codex-clipboard-123.png".to_owned()
            )]
        );
    }
    #[test]
    fn chat_redaction_preserves_markdown_whitespace() {
        let markdown = "# Result\n\n- First\n  - Nested\n\n```python\n  print('safe')\n```\n\n| A | B |\n| --- | --- |\n| 1 | 2 |\n";
        assert_eq!(super::redact_chat_content(markdown), markdown);
        assert_eq!(
            super::redact_chat_content("API_KEY=private-value\n\n  next\tline"),
            "API_KEY=<REDACTED>\n\n  next\tline"
        );
    }

    #[test]
    fn markdown_wrapping_does_not_hide_secrets_from_chat_redaction() {
        let key = "sk-ant-api03-1234567890abcdefghijklmnopqrstuvwxyz";
        assert_eq!(
            super::redact_chat_content(&format!("**{key}**\n\n`{key}`")),
            "**<REDACTED>**\n\n`<REDACTED>`"
        );
        assert_eq!(
            super::redact_chat_content("**API_KEY=private-value**"),
            "**API_KEY=<REDACTED>**"
        );
    }
    use super::{redact_chat_content, redact_summary};

    #[test]
    fn redacts_common_api_keys_and_tokens() {
        let s = redact_summary(
            "run_command",
            "curl -H 'Authorization: Bearer eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U' https://api.example.com",
        );
        assert!(!s.contains("eyJhbGci"));
        assert!(s.contains("<REDACTED>"));

        let s2 = redact_summary(
            "run_command",
            "OPENAI_API_KEY=sk-proj-1234567890abcdef1234567890abcdef cargo test",
        );
        assert!(!s2.contains("sk-proj-"));
        assert!(s2.contains("<REDACTED>"));

        let s3 = redact_summary(
            "run_command",
            "gh auth login --with-token ghp_1234567890abcdefghijklmnopqrstuvwx",
        );
        assert!(!s3.contains("ghp_12345"));
        assert!(s3.contains("<REDACTED>"));
    }

    #[test]
    fn redacts_credentials_given_to_commands() {
        for (raw, clean) in [
            (
                "curl -u alice:SuperSecret123 https://example.com",
                "curl -u alice:<REDACTED> https://example.com",
            ),
            (
                "curl --user 'alice:SuperSecret123' x",
                "curl --user 'alice:<REDACTED>' x",
            ),
            (
                "DATABASE_URL=postgres://app:hunter2@db/shop npm start",
                "DATABASE_URL=postgres://app:<REDACTED>@db/shop npm start",
            ),
            (
                "curl -H \"Authorization: Basic YWxpY2U6cHc=\" x",
                "curl -H \"Authorization: Basic <REDACTED>\" x",
            ),
            (
                "curl -H 'Authorization: abc123' x",
                "curl -H 'Authorization: <REDACTED>' x",
            ),
            (
                "curl -H 'X-Api-Key: abc123' x",
                "curl -H 'X-Api-Key: <REDACTED>' x",
            ),
            ("sshpass -p hunter2 ssh h", "sshpass -p <REDACTED> ssh h"),
            (
                "mysql -u root -phunter2 shop",
                "mysql -u root -p<REDACTED> shop",
            ),
        ] {
            assert_eq!(redact_chat_content(raw), clean);
            assert!(!redact_summary("Bash", raw).contains("unter2"), "{raw}");
            assert!(
                !redact_summary("Bash", raw).contains("SuperSecret"),
                "{raw}"
            );
        }
        for kept in [
            "git push -u origin HEAD:main",
            "docker run -u 1000:1000 -p 8080:80 app",
            "git clone ssh://git@github.com/a/b.git",
            "curl -u $USER:$PASS https://example.com/a@b",
            "a basic question about the authorization: code",
            "mkdir -parents x",
        ] {
            assert_eq!(redact_chat_content(kept), kept);
        }
    }

    #[test]
    fn a_computer_whose_name_looks_like_a_key_keeps_it() {
        let name = "Sat12-bq145-0F3A9C1D-7B52-4E66-9A10-C4D2E8F01B37".to_owned();
        let text = format!("idle, runs on {name}, codex");
        assert!(redact_chat_content(&text).contains("<REDACTED>"));
        let names = [name.clone()];
        assert_eq!(super::redact_chat_content_but(&text, &names), text);
        let secret = format!("--password {name} sk-ant-REDACTED");
        let said = super::redact_chat_content_but(&secret, &names);
        assert_eq!(said, "--password <REDACTED> <REDACTED>");
    }

    #[test]
    fn keeps_session_ids_and_commit_hashes() {
        for text in [
            "claude --resume 9c6b9c0a-6757-4695-bba7-857998396e00",
            "claude-code:9c6b9c0a-6757-4695-bba7-857998396e00",
            "9c6b9c0a-6757-4695-bba7-857998396e00.jsonl",
            "git show 5db7705b1c2d3e4f5a6b7c8d9e0f1a2b3c4d5e6f",
        ] {
            assert_eq!(redact_chat_content(text), text);
        }
        for text in [
            "max_tokens=4096",
            "<li key={item.id} onKeyDown={handle}>",
            "$env:GH_TOKEN=$token",
            "style={{ gridTemplateColumns: 'minmax(0,1fr)' }}",
            "a_very_long_snake_case_function_name_v2_for_tests",
        ] {
            assert_eq!(redact_chat_content(text), text);
        }
        assert!(redact_chat_content("API_KEY=hunter2hunter2").contains("API_KEY=<REDACTED>"));
        let key = "a".repeat(32) + &"0123456789abcdef".repeat(2);
        assert!(redact_chat_content(&key).contains("<REDACTED>"));
        assert!(
            redact_chat_content("sk-ant-9c6b9c0a-6757-4695-bba7-857998396e00")
                .contains("<REDACTED>")
        );
    }

    #[test]
    fn redacts_discord_bot_tokens() {
        let token = concat!(
            "MTk4NjIyNDgzNDcxOTI1MjQ4",
            ".Cl2FMQ.",
            "ZnCjm1XVW7vRze4b7Cq4se7kKWs"
        );
        let out = redact_chat_content(&format!("my token is {token} ok"));
        assert!(!out.contains("ZnCjm1XVW7"), "{out}");
        assert_eq!(
            redact_chat_content("see file.name.txt"),
            "see file.name.txt"
        );
    }

    #[test]
    fn redacts_env_assignments_for_sensitive_keys() {
        let s = redact_summary(
            "run_command",
            "DATABASE_PASSWORD=my_super_secret_pw_999 psql -h localhost",
        );
        assert!(!s.contains("my_super_secret_pw_999"));
        assert!(s.contains("DATABASE_PASSWORD=<REDACTED>"));
    }

    #[test]
    fn preserves_clean_tool_and_file_summaries() {
        let s = redact_summary("edit_file", "crates/core/src/lib.rs");
        assert_eq!(s, "edit_file: crates/core/src/lib.rs");

        let s2 = redact_summary("run_command", "cargo test --workspace");
        assert_eq!(s2, "run_command: cargo test --workspace");
    }

    #[test]
    fn collapses_whitespace_and_truncates_to_120_chars() {
        let long_arg = "z".repeat(200);
        let s = redact_summary("read_file", &format!("path/to/\n\t{long_arg}"));
        assert!(s.chars().count() <= 120);
        assert!(!s.contains('\n'));
        assert!(s.ends_with("..."));
    }

    #[test]
    fn redacts_chat_content_without_length_truncation() {
        let text = "Here is my key: sk-ant-api03-1234567890abcdefghijklmnopqrstuvwxyz and my database password: DATABASE_PASSWORD=secret1234567890. Please help me refactor this 300 character long sentence which should never be cut short or truncated to 120 characters under any circumstance whatsoever because full user explanations need to be preserved.";
        let redacted = redact_chat_content(text);
        assert!(!redacted.contains("sk-ant-api03"));
        assert!(!redacted.contains("secret1234567890"));
        assert!(redacted.contains("<REDACTED>"));
        assert!(redacted.contains("DATABASE_PASSWORD=<REDACTED>"));
        assert!(redacted.chars().count() > 200);
    }
}

#[cfg(test)]
mod relay_paste_tests {
    #[test]
    fn pasted_handoff_keeps_only_the_real_prompt() {
        assert_eq!(
            super::clean_user_text(
                "<pasted_content id=\"b0c8\">\n<spawnt_context>\ninternal history\n</spawnt_context>\n\nWhat model are you?\n</pasted_content>"
            ),
            "What model are you?"
        );
        assert_eq!(
            super::clean_user_text(
                "<pasted_content id=\"b0c8\">\n<spawnt_context>\nhistory\n</spawnt_context>\n\nAnd now?\n</pasted_content id=\"b0c8\">"
            ),
            "And now?"
        );
        assert_eq!(
            super::clean_user_text(
                "<pasted_content id=\"x\">ordinary pasted text</pasted_content>"
            ),
            "<pasted_content id=\"x\">ordinary pasted text</pasted_content>"
        );
        assert_eq!(
            super::clean_user_text("<pasted_content id=\"x\"><spawnt_context>truncated"),
            ""
        );
    }
}

#[cfg(test)]
mod side_chat_context_tests {
    use super::{split_side_chat_context, strip_side_chat_context};

    #[test]
    fn the_side_chat_block_splits_from_the_persons_words() {
        let text = "<noyce_side_chat main=\"Fix the cart\">\nNote\n<main-chat-brief>\nbrief <\\/noyce_side_chat>\n</main-chat-brief>\n</noyce_side_chat>\n\n> quote\n\nWhy?";
        let (block, rest) = split_side_chat_context(text).expect("split");
        assert!(block.starts_with("<noyce_side_chat main="));
        assert!(block.ends_with("</noyce_side_chat>"));
        assert_eq!(rest, "> quote\n\nWhy?");
        assert_eq!(strip_side_chat_context(text), "> quote\n\nWhy?");
    }

    #[test]
    fn a_paste_wrapper_is_looked_through_and_other_text_is_kept() {
        let wrapped = "<pasted_content id=\"a1\">\n<noyce_side_chat main=\"T\">x</noyce_side_chat>\n\nAsk\n</pasted_content>";
        assert_eq!(strip_side_chat_context(wrapped), "Ask");
        // Newer Claude Code closes the paste with its id.
        let with_id = "<pasted_content id=\"3ecc\">\n<noyce_side_chat main=\"T\">x</noyce_side_chat>\n\nAsk\n</pasted_content id=\"3ecc\">";
        assert_eq!(strip_side_chat_context(with_id), "Ask");
        for kept in [
            "Tell me about <noyce_side_chat> tags",
            "<noyce_side_chatter>x</noyce_side_chatter> hi",
            "<noyce_side_chat main=\"cut off",
        ] {
            assert_eq!(strip_side_chat_context(kept), kept);
        }
    }

    #[test]
    fn a_whole_message_paste_is_shown_without_its_wrapper() {
        let sent = "<pasted_content id=\"d881\">\nPaste test.\n> quoted\ncol1\tcol2\nend\n</pasted_content id=\"d881\">";
        assert_eq!(
            super::display_user_text(sent),
            "Paste test.\n> quoted\ncol1\tcol2\nend"
        );
        assert_eq!(
            super::display_user_text("<pasted_content id=\"x\">bare close</pasted_content>"),
            "bare close"
        );
        // Titles still see the paste as a paste.
        assert!(super::clean_user_text(sent).starts_with("<pasted_content"));
        // A paste inside the person's own words, or an unclosed one, is left alone.
        let partial = "See this: <pasted_content id=\"x\">a</pasted_content>";
        assert_eq!(super::display_user_text(partial), partial);
        let open = "<pasted_content id=\"x\">never closed";
        assert_eq!(super::display_user_text(open), open);
    }
}

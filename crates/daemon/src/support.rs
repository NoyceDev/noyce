//! "Report a problem": opt-in diagnostics, redaction, and delivery to noyce.dev.
//!
//! Nothing here runs unless the person asks for it. Logs and device details are collected only
//! when they tick the matching box, and everything is passed through [`redact`] before it is
//! shown in the preview or sent. The report itself goes to `https://noyce.dev/api/report`.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;

/// Longest description the site accepts, in characters.
pub(crate) const MAX_DESCRIPTION_CHARS: usize = 10_000;
/// Largest single attachment, in bytes. Matches the site's limit.
pub(crate) const MAX_ATTACHMENT_BYTES: usize = 512 * 1024;
/// How much of the log files is read: the newest part, never more than this.
const LOG_TAIL_BYTES: usize = 200 * 1024;
const REDACTED: &str = "[redacted]";

/// Keys whose value is a secret. Longest names first so `access_token` wins over `token`.
const SECRET_KEYS: &[&str] = &[
    "client_secret",
    "refresh_token",
    "access_token",
    "session_token",
    "bearer_token",
    "private_key",
    "secret_key",
    "access_key",
    "auth_token",
    "set-cookie",
    "x-api-key",
    "authorization",
    "id_token",
    "api_key",
    "api-key",
    "apikey",
    "password",
    "passwd",
    "cookie",
    "secret",
    "token",
];

/// Keys whose value runs to the end of the line when unquoted (`Authorization: Bearer abc def`).
const LINE_KEYS: &[&str] = &["authorization", "cookie", "set-cookie"];

/// Prefixes of well-known credentials. Any word that starts with one is removed whole.
const TOKEN_PREFIXES: &[&str] = &[
    "sk-ant-",
    "sk-proj-",
    "sk-",
    "ghp_",
    "gho_",
    "ghu_",
    "ghs_",
    "ghr_",
    "github_pat_",
    "glpat-",
    "xoxb-",
    "xoxp-",
    "xoxa-",
    "xapp-",
    "AIza",
    "AKIA",
    "ya29.",
    "re_",
    "pk_live_",
    "sk_live_",
    "rk_live_",
    "npm_",
    "sbp_",
];

/// A screen that failed to draw, as the console reports it for this computer's own log. An error's
/// words can quote a chat, so there is no field for them, and [`ScreenError::line`] refuses
/// anything that is not a kind of error or a place in Noyce's script.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ScreenError {
    r#where: String,
    kind: String,
    react: Option<u16>,
    #[serde(default)]
    at: Vec<String>,
}

impl ScreenError {
    /// The line for the log, or `None` when any part is something else than it should be.
    pub(crate) fn line(&self) -> Option<String> {
        let number = |text: &str| {
            (1..=9).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_digit())
        };
        let place = |text: &String| {
            let mut parts = text.splitn(3, ':');
            let (Some(file), Some(row), Some(column)) = (parts.next(), parts.next(), parts.next())
            else {
                return false;
            };
            file.strip_suffix(".js").is_some_and(|name| {
                (1..=60).contains(&name.len())
                    && name
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
            }) && number(row)
                && number(column)
        };
        let sound = matches!(self.r#where.as_str(), "app" | "view" | "message")
            && (1..=40).contains(&self.kind.len())
            && self.kind.bytes().all(|byte| byte.is_ascii_alphabetic())
            && self.at.len() <= 12
            && self.at.iter().all(place);
        sound.then(|| {
            let react = self
                .react
                .map_or_else(String::new, |code| format!(" (React error {code})"));
            format!(
                "{} could not be drawn: {}{react} at {}",
                self.r#where,
                self.kind,
                self.at.join(" < ")
            )
        })
    }
}

fn is_word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')
}

/// Removes secrets, other people's email addresses and home-directory user names from `text`.
/// `keep_email` is the reply address the person typed; it is the only address left in place.
#[must_use]
pub(crate) fn redact(text: &str, keep_email: Option<&str>) -> String {
    let text = redact_home(text);
    let text = redact_key_values(&text);
    let text = redact_bearer(&text);
    let text = redact_url_userinfo(&text);
    let text = redact_words(&text);
    redact_emails(&text, keep_email)
}

/// Replaces the user name in `/home/NAME/`, `/Users/NAME/`, `C:\Users\NAME\` (also JSON-escaped
/// and `/mnt/c/Users/NAME/`) and the real home folder, wherever it appears.
fn redact_home(text: &str) -> String {
    let mut out = text.to_owned();
    let home = noyce_platform::user_home_dir()
        .to_string_lossy()
        .into_owned();
    if home.len() > 3 && home != "." {
        out = out.replace(&home, "~");
        let slashed = home.replace('\\', "/");
        if slashed != home {
            out = out.replace(&slashed, "~");
        }
    }
    for marker in ["/home/", "/users/", "\\\\users\\\\", "\\users\\"] {
        out = redact_after_marker(&out, marker);
    }
    out
}

fn redact_after_marker(text: &str, marker: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while let Some(found) = lower[at..].find(marker) {
        let start = at + found;
        let name_start = start + marker.len();
        out.push_str(&text[at..name_start]);
        let rest = &text[name_start..];
        let len = rest
            .find(|c: char| {
                matches!(
                    c,
                    '/' | '\\' | ' ' | '"' | '\'' | '\n' | '\r' | ':' | ',' | ')'
                )
            })
            .unwrap_or(rest.len());
        let name = &rest[..len];
        if name.is_empty() || name == "~" || name == "[user]" {
            at = name_start;
            continue;
        }
        out.push_str("[user]");
        at = name_start + len;
    }
    out.push_str(&text[at..]);
    out
}

fn redact_key_values(text: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    'scan: while i < text.len() {
        let prev_alpha = i > 0 && bytes[i - 1].is_ascii_alphabetic();
        if bytes[i].is_ascii_alphabetic() && !prev_alpha {
            for key in SECRET_KEYS {
                if !lower[i..].starts_with(key) {
                    continue;
                }
                let mut j = i + key.len();
                // Allow a closing quote after the key, then spaces, then : or =.
                if matches!(bytes.get(j), Some(b'"' | b'\'')) {
                    j += 1;
                }
                while matches!(bytes.get(j), Some(b' ' | b'\t')) {
                    j += 1;
                }
                if !matches!(bytes.get(j), Some(b':' | b'=')) {
                    continue;
                }
                j += 1;
                while matches!(bytes.get(j), Some(b' ' | b'\t')) {
                    j += 1;
                }
                let value_end = secret_value_end(text, j, LINE_KEYS.contains(key));
                if value_end == j {
                    continue;
                }
                let value = &text[j..value_end];
                if matches!(value, "null" | "true" | "false" | "None" | "\"\"" | "''")
                    || value.starts_with("[redacted")
                {
                    continue;
                }
                out.push_str(&text[i..j]);
                if matches!(bytes.get(j), Some(b'"' | b'\'')) {
                    out.push(bytes[j] as char);
                    out.push_str(REDACTED);
                    out.push(bytes[j] as char);
                } else {
                    out.push_str(REDACTED);
                }
                i = value_end;
                continue 'scan;
            }
        }
        let ch = text[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// End of the secret value that starts at `start`: the closing quote, the end of the line, or the
/// next delimiter.
fn secret_value_end(text: &str, start: usize, to_line_end: bool) -> usize {
    let rest = &text[start..];
    let mut chars = rest.char_indices();
    match chars.next() {
        None => start,
        Some((_, quote @ ('"' | '\''))) => {
            let mut escaped = false;
            for (offset, c) in chars {
                if escaped {
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == quote {
                    return start + offset + 1;
                } else if c == '\n' {
                    return start + offset;
                }
            }
            text.len()
        }
        Some(_) if to_line_end => {
            let line_end = rest.find(['\n', '\r']).unwrap_or(rest.len());
            let line = &rest[..line_end];
            let scheme_len = line.find(' ').unwrap_or(line.len());
            let is_scheme = matches!(
                line[..scheme_len].to_ascii_lowercase().as_str(),
                "bearer" | "basic" | "digest" | "token"
            );
            if is_scheme && scheme_len < line.len() {
                let after = &line[scheme_len + 1..];
                start + scheme_len + 1 + after.find(' ').unwrap_or(after.len())
            } else {
                start + line_end
            }
        }
        Some(_) => {
            start
                + rest
                    .find(|c: char| {
                        c.is_whitespace() || matches!(c, ',' | ';' | '}' | ']' | '&' | ')')
                    })
                    .unwrap_or(rest.len())
        }
    }
}

fn redact_bearer(text: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while let Some(found) = lower[at..].find("bearer ") {
        let start = at + found;
        let value_start = start + "bearer ".len();
        out.push_str(&text[at..value_start]);
        let rest = &text[value_start..];
        let len = rest
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ';'))
            .unwrap_or(rest.len());
        if len == 0 || &rest[..len] == REDACTED {
            at = value_start;
            continue;
        }
        out.push_str(REDACTED);
        at = value_start + len;
    }
    out.push_str(&text[at..]);
    out
}

/// `https://user:password@host` becomes `https://[redacted]@host`.
fn redact_url_userinfo(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while let Some(found) = text[at..].find("://") {
        let auth_start = at + found + 3;
        out.push_str(&text[at..auth_start]);
        let rest = &text[auth_start..];
        let end = rest
            .find(|c: char| c.is_whitespace() || matches!(c, '/' | '"' | '\'' | '?' | '#'))
            .unwrap_or(rest.len());
        let authority = &rest[..end];
        if let Some(pos) = authority.rfind('@').filter(|_| authority.contains(':')) {
            out.push_str(REDACTED);
            out.push_str(&authority[pos..]);
        } else {
            out.push_str(authority);
        }
        at = auth_start + end;
    }
    out.push_str(&text[at..]);
    out
}

fn looks_like_jwt(word: &str) -> bool {
    let parts: Vec<&str> = word.split('.').collect();
    parts.len() == 3
        && word.starts_with("eyJ")
        && parts.iter().all(|p| {
            p.len() >= 8
                && p.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '='))
        })
}

/// A long random-looking run (letters and digits mixed, not plain hex like a commit hash).
fn looks_like_secret_blob(word: &str) -> bool {
    word.len() >= 32
        && !word.contains('.')
        && word.chars().any(|c| c.is_ascii_digit())
        && word.chars().any(|c| c.is_ascii_uppercase())
        && word.chars().any(|c| c.is_ascii_lowercase())
        && !word.chars().all(|c| c.is_ascii_hexdigit())
}

fn redact_words(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        if word.is_empty() {
            return;
        }
        let trimmed = word.trim_end_matches('.');
        let prefixed = TOKEN_PREFIXES
            .iter()
            .any(|p| trimmed.starts_with(p) && trimmed.len() >= p.len() + 8);
        if prefixed || looks_like_jwt(trimmed) || looks_like_secret_blob(trimmed) {
            out.push_str(REDACTED);
            out.push_str(&word[trimmed.len()..]);
        } else {
            out.push_str(word);
        }
        word.clear();
    };
    for c in text.chars() {
        if is_word_char(c) {
            word.push(c);
        } else {
            flush(&mut word, &mut out);
            out.push(c);
        }
    }
    flush(&mut word, &mut out);
    out
}

fn redact_emails(text: &str, keep_email: Option<&str>) -> String {
    let keep = keep_email
        .map(|e| e.trim().to_ascii_lowercase())
        .filter(|e| !e.is_empty());
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while let Some(found) = text[at..].find('@') {
        let at_sign = at + found;
        let local_start = text[at..at_sign]
            .rfind(|c: char| {
                !(c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '%' | '+' | '-'))
            })
            .map_or(at, |p| at + p + 1);
        let after = &text[at_sign + 1..];
        let domain_len = after
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '-')))
            .unwrap_or(after.len());
        let domain = after[..domain_len].trim_end_matches(['.', '-']);
        let is_email = local_start < at_sign && domain.contains('.') && !domain.starts_with('.');
        if is_email {
            let end = at_sign + 1 + domain.len();
            let address = text[local_start..end].to_ascii_lowercase();
            out.push_str(&text[at..local_start]);
            if keep.as_deref() == Some(address.as_str()) {
                out.push_str(&text[local_start..end]);
            } else {
                out.push_str("[email]");
            }
            at = end;
        } else {
            out.push_str(&text[at..=at_sign]);
            at = at_sign + 1;
        }
    }
    out.push_str(&text[at..]);
    out
}

/// Keeps the newest `limit` bytes of `text`, starting on a line boundary, and says so.
#[must_use]
pub(crate) fn keep_tail(text: &str, limit: usize) -> String {
    if text.len() <= limit {
        return text.to_owned();
    }
    let mut start = text.len() - limit;
    while !text.is_char_boundary(start) {
        start += 1;
    }
    let cut = text[start..].find('\n').map_or(start, |p| start + p + 1);
    format!(
        "[Older lines were left out to keep this under {} KB.]\n{}",
        limit / 1024,
        &text[cut..]
    )
}

/// Most bytes read from the end of one log file: enough to fill the budget after noise is dropped.
const LOG_READ_BYTES: u64 = 4 * LOG_TAIL_BYTES as u64;

/// A Chromium log line (`[pid:tid:MMDD/HHMMSS.mmm:ERROR:file(line)] ...`), such as the GPU and
/// disk cache errors an extra desktop-app start wrote into older daemon logs.
fn is_chromium_line(line: &str) -> bool {
    line.starts_with('[')
        && line
            .get(..64)
            .unwrap_or(line)
            .split(']')
            .next()
            .is_some_and(|head| {
                [":ERROR:", ":WARNING:", ":INFO:", ":VERBOSE"]
                    .iter()
                    .any(|level| head.contains(level))
            })
}

/// The newest log text from the Noyce logs folder, redacted: the daemon's own logs first, then the
/// desktop app's, then the other files, newest first. Chromium noise is left out and counted. Only the end of each file is
/// read. Empty files and other file types are skipped. Returns the text and how many files it
/// came from.
#[must_use]
pub(crate) fn collect_logs(logs_dir: &Path, keep_email: Option<&str>) -> (String, usize) {
    let mut files: Vec<(std::time::SystemTime, std::path::PathBuf)> = std::fs::read_dir(logs_dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            e.path()
                .extension()
                .is_some_and(|x| x == "log" || x == "txt")
        })
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    // The daemon's logs, then the desktop app's, then the rest.
    let rank = |path: &Path| {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        if name.starts_with("daemon") {
            0
        } else if name.starts_with("desktop") {
            1
        } else {
            2
        }
    };
    files.sort_by_key(|(modified, path)| (rank(path), std::cmp::Reverse(*modified)));
    let mut budget = LOG_TAIL_BYTES;
    let mut sections = Vec::new();
    for (_, path) in files {
        if budget == 0 {
            break;
        }
        let Ok(size) = std::fs::metadata(&path).map(|meta| meta.len()) else {
            continue;
        };
        let start = size.saturating_sub(LOG_READ_BYTES);
        let Ok(chunk) = noyce_platform::read_from_offset_limited(&path, start, LOG_READ_BYTES)
        else {
            continue;
        };
        let text = String::from_utf8_lossy(&chunk.bytes);
        // A read that starts mid-file starts mid-line: drop that partial line.
        let text = if start > 0 {
            text.split_once('\n').map_or("", |(_, rest)| rest)
        } else {
            &text
        };
        let mut noise = 0usize;
        let kept: String = text
            .split_inclusive('\n')
            .filter(|line| {
                let chromium = is_chromium_line(line);
                noise += usize::from(chromium);
                !chromium
            })
            .collect();
        if kept.trim().is_empty() && noise == 0 {
            continue;
        }
        let mut tail = keep_tail(&kept, budget);
        if start > 0 && tail.len() == kept.len() {
            tail = format!(
                "[Older lines were left out to keep this under {} KB.]\n{tail}",
                LOG_TAIL_BYTES / 1024
            );
        }
        if noise > 0 {
            tail = format!("[{noise} lines of Chromium cache messages were left out.]\n{tail}");
        }
        budget = budget.saturating_sub(tail.len());
        let name = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        sections.push(format!("===== {name} =====\n{}", redact(&tail, keep_email)));
    }
    if sections.is_empty() {
        return ("No Noyce log files were found on this computer yet. Nothing from your logs would be sent.\n".to_owned(), 0);
    }
    let count = sections.len();
    (keep_tail(&sections.join("\n"), MAX_ATTACHMENT_BYTES), count)
}

/// Plain-text device details: system, version, installed agents and settings without secrets.
#[must_use]
pub(crate) fn device_details(
    agents: &[crate::doctor::AgentCliStatus],
    settings: &Value,
    keep_email: Option<&str>,
) -> String {
    let mut text = format!(
        "Noyce version: {}\nOperating system: {}\nArchitecture: {}\n\nAgents:\n",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    for a in agents {
        let line = if a.detected {
            format!(
                "  {}: {}\n",
                a.agent,
                a.version.as_deref().unwrap_or("installed, version unknown")
            )
        } else {
            format!("  {}: not installed\n", a.agent)
        };
        text.push_str(&line);
    }
    text.push_str("\nSettings (secrets removed):\n");
    text.push_str(&serde_json::to_string_pretty(settings).unwrap_or_default());
    text.push('\n');
    keep_tail(&redact(&text, keep_email), MAX_ATTACHMENT_BYTES)
}

/// Everything the preview shows: version, redacted logs and redacted device details.
pub(crate) async fn diagnostics(
    settings: &noyce_core::UserSettings,
    logs_dir: &Path,
    keep_email: Option<&str>,
) -> Value {
    let agents = crate::doctor::probe_agent_clis().await;
    let (logs, log_files) = collect_logs(logs_dir, keep_email);
    let device = device_details(&agents, &settings_json(settings), keep_email);
    json!({
        "version": env!("CARGO_PKG_VERSION"),
        "logs": logs,
        "log_files": log_files,
        "device_details": device,
    })
}

/// What the console sends to the daemon.
#[derive(Debug, Deserialize)]
pub(crate) struct ReportInput {
    /// `bug`, `problem` or `feedback`.
    pub(crate) kind: String,
    /// What the person wrote.
    pub(crate) description: String,
    /// Where replies go, when they gave one.
    #[serde(default)]
    pub(crate) email: Option<String>,
    /// The exact log text the person previewed, when they ticked the box.
    #[serde(default)]
    pub(crate) logs: Option<String>,
    /// The exact device details the person previewed, when they ticked the box.
    #[serde(default)]
    pub(crate) device_details: Option<String>,
}

/// What goes to noyce.dev.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub(crate) struct ReportPayload {
    /// Report kind.
    pub(crate) kind: String,
    /// Description.
    pub(crate) description: String,
    /// Reply address.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) email: Option<String>,
    /// Noyce version.
    pub(crate) app_version: String,
    /// Redacted logs, only when opted in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) logs: Option<String>,
    /// Redacted device details, only when opted in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) device_details: Option<String>,
}

/// A refusal with the words the person will read.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ReportError {
    /// HTTP status for the console.
    pub(crate) status: u16,
    /// Stable code for tests and the console.
    pub(crate) code: &'static str,
    /// What happened and how to recover.
    pub(crate) message: String,
}

fn valid_email(email: &str) -> bool {
    let Some((local, domain)) = email.split_once('@') else {
        return false;
    };
    email.len() <= 254
        && !local.is_empty()
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !email
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '<' | '>' | ','))
}

/// Checks the input and builds the payload. Attachments are redacted again here so a console that
/// forgot to is not trusted with secrets.
///
/// # Errors
/// A [`ReportError`] with status 400 or 413 for an unknown kind, an empty or too long
/// description, a malformed address or an oversized attachment.
pub(crate) fn build_payload(input: ReportInput) -> Result<ReportPayload, ReportError> {
    let bad = |code, message: &str| ReportError {
        status: 400,
        code,
        message: message.to_owned(),
    };
    if !matches!(input.kind.as_str(), "bug" | "problem" | "feedback") {
        return Err(bad(
            "kind",
            "Choose Bug, Problem or Feedback, then send again.",
        ));
    }
    let description = input.description.trim().to_owned();
    if description.is_empty() {
        return Err(bad(
            "description",
            "Describe what happened, then send again.",
        ));
    }
    if description.chars().count() > MAX_DESCRIPTION_CHARS {
        return Err(bad(
            "description_too_long",
            "The description is longer than 10,000 characters. Shorten it, then send again.",
        ));
    }
    let email = input
        .email
        .map(|e| e.trim().to_owned())
        .filter(|e| !e.is_empty());
    if let Some(e) = &email
        && !valid_email(e)
    {
        return Err(bad(
            "email",
            "That reply email doesn't look right. Fix it or clear it, then send again.",
        ));
    }
    let keep = email.clone();
    let keep = keep.as_deref();
    let attach = |text: Option<String>, what: &str| -> Result<Option<String>, ReportError> {
        let Some(text) = text else { return Ok(None) };
        if text.len() > MAX_ATTACHMENT_BYTES * 2 {
            return Err(ReportError {
                status: 413,
                code: "attachment_too_large",
                message: format!("The {what} are too large to send. Untick them and send again."),
            });
        }
        Ok(Some(keep_tail(&redact(&text, keep), MAX_ATTACHMENT_BYTES)))
    };
    Ok(ReportPayload {
        kind: input.kind,
        description: redact_description(&description),
        email,
        app_version: env!("CARGO_PKG_VERSION").to_owned(),
        logs: attach(input.logs, "logs")?,
        device_details: attach(input.device_details, "device details")?,
    })
}

/// The description is the person's own words: only credentials are removed, not email addresses
/// or names they chose to write.
fn redact_description(text: &str) -> String {
    redact_words(&redact_bearer(&redact_key_values(text)))
}

/// Where reports are posted. `NOYCE_REPORT_URL` exists for tests and self-hosted sites.
#[must_use]
pub(crate) fn report_url() -> String {
    if let Ok(url) = noyce_core::env::var("REPORT_URL")
        && !url.trim().is_empty()
    {
        return url.trim().to_owned();
    }
    let base = noyce_core::branding::branding()
        .map_or_else(|| "https://noyce.dev".to_owned(), |b| b.base_url.clone());
    format!("{}/api/report", base.trim_end_matches('/'))
}

/// Posts the report. Success means noyce.dev accepted and emailed it.
///
/// # Errors
/// A [`ReportError`] saying what happened: the site could not be reached, it refused the report,
/// or it is not set up to take reports yet. Never reports success on a failure.
pub(crate) async fn send_report(url: &str, payload: &ReportPayload) -> Result<Value, ReportError> {
    let unreachable = || ReportError {
        status: 502,
        code: "unreachable",
        message:
            "Couldn't reach noyce.dev. Check your connection and send again; your text is kept."
                .to_owned(),
    };
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|_| unreachable())?;
    let response = client
        .post(url)
        .json(payload)
        .send()
        .await
        .map_err(|_| unreachable())?;
    let status = response.status();
    let body: Value = response.json().await.unwrap_or(Value::Null);
    if status.is_success() && body.get("ok").and_then(Value::as_bool) == Some(true) {
        return Ok(body);
    }
    let site_message = body.get("error").and_then(Value::as_str).unwrap_or("");
    let message = match status.as_u16() {
        429 => "Too many reports from this network just now. Wait a few minutes and send again; your text is kept.".to_owned(),
        503 => "noyce.dev can't take reports right now, so nothing was sent. Try again later, or email support@noyce.dev; your text is kept.".to_owned(),
        _ if !site_message.is_empty() => format!("noyce.dev said: {site_message} Your text is kept."),
        code => format!("noyce.dev didn't accept the report (error {code}). Send again in a moment; your text is kept."),
    };
    Err(ReportError {
        status: 502,
        code: "rejected",
        message,
    })
}

/// Settings as JSON for the device details: the saved user settings only.
#[must_use]
pub(crate) fn settings_json(settings: &noyce_core::UserSettings) -> Value {
    serde_json::to_value(settings).unwrap_or_else(|_| json!({}))
}

#[cfg(test)]
#[path = "support_tests.rs"]
mod tests;

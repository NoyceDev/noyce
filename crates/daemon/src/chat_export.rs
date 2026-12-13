//! Manual handoff: exports a whole conversation as Markdown.
//!
//! The export reads every stored page of the conversation, across every agent session it went
//! through (model switches and handoffs keep one conversation id), not just what a chat view has
//! loaded. It opens with a header (title, folder, branch, agents) and a handoff brief built from
//! the same summary Noyce hands an agent on a switch, then the full transcript in order. Text is
//! passed through [`noyce_core::redact`] again on the way out, long tool output is cut with a
//! note, and the whole file is kept under [`MAX_EXPORT_BYTES`] by leaving out the oldest messages.
//!
//! Served by the remote command `export_chat` (desktop, website and phone) and by
//! `GET /api/v1/sessions/{id}/export` (local REST, used by `noyce session export`).

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::Path;
use std::sync::Arc;

use axum::extract::{Path as AxumPath, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use noyce_core::redact::{
    clean_user_message, redact_chat_content, split_side_chat_context, strip_side_chat_context,
};
use noyce_core::{ChatEvent, ChatRole};
use noyce_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::Mutex;

/// Largest Markdown file an export produces. Older messages are left out past it, with a note.
pub(crate) const MAX_EXPORT_BYTES: usize = 4 * 1024 * 1024;
/// Events read per page (the store's own page cap).
const PAGE: usize = 5000;
/// Stop reading history after this many events; the newest are kept.
const MAX_READ_EVENTS: usize = 200_000;
/// Longest tool output kept per tool step.
const TOOL_CHARS: usize = 2_000;
/// Longest single message kept.
const MESSAGE_CHARS: usize = 40_000;
/// Longest agent thought kept.
const THOUGHT_CHARS: usize = 600;
/// Tool output up to this length, on one line, is shown inline in the step list.
const INLINE_TOOL_CHARS: usize = 160;

const READ_FAILED: &str = "Could not read this chat's history from the local database. Wait a moment and try again. If it keeps failing, restart Noyce.";

/// One agent session the conversation ran in, in the order it was used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AgentUse {
    pub(crate) agent: String,
    pub(crate) model: Option<String>,
}

/// Everything read from the database for one export. Collected under the database lock;
/// [`enrich_from_disk`] then adds what Git knows without holding it.
#[derive(Debug, Clone)]
pub(crate) struct Collected {
    requested: String,
    pub(crate) root: String,
    pub(crate) title: String,
    pub(crate) folder: Option<String>,
    branch: Option<String>,
    worktree: Option<String>,
    files: Option<Vec<String>>,
    agents: Vec<AgentUse>,
    pub(crate) speakers: HashMap<String, AgentUse>,
    state: Option<String>,
    pub(crate) events: Vec<ChatEvent>,
    /// True when history past the read cap was not read.
    pub(crate) older_unread: bool,
}

/// Export options.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Options {
    /// Header and handoff brief only, without the transcript.
    pub brief_only: bool,
    /// Size cap for the Markdown, in bytes.
    pub max_bytes: usize,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            brief_only: false,
            max_bytes: MAX_EXPORT_BYTES,
        }
    }
}

/// A finished export.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct ChatExport {
    pub markdown: String,
    pub title: String,
    pub file_name: String,
    /// Messages from the person and the agents in the file.
    pub messages: usize,
    /// Tool steps in the file.
    pub tool_steps: usize,
    /// Older transcript entries left out to stay under the size cap.
    pub omitted: usize,
    /// True when anything was left out or cut for size.
    pub truncated: bool,
    pub bytes: usize,
    pub brief_only: bool,
}

/// Reads the whole conversation behind `requested` (any id it goes by) from the database.
///
/// # Errors
/// Returns a store error when history cannot be read.
pub(crate) fn collect(
    db: &Database,
    requested: &str,
    hosted: &[noyce_pty::SessionRecord],
) -> Result<Collected, noyce_store::Error> {
    let sessions = db.list_active_sessions(usize::MAX)?;
    crate::remote::sync_conversation_bindings(db, &sessions, hosted)?;
    collect_from(db, requested, hosted, &sessions, MAX_READ_EVENTS)
}

/// [`collect`] with the session list already read and a cap on the events read (the newest
/// are kept). Read-only: callers synchronize host bindings on the writer beforehand.
/// The agent graph reads many chats at once with a smaller cap.
///
/// # Errors
/// Returns a store error when history cannot be read.
pub(crate) fn collect_from(
    db: &Database,
    requested: &str,
    hosted: &[noyce_pty::SessionRecord],
    sessions: &[noyce_core::Session],
    max_events: usize,
) -> Result<Collected, noyce_store::Error> {
    let native = crate::remote::conversation_session_id(requested, sessions, hosted);
    let root = db.conversation_id(requested)?;

    // Newest page first, then older pages through the same cursor the chat view scrolls with.
    let mut pages: Vec<Vec<ChatEvent>> = Vec::new();
    let mut before: Option<String> = None;
    let mut read = 0usize;
    let mut older_unread = false;
    loop {
        let page = crate::remote::conversation_chat_readonly(
            db,
            requested,
            &native,
            Some(PAGE.min(max_events.saturating_sub(read)).max(1)),
            before.as_deref(),
        )?;
        let Some(first) = page.first() else { break };
        let full = page.len() >= PAGE.min(max_events.saturating_sub(read)).max(1);
        before = Some(first.event_id.clone());
        read += page.len();
        pages.push(page);
        if !full {
            break;
        }
        if read >= max_events {
            older_unread = !crate::remote::conversation_chat_readonly(
                db,
                requested,
                &native,
                Some(1),
                before.as_deref(),
            )?
            .is_empty();
            break;
        }
    }
    let mut seen = std::collections::HashSet::new();
    let events: Vec<ChatEvent> = pages
        .into_iter()
        .rev()
        .flatten()
        .filter(|event| seen.insert(event.event_id.clone()))
        .collect();
    let events = noyce_adapters::codex::clean_stored_conversation(
        noyce_adapters::antigravity::clean_stored_conversation(events),
    );

    // Who spoke in each agent session, in the order the conversation used them.
    let mut speakers: HashMap<String, AgentUse> = HashMap::new();
    let mut agents: Vec<AgentUse> = Vec::new();
    for event in &events {
        if speakers.contains_key(&event.session_id) {
            continue;
        }
        let found = sessions
            .iter()
            .find(|session| session.id == event.session_id)
            .map(|session| AgentUse {
                agent: session.agent.as_str().to_owned(),
                model: session.model.clone(),
            })
            .or_else(|| {
                hosted
                    .iter()
                    .find(|record| record.session_id == event.session_id)
                    .map(|record| AgentUse {
                        agent: noyce_core::canonical_agent(&record.agent).to_owned(),
                        model: record.model.clone(),
                    })
            });
        if let Some(found) = found {
            if agents.last() != Some(&found) {
                agents.push(found.clone());
            }
            speakers.insert(event.session_id.clone(), found);
        }
    }
    let launch = db.conversation_launch(&root)?;
    if agents.is_empty() {
        if let Some(launch) = &launch {
            agents.push(AgentUse {
                agent: noyce_core::canonical_agent(&launch.agent).to_owned(),
                model: launch.model.clone(),
            });
        } else if let Some(session) = sessions.iter().find(|session| session.id == native) {
            agents.push(AgentUse {
                agent: session.agent.as_str().to_owned(),
                model: session.model.clone(),
            });
        }
    }

    let current = db.conversation_target(requested)?.map_or_else(
        || native.clone(),
        |(host, native, _)| native.unwrap_or(host),
    );
    let state = sessions
        .iter()
        .find(|session| session.id == current || session.id == native)
        .map(|session| session.state.as_str().to_owned());
    let folder = db
        .get_session_focus_target(&current)?
        .and_then(|target| target.repo_root)
        .or_else(|| {
            db.get_session_focus_target(&native)
                .ok()
                .flatten()
                .and_then(|target| target.repo_root)
        })
        .or_else(|| launch.as_ref().map(|launch| launch.repo.clone()))
        .filter(|folder| !folder.trim().is_empty());
    let title = crate::conversation_title(db, &root)
        .or_else(|| db.conversation_title(&root).ok().flatten())
        .filter(|title| !title.trim().is_empty())
        .unwrap_or_else(|| "Untitled chat".to_owned());

    Ok(Collected {
        requested: requested.to_owned(),
        root,
        title: redact_chat_content(&title),
        folder,
        branch: None,
        worktree: None,
        files: None,
        agents,
        speakers,
        state,
        events,
        older_unread,
    })
}

/// Adds the branch, worktree and changed files. Runs Git, so call it without the database lock.
pub(crate) fn enrich_from_disk(collected: &mut Collected) {
    let worktrees = crate::worktree_api::index();
    if let Some(record) = worktrees
        .get(&collected.root)
        .or_else(|| worktrees.get(&collected.requested))
    {
        collected.branch = Some(record.branch.clone());
        collected.worktree = Some(noyce_platform::workspaces::display_path(Path::new(
            &record.path,
        )));
        if collected.folder.is_none() {
            collected.folder = Some(record.path.clone());
        }
    }
    let Some(folder) = collected.folder.clone() else {
        return;
    };
    let folder = Path::new(&folder);
    if !folder.is_dir() {
        return;
    }
    if collected.branch.is_none() {
        collected.branch = git_branch(folder);
    }
    if let Ok(files) = noyce_platform::handoff_files(folder) {
        collected.files = Some(files);
    }
}

fn git_branch(folder: &Path) -> Option<String> {
    let mut command = std::process::Command::new("git");
    command
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .current_dir(folder);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(0x0800_0000);
    }
    let output = command.output().ok()?;
    if !output.status.success() {
        return None;
    }
    let branch = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (!branch.is_empty() && branch != "HEAD").then_some(branch)
}

pub(crate) fn agent_label(agent: &str) -> String {
    match agent {
        "opencode" => "OpenCode".to_owned(),
        "generic-cli" => "Terminal agent".to_owned(),
        other => noyce_core::notifications::agent_display_name(other),
    }
}

fn agent_use_label(use_: &AgentUse) -> String {
    match use_
        .model
        .as_deref()
        .filter(|model| !model.trim().is_empty())
    {
        Some(model) => format!(
            "{} ({})",
            agent_label(&use_.agent),
            redact_chat_content(model)
        ),
        None => agent_label(&use_.agent),
    }
}

fn stamp(at: DateTime<Utc>) -> String {
    at.format("%Y-%m-%d %H:%M:%S UTC").to_string()
}

/// Keeps the first `max` characters; says how many were cut.
fn cap(text: &str, max: usize) -> (String, usize) {
    let total = text.chars().count();
    if total <= max {
        return (text.to_owned(), 0);
    }
    (text.chars().take(max).collect(), total - max)
}

fn cut_note(cut: usize) -> String {
    format!(
        "[{} more character{} cut from this export]",
        group_digits(cut),
        if cut == 1 { "" } else { "s" }
    )
}

fn group_digits(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// A code fence longer than any backtick run inside `text`.
fn fence_for(text: &str) -> String {
    let mut longest = 0;
    let mut run = 0;
    for ch in text.chars() {
        if ch == '`' {
            run += 1;
            longest = longest.max(run);
        } else {
            run = 0;
        }
    }
    "`".repeat((longest + 1).max(3))
}

fn size_label(bytes: usize) -> String {
    if bytes >= 1024 * 1024 {
        format!("{} MB", bytes / (1024 * 1024))
    } else {
        format!("{} KB", (bytes / 1024).max(1))
    }
}

fn one_line(text: &str, max: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let (kept, cut) = cap(&flat, max);
    if cut > 0 { format!("{kept}…") } else { kept }
}

/// A file name for the export: the title as a slug, plus the date.
pub(crate) fn file_name(title: &str, at: DateTime<Utc>) -> String {
    let mut slug = String::new();
    for ch in title.chars().flat_map(char::to_lowercase) {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch);
        } else if !slug.ends_with('-') && !slug.is_empty() {
            slug.push('-');
        }
        if slug.len() >= 60 {
            break;
        }
    }
    let slug = slug.trim_matches('-');
    let slug = if slug.is_empty() { "noyce-chat" } else { slug };
    format!("{slug}-{}.md", at.format("%Y-%m-%d"))
}

fn is_thought(event: &ChatEvent) -> bool {
    event.role == ChatRole::System && event.status.as_deref() == Some("thinking")
}

/// Where the agent was when the chat was exported, as a sentence.
fn state_sentence(state: &str) -> Option<&'static str> {
    match state {
        "thinking" | "tool" => Some("The agent was still working when this was exported."),
        "awaiting_approval" => Some("The agent is waiting for your approval."),
        "idle" => Some("The agent finished its turn and is waiting for you."),
        "error" => Some("The agent stopped with an error."),
        "ended" => Some("The session has ended."),
        _ => None,
    }
}

/// Questions the agent asked in its last reply, as the brief's open questions.
fn open_questions(reply: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut in_code = false;
    for line in reply.lines() {
        let line = line.trim().trim_start_matches(['-', '*', '>', ' ']).trim();
        if line.starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if in_code || line.is_empty() {
            continue;
        }
        for sentence in line.split_inclusive(['.', '!', '?']) {
            let sentence = sentence.trim();
            if sentence.ends_with('?') && sentence.chars().count() > 3 {
                found.push(one_line(sentence, 300));
                if found.len() == 5 {
                    return found;
                }
            }
        }
    }
    found
}

/// How much of the agent's last reply the brief quotes.
const LAST_REPLY_CHARS: usize = 8000;
/// How many earlier messages the brief lists.
const RECENT_MESSAGES: usize = 10;
/// Wrappers an agent app puts around pasted text: the brief keeps the text, not the tags.
const PASTE_TAG: &str = "pasted_content";

/// A person's message as the brief shows it: agent and Noyce wrappers removed, redacted.
fn brief_text(content: &str) -> String {
    let cleaned = clean_user_message(content);
    let mut text = strip_side_chat_context(&cleaned).to_owned();
    let close = format!("</{PASTE_TAG}>");
    text = text.replace(&close, "\n");
    let open = format!("<{PASTE_TAG}");
    let mut from = 0;
    while let Some(found) = text[from..].find(&open) {
        let at = from + found;
        let after = &text[at + open.len()..];
        if !after.starts_with(['>', ' ', '\t', '\n', '\r']) {
            from = at + open.len();
            continue;
        }
        let end = after
            .find('>')
            .map_or(text.len(), |i| at + open.len() + i + 1);
        text.replace_range(at..end, "\n");
        from = at + 1;
    }
    redact_chat_content(text.trim())
}

/// The handoff brief: built from the same summary Noyce compiles when it switches agents.
fn brief(collected: &Collected) -> String {
    let events = &collected.events;
    let mut out = String::new();
    let _ = writeln!(out, "## Handoff brief\n");
    let _ = writeln!(
        out,
        "_Written by Noyce from this chat. It is a starting point: check it against the transcript._\n"
    );
    let user_texts: Vec<String> = events
        .iter()
        .filter(|event| event.role == ChatRole::User)
        .map(|event| brief_text(&event.content))
        .filter(|text| !text.is_empty())
        .collect();
    match user_texts.first() {
        Some(goal) => {
            let _ = writeln!(out, "**Goal (first request):** {}\n", one_line(goal, 1200));
        }
        None => {
            let _ = writeln!(
                out,
                "**Goal:** No request from you is stored for this chat.\n"
            );
        }
    }
    if user_texts.len() > 1
        && let Some(latest) = user_texts.last()
    {
        let _ = writeln!(out, "**Latest request:** {}\n", one_line(latest, 1200));
    }
    let last_reply_index = events
        .iter()
        .rposition(|event| event.role == ChatRole::Assistant && !event.content.trim().is_empty());
    let last_reply = last_reply_index.map(|index| redact_chat_content(&events[index].content));
    let _ = write!(out, "**Current state:**");
    if let Some(sentence) = collected.state.as_deref().and_then(state_sentence) {
        let _ = write!(out, " {sentence}");
    }
    match &last_reply {
        Some(reply) => {
            let _ = writeln!(out, " Its last reply:\n");
            let (kept, cut) = cap(reply.trim(), LAST_REPLY_CHARS);
            for line in kept.lines() {
                let _ = writeln!(out, "> {line}");
            }
            if cut > 0 {
                let _ = writeln!(out, ">\n> {}", cut_note(cut));
            }
            let _ = writeln!(out);
        }
        None => {
            let _ = writeln!(out, " The agent has not replied yet.\n");
        }
    }
    let questions = last_reply
        .as_deref()
        .map(open_questions)
        .unwrap_or_default();
    let _ = writeln!(out, "**Open questions:**");
    if questions.is_empty() {
        let _ = writeln!(out, "- None asked in the agent's last reply.");
    } else {
        for question in &questions {
            let _ = writeln!(out, "- {question}");
        }
    }
    let _ = writeln!(out);
    match &collected.files {
        Some(files) if !files.is_empty() => {
            let _ = writeln!(
                out,
                "**Files touched (uncommitted changes in the folder now):**"
            );
            for file in files.iter().take(50) {
                let _ = writeln!(out, "- `{}`", redact_chat_content(file));
            }
            if files.len() > 50 {
                let _ = writeln!(out, "- and {} more", files.len() - 50);
            }
            let _ = writeln!(out);
        }
        Some(_) => {
            let _ = writeln!(
                out,
                "**Files touched:** No uncommitted changes in the folder now.\n"
            );
        }
        None => {}
    }

    // The last messages before the agent's last reply, one line each. The reply itself is
    // quoted in full above.
    let recent: Vec<String> = events
        .iter()
        .enumerate()
        .filter(|(index, _)| Some(*index) != last_reply_index)
        .filter_map(|(_, event)| {
            let (who, text) = match event.role {
                ChatRole::User => ("You", brief_text(&event.content)),
                ChatRole::Assistant => ("Agent", redact_chat_content(event.content.trim())),
                _ => return None,
            };
            (!text.is_empty()).then(|| format!("- **{who}:** {}", one_line(&text, 300)))
        })
        .collect();
    if !recent.is_empty() {
        let _ = writeln!(out, "**Recent messages:**");
        for line in recent
            .iter()
            .skip(recent.len().saturating_sub(RECENT_MESSAGES))
        {
            let _ = writeln!(out, "{line}");
        }
        let _ = writeln!(out);
    }
    out
}

fn header(collected: &Collected, now: DateTime<Utc>, counts: (usize, usize)) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "# {}\n", one_line(&collected.title, 200));
    let _ = writeln!(
        out,
        "_Exported from Noyce on {}. Anything that looked like a key, token or password was replaced with `<REDACTED>`._\n",
        stamp(now)
    );
    if let Some(folder) = &collected.folder {
        let _ = writeln!(out, "- **Project folder:** `{folder}`");
    }
    match (&collected.branch, &collected.worktree) {
        (Some(branch), Some(worktree)) => {
            let _ = writeln!(out, "- **Branch:** `{branch}` (worktree at `{worktree}`)");
        }
        (Some(branch), None) => {
            let _ = writeln!(out, "- **Branch:** `{branch}`");
        }
        (None, Some(worktree)) => {
            let _ = writeln!(out, "- **Worktree:** `{worktree}`");
        }
        (None, None) => {}
    }
    if !collected.agents.is_empty() {
        let names: Vec<String> = collected.agents.iter().map(agent_use_label).collect();
        let label = if names.len() > 1 {
            "Agents, in order"
        } else {
            "Agent"
        };
        let _ = writeln!(out, "- **{label}:** {}", names.join(", then "));
    }
    let (messages, tools) = counts;
    let times = collected.events.iter().map(|event| event.created_at);
    let span = match (times.clone().min(), times.max()) {
        (Some(first), Some(last)) => format!(", from {} to {}", stamp(first), stamp(last)),
        _ => String::new(),
    };
    let _ = writeln!(
        out,
        "- **History:** {} message{} and {} tool step{}{span}",
        group_digits(messages),
        if messages == 1 { "" } else { "s" },
        group_digits(tools),
        if tools == 1 { "" } else { "s" },
    );
    let _ = writeln!(out, "- **Chat id:** `{}`\n", collected.root);
    out
}

/// Renders one transcript entry per message, with runs of tool steps grouped into one entry.
fn transcript_entries(collected: &Collected) -> Vec<(String, usize, usize)> {
    let mut entries: Vec<(String, usize, usize)> = Vec::new();
    let mut tools: Vec<&ChatEvent> = Vec::new();
    let mut last_speaker: Option<&AgentUse> = None;
    let flush = |tools: &mut Vec<&ChatEvent>, entries: &mut Vec<(String, usize, usize)>| {
        if tools.is_empty() {
            return;
        }
        let mut out = String::new();
        let first = tools[0].created_at;
        let last = tools[tools.len() - 1].created_at;
        let when = if tools.len() == 1 || first == last {
            stamp(first)
        } else {
            format!("{} to {}", stamp(first), stamp(last))
        };
        let _ = writeln!(
            out,
            "**Tool step{}** · {when}\n",
            if tools.len() == 1 { "" } else { "s" }
        );
        for event in tools.iter() {
            let name = redact_chat_content(event.tool_name.as_deref().unwrap_or("tool"));
            let status = event
                .status
                .as_deref()
                .filter(|status| !status.trim().is_empty())
                .map(|status| format!(" ({})", redact_chat_content(status)))
                .unwrap_or_default();
            let body = redact_chat_content(event.content.trim());
            if body.is_empty() {
                let _ = writeln!(out, "- `{}`{status}", one_line(&name, 80));
            } else if !body.contains('\n') && body.chars().count() <= INLINE_TOOL_CHARS {
                let _ = writeln!(out, "- `{}`{status}: {body}", one_line(&name, 80));
            } else {
                let (kept, cut) = cap(&body, TOOL_CHARS);
                let fence = fence_for(&kept);
                let _ = writeln!(out, "- `{}`{status}:", one_line(&name, 80));
                let _ = writeln!(out, "  {fence}text");
                for line in kept.lines() {
                    let _ = writeln!(out, "  {line}");
                }
                let _ = writeln!(out, "  {fence}");
                if cut > 0 {
                    let _ = writeln!(out, "  {}", cut_note(cut));
                }
            }
        }
        let _ = writeln!(out);
        let count = tools.len();
        tools.clear();
        entries.push((out, 0, count));
    };
    for event in &collected.events {
        if event.role == ChatRole::Tool {
            tools.push(event);
            continue;
        }
        flush(&mut tools, &mut entries);
        let mut out = String::new();
        match event.role {
            ChatRole::User => {
                let cleaned = clean_user_message(&event.content);
                // A side chat's first message: Noyce's brief of the main chat went with it.
                let briefed = split_side_chat_context(&cleaned).is_some();
                let text = redact_chat_content(strip_side_chat_context(&cleaned).trim());
                if text.is_empty() && !briefed {
                    continue;
                }
                let _ = writeln!(out, "### You · {}\n", stamp(event.created_at));
                if briefed {
                    let _ = writeln!(
                        out,
                        "_Noyce sent its brief of the main chat to the agent with this message._\n"
                    );
                }
                let (kept, cut) = cap(&text, MESSAGE_CHARS);
                let _ = writeln!(out, "{kept}\n");
                if cut > 0 {
                    let _ = writeln!(out, "{}\n", cut_note(cut));
                }
                entries.push((out, 1, 0));
            }
            ChatRole::Assistant => {
                let text = redact_chat_content(event.content.trim());
                if text.is_empty() {
                    continue;
                }
                let speaker = collected.speakers.get(&event.session_id);
                if let (Some(before), Some(now)) = (last_speaker, speaker)
                    && before != now
                {
                    let _ = writeln!(
                        out,
                        "---\n\n_The chat moved to {}. It carried on with Noyce's handoff of the conversation so far._\n",
                        agent_use_label(now)
                    );
                }
                if speaker.is_some() {
                    last_speaker = speaker;
                }
                let name = speaker.map_or_else(|| "Agent".to_owned(), agent_use_label);
                let _ = writeln!(out, "### {name} · {}\n", stamp(event.created_at));
                let (kept, cut) = cap(&text, MESSAGE_CHARS);
                let _ = writeln!(out, "{kept}\n");
                if cut > 0 {
                    let _ = writeln!(out, "{}\n", cut_note(cut));
                }
                entries.push((out, 1, 0));
            }
            ChatRole::System => {
                let text = redact_chat_content(event.content.trim());
                if text.is_empty() {
                    continue;
                }
                if is_thought(event) {
                    let (kept, cut) = cap(&one_line(&text, usize::MAX), THOUGHT_CHARS);
                    let more = if cut > 0 { "…" } else { "" };
                    let _ = writeln!(
                        out,
                        "> _Thinking ({}):_ {kept}{more}\n",
                        stamp(event.created_at)
                    );
                } else {
                    let _ = writeln!(
                        out,
                        "_Noyce note · {}:_ {}\n",
                        stamp(event.created_at),
                        one_line(&text, 1000)
                    );
                }
                entries.push((out, 0, 0));
            }
            ChatRole::Tool => {}
        }
    }
    flush(&mut tools, &mut entries);
    entries
}

/// Renders the export. Pure, so tests can drive it directly.
pub(crate) fn render(collected: &Collected, options: Options, now: DateTime<Utc>) -> ChatExport {
    let entries = if options.brief_only {
        Vec::new()
    } else {
        transcript_entries(collected)
    };
    let all_messages = collected
        .events
        .iter()
        .filter(|event| {
            matches!(event.role, ChatRole::User | ChatRole::Assistant)
                && !event.content.trim().is_empty()
        })
        .count();
    let all_tools = collected
        .events
        .iter()
        .filter(|event| event.role == ChatRole::Tool)
        .count();
    let head = header(collected, now, (all_messages, all_tools));
    let brief = brief(collected);
    let title = one_line(&collected.title, 200);
    let file_name = file_name(&collected.title, now);

    if options.brief_only {
        let mut markdown = head;
        markdown.push_str(&brief);
        let _ = writeln!(
            markdown,
            "_The transcript is not included. Export the whole chat from Noyce to add it._"
        );
        return ChatExport {
            bytes: markdown.len(),
            markdown,
            title,
            file_name,
            messages: all_messages,
            tool_steps: all_tools,
            omitted: 0,
            truncated: false,
            brief_only: true,
        };
    }

    // Keep the newest entries that fit; the brief already carries the original goal.
    const NOTE_ROOM: usize = 400;
    let fixed = head.len() + brief.len() + "## Transcript\n\n".len() + NOTE_ROOM;
    let budget = options.max_bytes.saturating_sub(fixed);
    let mut used = 0usize;
    let mut start = entries.len();
    while start > 0 {
        let size = entries[start - 1].0.len();
        if used + size > budget {
            break;
        }
        used += size;
        start -= 1;
    }
    let kept = &entries[start..];
    let omitted = start;
    let messages: usize = kept.iter().map(|entry| entry.1).sum();
    let tool_steps: usize = kept.iter().map(|entry| entry.2).sum();
    let mut markdown = String::with_capacity(fixed + used);
    markdown.push_str(&head);
    markdown.push_str(&brief);
    markdown.push_str("## Transcript\n\n");
    if omitted > 0 || collected.older_unread {
        let left_out: usize = entries[..start].iter().map(|entry| entry.1).sum();
        let _ = writeln!(
            markdown,
            "_This chat is too long to export whole. The earliest {} were left out so the file stays under {}. The brief above still has the original request._\n",
            if collected.older_unread {
                "messages".to_owned()
            } else {
                format!(
                    "{} message{}",
                    group_digits(left_out),
                    if left_out == 1 { "" } else { "s" }
                )
            },
            size_label(options.max_bytes)
        );
    }
    if kept.is_empty() && omitted == 0 {
        let _ = writeln!(markdown, "_No messages are stored for this chat yet._");
    }
    for (text, _, _) in kept {
        markdown.push_str(text);
    }
    ChatExport {
        bytes: markdown.len(),
        markdown,
        title,
        file_name,
        messages,
        tool_steps,
        omitted,
        truncated: omitted > 0 || collected.older_unread,
        brief_only: false,
    }
}

/// Reads, enriches and renders one export. Blocking: call it on the blocking pool.
fn export_blocking(
    db: &Arc<Mutex<Database>>,
    id: &str,
    options: Options,
) -> Result<ChatExport, noyce_store::Error> {
    let hosted = noyce_pty::list_active_sessions();
    let mut collected = {
        let guard = db.blocking_lock();
        collect(&guard, id, &hosted)?
    };
    enrich_from_disk(&mut collected);
    Ok(render(&collected, options, Utc::now()))
}

fn valid_id(id: &str) -> bool {
    !id.trim().is_empty() && id.len() <= 256
}

/// Builds one export off the async threads (also used for a side chat's brief).
pub(crate) async fn export(
    db: &Arc<Mutex<Database>>,
    id: String,
    options: Options,
) -> Result<ChatExport, &'static str> {
    let database = Arc::clone(db);
    match tokio::task::spawn_blocking(move || export_blocking(&database, &id, options)).await {
        Ok(Ok(export)) => Ok(export),
        Ok(Err(error)) => {
            tracing::warn!(%error, "chat export failed");
            Err(READ_FAILED)
        }
        Err(_) => Err(READ_FAILED),
    }
}

/// The `export_chat` command: `{type, session_id, brief?}` answered by `chat_export`.
pub(crate) async fn remote_command(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let Some(id) = request["session_id"].as_str().filter(|id| valid_id(id)) else {
        return json!({"type":"error","message":"Pick a chat to export, then try again."});
    };
    let options = Options {
        brief_only: request["brief"].as_bool().unwrap_or(false),
        ..Options::default()
    };
    match export(db, id.to_owned(), options).await {
        Ok(export) => {
            let mut reply = serde_json::to_value(&export).unwrap_or_else(|_| json!({}));
            reply["type"] = json!("chat_export");
            reply["session_id"] = json!(id);
            reply
        }
        Err(message) => json!({"type":"error","message":message}),
    }
}

/// Query for `GET /api/v1/sessions/{id}/export`.
#[derive(Debug, Deserialize)]
pub(crate) struct ExportQuery {
    /// Header and handoff brief only.
    #[serde(default)]
    brief: Option<bool>,
    /// `markdown` returns the file itself; anything else returns JSON like `export_chat`.
    #[serde(default)]
    format: Option<String>,
}

/// `GET /api/v1/sessions/{id}/export[?brief=true][&format=markdown]`.
pub(crate) async fn rest_handler(
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Query(query): Query<ExportQuery>,
    State(state): State<crate::api::AppState>,
) -> Result<Response, StatusCode> {
    crate::api::validate_auth(&headers, &state.bearer_token)?;
    if !valid_id(&id) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let options = Options {
        brief_only: query.brief.unwrap_or(false),
        ..Options::default()
    };
    let export = match export(&state.db, id.clone(), options).await {
        Ok(export) => export,
        Err(message) => {
            return Ok((
                StatusCode::INTERNAL_SERVER_ERROR,
                axum::Json(json!({"error": message})),
            )
                .into_response());
        }
    };
    if query.format.as_deref() == Some("markdown") {
        let mut response = export.markdown.into_response();
        let headers = response.headers_mut();
        headers.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/markdown; charset=utf-8"),
        );
        if let Ok(value) =
            HeaderValue::from_str(&format!("attachment; filename=\"{}\"", export.file_name))
        {
            headers.insert(header::CONTENT_DISPOSITION, value);
        }
        return Ok(response);
    }
    let mut body = serde_json::to_value(&export).unwrap_or_else(|_| json!({}));
    body["session_id"] = json!(id);
    Ok(axum::Json(body).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone as _;

    fn at(seconds: i64) -> DateTime<Utc> {
        Utc.timestamp_opt(1_780_000_000 + seconds, 0)
            .single()
            .expect("time")
    }

    fn event(id: &str, session: &str, turn: i64, role: ChatRole, content: &str) -> ChatEvent {
        ChatEvent {
            event_id: id.to_owned(),
            session_id: session.to_owned(),
            turn_index: turn,
            role,
            content: content.to_owned(),
            tool_name: (role == ChatRole::Tool).then(|| "Bash".to_owned()),
            status: (role == ChatRole::Tool).then(|| "success".to_owned()),
            created_at: at(turn),
        }
    }

    fn session(id: &str, agent: noyce_core::AgentId, model: &str) -> noyce_core::Session {
        noyce_core::Session {
            id: id.to_owned(),
            agent,
            surface: noyce_core::Surface::Cli,
            project_id: noyce_core::Project::from_origin(None, "C:\\repo", None).id,
            parent_session_id: None,
            model: Some(model.to_owned()),
            title: None,
            state: noyce_core::SessionState::Idle,
            pid: None,
            started_at: at(0),
            last_event_at: at(0),
        }
    }

    fn seeded(first_turns: i64) -> Database {
        let mut db = Database::open_in_memory().expect("database");
        let project = noyce_core::Project::from_origin(None, "C:\\repo", None);
        let checkpoint = noyce_store::SourceCheckpoint {
            file_path: "/fixture.jsonl".to_owned(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: "fp".to_owned(),
            last_ingested_at: Utc::now(),
        };
        db.commit_batch(
            &[project],
            &[
                session(
                    "claude-code:first",
                    noyce_core::AgentId::ClaudeCode,
                    "claude-opus-4-5",
                ),
                session("codex:second", noyce_core::AgentId::Codex, "gpt-5-codex"),
            ],
            &[],
            &[],
            &[],
            &checkpoint,
        )
        .expect("commit");
        db.insert_chat_event(&event(
            "goal",
            "claude-code:first",
            0,
            ChatRole::User,
            "Add leap day support to the calendar. STAGING_API_KEY=sk-live-exportfixture0123456789",
        ))
        .expect("goal");
        for turn in 1..first_turns {
            let role = if turn % 2 == 0 {
                ChatRole::Tool
            } else {
                ChatRole::Assistant
            };
            db.insert_chat_event(&event(
                &format!("first-{turn}"),
                "claude-code:first",
                turn,
                role,
                &format!("step {turn}"),
            ))
            .expect("event");
        }
        db.bind_conversation_host("first-host", "claude-code:first")
            .expect("bind first");
        db.continue_conversation("first-host", "second-host")
            .expect("switch");
        db.bind_conversation_host("second-host", "codex:second")
            .expect("bind second");
        db.insert_chat_event(&event(
            "second-1",
            "codex:second",
            1,
            ChatRole::User,
            "Keep going",
        ))
        .expect("second user");
        db.insert_chat_event(&event(
            "second-2",
            "codex:second",
            2,
            ChatRole::Assistant,
            "Done with leap days. Should February 29 also work in the week view?",
        ))
        .expect("second reply");
        db
    }

    #[test]
    fn exports_every_page_across_every_agent_session_in_order() {
        // More than one store page (5,000 events) in the first session, then a switch.
        let db = seeded(PAGE as i64 + 300);
        let collected = collect(&db, "second-host", &[]).expect("collect");
        assert_eq!(collected.events.len(), PAGE + 300 + 2);
        assert_eq!(collected.events[0].event_id, "goal");
        assert_eq!(
            collected.events.last().map(|event| event.event_id.as_str()),
            Some("second-2")
        );
        // Asking by any id the conversation goes by gives the same history.
        assert_eq!(
            collect(&db, "claude-code:first", &[])
                .expect("by native")
                .events
                .len(),
            collected.events.len()
        );
        let names: Vec<String> = collected.agents.iter().map(agent_use_label).collect();
        assert_eq!(
            names,
            ["Claude Code (claude-opus-4-5)", "Codex (gpt-5-codex)"]
        );

        let export = render(&collected, Options::default(), at(99_999));
        let md = &export.markdown;
        assert!(md.contains(
            "- **Agents, in order:** Claude Code (claude-opus-4-5), then Codex (gpt-5-codex)"
        ));
        assert!(md.contains("## Handoff brief"));
        assert!(md.contains("**Goal (first request):** Add leap day support"));
        assert!(md.contains("**Latest request:** Keep going"));
        assert!(md.contains("- Should February 29 also work in the week view?"));
        assert!(md.contains("_The chat moved to Codex (gpt-5-codex)."));
        assert!(md.contains("### You · "));
        assert!(md.contains("### Codex (gpt-5-codex) · "));
        let transcript = &md[md.find("## Transcript").expect("transcript")..];
        let goal = transcript
            .find("Add leap day support to the calendar")
            .expect("goal");
        let step = transcript.find("step 4999\n").expect("deep step");
        let last = transcript.find("Done with leap days").expect("last");
        assert!(goal < step && step < last, "transcript stays in order");
        assert_eq!(export.omitted, 0);
        assert!(!export.truncated);
        // The goal and 2,650 replies in the first session, 2 messages in the second.
        assert_eq!(export.messages, 1 + 2650 + 2);
        assert_eq!(export.tool_steps, 2649);
        assert!(md.contains("- **History:** 2,653 messages and 2,649 tool steps"));
        assert!(export.file_name.ends_with(".md"));
    }

    #[test]
    fn secrets_are_redacted_everywhere_in_the_export() {
        let collected = Collected {
            requested: "chat".into(),
            root: "chat".into(),
            title: "Deploy".into(),
            folder: Some("C:\\repo".into()),
            branch: Some("main".into()),
            worktree: None,
            files: Some(vec!["src/main.rs".into()]),
            agents: vec![AgentUse {
                agent: "codex".into(),
                model: None,
            }],
            speakers: HashMap::new(),
            state: Some("idle".into()),
            events: vec![
                event(
                    "u",
                    "s",
                    0,
                    ChatRole::User,
                    "Use OPENAI_API_KEY=sk-proj-abcdefghijklmnopqrstuvwxyz0123456789",
                ),
                event(
                    "t",
                    "s",
                    1,
                    ChatRole::Tool,
                    "curl -H Authorization: Bearer ghp_abcdefghijklmnopqrstuvwxyz0123456789",
                ),
                event(
                    "a",
                    "s",
                    2,
                    ChatRole::Assistant,
                    "Set token=ghp_abcdefghijklmnopqrstuvwxyz0123456789 in CI; https://example.test/?key=private-value",
                ),
            ],
            older_unread: false,
        };
        for brief_only in [false, true] {
            let export = render(
                &collected,
                Options {
                    brief_only,
                    ..Options::default()
                },
                at(10),
            );
            assert!(
                !export.markdown.contains("sk-proj-abcdefghij"),
                "{brief_only}"
            );
            assert!(!export.markdown.contains("ghp_abcdefghij"), "{brief_only}");
            assert!(!export.markdown.contains("private-value"), "{brief_only}");
            assert!(export.markdown.contains("<REDACTED>"), "{brief_only}");
        }
        let brief = render(
            &collected,
            Options {
                brief_only: true,
                ..Options::default()
            },
            at(10),
        );
        assert!(brief.brief_only);
        assert!(!brief.markdown.contains("## Transcript"));
        assert!(brief.markdown.contains("- `src/main.rs`"));
        assert!(brief.markdown.contains("- **Branch:** `main`"));
    }

    /// Issue: the brief's recent activity was mostly bare ">" lines, a raw
    /// `</pasted_content>` tag leaked through, and the last reply was cut at 1,500 characters.
    #[test]
    fn the_brief_lists_real_messages_without_wrapper_tags() {
        let reply = "Line of the final reply. ".repeat(300) + "THE END";
        let collected = Collected {
            requested: "chat".into(),
            root: "chat".into(),
            title: "Build".into(),
            folder: None,
            branch: None,
            worktree: None,
            files: None,
            agents: Vec::new(),
            speakers: HashMap::new(),
            state: Some("idle".into()),
            events: vec![
                event("u1", "s", 0, ChatRole::User, "Fix the build"),
                event(
                    "a1",
                    "s",
                    1,
                    ChatRole::Assistant,
                    "> quoted\n>\n> more\nI looked at it.",
                ),
                event("t1", "s", 2, ChatRole::Tool, "cargo build"),
                event(
                    "u2",
                    "s",
                    3,
                    ChatRole::User,
                    "<pasted_content id=\"p1\" lines=\"2\">\nerror[E0382]: borrow of moved value\n</pasted_content>\nwhy this?",
                ),
                event("a2", "s", 4, ChatRole::Assistant, &reply),
            ],
            older_unread: false,
        };
        let md = render(
            &collected,
            Options {
                brief_only: true,
                ..Options::default()
            },
            at(10),
        )
        .markdown;
        assert!(!md.contains("pasted_content"), "{md}");
        assert!(md.contains("**Recent messages:**"));
        assert!(md.contains("- **You:** Fix the build"));
        assert!(md.contains("- **Agent:** > quoted > > more I looked at it."));
        assert!(md.contains("- **You:** error[E0382]: borrow of moved value why this?"));
        assert!(md.contains("**Latest request:** error[E0382]: borrow of moved value why this?"));
        assert!(!md.lines().any(|line| line.trim() == "- >"), "{md}");
        assert!(md.contains("> Line of the final reply. Line") && md.contains("THE END"));
        assert!(
            !md.contains("- **Agent:** Line of the final reply."),
            "reply listed once"
        );
    }

    #[test]
    fn a_side_chats_brief_block_stays_out_of_its_own_export() {
        let seeded = "<noyce_side_chat main=\"Fix the cart\">\nRules for this side chat:\n<main-chat-brief>\nMAIN BRIEF TEXT\n</main-chat-brief>\n</noyce_side_chat>\n\nWhy does the test fail?";
        let collected = Collected {
            requested: "side".into(),
            root: "side".into(),
            title: "Side chat: Fix the cart".into(),
            folder: None,
            branch: None,
            worktree: None,
            files: None,
            agents: vec![AgentUse {
                agent: "antigravity".into(),
                model: None,
            }],
            speakers: HashMap::new(),
            state: Some("idle".into()),
            events: vec![
                event("u", "s", 0, ChatRole::User, seeded),
                event(
                    "a",
                    "s",
                    1,
                    ChatRole::Assistant,
                    "Because the total rounds.",
                ),
            ],
            older_unread: false,
        };
        let md = render(&collected, Options::default(), at(10)).markdown;
        assert!(!md.contains("MAIN BRIEF TEXT"), "{md}");
        assert!(!md.contains("noyce_side_chat"), "{md}");
        assert!(
            md.contains("**Goal (first request):** Why does the test fail?"),
            "{md}"
        );
        assert!(
            md.contains("_Noyce sent its brief of the main chat to the agent with this message._")
        );
    }

    #[test]
    fn long_tool_output_is_capped_with_a_note_and_the_file_stays_under_the_cap() {
        let huge = format!("```\n{}\nmore", "x".repeat(TOOL_CHARS + 5_000));
        let mut events = vec![event("u", "s", 0, ChatRole::User, "Run the build")];
        events.push(event("t", "s", 1, ChatRole::Tool, &huge));
        for turn in 2..400 {
            events.push(event(
                &format!("a{turn}"),
                "s",
                turn,
                ChatRole::Assistant,
                &"reply ".repeat(200),
            ));
        }
        let collected = Collected {
            requested: "chat".into(),
            root: "chat".into(),
            title: "Build: fix it!".into(),
            folder: None,
            branch: None,
            worktree: None,
            files: None,
            agents: Vec::new(),
            speakers: HashMap::new(),
            state: None,
            events,
            older_unread: false,
        };
        let whole = render(&collected, Options::default(), at(0));
        assert!(
            whole
                .markdown
                .contains("[5,009 more characters cut from this export]")
        );
        assert!(!whole.markdown.contains(&"x".repeat(TOOL_CHARS + 1)));
        // The fence is longer than the backticks inside the output.
        assert!(whole.markdown.contains("````text"));
        assert_eq!(
            whole.file_name,
            format!("build-fix-it-{}.md", at(0).format("%Y-%m-%d"))
        );

        let small = render(
            &collected,
            Options {
                brief_only: false,
                max_bytes: 64 * 1024,
            },
            at(0),
        );
        assert!(small.bytes <= 64 * 1024, "{}", small.bytes);
        assert!(small.truncated);
        assert!(small.omitted > 0);
        assert!(small.markdown.contains("too long to export whole"));
        // The newest reply is kept; the brief still names the original request.
        assert!(
            small
                .markdown
                .contains("**Goal (first request):** Run the build")
        );
        assert!(
            small
                .markdown
                .ends_with(&format!("{}\n\n", "reply ".repeat(200).trim()))
        );
    }

    #[test]
    fn file_names_and_questions() {
        assert_eq!(
            file_name("  ", at(0)),
            format!("noyce-chat-{}.md", at(0).format("%Y-%m-%d"))
        );
        assert_eq!(
            open_questions(
                "Done.\n- Should I also update the docs? Or leave them.\n```\nwhy?\n```"
            ),
            ["Should I also update the docs?"]
        );
        assert_eq!(group_digits(1_234_567), "1,234,567");
        assert_eq!(fence_for("a ``` b"), "````");
    }

    #[tokio::test]
    async fn remote_command_answers_with_the_export_or_a_clear_error() {
        let db = Arc::new(Mutex::new(seeded(5)));
        let reply = remote_command(
            &db,
            &json!({"type":"export_chat","session_id":"second-host"}),
        )
        .await;
        assert_eq!(reply["type"], "chat_export", "{reply}");
        assert_eq!(reply["session_id"], "second-host");
        assert_eq!(reply["messages"], 1 + 2 + 2);
        assert!(
            reply["markdown"]
                .as_str()
                .expect("md")
                .contains("## Transcript")
        );
        let brief = remote_command(
            &db,
            &json!({"type":"export_chat","session_id":"second-host","brief":true}),
        )
        .await;
        assert_eq!(brief["brief_only"], true);
        assert!(
            !brief["markdown"]
                .as_str()
                .expect("md")
                .contains("## Transcript")
        );
        let missing = remote_command(&db, &json!({"type":"export_chat"})).await;
        assert_eq!(missing["type"], "error");
    }

    #[tokio::test]
    async fn rest_endpoint_serves_json_or_the_markdown_file() {
        use tower::ServiceExt as _;
        let app = crate::api::build_router(crate::api::AppState {
            db: Arc::new(Mutex::new(seeded(5))),
            bearer_token: "export-token".to_owned(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });
        let get = |uri: &str| {
            axum::http::Request::builder()
                .uri(uri)
                .header("Host", "127.0.0.1")
                .header("Authorization", "Bearer export-token")
                .body(axum::body::Body::empty())
                .expect("request")
        };
        let response = app
            .clone()
            .oneshot(get("/api/v1/sessions/second-host/export?format=markdown"))
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::OK);
        assert!(
            response.headers()[header::CONTENT_TYPE]
                .to_str()
                .expect("type")
                .starts_with("text/markdown")
        );
        assert!(
            response.headers()[header::CONTENT_DISPOSITION]
                .to_str()
                .expect("disposition")
                .contains(".md")
        );
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body");
        let markdown = String::from_utf8(body.to_vec()).expect("utf-8");
        assert!(markdown.contains("## Transcript"));
        let response = app
            .oneshot(get("/api/v1/sessions/second-host/export?brief=true"))
            .await
            .expect("response");
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body");
        let json: Value = serde_json::from_slice(&body).expect("json");
        assert_eq!(json["brief_only"], true);
        assert_eq!(json["session_id"], "second-host");
    }
}

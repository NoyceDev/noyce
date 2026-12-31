//! Commit messages and pull request text written by an agent.
//!
//! The chat's own agent runs once in its one-shot mode (`claude -p`, `codex exec`, `agy -p`,
//! `opencode run`) with no tools it needs, from one empty folder Noyce owns, so nothing shows up
//! as a chat: Claude Code and Codex save no session, and the runs Antigravity and OpenCode save
//! are dropped by ingest (see `noyce_ingest::agent_writer_folder`) and, for Antigravity, deleted
//! afterwards. The agent sees only a redacted, size-capped diff.
//!
//! When the chat's agent cannot do it (no one-shot mode, not installed, out of quota, too slow),
//! the next installed agent in the user's fallback order writes it and the result says so. The
//! template is used only when no agent at all can write it.

use crate::pr_loop::{DiffFileStat, DraftProposal};
use noyce_store::Database;
use serde::Serialize;
use std::path::Path;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

/// How long one agent gets to answer.
pub(crate) const AGENT_TIMEOUT: Duration = Duration::from_secs(45);
/// How long all agents together get before the template is used (the UI waits 70 seconds).
const TOTAL_BUDGET: Duration = Duration::from_secs(62);
/// The diff an agent sees is cut at this many bytes.
const MAX_PROMPT_DIFF: usize = 24 * 1024;
/// Agents that take the prompt as an argument get a smaller diff, to stay under the
/// operating system's command line limit (32,767 characters on Windows).
pub(crate) const MAX_ARGUMENT_DIFF: usize = 14 * 1024;
const MAX_ANSWER: usize = 6 * 1024;

/// An agent that can write text in one non-interactive run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Writer {
    Claude,
    Codex,
    Antigravity,
    OpenCode,
}

/// Agents tried after the user's own fallback order, in this order.
const DEFAULT_ORDER: [Writer; 4] = [
    Writer::Claude,
    Writer::Codex,
    Writer::Antigravity,
    Writer::OpenCode,
];

impl Writer {
    /// The writer for an agent or provider id, when that agent has a one-shot mode.
    pub(crate) fn for_agent(agent: &str) -> Option<Self> {
        match agent {
            "claude" | "claude-code" | "anthropic" => Some(Self::Claude),
            "codex" | "openai" => Some(Self::Codex),
            "antigravity" | "agy" => Some(Self::Antigravity),
            "opencode" | "generic-cli:opencode" => Some(Self::OpenCode),
            _ => None,
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
            Self::Antigravity => "Antigravity",
            Self::OpenCode => "OpenCode",
        }
    }

    fn provider(self) -> &'static str {
        match self {
            Self::Claude => "claude-code",
            Self::Codex => "codex",
            Self::Antigravity => "antigravity",
            Self::OpenCode => "opencode",
        }
    }

    fn program(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Antigravity => "agy",
            Self::OpenCode => "opencode",
        }
    }

    /// Whether the prompt goes on stdin; otherwise it is the last argument.
    pub(crate) fn prompt_on_stdin(self) -> bool {
        matches!(self, Self::Claude | Self::Codex)
    }

    /// Arguments for one silent run. Claude Code and Codex read the prompt on stdin (Codex
    /// writes its answer to `answer_file`); Antigravity and OpenCode take it as the last
    /// argument, after every flag, and print the answer.
    pub(crate) fn args(self, answer_file: &Path, prompt: &str) -> Vec<String> {
        let list: &[&str] = match self {
            Self::Claude => &[
                "-p",
                "--output-format",
                "text",
                "--no-session-persistence",
                "--settings",
                r#"{"disableAllHooks":true}"#,
                "--strict-mcp-config",
                "--mcp-config",
                r#"{"mcpServers":{}}"#,
                "--tools",
                "",
            ],
            Self::Codex => &[
                "exec",
                "--ephemeral",
                "--skip-git-repo-check",
                "--sandbox",
                "read-only",
                "--color",
                "never",
                "-o",
            ],
            // Go-style flags stop at the first plain argument, so the prompt comes last.
            Self::Antigravity => &[
                "--output-format",
                "text",
                "--disable-slash-commands",
                "--sandbox",
                "--print-timeout",
                "40s",
                "-p",
            ],
            Self::OpenCode => &["run"],
        };
        let mut args: Vec<String> = list.iter().map(|arg| (*arg).to_owned()).collect();
        match self {
            Self::Claude => {}
            Self::Codex => {
                args.push(answer_file.to_string_lossy().into_owned());
                args.push("-".to_owned());
            }
            Self::Antigravity | Self::OpenCode => args.push(prompt.to_owned()),
        }
        args
    }
}

/// A chat an agent answers from: a throwaway copy, so the chat itself never sees the question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ChatCopy {
    /// The agent's own id of the chat.
    pub(crate) native: String,
    /// Where the chat runs.
    pub(crate) folder: std::path::PathBuf,
}

impl Writer {
    /// [`Writer::args`] for a run that starts as a copy of `chat`. `None` for agents that can
    /// only continue the chat itself.
    pub(crate) fn copy_args(self, answer_file: &Path, chat: &ChatCopy) -> Option<Vec<String>> {
        let mut args = self.args(answer_file, "");
        match self {
            Self::Claude => {
                args.extend(["--resume", &chat.native, "--fork-session"].map(str::to_owned));
            }
            // The prompt stays last, on stdin.
            Self::Codex => {
                let at = args.len() - 1;
                args.splice(at..at, ["fork".to_owned(), chat.native.clone()]);
            }
            Self::Antigravity | Self::OpenCode => return None,
        }
        Some(args)
    }
}

/// Runs `command` with `prompt` on stdin and returns its answer, or why there is none.
pub(crate) async fn run_agent(
    mut command: std::process::Command,
    prompt: &str,
    answer_file: Option<&Path>,
    timeout: Duration,
) -> Result<String, String> {
    use tokio::io::AsyncWriteExt as _;
    command
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut command = tokio::process::Command::from(command);
    command.kill_on_drop(true);
    let mut child = command.spawn().map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            "it is not installed or not on PATH".to_owned()
        } else {
            format!("it could not start ({error})")
        }
    })?;
    if let Some(mut stdin) = child.stdin.take() {
        let bytes = prompt.as_bytes().to_vec();
        tokio::spawn(async move {
            let _ = stdin.write_all(&bytes).await;
            let _ = stdin.shutdown().await;
        });
    }
    let output = match tokio::time::timeout(timeout, child.wait_with_output()).await {
        Ok(Ok(output)) => output,
        Ok(Err(error)) => return Err(format!("it stopped unexpectedly ({error})")),
        Err(_) => {
            return Err(format!(
                "it did not answer within {} seconds",
                timeout.as_secs()
            ));
        }
    };
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        // Some agents print their error on stdout (Claude's `API Error: 401 ...`).
        let reason = stderr
            .lines()
            .rev()
            .chain(stdout.lines().rev())
            .find(|line| !line.trim().is_empty())
            .map(|line| noyce_core::redact::redact_summary("", line))
            .unwrap_or_else(|| "it exited with an error".to_owned());
        return Err(format!("it failed: {reason}"));
    }
    let from_file = answer_file
        .and_then(|path| std::fs::read_to_string(path).ok())
        .filter(|text| !text.trim().is_empty());
    let text = from_file.unwrap_or_else(|| String::from_utf8_lossy(&output.stdout).into_owned());
    let cleaned = clean_answer(&text);
    if cleaned.is_empty() {
        return Err("it answered with nothing".to_owned());
    }
    Ok(cleaned)
}

/// Strips code fences, a leading label and wrapping quotes from an agent's answer.
pub(crate) fn clean_answer(text: &str) -> String {
    let mut lines: Vec<&str> = text
        .lines()
        .filter(|line| !line.trim_start().starts_with("```"))
        .collect();
    while lines.first().is_some_and(|line| line.trim().is_empty()) {
        lines.remove(0);
    }
    if let Some(first) = lines.first_mut() {
        for label in ["Commit message:", "commit message:", "Message:"] {
            if let Some(rest) = first.trim_start().strip_prefix(label) {
                *first = rest;
            }
        }
    }
    let mut out = lines.join("\n").trim().to_owned();
    if out.len() > 2 && out.starts_with('"') && out.ends_with('"') {
        out = out[1..out.len() - 1].trim().to_owned();
    }
    if out.len() > MAX_ANSWER {
        let mut end = MAX_ANSWER;
        while !out.is_char_boundary(end) {
            end -= 1;
        }
        out.truncate(end);
    }
    out
}

/// Redacts secrets from a diff and cuts it to a size an agent can read quickly.
pub(crate) fn prepare_diff(diff: &str) -> String {
    cap_diff(
        &noyce_core::redact::redact_chat_content(diff),
        MAX_PROMPT_DIFF,
    )
}

/// Cuts an already redacted diff at `max` bytes and says so.
fn cap_diff(text: &str, max: usize) -> String {
    let mut text = text.to_owned();
    if text.len() > max {
        let mut end = max;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        text.push_str("\n[The diff is cut here; the file list above is complete.]\n");
    }
    text
}

/// The diff size an agent can take.
fn diff_limit(writer: Writer) -> usize {
    if writer.prompt_on_stdin() {
        MAX_PROMPT_DIFF
    } else {
        MAX_ARGUMENT_DIFF
    }
}

/// The first line of every prompt, so ingest knows these runs are not chats.
const MARKER: &str = noyce_ingest::AGENT_WRITER_MARKER;

const RULES: &str = "Rules: a subject line in the imperative mood, at most 72 characters, no trailing period. Then, only if it helps, a blank line and a short body of plain sentences or \"-\" bullets, wrapped at 72 characters, saying what changed and why. Match the style of the recent commits when they share one. Do not mention AI, assistants or tools. Do not use Markdown headings or code fences. Do not run commands or read files: everything you need is below.";

/// The prompt for a commit message.
pub(crate) fn commit_prompt(branch: &str, recent: &[String], files: &str, diff: &str) -> String {
    let recent = if recent.is_empty() {
        "(none)".to_owned()
    } else {
        recent
            .iter()
            .take(8)
            .map(|subject| format!("- {subject}"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    format!(
        "{MARKER}\nWrite a git commit message for the changes below.\n{RULES}\nReply with the commit message only.\n\nBranch: {branch}\nRecent commits:\n{recent}\n\nFiles changed:\n{files}\n\nDiff (secrets are replaced with <REDACTED>):\n{diff}"
    )
}

/// The prompt for a commit message plus pull request title and description.
pub(crate) fn pr_prompt(
    branch: &str,
    base: &str,
    recent: &[String],
    files: &str,
    diff: &str,
) -> String {
    let recent = recent
        .iter()
        .take(10)
        .map(|subject| format!("- {subject}"))
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "{MARKER}\nWrite a commit message, a pull request title and a pull request description for merging branch {branch} into {base}.\nCommit message {RULES}\nThe title is one line of at most 72 characters. The description is short Markdown: a summary of what changed and why, then how it was verified if the diff shows tests.\nReply in exactly this format and nothing else:\nCOMMIT:\n<commit message>\nTITLE:\n<title>\nDESCRIPTION:\n<description>\n\nCommits on the branch:\n{recent}\n\nFiles changed:\n{files}\n\nDiff (secrets are replaced with <REDACTED>):\n{diff}"
    )
}

/// Splits a `COMMIT:` / `TITLE:` / `DESCRIPTION:` answer.
pub(crate) fn parse_pr_answer(text: &str) -> Option<DraftProposal> {
    let commit_at = text.find("COMMIT:")?;
    let title_at = text.find("TITLE:")?;
    let body_at = text.find("DESCRIPTION:")?;
    if !(commit_at < title_at && title_at < body_at) {
        return None;
    }
    let commit = text[commit_at + 7..title_at].trim();
    let title = text[title_at + 6..body_at].trim();
    let body = text[body_at + 12..].trim();
    if commit.is_empty() || title.is_empty() {
        return None;
    }
    Some(DraftProposal {
        commit_message: clean_answer(commit),
        pr_title: title.lines().next().unwrap_or(title).trim().to_owned(),
        pr_body: body.to_owned(),
    })
}

/// Who wrote a draft.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub(crate) struct Authorship {
    /// `agent` or `template`.
    pub(crate) source: &'static str,
    /// The agent's name when it wrote the text.
    pub(crate) agent: Option<&'static str>,
    /// Why another agent wrote it, or why the template was used, in plain words.
    pub(crate) note: Option<String>,
}

impl Authorship {
    fn agent(writer: Writer, note: Option<String>) -> Self {
        Self {
            source: "agent",
            agent: Some(writer.label()),
            note,
        }
    }

    fn template(note: String) -> Self {
        Self {
            source: "template",
            agent: None,
            note: Some(note),
        }
    }
}

/// The chat's agent: its name for the UI and its writer, or why there is none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ChatAgent {
    pub(crate) writer: Option<Writer>,
    /// Why the chat's agent is not asked, when it is not.
    pub(crate) skip: Option<String>,
}

/// A plain name for any agent id: built-in agents, saved CLI profiles, plugin agents.
pub(crate) fn agent_name(db: &Database, agent: &str) -> String {
    if let Some(writer) = Writer::for_agent(agent) {
        return writer.label().to_owned();
    }
    if let Some(rest) = agent.strip_prefix("plugin:") {
        return rest.rsplit(':').next().unwrap_or(rest).to_owned();
    }
    if agent == "generic-cli" || agent.is_empty() {
        return "This chat's custom CLI agent".to_owned();
    }
    let choice = crate::bots::AgentChoice {
        agent: agent.to_owned(),
        model: String::new(),
        effort: String::new(),
    };
    let name = crate::bots::agent_label(db, &choice);
    name.strip_prefix("generic-cli:")
        .unwrap_or(&name)
        .to_owned()
}

/// The chat's agent and whether it can write in one run.
async fn chat_agent(db: &Mutex<Database>, session_id: Option<&str>) -> ChatAgent {
    let Some(id) = session_id.filter(|id| !id.is_empty()) else {
        return ChatAgent {
            writer: None,
            skip: Some("this panel is not tied to a chat".into()),
        };
    };
    let db = db.lock().await;
    let Some(launch) = db.conversation_launch(id).ok().flatten() else {
        return ChatAgent {
            writer: None,
            skip: Some("Noyce does not know which agent this chat uses".into()),
        };
    };
    match Writer::for_agent(&launch.agent) {
        Some(writer) => ChatAgent {
            writer: Some(writer),
            skip: None,
        },
        None => ChatAgent {
            writer: None,
            skip: Some(format!(
                "{} has no one-shot mode",
                agent_name(&db, &launch.agent)
            )),
        },
    }
}

/// Agents to try: the chat's own, then the user's fallback order, then the rest.
pub(crate) fn candidates(primary: Option<Writer>, order: &[String]) -> Vec<Writer> {
    let mut list: Vec<Writer> = primary.into_iter().collect();
    let rest = order
        .iter()
        .filter_map(|agent| Writer::for_agent(agent))
        .chain(DEFAULT_ORDER);
    for writer in rest {
        if !list.contains(&writer) {
            list.push(writer);
        }
    }
    list
}

#[cfg(test)]
thread_local! {
    /// Lets a test treat every writer's CLI as installed, so its result does not depend on
    /// which agent CLIs the machine running the tests happens to have.
    // The initializer is already `const`; clippy 1.99 still flags it (false positive).
    #[allow(clippy::missing_const_for_thread_local)]
    pub(crate) static ASSUME_INSTALLED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn program_installed(writer: Writer) -> bool {
    #[cfg(test)]
    if ASSUME_INSTALLED.with(std::cell::Cell::get) {
        return true;
    }
    noyce_platform::executables::executable_available(writer.program())
}

/// Why an agent is skipped before it runs: not installed, or its usage limit is used up.
pub(crate) async fn unavailable(db: &Mutex<Database>, writer: Writer) -> Option<String> {
    if !program_installed(writer) {
        return Some(format!("{} is not installed", writer.label()));
    }
    let snapshots = db.lock().await.get_latest_quota_snapshots().ok()?;
    let now = chrono::Utc::now();
    snapshots
        .iter()
        .filter(|q| crate::automation::provider(&q.provider) == writer.provider())
        .filter(|q| q.used_pct >= 100.0 && q.resets_at.is_none_or(|reset| reset > now))
        .map(|q| match q.resets_at {
            Some(reset) => format!(
                "{}'s usage limit is used up until {}",
                writer.label(),
                reset.format("%H:%M UTC")
            ),
            None => format!("{}'s usage limit is used up", writer.label()),
        })
        .next()
}

/// Joins reasons into one clause: "a", "a and b", "a, b and c".
fn joined(reasons: &[String]) -> String {
    match reasons {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// Upper-cases the first letter of a reason that starts a sentence.
fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// One attempt's outcome for [`ask_with`].
pub(crate) type Attempt = Result<String, String>;

/// Tries `order` until one agent answers in a form `accept` takes, within `budget`.
///
/// Returns the writer, its answer, and a note when it is not the chat's own agent; or the
/// template note. `skip` says why an agent cannot be asked; `run` asks it with a time limit.
pub(crate) async fn ask_with<Skip, SkipFut, Run, RunFut>(
    chat: &ChatAgent,
    order: &[Writer],
    budget: Duration,
    skip: Skip,
    run: Run,
    accept: &(dyn Fn(&str) -> bool + Sync),
) -> Result<(Writer, String, Option<String>), String>
where
    Skip: Fn(Writer) -> SkipFut,
    SkipFut: std::future::Future<Output = Option<String>>,
    Run: Fn(Writer, Duration) -> RunFut,
    RunFut: std::future::Future<Output = Attempt>,
{
    let started = Instant::now();
    let mut reasons: Vec<String> = chat.skip.iter().cloned().collect();
    for &writer in order {
        let left = budget.saturating_sub(started.elapsed());
        if left < Duration::from_secs(5) {
            reasons.push("there was no time left to ask another agent".into());
            break;
        }
        if let Some(reason) = skip(writer).await {
            // Only the chat's own agent is worth naming when it is merely not installed.
            if Some(writer) == chat.writer || !reason.ends_with("is not installed") {
                reasons.push(reason);
            }
            continue;
        }
        match run(writer, left.min(AGENT_TIMEOUT)).await {
            Ok(text) if accept(&text) => {
                let note = (Some(writer) != chat.writer).then(|| {
                    format!(
                        "Written by {} because {}.",
                        writer.label(),
                        joined(&reasons)
                    )
                });
                return Ok((writer, text, note));
            }
            Ok(_) => reasons.push(format!(
                "{} answered in a shape Noyce could not read",
                writer.label()
            )),
            Err(reason) => reasons.push(format!(
                "{} could not write it because {reason}",
                writer.label()
            )),
        }
    }
    let why = if reasons.is_empty() {
        "no agent that can write in one run is installed".to_owned()
    } else {
        joined(&reasons)
    };
    Err(format!(
        "Template: {}, and no other installed agent could write it. Edit the template, or try again.",
        sentence(&why)
    ))
}

/// Antigravity runs are serialized so the cleanup after one never touches another's run.
fn antigravity_lock() -> &'static Mutex<()> {
    static LOCK: std::sync::OnceLock<Mutex<()>> = std::sync::OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

/// Conversation ids and titles from `agy conversations list` output.
pub(crate) fn parse_agy_conversations(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let id = parts.next()?;
            let looks_like_id =
                id.len() == 36 && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-');
            if !looks_like_id {
                return None;
            }
            // ID, size, unit, date, time, status, then the title.
            let title = parts.skip(5).collect::<Vec<_>>().join(" ");
            Some((id.to_owned(), title))
        })
        .collect()
}

/// The conversations a writer run left behind: new since `before`, titled with the prompt.
pub(crate) fn agy_leftovers(
    before: &[(String, String)],
    after: &[(String, String)],
    prompt: &str,
) -> Vec<String> {
    let head: String = prompt.chars().take(24).collect();
    after
        .iter()
        .filter(|(id, _)| !before.iter().any(|(old, _)| old == id))
        .filter(|(_, title)| title.starts_with(&head))
        .map(|(id, _)| id.clone())
        .collect()
}

/// Where the Antigravity CLI keeps each conversation's transcript folder.
fn agy_brain_root() -> std::path::PathBuf {
    noyce_core::env::user_dir("GEMINI_HOME")
        .unwrap_or_else(|| noyce_platform::user_home_dir().join(".gemini"))
        .join("antigravity-cli")
        .join("brain")
}

async fn agy_list() -> Vec<(String, String)> {
    let mut command = noyce_platform::executables::background_agent_command("agy");
    command.args(["conversations", "list", "--limit", "0", "--sort", "age"]);
    let mut command = tokio::process::Command::from(command);
    command
        .kill_on_drop(true)
        .stdin(std::process::Stdio::null());
    match tokio::time::timeout(Duration::from_secs(15), command.output()).await {
        Ok(Ok(output)) if output.status.success() => {
            parse_agy_conversations(&String::from_utf8_lossy(&output.stdout))
        }
        _ => Vec::new(),
    }
}

/// `prompt` with its leading writer marker replaced by `run_line`, the marker plus this run's id.
fn stamp_run(prompt: &str, run_line: &str) -> String {
    match prompt.strip_prefix(MARKER) {
        Some(rest) => format!("{run_line}{rest}"),
        None => format!("{run_line}\n{prompt}"),
    }
}

/// The fixed, empty folder agents run in when Noyce asks them something of its own: no project files
/// or instructions, and ingest skips it. A temp folder for each question stayed behind on Windows
/// when a helper the agent had started there ended after it.
pub(crate) fn quiet_folder() -> std::io::Result<std::path::PathBuf> {
    let folder = noyce_ingest::agent_writer_folder();
    std::fs::create_dir_all(&folder)?;
    Ok(folder)
}

/// Runs one writer in Noyce's writer folder, or as a copy of `chat` in that chat's folder.
pub(crate) async fn run_writer(
    writer: Writer,
    prompt: &str,
    limit: Duration,
    chat: Option<&ChatCopy>,
) -> Attempt {
    // The prompt's first line names this run, recorded where ingest looks, so ingest drops the
    // run's log even when it names no folder, and never drops a chat that only quotes the marker.
    let run_line = noyce_ingest::register_writer_run()
        .map_err(|error| format!("Noyce could not prepare its scratch folder ({error})"))?;
    let prompt = &stamp_run(prompt, &run_line);
    // One fixed, empty folder in Noyce's data folder, so the agent reads no project files or
    // instructions, repeated runs leave nothing new behind, and ingest knows to skip it.
    let answer = quiet_folder()
        .and_then(|folder| {
            tempfile::Builder::new()
                .prefix("answer-")
                .suffix(".txt")
                .tempfile_in(folder)
        })
        .map_err(|error| format!("Noyce could not prepare its scratch folder ({error})"))?;
    let folder = noyce_ingest::agent_writer_folder();
    let answer_file = answer.path().to_path_buf();
    let args = match chat {
        Some(chat) => writer
            .copy_args(&answer_file, chat)
            .ok_or_else(|| "it cannot answer from a copy of a chat".to_owned())?,
        None => writer.args(&answer_file, prompt),
    };
    let work_in = chat.map_or(folder.as_path(), |chat| chat.folder.as_path());
    let build = || {
        let mut command = noyce_platform::executables::background_agent_command(writer.program());
        command.args(&args).current_dir(work_in);
        command
    };
    let mut command = build();
    let file = (writer == Writer::Codex).then_some(answer_file.as_path());
    let stdin = if writer.prompt_on_stdin() { prompt } else { "" };
    if writer != Writer::Antigravity {
        // Claude gets the long-lived token when it is on. Refused, the token is marked failing
        // and this run is asked once more with the normal sign-in.
        let token = noyce_pty::claude_token::for_headless(writer.program());
        if let Some(token) = &token {
            command.env(noyce_pty::claude_token::ENV, token);
        }
        let result = run_agent(command, stdin, file, limit).await;
        if token.is_some()
            && let Err(reason) = &result
            && noyce_pty::claude_token::is_auth_failure(reason)
        {
            // The writer always runs on this computer, with this computer's token.
            crate::claude_token::report_failure(crate::claude_token::Scope::Host);
            return run_agent(build(), stdin, file, limit).await;
        }
        return result;
    }
    // Antigravity saves even print-mode runs. Ingest already skips them; delete them too.
    let _serial = antigravity_lock().lock().await;
    let before = agy_list().await;
    let result = run_agent(command, stdin, file, limit).await;
    let leftovers = agy_leftovers(&before, &agy_list().await, prompt);
    if !leftovers.is_empty() {
        let mut clean = noyce_platform::executables::background_agent_command("agy");
        clean
            .args(["conversations", "clean", "--yes"])
            .args(&leftovers);
        let mut clean = tokio::process::Command::from(clean);
        clean.kill_on_drop(true).stdin(std::process::Stdio::null());
        if matches!(
            tokio::time::timeout(Duration::from_secs(15), clean.output()).await,
            Ok(Ok(ref output)) if output.status.success()
        ) {
            // `clean` deletes the conversation but keeps its transcript folder.
            for id in &leftovers {
                let _ = std::fs::remove_dir_all(agy_brain_root().join(id));
            }
        } else {
            tracing::warn!("Antigravity writer conversation could not be deleted; ingest skips it");
        }
    }
    result
}

/// Asks the chat's agent, then the fallback order, to answer the prompt `prompt_for` builds
/// for a diff limit; or says why none could.
async fn ask(
    db: &Mutex<Database>,
    session_id: Option<&str>,
    prompt_for: &(dyn Fn(usize) -> String + Sync),
    accept: &(dyn Fn(&str) -> bool + Sync),
) -> Result<(Writer, String, Option<String>), String> {
    let chat = chat_agent(db, session_id).await;
    let order = db.lock().await.get_fallback_order().unwrap_or_default();
    let order = candidates(chat.writer, &order);
    ask_with(
        &chat,
        &order,
        TOTAL_BUDGET,
        |writer| unavailable(db, writer),
        |writer, limit| async move {
            run_writer(writer, &prompt_for(diff_limit(writer)), limit, None).await
        },
        accept,
    )
    .await
}

/// What changed, for a prompt and for the template.
pub(crate) struct Changes {
    pub(crate) branch: String,
    pub(crate) files: Vec<DiffFileStat>,
    pub(crate) file_list: String,
    pub(crate) diff: String,
    pub(crate) recent: Vec<String>,
    /// True when only staged changes are described.
    pub(crate) staged: bool,
}

async fn out(top: &Path, args: &[&str]) -> String {
    match crate::worktree_session::run("git", top, args).await {
        Ok(output) if output.ok => output.stdout,
        _ => String::new(),
    }
}

/// How many bytes of a new file the agent is shown.
const NEW_FILE_PREVIEW: u64 = 8 * 1024;

/// The line count and a diff-style preview of a file git does not track yet, so the agent sees
/// what the file contains instead of an empty entry.
fn new_file_preview(top: &Path, path: &str) -> (u32, String) {
    use std::io::Read;
    let mut bytes = Vec::new();
    let read = std::fs::File::open(top.join(path))
        .and_then(|file| file.take(NEW_FILE_PREVIEW).read_to_end(&mut bytes));
    if read.is_err() {
        return (0, format!("\nNew file not yet tracked: {path}\n"));
    }
    if bytes.contains(&0) {
        return (0, format!("\nNew binary file not yet tracked: {path}\n"));
    }
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<&str> = text.lines().collect();
    let mut preview = format!(
        "\ndiff --git a/{path} b/{path}\nnew file mode 100644\n--- /dev/null\n+++ b/{path}\n@@ -0,0 +1,{} @@\n",
        lines.len()
    );
    for line in &lines {
        preview.push('+');
        preview.push_str(line);
        preview.push('\n');
    }
    (u32::try_from(lines.len()).unwrap_or(u32::MAX), preview)
}

/// The staged changes, or every change when nothing is staged.
pub(crate) async fn working_changes(top: &Path) -> Changes {
    let branch = out(top, &["symbolic-ref", "--short", "-q", "HEAD"]).await;
    let staged = !out(top, &["diff", "--cached", "--name-only"])
        .await
        .is_empty();
    let has_head = !out(top, &["rev-parse", "--verify", "-q", "HEAD"])
        .await
        .is_empty();
    let base: Vec<&str> = if staged || !has_head {
        vec!["--cached"]
    } else {
        vec!["HEAD"]
    };
    let with = |extra: &[&'static str]| {
        let mut args = vec![
            "-c",
            "core.quotePath=false",
            "diff",
            "--no-color",
            "--no-ext-diff",
        ];
        args.extend_from_slice(extra);
        args.extend(base.iter().copied());
        args
    };
    let numstat = out(top, &with(&["--numstat"])).await;
    let name_status = out(top, &with(&["--name-status"])).await;
    let mut files = crate::pr_loop::parse_diff_stats(&numstat, &name_status);
    let mut diff = out(top, &with(&["-U2"])).await;
    if !staged {
        let untracked = out(top, &["ls-files", "--others", "--exclude-standard"]).await;
        for path in untracked.lines().filter(|l| !l.is_empty()).take(50) {
            let (added, preview) = new_file_preview(top, path);
            files.push(DiffFileStat {
                path: path.to_owned(),
                added,
                deleted: 0,
                status: "A".to_owned(),
            });
            diff.push_str(&preview);
        }
    }
    let file_list = files
        .iter()
        .take(60)
        .map(|f| format!("{} {} (+{} -{})", f.status, f.path, f.added, f.deleted))
        .collect::<Vec<_>>()
        .join("\n");
    let recent = out(top, &["log", "-n", "8", "--format=%s"])
        .await
        .lines()
        .map(str::to_owned)
        .collect();
    Changes {
        branch: if branch.is_empty() {
            "HEAD".into()
        } else {
            branch
        },
        files,
        file_list,
        diff: prepare_diff(&diff),
        recent,
        staged,
    }
}

/// A commit message for the workspace's staged changes (or all changes).
pub(crate) async fn commit_message(
    db: &Mutex<Database>,
    session_id: Option<&str>,
    workspace: &Path,
) -> Result<(String, Authorship, bool), String> {
    let top = crate::git_actions::top(workspace)
        .await
        .map_err(|error| error.message)?;
    let changes = working_changes(&top).await;
    if changes.files.is_empty() {
        return Err("There are no changes to describe. Make or stage a change first.".into());
    }
    let template =
        crate::pr_loop::draft_commit_and_pr(&changes.branch, &changes.files, &changes.recent)
            .commit_message;
    let prompt_for = |limit: usize| {
        commit_prompt(
            &changes.branch,
            &changes.recent,
            &changes.file_list,
            &cap_diff(&changes.diff, limit),
        )
    };
    Ok(
        match ask(db, session_id, &prompt_for, &|text| !text.is_empty()).await {
            Ok((writer, text, note)) => (text, Authorship::agent(writer, note), changes.staged),
            Err(note) => (template, Authorship::template(note), changes.staged),
        },
    )
}

/// A branch's changes, for pull request text.
pub(crate) struct PrContext<'a> {
    pub(crate) branch: &'a str,
    pub(crate) base: &'a str,
    pub(crate) files: &'a [DiffFileStat],
    pub(crate) recent: &'a [String],
    pub(crate) diff: &'a str,
}

/// Pull request text from the chat's agent, or `template` with the reason.
pub(crate) async fn pr_draft(
    db: &Mutex<Database>,
    session_id: Option<&str>,
    context: PrContext<'_>,
    template: DraftProposal,
) -> (DraftProposal, Authorship) {
    let PrContext {
        branch,
        base,
        files,
        recent,
        diff,
    } = context;
    let file_list = files
        .iter()
        .take(60)
        .map(|f| format!("{} {} (+{} -{})", f.status, f.path, f.added, f.deleted))
        .collect::<Vec<_>>()
        .join("\n");
    let prepared = prepare_diff(diff);
    let prompt_for = |limit: usize| {
        pr_prompt(
            branch,
            base,
            recent,
            &file_list,
            &cap_diff(&prepared, limit),
        )
    };
    let accept = |text: &str| parse_pr_answer(text).is_some();
    match ask(db, session_id, &prompt_for, &accept).await {
        Ok((writer, text, note)) => match parse_pr_answer(&text) {
            Some(draft) => (draft, Authorship::agent(writer, note)),
            None => (
                template,
                Authorship::template(format!(
                    "Template: {} answered in a shape Noyce could not read. Edit the template, or try again.",
                    writer.label()
                )),
            ),
        },
        Err(note) => (template, Authorship::template(note)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diff_is_redacted_and_capped() {
        let secret = "ghp_abcdefghijklmnopqrstuvwxyz0123456789ABCD";
        let diff = format!("+let token = \"{secret}\";\n+API_KEY={secret}\n");
        let prepared = prepare_diff(&diff);
        assert!(!prepared.contains(secret), "{prepared}");
        assert!(prepared.contains("<REDACTED>"));
        let big = "+x\n".repeat(MAX_PROMPT_DIFF);
        let prepared = prepare_diff(&big);
        assert!(prepared.len() < MAX_PROMPT_DIFF + 200);
        assert!(prepared.contains("cut here"));
    }

    #[test]
    fn new_untracked_files_show_their_content_to_the_agent() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("hello.txt"), "hi\nok\n").unwrap();
        std::fs::write(dir.path().join("pic.bin"), [0u8, 1, 2]).unwrap();
        let (added, preview) = new_file_preview(dir.path(), "hello.txt");
        assert_eq!(added, 2);
        assert!(preview.contains("+hi\n+ok\n"), "{preview}");
        let (added, preview) = new_file_preview(dir.path(), "pic.bin");
        assert_eq!(added, 0);
        assert!(preview.contains("binary"), "{preview}");
        assert_eq!(new_file_preview(dir.path(), "gone.txt").0, 0);
    }

    #[test]
    fn answers_lose_fences_labels_and_quotes() {
        assert_eq!(
            clean_answer("```\nCommit message: Fix the parser\n\nIt broke on tabs.\n```\n"),
            "Fix the parser\n\nIt broke on tabs."
        );
        assert_eq!(clean_answer("\"Add login\""), "Add login");
        assert_eq!(clean_answer("  \n"), "");
    }

    #[test]
    fn pr_answers_split_into_commit_title_and_description() {
        let draft = parse_pr_answer(
            "COMMIT:\nAdd retry to uploads\n\nUploads retry twice.\nTITLE:\nAdd upload retries\nDESCRIPTION:\n## Summary\n- Retries twice.\n",
        )
        .expect("parsed");
        assert_eq!(
            draft.commit_message,
            "Add retry to uploads\n\nUploads retry twice."
        );
        assert_eq!(draft.pr_title, "Add upload retries");
        assert_eq!(draft.pr_body, "## Summary\n- Retries twice.");
        assert!(parse_pr_answer("Just a sentence.").is_none());
    }

    #[test]
    fn agents_run_silently_without_tools_hooks_or_saved_sessions() {
        let claude = Writer::Claude.args(Path::new("answer.txt"), "PROMPT");
        for flag in [
            "-p",
            "--no-session-persistence",
            "--strict-mcp-config",
            "--tools",
        ] {
            assert!(claude.iter().any(|a| a == flag), "{flag} in {claude:?}");
        }
        assert!(claude.iter().any(|a| a.contains("disableAllHooks")));
        assert!(
            !claude.iter().any(|a| a == "PROMPT"),
            "the prompt goes on stdin"
        );
        let codex = Writer::Codex.args(Path::new("answer.txt"), "PROMPT");
        for flag in ["exec", "--ephemeral", "read-only", "-o", "-"] {
            assert!(codex.iter().any(|a| a == flag), "{flag} in {codex:?}");
        }
        assert!(!codex.iter().any(|a| a == "PROMPT"));
        // Antigravity and OpenCode take the prompt last, after every flag.
        let chat = ChatCopy {
            native: "abc".into(),
            folder: "/w".into(),
        };
        let copy = |writer: Writer| writer.copy_args(Path::new("answer.txt"), &chat);
        let claude_copy = copy(Writer::Claude).expect("Claude Code can copy a chat");
        assert_eq!(claude_copy[..claude.len()], claude);
        assert_eq!(
            claude_copy[claude.len()..],
            ["--resume", "abc", "--fork-session"]
        );
        let codex_copy = copy(Writer::Codex).expect("Codex can copy a chat");
        assert_eq!(codex_copy[..codex.len() - 1], codex[..codex.len() - 1]);
        assert_eq!(codex_copy[codex.len() - 1..], ["fork", "abc", "-"]);
        assert!(copy(Writer::Antigravity).is_none() && copy(Writer::OpenCode).is_none());
        for args in [claude_copy, codex_copy] {
            assert!(!args.iter().any(|arg| arg.contains("dangerously")));
        }

        let agy = Writer::Antigravity.args(Path::new("answer.txt"), "PROMPT");
        assert_eq!(
            agy,
            [
                "--output-format",
                "text",
                "--disable-slash-commands",
                "--sandbox",
                "--print-timeout",
                "40s",
                "-p",
                "PROMPT"
            ]
        );
        assert_eq!(
            Writer::OpenCode.args(Path::new("answer.txt"), "PROMPT"),
            ["run", "PROMPT"]
        );
        for (agent, writer) in [
            ("claude-code", Writer::Claude),
            ("codex", Writer::Codex),
            ("antigravity", Writer::Antigravity),
            ("agy", Writer::Antigravity),
            ("opencode", Writer::OpenCode),
        ] {
            assert_eq!(Writer::for_agent(agent), Some(writer), "{agent}");
        }
        for agent in ["generic-cli", "cli:aider", "plugin:acme:bot"] {
            assert_eq!(Writer::for_agent(agent), None, "{agent}");
        }
        assert!(diff_limit(Writer::Antigravity) < diff_limit(Writer::Claude));
    }

    #[test]
    fn the_fallback_order_comes_after_the_chats_agent_without_repeats() {
        let order = vec![
            "antigravity".to_owned(),
            "aider".to_owned(),
            "codex".to_owned(),
        ];
        assert_eq!(
            candidates(Some(Writer::Codex), &order),
            [
                Writer::Codex,
                Writer::Antigravity,
                Writer::Claude,
                Writer::OpenCode
            ]
        );
        assert_eq!(candidates(None, &[]), DEFAULT_ORDER);
    }

    fn chat(writer: Option<Writer>, skip: Option<&str>) -> ChatAgent {
        ChatAgent {
            writer,
            skip: skip.map(str::to_owned),
        }
    }

    #[tokio::test]
    async fn an_agent_with_no_one_shot_mode_hands_off_to_the_next_and_says_so() {
        let tried = std::sync::Mutex::new(Vec::new());
        let (writer, text, note) =
            ask_with(
                &chat(None, Some("Aider has no one-shot mode")),
                &[Writer::Claude, Writer::Codex],
                Duration::from_secs(60),
                |w| async move {
                    (w == Writer::Claude).then(|| "Claude Code is not installed".to_owned())
                },
                |w, _| {
                    tried
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .push(w);
                    async move { Ok::<_, String>("Fix login retry".to_owned()) }
                },
                &|_| true,
            )
            .await
            .expect("written");
        assert_eq!((writer, text.as_str()), (Writer::Codex, "Fix login retry"));
        assert_eq!(
            note.as_deref(),
            Some("Written by Codex because Aider has no one-shot mode.")
        );
        assert_eq!(
            *tried
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
            [Writer::Codex]
        );
    }

    #[tokio::test]
    async fn the_chats_own_agent_writes_without_a_note_and_quota_or_failures_move_on() {
        let own = ask_with(
            &chat(Some(Writer::Antigravity), None),
            &[Writer::Antigravity, Writer::Codex],
            Duration::from_secs(60),
            |_| async { None },
            |_, _| async { Ok::<_, String>("Add retry".to_owned()) },
            &|_| true,
        )
        .await
        .expect("written");
        assert_eq!((own.0, own.2), (Writer::Antigravity, None));

        let moved = ask_with(
            &chat(Some(Writer::Claude), None),
            &[Writer::Claude, Writer::OpenCode, Writer::Codex],
            Duration::from_secs(60),
            |w| async move {
                (w == Writer::Claude).then(|| "Claude Code's usage limit is used up".to_owned())
            },
            |w, _| async move {
                if w == Writer::OpenCode {
                    Err("it did not answer within 45 seconds".to_owned())
                } else {
                    Ok("Add retry".to_owned())
                }
            },
            &|_| true,
        )
        .await
        .expect("written");
        assert_eq!(moved.0, Writer::Codex);
        assert_eq!(
            moved.2.as_deref(),
            Some(
                "Written by Codex because Claude Code's usage limit is used up and OpenCode could not write it because it did not answer within 45 seconds."
            )
        );
    }

    #[tokio::test]
    async fn the_template_is_used_only_when_no_agent_can_write() {
        let error = ask_with(
            &chat(None, Some("Aider has no one-shot mode")),
            &DEFAULT_ORDER,
            Duration::from_secs(60),
            |w| async move { Some(format!("{} is not installed", w.label())) },
            |_, _| async { Ok::<_, String>("unused".to_owned()) },
            &|_| true,
        )
        .await
        .expect_err("template");
        assert_eq!(
            error,
            "Template: Aider has no one-shot mode, and no other installed agent could write it. Edit the template, or try again."
        );
        let error = ask_with(
            &chat(Some(Writer::Codex), None),
            &[Writer::Codex],
            Duration::from_secs(60),
            |_| async { None },
            |_, _| async { Ok::<_, String>("no markers".to_owned()) },
            &|text| parse_pr_answer(text).is_some(),
        )
        .await
        .expect_err("unreadable");
        assert!(
            error.contains("Codex answered in a shape Noyce could not read"),
            "{error}"
        );
    }

    #[test]
    fn antigravity_leftovers_are_only_new_runs_titled_with_the_prompt() {
        let before = parse_agy_conversations(
            "Saved conversations: 2 (total 5 MB)\n\nID                                    SIZE     MODIFIED          STATUS  TITLE\n2ff2798e-2722-4060-aa57-f732bda8d7f6  12.0 MB  2026-12-02 12:39  idle    Finish Workspace UI\n",
        );
        assert_eq!(
            before,
            [(
                "2ff2798e-2722-4060-aa57-f732bda8d7f6".to_owned(),
                "Finish Workspace UI".to_owned()
            )]
        );
        let after = parse_agy_conversations(
            "ID SIZE MODIFIED STATUS TITLE\n2ff2798e-2722-4060-aa57-f732bda8d7f6  12.0 MB  2026-12-02 12:39  idle    Finish Workspace UI\naaaaaaaa-2722-4060-aa57-f732bda8d7f6  1.0 KB  2026-12-04 10:00  idle    Noyce writer request: answer in one r…\nbbbbbbbb-2722-4060-aa57-f732bda8d7f6  1.0 KB  2026-12-04 10:00  running Fix the flaky test\n",
        );
        let prompt = commit_prompt("main", &[], "M a.rs", "+x");
        assert_eq!(
            agy_leftovers(&before, &after, &prompt),
            ["aaaaaaaa-2722-4060-aa57-f732bda8d7f6"]
        );
        let unrelated = "Fix the flaky test in the cart";
        assert!(agy_leftovers(&before, &after, unrelated).is_empty());
    }

    #[cfg(unix)]
    fn script(dir: &Path, body: &str) -> std::path::PathBuf {
        use std::os::unix::fs::PermissionsExt as _;
        let path = dir.join("fake-agent");
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("script");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        path
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_fake_agent_reads_the_prompt_on_stdin_and_its_answer_is_used() {
        let dir = tempfile::tempdir().expect("dir");
        let seen = dir.path().join("seen.txt");
        let fake = script(
            dir.path(),
            &format!(
                "cat > '{}'\nprintf '```\\nFix login redirect\\n```\\n'",
                seen.display()
            ),
        );
        let prompt = commit_prompt(
            "main",
            &[],
            "modified a.rs",
            &prepare_diff("+key=ghp_abcdefghijklmnopqrstuvwxyz0123456789ABCD\n"),
        );
        let answer = run_agent(
            std::process::Command::new(&fake),
            &prompt,
            None,
            Duration::from_secs(10),
        )
        .await
        .expect("answer");
        assert_eq!(answer, "Fix login redirect");
        let sent = std::fs::read_to_string(&seen).expect("prompt");
        assert!(sent.contains("Write a git commit message"));
        assert!(
            !sent.contains("ghp_abcdefghijklmnopqrstuvwxyz0123456789ABCD"),
            "{sent}"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_slow_failing_or_missing_agent_gives_a_reason() {
        let dir = tempfile::tempdir().expect("dir");
        let slow = script(dir.path(), "sleep 5");
        let error = run_agent(
            std::process::Command::new(&slow),
            "x",
            None,
            Duration::from_millis(300),
        )
        .await
        .expect_err("timeout");
        assert!(error.contains("did not answer"), "{error}");
        let failing = script(dir.path(), "echo 'Not logged in' >&2; exit 1");
        let error = run_agent(
            std::process::Command::new(&failing),
            "x",
            None,
            Duration::from_secs(5),
        )
        .await
        .expect_err("fails");
        assert!(error.contains("Not logged in"), "{error}");
        let error = run_agent(
            std::process::Command::new(dir.path().join("missing")),
            "x",
            None,
            Duration::from_secs(5),
        )
        .await
        .expect_err("missing");
        assert!(error.contains("not installed"), "{error}");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn antigravity_and_opencode_stubs_get_the_prompt_as_the_last_argument() {
        let dir = tempfile::tempdir().expect("dir");
        let seen = dir.path().join("argv.txt");
        let fake = script(
            dir.path(),
            &format!(
                "for a in \"$@\"; do printf '%s\\n<END>\\n' \"$a\"; done > '{}'\nprintf 'Add retry to uploads\\n'",
                seen.display()
            ),
        );
        let prompt = commit_prompt("main", &[], "M a.rs (+1 -0)", "+it's \"quoted\" $HOME\n");
        for writer in [Writer::Antigravity, Writer::OpenCode] {
            let mut command = std::process::Command::new(&fake);
            command.args(writer.args(Path::new("unused"), &prompt));
            let answer = run_agent(command, "", None, Duration::from_secs(10))
                .await
                .expect("answer");
            assert_eq!(answer, "Add retry to uploads");
            let argv = std::fs::read_to_string(&seen).expect("argv");
            let args: Vec<&str> = argv.split("\n<END>\n").filter(|a| !a.is_empty()).collect();
            assert_eq!(args.last().copied(), Some(prompt.as_str()), "{writer:?}");
            assert_eq!(args.len(), writer.args(Path::new("unused"), &prompt).len());
        }
    }

    #[tokio::test]
    async fn chats_without_a_known_agent_are_named_plainly() {
        let db = Mutex::new(Database::open_in_memory().expect("db"));
        let none = chat_agent(&db, None).await;
        assert_eq!(none.writer, None);
        assert!(none.skip.is_some_and(|s| s.contains("not tied to a chat")));
        let unknown = chat_agent(&db, Some("unknown")).await;
        assert!(
            unknown
                .skip
                .is_some_and(|s| s.contains("does not know which agent"))
        );
        let db = db.lock().await;
        assert_eq!(agent_name(&db, "plugin:acme:reviewer"), "reviewer");
        assert_eq!(agent_name(&db, "codex"), "Codex");
        assert_eq!(
            agent_name(&db, "generic-cli"),
            "This chat's custom CLI agent"
        );
    }

    #[test]
    fn each_run_names_itself_on_the_marker_line() {
        let runs = tempfile::tempdir().expect("runs");
        let line = noyce_ingest::register_writer_run_in(runs.path()).expect("run");
        let id = line
            .strip_prefix(&format!("{MARKER} Run "))
            .and_then(|rest| rest.strip_suffix('.'))
            .expect("run id");
        assert!(runs.path().join(id).is_file());
        let stamped = stamp_run(&commit_prompt("main", &[], "M a.rs", "+x"), &line);
        assert!(stamped.starts_with(&format!("{line}\nWrite a git commit message")));
        assert_eq!(stamped.matches(MARKER).count(), 1);
    }
}

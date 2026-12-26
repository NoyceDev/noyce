//! Claude Code JSONL log adapter (`SPEC §2.1`, `§3.5`).
//!
//! Reads `~/.claude/projects/**/*.jsonl`. Deduplicates assistant blocks by
//! `format!("{}:{}", message.id, request_id)` because Claude Code writes one
//! JSONL line per content block and copies prior history on `--resume`.

use crate::steps::{CallResult, CallSite, Steps, number_after, step_from_call};
use crate::{FileCtx, FileKind, ParsedBatch, SourceAdapter};
use chrono::{DateTime, Utc};
use noyce_core::ledger::StepClass;
use noyce_core::{
    ActivityEvent, ActivityKind, AgentId, ChatEvent, ChatRole, Project, QuotaSnapshot, QuotaWindow,
    Session, SessionState, Surface, TrustLevel, UsageRecord,
    pricing::{TokenBreakdown, calculate_cost},
    redact::redact_summary,
};
use serde_json::Value;
use std::collections::HashSet;

/// Stateful parser for a Claude Code `.jsonl` session log.
#[derive(Debug, Default)]
pub struct ClaudeAdapter {
    seen_dedup_keys: HashSet<String>,
    parent_session_id: Option<String>,
    subagent_title: Option<String>,
    last_cwd: Option<String>,
    last_git_branch: Option<String>,
    /// Prompts typed mid-turn and shown from their `queued_command` rows since the last
    /// typed prompt; an interrupted turn hands them back as one new user line.
    queued_since_prompt: Vec<String>,
    /// The last tool called was the subagent's hand-back to its parent, which ends its run.
    handed_back: bool,
    steps: Steps,
}

/// The tool a subagent calls to return its report to the parent chat; nothing follows it but
/// its result line, so the transcript has no closing `end_turn`.
const HANDBACK_TOOL: &str = "SubagentHandback";

impl ClaudeAdapter {
    /// Creates a new Claude Code adapter instance.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

impl SourceAdapter for ClaudeAdapter {
    fn agent_id(&self) -> AgentId {
        AgentId::ClaudeCode
    }

    fn file_kind(&self) -> FileKind {
        FileKind::AppendOnlyJsonl
    }

    fn parse(&mut self, ctx: &FileCtx, chunk: &[u8]) -> ParsedBatch {
        let mut batch = ParsedBatch::default();
        let mut sessions: Vec<Session> = Vec::new();
        let mut line_offset = ctx.source_offset;
        let path_agent = subagent_identity(&ctx.source_path);
        self.steps.resume(&ctx.open_steps);

        for raw_line in chunk.split_inclusive(|byte| *byte == b'\n') {
            let current_offset = line_offset;
            line_offset = line_offset.saturating_add(raw_line.len() as u64);
            let raw_line = String::from_utf8_lossy(raw_line);
            let line = raw_line.trim();
            if line.is_empty() {
                continue;
            }
            let Ok(val) = serde_json::from_str::<Value>(line) else {
                batch.parse_errors += 1;
                continue;
            };
            let Some(obj) = val.as_object() else {
                batch.parse_errors += 1;
                continue;
            };
            if matches!(
                obj.get("type").and_then(Value::as_str),
                Some("custom-title" | "summary")
            ) {
                continue;
            }

            let parsed_ts = obj
                .get("timestamp")
                .and_then(Value::as_str)
                .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                .map(|dt| dt.with_timezone(&Utc));

            // Bookkeeping without a time (`mode`, `permission-mode`, `ai-title`, `last-prompt`)
            // says nothing about what the agent is doing. A chunk of only such lines would
            // record the session idle and active "now", over the turn that is still running:
            // a scheduled run then looked finished as soon as its prompt was sent.
            if parsed_ts.is_none()
                && !matches!(
                    obj.get("type").and_then(Value::as_str),
                    Some("user" | "assistant" | "system")
                )
            {
                continue;
            }

            // The same with a time (`call-started`, `api-request`, most attachments), when nothing
            // before it in this chunk says what the agent does. A message handed to the agent in
            // the middle of its turn does count.
            let queued = obj
                .get("attachment")
                .is_some_and(|it| it.get("prompt").is_some());
            let says_nothing = !queued
                && !matches!(
                    obj.get("type").and_then(Value::as_str),
                    Some("user" | "assistant" | "system" | "result" | "rate_limit_event")
                );
            if says_nothing && sessions.is_empty() {
                continue;
            }

            // Session-less bookkeeping (for example `file-history-snapshot`) belongs to the
            // session already open in this chunk; it never opens one of its own.
            if obj.get("sessionId").is_none() && path_agent.is_none() && !sessions.is_empty() {
                continue;
            }

            let raw_sid = obj
                .get("sessionId")
                .and_then(Value::as_str)
                .or(path_agent.as_ref().map(|(parent, _)| parent.as_str()))
                .unwrap_or_else(|| fallback_id_from_path(&ctx.source_path));
            // Subagent transcripts repeat the parent's sessionId; their own identity is the
            // file name (`subagents/agent-<id>.jsonl`) or agentId. Bookkeeping lines such as
            // `api-request` carry agentId without isSidechain, so only an explicit
            // `isSidechain:false` marks a line as parent-owned.
            let sidechain_agent = path_agent
                .as_ref()
                .map(|(_, stem)| stem.clone())
                .or_else(|| {
                    obj.get("agentId")
                        .and_then(Value::as_str)
                        .filter(|id| {
                            !id.is_empty() && obj.get("isSidechain") != Some(&Value::Bool(false))
                        })
                        .map(|id| format!("agent-{id}"))
                });
            let session_id = match sidechain_agent {
                Some(agent) => {
                    if self.parent_session_id.is_none() {
                        self.parent_session_id =
                            Some(Session::compose_id(AgentId::ClaudeCode, raw_sid));
                    }
                    Session::compose_id(AgentId::ClaudeCode, &agent)
                }
                None => Session::compose_id(AgentId::ClaudeCode, raw_sid),
            };
            // A session is never its own parent; such rows vanish from every session list.
            let parent_for_session = self
                .parent_session_id
                .clone()
                .filter(|parent| *parent != session_id);

            if let Some(c) = obj
                .get("cwd")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
            {
                self.last_cwd = Some(c.to_owned());
            }
            if let Some(b) = obj
                .get("gitBranch")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
            {
                self.last_git_branch = Some(b.to_owned());
            }
            let cwd = obj
                .get("cwd")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .or(self.last_cwd.as_deref())
                .or(ctx.fallback_cwd.as_deref())
                .unwrap_or("/unknown");
            let git_branch = obj
                .get("gitBranch")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .or(self.last_git_branch.as_deref());

            // Only lines that name their host decide the surface; `api-request` and similar
            // bookkeeping lines carry neither field and must not reset it to Cli.
            let line_surface = obj
                .get("entrypoint")
                .and_then(Value::as_str)
                .map(|ep| {
                    if ep.contains("vscode") || ep.contains("cursor") || ep.contains("ide") {
                        Surface::Ide
                    } else if ep.contains("desktop") {
                        Surface::DesktopApp
                    } else {
                        Surface::Cli
                    }
                })
                .or_else(|| {
                    (obj.get("clientPlatform").and_then(Value::as_str) == Some("desktop_app"))
                        .then_some(Surface::DesktopApp)
                });

            let project = Project::from_origin(None, cwd, git_branch);
            if !batch.projects.iter().any(|p| p.id == project.id) {
                batch.projects.push(project.clone());
            }

            if self.parent_session_id.is_none() {
                let parent_sid = obj
                    .get("parentSessionId")
                    .or_else(|| obj.get("parentId"))
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .map(|pid| Session::compose_id(AgentId::ClaudeCode, pid));
                if parent_sid.is_some() {
                    self.parent_session_id.clone_from(&parent_sid);
                }
            }
            if parent_for_session.is_some() && self.subagent_title.is_none() {
                let subagent_name = obj
                    .get("subagentName")
                    .or_else(|| obj.get("agentName"))
                    .or_else(|| obj.get("agent_type"))
                    .or_else(|| obj.get("agentRole"))
                    .and_then(Value::as_str);
                if let Some(name) = subagent_name {
                    self.subagent_title = Some(format!("{name} · Subagent"));
                } else {
                    self.subagent_title = Some("Subagent".to_owned());
                }
            }

            let initial_ts = parsed_ts.unwrap_or_else(Utc::now);
            // Claude makes room by itself also while nobody uses the chat, and says so right after.
            // The same notice comes within a turn, when a summary made earlier is used for it.
            let compacted_idle = (obj.get("tag").and_then(Value::as_str)
                == Some("compacted_while_away"))
            .then(|| {
                let text = obj.get("content").and_then(Value::as_str);
                !text.is_some_and(|it| it.starts_with("Compacted using a summary"))
            });
            // Claude tries again, makes room by itself or takes a message only within a turn.
            let mid_turn = queued
                || compacted_idle == Some(false)
                || match obj.get("subtype").and_then(Value::as_str) {
                    Some("api_error") => true,
                    Some("compact_boundary") => {
                        val.pointer("/compactMetadata/trigger")
                            .and_then(Value::as_str)
                            == Some("auto")
                    }
                    _ => false,
                };
            let index = if let Some(index) = sessions.iter().position(|s| s.id == session_id) {
                index
            } else {
                sessions.push(Session {
                    id: session_id.clone(),
                    agent: AgentId::ClaudeCode,
                    surface: line_surface.unwrap_or(Surface::Cli),
                    project_id: project.id.clone(),
                    parent_session_id: parent_for_session.clone(),
                    model: None,
                    title: parent_for_session.as_ref().and(self.subagent_title.clone()),
                    state: if mid_turn {
                        SessionState::Thinking
                    } else {
                        SessionState::Idle
                    },
                    pid: None,
                    started_at: initial_ts,
                    last_event_at: initial_ts,
                });
                sessions.len() - 1
            };
            let sess = &mut sessions[index];
            if parent_for_session.is_some() && sess.parent_session_id.is_none() {
                sess.parent_session_id.clone_from(&parent_for_session);
            }
            if parent_for_session.is_some() && sess.title.is_none() {
                sess.title.clone_from(&self.subagent_title);
            }
            if let Some(valid_ts) = parsed_ts {
                if valid_ts < sess.started_at {
                    sess.started_at = valid_ts;
                }
                sess.last_event_at = valid_ts;
            }
            if let Some(surface) = line_surface {
                sess.surface = surface;
            }
            if !project.is_unassigned() {
                sess.project_id.clone_from(&project.id);
            }
            if compacted_idle == Some(true) {
                sess.state = SessionState::Idle;
            }
            let ts = sess.last_event_at;

            let role = match obj.get("type").and_then(Value::as_str) {
                Some("user") => Some(ChatRole::User),
                Some("assistant") => Some(ChatRole::Assistant),
                _ => None,
            };
            if let (Some(role), Some(message)) = (role, obj.get("message")) {
                let content = message.get("content");
                let site = CallSite {
                    session_id: &session_id,
                    call_id: "",
                    turn_index: i64::try_from(current_offset).unwrap_or(i64::MAX),
                    at: ts,
                    cwd: Some(cwd),
                };
                // Only calls with a time: read again, one without would look new.
                if parsed_ts.is_some() {
                    record_steps(&mut self.steps, site, content, &mut batch);
                }
                let text = match content {
                    Some(Value::String(text)) => text.clone(),
                    Some(Value::Array(blocks)) => blocks
                        .iter()
                        .filter(|block| block.get("type").and_then(Value::as_str) == Some("text"))
                        .filter_map(|block| block.get("text").and_then(Value::as_str))
                        .collect::<Vec<_>>()
                        .join("\n"),
                    _ => String::new(),
                };
                // Images are never stored: only a marker per image, so the app can fetch the
                // picture from the agent's own file when the chat is viewed. A picture inside a
                // tool result (a screenshot the agent took) becomes its own step, not a user message.
                let has_tool_result = matches!(content, Some(Value::Array(blocks))
                    if blocks.iter().any(|block| block.get("type").and_then(Value::as_str) == Some("tool_result")));
                let images = content.map_or(0, crate::activity::count_images);
                let (text, tool_images) = if has_tool_result {
                    (text, images)
                } else {
                    (noyce_core::chat_meta::with_image_markers(text, images), 0)
                };
                let event_key = obj
                    .get("uuid")
                    .and_then(Value::as_str)
                    .map_or_else(|| current_offset.to_string(), str::to_owned);
                let offset = i64::try_from(current_offset).unwrap_or(i64::MAX);
                // What the agent called, in a line each (never the arguments in full or results).
                if role == ChatRole::Assistant
                    && let Some(Value::Array(blocks)) = content
                {
                    for (index, block) in blocks.iter().enumerate() {
                        // What the agent said while thinking is part of the conversation as the
                        // agent's own app shows it, in a quieter style.
                        if block.get("type").and_then(Value::as_str) == Some("thinking") {
                            if let Some(thought) = block.get("thinking").and_then(Value::as_str)
                                && !thought.trim().is_empty()
                            {
                                batch.chat_events.push(crate::activity::thought_event(
                                    &session_id,
                                    &format!("{event_key}:th{index}"),
                                    offset,
                                    thought,
                                    ts,
                                ));
                            }
                            continue;
                        }
                        if block.get("type").and_then(Value::as_str) != Some("tool_use") {
                            continue;
                        }
                        let Some(name) = block.get("name").and_then(Value::as_str) else {
                            continue;
                        };
                        let key = block.get("id").and_then(Value::as_str).map_or_else(
                            || format!("{event_key}:t{index}"),
                            |id| format!("tool:{id}"),
                        );
                        let summary = block
                            .get("input")
                            .map(crate::activity::summarize_arguments)
                            .unwrap_or_default();
                        batch.chat_events.push(crate::activity::tool_event(
                            &session_id,
                            &key,
                            offset,
                            name,
                            &summary,
                            ts,
                        ));
                    }
                }
                if tool_images > 0 {
                    batch.chat_events.push(crate::activity::image_event(
                        &session_id,
                        &format!("{event_key}:img"),
                        offset,
                        tool_images,
                        ts,
                    ));
                }
                let (role, text, status) = if role == ChatRole::User && !text.is_empty() {
                    let flag = |key: &str| obj.get(key).and_then(Value::as_bool) == Some(true);
                    match noyce_core::chat_meta::classify_user_entry(
                        &text,
                        flag("isMeta"),
                        flag("isCompactSummary"),
                    ) {
                        noyce_core::chat_meta::UserEntry::User(text) => {
                            sess.state = SessionState::Thinking;
                            let queued = std::mem::take(&mut self.queued_since_prompt);
                            (role, without_requeued(&text, &queued), None)
                        }
                        noyce_core::chat_meta::UserEntry::System {
                            subtype,
                            summary,
                            detail,
                        } => {
                            if matches!(subtype, "command" | "interrupt") {
                                sess.state = SessionState::Idle;
                            }
                            if subtype == "command"
                                && let Some(model) = switched_model(&detail)
                            {
                                sess.model = Some(model);
                            }
                            (
                                ChatRole::System,
                                if detail.is_empty() {
                                    summary
                                } else {
                                    format!("{summary}\n\n{detail}")
                                },
                                Some(subtype.to_owned()),
                            )
                        }
                    }
                } else {
                    // The hand-back's own result does not start new work.
                    if !(self.handed_back && has_tool_result) {
                        sess.state = SessionState::Thinking;
                    }
                    // Claude Code writes why a request failed as if the agent had said it.
                    let failed =
                        obj.get("isApiErrorMessage").and_then(Value::as_bool) == Some(true);
                    (role, text, failed.then(|| "error".to_owned()))
                };
                if !text.is_empty() {
                    batch.chat_events.push(ChatEvent {
                        event_id: format!("{session_id}:{event_key}"),
                        session_id: session_id.clone(),
                        turn_index: offset,
                        role,
                        content: text,
                        tool_name: None,
                        status,
                        created_at: ts,
                    });
                }
            }

            // A background command's end can also arrive inside a running turn, as an attachment.
            if let Some(notice) = obj
                .get("attachment")
                .and_then(|attachment| attachment.get("prompt"))
                .and_then(Value::as_str)
            {
                finish_background(&mut self.steps, ts, notice, &mut batch);
            }

            // A message the person typed while the agent was working is delivered inside the
            // running turn. Claude Code (seen in 2.1.325) records it only as a `queued_command`
            // attachment, never as a `user` line, so without this it vanishes from the chat.
            // Task notifications use the same attachment with another mode and origin.
            if obj.get("type").and_then(Value::as_str) == Some("attachment")
                && let Some(queued) = obj.get("attachment")
                && queued.get("type").and_then(Value::as_str) == Some("queued_command")
                && is_message_to_agent(obj, queued)
                && let Some(text) = queued.get("prompt").and_then(queued_prompt_text)
                && !text.trim().is_empty()
            {
                let event_key = obj
                    .get("uuid")
                    .and_then(Value::as_str)
                    .map_or_else(|| current_offset.to_string(), str::to_owned);
                self.queued_since_prompt.push(text.clone());
                batch.chat_events.push(ChatEvent {
                    event_id: format!("{session_id}:{event_key}"),
                    session_id: session_id.clone(),
                    turn_index: i64::try_from(current_offset).unwrap_or(i64::MAX),
                    role: ChatRole::User,
                    content: text,
                    tool_name: None,
                    status: None,
                    created_at: ts,
                });
            }

            if obj.get("type").and_then(Value::as_str) == Some("assistant")
                && let Some(msg) = obj.get("message").and_then(Value::as_object)
            {
                if let Some(model) = msg.get("model").and_then(Value::as_str)
                    && model != "<synthetic>"
                {
                    sess.model = Some(model.to_owned());
                }

                // Extract tool_use summaries from content blocks
                if let Some(blocks) = msg.get("content").and_then(Value::as_array) {
                    for block in blocks {
                        if block.get("type").and_then(Value::as_str) == Some("tool_use") {
                            let name = block.get("name").and_then(Value::as_str).unwrap_or("tool");
                            let detail = extract_tool_detail(block.get("input"));
                            let summary = redact_summary(name, &detail);
                            let kind = classify_tool_kind(name);
                            self.handed_back = name == HANDBACK_TOOL;
                            sess.state = if name == "AskUserQuestion" {
                                SessionState::AwaitingApproval
                            } else if self.handed_back {
                                SessionState::Idle
                            } else {
                                SessionState::Tool
                            };
                            batch.activity_events.push(ActivityEvent {
                                session_id: session_id.clone(),
                                timestamp: ts,
                                kind,
                                tool_name: Some(name.to_owned()),
                                summary_redacted: Some(summary),
                                duration_ms: None,
                            });
                        }
                    }
                }
                if msg.get("stop_reason").and_then(Value::as_str) == Some("end_turn") {
                    sess.state = SessionState::Idle;
                }

                // Deduplicate token usage across multi-block assistant lines
                let msg_id = msg.get("id").and_then(Value::as_str).unwrap_or("");
                let req_id = obj.get("requestId").and_then(Value::as_str).unwrap_or("");
                if !msg_id.is_empty() && !req_id.is_empty() {
                    let dedup_key = format!("{msg_id}:{req_id}");
                    if self.seen_dedup_keys.insert(dedup_key.clone())
                        && let Some(usage_obj) = msg.get("usage").and_then(Value::as_object)
                    {
                        let record = build_usage_record(
                            dedup_key,
                            session_id.clone(),
                            ts,
                            sess.model.as_deref().unwrap_or("unknown"),
                            usage_obj,
                        );
                        batch.usage_records.push(record);
                    }
                }
            }
            handle_claude_error_or_rate_limit(obj, sess, &session_id, ts, &mut batch);
        }

        batch
            .projects
            .retain(|p| !p.is_unassigned() || sessions.iter().any(|s| s.project_id == p.id));
        batch.sessions.extend(sessions);
        crate::titles::apply_native_titles(&mut batch, AgentId::ClaudeCode, chunk);
        batch
    }
}

/// Records the tool calls and results of one message for the chat ledger.
fn record_steps(
    steps: &mut Steps,
    site: CallSite<'_>,
    content: Option<&Value>,
    batch: &mut ParsedBatch,
) {
    let blocks = match content {
        Some(Value::Array(blocks)) => blocks,
        Some(Value::String(text)) => return finish_background(steps, site.at, text, batch),
        _ => return,
    };
    for block in blocks {
        let field = |key: &str| block.get(key).and_then(Value::as_str);
        match field("type") {
            Some("tool_use") => {
                if let (Some(call_id), Some(name)) = (field("id"), field("name")) {
                    let input = block.get("input").unwrap_or(&Value::Null);
                    let step = step_from_call(CallSite { call_id, ..site }, name, input);
                    steps.start(step, batch);
                }
            }
            Some("tool_result") => {
                let Some(call_id) = field("tool_use_id") else {
                    continue;
                };
                let text = match block.get("content") {
                    Some(Value::String(text)) => text.clone(),
                    Some(Value::Array(parts)) => parts
                        .iter()
                        .filter_map(|part| part.get("text").and_then(Value::as_str))
                        .collect::<Vec<_>>()
                        .join("\n"),
                    _ => String::new(),
                };
                if let Some(rest) = text.strip_prefix("Command running in background with ID: ") {
                    let id = rest.split(['.', ' ', '\n']).next().unwrap_or(rest);
                    steps.background(call_id, id, batch);
                    continue;
                }
                // Absent means it worked.
                let failed = Some(block.get("is_error") == Some(&Value::Bool(true)));
                let is_command = steps
                    .get(call_id)
                    .is_some_and(|step| step.class == StepClass::Shell);
                let exit_code = is_command
                    .then(|| {
                        text.starts_with("Exit code ")
                            .then(|| number_after(&text, "Exit code "))
                            .flatten()
                            // Claude Code writes the code only when it is not 0.
                            .or((failed != Some(true)).then_some(0))
                    })
                    .flatten();
                let output = text
                    .trim_start_matches("<tool_use_error>")
                    .trim_end_matches("</tool_use_error>");
                let result = CallResult {
                    failed,
                    exit_code,
                    output,
                };
                steps.finish(call_id, site.at, &result, batch);
            }
            Some("text") => {
                if let Some(text) = field("text") {
                    finish_background(steps, site.at, text, batch);
                }
            }
            _ => {}
        }
    }
}

/// A background command's end is told in a notice: `<task-id>` and a summary with its exit code.
fn finish_background(steps: &mut Steps, at: DateTime<Utc>, text: &str, batch: &mut ParsedBatch) {
    let tag = |name: &str| {
        let rest = text.split_once(&format!("<{name}>"))?.1;
        Some(rest.split_once(&format!("</{name}>"))?.0)
    };
    if !text.contains("<task-notification>") {
        return;
    }
    let (Some(id), Some(status)) = (tag("task-id"), tag("status")) else {
        return;
    };
    if let Some(call_id) = steps.running(id) {
        let summary = tag("summary").unwrap_or("");
        let result = CallResult {
            failed: Some(status != "completed"),
            exit_code: number_after(summary, "(exit code ")
                .or_else(|| number_after(summary, "with exit code ")),
            output: "",
        };
        steps.finish(&call_id, at, &result, batch);
    }
}

/// Sidecar path and child session id for a Claude subagent transcript
/// (`.../subagents/agent-<id>.jsonl` has `agent-<id>.meta.json` beside it).
#[must_use]
pub fn subagent_sidecar(path: &str) -> Option<(std::path::PathBuf, String)> {
    let (_, stem) = subagent_identity(path)?;
    let sidecar = std::path::Path::new(path).with_file_name(format!("{stem}.meta.json"));
    Some((sidecar, Session::compose_id(AgentId::ClaudeCode, &stem)))
}

/// Name for a subagent from its sidecar: the Task description, else the `subagent_type`.
#[must_use]
pub fn subagent_label_from_meta(bytes: &[u8]) -> Option<String> {
    let meta: Value = serde_json::from_slice(bytes).ok()?;
    ["description", "agentType", "subagent_type"]
        .iter()
        .filter_map(|key| meta.get(*key).and_then(Value::as_str))
        .map(|text| {
            noyce_core::redact::redact_chat_content(text)
                .trim()
                .chars()
                .take(120)
                .collect::<String>()
        })
        .find(|text| !text.is_empty())
}

/// Splits `.../<session-id>/subagents/agent-<id>.jsonl` into the parent id and the child file stem.
fn subagent_identity(path: &str) -> Option<(String, String)> {
    let parts: Vec<&str> = path
        .split(['/', '\\'])
        .filter(|part| !part.is_empty())
        .collect();
    let [.., parent, folder, file] = parts.as_slice() else {
        return None;
    };
    let stem = file.strip_suffix(".jsonl")?;
    (*folder == "subagents" && stem.starts_with("agent-"))
        .then(|| ((*parent).to_owned(), stem.to_owned()))
}

/// How much a chat holds before Claude Code compacts it: near 400K on a 1M model, unless the
/// person raised it, which its log shows only once the chat is past that.
fn compacts_at(window: u64, context_tokens: u64) -> u64 {
    [window.min(400_000), window]
        .into_iter()
        .find(|limit| context_tokens <= *limit)
        .unwrap_or(1_000_000)
}

fn build_usage_record(
    dedup_key: String,
    session_id: String,
    timestamp: DateTime<Utc>,
    model: &str,
    usage_obj: &serde_json::Map<String, Value>,
) -> UsageRecord {
    let input_tokens = usage_obj
        .get("input_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let output_tokens = usage_obj
        .get("output_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let cache_read_tokens = usage_obj
        .get("cache_read_input_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let total_cache_creation = usage_obj
        .get("cache_creation_input_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);

    let (w5m, w1h) = if let Some(cc) = usage_obj.get("cache_creation").and_then(Value::as_object) {
        let e5 = cc
            .get("ephemeral_5m_input_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let e1 = cc
            .get("ephemeral_1h_input_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        if e5 == 0 && e1 == 0 {
            (total_cache_creation, 0)
        } else {
            (e5, e1)
        }
    } else {
        (total_cache_creation, 0)
    };

    let breakdown = TokenBreakdown {
        input_tokens,
        output_tokens,
        reasoning_tokens: 0,
        cache_read_tokens,
        cache_write_5m_tokens: w5m,
        cache_write_1h_tokens: w1h,
    };
    let eval = calculate_cost(model, &breakdown, timestamp);
    let context_tokens = input_tokens
        .saturating_add(cache_read_tokens)
        .saturating_add(w5m)
        .saturating_add(w1h);

    UsageRecord {
        dedup_key,
        session_id,
        timestamp,
        model: model.to_owned(),
        input_tokens,
        output_tokens,
        reasoning_tokens: 0,
        cache_read_tokens,
        cache_write_5m_tokens: w5m,
        cache_write_1h_tokens: w1h,
        context_tokens,
        context_window: eval
            .context_window
            .map(|window| compacts_at(window, context_tokens)),
        cost_usd: eval.cost_usd,
        cache_savings_usd: eval.cache_savings_usd,
        cost_basis: eval.cost_basis,
        pricing_version: eval.pricing_version,
    }
}

pub(crate) fn classify_tool_kind(tool_name: &str) -> ActivityKind {
    let lower = tool_name.to_ascii_lowercase();
    if lower.contains("agent") || lower.contains("task") {
        ActivityKind::Subagent
    } else {
        ActivityKind::ToolStart
    }
}

pub(crate) fn extract_tool_detail(input: Option<&Value>) -> String {
    let Some(obj) = input.and_then(Value::as_object) else {
        return String::new();
    };
    for key in [
        "file_path",
        "path",
        "Path",
        "command",
        "CommandLine",
        "description",
        "toolSummary",
        "pattern",
    ] {
        if let Some(val) = obj.get(key).and_then(Value::as_str)
            && val != "[REDACTED]"
            && !val.trim().is_empty()
        {
            return val.to_owned();
        }
    }
    String::new()
}

pub(crate) fn fallback_id_from_path(path: &str) -> &str {
    path.rsplit(['/', '\\'])
        .next()
        .and_then(|name| {
            let name = name.strip_suffix(".zst").unwrap_or(name);
            name.strip_suffix(".jsonl")
                .or_else(|| name.strip_suffix(".json"))
        })
        .unwrap_or("unknown")
}

/// Converts the limits file written by `noyce statusline` into exact account-wide quota rows.
///
/// Claude reports `rate_limits.{five_hour,seven_day}.{used_percentage,resets_at}` (epoch seconds)
/// for Pro/Max plans; absent windows stay absent rather than becoming zero.
#[must_use]
pub fn parse_status_limits(bytes: &[u8]) -> Vec<QuotaSnapshot> {
    let Ok(value) = serde_json::from_slice::<Value>(bytes) else {
        return Vec::new();
    };
    // A status line integrated in a WSL distro tags its readings; anything else is the host.
    let origin = value
        .get("origin")
        .and_then(Value::as_str)
        .filter(|o| noyce_core::wsl::valid_origin(o))
        .unwrap_or_default()
        .to_owned();
    let Some(observed_at) = value
        .get("observed_at")
        .and_then(Value::as_str)
        .and_then(|at| DateTime::parse_from_rfc3339(at).ok())
        .map(|at| at.with_timezone(&Utc))
    else {
        return Vec::new();
    };
    [
        ("five_hour", QuotaWindow::FiveHour),
        ("seven_day", QuotaWindow::Weekly),
    ]
    .into_iter()
    .filter_map(|(key, window)| {
        let limit = value.get("rate_limits")?.get(key)?;
        let used_pct = limit.get("used_percentage")?.as_f64()?;
        Some(QuotaSnapshot {
            provider: AgentId::ClaudeCode.as_str().to_owned(),
            limit_id: "claude".to_owned(),
            window,
            used_pct: used_pct.clamp(0.0, 100.0),
            resets_at: limit
                .get("resets_at")
                .and_then(Value::as_i64)
                .and_then(|at| DateTime::from_timestamp(at, 0)),
            plan: None,
            basis: TrustLevel::Exact,
            observed_at,
            origin: origin.clone(),
        })
    })
    .collect()
}

/// Converts Anthropic's OAuth usage response into exact account-wide quota rows.
///
/// Windows: `five_hour`, `seven_day` and per-model weeklies (`seven_day_opus`, `seven_day_sonnet`),
/// each `{utilization: 0..=100, resets_at: RFC3339}`. Null or missing windows stay absent.
#[must_use]
pub fn parse_oauth_usage(value: &Value, observed_at: DateTime<Utc>) -> Vec<QuotaSnapshot> {
    [
        ("five_hour", "claude", QuotaWindow::FiveHour),
        ("seven_day", "claude", QuotaWindow::Weekly),
        ("seven_day_opus", "opus", QuotaWindow::Weekly),
        ("seven_day_sonnet", "sonnet", QuotaWindow::Weekly),
    ]
    .into_iter()
    .filter_map(|(key, limit_id, window)| {
        let limit = value.get(key)?;
        Some(QuotaSnapshot {
            provider: AgentId::ClaudeCode.as_str().to_owned(),
            limit_id: limit_id.to_owned(),
            window,
            used_pct: limit.get("utilization")?.as_f64()?.clamp(0.0, 100.0),
            resets_at: limit
                .get("resets_at")
                .and_then(Value::as_str)
                .and_then(|at| DateTime::parse_from_rfc3339(at).ok())
                .map(|at| at.with_timezone(&Utc)),
            plan: None,
            basis: TrustLevel::Exact,
            observed_at,
            origin: String::new(),
        })
    })
    .collect()
}

fn handle_claude_error_or_rate_limit(
    obj: &serde_json::Map<String, Value>,
    sess: &mut Session,
    session_id: &str,
    ts: DateTime<Utc>,
    batch: &mut ParsedBatch,
) {
    let record_type = obj.get("type").and_then(Value::as_str);
    if record_type == Some("rate_limit_event") {
        if let Some(info) = obj.get("rate_limit_info").and_then(Value::as_object) {
            record_claude_rate_limit(info, sess, session_id, ts, batch);
        }
        return;
    }

    if record_type == Some("result") && obj.get("is_error").and_then(Value::as_bool) == Some(true) {
        let result_text = obj.get("result").and_then(Value::as_str).unwrap_or("");
        let is_limit = crate::text_mentions_rate_limit(result_text);
        emit_claude_error(
            sess,
            session_id,
            ts,
            batch,
            is_limit,
            None,
            Some(result_text),
        );
        return;
    }

    if obj.get("isApiErrorMessage").and_then(Value::as_bool) != Some(true) {
        return;
    }

    let status = obj.get("apiErrorStatus").and_then(Value::as_u64);
    let err_kind = obj.get("error").and_then(Value::as_str);
    let api_err = obj.get("apiError").and_then(Value::as_str);
    let limit_info = obj
        .get("quotaLimits")
        .and_then(Value::as_object)
        .or_else(|| {
            obj.get("apiErrorParams")
                .and_then(|p| p.get("rate_limit_info"))
                .and_then(Value::as_object)
        });
    let rejected_limit = limit_info
        .is_some_and(|info| info.get("status").and_then(Value::as_str) == Some("rejected"));
    let is_limit = status == Some(429)
        || rejected_limit
        || err_kind == Some("rate_limit")
        || err_kind.is_some_and(crate::text_mentions_rate_limit)
        || api_err.is_some_and(crate::text_mentions_rate_limit);

    if is_limit {
        if let Some(info) = limit_info
            && record_claude_rate_limit(info, sess, session_id, ts, batch)
        {
            return;
        }
        emit_claude_error(sess, session_id, ts, batch, true, status, err_kind);
    } else {
        emit_claude_error(
            sess,
            session_id,
            ts,
            batch,
            false,
            status,
            err_kind.or(api_err),
        );
    }
}

fn record_claude_rate_limit(
    info: &serde_json::Map<String, Value>,
    sess: &mut Session,
    session_id: &str,
    ts: DateTime<Utc>,
    batch: &mut ParsedBatch,
) -> bool {
    if info.get("status").and_then(Value::as_str) != Some("rejected") {
        return false;
    }
    let window = match info.get("rateLimitType").and_then(Value::as_str) {
        Some(kind) if kind.contains("seven_day") || kind.contains("weekly") => QuotaWindow::Weekly,
        _ => QuotaWindow::FiveHour,
    };
    let resets_at = info
        .get("resetsAt")
        .and_then(Value::as_i64)
        .and_then(|sec| DateTime::from_timestamp(sec, 0));
    batch.quota_snapshots.push(QuotaSnapshot {
        provider: AgentId::ClaudeCode.as_str().to_owned(),
        limit_id: "claude".to_owned(),
        window,
        used_pct: 100.0,
        resets_at,
        plan: None,
        basis: TrustLevel::Exact,
        observed_at: ts,
        origin: String::new(),
    });
    emit_claude_error(sess, session_id, ts, batch, true, Some(429), None);
    true
}

fn emit_claude_error(
    sess: &mut Session,
    session_id: &str,
    ts: DateTime<Utc>,
    batch: &mut ParsedBatch,
    is_limit: bool,
    status: Option<u64>,
    hint: Option<&str>,
) {
    sess.state = SessionState::Error;
    let kind = if is_limit {
        ActivityKind::RateLimited
    } else {
        ActivityKind::Error
    };
    let friendly = if is_limit {
        "Claude usage limit reached"
    } else {
        match (status, hint) {
            (Some(401), _) | (_, Some("authentication_failed")) => {
                "Authentication failed; run claude auth login"
            }
            (Some(403), _) | (_, Some("billing_error")) => {
                "Billing or permission error; check Claude account"
            }
            (Some(404), _) | (_, Some("model_not_found")) => "Requested model unavailable",
            (Some(529), _) => "Anthropic API overloaded; retry shortly",
            (Some(500..=599), _) | (_, Some("server_error")) => "Anthropic API server error",
            _ => "Claude API error",
        }
    };
    let label = if is_limit { "rate_limit" } else { "api_error" };
    batch.activity_events.push(ActivityEvent {
        session_id: session_id.to_owned(),
        timestamp: ts,
        kind,
        tool_name: None,
        summary_redacted: Some(redact_summary(label, friendly)),
        duration_ms: None,
    });
}

/// The words of a message typed mid-turn. Claude Code writes the prompt either as a string or,
/// in newer versions and whenever an image is attached, as content blocks; images become a
/// short marker so the message is never dropped.
fn queued_prompt_text(prompt: &Value) -> Option<String> {
    if let Some(text) = prompt.as_str() {
        return Some(text.to_owned());
    }
    let blocks = prompt.as_array()?;
    let images = blocks
        .iter()
        .filter(|b| b.get("type").and_then(Value::as_str) == Some("image"))
        .count();
    let mut text = blocks
        .iter()
        .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
        .filter_map(|b| b.get("text").and_then(Value::as_str))
        .collect::<Vec<_>>()
        .join("\n");
    if images > 0 {
        let marker = if images == 1 {
            "[1 image]".to_owned()
        } else {
            format!("[{images} images]")
        };
        text = if text.trim().is_empty() {
            marker
        } else {
            format!("{text}\n{marker}")
        };
    }
    Some(text)
}

/// Whether a `queued_command` is a message for the agent rather than a task notification: a
/// person's mid-turn prompt, or (in a subagent's own log) a follow-up its lead chat sent it,
/// recorded without a mode as from the `coordinator` or forwarded `unclassified` (seen in 2.1.353).
fn is_message_to_agent(line: &serde_json::Map<String, Value>, queued: &Value) -> bool {
    let mode = queued.get("commandMode").and_then(Value::as_str);
    match queued.pointer("/origin/kind").and_then(Value::as_str) {
        Some("human") => mode == Some("prompt"),
        Some("coordinator" | "unclassified") => {
            line.get("isSidechain").and_then(Value::as_bool) == Some(true)
                && mode.is_none_or(|m| m == "prompt")
        }
        _ => false,
    }
}

/// What is new in a user line after mid-turn prompts already shown from `queued_command`
/// rows. When the person interrupts a turn (Noyce's Send now does), Claude Code puts the
/// prompts queued in it back and submits them again as one user line, run together with no
/// separator ("yea do thisokay so i tried"), so each would otherwise show twice.
fn without_requeued(text: &str, queued: &[String]) -> String {
    let mut rest = text.trim_start();
    let mut matched = false;
    for prompt in queued {
        let prompt = prompt.trim();
        if prompt.is_empty() {
            continue;
        }
        if let Some(after) = rest.strip_prefix(prompt) {
            rest = after.trim_start();
            matched = true;
        }
    }
    if matched {
        rest.trim_end().to_owned()
    } else {
        text.to_owned()
    }
}

/// The model ID from Claude Code's `/model` output, such as "Set model to `Opus 5.5`"
/// (`claude-opus-5-5`). Names without a family and version, like "Default", give `None`.
fn switched_model(output: &str) -> Option<String> {
    let name = output.trim().strip_prefix("Set model to ")?;
    let name = name.trim_start_matches('`');
    let name = name.split(['`', '(']).next()?.trim();
    let name = name.split(" and ").next()?.trim();
    let (family, version) = name.split_once(' ')?;
    let family_ok = !family.is_empty() && family.chars().all(|c| c.is_ascii_alphabetic());
    let version_ok = !version.is_empty()
        && version.chars().all(|c| c.is_ascii_digit() || c == '.')
        && version.starts_with(|c: char| c.is_ascii_digit());
    (family_ok && version_ok).then(|| {
        format!(
            "claude-{}-{}",
            family.to_ascii_lowercase(),
            version.replace('.', "-")
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FileCtx, SourceAdapter};

    #[test]
    fn a_chat_fills_up_to_where_claude_code_compacts_it() {
        for (model, cached, window) in [
            ("claude-opus-5-6", 367_000, 400_000),
            ("claude-fable-5-2", 1_000, 400_000),
            ("claude-opus-4-6", 150_000, 200_000),
            // Past the usual point, so this chat runs with the whole window.
            ("claude-opus-5-6", 700_000, 1_000_000),
            ("claude-opus-4-6", 300_000, 1_000_000),
        ] {
            let line = format!(
                r#"{{"type":"assistant","uuid":"a1","timestamp":"2026-12-20T10:00:00.000Z","cwd":"/repo","sessionId":"s1","requestId":"r1","message":{{"id":"m1","role":"assistant","model":"{model}","content":[{{"type":"text","text":"ok"}}],"usage":{{"input_tokens":10,"output_tokens":5,"cache_read_input_tokens":{cached}}}}}}}"#
            );
            let batch =
                ClaudeAdapter::new().parse(&FileCtx::default(), format!("{line}\n").as_bytes());
            assert_eq!(batch.usage_records.len(), 1);
            assert_eq!(
                batch.usage_records[0].context_window,
                Some(window),
                "{model} at {cached}"
            );
        }
    }

    #[test]
    fn local_slash_command_entries_do_not_leave_session_stuck_in_thinking() {
        let mut adapter = ClaudeAdapter::new();
        let jsonl = concat!(
            "{\"type\":\"mode\",\"mode\":\"normal\",\"sessionId\":\"41d9e154-8329-4c19-be76-f7f0ca88fa01\"}\n",
            "{\"parentUuid\":null,\"isSidechain\":false,\"type\":\"user\",\"message\":{\"role\":\"user\",\"content\":\"<local-command-caveat>The command below was run directly in Claude Code.</local-command-caveat>\"},\"isMeta\":true,\"uuid\":\"u1\",\"timestamp\":\"2026-11-14T17:37:06.614Z\",\"cwd\":\"C:\\\\repo\",\"sessionId\":\"41d9e154-8329-4c19-be76-f7f0ca88fa01\"}\n",
            "{\"parentUuid\":\"u1\",\"isSidechain\":false,\"type\":\"user\",\"message\":{\"role\":\"user\",\"content\":\"<command-name>/model</command-name>\\n            <command-message>model</command-message>\\n            <command-args>sonnet</command-args>\"},\"uuid\":\"u2\",\"timestamp\":\"2026-11-14T17:37:06.614Z\",\"cwd\":\"C:\\\\repo\",\"sessionId\":\"41d9e154-8329-4c19-be76-f7f0ca88fa01\"}\n",
            "{\"parentUuid\":\"u2\",\"isSidechain\":false,\"type\":\"user\",\"message\":{\"role\":\"user\",\"content\":\"<local-command-stdout>Set model to `Sonnet 5.5` and saved as your default for new sessions</local-command-stdout>\"},\"uuid\":\"u3\",\"timestamp\":\"2026-11-14T17:37:06.614Z\",\"cwd\":\"C:\\\\repo\",\"sessionId\":\"41d9e154-8329-4c19-be76-f7f0ca88fa01\"}\n"
        );
        let batch = adapter.parse(&FileCtx::default(), jsonl.as_bytes());
        let session = batch
            .sessions
            .iter()
            .find(|s| s.id == "claude-code:41d9e154-8329-4c19-be76-f7f0ca88fa01")
            .expect("session");
        assert_eq!(session.state, SessionState::Idle);
        // The chat shows the new model at once, not after the next reply.
        assert_eq!(session.model.as_deref(), Some("claude-sonnet-5-5"));
    }

    #[test]
    fn model_switch_names_map_to_model_ids() {
        assert_eq!(
            switched_model("Set model to `Opus 5.5` and saved as your default").as_deref(),
            Some("claude-opus-5-5")
        );
        assert_eq!(
            switched_model("Set model to Haiku 5.5").as_deref(),
            Some("claude-haiku-5-5")
        );
        assert_eq!(
            switched_model("Set model to `Opus 5.5 (1M context)`").as_deref(),
            Some("claude-opus-5-5")
        );
        assert_eq!(switched_model("Set model to `Default (recommended)`"), None);
        assert_eq!(switched_model("Kept model as Opus 5.5"), None);
    }

    #[test]
    fn timeless_bookkeeping_never_marks_a_running_turn_idle() {
        // Claude Code 2.1.240 writes these around a prompt, without a timestamp.
        let sid = "b07850c0-aa90-4c5e-995b-5960c20815c2";
        let mut adapter = ClaudeAdapter::new();
        let opening = format!(
            "{{\"type\":\"mode\",\"mode\":\"normal\",\"sessionId\":\"{sid}\"}}\n{{\"type\":\"permission-mode\",\"permissionMode\":\"dontAsk\",\"sessionId\":\"{sid}\"}}\n"
        );
        assert!(
            adapter
                .parse(&FileCtx::default(), opening.as_bytes())
                .sessions
                .is_empty()
        );
        let prompt = format!(
            "{{\"type\":\"user\",\"message\":{{\"role\":\"user\",\"content\":\"Search the web\"}},\"uuid\":\"u1\",\"timestamp\":\"2026-12-04T21:29:32.355Z\",\"cwd\":\"C:\\\\repo\",\"sessionId\":\"{sid}\"}}\n"
        );
        let started = adapter.parse(&FileCtx::default(), prompt.as_bytes());
        assert_eq!(started.sessions[0].state, SessionState::Thinking);
        let bookkeeping = format!(
            "{{\"type\":\"ai-title\",\"aiTitle\":\"Rust version\",\"sessionId\":\"{sid}\"}}\n{{\"type\":\"last-prompt\",\"lastPrompt\":\"Search the web\",\"leafUuid\":\"u1\",\"sessionId\":\"{sid}\"}}\n"
        );
        let later = adapter.parse(&FileCtx::default(), bookkeeping.as_bytes());
        assert!(
            later.sessions.is_empty(),
            "a chunk of bookkeeping leaves the session as the prompt left it"
        );
    }

    /// Seen in 2.1.358: while a command runs or Claude thinks, the newest line can be a timed one
    /// that says nothing about the turn. Read alone it made the session idle: a task was ended in
    /// the middle, and the person was told that a turn had finished.
    #[test]
    fn a_timed_line_in_the_middle_of_a_turn_leaves_the_session_working() {
        let line = |rest: &str| {
            format!(
                "{{{rest},\"timestamp\":\"2026-12-24T03:58:16.191Z\",\"sessionId\":\"mid-turn\"}}\n"
            )
        };
        for (rest, state) in [
            (
                r#""type":"call-started","toolUseId":"t1","name":"Bash""#,
                None,
            ),
            (r#""type":"api-request","agentId":"a1""#, None),
            (r#""type":"pr-link","prNumber":1"#, None),
            (r#""type":"queue-operation","operation":"enqueue""#, None),
            (
                r#""type":"attachment","attachment":{"type":"hook_success","content":""}"#,
                None,
            ),
            (
                r#""type":"attachment","attachment":{"type":"queued_command","commandMode":"prompt","prompt":"Also the docs"}"#,
                Some(SessionState::Thinking),
            ),
            (
                r#""type":"system","subtype":"api_error","retryAttempt":1,"maxRetries":9"#,
                Some(SessionState::Thinking),
            ),
            (
                r#""type":"system","subtype":"compact_boundary","compactMetadata":{"trigger":"auto"}"#,
                Some(SessionState::Thinking),
            ),
            (
                r#""type":"system","subtype":"compact_boundary","compactMetadata":{"trigger":"manual"}"#,
                Some(SessionState::Idle),
            ),
            (
                r#""type":"system","subtype":"turn_duration","durationMs":5"#,
                Some(SessionState::Idle),
            ),
        ] {
            let batch = ClaudeAdapter::new().parse(&FileCtx::default(), line(rest).as_bytes());
            assert_eq!(batch.sessions.first().map(|it| it.state), state, "{rest}");
        }
    }

    /// Issue: Claude Code compacts a chat that is left alone, and the chat then said Working for
    /// good: every message to it waited for the end of a turn that never ran. The same notice also
    /// comes inside a turn, when Claude uses such a summary for the message it just got.
    #[test]
    fn a_chat_compacted_while_idle_stays_idle() {
        let bytes = include_bytes!("../../../fixtures/claude-code/v2.1.358/idle-compaction.jsonl");
        let lines: Vec<&[u8]> = bytes.split_inclusive(|byte| *byte == b'\n').collect();
        let states = |chunks: &[std::ops::Range<usize>]| -> Vec<_> {
            let mut adapter = ClaudeAdapter::new();
            let read = chunks.iter().map(|chunk| {
                let batch = adapter.parse(&FileCtx::default(), &lines[chunk.clone()].concat());
                batch.sessions[0].state
            });
            read.collect()
        };
        let (idle, thinking) = (SessionState::Idle, SessionState::Thinking);
        // The turn, the compaction while idle, a message, and the compaction in its turn.
        assert_eq!(
            states(&[0..3, 3..7, 7..8, 8..12]),
            [idle, idle, thinking, thinking]
        );
        assert_eq!(states(&[0..7, 7..12]), [idle, thinking]);
        // The notice alone, when a read ended just before it.
        assert_eq!(states(&[0..6, 6..7, 7..11, 11..12])[1], idle);
        assert_eq!(states(&[0..6, 6..7, 7..11, 11..12])[3], thinking);
    }

    /// Issue: a subagent that handed its report back stayed "Working · Using SubagentHandback"
    /// and its parent kept "1 subagent running". The hand-back is the subagent's last act.
    #[test]
    fn a_subagent_that_hands_back_its_report_is_finished() {
        let bytes =
            include_bytes!("../../../fixtures/claude-code/v2.1.353/subagent-handback.jsonl");
        let lines: Vec<&[u8]> = bytes.split_inclusive(|byte| *byte == b'\n').collect();
        // With the hand-back's result line, without it (not written yet), and read as a live
        // tail in two chunks.
        for chunks in [
            vec![lines.concat()],
            vec![lines[..lines.len() - 1].concat()],
            vec![lines[..4].concat(), lines[4..].concat()],
        ] {
            let mut adapter = ClaudeAdapter::new();
            let mut state = None;
            for chunk in chunks {
                let batch = adapter.parse(&FileCtx::default(), &chunk);
                state = Some(batch.sessions[0].state);
            }
            assert_eq!(state, Some(SessionState::Idle));
        }
    }

    /// Issue: Claude Code launched background agents (`run_in_background`), ended its turn and
    /// waited at its prompt ("Waiting for N background agents to finish"), yet the chat said
    /// Working. The async launch result and the turn end leave the parent idle.
    #[test]
    fn a_turn_that_ends_while_background_agents_run_is_idle() {
        let bytes = include_bytes!(
            "../../../fixtures/claude-code/v2.1.353/background-agents-turn-end.jsonl"
        );
        let batch = ClaudeAdapter::new().parse(&FileCtx::default(), bytes);
        assert_eq!(batch.sessions[0].state, SessionState::Idle);
        assert!(
            batch
                .activity_events
                .iter()
                .any(|event| event.tool_name.as_deref() == Some("Agent"))
        );
    }

    /// Issue: after an interrupt, each mid-turn prompt showed twice, and the second copy
    /// ran the prompts together ("yea do thisokay so i tried...").
    #[test]
    fn prompts_requeued_after_an_interrupt_show_once_each() {
        let batch = ClaudeAdapter::new().parse(
            &FileCtx::default(),
            include_bytes!("../../../fixtures/claude-code/v2.1.325/requeued-after-interrupt.jsonl"),
        );
        let typed: Vec<_> = batch
            .chat_events
            .iter()
            .filter(|e| e.role == ChatRole::User)
            .map(|e| e.content.as_str())
            .collect();
        assert_eq!(
            typed,
            [
                "Fix the failing build.",
                "yea do this",
                "okay so i tried it and it still fails",
                "Now run the tests."
            ]
        );
    }

    #[test]
    fn a_requeued_line_keeps_what_was_typed_after_the_queued_prompts() {
        let queued = ["first".to_owned(), "second".to_owned()];
        assert_eq!(without_requeued("firstsecond", &queued), "");
        assert_eq!(without_requeued("first\nsecond\nthird", &queued), "third");
        assert_eq!(
            without_requeued("something else", &queued),
            "something else"
        );
        assert_eq!(without_requeued("first", &[]), "first");
    }

    #[test]
    fn mid_turn_prompts_in_block_form_reach_the_chat() {
        let mut adapter = ClaudeAdapter::new();
        let sid = "41d9e154-8329-4c19-be76-f7f0ca88fa02";
        let line = |uuid: &str, prompt: &str| {
            format!(
                "{{\"type\":\"attachment\",\"attachment\":{{\"type\":\"queued_command\",\"prompt\":{prompt},\"commandMode\":\"prompt\",\"origin\":{{\"kind\":\"human\"}}}},\"uuid\":\"{uuid}\",\"timestamp\":\"2026-12-02T12:31:10.181Z\",\"cwd\":\"C:\\\\repo\",\"sessionId\":\"{sid}\"}}\n"
            )
        };
        let jsonl = [
            line("a1", "\"plain string\""),
            line("a2", "[{\"type\":\"text\",\"text\":\"use tokens wisely\"}]"),
            line("a3", "[{\"type\":\"image\",\"source\":{\"type\":\"base64\",\"data\":\"AA\"}},{\"type\":\"text\",\"text\":\"see this\"}]"),
        ]
        .concat();
        let batch = adapter.parse(&FileCtx::default(), jsonl.as_bytes());
        let texts: Vec<_> = batch
            .chat_events
            .iter()
            .filter(|e| e.role == ChatRole::User)
            .map(|e| e.content.as_str())
            .collect();
        assert_eq!(
            texts,
            ["plain string", "use tokens wisely", "see this\n[1 image]"]
        );
    }

    #[test]
    fn a_subagent_shows_the_follow_ups_its_lead_sent() {
        let mut adapter = ClaudeAdapter::new();
        let sid = "41d9e154-8329-4c19-be76-f7f0ca88fa02";
        let line = |uuid: &str, sidechain: bool, kind: &str, mode: &str, prompt: &str| {
            format!(
                "{{\"type\":\"attachment\",\"isSidechain\":{sidechain},\"attachment\":{{\"type\":\"queued_command\",\"prompt\":\"{prompt}\",{mode}\"origin\":{{\"kind\":\"{kind}\"}}}},\"uuid\":\"{uuid}\",\"timestamp\":\"2026-12-19T16:44:10.181Z\",\"cwd\":\"/repo\",\"sessionId\":\"{sid}\"}}\n"
            )
        };
        let jsonl = [
            line(
                "b1",
                true,
                "coordinator",
                "",
                "Added scope: redesign the page",
            ),
            line("b2", true, "unclassified", "", "make it less overwhelming"),
            line(
                "b3",
                true,
                "task",
                "\"commandMode\":\"task-notification\",",
                "task finished",
            ),
            line("b4", false, "coordinator", "", "not a subagent log"),
        ]
        .concat();
        let batch = adapter.parse(&FileCtx::default(), jsonl.as_bytes());
        let texts: Vec<_> = batch
            .chat_events
            .iter()
            .filter(|e| e.role == ChatRole::User)
            .map(|e| e.content.as_str())
            .collect();
        assert_eq!(
            texts,
            [
                "Added scope: redesign the page",
                "make it less overwhelming"
            ]
        );
    }
}

//! Google Antigravity (`~/.gemini/antigravity/brain/<id>/.system_generated/logs/transcript.jsonl`)
//! log adapter (`SPEC §2.1`, `§3.5`, `§3.9`).
//!
//! Tracks `PLANNER_RESPONSE` token usage and extracts active model transitions
//! from `<USER_SETTINGS_CHANGE>` tags inside `USER_INPUT` steps.

use crate::steps::{CallResult, CallSite, Steps, number_after, step_from_call};
use crate::{
    FileCtx, FileKind, ParsedBatch, SourceAdapter,
    claude::{classify_tool_kind, extract_tool_detail},
};
use chrono::{DateTime, Utc};
use noyce_core::{
    ActivityEvent, ActivityKind, AgentId, ChatEvent, ChatRole, Project, QuotaSnapshot, QuotaWindow,
    Session, SessionState, Surface, TrustLevel, UsageRecord,
    pricing::{TokenBreakdown, calculate_cost},
    redact::redact_summary,
};
use serde_json::Value;
use std::collections::HashSet;

/// Stateful parser for an Antigravity `transcript.jsonl` conversation log.
#[derive(Debug, Default)]
pub struct AntigravityAdapter {
    seen_dedup_keys: HashSet<String>,
    active_model: Option<String>,
    parent_session_id: Option<String>,
    /// The parent's conversation id, the `sender=` of the messages it sends this subagent.
    parent_conversation: Option<String>,
    subagent_title: Option<String>,
    usage_from_trajectory: bool,
    steps: Steps,
}

impl AntigravityAdapter {
    /// Creates a new Antigravity adapter instance.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Leaves token usage to the conversation's trajectory database ([`generation_usage`]).
    ///
    /// IDE 1.x transcripts carry no token fields, and the trajectory holds one record per model
    /// call, so it is the single usage source for any conversation that has one.
    #[must_use]
    pub fn with_usage_from_trajectory(mut self, enabled: bool) -> Self {
        self.usage_from_trajectory = enabled;
        self
    }
}

/// Where an Antigravity data directory (`~/.gemini/<dir>`) belongs.
///
/// `antigravity-cli` is the `agy` CLI, `antigravity-ide` the IDE 1.x (editor and Agent Manager),
/// and `antigravity` the standalone Antigravity 2.0 app (it also holds copies of conversations the
/// IDE migrated, so a conversation id found in more than one directory has one owner, see
/// [`owner_surface`]).
#[must_use]
pub fn surface_of_path(path: &str) -> Surface {
    let normalized = path.replace('\\', "/");
    let mut parts = normalized.split('/');
    if parts.clone().any(|part| part == "antigravity-cli") {
        Surface::Cli
    } else if parts.any(|part| part == "antigravity-ide") {
        Surface::Ide
    } else {
        Surface::DesktopApp
    }
}

/// The surface that owns a conversation seen in the given surfaces' data directories: CLI first,
/// then IDE, then the 2.0 app.
#[must_use]
pub fn owner_surface(seen: impl IntoIterator<Item = Surface>) -> Option<Surface> {
    let seen: Vec<Surface> = seen.into_iter().collect();
    [Surface::Cli, Surface::Ide, Surface::DesktopApp]
        .into_iter()
        .find(|surface| seen.contains(surface))
}

impl SourceAdapter for AntigravityAdapter {
    fn agent_id(&self) -> AgentId {
        AgentId::Antigravity
    }

    fn file_kind(&self) -> FileKind {
        FileKind::AppendOnlyJsonl
    }

    fn parse(&mut self, ctx: &FileCtx, chunk: &[u8]) -> ParsedBatch {
        let mut batch = ParsedBatch::default();
        let text = String::from_utf8_lossy(chunk);
        let conv_id = extract_conversation_id(&ctx.source_path);
        let session_id = Session::compose_id(AgentId::Antigravity, conv_id);
        let cwd = ctx.fallback_cwd.as_deref().unwrap_or("/unknown");
        let project = Project::from_origin(None, cwd, None);
        // A workspace the application recorded wins over folders a tool call happened to touch.
        let mut workspace_known = !project.is_unassigned();
        batch.projects.push(project.clone());

        if self.active_model.is_none() {
            self.active_model.clone_from(&ctx.fallback_model);
        }

        let mut current_session: Option<Session> = None;
        self.steps.resume(&ctx.open_steps);

        for raw_line in text.lines() {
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

            let logged_at = obj
                .get("created_at")
                .and_then(Value::as_str)
                .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                .map(|dt| dt.with_timezone(&Utc));
            let ts = logged_at.unwrap_or_else(Utc::now);

            let step_idx = obj.get("step_index").and_then(Value::as_u64).unwrap_or(0);
            let step_type = obj.get("type").and_then(Value::as_str).unwrap_or("");
            let source = obj.get("source").and_then(Value::as_str).unwrap_or("");
            let site = CallSite {
                session_id: &session_id,
                call_id: "",
                turn_index: i64::try_from(step_idx).unwrap_or(i64::MAX),
                at: ts,
                cwd: ctx.fallback_cwd.as_deref(),
            };
            // Only calls with a time: read again, one without would look new.
            if logged_at.is_some() {
                record_steps(&mut self.steps, site, conv_id, obj, &mut batch);
            }
            if let Some(raw_content) = obj.get("content").and_then(Value::as_str) {
                // Only a child's opening system message names its parent; later sender=
                // messages in a parent are replies from the subagents it created.
                if self.parent_session_id.is_none()
                    && step_idx == 0
                    && (source == "SYSTEM" || step_type == "SYSTEM_MESSAGE")
                    && let Some(pos) = raw_content.find("sender=")
                {
                    let after = &raw_content[pos + 7..];
                    let sender: String = after
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
                        .collect();
                    if sender.len() >= 32 && sender != conv_id {
                        self.parent_session_id =
                            Some(Session::compose_id(AgentId::Antigravity, &sender));
                        self.parent_conversation = Some(sender);
                        if self.subagent_title.is_none() {
                            self.subagent_title = Some("Subagent".to_owned());
                        }
                    }
                }
                let clean = if step_type == "USER_INPUT" {
                    // Attached images are files Antigravity keeps; only a marker per image here.
                    let images = obj
                        .get("media")
                        .and_then(Value::as_array)
                        .map_or(0, |media| {
                            media
                                .iter()
                                .filter(|m| {
                                    m.get("mime_type")
                                        .and_then(Value::as_str)
                                        .is_some_and(|t| t.starts_with("image/"))
                                })
                                .count()
                        });
                    let prompt = extract_antigravity_user_prompt(raw_content).unwrap_or_default();
                    Some(noyce_core::chat_meta::with_image_markers(prompt, images))
                        .filter(|t| !t.is_empty())
                        .map(|t| (ChatRole::User, t))
                } else if step_type == "SYSTEM_MESSAGE" {
                    // The task and follow-ups the parent sent this subagent; its own background
                    // tasks and system notices are not messages to it.
                    self.parent_conversation
                        .as_deref()
                        .and_then(|parent| message_from_lead(raw_content, parent))
                        .map(|t| (ChatRole::User, t))
                } else if source == "MODEL" && matches!(step_type, "GENERIC" | "PLANNER_RESPONSE") {
                    if is_antigravity_tool_output(raw_content) {
                        None
                    } else {
                        let trimmed = raw_content.trim();
                        if trimmed.is_empty() {
                            None
                        } else {
                            Some((ChatRole::Assistant, trimmed.to_owned()))
                        }
                    }
                } else {
                    None
                };

                if let Some((role, content)) = clean {
                    batch.chat_events.push(ChatEvent {
                        event_id: format!("{session_id}:{step_idx}"),
                        session_id: session_id.clone(),
                        turn_index: i64::try_from(step_idx).unwrap_or(i64::MAX),
                        role,
                        content,
                        tool_name: None,
                        status: None,
                        created_at: ts,
                    });
                }
            }

            // Its thinking, the tools it called and the screenshots its tools returned, one step
            // each (a planner step often has no text at all, only these).
            if source == "MODEL" {
                let offset = i64::try_from(step_idx).unwrap_or(i64::MAX);
                if step_type == "PLANNER_RESPONSE" {
                    if let Some(thought) = obj.get("thinking").and_then(Value::as_str)
                        && !thought.trim().is_empty()
                    {
                        batch.chat_events.push(crate::activity::thought_event(
                            &session_id,
                            &format!("{step_idx}:th"),
                            offset,
                            thought,
                            ts,
                        ));
                    }
                    for (index, call) in obj
                        .get("tool_calls")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .enumerate()
                    {
                        let name = call.get("name").and_then(Value::as_str).unwrap_or("tool");
                        let summary = call
                            .get("args")
                            .map(crate::activity::summarize_arguments)
                            .unwrap_or_default();
                        batch.chat_events.push(crate::activity::tool_event(
                            &session_id,
                            &format!("{step_idx}:t{index}"),
                            offset,
                            name,
                            &summary,
                            ts,
                        ));
                    }
                } else if step_type == "GENERIC" {
                    let images = obj
                        .get("media")
                        .and_then(Value::as_array)
                        .map_or(0, |media| {
                            media
                                .iter()
                                .filter(|m| {
                                    m.get("mime_type")
                                        .and_then(Value::as_str)
                                        .is_some_and(|t| t.starts_with("image/"))
                                })
                                .count()
                        });
                    if images > 0 {
                        batch.chat_events.push(crate::activity::image_event(
                            &session_id,
                            &format!("{step_idx}:img"),
                            offset,
                            images,
                            ts,
                        ));
                    }
                }
            }

            let sess = current_session.get_or_insert_with(|| Session {
                id: session_id.clone(),
                agent: AgentId::Antigravity,
                surface: surface_of_path(&ctx.source_path),
                project_id: project.id.clone(),
                parent_session_id: self.parent_session_id.clone(),
                model: self.active_model.clone(),
                title: self.subagent_title.clone(),
                state: SessionState::Thinking,
                pid: None,
                started_at: ts,
                last_event_at: ts,
            });
            sess.last_event_at = ts;
            if self.parent_session_id.is_some() && sess.parent_session_id.is_none() {
                sess.parent_session_id.clone_from(&self.parent_session_id);
            }
            if self.subagent_title.is_some() && sess.title.is_none() {
                sess.title.clone_from(&self.subagent_title);
            }

            if step_type == "USER_INPUT" {
                sess.state = SessionState::Thinking;
                if let Some(content) = obj.get("content").and_then(Value::as_str) {
                    if let Some(new_model) = parse_model_selection_change(content) {
                        self.active_model = Some(new_model.clone());
                        sess.model = Some(new_model);
                        // Alone it starts no turn. The first message of a chat carries one too.
                        if extract_antigravity_user_prompt(content).is_none() {
                            sess.state = SessionState::Idle;
                        }
                    }
                    if let Some(ws) = extract_workspace_from_text(content) {
                        let proj = Project::from_origin(None, &ws, None);
                        workspace_known |= !proj.is_unassigned();
                        sess.project_id = proj.id.clone();
                        if !batch.projects.iter().any(|p| p.id == proj.id) {
                            batch.projects.push(proj);
                        }
                    }
                    if sess.title.is_none()
                        && self.parent_session_id.is_none()
                        && source != "SYSTEM"
                        && let Some(title) = extract_antigravity_user_prompt(content)
                            .as_deref()
                            .and_then(prompt_title)
                    {
                        // Only a first-seen title: the store keeps it write-once, so a later
                        // chunk's first prompt never replaces the conversation's opening goal.
                        sess.title = Some(title);
                    }
                }
            } else if step_type == "PLANNER_RESPONSE" {
                let has_tools = obj
                    .get("tool_calls")
                    .and_then(Value::as_array)
                    .is_some_and(|calls| !calls.is_empty());

                sess.state = if has_tools {
                    SessionState::Tool
                } else {
                    SessionState::Idle
                };

                let model = self
                    .active_model
                    .as_deref()
                    .or(ctx.fallback_model.as_deref())
                    .filter(|model| {
                        !model.trim().is_empty() && !model.contains("MODEL_PLACEHOLDER")
                    })
                    .unwrap_or("unknown");
                sess.model = (model != "unknown").then(|| model.to_owned());

                if let Some(calls) = obj.get("tool_calls").and_then(Value::as_array) {
                    for call in calls {
                        let name = call.get("name").and_then(Value::as_str).unwrap_or("tool");
                        let detail = extract_tool_detail(call.get("args"));
                        let summary = redact_summary(name, &detail);
                        let kind = classify_tool_kind(name);
                        let is_ask = name == "ask_question" || name.contains("approval");
                        sess.state = if is_ask {
                            SessionState::AwaitingApproval
                        } else {
                            SessionState::Tool
                        };
                        batch.activity_events.push(ActivityEvent {
                            session_id: session_id.clone(),
                            timestamp: ts,
                            kind: if is_ask {
                                ActivityKind::ApprovalWait
                            } else {
                                kind
                            },
                            tool_name: Some(name.to_owned()),
                            summary_redacted: Some(summary),
                            duration_ms: None,
                        });

                        if !workspace_known
                            && let Some(args) = call.get("args").and_then(Value::as_object)
                        {
                            for k in ["Path", "path", "file_path"] {
                                if let Some(p_str) = args.get(k).and_then(Value::as_str)
                                    && let Some(root) = find_repo_root_from_path(p_str)
                                {
                                    let proj = Project::from_origin(None, &root, None);
                                    sess.project_id = proj.id.clone();
                                    if !batch.projects.iter().any(|p| p.id == proj.id) {
                                        batch.projects.push(proj);
                                    }
                                    break;
                                }
                            }
                        }
                    }
                }

                let dedup_key = format!("{conv_id}:{step_idx}");
                if !self.usage_from_trajectory && self.seen_dedup_keys.insert(dedup_key.clone()) {
                    let input_tokens = obj.get("input_tokens").and_then(Value::as_u64).unwrap_or(0);
                    let cache_read = obj
                        .get("cache_read_tokens")
                        .and_then(Value::as_u64)
                        .unwrap_or(0);
                    let output_tokens = obj
                        .get("output_tokens")
                        .and_then(Value::as_u64)
                        .unwrap_or(0);

                    if input_tokens > 0 || output_tokens > 0 || cache_read > 0 {
                        let total_context = input_tokens.saturating_add(cache_read);
                        let breakdown = TokenBreakdown {
                            input_tokens,
                            output_tokens,
                            reasoning_tokens: 0,
                            cache_read_tokens: cache_read,
                            cache_write_5m_tokens: 0,
                            cache_write_1h_tokens: 0,
                        };
                        let eval = calculate_cost(model, &breakdown, ts);
                        batch.usage_records.push(UsageRecord {
                            dedup_key,
                            session_id: session_id.clone(),
                            timestamp: ts,
                            model: model.to_owned(),
                            input_tokens,
                            output_tokens,
                            reasoning_tokens: 0,
                            cache_read_tokens: cache_read,
                            cache_write_5m_tokens: 0,
                            cache_write_1h_tokens: 0,
                            context_tokens: total_context,
                            context_window: eval.context_window,
                            cost_usd: eval.cost_usd,
                            cache_savings_usd: eval.cache_savings_usd,
                            cost_basis: eval.cost_basis,
                            pricing_version: eval.pricing_version,
                        });
                    }
                }
            }

            // A cancelled or denied tool step resolves the open call (ACP cancel, app-server
            // interrupt); without this the session stays in `tool` until the next response.
            let step_status = obj.get("status").and_then(Value::as_str).unwrap_or("");
            if step_type != "USER_INPUT"
                && matches!(
                    sess.state,
                    SessionState::Tool | SessionState::AwaitingApproval
                )
                && [
                    "CANCELED",
                    "CANCELLED",
                    "DENIED",
                    "REJECTED",
                    "INTERRUPTED",
                    "ABORTED",
                ]
                .iter()
                .any(|resolved| step_status.eq_ignore_ascii_case(resolved))
            {
                sess.state = SessionState::Idle;
                batch.activity_events.push(ActivityEvent {
                    session_id: session_id.clone(),
                    timestamp: ts,
                    kind: ActivityKind::ToolEnd,
                    tool_name: None,
                    summary_redacted: None,
                    duration_ms: None,
                });
            }

            let is_error_step = obj
                .get("status")
                .and_then(Value::as_str)
                .is_some_and(|s| s.eq_ignore_ascii_case("error"))
                || step_type.eq_ignore_ascii_case("error")
                || obj.get("error").is_some();
            if is_error_step && step_mentions_resource_exhausted(obj) {
                sess.state = SessionState::Error;
                // The model that hit the limit scopes the quota cross-check in the store, which
                // alone knows the pools. No quota row is written here: this error does not say
                // which pool or window is spent.
                let model = self
                    .active_model
                    .as_deref()
                    .map(str::trim)
                    .filter(|m| !m.is_empty() && !m.contains("MODEL_PLACEHOLDER"))
                    .map(|m| m.chars().take(64).collect::<String>());
                batch.activity_events.push(ActivityEvent {
                    session_id: session_id.clone(),
                    timestamp: ts,
                    kind: ActivityKind::RateLimited,
                    tool_name: model,
                    summary_redacted: Some(redact_summary(
                        "rate_limit",
                        "Antigravity quota exhausted (RESOURCE_EXHAUSTED)",
                    )),
                    duration_ms: None,
                });
            }
        }

        if let Some(sess) = current_session {
            batch.sessions.push(sess);
        }
        batch
    }
}

/// Tool arguments as plain values. Some versions write each one as JSON inside a string
/// (`"CommandLine": "\"npm test\""`).
fn decoded_args(args: Option<&Value>) -> Value {
    let plain = |value: &Value| {
        let encoded = value.as_str().filter(|text| text.starts_with('"'));
        let inner = encoded.and_then(|text| serde_json::from_str::<String>(text).ok());
        inner.map_or_else(|| value.clone(), Value::String)
    };
    match args {
        Some(Value::Object(args)) => {
            Value::Object(args.iter().map(|(k, v)| (k.clone(), plain(v))).collect())
        }
        _ => Value::Null,
    }
}

/// Records a log step for the chat ledger. A planner step calls its tools in order and each result
/// is the next step of the log, so the call at `index` of step `n` ends in step `n + 1 + index`.
fn record_steps(
    steps: &mut Steps,
    site: CallSite<'_>,
    conversation: &str,
    obj: &serde_json::Map<String, Value>,
    batch: &mut ParsedBatch,
) {
    let field = |key: &str| obj.get(key).and_then(Value::as_str).unwrap_or("");
    let content = field("content");
    match field("type") {
        "PLANNER_RESPONSE" => {
            let calls = obj.get("tool_calls").and_then(Value::as_array);
            for (index, call) in (1_i64..).zip(calls.into_iter().flatten()) {
                let name = call.get("name").and_then(Value::as_str).unwrap_or("tool");
                let args = &decoded_args(call.get("args"));
                let site = CallSite {
                    call_id: &format!("{conversation}:{}", site.turn_index.saturating_add(index)),
                    cwd: args.get("Cwd").and_then(Value::as_str).or(site.cwd),
                    ..site
                };
                steps.start(step_from_call(site, name, args), batch);
            }
        }
        "USER_INPUT" => {}
        // `Task id "<conversation>/task-9" finished with result:` ends a background command.
        "SYSTEM_MESSAGE" => {
            if let Some((task, result)) = content
                .split_once("Task id \"")
                .and_then(|(_, rest)| rest.split_once("\" finished with result:"))
                && let Some(call_id) = steps.running(task)
            {
                let result = CallResult {
                    failed: None,
                    exit_code: number_after(result, "exited with code "),
                    output: tool_output(result),
                };
                steps.finish(&call_id, site.at, &result, batch);
            }
        }
        _ => {
            let call_id = format!("{conversation}:{}", site.turn_index);
            let status = field("status").to_ascii_uppercase();
            match status.as_str() {
                "RUNNING" | "PENDING" => {
                    if let Some((_, task)) = content.split_once("task id: ") {
                        let task = task.split_whitespace().next().unwrap_or("");
                        steps.background(&call_id, task, batch);
                    }
                }
                _ => {
                    let exit_code = obj
                        .get("exit_code")
                        .and_then(Value::as_i64)
                        .and_then(|code| i32::try_from(code).ok())
                        .or_else(|| number_after(content, "Command exited with code "));
                    let failed = !matches!(status.as_str(), "DONE" | "");
                    let result = CallResult {
                        failed: Some(failed),
                        exit_code,
                        output: tool_output(content),
                    };
                    steps.finish(&call_id, site.at, &result, batch);
                }
            }
        }
    }
}

/// A result's own text, without the times and headings Antigravity puts before it.
fn tool_output(content: &str) -> &str {
    if let Some((_, output)) = content.split_once("Command output:\n") {
        return output;
    }
    content
        .split_once("Completed At: ")
        .and_then(|(_, rest)| rest.split_once('\n'))
        .map_or(content, |(_, output)| output)
}

/// One model call read from a trajectory database's `gen_metadata` table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Generation {
    /// Row index, stable for the life of the conversation.
    pub idx: i64,
    /// Uncached input tokens.
    pub input_tokens: u64,
    /// Output tokens.
    pub output_tokens: u64,
    /// Prompt-cache read tokens.
    pub cache_read_tokens: u64,
    /// Model name: the display label when recorded, else the internal id.
    pub model: Option<String>,
    /// Provider response id; steps of the same response carry it too.
    pub response_id: Option<String>,
}

/// Protobuf wire value of one field; only the two kinds Antigravity's metadata needs.
enum Wire<'a> {
    Varint(u64),
    Bytes(&'a [u8]),
}

/// Walks one protobuf message; a truncated or foreign encoding ends the walk early.
fn wire_fields(mut buf: &[u8]) -> impl Iterator<Item = (u64, Wire<'_>)> {
    fn varint(buf: &mut &[u8]) -> Option<u64> {
        let mut value = 0u64;
        for shift in (0..70).step_by(7) {
            let (&byte, rest) = buf.split_first()?;
            *buf = rest;
            value |= u64::from(byte & 0x7f).checked_shl(shift)?;
            if byte & 0x80 == 0 {
                return Some(value);
            }
        }
        None
    }
    std::iter::from_fn(move || {
        let key = varint(&mut buf)?;
        let wire = match key & 7 {
            0 => Wire::Varint(varint(&mut buf)?),
            2 => {
                let len = usize::try_from(varint(&mut buf)?).ok()?;
                let (head, rest) = buf.split_at_checked(len)?;
                buf = rest;
                Wire::Bytes(head)
            }
            1 => {
                buf = buf.get(8..)?;
                Wire::Varint(0)
            }
            5 => {
                buf = buf.get(4..)?;
                Wire::Varint(0)
            }
            _ => return None,
        };
        Some((key >> 3, wire))
    })
}

fn wire_bytes(message: &[u8], field: u64) -> Option<&[u8]> {
    wire_fields(message).find_map(|(f, wire)| match wire {
        Wire::Bytes(bytes) if f == field => Some(bytes),
        _ => None,
    })
}

fn wire_varint(message: &[u8], field: u64) -> u64 {
    wire_fields(message)
        .find_map(|(f, wire)| match wire {
            Wire::Varint(value) if f == field => Some(value),
            _ => None,
        })
        .unwrap_or(0)
}

fn wire_text(message: &[u8], field: u64) -> Option<String> {
    let text = std::str::from_utf8(wire_bytes(message, field)?)
        .ok()?
        .trim();
    (!text.is_empty()).then(|| text.chars().take(96).collect())
}

/// Reads one `gen_metadata` blob: `1.4` holds the call's token counts (`2` input, `3` output,
/// `5` cache read, `7` response id), `1.19` the model id and `1.21` its display label.
///
/// Returns `None` for blobs without token counts or with all counts zero.
#[must_use]
pub fn parse_generation(idx: i64, blob: &[u8]) -> Option<Generation> {
    let call = wire_bytes(blob, 1)?;
    let usage = wire_bytes(call, 4)?;
    let (input_tokens, output_tokens, cache_read_tokens) = (
        wire_varint(usage, 2),
        wire_varint(usage, 3),
        wire_varint(usage, 5),
    );
    if input_tokens == 0 && output_tokens == 0 && cache_read_tokens == 0 {
        return None;
    }
    Some(Generation {
        idx,
        input_tokens,
        output_tokens,
        cache_read_tokens,
        model: wire_text(call, 21).or_else(|| wire_text(call, 19)),
        response_id: wire_text(usage, 7),
    })
}

/// Reads one `steps.metadata` blob into `(response id, unix seconds)`: `1.1` is the step time and
/// `9.7` the response id of the model call the step belongs to.
#[must_use]
pub fn parse_step_response_time(metadata: &[u8]) -> Option<(String, i64)> {
    let seconds = i64::try_from(wire_varint(wire_bytes(metadata, 1)?, 1)).ok()?;
    let response = wire_text(wire_bytes(metadata, 9)?, 7)?;
    Some((response, seconds))
}

/// The text of a step in which Antigravity writes a message (`20.1` of `steps.step_payload`), as
/// far as it is written. Its thinking (`20.3`) is never read.
#[must_use]
pub fn parse_step_text(payload: &[u8]) -> Option<&str> {
    std::str::from_utf8(wire_bytes(wire_bytes(payload, 20)?, 1)?).ok()
}

/// `steps.step_type` of a message the model writes.
pub const STEP_MESSAGE: i64 = 15;
/// `steps.status` of a step that is finished.
pub const STEP_DONE: i64 = 3;

/// Dedup key of a model call's usage record; transcripts use `<id>:<step>` for the same data.
#[must_use]
pub fn generation_dedup_key(conversation: &str, idx: i64) -> String {
    format!("agy-gen:{conversation}:{idx}")
}

/// Prefix of every [`generation_dedup_key`], used to tell trajectory usage from transcript usage.
pub const GENERATION_KEY_PREFIX: &str = "agy-gen:";

/// Turns trajectory model calls into usage records; `at` supplies each response's start time.
#[must_use]
pub fn generation_usage(
    conversation: &str,
    generations: &[Generation],
    at: impl Fn(&Generation) -> DateTime<Utc>,
) -> Vec<UsageRecord> {
    let session_id = Session::compose_id(AgentId::Antigravity, conversation);
    generations
        .iter()
        .map(|generation| {
            let model = generation
                .model
                .as_deref()
                .filter(|model| !model.contains("MODEL_PLACEHOLDER"))
                .unwrap_or("unknown");
            let breakdown = TokenBreakdown {
                input_tokens: generation.input_tokens,
                output_tokens: generation.output_tokens,
                reasoning_tokens: 0,
                cache_read_tokens: generation.cache_read_tokens,
                cache_write_5m_tokens: 0,
                cache_write_1h_tokens: 0,
            };
            let timestamp = at(generation);
            let eval = calculate_cost(model, &breakdown, timestamp);
            UsageRecord {
                dedup_key: generation_dedup_key(conversation, generation.idx),
                session_id: session_id.clone(),
                timestamp,
                model: model.to_owned(),
                input_tokens: generation.input_tokens,
                output_tokens: generation.output_tokens,
                reasoning_tokens: 0,
                cache_read_tokens: generation.cache_read_tokens,
                cache_write_5m_tokens: 0,
                cache_write_1h_tokens: 0,
                context_tokens: generation
                    .input_tokens
                    .saturating_add(generation.cache_read_tokens),
                context_window: eval.context_window,
                cost_usd: eval.cost_usd,
                cache_savings_usd: eval.cache_savings_usd,
                cost_basis: eval.cost_basis,
                pricing_version: eval.pricing_version,
            }
        })
        .collect()
}

fn step_mentions_resource_exhausted(obj: &serde_json::Map<String, Value>) -> bool {
    crate::json_map_mentions_rate_limit(obj)
}

/// Extracts the model name from `<USER_SETTINGS_CHANGE>` text:
/// `The user changed setting \`Model Selection\` from <old> to <new>.`
#[must_use]
pub fn parse_model_selection_change(content: &str) -> Option<String> {
    let marker = "Model Selection` from ";
    let idx = content.find(marker)?;
    let after = &content[idx + marker.len()..];
    let to_idx = after.find(" to ")?;
    let rest = &after[to_idx + 4..];
    let end_idx = if let Some(i) = rest.find(". ") {
        i
    } else if let Some(i) = rest.find(".\n") {
        i
    } else if let Some(i) = rest.find("</") {
        i
    } else if let Some(i) = rest.find('\n') {
        i
    } else {
        rest.len()
    };
    let model = rest[..end_idx].trim().trim_end_matches('.');
    if model.is_empty() {
        None
    } else {
        Some(model.to_owned())
    }
}

/// Extracts the conversation UUID from an Antigravity `brain/<uuid>/...` path.
#[must_use]
pub fn extract_conversation_id(path: &str) -> &str {
    let parts: Vec<&str> = path.split(['/', '\\']).collect();
    for (i, part) in parts.iter().enumerate() {
        if *part == "brain"
            && let Some(id) = parts.get(i + 1)
            && !id.is_empty()
        {
            return id;
        }
    }
    "unknown-conversation"
}

/// Extracts workspace directory hint from system instruction text or environment tags.
#[must_use]
pub fn extract_workspace_from_text(content: &str) -> Option<String> {
    for marker in [
        "Active Workspaces:\n- ",
        "Active Workspaces:\r\n- ",
        "Active Workspaces: - ",
        "Command Working Directory: ",
    ] {
        if let Some(idx) = content.find(marker) {
            let start = idx + marker.len();
            let line = content[start..].lines().next().unwrap_or("").trim();
            if !line.is_empty() && (line.contains('/') || line.contains('\\')) {
                return Some(line.to_owned());
            }
        }
    }
    if let Some(idx) = content.find("RULE[") {
        let start = idx + 5;
        if let Some(end) = content[start..].find(']') {
            let path_str = &content[start..start + end];
            if let Some(root) = find_repo_root_from_path(path_str) {
                return Some(root);
            }
        }
    }
    None
}

/// Detects the repository or workspace root above a file path: the nearest folder holding `.git`,
/// `Cargo.toml` or `package.json`. A path outside any such folder has no root; the drive root and
/// system folders are never a project.
#[must_use]
pub fn find_repo_root_from_path(file_path: &str) -> Option<String> {
    let clean = file_path.trim_matches('"').trim_matches('\'');
    let path_obj = std::path::Path::new(clean);
    let mut check = if path_obj.is_file() {
        path_obj.parent()?
    } else {
        path_obj
    };

    loop {
        let parent = check.parent()?;
        if check.join(".git").exists()
            || check.join("Cargo.toml").exists()
            || check.join("package.json").exists()
        {
            return Some(check.to_string_lossy().into_owned());
        }
        check = parent;
    }
}

/// Cleans legacy Antigravity chat rows at read time without changing stored or agent-owned history.
#[must_use]
pub fn clean_stored_conversation(events: Vec<ChatEvent>) -> Vec<ChatEvent> {
    events
        .into_iter()
        .map(|mut event| {
            if event.session_id.starts_with("antigravity:") {
                match event.role {
                    ChatRole::User => {
                        event.content =
                            extract_antigravity_user_prompt(&event.content).unwrap_or_default();
                    }
                    ChatRole::Assistant if is_antigravity_tool_output(&event.content) => {
                        event.content.clear();
                        event.role = ChatRole::Tool;
                    }
                    _ => {}
                }
            }
            event
        })
        .collect()
}

/// Checks whether an Antigravity model step content is raw tool execution output.
#[must_use]
pub fn is_antigravity_tool_output(content: &str) -> bool {
    let trimmed = content.trim_start();
    trimmed.starts_with("Created At: ")
        || trimmed.starts_with("Command output:")
        || trimmed.starts_with("Command exited with code")
        || trimmed.starts_with("Task: ")
        || trimmed.starts_with("Tool is running")
        || trimmed.starts_with("File is empty")
        || trimmed.starts_with("Log output:")
        || (trimmed.starts_with("At line:") && trimmed.contains("CategoryInfo"))
        || trimmed.starts_with("Select-String :")
}

/// Derives a session title from a user prompt: its first line, trimmed to 80 characters.
///
/// System and meta text (tag-only blocks such as settings changes or reminders) is not a title.
fn prompt_title(prompt: &str) -> Option<String> {
    let line = prompt
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())?;
    let lower = line.to_ascii_lowercase();
    let meta = [
        "<user_settings_change",
        "<additional_metadata",
        "<ephemeral_message",
        "<system",
        "<conversation_summaries",
        "<environment_context",
    ];
    if meta.iter().any(|tag| lower.starts_with(tag)) {
        return None;
    }
    Some(line.chars().take(80).collect())
}

/// The text of a `[Message]` its parent conversation sent this subagent (`sender=<parent>`), the
/// task it was given or a follow-up; `None` for any other sender.
fn message_from_lead(content: &str, parent: &str) -> Option<String> {
    let start = content.find("[Message]")?;
    let message = &content[start..];
    let (head, body) = message.split_once(" content=")?;
    let sender = head.split_once("sender=")?.1.split_whitespace().next()?;
    if sender != parent {
        return None;
    }
    let body = body
        .split("</SYSTEM_MESSAGE>")
        .next()
        .unwrap_or(body)
        .trim();
    (!body.is_empty()).then(|| body.to_owned())
}

/// Extracts a clean user prompt from an Antigravity `USER_INPUT` content string.
#[must_use]
pub fn extract_antigravity_user_prompt(content: &str) -> Option<String> {
    if let Some(start) = content.find("<USER_REQUEST>") {
        let after = &content[start + "<USER_REQUEST>".len()..];
        if let Some(end) = after.find("</USER_REQUEST>") {
            let prompt = after[..end].trim();
            if !prompt.is_empty() {
                return Some(noyce_core::redact::clean_user_message(prompt));
            }
        }
    }

    let mut text = content;
    if let Some(pos) = text.find("<ADDITIONAL_METADATA>") {
        text = &text[..pos];
    }
    if let Some(pos) = text.find("<USER_SETTINGS_CHANGE>") {
        text = &text[..pos];
    }
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(noyce_core::redact::clean_user_message(trimmed))
    }
}

/// Converts the language server's `GetUserStatus` reply into per-model quota rows.
///
/// Each `cascadeModelConfigData.clientModelConfigs[]` entry carries
/// `quotaInfo {remainingFraction: 0..=1, resetTime: RFC3339}`; entries without a fraction stay absent.
#[must_use]
pub fn parse_user_status(value: &Value, observed_at: DateTime<Utc>) -> Vec<QuotaSnapshot> {
    let plan = value
        .pointer("/userStatus/userTier/name")
        .and_then(Value::as_str)
        .map(str::to_owned);
    value
        .pointer("/userStatus/cascadeModelConfigData/clientModelConfigs")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|config| {
            let quota = config.get("quotaInfo")?;
            let remaining = quota.get("remainingFraction")?.as_f64()?;
            let resets_at = quota
                .get("resetTime")
                .and_then(Value::as_str)
                .and_then(|at| DateTime::parse_from_rfc3339(at).ok())
                .map(|at| at.with_timezone(&Utc));
            // shortcut: Antigravity does not name its windows; a reset within 6 h is the rolling window.
            let window = match resets_at {
                Some(reset) if reset - observed_at > chrono::Duration::hours(6) => {
                    QuotaWindow::Weekly
                }
                _ => QuotaWindow::FiveHour,
            };
            // Effort variants ("Claude Opus 5.5 (High)") share one quota; keep the model family.
            let label = config.get("label")?.as_str()?;
            let family = label.split(" (").next().unwrap_or(label);
            Some(QuotaSnapshot {
                provider: AgentId::Antigravity.as_str().to_owned(),
                limit_id: family.chars().take(64).collect(),
                window,
                used_pct: ((1.0 - remaining) * 100.0).clamp(0.0, 100.0),
                resets_at,
                plan: plan.clone(),
                basis: TrustLevel::Api,
                observed_at,
                origin: String::new(),
            })
        })
        .fold(Vec::new(), |mut pools: Vec<QuotaSnapshot>, pool| {
            if !pools
                .iter()
                .any(|seen| seen.limit_id == pool.limit_id && seen.window == pool.window)
            {
                pools.push(pool);
            }
            pools
        })
}

/// Converts native `agy -p=/usage` tab-separated quota metadata into API readings.
#[must_use]
pub fn parse_cli_usage(text: &str, observed_at: DateTime<Utc>) -> Vec<QuotaSnapshot> {
    if text.len() > 64 * 1024 {
        return Vec::new();
    }
    let mut seen = std::collections::HashSet::new();
    text.lines()
        .filter_map(|line| {
            let mut fields = line.split('\t');
            let group = fields.next()?.trim();
            let label = fields.next()?.trim();
            let remaining: f64 = fields
                .next()?
                .trim()
                .strip_suffix('%')?
                .trim()
                .parse()
                .ok()?;
            let resets_at = DateTime::parse_from_rfc3339(fields.next()?.trim())
                .ok()?
                .with_timezone(&Utc);
            if fields.next().is_some()
                || group.is_empty()
                || group.chars().count() > 64
                || group.chars().any(char::is_control)
                || !remaining.is_finite()
                || !(0.0..=100.0).contains(&remaining)
            {
                return None;
            }
            let window = match label {
                "Weekly Limit Remaining" => QuotaWindow::Weekly,
                "Five Hour Limit Remaining" => QuotaWindow::FiveHour,
                _ if label == format!("{group} Weekly Limit") => QuotaWindow::Weekly,
                _ => return None,
            };
            if !seen.insert((group, window)) {
                return None;
            }
            Some(QuotaSnapshot {
                provider: AgentId::Antigravity.as_str().to_owned(),
                limit_id: group.to_owned(),
                window,
                used_pct: 100.0 - remaining,
                resets_at: Some(resets_at),
                plan: None,
                basis: TrustLevel::Api,
                observed_at,
                origin: String::new(),
            })
        })
        .collect()
}

/// Converts `RetrieveUserQuotaSummary` into pooled quota rows: one per group and window.
///
/// Groups (`Gemini Models`, `Claude and GPT models`, `Gemini 4 Argon`) hold `buckets` with
/// `window` (`5h` | `weekly`), `remainingFraction` and `resetTime`, the same pools Antigravity shows.
#[must_use]
pub fn parse_quota_summary(value: &Value, observed_at: DateTime<Utc>) -> Vec<QuotaSnapshot> {
    let groups = value
        .pointer("/response/groups")
        .and_then(Value::as_array)
        .into_iter()
        .flatten();
    groups
        .flat_map(|group| {
            let name: String = group
                .get("displayName")
                .and_then(Value::as_str)
                .unwrap_or("Antigravity")
                .chars()
                .take(64)
                .collect();
            group
                .get("buckets")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(move |bucket| {
                    let window = match bucket.get("window")?.as_str()? {
                        "5h" => QuotaWindow::FiveHour,
                        "weekly" => QuotaWindow::Weekly,
                        _ => return None,
                    };
                    let remaining = bucket.get("remainingFraction")?.as_f64()?;
                    Some(QuotaSnapshot {
                        provider: AgentId::Antigravity.as_str().to_owned(),
                        limit_id: name.clone(),
                        window,
                        used_pct: ((1.0 - remaining) * 100.0).clamp(0.0, 100.0),
                        resets_at: bucket
                            .get("resetTime")
                            .and_then(Value::as_str)
                            .and_then(|at| DateTime::parse_from_rfc3339(at).ok())
                            .map(|at| at.with_timezone(&Utc)),
                        plan: None,
                        basis: TrustLevel::Api,
                        observed_at,
                        origin: String::new(),
                    })
                })
        })
        .collect()
}

/// Pool membership from `RetrieveUserQuotaSummary`: `(pool, member)` pairs, where a member is a
/// model name the pool covers. Each group's description lists them
/// (`Models within this group: Claude Opus, Claude Sonnet, GPT-OSS`); the pool's own display name
/// is always a member so a group without a list (`Gemini 4 Argon`) still maps.
#[must_use]
pub fn parse_quota_pool_members(value: &Value) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for group in value
        .pointer("/response/groups")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let Some(pool) = group.get("displayName").and_then(Value::as_str) else {
            continue;
        };
        let pool: String = pool.chars().take(64).collect();
        let listed = group
            .get("description")
            .and_then(Value::as_str)
            .and_then(|text| text.split_once("Models within this group:"))
            .map_or("", |(_, list)| list);
        let members = std::iter::once(pool.as_str())
            .chain(listed.split(',').map(str::trim))
            .filter(|member| !member.is_empty());
        for member in members {
            let pair = (pool.clone(), member.chars().take(64).collect::<String>());
            if !out.contains(&pair) {
                out.push(pair);
            }
        }
    }
    out
}

#[cfg(test)]
mod step_text_tests {
    use super::parse_step_text;

    /// The shape of `steps.step_payload` in Antigravity CLI 1.6.4: type, status, then the answer
    /// (`20`) with its text (`1`) and its thinking (`3`).
    #[test]
    fn only_the_text_of_a_message_is_read() {
        let payload = b"\x08\x0f\x20\x08\xa2\x01\x0c\x0a\x03One\x1a\x05think";
        assert_eq!(parse_step_text(payload), Some("One"));
        let thinking = b"\x08\x0f\x20\x08\xa2\x01\x07\x1a\x05think";
        assert_eq!(parse_step_text(thinking), None);
        // Cut off in the middle, or something else.
        assert_eq!(parse_step_text(&payload[..12]), None);
        assert_eq!(parse_step_text(b"hello"), None);
    }
}

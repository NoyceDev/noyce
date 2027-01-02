//! OpenAI Codex CLI & ChatGPT/Codex Desktop App log adapter (`SPEC §2.1`, `§3.5`, `§3.9`).
//!
//! Both the CLI and Desktop App (`OpenAI.Codex`) write rollout logs under
//! `$CODEX_HOME/sessions/YYYY/MM/DD/rollout-*.jsonl`.
//! Uses `last_token_usage` for per-turn deltas and extracts ground-truth
//! `rate_limits` pools (`primary` 5h and `secondary` 7d windows).

use crate::steps::{CallSite, Steps};
use crate::{FileCtx, FileKind, ParsedBatch, SourceAdapter, claude::fallback_id_from_path};
use chrono::{DateTime, TimeZone, Utc};
use noyce_core::redact::clean_user_message;
use noyce_core::{
    ActivityEvent, ActivityKind, AgentId, Project, QuotaSnapshot, QuotaWindow, Session,
    SessionState, Surface, TrustLevel, UsageRecord,
    pricing::{TokenBreakdown, calculate_cost},
};
use serde_json::Value;
use std::collections::HashSet;

/// Stateful parser for a Codex `rollout-*.jsonl` session log.
#[derive(Debug, Default)]
pub struct CodexAdapter {
    seen_dedup_keys: HashSet<String>,
    raw_session_id: Option<String>,
    /// Set once the file's own session header has fixed its identity.
    identity_fixed: bool,
    parent_session_id: Option<String>,
    subagent_title: Option<String>,
    active_model: Option<String>,
    last_turn_model: Option<String>,
    /// Folder of the current turn, which relative paths in patches start from.
    cwd: Option<String>,
    steps: Steps,
}

fn is_valid_codex_session_id(s: &str) -> bool {
    let trimmed = s.trim();
    !trimmed.is_empty()
        && trimmed != "unknown"
        && !trimmed.starts_with("ctc_")
        && !trimmed.starts_with("fc_")
        && !trimmed.starts_with("ctco_")
        && !trimmed.starts_with("call_")
        && !trimmed.starts_with("rs_")
        && !trimmed.starts_with("msg_")
}

impl CodexAdapter {
    /// Creates a new Codex adapter instance.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

impl SourceAdapter for CodexAdapter {
    fn agent_id(&self) -> AgentId {
        AgentId::Codex
    }

    fn file_kind(&self) -> FileKind {
        FileKind::AppendOnlyJsonl
    }

    fn parse(&mut self, ctx: &FileCtx, chunk: &[u8]) -> ParsedBatch {
        let mut batch = ParsedBatch::default();
        let mut current_session: Option<Session> = None;

        if self.active_model.is_none() {
            self.active_model.clone_from(&ctx.fallback_model);
        }
        if self.last_turn_model.is_none() && ctx.source_offset > 0 {
            self.last_turn_model.clone_from(&ctx.fallback_model);
        }

        let default_cwd = ctx.fallback_cwd.as_deref().unwrap_or("/unknown");
        let default_project = Project::from_origin(None, default_cwd, None);
        let path_id = codex_session_id_from_path(&ctx.source_path);
        if self.raw_session_id.is_none() && !path_id.is_empty() && path_id != "unknown" {
            self.raw_session_id = Some(path_id.to_owned());
            // Only a UUID in the rollout filename is authoritative over in-file headers.
            self.identity_fixed = path_id.len() == 36 && path_id.as_bytes()[8] == b'-';
        }

        self.steps.resume(&ctx.open_steps);

        let mut line_offset = ctx.source_offset;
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

            let logged_at = obj
                .get("timestamp")
                .and_then(Value::as_str)
                .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                .map(|dt| dt.with_timezone(&Utc));
            let ts = logged_at.unwrap_or_else(Utc::now);

            let ordinal = obj.get("ordinal").and_then(Value::as_u64).unwrap_or(0);
            let line_type = obj.get("type").and_then(Value::as_str).unwrap_or("");
            let Some(payload) = obj.get("payload").and_then(Value::as_object) else {
                continue;
            };

            if self.raw_session_id.is_none()
                && let Some(sid) = payload
                    .get("session_id")
                    .or_else(|| payload.get("thread_id"))
                    .and_then(Value::as_str)
                    .filter(|s| is_valid_codex_session_id(s))
            {
                self.raw_session_id = Some(sid.to_owned());
            }

            if matches!(line_type, "session_meta" | "turn_context")
                && let Some(cwd) = payload.get("cwd").and_then(Value::as_str)
            {
                self.cwd = Some(cwd.to_owned());
            }

            if line_type == "session_meta" {
                let raw_sid = payload
                    .get("id")
                    .or_else(|| payload.get("thread_id"))
                    .and_then(Value::as_str)
                    .filter(|s| is_valid_codex_session_id(s))
                    .unwrap_or_else(|| {
                        if !path_id.is_empty() && path_id != "unknown" {
                            path_id
                        } else {
                            payload
                                .get("session_id")
                                .and_then(Value::as_str)
                                .filter(|s| is_valid_codex_session_id(s))
                                .unwrap_or("unknown")
                        }
                    });
                // Forked subagent rollouts replay the parent's header; it must not take over.
                if self.identity_fixed && self.raw_session_id.as_deref() != Some(raw_sid) {
                    continue;
                }
                if raw_sid != "unknown" {
                    self.raw_session_id = Some(raw_sid.to_owned());
                    self.identity_fixed = true;
                }

                let parent_sid = payload
                    .get("parent_thread_id")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .map(|pid| Session::compose_id(AgentId::Codex, pid));
                if parent_sid.is_some() {
                    self.parent_session_id.clone_from(&parent_sid);
                }

                let nickname = payload
                    .get("agent_nickname")
                    .and_then(Value::as_str)
                    .or_else(|| {
                        payload
                            .get("source")
                            .and_then(|s| s.get("subagent"))
                            .and_then(|sa| sa.get("thread_spawn"))
                            .and_then(|ts| ts.get("agent_nickname"))
                            .and_then(Value::as_str)
                    });
                let agent_path = payload
                    .get("agent_path")
                    .and_then(Value::as_str)
                    .or_else(|| {
                        payload
                            .get("source")
                            .and_then(|s| s.get("subagent"))
                            .and_then(|sa| sa.get("thread_spawn"))
                            .and_then(|ts| ts.get("agent_path"))
                            .and_then(Value::as_str)
                    });
                let agent_role = payload.get("agent_role").and_then(Value::as_str);

                let subagent_title = if let Some(nick) = nickname {
                    let role = agent_role.or_else(|| {
                        agent_path
                            .and_then(|p| p.strip_prefix("/root/").or_else(|| p.strip_prefix('/')))
                            .filter(|s| !s.is_empty())
                    });
                    if let Some(r) = role {
                        Some(format!("{nick} ({r}) · Subagent"))
                    } else {
                        Some(format!("{nick} · Subagent"))
                    }
                } else {
                    agent_path.map(|p| format!("Subagent ({p})"))
                };
                if subagent_title.is_some() {
                    self.subagent_title.clone_from(&subagent_title);
                }

                let model = payload
                    .get("base_instructions")
                    .and_then(|b| b.get("provenance"))
                    .and_then(|p| p.get("model"))
                    .and_then(Value::as_str)
                    .or_else(|| payload.get("model").and_then(Value::as_str))
                    .or_else(|| {
                        payload
                            .get("source")
                            .and_then(|s| s.get("subagent"))
                            .and_then(|sa| sa.get("thread_spawn"))
                            .and_then(|ts| ts.get("model"))
                            .and_then(Value::as_str)
                    });
                if let Some(m) = model {
                    self.active_model = Some(m.to_owned());
                }

                let cwd = payload
                    .get("cwd")
                    .and_then(Value::as_str)
                    .or(ctx.fallback_cwd.as_deref())
                    .unwrap_or("/unknown");
                let git_obj = payload.get("git").and_then(Value::as_object);
                let repo_url = git_obj
                    .and_then(|g| g.get("repository_url"))
                    .and_then(Value::as_str);
                let branch = git_obj
                    .and_then(|g| g.get("branch"))
                    .and_then(Value::as_str);

                let project = Project::from_origin(repo_url, cwd, branch);
                if !batch.projects.iter().any(|p| p.id == project.id) {
                    batch.projects.push(project.clone());
                }

                let originator = payload
                    .get("originator")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let source = payload.get("source").and_then(Value::as_str).unwrap_or("");
                // Noyce's own app-server threads name Noyce as their originator, while Codex
                // still tags every app-server thread `source: "vscode"`. Those chats are
                // Noyce-hosted terminal sessions, never an editor's.
                let surface = if originator.eq_ignore_ascii_case("noyce") {
                    Surface::Cli
                } else if originator.to_ascii_lowercase().contains("desktop") {
                    Surface::DesktopApp
                } else if source.contains("vscode") || source.contains("cursor") {
                    Surface::Ide
                } else {
                    Surface::Cli
                };

                let session_id = Session::compose_id(AgentId::Codex, raw_sid);
                current_session = Some(Session {
                    id: session_id,
                    agent: AgentId::Codex,
                    surface,
                    project_id: project.id,
                    parent_session_id: self.parent_session_id.clone(),
                    model: self.active_model.clone(),
                    title: self.subagent_title.clone(),
                    state: SessionState::Idle,
                    pid: None,
                    started_at: ts,
                    last_event_at: ts,
                });
            } else {
                let raw_sid = self.raw_session_id.as_deref().unwrap_or(
                    if !path_id.is_empty() && path_id != "unknown" {
                        path_id
                    } else {
                        "unknown"
                    },
                );
                let session_id = Session::compose_id(AgentId::Codex, raw_sid);

                if line_type == "response_item"
                    && payload.get("type").and_then(Value::as_str) == Some("message")
                {
                    let role = match payload.get("role").and_then(Value::as_str) {
                        Some("user") => Some(noyce_core::ChatRole::User),
                        Some("assistant") => Some(noyce_core::ChatRole::Assistant),
                        _ => None,
                    };
                    if let (Some(role), Some(content)) =
                        (role, payload.get("content").and_then(Value::as_array))
                    {
                        let text = content
                            .iter()
                            .enumerate()
                            .filter(|(index, _)| {
                                let provenance = payload
                                    .get("internal_chat_message_metadata_passthrough")
                                    .and_then(|meta| meta.get("content_item_metadata"))
                                    .and_then(|items| items.get(*index))
                                    .and_then(|item| item.get("provenance"))
                                    .and_then(|value| value.get("type"))
                                    .and_then(Value::as_str);
                                role != noyce_core::ChatRole::User
                                    || !matches!(provenance, Some("agents_md" | "harness"))
                            })
                            .filter_map(|(_, part)| {
                                match part.get("type").and_then(Value::as_str) {
                                    Some("input_text" | "output_text") => {
                                        part.get("text").and_then(Value::as_str)
                                    }
                                    _ => None,
                                }
                            })
                            // Codex puts a tag before and after each picture.
                            .filter(|text| {
                                role != noyce_core::ChatRole::User
                                    || !(*text == "</image>"
                                        || text.starts_with("<image name=")
                                            && text.find('>') == Some(text.len() - 1))
                            })
                            .map(|text| {
                                if role == noyce_core::ChatRole::User {
                                    clean_user_message(text)
                                } else {
                                    text.to_owned()
                                }
                            })
                            .filter(|text| !text.is_empty())
                            .collect::<Vec<_>>()
                            .join("\n");
                        // Pasted images stay in the rollout; only a marker per image is kept.
                        let images = content
                            .iter()
                            .filter(|part| {
                                part.get("type").and_then(Value::as_str) == Some("input_image")
                            })
                            .count();
                        // The ones Noyce attached are shown as files.
                        let attached = noyce_core::file_preview::attached_pictures(&text).count();
                        let images = images.saturating_sub(attached);
                        let text = noyce_core::chat_meta::with_image_markers(text, images);
                        if !text.is_empty() {
                            batch.chat_events.push(noyce_core::ChatEvent {
                                event_id: format!("{}:{}", session_id, current_offset),
                                session_id: session_id.clone(),
                                turn_index: i64::try_from(current_offset).unwrap_or(i64::MAX),
                                role,
                                content: text,
                                tool_name: None,
                                status: None,
                                created_at: ts,
                            });
                        }
                    }
                }

                // A task or follow-up the lead chat sent this subagent shows as a message to it.
                if line_type == "response_item"
                    && let Some(text) = message_from_lead(payload)
                {
                    batch.chat_events.push(noyce_core::ChatEvent {
                        event_id: format!("{}:{}", session_id, current_offset),
                        session_id: session_id.clone(),
                        turn_index: i64::try_from(current_offset).unwrap_or(i64::MAX),
                        role: noyce_core::ChatRole::User,
                        content: text,
                        tool_name: None,
                        status: None,
                        created_at: ts,
                    });
                }

                // What the agent called and the pictures its tools returned, one step each. Only a
                // short redacted description is kept, never arguments in full or tool output.
                if line_type == "response_item" {
                    let site = CallSite {
                        session_id: &session_id,
                        call_id: "",
                        turn_index: i64::try_from(current_offset).unwrap_or(i64::MAX),
                        at: ts,
                        // Only the folder the log names: a stored fallback is the repository's
                        // main folder, which is wrong for a chat in a worktree. Ingest completes
                        // a path that stays relative.
                        cwd: self.cwd.as_deref(),
                    };
                    // Only calls with a time: read again, one without would look new.
                    if logged_at.is_some() {
                        crate::codex_steps::record(&mut self.steps, site, payload, &mut batch);
                    }
                    let offset = i64::try_from(current_offset).unwrap_or(i64::MAX);
                    let call_id = payload.get("call_id").and_then(Value::as_str);
                    match payload.get("type").and_then(Value::as_str) {
                        Some("function_call" | "custom_tool_call" | "local_shell_call") => {
                            let kind = payload.get("type").and_then(Value::as_str).unwrap_or("");
                            let name = payload.get("name").and_then(Value::as_str).unwrap_or(
                                if kind == "local_shell_call" {
                                    "shell"
                                } else {
                                    "tool"
                                },
                            );
                            let summary = match kind {
                                "function_call" => payload
                                    .get("arguments")
                                    .and_then(Value::as_str)
                                    .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
                                    .map(|arguments| {
                                        crate::activity::summarize_arguments(&arguments)
                                    })
                                    .unwrap_or_default(),
                                "local_shell_call" => payload
                                    .get("action")
                                    .map(crate::activity::summarize_arguments)
                                    .unwrap_or_default(),
                                _ => payload
                                    .get("input")
                                    .and_then(Value::as_str)
                                    .map(|input| crate::activity::summarize_script(name, input))
                                    .unwrap_or_default(),
                            };
                            let key = call_id.map_or_else(
                                || format!("{current_offset}:call"),
                                |id| format!("tool:{id}"),
                            );
                            batch.chat_events.push(crate::activity::tool_event(
                                &session_id,
                                &key,
                                offset,
                                name,
                                &summary,
                                ts,
                            ));
                        }
                        Some("reasoning") => {
                            // The readable summary of its reasoning (the rest is encrypted).
                            let summary = payload
                                .get("summary")
                                .and_then(Value::as_array)
                                .map(|parts| {
                                    parts
                                        .iter()
                                        .filter_map(|part| part.get("text").and_then(Value::as_str))
                                        .collect::<Vec<_>>()
                                        .join("\n\n")
                                })
                                .unwrap_or_default();
                            if !summary.trim().is_empty() {
                                batch.chat_events.push(crate::activity::thought_event(
                                    &session_id,
                                    &format!("{current_offset}:th"),
                                    offset,
                                    &summary,
                                    ts,
                                ));
                            }
                        }
                        Some("function_call_output" | "custom_tool_call_output") => {
                            let images = crate::activity::count_images_in(payload);
                            if images > 0 {
                                let key = call_id.map_or_else(
                                    || format!("{current_offset}:out"),
                                    |id| format!("out:{id}"),
                                );
                                batch.chat_events.push(crate::activity::image_event(
                                    &session_id,
                                    &key,
                                    offset,
                                    images,
                                    ts,
                                ));
                            }
                        }
                        _ => {}
                    }
                }

                if batch.projects.is_empty() {
                    batch.projects.push(default_project.clone());
                }

                let sess = current_session.get_or_insert_with(|| Session {
                    id: session_id.clone(),
                    agent: AgentId::Codex,
                    // A later chunk has no header to read the surface from. `Cli` keeps the one
                    // already stored; claiming the desktop app here unbound a CLI chat Noyce
                    // started from its host, so a scheduled Codex run never finished.
                    surface: if ctx.source_offset > 0 {
                        Surface::Cli
                    } else {
                        Surface::DesktopApp
                    },
                    project_id: default_project.id.clone(),
                    parent_session_id: self.parent_session_id.clone(),
                    model: self.active_model.clone(),
                    title: self.subagent_title.clone(),
                    state: ctx.fallback_state.unwrap_or(SessionState::Idle),
                    pid: None,
                    started_at: ts,
                    last_event_at: ts,
                });
                sess.last_event_at = ts;
                if line_type == "turn_context"
                    || (line_type == "event_msg"
                        && matches!(
                            payload.get("type").and_then(Value::as_str),
                            Some("task_started" | "user_message" | "agent_reasoning")
                        ))
                    || line_type == "response_item"
                {
                    sess.state = SessionState::Thinking;
                }
                if line_type == "response_item"
                    && payload.get("type").and_then(Value::as_str) == Some("function_call")
                    && payload.get("name").and_then(Value::as_str) == Some("request_user_input")
                {
                    sess.state = SessionState::AwaitingApproval;
                }
                if self.parent_session_id.is_some() && sess.parent_session_id.is_none() {
                    sess.parent_session_id.clone_from(&self.parent_session_id);
                }
                if self.subagent_title.is_some() && sess.title.is_none() {
                    sess.title.clone_from(&self.subagent_title);
                }
                if line_type == "event_msg"
                    && matches!(
                        payload.get("type").and_then(Value::as_str),
                        Some("task_complete" | "turn_aborted")
                    )
                {
                    sess.state = SessionState::Idle;
                }
                // A turn Codex could not run (a model the account may not use, say) ends with
                // its reason and no message. The reason is what the chat shows, in Codex's own
                // words, as with an API error of Claude Code. A reached limit is shown as that.
                if line_type == "event_msg"
                    && payload.get("type").and_then(Value::as_str) == Some("task_complete")
                    && payload.get("last_agent_message").is_none_or(Value::is_null)
                    && !crate::json_map_mentions_rate_limit(payload)
                    && let Some(error) = payload.get("error")
                    && let Some(said) = error
                        .get("message")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|said| !said.is_empty())
                {
                    sess.state = SessionState::Error;
                    batch.chat_events.push(noyce_core::ChatEvent {
                        event_id: format!("{session_id}:{current_offset}:error"),
                        session_id: session_id.clone(),
                        turn_index: i64::try_from(current_offset).unwrap_or(i64::MAX),
                        role: noyce_core::ChatRole::Assistant,
                        content: said.to_owned(),
                        tool_name: None,
                        status: Some("error".to_owned()),
                        created_at: ts,
                    });
                    let what = match error.get("codex_error_info").and_then(Value::as_str) {
                        Some("model_not_found") => "Requested model unavailable",
                        _ => "Codex could not run the turn",
                    };
                    batch.activity_events.push(ActivityEvent {
                        session_id: session_id.clone(),
                        timestamp: ts,
                        kind: ActivityKind::Error,
                        tool_name: self.active_model.clone(),
                        summary_redacted: Some(what.to_owned()),
                        duration_ms: None,
                    });
                }
                if line_type == "event_msg"
                    && matches!(
                        payload.get("type").and_then(Value::as_str),
                        Some("error" | "stream_error" | "turn_aborted")
                    )
                    && crate::json_map_mentions_rate_limit(payload)
                {
                    sess.state = SessionState::Error;
                    batch.activity_events.push(ActivityEvent {
                        session_id: session_id.clone(),
                        timestamp: ts,
                        kind: ActivityKind::RateLimited,
                        tool_name: self.active_model.clone(),
                        summary_redacted: Some("Rate limit reached".to_owned()),
                        duration_ms: None,
                    });
                }

                let turn_model = payload.get("model").and_then(Value::as_str).or_else(|| {
                    payload
                        .get("thread_settings")
                        .and_then(|ts_obj| ts_obj.get("model"))
                        .and_then(Value::as_str)
                });
                if let Some(m) = turn_model
                    && !m.trim().is_empty()
                {
                    if (line_type == "turn_context"
                        || payload.get("type").and_then(Value::as_str)
                            == Some("thread_settings_applied"))
                        && self.last_turn_model.as_deref() != Some(m)
                    {
                        let (content, status) = self.last_turn_model.as_ref().map_or_else(
                            || (format!("Model active: {m}"), "model_active"),
                            |previous| {
                                (
                                    format!("Model changed from {previous} to {m}"),
                                    "model_changed",
                                )
                            },
                        );
                        batch.chat_events.push(noyce_core::ChatEvent {
                            event_id: format!("{session_id}:{current_offset}:model"),
                            session_id: session_id.clone(),
                            turn_index: i64::try_from(current_offset).unwrap_or(i64::MAX),
                            role: noyce_core::ChatRole::System,
                            content,
                            tool_name: None,
                            status: Some(status.to_owned()),
                            created_at: ts,
                        });
                        self.last_turn_model = Some(m.to_owned());
                    }
                    self.active_model = Some(m.to_owned());
                    sess.model = Some(m.to_owned());
                }

                let turn_cwd = payload.get("cwd").and_then(Value::as_str).or_else(|| {
                    payload
                        .get("thread_settings")
                        .and_then(|ts_obj| ts_obj.get("cwd"))
                        .and_then(Value::as_str)
                });
                if let Some(cwd_str) = turn_cwd {
                    let proj = Project::from_origin(None, cwd_str, None);
                    if !batch.projects.iter().any(|p| p.id == proj.id) {
                        batch.projects.push(proj.clone());
                    }
                    sess.project_id = proj.id;
                }

                if line_type == "event_msg"
                    && payload.get("type").and_then(Value::as_str) == Some("token_count")
                {
                    // Codex re-emits a turn's last_token_usage without advancing the cumulative
                    // total; keying by that total counts each turn once, even across reads.
                    let dedup_key = payload
                        .get("info")
                        .and_then(|info| info.get("total_token_usage"))
                        .map_or_else(
                            || format!("{raw_sid}:{ordinal}"),
                            |total| format!("{raw_sid}:total:{total}"),
                        );

                    if self.seen_dedup_keys.insert(dedup_key.clone())
                        && let Some(info) = payload.get("info").and_then(Value::as_object)
                        && let Some(last) = info.get("last_token_usage").and_then(Value::as_object)
                    {
                        let model = self
                            .active_model
                            .as_deref()
                            .or(ctx.fallback_model.as_deref())
                            .unwrap_or("unknown");
                        let context_win = info.get("model_context_window").and_then(Value::as_u64);
                        let record = build_codex_usage(
                            dedup_key,
                            session_id.clone(),
                            ts,
                            model,
                            last,
                            context_win,
                        );
                        batch.usage_records.push(record);
                    }

                    if let Some(rl) = payload.get("rate_limits").and_then(Value::as_object) {
                        let (snapshots, is_limited) = parse_codex_rate_limits(ts, rl);
                        if is_limited {
                            sess.state = SessionState::Error;
                            batch.activity_events.push(ActivityEvent {
                                session_id,
                                timestamp: ts,
                                kind: ActivityKind::RateLimited,
                                tool_name: None,
                                summary_redacted: Some("Rate limit reached".to_owned()),
                                duration_ms: None,
                            });
                        }
                        batch.quota_snapshots.extend(snapshots);
                    }
                }
            }
        }

        if let Some(sess) = current_session {
            batch.sessions.push(sess);
        }
        crate::titles::apply_native_titles(&mut batch, AgentId::Codex, chunk);
        batch
    }
}

/// The text of a task or follow-up a subagent's lead chat sent it: an `agent_message` whose
/// author is the agent one level above its recipient (`/root` to `/root/review`). Reports from
/// the subagent's own children and its `FINAL_ANSWER` go up the tree, so they are not messages
/// to it. Codex 0.177 stores the payload encrypted; that message is then named, not quoted.
fn message_from_lead(payload: &serde_json::Map<String, Value>) -> Option<String> {
    if payload.get("type").and_then(Value::as_str) != Some("agent_message") {
        return None;
    }
    let author = payload.get("author").and_then(Value::as_str)?;
    let recipient = payload.get("recipient").and_then(Value::as_str)?;
    if recipient.rsplit_once('/').map(|(above, _)| above) != Some(author) {
        return None;
    }
    let content = payload.get("content").and_then(Value::as_array)?;
    let text = content
        .iter()
        .filter_map(|part| part.get("text").and_then(Value::as_str))
        .collect::<Vec<_>>()
        .join("");
    let header = |name: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix(name).map(str::trim))
    };
    let kind = header("Message Type:");
    if kind == Some("FINAL_ANSWER") {
        return None;
    }
    let body = text
        .split_once("Payload:\n")
        .map_or(text.as_str(), |(_, body)| body);
    let body = clean_user_message(body);
    if !body.trim().is_empty() {
        return Some(body.trim().to_owned());
    }
    let encrypted = content
        .iter()
        .any(|part| part.get("type").and_then(Value::as_str) == Some("encrypted_content"));
    encrypted.then(|| {
        let what = if kind == Some("NEW_TASK") {
            "its task"
        } else {
            "a message"
        };
        format!("The lead chat sent this subagent {what}. Codex stores the text encrypted, so it cannot be shown.")
    })
}

/// Hides injected Codex context in legacy rows without changing history or paging cursors.
#[must_use]
pub fn clean_stored_conversation(
    mut events: Vec<noyce_core::ChatEvent>,
) -> Vec<noyce_core::ChatEvent> {
    for event in &mut events {
        if event.session_id.starts_with("codex:") && event.role == noyce_core::ChatRole::User {
            event.content = clean_user_message(&event.content);
        }
    }
    events
}

fn build_codex_usage(
    dedup_key: String,
    session_id: String,
    timestamp: DateTime<Utc>,
    model: &str,
    last: &serde_json::Map<String, Value>,
    explicit_context_window: Option<u64>,
) -> UsageRecord {
    let total_input = last
        .get("input_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let cache_read = last
        .get("cached_input_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let cache_write = last
        .get("cache_write_input_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let output_tokens = last
        .get("output_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let reasoning_tokens = last
        .get("reasoning_output_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);

    // Codex counts cached tokens inside its input; each token is billed once.
    let breakdown = TokenBreakdown {
        input_tokens: total_input,
        output_tokens,
        reasoning_tokens,
        cache_read_tokens: cache_read,
        cache_write_5m_tokens: cache_write,
        cache_write_1h_tokens: 0,
    }
    .without_cached_input();
    let eval = calculate_cost(model, &breakdown, timestamp);

    UsageRecord {
        dedup_key,
        session_id,
        timestamp,
        model: model.to_owned(),
        input_tokens: total_input,
        output_tokens,
        reasoning_tokens,
        cache_read_tokens: cache_read,
        cache_write_5m_tokens: cache_write,
        cache_write_1h_tokens: 0,
        // `total_token_usage` is cumulative across the rollout, including
        // context that has since been compacted. `last_token_usage` is the
        // current request's context snapshot and resets after compaction.
        context_tokens: last
            .get("total_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(total_input),
        context_window: explicit_context_window.or(eval.context_window),
        cost_usd: eval.cost_usd,
        cache_savings_usd: eval.cache_savings_usd,
        cost_basis: eval.cost_basis,
        pricing_version: eval.pricing_version,
    }
}

fn parse_codex_rate_limits(
    observed_at: DateTime<Utc>,
    rl: &serde_json::Map<String, Value>,
) -> (Vec<QuotaSnapshot>, bool) {
    let mut out = Vec::new();
    let limit_id = rl
        .get("limit_id")
        .and_then(Value::as_str)
        .unwrap_or("codex");
    let plan = rl
        .get("plan_type")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let is_rate_limited = rl
        .get("rate_limit_reached_type")
        .is_some_and(|v| !v.is_null());

    for (key, default_window) in [
        ("primary", QuotaWindow::FiveHour),
        ("secondary", QuotaWindow::Weekly),
    ] {
        if let Some(win_obj) = rl.get(key).and_then(Value::as_object) {
            let used_pct = win_obj
                .get("used_percent")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let resets_at = win_obj
                .get("resets_at")
                .and_then(Value::as_i64)
                .and_then(|secs| Utc.timestamp_opt(secs, 0).single());
            out.push(QuotaSnapshot {
                provider: "codex".to_owned(),
                limit_id: limit_id.to_owned(),
                window: default_window,
                used_pct,
                resets_at,
                plan: plan.clone(),
                basis: TrustLevel::Exact,
                observed_at,
                origin: String::new(),
            });
        }
    }
    (out, is_rate_limited)
}

/// Parses Codex's own usage endpoint (`/backend-api/wham/usage`, read with the ChatGPT sign-in).
///
/// The reply carries the same 5-hour and weekly windows as the session logs, so idle accounts
/// still show a fresh reading and an early reset. Rows use the session logs' `codex` limit id.
#[must_use]
pub fn parse_wham_usage(body: &Value, observed_at: DateTime<Utc>) -> Vec<QuotaSnapshot> {
    let Some(rl) = body.get("rate_limit").and_then(Value::as_object) else {
        return Vec::new();
    };
    let plan = body
        .get("plan_type")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let mut out = Vec::new();
    for (key, fallback) in [
        ("primary_window", QuotaWindow::FiveHour),
        ("secondary_window", QuotaWindow::Weekly),
    ] {
        let Some(win) = rl.get(key).and_then(Value::as_object) else {
            continue;
        };
        let Some(used_pct) = win.get("used_percent").and_then(Value::as_f64) else {
            continue;
        };
        let window = match win.get("limit_window_seconds").and_then(Value::as_i64) {
            Some(18_000) => QuotaWindow::FiveHour,
            Some(604_800) => QuotaWindow::Weekly,
            _ => fallback,
        };
        let resets_at = win
            .get("reset_at")
            .and_then(Value::as_i64)
            .and_then(|secs| Utc.timestamp_opt(secs, 0).single());
        out.push(QuotaSnapshot {
            provider: "codex".to_owned(),
            limit_id: "codex".to_owned(),
            window,
            used_pct,
            resets_at,
            plan: plan.clone(),
            basis: TrustLevel::Exact,
            observed_at,
            origin: String::new(),
        });
    }
    out
}

/// Extracts the 36-char session UUID from a Codex rollout filename
/// (`rollout-YYYY-MM-DDTHH-MM-SS-<uuid>.jsonl`), or falls back to the file stem.
#[must_use]
pub fn codex_session_id_from_path(path: &str) -> &str {
    let stem = fallback_id_from_path(path);
    if stem.len() >= 36 {
        let candidate = &stem[stem.len() - 36..];
        let bytes = candidate.as_bytes();
        if bytes[8] == b'-' && bytes[13] == b'-' && bytes[18] == b'-' && bytes[23] == b'-' {
            return candidate;
        }
    }
    stem
}

//! Pure adapter for Noyce's own record of chats with agents that speak ACP
//! (`noyce_pty::acp_log` writes it). It holds messages, the titles of tool steps and how each
//! turn ended. These agents report no usage Noyce could count, so there are no usage records.

use crate::activity::tool_event;
use crate::{FileCtx, FileKind, ParsedBatch, SourceAdapter};
use chrono::{DateTime, Utc};
use noyce_core::{
    ActivityEvent, ActivityKind, AgentId, ChatEvent, ChatRole, Project, Session, SessionState,
    Surface,
};
use serde_json::Value;

/// Parser for `<noyce home>/acp/<conversation>.jsonl`.
#[derive(Debug, Default)]
pub struct AcpAdapter;

impl AcpAdapter {
    /// Creates a new adapter instance.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl SourceAdapter for AcpAdapter {
    fn agent_id(&self) -> AgentId {
        AgentId::Acp
    }

    fn file_kind(&self) -> FileKind {
        FileKind::AppendOnlyJsonl
    }

    fn parse(&mut self, ctx: &FileCtx, chunk: &[u8]) -> ParsedBatch {
        let mut batch = ParsedBatch::default();
        let native = ctx
            .source_path
            .rsplit(['/', '\\'])
            .next()
            .and_then(|name| name.strip_suffix(".jsonl"))
            .unwrap_or("acp");
        let session_id = Session::compose_id(AgentId::Acp, native);
        let mut cwd = ctx.fallback_cwd.clone().unwrap_or_else(|| ".".to_owned());
        let mut state = ctx.fallback_state.unwrap_or(SessionState::Idle);
        let mut seen: Option<(DateTime<Utc>, DateTime<Utc>)> = None;
        let mut offset = ctx.source_offset;

        for raw in chunk.split_inclusive(|byte| *byte == b'\n') {
            let at = offset;
            offset += raw.len() as u64;
            let line = raw.trim_ascii();
            if line.is_empty() {
                continue;
            }
            let Ok(value) = serde_json::from_slice::<Value>(line) else {
                batch.parse_errors += 1;
                continue;
            };
            let text = |key: &str| value.get(key).and_then(Value::as_str).unwrap_or_default();
            let Ok(time) = DateTime::parse_from_rfc3339(text("at")) else {
                batch.parse_errors += 1;
                continue;
            };
            let time = time.to_utc();
            seen = Some((seen.map_or(time, |(first, _)| first), time));
            let index = i64::try_from(at).unwrap_or(i64::MAX);
            let mut activity = |kind, tool: Option<&str>, summary: &str| {
                batch.activity_events.push(ActivityEvent {
                    session_id: session_id.clone(),
                    timestamp: time,
                    kind,
                    tool_name: tool.map(str::to_owned),
                    summary_redacted: Some(summary.to_owned()),
                    duration_ms: None,
                });
            };
            match text("type") {
                // Written when the agent starts: no turn of an earlier start still runs.
                "session" => {
                    if !text("cwd").is_empty() {
                        text("cwd").clone_into(&mut cwd);
                    }
                    state = SessionState::Idle;
                }
                kind @ ("user" | "assistant") => {
                    state = SessionState::Thinking;
                    batch.chat_events.push(ChatEvent {
                        event_id: format!("{session_id}:{at}"),
                        session_id: session_id.clone(),
                        turn_index: index,
                        role: if kind == "user" {
                            ChatRole::User
                        } else {
                            ChatRole::Assistant
                        },
                        content: text("text").to_owned(),
                        tool_name: None,
                        status: None,
                        created_at: time,
                    });
                }
                "tool" => {
                    state = SessionState::Thinking;
                    activity(ActivityKind::ToolEnd, Some(text("tool")), text("title"));
                    batch.chat_events.push(tool_event(
                        &session_id,
                        &at.to_string(),
                        index,
                        text("tool"),
                        text("title"),
                        time,
                    ));
                }
                "done" => state = SessionState::Idle,
                // A limit counts as an error here, not as one Noyce waits for: the agent reports
                // no time it comes back, so the person decides when to try again.
                "error" => {
                    state = SessionState::Error;
                    activity(ActivityKind::Error, None, text("text"));
                }
                _ => {}
            }
        }

        if let Some((started_at, last_event_at)) = seen {
            let project = Project::from_origin(None, &cwd, None);
            batch.sessions.push(Session {
                id: session_id,
                agent: AgentId::Acp,
                surface: Surface::Cli,
                project_id: project.id.clone(),
                parent_session_id: None,
                model: None,
                title: None,
                state,
                pid: None,
                started_at,
                last_event_at,
            });
            batch.projects.push(project);
        }
        batch
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &[u8] = include_bytes!("../../../fixtures/acp/log/chat.jsonl");

    fn parse(offset: usize, chunk: &[u8], state: Option<SessionState>) -> ParsedBatch {
        let ctx = FileCtx {
            source_path: "/home/user/.noyce/acp/sess-1.jsonl".to_owned(),
            source_offset: offset as u64,
            fallback_state: state,
            ..FileCtx::default()
        };
        AcpAdapter::new().parse(&ctx, chunk)
    }

    #[test]
    fn a_recorded_chat_is_messages_steps_and_a_state_and_never_usage() {
        let batch = parse(0, LOG, None);
        let said: Vec<(ChatRole, &str)> = batch
            .chat_events
            .iter()
            .map(|event| (event.role, event.content.as_str()))
            .collect();
        assert_eq!(
            said,
            [
                (ChatRole::User, "Run the tests"),
                (ChatRole::Assistant, "I will run them."),
                (ChatRole::Tool, "cargo test"),
                (ChatRole::Assistant, "All of them pass."),
                (ChatRole::User, "And the docs?"),
            ]
        );
        assert_eq!(batch.sessions[0].id, "acp:sess-1");
        assert_eq!(batch.sessions[0].state, SessionState::Error);
        assert_eq!(batch.activity_events[1].kind, ActivityKind::Error);
        assert!(batch.usage_records.is_empty() && batch.quota_snapshots.is_empty());
        // The one cut line and the one without a time are counted, not fatal.
        assert_eq!(batch.parse_errors, 2);
    }

    #[test]
    fn reading_the_log_in_two_parts_gives_the_same_events() {
        let cut = LOG
            .iter()
            .position(|byte| *byte == b'\n')
            .expect("a line end")
            + 1;
        let ids = |batch: &ParsedBatch| -> Vec<String> {
            batch
                .chat_events
                .iter()
                .map(|event| event.event_id.clone())
                .collect()
        };
        let whole = ids(&parse(0, LOG, None));
        let first = parse(0, &LOG[..cut], None);
        let rest = parse(cut, &LOG[cut..], Some(first.sessions[0].state));
        assert_eq!(whole, [ids(&first), ids(&rest)].concat());
    }
}

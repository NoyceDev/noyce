//! Pure, deterministic log adapter for OpenCode JSONL sessions.

use crate::{FileCtx, FileKind, ParsedBatch, SourceAdapter};
use chrono::{DateTime, Utc};
use noyce_core::{
    ActivityEvent, ActivityKind, AgentId, ChatEvent, ChatRole, Project, Session, SessionState,
    Surface, UsageRecord,
    pricing::{TokenBreakdown, calculate_cost},
};
use serde_json::Value;
use std::collections::HashSet;

/// Pure log parser for OpenCode append-only `.jsonl` session logs.
#[derive(Debug, Default)]
pub struct OpenCodeAdapter;

impl OpenCodeAdapter {
    /// Creates a new OpenCode adapter instance.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

fn parse_ts(raw: Option<&str>) -> Option<DateTime<Utc>> {
    raw.and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|dt| dt.with_timezone(&Utc))
}

impl SourceAdapter for OpenCodeAdapter {
    fn agent_id(&self) -> AgentId {
        AgentId::OpenCode
    }

    fn file_kind(&self) -> FileKind {
        FileKind::AppendOnlyJsonl
    }

    fn parse(&mut self, ctx: &FileCtx, chunk: &[u8]) -> ParsedBatch {
        let mut batch = ParsedBatch::default();
        let text = String::from_utf8_lossy(chunk);
        let mut native_id = ctx
            .source_path
            .rsplit(['/', '\\'])
            .next()
            .and_then(|n| n.strip_suffix(".jsonl"))
            .unwrap_or("opencode")
            .to_owned();
        let mut project_cwd = ctx.fallback_cwd.clone().unwrap_or_else(|| ".".to_owned());
        let mut session_model = ctx.fallback_model.clone();
        let mut started_at: Option<DateTime<Utc>> = None;
        let mut last_event_at: Option<DateTime<Utc>> = None;
        let mut session_state: Option<SessionState> = None;
        let mut seen_projects = HashSet::new();

        for (idx, raw_line) in text.lines().enumerate() {
            let line = raw_line.trim();
            if line.is_empty() {
                continue;
            }
            let Ok(val) = serde_json::from_str::<Value>(line) else {
                batch.parse_errors += 1;
                continue;
            };
            let kind = val.get("type").and_then(Value::as_str).unwrap_or("");
            let ts =
                parse_ts(val.get("timestamp").and_then(Value::as_str)).unwrap_or_else(Utc::now);
            if started_at.is_none() {
                started_at = Some(ts);
            }
            last_event_at = Some(ts);

            if let Some(cwd) = val.get("cwd").and_then(Value::as_str)
                && !cwd.is_empty()
            {
                project_cwd = cwd.to_owned();
            }
            if let Some(model) = val.get("model").and_then(Value::as_str)
                && !model.is_empty()
            {
                session_model = Some(model.to_owned());
            }

            if kind == "session" {
                if let Some(id) = val.get("id").and_then(Value::as_str)
                    && !id.is_empty()
                {
                    native_id = id.to_owned();
                }
                continue;
            }

            let session_id = Session::compose_id(AgentId::OpenCode, &native_id);
            let event_id = val.get("id").and_then(Value::as_str).map_or_else(
                || format!("line-{}", ctx.source_offset + idx as u64),
                str::to_owned,
            );
            let turn_index = i64::try_from(ctx.source_offset + idx as u64).unwrap_or(i64::MAX);

            match kind {
                "user" | "assistant" => {
                    let role = if kind == "user" {
                        ChatRole::User
                    } else {
                        ChatRole::Assistant
                    };
                    if let Some(content) = val.get("content").and_then(Value::as_str)
                        && !content.trim().is_empty()
                    {
                        batch.chat_events.push(ChatEvent {
                            event_id: format!("opencode:{native_id}:{event_id}"),
                            session_id: session_id.clone(),
                            turn_index,
                            role,
                            content: content.to_owned(),
                            tool_name: None,
                            status: None,
                            created_at: ts,
                        });
                    }
                    if kind == "assistant"
                        && let Some(tokens) = val.get("tokens").and_then(Value::as_object)
                    {
                        let input_tokens = tokens.get("input").and_then(Value::as_u64).unwrap_or(0);
                        let output_tokens =
                            tokens.get("output").and_then(Value::as_u64).unwrap_or(0);
                        let cache_read_tokens = tokens
                            .get("cache_read")
                            .and_then(Value::as_u64)
                            .unwrap_or(0);
                        let cache_write_5m_tokens = tokens
                            .get("cache_write")
                            .and_then(Value::as_u64)
                            .unwrap_or(0);
                        if input_tokens > 0
                            || output_tokens > 0
                            || cache_read_tokens > 0
                            || cache_write_5m_tokens > 0
                        {
                            let model = session_model
                                .clone()
                                .unwrap_or_else(|| "unknown".to_owned());
                            // OpenCode reports tokens; the price list turns them into a cost so
                            // spending limits work for it as for every other agent.
                            let eval = calculate_cost(
                                &model,
                                &TokenBreakdown {
                                    input_tokens,
                                    output_tokens,
                                    reasoning_tokens: 0,
                                    cache_read_tokens,
                                    cache_write_5m_tokens,
                                    cache_write_1h_tokens: 0,
                                },
                                ts,
                            );
                            batch.usage_records.push(UsageRecord {
                                dedup_key: format!("opencode:{native_id}:{event_id}"),
                                session_id: session_id.clone(),
                                timestamp: ts,
                                model,
                                input_tokens,
                                output_tokens,
                                reasoning_tokens: 0,
                                cache_read_tokens,
                                cache_write_5m_tokens,
                                cache_write_1h_tokens: 0,
                                context_tokens: input_tokens + cache_read_tokens,
                                context_window: eval.context_window,
                                cost_usd: eval.cost_usd,
                                cache_savings_usd: eval.cache_savings_usd,
                                cost_basis: eval.cost_basis,
                                pricing_version: eval.pricing_version,
                            });
                        }
                    }
                }
                "error" | "rate_limit" => {
                    let is_limit =
                        kind == "rate_limit" || crate::json_value_mentions_rate_limit(&val);
                    session_state = Some(SessionState::Error);
                    batch.activity_events.push(ActivityEvent {
                        session_id: session_id.clone(),
                        timestamp: ts,
                        kind: if is_limit {
                            ActivityKind::RateLimited
                        } else {
                            ActivityKind::Error
                        },
                        tool_name: session_model.clone(),
                        summary_redacted: Some(if is_limit {
                            "OpenCode rate limit reached".to_owned()
                        } else {
                            "OpenCode error".to_owned()
                        }),
                        duration_ms: None,
                    });
                }
                _ if val.get("error").is_some() => {
                    let is_limit = crate::json_value_mentions_rate_limit(&val);
                    session_state = Some(SessionState::Error);
                    batch.activity_events.push(ActivityEvent {
                        session_id: session_id.clone(),
                        timestamp: ts,
                        kind: if is_limit {
                            ActivityKind::RateLimited
                        } else {
                            ActivityKind::Error
                        },
                        tool_name: session_model.clone(),
                        summary_redacted: Some(if is_limit {
                            "OpenCode rate limit reached".to_owned()
                        } else {
                            "OpenCode error".to_owned()
                        }),
                        duration_ms: None,
                    });
                }
                _ => {}
            }
        }

        if let (Some(start), Some(last)) = (started_at, last_event_at) {
            let project = Project::from_origin(None, &project_cwd, None);
            let session_id = Session::compose_id(AgentId::OpenCode, &native_id);
            if seen_projects.insert(project.id.clone()) {
                batch.projects.push(project.clone());
            }
            batch.sessions.push(Session {
                id: session_id,
                agent: AgentId::OpenCode,
                surface: Surface::Cli,
                project_id: project.id,
                parent_session_id: None,
                model: session_model,
                title: None,
                state: session_state
                    .or(ctx.fallback_state)
                    .unwrap_or(SessionState::Idle),
                pid: None,
                started_at: start,
                last_event_at: last,
            });
        }

        batch
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use noyce_core::TrustLevel;

    #[test]
    fn parses_golden_opencode_fixture_and_prices_reported_tokens() {
        let bytes = include_bytes!("../../../fixtures/opencode/sample.jsonl");
        let mut adapter = OpenCodeAdapter::new();
        let batch = adapter.parse(
            &FileCtx {
                source_path: "fixtures/opencode/sample.jsonl".into(),
                ..FileCtx::default()
            },
            bytes,
        );
        assert_eq!(batch.parse_errors, 0);
        assert_eq!(batch.sessions.len(), 1);
        assert_eq!(batch.sessions[0].agent, AgentId::OpenCode);
        assert_eq!(batch.chat_events.len(), 3);
        // Only msg-2 has observed token metadata; msg-3 omits usage rather than inventing numbers.
        assert_eq!(batch.usage_records.len(), 1);
        assert_eq!(batch.usage_records[0].input_tokens, 1200);
        assert_eq!(
            batch.usage_records[0].dedup_key,
            "opencode:opencode-sess-01:msg-2"
        );
        // Its tokens are priced from the price list, so spending limits can judge the chat.
        assert_eq!(batch.usage_records[0].cost_basis, TrustLevel::Estimated);
        assert!(batch.usage_records[0].cost_usd > 0.0);
    }

    #[test]
    fn tolerates_corrupted_truncated_lines_crlf_and_duplicates() {
        let lf = "{\"type\":\"session\",\"id\":\"s1\",\"timestamp\":\"2026-12-01T10:00:00Z\"}\n{bad json\n{\"type\":\"assistant\",\"id\":\"m1\",\"timestamp\":\"2026-12-01T10:00:01Z\",\"content\":\"hi\",\"tokens\":{\"input\":5,\"output\":2}}\n{\"type\":\"assistant\",\"trunc";
        let crlf = lf.replace('\n', "\r\n");

        let mut a1 = OpenCodeAdapter::new();
        let mut a2 = OpenCodeAdapter::new();
        let b1 = a1.parse(&FileCtx::default(), lf.as_bytes());
        let b2 = a2.parse(&FileCtx::default(), crlf.as_bytes());

        assert_eq!(b1.parse_errors, 2);
        assert_eq!(b2.parse_errors, 2);
        assert_eq!(b1.usage_records.len(), 1);
        assert_eq!(b1.usage_records[0].dedup_key, b2.usage_records[0].dedup_key);
    }
}

//! Native chat labels from supported transcript and session-index metadata.

use noyce_core::AgentId;
use serde_json::Value;
use std::collections::BTreeMap;

/// Reads bounded, redacted native labels without interpreting prompt text as metadata.
#[must_use]
pub fn native_session_titles(agent: AgentId, bytes: &[u8]) -> BTreeMap<String, String> {
    let values = serde_json::from_slice::<Value>(bytes).map_or_else(
        |_| {
            bytes
                .split(|byte| *byte == b'\n')
                .filter_map(|line| serde_json::from_slice(line).ok())
                .collect()
        },
        |value| vec![value],
    );
    let mut labels: BTreeMap<String, (u8, String)> = BTreeMap::new();
    for value in &values {
        let entries = value
            .get("entries")
            .and_then(Value::as_array)
            .map_or_else(|| std::slice::from_ref(value), Vec::as_slice);
        for entry in entries {
            let entry = if agent == AgentId::Codex
                && entry.get("type").and_then(Value::as_str) == Some("session_meta")
            {
                entry.get("payload").unwrap_or(entry)
            } else {
                entry
            };
            let id = match agent {
                AgentId::Codex => entry.get("id"),
                AgentId::ClaudeCode => entry.get("sessionId"),
                _ => None,
            }
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty());
            let (title, priority) = match agent {
                AgentId::Codex => (entry.get("thread_name").or_else(|| entry.get("title")), 1),
                AgentId::ClaudeCode => {
                    if let Some(title) = entry.get("customTitle") {
                        (Some(title), 2)
                    } else {
                        (entry.get("summary"), 1)
                    }
                }
                _ => (None, 0),
            };
            let Some((id, title)) = id.zip(title.and_then(Value::as_str)) else {
                continue;
            };
            let title: String = noyce_core::redact::redact_chat_content(title)
                .trim()
                .chars()
                .take(256)
                .collect();
            if title.is_empty() {
                continue;
            }
            let id = noyce_core::Session::compose_id(agent, id);
            if labels.get(&id).is_none_or(|(rank, _)| *rank <= priority) {
                labels.insert(id, (priority, title));
            }
        }
    }
    labels
        .into_iter()
        .map(|(id, (_, title))| (id, title))
        .collect()
}

/// Names Claude Code gave its chats by itself (`ai-title` lines, repeated through a transcript).
/// Kept apart from [`native_session_titles`]: one may only name a chat that has no name, so a
/// later repeat never replaces a name the person chose.
#[must_use]
pub fn generated_session_titles(agent: AgentId, bytes: &[u8]) -> BTreeMap<String, String> {
    if agent != AgentId::ClaudeCode {
        return BTreeMap::new();
    }
    bytes
        .split(|byte| *byte == b'\n')
        .filter(|line| line.windows(9).any(|part| part == b"\"aiTitle\""))
        .filter_map(|line| serde_json::from_slice::<Value>(line).ok())
        .filter(|entry| entry.get("type").and_then(Value::as_str) == Some("ai-title"))
        .filter_map(|entry| {
            let id = entry
                .get("sessionId")?
                .as_str()
                .filter(|id| !id.is_empty())?;
            let title = entry.get("aiTitle")?.as_str()?;
            Some((noyce_core::Session::compose_id(agent, id), title.to_owned()))
        })
        .collect()
}

pub(crate) fn apply_native_titles(batch: &mut crate::ParsedBatch, agent: AgentId, bytes: &[u8]) {
    let labels = native_session_titles(agent, bytes);
    for session in &mut batch.sessions {
        if let Some(title) = labels.get(&session.id) {
            session.title = Some(title.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn anonymized_native_codex_index_has_a_saved_label() {
        let labels = native_session_titles(
            AgentId::Codex,
            include_bytes!("../../../fixtures/codex/2026-11-01/session_index.jsonl"),
        );
        insta::assert_json_snapshot!(labels, @r#"
        {
          "codex:id_0001": "[REDACTED]"
        }
        "#);
    }
    #[test]
    fn codex_index_renames_and_malformed_lines_are_handled() {
        let labels = native_session_titles(AgentId::Codex, b"{\"id\":\"saved\",\"thread_name\":\"Old\"}\ninvalid\n{\"id\":\"saved\",\"thread_name\":\"Renamed chat\"}\n");
        assert_eq!(labels["codex:saved"], "Renamed chat");
    }
    #[test]
    fn claude_generated_names_are_read_apart_from_chosen_ones() {
        let log = b"{\"type\":\"user\",\"sessionId\":\"s\",\"message\":{\"content\":\"the \\\"aiTitle\\\" field\"}}\nbroken \"aiTitle\"\n{\"type\":\"ai-title\",\"aiTitle\":\"Fix the login\",\"sessionId\":\"s\"}\r\n";
        let labels = generated_session_titles(AgentId::ClaudeCode, log);
        assert_eq!(labels.len(), 1);
        assert_eq!(labels["claude-code:s"], "Fix the login");
        assert!(native_session_titles(AgentId::ClaudeCode, log).is_empty());
        assert!(generated_session_titles(AgentId::Codex, log).is_empty());
    }
    #[test]
    fn claude_custom_name_beats_generated_summary_and_secrets_are_redacted() {
        let labels = native_session_titles(AgentId::ClaudeCode, br#"{"entries":[{"sessionId":"saved","customTitle":"My chat --token secret"},{"sessionId":"saved","summary":"Generated summary"}]}"#);
        assert_eq!(labels["claude-code:saved"], "My chat --token <REDACTED>");
    }
}

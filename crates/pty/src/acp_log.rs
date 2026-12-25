//! Noyce's own record of a chat with an agent that speaks ACP.
//!
//! The protocol keeps no history Noyce could read, so the host writes what the chat shows:
//! messages, the title of each tool step, and how each turn ended. Everything is redacted
//! first; tool output and file contents are never written. `noyce_adapters::acp` reads the file
//! like any other agent's log.

use noyce_core::redact::{redact_chat_content, redact_summary};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};

/// One chat's log, append-only.
pub(crate) struct AcpLog {
    path: PathBuf,
    /// The agent's message so far, written once it is complete.
    said: String,
    said_id: Option<String>,
    /// Steps that started and have not ended, `(kind, title)` by tool call id.
    steps: HashMap<String, (String, String)>,
}

fn file(home: &Path, native: &str) -> PathBuf {
    home.join("acp").join(format!("{native}.jsonl"))
}

/// The saved agent (a CLI profile id) that a chat ran, to start it again.
#[must_use]
pub fn saved_profile(native: &str) -> Option<String> {
    if !crate::protocol_host::valid_native_id(native) {
        return None;
    }
    let text = std::fs::read_to_string(file(&noyce_platform::noyce_home(), native)).ok()?;
    let first: Value = serde_json::from_str(text.lines().next()?).ok()?;
    first["profile"].as_str().map(str::to_owned)
}

impl AcpLog {
    /// Opens the log of the conversation `native` and names its folder and agent in it.
    pub(crate) fn open(home: &Path, native: &str, cwd: &str, profile: &str) -> Self {
        let log = Self {
            path: file(home, native),
            said: String::new(),
            said_id: None,
            steps: HashMap::new(),
        };
        if let Some(folder) = log.path.parent() {
            let _ = std::fs::create_dir_all(folder);
        }
        if !log.path.exists() {
            let _ = noyce_platform::write_private_file(&log.path, b"");
        }
        log.write(json!({"type": "session", "cwd": cwd, "profile": profile}));
        log
    }

    /// Fail open: a full disk costs the history, never the chat.
    fn write(&self, mut line: Value) {
        line["at"] = json!(chrono::Utc::now().to_rfc3339());
        let written = std::fs::OpenOptions::new()
            .append(true)
            .open(&self.path)
            .and_then(|mut file| file.write_all(format!("{line}\n").as_bytes()));
        if let Err(error) = written {
            tracing::warn!(%error, "could not record a chat message");
        }
    }

    fn finish_message(&mut self) {
        let said = std::mem::take(&mut self.said);
        self.said_id = None;
        if !said.trim().is_empty() {
            self.write(json!({"type": "assistant", "text": redact_chat_content(said.trim())}));
        }
    }

    /// The person's message.
    pub(crate) fn asked(&mut self, text: &str) {
        self.finish_message();
        self.write(json!({"type": "user", "text": redact_chat_content(text)}));
    }

    /// One `session/update` of the agent.
    pub(crate) fn update(&mut self, update: &Value) {
        let text = |key: &str| update.get(key).and_then(Value::as_str);
        let id = text("toolCallId").unwrap_or_default().to_owned();
        match text("sessionUpdate") {
            Some("agent_message_chunk") => {
                let message = text("messageId").map(str::to_owned);
                if message.is_some() && self.said_id.is_some() && message != self.said_id {
                    self.finish_message();
                }
                self.said_id = message.or(self.said_id.take());
                let said = update.pointer("/content/text").and_then(Value::as_str);
                self.said.push_str(said.unwrap_or_default());
            }
            Some(kind @ ("tool_call" | "tool_call_update")) => {
                if kind == "tool_call" {
                    self.finish_message();
                }
                let known = self.steps.remove(&id);
                if known.is_none() && kind == "tool_call_update" {
                    return;
                }
                let (tool, title) = known.unwrap_or_default();
                let step = (
                    text("kind").map_or(tool, str::to_owned),
                    text("title")
                        .or_else(|| text("name"))
                        .map_or(title, str::to_owned),
                );
                match text("status") {
                    Some(status @ ("completed" | "failed")) => self.step(&step, status),
                    _ => {
                        self.steps.insert(id, step);
                    }
                }
            }
            _ => {}
        }
    }

    fn step(&self, (tool, title): &(String, String), status: &str) {
        let tool = if tool.is_empty() { "tool" } else { tool };
        // The two are shown side by side, so neither repeats the other.
        self.write(
            json!({"type": "tool", "tool": redact_summary("", tool), "title": redact_summary("", title), "status": status}),
        );
    }

    /// The turn ended the way `reason` says (an ACP stop reason).
    pub(crate) fn ended(&mut self, reason: &str) {
        self.finish_message();
        for step in std::mem::take(&mut self.steps).into_values() {
            self.step(&step, "cancelled");
        }
        self.write(json!({"type": "done", "reason": reason}));
    }

    /// The turn, or the agent, failed.
    pub(crate) fn failed(&mut self, text: &str, limit: bool) {
        self.finish_message();
        self.steps.clear();
        self.write(json!({"type": "error", "limit": limit, "text": redact_summary("", text)}));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_record_holds_what_the_chat_shows_and_nothing_secret() {
        let home = tempfile::tempdir().expect("home");
        let mut log = AcpLog::open(home.path(), "s-1", "/work", "cli-1");
        log.asked("Use the key sk-ant-REDACTED now");
        for update in [
            json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "On "}}),
            json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "it."}}),
            json!({"sessionUpdate": "tool_call", "toolCallId": "t1", "kind": "execute", "title": "cargo test", "status": "pending"}),
            json!({"sessionUpdate": "tool_call_update", "toolCallId": "t1", "status": "completed",
                "content": [{"type": "content", "content": {"type": "text", "text": "the output"}}]}),
            json!({"sessionUpdate": "tool_call_update", "toolCallId": "unknown", "status": "completed"}),
            json!({"sessionUpdate": "agent_message_chunk", "messageId": "a", "content": {"type": "text", "text": "One."}}),
            json!({"sessionUpdate": "agent_message_chunk", "messageId": "b", "content": {"type": "text", "text": "Two."}}),
        ] {
            log.update(&update);
        }
        log.ended("end_turn");
        log.failed("Usage limit reached", true);
        let text = std::fs::read_to_string(file(home.path(), "s-1")).expect("log");
        assert!(
            !text.contains("abcdefghijklmnop") && !text.contains("the output"),
            "{text}"
        );
        let lines: Vec<Value> = text
            .lines()
            .map(|line| serde_json::from_str(line).expect("json"))
            .collect();
        let kinds: Vec<&str> = lines.iter().filter_map(|l| l["type"].as_str()).collect();
        assert_eq!(
            kinds,
            [
                "session",
                "user",
                "assistant",
                "tool",
                "assistant",
                "assistant",
                "done",
                "error"
            ]
        );
        assert_eq!(lines[2]["text"], "On it.");
        assert_eq!(
            (&lines[3]["tool"], &lines[3]["title"]),
            (&json!("execute"), &json!("cargo test"))
        );
        assert_eq!(
            (&lines[4]["text"], &lines[5]["text"]),
            (&json!("One."), &json!("Two."))
        );
        assert_eq!(lines[7]["text"], "Usage limit reached");
    }
}

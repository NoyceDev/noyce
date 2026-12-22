//! Tool steps as adapters report them.

use crate::TrustLevel;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Longest shell command kept.
pub const MAX_COMMAND: usize = 200;
/// Longest search pattern kept.
pub const MAX_QUERY: usize = 120;
/// Longest error line kept.
pub const MAX_ERROR_LINE: usize = 160;
/// Longest todo text kept.
pub const MAX_TODO: usize = 200;
/// Most failing test names kept per run.
pub const MAX_FAILING: usize = 10;

/// An enum stored and sent as a fixed word per variant.
macro_rules! word_enum {
    ($(#[$meta:meta])* $name:ident { $($(#[$vmeta:meta])* $variant:ident => $word:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name { $($(#[$vmeta])* $variant),+ }

        impl $name {
            /// Every value.
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            /// Wire and storage representation.
            #[must_use]
            pub const fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $word),+ }
            }

            /// Reads a stored word back.
            #[must_use]
            pub fn parse(raw: &str) -> Option<Self> {
                match raw { $($word => Some(Self::$variant),)+ _ => None }
            }
        }
    };
}

pub(crate) use word_enum;

word_enum! {
    /// What kind of work a tool call did.
    StepClass {
        /// Read a file.
        Read => "read",
        /// Changed part of a file.
        Edit => "edit",
        /// Wrote a whole file.
        Write => "write",
        /// Deleted a file.
        Delete => "delete",
        /// Ran a command.
        Shell => "shell",
        /// Searched or listed files.
        Search => "search",
        /// Read the web.
        Web => "web",
        /// Updated the agent's own task list.
        Todo => "todo",
        /// Started or steered a subagent.
        Subagent => "subagent",
        /// Called an MCP server's tool.
        Mcp => "mcp",
        /// Anything else.
        Other => "other",
    }
}

word_enum! {
    /// How a tool call ended.
    StepOutcome {
        /// It succeeded.
        Ok => "ok",
        /// It failed.
        Failed => "failed",
        /// The log does not say, or it has not finished.
        Unknown => "unknown",
    }
}

word_enum! {
    /// Where a task on the agent's list stands.
    TodoStatus {
        /// Not started.
        Open => "open",
        /// Being worked on.
        InProgress => "in_progress",
        /// Finished.
        Done => "done",
        /// Taken off the list without being done.
        Dropped => "dropped",
    }
}

/// The result of a test run, read from the runner's own summary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestOutcome {
    /// Test runner, e.g. `cargo test`.
    pub runner: String,
    /// Tests that passed, when the summary says.
    pub passed: Option<u32>,
    /// Tests that failed, when the summary says.
    pub failed: Option<u32>,
    /// Redacted names of failing tests, at most [`MAX_FAILING`].
    pub failing: Vec<String>,
    /// Always an estimate: the numbers are read from text.
    pub trust: TrustLevel,
}

/// One task on the agent's own list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodoItem {
    /// Redacted task text.
    pub text: String,
    /// Where it stands.
    pub status: TodoStatus,
}

/// One tool call and how it ended. Holds derived, redacted, bounded facts only, never file
/// contents, diffs or tool output.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolStep {
    /// Session the call was made in.
    pub session_id: String,
    /// The agent's id for the call, unique within the session.
    pub call_id: String,
    /// Position of the call in the session's log, as chat events count it.
    pub turn_index: i64,
    /// When the call was made.
    pub started_at: DateTime<Utc>,
    /// When its result was logged; `None` while it has none.
    pub ended_at: Option<DateTime<Utc>>,
    /// Kind of work.
    pub class: StepClass,
    /// The agent's name for the tool.
    pub tool_name: String,
    /// Files it acted on.
    pub paths: Vec<String>,
    /// Redacted shell command.
    pub command: Option<String>,
    /// Redacted search pattern.
    pub query: Option<String>,
    /// How it ended.
    pub outcome: StepOutcome,
    /// Exit code, when the log carries one.
    pub exit_code: Option<i32>,
    /// Test results, when it ran tests.
    pub test: Option<TestOutcome>,
    /// First line that says what went wrong, redacted.
    pub error_line: Option<String>,
    /// The whole task list after a [`StepClass::Todo`] call.
    pub todos: Option<Vec<TodoItem>>,
    /// The agent's id for a command that is still running, which later calls poll.
    #[serde(default)]
    pub handle: Option<String>,
}

/// The kind of work a tool does, from the name its agent gives it.
#[must_use]
pub fn classify_tool(tool_name: &str) -> StepClass {
    let name = tool_name.to_ascii_lowercase();
    if name.starts_with("mcp__") || name == "call_mcp_tool" {
        return StepClass::Mcp;
    }
    match name.as_str() {
        "read" | "view_file" | "read_file" | "notebookread" | "view_image"
        | "view_file_outline" | "view_code_item" => StepClass::Read,
        "edit"
        | "multiedit"
        | "notebookedit"
        | "apply_patch"
        | "patch"
        | "edit_file"
        | "replace_file_content"
        | "multi_replace_file_content" => StepClass::Edit,
        "write" | "write_file" | "write_to_file" | "create_file" => StepClass::Write,
        "delete" | "delete_file" | "remove_file" => StepClass::Delete,
        "bash"
        | "powershell"
        | "shell"
        | "local_shell"
        | "exec_command"
        | "shell_command"
        | "run_command"
        | "run_terminal_command" => StepClass::Shell,
        "grep" | "glob" | "ls" | "list" | "grep_search" | "codebase_search" | "find_by_name"
        | "list_dir" | "search_files" => StepClass::Search,
        "webfetch" | "websearch" | "web_search" | "search_web" | "web__run"
        | "read_url_content" => StepClass::Web,
        "todowrite" | "todoread" | "taskcreate" | "taskupdate" | "update_plan" | "update_steps" => {
            StepClass::Todo
        }
        "task" | "agent" | "spawn_agent" | "invoke_subagent" => StepClass::Subagent,
        _ => StepClass::Other,
    }
}

/// `text` with secrets masked, trimmed and cut to `max_chars`. Masks first, so a secret on the
/// cut is never left in part.
#[must_use]
pub fn bounded_redacted(text: &str, max_chars: usize) -> String {
    crate::redact::redact_chat_content(text.trim())
        .chars()
        .take(max_chars)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_known_tools() {
        use StepClass::*;
        for (name, class) in [
            ("Read", Read),
            ("view_file", Read),
            ("Edit", Edit),
            ("MultiEdit", Edit),
            ("NotebookEdit", Edit),
            ("apply_patch", Edit),
            ("replace_file_content", Edit),
            ("Write", Write),
            ("write_to_file", Write),
            ("delete_file", Delete),
            ("Bash", Shell),
            ("PowerShell", Shell),
            ("shell", Shell),
            ("local_shell", Shell),
            ("exec_command", Shell),
            ("run_command", Shell),
            ("Grep", Search),
            ("Glob", Search),
            ("grep_search", Search),
            ("codebase_search", Search),
            ("list_dir", Search),
            ("WebFetch", Web),
            ("WebSearch", Web),
            ("search_web", Web),
            ("TodoWrite", Todo),
            ("TaskCreate", Todo),
            ("update_plan", Todo),
            ("update_steps", Todo),
            ("Task", Subagent),
            ("Agent", Subagent),
            ("spawn_agent", Subagent),
            ("mcp__linear__get_issue", Mcp),
            ("something_new", Other),
        ] {
            assert_eq!(classify_tool(name), class, "{name}");
        }
    }

    #[test]
    fn bounded_redacted_masks_and_cuts() {
        let secret = "sk-ant-api03-abcdefghijklmnopqrstuvwxyz0123456789";
        let long = format!("curl {secret} {}", "é".repeat(500));
        let kept = bounded_redacted(&long, 200);
        assert!(!kept.contains("abcdefghijklmnop"), "{kept}");
        assert_eq!(kept.chars().count(), 200);
        assert_eq!(bounded_redacted("  short  ", 200), "short");
        // A secret crossing the cut is masked before the cut, never left in half.
        let crossing = format!("{} {secret}", "x ".repeat(95));
        assert!(!bounded_redacted(&crossing, 200).contains("sk-ant"));
    }

    #[test]
    fn enums_round_trip_through_storage() {
        for &class in StepClass::ALL {
            assert_eq!(StepClass::parse(class.as_str()), Some(class));
        }
        for &outcome in StepOutcome::ALL {
            assert_eq!(StepOutcome::parse(outcome.as_str()), Some(outcome));
        }
        for &status in TodoStatus::ALL {
            assert_eq!(TodoStatus::parse(status.as_str()), Some(status));
        }
        assert_eq!(StepClass::parse("nope"), None);
    }
}

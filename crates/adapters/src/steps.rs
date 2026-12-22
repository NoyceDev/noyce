//! Pairs tool calls with their results into ledger [`ToolStep`]s, the same way for every agent.
//!
//! Tool output is read here only to derive the outcome, exit code, test counts and one error
//! line, then dropped.

use crate::ParsedBatch;
use crate::test_outcome::{is_test_command, parse_runner_output, strip_ansi};
use chrono::{DateTime, Utc};
use noyce_core::TrustLevel;
use noyce_core::ledger::{
    MAX_COMMAND, MAX_ERROR_LINE, MAX_QUERY, MAX_TODO, StepClass, StepOutcome, TestOutcome,
    TodoItem, TodoStatus, ToolStep, bounded_redacted, classify_tool,
};
use serde_json::Value;

/// Most paths kept for one call.
const MAX_PATHS: usize = 50;
/// Most tasks kept from one list.
const MAX_TODOS: usize = 50;

/// Calls whose result has not been read yet, across chunks of one log.
#[derive(Debug, Default)]
pub(crate) struct Steps {
    open: Vec<ToolStep>,
}

/// What a tool result says, before it is reduced to a step's fields.
#[derive(Debug, Default)]
pub(crate) struct CallResult<'a> {
    /// The agent's own success flag, when its log has one.
    pub failed: Option<bool>,
    /// Exit code of a command.
    pub exit_code: Option<i32>,
    /// Output text.
    pub output: &'a str,
}

impl Steps {
    /// Takes over the calls earlier chunks left unfinished.
    pub(crate) fn resume(&mut self, earlier: &[ToolStep]) {
        for step in earlier {
            if !self.open.iter().any(|s| s.call_id == step.call_id) {
                self.open.push(step.clone());
            }
        }
    }

    /// A call was made.
    pub(crate) fn start(&mut self, step: ToolStep, batch: &mut ParsedBatch) {
        // Put in the batch right away: whoever reads the log now sees the call as unfinished.
        batch.tool_steps.push(step.clone());
        self.open.push(step);
    }

    /// Its result arrived. A result with no known call is ignored.
    pub(crate) fn finish(
        &mut self,
        call_id: &str,
        at: DateTime<Utc>,
        result: &CallResult<'_>,
        batch: &mut ParsedBatch,
    ) {
        let Some(index) = self.open.iter().position(|s| s.call_id == call_id) else {
            return;
        };
        let mut step = self.open.remove(index);
        complete(&mut step, at, result);
        replace(batch, step);
    }

    /// The command keeps running; a later call or notice names it by `handle`.
    pub(crate) fn background(&mut self, call_id: &str, handle: &str, batch: &mut ParsedBatch) {
        if let Some(step) = self.open.iter_mut().find(|s| s.call_id == call_id) {
            step.handle = Some(handle.chars().take(120).collect());
            let step = step.clone();
            replace(batch, step);
        }
    }

    /// The call that started the still-running command `handle`.
    pub(crate) fn running(&self, handle: &str) -> Option<String> {
        self.open
            .iter()
            .find(|s| s.handle.as_deref() == Some(handle) && s.class == StepClass::Shell)
            .map(|s| s.call_id.clone())
    }

    /// The unfinished call `call_id`.
    pub(crate) fn get(&self, call_id: &str) -> Option<&ToolStep> {
        self.open.iter().find(|s| s.call_id == call_id)
    }

    /// Unfinished calls whose id starts with `prefix`, or that wait on it as their handle.
    pub(crate) fn matching(&self, prefix: &str) -> Vec<ToolStep> {
        self.open
            .iter()
            .filter(|s| s.call_id.starts_with(prefix) || s.handle.as_deref() == Some(prefix))
            .cloned()
            .collect()
    }
}

/// Puts `step` in the batch, over the unfinished version of itself if that is there.
fn replace(batch: &mut ParsedBatch, step: ToolStep) {
    let same = |s: &&mut ToolStep| s.call_id == step.call_id && s.session_id == step.session_id;
    match batch.tool_steps.iter_mut().find(same) {
        Some(earlier) => *earlier = step,
        None => batch.tool_steps.push(step),
    }
}

/// Where and when a call was made.
#[derive(Clone, Copy)]
pub(crate) struct CallSite<'a> {
    pub session_id: &'a str,
    pub call_id: &'a str,
    pub turn_index: i64,
    pub at: DateTime<Utc>,
    /// Folder the session worked in, to complete relative paths.
    pub cwd: Option<&'a str>,
}

/// A call as an unfinished step: what it acts on, from its arguments.
pub(crate) fn step_from_call(site: CallSite<'_>, name: &str, input: &Value) -> ToolStep {
    let class = classify_tool(name);
    let text = |keys: &[&str]| {
        keys.iter().find_map(|key| match input.get(*key)? {
            Value::String(text) => Some(text.clone()).filter(|t| !t.trim().is_empty()),
            Value::Array(parts) => {
                let words: Vec<&str> = parts.iter().filter_map(Value::as_str).collect();
                // `["bash", "-lc", "cargo test"]`: the script is the command.
                let shell = words.len() == 3
                    && matches!(words[1], "-lc" | "-c" | "-Command" | "-command" | "/c");
                Some(if shell {
                    words[2].to_owned()
                } else {
                    words.join(" ")
                })
                .filter(|t| !t.trim().is_empty())
            }
            _ => None,
        })
    };
    let raw_command = (class == StepClass::Shell)
        .then(|| text(&["command", "cmd", "CommandLine", "commandLine", "script"]))
        .flatten();
    let query = matches!(class, StepClass::Search | StepClass::Web)
        .then(|| {
            text(&[
                "pattern",
                "query",
                "Query",
                "SearchPattern",
                "Pattern",
                "url",
                "Url",
            ])
        })
        .flatten();
    let mut paths = Vec::new();
    if matches!(
        class,
        StepClass::Read | StepClass::Edit | StepClass::Write | StepClass::Delete
    ) {
        if let Some(path) = text(&[
            "file_path",
            "path",
            "Path",
            "AbsolutePath",
            "TargetFile",
            "notebook_path",
            "filePath",
            "FilePath",
        ]) {
            paths.push(path);
        }
        if let Some(patch) = text(&["patch", "input"]) {
            paths.extend(patch_paths(&patch));
        }
    }
    let list = match name {
        "TaskCreate" | "TaskUpdate" => one_task(input),
        _ if class == StepClass::Todo => todos(input),
        _ => None,
    };
    new_step(
        site,
        class,
        name,
        raw_command.as_deref(),
        query,
        paths,
        list,
    )
}

/// Builds an unfinished step; everything kept is redacted and bounded here.
pub(crate) fn new_step(
    site: CallSite<'_>,
    class: StepClass,
    name: &str,
    raw_command: Option<&str>,
    query: Option<String>,
    paths: Vec<String>,
    todos: Option<Vec<TodoItem>>,
) -> ToolStep {
    ToolStep {
        session_id: site.session_id.to_owned(),
        call_id: site.call_id.to_owned(),
        turn_index: site.turn_index,
        started_at: site.at,
        ended_at: None,
        class,
        tool_name: name.chars().take(80).collect(),
        paths: paths
            .iter()
            .take(MAX_PATHS)
            .map(|path| bounded_redacted(&full_path(path, site.cwd), 400))
            .collect(),
        command: raw_command.map(|command| bounded_redacted(command, MAX_COMMAND)),
        query: query.map(|query| bounded_redacted(&query, MAX_QUERY)),
        outcome: StepOutcome::Unknown,
        exit_code: None,
        // Recognised from the whole command, which is not kept: what is kept may cut it off.
        test: raw_command
            .and_then(is_test_command)
            .map(|runner| TestOutcome {
                runner: runner.to_owned(),
                passed: None,
                failed: None,
                failing: Vec::new(),
                trust: TrustLevel::Estimated,
            }),
        error_line: None,
        todos,
        handle: None,
    }
}

fn complete(step: &mut ToolStep, at: DateTime<Utc>, result: &CallResult<'_>) {
    step.ended_at = Some(at);
    step.handle = None;
    step.exit_code = result.exit_code;
    // "Task #7 created": later calls name the task by its number.
    if step.tool_name == "TaskCreate"
        && let Some(task) = step.todos.as_mut().and_then(|list| list.first_mut())
        && let Some((_, rest)) = result.output.split_once("Task #")
    {
        let number: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if !number.is_empty() {
            task.text = format!("#{number} {}", task.text);
        }
    }
    if let Some(test) = &step.test
        && let Some(counted) = parse_runner_output(&test.runner, result.output)
    {
        step.test = Some(counted);
    }
    // A pipe (`cargo test | tail`) hides the runner's exit code, never its own summary.
    let tests_failed = step
        .test
        .as_ref()
        .is_some_and(|test| test.failed.unwrap_or(0) > 0);
    let failed = tests_failed
        || result.failed == Some(true)
        || result.exit_code.is_some_and(|code| code != 0);
    let counted = step.test.as_ref().is_some_and(|t| t.failed.is_some());
    step.outcome = if failed {
        StepOutcome::Failed
    } else if counted || result.failed.is_some() || result.exit_code.is_some() {
        StepOutcome::Ok
    } else {
        StepOutcome::Unknown
    };
    step.error_line = failed
        .then(|| {
            error_line(result.output).or_else(|| {
                // A refused edit prints no file: its first line is the agent's own reason.
                let edit = matches!(
                    step.class,
                    StepClass::Edit | StepClass::Write | StepClass::Delete
                );
                let reason = result.output.lines().find(|line| !line.trim().is_empty())?;
                edit.then(|| bounded_redacted(reason, MAX_ERROR_LINE))
            })
        })
        .flatten();
}

/// The line that says what went wrong: a Python traceback's last line, else the first line that
/// mentions an error. Any other output may be a file's text, so none of it is kept.
pub(crate) fn error_line(output: &str) -> Option<String> {
    let clean = strip_ansi(output);
    let lines = || {
        clean
            .lines()
            .map(str::trim_end)
            .filter(|line| !line.trim().is_empty() && !line.starts_with("Exit code "))
    };
    let telling = |line: &&str| {
        let lower = line.to_ascii_lowercase();
        [
            "error",
            "failed",
            "panicked",
            "fatal",
            "not found",
            "denied",
            "no such",
            "cannot",
            "can't",
            "could not",
            "unable to",
            "invalid",
            "unexpected",
            "unknown option",
            "refused",
            "timed out",
            "exception",
            "canceled",
            "cancelled",
            "aborted",
            "interrupted",
        ]
        .iter()
        .any(|word| lower.contains(word))
            && ![
                "0 failed",
                "0 errors",
                "errors: 0",
                "failed: 0",
                "failed:     0",
            ]
            .iter()
            .any(|none| lower.contains(none))
    };
    let traceback = lines()
        .skip_while(|line| !line.starts_with("Traceback"))
        .skip(1)
        .find(|line| !line.starts_with(char::is_whitespace));
    traceback
        .or_else(|| lines().find(telling))
        .map(|line| bounded_redacted(line, MAX_ERROR_LINE))
}

/// Files a patch touches, from its headers (`*** Update File: x`, `*** Move to: y`).
pub(crate) fn patch_paths(patch: &str) -> Vec<String> {
    let mut paths: Vec<String> = Vec::new();
    for line in patch.lines() {
        let path = [
            "*** Update File:",
            "*** Add File:",
            "*** Delete File:",
            "*** Move to:",
        ]
        .iter()
        .find_map(|prefix| line.trim().strip_prefix(prefix));
        if let Some(path) = path.map(str::trim)
            && !path.is_empty()
            && !paths.iter().any(|known| known == path)
        {
            paths.push(path.to_owned());
        }
    }
    paths
}

/// The task list a call sets: Claude Code's `todos`, Codex's `plan` or Antigravity's `steps`
/// (a JSON array inside a string).
fn todos(input: &Value) -> Option<Vec<TodoItem>> {
    let items = ["todos", "plan", "steps"]
        .iter()
        .find_map(|key| input.get(*key))?;
    let decoded: Value;
    let items = match items {
        Value::String(text) => {
            decoded = serde_json::from_str(text).ok()?;
            &decoded
        }
        other => other,
    };
    Some(
        items
            .as_array()?
            .iter()
            .filter_map(|item| {
                let text = ["content", "step", "title"]
                    .iter()
                    .find_map(|key| item.get(*key)?.as_str())?;
                Some(TodoItem {
                    text: bounded_redacted(text, MAX_TODO),
                    status: todo_status(item),
                })
            })
            .take(MAX_TODOS)
            .collect(),
    )
}

fn todo_status(item: &Value) -> TodoStatus {
    match item.get("status").and_then(Value::as_str) {
        Some("completed" | "done") => TodoStatus::Done,
        Some("in_progress") => TodoStatus::InProgress,
        Some("deleted" | "cancelled" | "canceled") => TodoStatus::Dropped,
        _ => TodoStatus::Open,
    }
}

/// The task one `TaskCreate` or `TaskUpdate` call of Claude Code is about: its subject, or `#`
/// and its number. An update that leaves the state alone says nothing about the list.
fn one_task(input: &Value) -> Option<Vec<TodoItem>> {
    let text = match input.get("subject").and_then(Value::as_str) {
        Some(subject) if input.get("taskId").is_none() => bounded_redacted(subject, MAX_TODO),
        _ => {
            input.get("status")?;
            let id = input.get("taskId")?;
            let id = id.as_str().map_or_else(|| id.to_string(), str::to_owned);
            format!("#{}", id.chars().take(12).collect::<String>())
        }
    };
    let status = todo_status(input);
    Some(vec![TodoItem { text, status }])
}

/// `path` with `/` separators, completed with the session's folder when it is relative.
fn full_path(path: &str, cwd: Option<&str>) -> String {
    let path = path.trim().trim_start_matches("file://");
    let windows = |p: &str| p.as_bytes().get(1) == Some(&b':') || p.starts_with('\\');
    let absolute = path.starts_with('/') || path.starts_with('~') || windows(path);
    let in_windows = windows(path) || cwd.is_some_and(windows);
    let mut full = match cwd {
        Some(cwd) if !absolute && !cwd.is_empty() && cwd != "/unknown" => {
            let relative = path.strip_prefix("./").unwrap_or(path);
            format!("{}/{relative}", cwd.trim_end_matches(['/', '\\']))
        }
        _ => path.to_owned(),
    };
    if in_windows {
        full = full.replace('\\', "/");
    }
    full
}

/// The value after `label` up to the end of its line or word.
pub(crate) fn number_after(text: &str, label: &str) -> Option<i32> {
    let rest = text.split_once(label)?.1.trim_start();
    let end = rest
        .char_indices()
        .find(|(at, c)| !(c.is_ascii_digit() || (*at == 0 && *c == '-')))
        .map_or(rest.len(), |(at, _)| at);
    rest[..end].parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_error_line_says_what_went_wrong() {
        assert_eq!(
            error_line("Exit code 1\n   Compiling app\nerror[E0425]: cannot find `x`\nerror: could not compile").as_deref(),
            Some("error[E0425]: cannot find `x`")
        );
        assert_eq!(
            error_line("Traceback (most recent call last):\n  File \"a.py\", line 1\n    x()\nKeyError: 'id'\n").as_deref(),
            Some("KeyError: 'id'")
        );
        assert_eq!(
            error_line("test result: ok. 3 passed; 0 failed\nnpm ERR! Test failed").as_deref(),
            Some("npm ERR! Test failed")
        );
        assert_eq!(
            error_line("On main\nno such branch: x").as_deref(),
            Some("no such branch: x")
        );
        // Output that says nothing about an error may be a file's text, so none of it is kept.
        assert_eq!(error_line("Customer account 48291\nTotal 12"), None);
        assert_eq!(error_line("Exit code 1\n\n"), None);
        assert!(
            error_line(&format!("error {}", "é".repeat(400)))
                .is_some_and(|l| l.chars().count() == 160)
        );
    }

    #[test]
    fn paths_are_whole_and_use_one_separator() {
        assert_eq!(full_path("src/a.rs", Some("/repo")), "/repo/src/a.rs");
        assert_eq!(full_path("./a.rs", Some("/repo/")), "/repo/a.rs");
        assert_eq!(full_path("/x/a.rs", Some("/repo")), "/x/a.rs");
        assert_eq!(full_path(r"src\a.rs", Some(r"C:\repo")), "C:/repo/src/a.rs");
        assert_eq!(full_path(r"C:\repo\a.rs", None), "C:/repo/a.rs");
        assert_eq!(full_path("a.rs", None), "a.rs");
    }

    #[test]
    fn exit_codes_may_be_negative() {
        assert_eq!(
            number_after("exited with code -1.", "exited with code "),
            Some(-1)
        );
        assert_eq!(
            number_after("exited with code 0.", "exited with code "),
            Some(0)
        );
        assert_eq!(number_after("nothing", "exited with code "), None);
    }
}

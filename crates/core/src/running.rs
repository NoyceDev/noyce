//! Explicit background-job observations; never inferred from turn lifecycle events.

use crate::task_output::TaskOutput;
use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;

/// A log-backed background job. Missing lifecycle evidence remains unknown.
#[derive(Debug, Clone, Serialize)]
pub struct BackgroundTask {
    /// Agent-supplied job identifier, sanitized before sending.
    pub id: String,
    /// Short redacted description, never job output.
    pub label: String,
    /// Observed running, waiting (for the person's permission), completed, failed, stopped or
    /// unknown state.
    pub state: String,
    /// First explicit launch timestamp, when present.
    pub started_at: Option<String>,
    /// Latest explicit lifecycle timestamp.
    pub updated_at: Option<String>,
    /// Seconds between observed timestamps, not proof of CPU activity.
    pub elapsed_seconds: Option<i64>,
    /// Trust of elapsed time; unknown without both timestamps.
    pub trust: &'static str,
    /// Where its output is. Only whether there is one is ever sent.
    #[serde(serialize_with = "whether")]
    pub output: Option<TaskOutput>,
}

#[allow(clippy::ref_option)] // The shape serde asks for.
fn whether<S: serde::Serializer>(
    output: &Option<TaskOutput>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_bool(output.is_some())
}

/// Projects explicit agent job records without retaining tool output.
#[derive(Default, Clone)]
pub struct TaskMonitor {
    jobs: BTreeMap<String, BackgroundTask>,
    /// Descriptions of background tool calls by tool-use ID, so a launch can name its job.
    launches: BTreeMap<String, String>,
    /// Codex `exec_command` and `write_stdin` calls by call ID, until their output arrives.
    codex_calls: BTreeMap<String, CodexCall>,
    /// The job each live Codex terminal session belongs to, by session ID.
    codex_sessions: BTreeMap<u64, String>,
    /// The command line of Antigravity's latest `run_command` call, to name the job it starts.
    antigravity_command: Option<String>,
    /// Scheduled `Timer:` jobs mapped to their parsed one-shot duration in seconds when known.
    antigravity_timers: BTreeMap<String, Option<i64>>,
    /// Early cancellation conditions (`"any"` or target `task-<n>`) for active `Timer:` jobs.
    antigravity_timer_conditions: BTreeMap<String, String>,
    /// `TimerCondition` seen on the latest `schedule` tool call awaiting its background task ID.
    antigravity_pending_timer_condition: Option<String>,
    /// The first line of each Antigravity job's command, as it was given.
    antigravity_commands: BTreeMap<String, String>,
    /// A job its sandbox refused, while Antigravity asks to run the command outside: the job, and
    /// how it ended if nothing more comes.
    antigravity_retry: Option<(String, &'static str)>,
}

/// Agents whose logs carry explicit background-job records that [`TaskMonitor`] reads.
/// OpenCode's log has no record of background jobs.
#[must_use]
pub fn tracks_jobs(agent: &str) -> bool {
    matches!(agent, "claude-code" | "codex" | "antigravity")
}

/// What an agent's log cannot say about its jobs, when it records only part of their lifecycle.
#[must_use]
pub fn lifecycle_gap(agent: &str) -> Option<&'static str> {
    (agent == "antigravity").then_some(
        "Antigravity records when a command moves to the background but not when it ends. A job shows as running while a process of the chat started when it did is alive (estimated), and as unknown otherwise.",
    )
}

/// How long a log may stay quiet before a job it saw start is no longer called running. An agent
/// writes to its log while it works, and its background jobs mostly end with it, so a job in a
/// log this quiet has most likely ended without the log saying so.
pub const QUIET_LOG_SECS: i64 = 2 * 3600;

/// Marks the running jobs read from a log last written at `written` as unknown once that log
/// has been quiet for longer than [`QUIET_LOG_SECS`] at `now`.
pub fn settle_quiet_log(tasks: &mut [BackgroundTask], written: &str, now: &str) {
    if elapsed(Some(written), Some(now)).is_some_and(|quiet| quiet > QUIET_LOG_SECS) {
        for task in tasks.iter_mut().filter(|task| task.state == "running") {
            task.state = "unknown".into();
        }
    }
}

/// Seconds a command may run before Antigravity moves it to the background
/// (`WaitMsBeforeAsync` is at most 10 s), plus slack for clock granularity.
const BACKGROUND_WAIT_SECS: i64 = 12;

/// Confirms jobs whose end the log never records by their process: a job of unknown state is
/// running while one of `starts` (Unix start seconds of the agent's live descendant processes,
/// the agent itself left out) began in the wait before the job moved to the background. The
/// match is by time, so it is an estimate; a job with no such process stays unknown.
pub fn confirm_by_process(tasks: &mut [BackgroundTask], starts: &[u64], now: &str) {
    let Ok(now) = DateTime::parse_from_rfc3339(now) else {
        return;
    };
    for task in tasks.iter_mut().filter(|task| task.state == "unknown") {
        let Some(launch) = task
            .started_at
            .as_deref()
            .and_then(|at| DateTime::parse_from_rfc3339(at).ok())
            .map(|at| at.timestamp())
        else {
            continue;
        };
        let started = starts
            .iter()
            .filter_map(|start| i64::try_from(*start).ok())
            .filter(|start| (launch - BACKGROUND_WAIT_SECS..=launch + 1).contains(start))
            .min();
        if let Some(started) = started {
            task.state = "running".into();
            task.elapsed_seconds = Some((now.timestamp() - started).max(0));
            task.trust = "estimated";
        }
    }
}

/// What Antigravity steps say when a command outlives `WaitMsBeforeAsync`:
/// Legacy 1.x (`RUN_COMMAND`): `Tool is running as a background task with task id <path>/task-<n>`.
/// Antigravity 2.0 (`GENERIC`): `Tool is running as a background task with task id: <brain>/task-<n>`.
const ANTIGRAVITY_BACKGROUND: &str = "running as a background task with task id";

fn extract_task_id_token(raw: &str) -> Option<&str> {
    let token = raw
        .trim_start_matches([':', ' ', '\t', '"'])
        .split([' ', '\t', '\r', '\n', '"'])
        .next()?;
    let id = token
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .trim_end_matches(['.', ',', ')']);
    id.starts_with("task-").then_some(id)
}

fn antigravity_task_description(content: &str) -> Option<&str> {
    content.lines().find_map(|line| {
        line.trim()
            .strip_prefix("Task Description:")
            .map(str::trim)
            .filter(|s| !s.is_empty())
    })
}

fn antigravity_message_timestamp(row: &Value, content: &str) -> Option<String> {
    if let Some(ts) = row
        .get("created_at")
        .and_then(Value::as_str)
        .filter(|s| DateTime::parse_from_rfc3339(s).is_ok())
    {
        return Some(ts.to_owned());
    }
    content.lines().find_map(|line| {
        let rest = line.trim().strip_prefix("[Message]")?;
        let (_, ts_part) = rest.split_once("timestamp=")?;
        let ts = ts_part.split_whitespace().next()?;
        DateTime::parse_from_rfc3339(ts).ok()?;
        Some(ts.to_owned())
    })
}

fn parse_antigravity_timer_duration_secs(label: &str) -> Option<i64> {
    let rest = label.trim_start().strip_prefix("Timer:")?;
    let token = rest.split(',').next()?.trim();
    if token.is_empty() {
        return None;
    }
    let mut total: i64 = 0;
    let mut current: Option<i64> = None;
    for byte in token.bytes() {
        if byte.is_ascii_digit() {
            let digit = i64::from(byte - b'0');
            current = Some(current.unwrap_or(0).checked_mul(10)?.checked_add(digit)?);
        } else {
            let num = current.take()?;
            let mult = match byte {
                b'h' => 3600,
                b'm' => 60,
                b's' => 1,
                _ => return None,
            };
            total = total.checked_add(num.checked_mul(mult)?)?;
        }
    }
    if current.is_some() || total <= 0 {
        return None;
    }
    Some(total)
}

fn normalize_timer_condition(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_matches('"').trim();
    if trimmed.is_empty() || trimmed == "never" {
        return None;
    }
    if trimmed == "any" {
        return Some("any".to_owned());
    }
    extract_task_id_token(trimmed).map(str::to_owned)
}

/// An argument of an Antigravity tool call. One of its two logs writes each as JSON text.
fn antigravity_arg(call: &Value, name: &str) -> Option<String> {
    let plain = |value: &Value| match value {
        Value::String(text) => Some(text.clone()),
        Value::Bool(flag) => Some(flag.to_string()),
        _ => None,
    };
    let value = call.get("args")?.get(name)?;
    value
        .as_str()
        .and_then(|text| serde_json::from_str::<Value>(text).ok())
        .and_then(|inner| plain(&inner))
        .or_else(|| plain(value))
}

fn first_line(command: &str) -> Option<&str> {
    command.lines().map(str::trim).find(|line| !line.is_empty())
}

fn antigravity_exit_state(content: &str) -> &'static str {
    for line in content.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("Command exited with code ") {
            let code_str = rest.trim_end_matches('.').trim();
            if let Ok(code) = code_str.parse::<i64>() {
                return if code == 0 { "completed" } else { "failed" };
            }
        }
    }
    "completed"
}

#[derive(Clone)]
enum CodexCall {
    /// A new command, named by its command line.
    Start(String),
    /// A poll of (or input to) a running terminal session.
    Poll(u64),
    /// A script that called Codex's tools: the commands it started.
    Script(Vec<String>),
}

/// Whether `path` is the file Claude Code keeps the output of its task `id` in.
fn is_claude_output(path: &str, id: &str) -> bool {
    let mut parts = path.rsplit(['/', '\\']);
    parts
        .next()
        .and_then(|name| name.strip_suffix(".output"))
        .is_some_and(|name| name == id)
        && parts.next() == Some("tasks")
        && !parts.any(|part| part == "..")
}

/// The first line of every command a Codex script starts with `exec_command({cmd: "..."})`.
fn script_commands(script: &str) -> Vec<String> {
    script
        .split("exec_command(")
        .skip(1)
        .take(16)
        .map(|call| {
            script_text(call)
                .and_then(|cmd| {
                    cmd.lines()
                        .find(|line| !line.trim().is_empty())
                        .map(str::to_owned)
                })
                .unwrap_or_else(|| "Background command".to_owned())
        })
        .collect()
}

/// What Codex's log holds of the output of terminal session `session`: only what Codex itself read,
/// until the command ends and Codex records all of it.
#[must_use]
pub fn codex_logged_output(rows: &[Value], session: u64) -> String {
    let mut text = String::new();
    let mut polls: BTreeMap<&str, u64> = BTreeMap::new();
    let mut ended = false;
    for payload in rows.iter().filter_map(|row| row.get("payload")) {
        let word = |key: &str| payload.get(key).and_then(Value::as_str);
        let mut add = |more: &str, starts: bool| {
            if starts && std::mem::take(&mut ended) {
                text.clear();
            }
            text.push_str(more);
        };
        match word("type") {
            Some("function_call") if word("name") == Some("write_stdin") => {
                let polled = word("arguments")
                    .and_then(|args| serde_json::from_str::<Value>(args).ok())
                    .and_then(|args| args.get("session_id").and_then(Value::as_u64));
                if let (Some(call), Some(polled)) = (word("call_id"), polled) {
                    polls.insert(call, polled);
                }
            }
            Some("function_call_output") => {
                let Some(output) = payload.get("output").and_then(codex_output) else {
                    continue;
                };
                let polled = word("call_id").and_then(|call| polls.remove(call));
                let named = codex_number(&output, "Process running with session ID")
                    .and_then(|number| u64::try_from(number).ok());
                if polled.or(named) == Some(session)
                    && let Some((_, printed)) = output.split_once("Output:\n")
                {
                    add(printed, polled.is_none());
                }
            }
            Some("custom_tool_call_output") => {
                for answer in codex_answers(payload.get("output")) {
                    if answer.get("session_id").and_then(Value::as_u64) == Some(session)
                        && let Some(printed) = answer.get("output").and_then(Value::as_str)
                    {
                        add(printed, true);
                    }
                }
            }
            Some("item_completed") => {
                let item = payload.get("item").unwrap_or(&Value::Null);
                if item.get("process_id").and_then(Value::as_str) == Some(&session.to_string()) {
                    if let Some(all) = item.get("aggregated_output").and_then(Value::as_str) {
                        all.clone_into(&mut text);
                    }
                    ended = true;
                }
            }
            _ => {}
        }
    }
    text
}

/// What the tools a Codex script called answered, as far as the script printed it.
fn codex_answers(output: Option<&Value>) -> Vec<Value> {
    output
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| item.get("text").and_then(Value::as_str))
        .filter_map(|text| serde_json::from_str::<Value>(text).ok())
        .filter(|answer| answer.get("wall_time_seconds").is_some())
        .collect()
}

/// The quoted text after `cmd:` in a call's arguments.
fn script_text(call: &str) -> Option<String> {
    let value = call
        .split_once("cmd")?
        .1
        .trim_start_matches(['"', '\''])
        .trim_start()
        .strip_prefix(':')?
        .trim_start();
    let mut chars = value.chars();
    let quote = chars.next().filter(|c| matches!(c, '"' | '\'' | '`'))?;
    let mut text = String::new();
    while let Some(character) = chars.next() {
        match character {
            '\\' => match chars.next()? {
                'n' => text.push('\n'),
                't' => text.push('\t'),
                other => text.push(other),
            },
            end if end == quote => return Some(text),
            other => text.push(other),
        }
    }
    None
}

/// The number after `marker` in a Codex tool output line, such as `Process running with
/// session ID 51234`.
fn codex_number(output: &str, marker: &str) -> Option<i64> {
    output
        .lines()
        .find_map(|line| line.trim().strip_prefix(marker)?.trim().parse().ok())
}

/// A Codex tool output's text: a string, `{ "content": "..." }`, or a list of text items.
fn codex_output(output: &Value) -> Option<String> {
    match output {
        Value::String(text) => Some(text.clone()),
        Value::Object(map) => map.get("content").and_then(codex_output),
        Value::Array(items) => Some(
            items
                .iter()
                .filter_map(|item| item.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("\n"),
        ),
        _ => None,
    }
}

fn tag<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.split_once(&format!("<{name}>"))?
        .1
        .split_once(&format!("</{name}>"))
        .map(|(value, _)| value.trim())
}

impl TaskMonitor {
    /// Accepts only known job lifecycle fields; turn events are deliberately ignored.
    pub fn observe(&mut self, agent: &str, row: &Value) {
        match agent {
            "claude-code" => self.observe_claude(row),
            "codex" => self.observe_codex(row),
            "antigravity" => self.observe_antigravity(row),
            _ => {}
        }
    }

    /// Codex runs a long command as a terminal session: `exec_command` answers
    /// `Process running with session ID N` when the command outlives its wait, and a later
    /// `write_stdin` to session N answers `Process exited with code C` once it ends.
    fn observe_codex(&mut self, row: &Value) {
        let Some(payload) = row.get("payload") else {
            return;
        };
        let timestamp = row
            .get("timestamp")
            .and_then(Value::as_str)
            .filter(|s| DateTime::parse_from_rfc3339(s).is_ok());
        if payload.get("type").and_then(Value::as_str) == Some("item_completed") {
            self.codex_command_ended(payload, timestamp);
            return;
        }
        let Some(call_id) = payload.get("call_id").and_then(Value::as_str) else {
            return;
        };
        match payload.get("type").and_then(Value::as_str) {
            Some("custom_tool_call") => {
                if payload.get("name").and_then(Value::as_str) == Some("exec")
                    && let Some(script) = payload.get("input").and_then(Value::as_str)
                    && self.codex_calls.len() < 256
                {
                    self.codex_calls.insert(
                        call_id.to_owned(),
                        CodexCall::Script(script_commands(script)),
                    );
                }
            }
            Some("custom_tool_call_output") => {
                if let Some(CodexCall::Script(commands)) = self.codex_calls.remove(call_id) {
                    self.codex_script_ran(&commands, payload.get("output"), timestamp);
                }
            }
            Some("function_call") => {
                let args = payload
                    .get("arguments")
                    .and_then(Value::as_str)
                    .and_then(|text| serde_json::from_str::<Value>(text).ok())
                    .unwrap_or(Value::Null);
                let call = match payload.get("name").and_then(Value::as_str) {
                    Some("exec_command") => CodexCall::Start(
                        args.get("cmd")
                            .and_then(Value::as_str)
                            .and_then(|cmd| cmd.lines().find(|line| !line.trim().is_empty()))
                            .unwrap_or("Background command")
                            .to_owned(),
                    ),
                    Some("write_stdin") => {
                        let Some(session) = args.get("session_id").and_then(Value::as_u64) else {
                            return;
                        };
                        CodexCall::Poll(session)
                    }
                    _ => return,
                };
                if self.codex_calls.len() < 256 {
                    self.codex_calls.insert(call_id.to_owned(), call);
                }
            }
            Some("function_call_output") => {
                let Some(call) = self.codex_calls.remove(call_id) else {
                    return;
                };
                let Some(output) = payload.get("output").and_then(codex_output) else {
                    return;
                };
                let running = codex_number(&output, "Process running with session ID")
                    .and_then(|n| u64::try_from(n).ok());
                let exited = codex_number(&output, "Process exited with code");
                match call {
                    CodexCall::Start(label) => {
                        if let Some(session) = running
                            && (self.codex_sessions.len() < 256
                                || self.codex_sessions.contains_key(&session))
                        {
                            self.codex_sessions.insert(session, call_id.to_owned());
                            self.record(call_id, &label, "running", timestamp);
                            self.output_in(call_id, TaskOutput::Session(session));
                        }
                    }
                    CodexCall::Poll(session) => {
                        let job = self
                            .codex_sessions
                            .get(&session)
                            .cloned()
                            .unwrap_or_else(|| format!("exec-{session}"));
                        // A poll keeps the name the launch gave the job.
                        let label = self
                            .jobs
                            .get(&job)
                            .map_or_else(|| "Background command".to_owned(), |t| t.label.clone());
                        if let Some(code) = exited {
                            self.codex_sessions.remove(&session);
                            let state = if code == 0 { "completed" } else { "failed" };
                            self.record(&job, &label, state, timestamp);
                        } else if running == Some(session) {
                            self.record(&job, &label, "running", timestamp);
                        }
                    }
                    CodexCall::Script(_) => {}
                }
            }
            _ => {}
        }
    }

    /// Reads what a script's `exec_command` and `write_stdin` calls answered, when it printed them:
    /// an answer with a `session_id` is of a command that still runs.
    fn codex_script_ran(
        &mut self,
        commands: &[String],
        output: Option<&Value>,
        timestamp: Option<&str>,
    ) {
        let answers = codex_answers(output);
        for (index, answer) in answers.iter().enumerate() {
            let Some(session) = answer.get("session_id").and_then(Value::as_u64) else {
                continue;
            };
            if let Some(job) = self.codex_sessions.get(&session).cloned() {
                self.record(&job, "Background command", "running", timestamp);
                continue;
            }
            if self.codex_sessions.len() >= 256 {
                continue;
            }
            let label = commands
                .get(index)
                .filter(|_| commands.len() == answers.len())
                .map_or("Background command", String::as_str);
            // Codex may use a number again for another command.
            let job = (1..)
                .map(|n| match n {
                    1 => format!("exec-{session}"),
                    n => format!("exec-{session}-{n}"),
                })
                .find(|job| !self.jobs.contains_key(job))
                .unwrap_or_default();
            self.record(&job, label, "running", timestamp);
            self.output_in(&job, TaskOutput::Session(session));
            self.codex_sessions.insert(session, job);
        }
    }

    /// Codex records every command when it ends, a background one with its session's number.
    fn codex_command_ended(&mut self, payload: &Value, timestamp: Option<&str>) {
        let Some(item) = payload
            .get("item")
            .filter(|item| item.get("type").and_then(Value::as_str) == Some("CommandExecution"))
        else {
            return;
        };
        let Some(job) = item
            .get("process_id")
            .and_then(Value::as_str)
            .and_then(|id| id.parse::<u64>().ok())
            .and_then(|session| self.codex_sessions.remove(&session))
        else {
            return;
        };
        let state = match item.get("exit_code").and_then(Value::as_i64) {
            Some(0) => "completed",
            Some(_) => "failed",
            None => "stopped",
        };
        self.record(&job, "Background command", state, timestamp);
    }

    /// Antigravity 2.0 logs background command launches as `GENERIC` steps
    /// (`Tool is running as a background task with task id: <brain>/task-<n>`) and their
    /// completion, failure or cancellation as `SYSTEM_MESSAGE` steps (`sender=<brain>/task-<n>`).
    /// Legacy 1.x logs only `RUN_COMMAND` launches with no recorded end, which stay `unknown`
    /// unless confirmed by a live descendant process.
    fn observe_antigravity(&mut self, row: &Value) {
        let timestamp = row
            .get("created_at")
            .and_then(Value::as_str)
            .filter(|s| DateTime::parse_from_rfc3339(s).is_ok());
        match row.get("type").and_then(Value::as_str) {
            Some("USER_INPUT") => self.antigravity_retry_over(timestamp),
            Some("PLANNER_RESPONSE") => {
                self.antigravity_retry_over(timestamp);
                if let Some(calls) = row.get("tool_calls").and_then(Value::as_array) {
                    for call in calls {
                        if call.get("name").and_then(Value::as_str) == Some("run_command")
                            && let Some(command) = antigravity_arg(call, "CommandLine")
                            && let Some(command) = first_line(&command)
                        {
                            if antigravity_arg(call, "BypassSandbox").as_deref() == Some("true") {
                                self.antigravity_asks_again(command, timestamp);
                            }
                            self.antigravity_command = Some(command.to_owned());
                        }
                    }
                    if let Some(schedule_call) = calls
                        .iter()
                        .rfind(|call| call.get("name").and_then(Value::as_str) == Some("schedule"))
                    {
                        self.antigravity_pending_timer_condition = schedule_call
                            .pointer("/args/TimerCondition")
                            .and_then(Value::as_str)
                            .and_then(normalize_timer_condition);
                    }
                }
            }
            Some(kind @ ("GENERIC" | "RUN_COMMAND")) => {
                let Some(content) = row.get("content").and_then(Value::as_str) else {
                    return;
                };
                let Some((_, rest)) = content.split_once(ANTIGRAVITY_BACKGROUND) else {
                    if let Some((_, outcome)) = &mut self.antigravity_retry
                        && content.contains("Command exited with code ")
                    {
                        *outcome = antigravity_exit_state(content);
                    }
                    return;
                };
                let Some(id) = extract_task_id_token(rest) else {
                    return;
                };
                let fallback_cmd = self.antigravity_command.take();
                let command = antigravity_task_description(content).or(fallback_cmd.as_deref());
                if let Some(command) = command.map(str::to_owned) {
                    if let Some((job, _)) = &self.antigravity_retry
                        && self.antigravity_commands.get(job) == Some(&command)
                    {
                        // The same work goes on under a new name.
                        self.jobs.remove(job);
                        self.antigravity_retry = None;
                    }
                    if self.antigravity_commands.len() < 256 {
                        self.antigravity_commands.insert(id.to_owned(), command);
                    }
                }
                let label = antigravity_task_description(content)
                    .map(str::to_owned)
                    .or(fallback_cmd)
                    .unwrap_or_else(|| "Background command".to_owned());
                self.record(id, &label, "running", timestamp);
                if !label.trim_start().starts_with("Timer:") {
                    self.output_in(id, TaskOutput::BesideLog);
                }
                if label.trim_start().starts_with("Timer:") {
                    if self.antigravity_timers.len() < 256
                        || self.antigravity_timers.contains_key(id)
                    {
                        self.antigravity_timers
                            .insert(id.to_owned(), parse_antigravity_timer_duration_secs(&label));
                    }
                    if let Some(cond) = self.antigravity_pending_timer_condition.take()
                        && (self.antigravity_timer_conditions.len() < 256
                            || self.antigravity_timer_conditions.contains_key(id))
                    {
                        self.antigravity_timer_conditions
                            .insert(id.to_owned(), cond);
                    }
                } else {
                    self.antigravity_pending_timer_condition = None;
                }
                if kind == "RUN_COMMAND"
                    && let Some(task) = self.jobs.get_mut(id)
                    && task.state == "running"
                {
                    task.state = "unknown".into();
                    task.elapsed_seconds = None;
                    task.trust = "unknown";
                }
            }
            Some("SYSTEM_MESSAGE") => {
                let Some(content) = row.get("content").and_then(Value::as_str) else {
                    return;
                };
                let ts = antigravity_message_timestamp(row, content);
                let ts_ref = ts.as_deref();
                if content.contains("All your subagents and background tasks have been stopped") {
                    let active_ids: Vec<String> = self
                        .jobs
                        .iter()
                        .filter(|(_, task)| matches!(task.state.as_str(), "running" | "waiting"))
                        .map(|(id, _)| id.clone())
                        .collect();
                    self.antigravity_retry = None;
                    for task_id in active_ids {
                        self.record(&task_id, "Background task", "stopped", ts_ref);
                    }
                    return;
                }
                let sender_is_system = content
                    .split_once("sender=")
                    .and_then(|(_, rest)| rest.split_whitespace().next())
                    .map(|s| s.trim_matches('"'))
                    == Some("system");
                let id = content
                    .split_once("sender=")
                    .and_then(|(_, rest)| extract_task_id_token(rest))
                    .or_else(|| {
                        content
                            .split_once("Task id ")
                            .and_then(|(_, rest)| extract_task_id_token(rest))
                    });
                if let Some(id) = id {
                    if content.contains("was canceled with result:") {
                        self.record(id, "Background command", "stopped", ts_ref);
                    } else if content.contains("finished with result:") {
                        let state = antigravity_exit_state(content);
                        self.record(id, "Background command", state, ts_ref);
                    } else if let Some((_, after_msg)) =
                        content.split_once("Background command is still running after ")
                    {
                        let label = self
                            .jobs
                            .get(id)
                            .map(|t| t.label.clone())
                            .filter(|l| !l.is_empty())
                            .unwrap_or_else(|| {
                                after_msg
                                    .split_once(':')
                                    .map(|(_, cmd)| cmd.trim())
                                    .filter(|s| !s.is_empty())
                                    .unwrap_or("Background command")
                                    .to_owned()
                            });
                        self.record(id, &label, "running", ts_ref);
                    } else if self.antigravity_timers.contains_key(id)
                        && content.contains("[Message]")
                    {
                        self.record(id, "Timer", "completed", ts_ref);
                    }
                }
                if content.contains("[Message]") {
                    let cancelled_timers: Vec<String> = self
                        .antigravity_timer_conditions
                        .iter()
                        .filter(|(tid, cond)| {
                            Some(tid.as_str()) != id
                                && self
                                    .jobs
                                    .get(tid.as_str())
                                    .is_some_and(|task| task.state == "running")
                                && match cond.as_str() {
                                    "any" => !sender_is_system,
                                    target => id == Some(target),
                                }
                        })
                        .map(|(tid, _)| tid.clone())
                        .collect();
                    for tid in cancelled_timers {
                        self.record(&tid, "Timer", "stopped", ts_ref);
                    }
                }
            }
            _ => {}
        }
    }

    /// Antigravity asks to run `command` outside its sandbox. The person may take long to answer,
    /// and the log says nothing until then: a job that just failed at it is not over.
    fn antigravity_asks_again(&mut self, command: &str, timestamp: Option<&str>) {
        let refused = self
            .jobs
            .values_mut()
            .filter(|job| job.state == "failed")
            .filter(|job| {
                self.antigravity_commands
                    .get(&job.id)
                    .is_some_and(|it| it == command)
            })
            .max_by(|a, b| a.updated_at.cmp(&b.updated_at));
        if let Some(job) = refused {
            job.state = "waiting".into();
            job.updated_at = timestamp.map(str::to_owned);
            job.elapsed_seconds = None;
            job.trust = "unknown";
            self.antigravity_retry = Some((job.id.clone(), "failed"));
        }
    }

    /// The agent went on, so the person has answered.
    fn antigravity_retry_over(&mut self, timestamp: Option<&str>) {
        if let Some((id, outcome)) = self.antigravity_retry.take() {
            self.record(&id, "Background command", outcome, timestamp);
        }
    }

    fn observe_claude(&mut self, row: &Value) {
        let timestamp = row
            .get("timestamp")
            .and_then(Value::as_str)
            .filter(|s| DateTime::parse_from_rfc3339(s).is_ok());
        if row.get("type").and_then(Value::as_str) == Some("assistant") {
            self.note_launches(row);
        }
        // A background Bash call reports only `backgroundTaskId`; background agents also say
        // `isAsync: true`. Either is an explicit launch; `isAsync: false` never is.
        if let Some(result) = row.get("toolUseResult")
            && result.get("isAsync").and_then(Value::as_bool) != Some(false)
            && let Some(id) = result.get("backgroundTaskId").and_then(Value::as_str)
        {
            let called = row
                .pointer("/message/content/0/tool_use_id")
                .and_then(Value::as_str)
                .and_then(|call| self.launches.get(call))
                .cloned();
            let label = result
                .get("description")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .or(called)
                .unwrap_or_else(|| "Background task".to_owned());
            self.record(id, &label, "running", timestamp);
            if let Some(path) = result
                .get("backgroundOutputPath")
                .and_then(Value::as_str)
                .filter(|path| is_claude_output(path, id))
            {
                self.output_in(id, TaskOutput::File(path.to_owned()));
            }
        }
        // Only harness-delivered notifications count, never assistant text or arbitrary tool output.
        if row.get("type").and_then(Value::as_str) != Some("user")
            && row.get("type").and_then(Value::as_str) != Some("attachment")
        {
            return;
        }
        let content = row
            .pointer("/message/content")
            .and_then(Value::as_str)
            .or_else(|| row.pointer("/attachment/prompt").and_then(Value::as_str));
        if let Some(text) = content
            && text.trim_start().starts_with("<task-notification>")
            && let Some(id) = tag(text, "task-id")
        {
            let state = match tag(text, "status") {
                Some("completed") => "completed",
                Some("failed") => "failed",
                Some("killed" | "stopped") => "stopped",
                _ => "unknown",
            };
            self.record(
                id,
                tag(text, "summary").unwrap_or("Background task"),
                state,
                timestamp,
            );
        }
    }

    /// Remembers the description of each tool call the assistant asked to run in the background.
    fn note_launches(&mut self, row: &Value) {
        let Some(blocks) = row.pointer("/message/content").and_then(Value::as_array) else {
            return;
        };
        for block in blocks {
            let input = block.get("input");
            if block.get("type").and_then(Value::as_str) != Some("tool_use")
                || input
                    .and_then(|i| i.get("run_in_background"))
                    .and_then(Value::as_bool)
                    != Some(true)
            {
                continue;
            }
            if let (Some(id), Some(description)) = (
                block.get("id").and_then(Value::as_str),
                input
                    .and_then(|i| i.get("description"))
                    .and_then(Value::as_str),
            ) && (self.launches.len() < 256 || self.launches.contains_key(id))
            {
                self.launches.insert(id.to_owned(), description.to_owned());
            }
        }
    }

    fn record(&mut self, id: &str, label: &str, state: &str, timestamp: Option<&str>) {
        if id.is_empty()
            || id.len() > 128
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        {
            return;
        }
        if self.jobs.len() >= 256 && !self.jobs.contains_key(id) {
            return;
        }
        let task = self
            .jobs
            .entry(id.to_owned())
            .or_insert_with(|| BackgroundTask {
                id: id.to_owned(),
                label: String::new(),
                state: "unknown".into(),
                started_at: None,
                updated_at: None,
                elapsed_seconds: None,
                trust: "unknown",
                output: None,
            });
        // Terminal jobs are final: replayed launches or duplicate notices must not reset them.
        if matches!(task.state.as_str(), "completed" | "failed" | "stopped") {
            return;
        }
        // A launch names the job; a later notice only names one that was never seen starting.
        if task.label.is_empty() || (state == "running" && label != "Background command") {
            task.label = crate::redact::redact_summary("", label);
        }
        task.state = state.to_owned();
        if state == "running" && task.started_at.is_none() {
            task.started_at = timestamp.map(str::to_owned);
        }
        task.updated_at = timestamp.map(str::to_owned);
        task.elapsed_seconds = elapsed(task.started_at.as_deref(), timestamp);
        task.trust = if task.elapsed_seconds.is_some() {
            "exact"
        } else {
            "unknown"
        };
    }

    fn output_in(&mut self, id: &str, output: TaskOutput) {
        if let Some(task) = self.jobs.get_mut(id) {
            task.output = Some(output);
        }
    }

    /// Current observations in stable job-id order, without applying a wall clock.
    #[must_use]
    pub fn tasks(&self) -> Vec<BackgroundTask> {
        self.jobs.values().cloned().collect()
    }

    /// Applies freshness to a snapshot. Silence never means success or a stuck process.
    #[must_use]
    pub fn at(&self, now: &str) -> Vec<BackgroundTask> {
        self.tasks()
            .into_iter()
            .filter_map(|mut task| {
                let age = elapsed(task.updated_at.as_deref(), Some(now))?;
                if age > 7 * 86400 {
                    return None;
                }
                if task.state == "running" {
                    if let Some(Some(dur)) = self.antigravity_timers.get(&task.id)
                        && let Some(since_start) = elapsed(task.started_at.as_deref(), Some(now))
                        && since_start > dur + 5
                    {
                        if since_start - dur > 3600 {
                            return None;
                        }
                        task.state = "stopped".into();
                        task.elapsed_seconds = Some(*dur);
                        task.trust = "estimated";
                        return Some(task);
                    }
                    if age > 86400 {
                        task.state = "unknown".into();
                    }
                    task.elapsed_seconds = elapsed(task.started_at.as_deref(), Some(now));
                    task.trust = if task.elapsed_seconds.is_some() {
                        "estimated"
                    } else {
                        "unknown"
                    };
                } else if age > 3600 && task.state != "waiting" {
                    return None;
                }
                Some(task)
            })
            .collect()
    }
}

fn elapsed(start: Option<&str>, end: Option<&str>) -> Option<i64> {
    let start = DateTime::parse_from_rfc3339(start?)
        .ok()?
        .with_timezone(&Utc);
    let end = DateTime::parse_from_rfc3339(end?).ok()?.with_timezone(&Utc);
    let seconds = end.signed_duration_since(start).num_seconds();
    (seconds >= 0).then_some(seconds)
}

impl BackgroundTask {
    /// Fresh terminal evidence eligible under existing completion/error preferences.
    #[must_use]
    pub fn notification(
        &self,
        settings: &crate::notifications::NotificationSettings,
        now: &str,
    ) -> Option<crate::notifications::NotificationEventKind> {
        use crate::notifications::NotificationEventKind as Kind;
        let updated = DateTime::parse_from_rfc3339(self.updated_at.as_deref()?).ok()?;
        let current = DateTime::parse_from_rfc3339(now).ok()?;
        let age = current.signed_duration_since(updated).num_seconds();
        if !(0..=120).contains(&age) {
            return None;
        }
        let kind = match self.state.as_str() {
            "completed" => Kind::BackgroundTaskFinished,
            "failed" => Kind::BackgroundTaskFailed,
            _ => return None,
        };
        settings.is_enabled(kind).then_some(kind)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn explicit_jobs_finish_without_turn_events_creating_jobs() {
        let mut jobs = TaskMonitor::default();
        jobs.observe(
            "codex",
            &json!({"type":"event_msg","payload":{"type":"task_started"}}),
        );
        assert!(jobs.tasks().is_empty());
        jobs.observe("claude-code", &json!({"timestamp":"2026-12-06T10:00:00Z","toolUseResult":{"isAsync":true,"backgroundTaskId":"job1","description":"Run checks"}}));
        assert_eq!(jobs.tasks()[0].state, "running");
        jobs.observe("claude-code", &json!({"timestamp":"2026-12-06T10:01:00Z","type":"user","message":{"content":"<task-notification><task-id>job1</task-id><status>completed</status><summary>checks</summary><result>private output</result></task-notification>"}}));
        let task = &jobs.tasks()[0];
        assert_eq!(task.state, "completed");
        assert_eq!(task.started_at.as_deref(), Some("2026-12-06T10:00:00Z"));
        assert_eq!(task.elapsed_seconds, Some(60));
        assert!(
            !serde_json::to_string(task)
                .unwrap()
                .contains("private output")
        );
    }

    /// Issue: no background-task pill in Claude chats. Claude Code records a background Bash
    /// call with `backgroundTaskId` and no `isAsync`, and its completion as an attachment.
    #[test]
    fn background_bash_calls_are_tracked_with_their_description() {
        let mut jobs = TaskMonitor::default();
        jobs.observe("claude-code", &json!({"type":"assistant","timestamp":"2026-12-10T17:05:20Z","message":{"content":[
            {"type":"tool_use","id":"toolu_1","name":"Bash","input":{"command":"cargo test","description":"Run the full Rust test suite","run_in_background":true}},
            {"type":"tool_use","id":"toolu_2","name":"Bash","input":{"command":"ls","description":"List files"}}]}}));
        jobs.observe("claude-code", &json!({"type":"user","timestamp":"2026-12-10T17:05:25Z",
            "message":{"content":[{"type":"tool_result","tool_use_id":"toolu_1","content":"Command running in background"}]},
            "toolUseResult":{"stdout":"","stderr":"","interrupted":false,"backgroundTaskId":"bz3haqs4g","backgroundOutputPath":"C:\\tasks\\bz3haqs4g.output"}}));
        let task = &jobs.tasks()[0];
        assert_eq!(
            (task.id.as_str(), task.state.as_str()),
            ("bz3haqs4g", "running")
        );
        assert_eq!(task.label, "Run the full Rust test suite");
        jobs.observe("claude-code", &json!({"type":"attachment","timestamp":"2026-12-10T17:15:25Z","attachment":{"type":"queued_command",
            "prompt":"<task-notification>\n<task-id>bz3haqs4g</task-id>\n<status>completed</status>\n<summary>Background command done</summary>\n</task-notification>"}}));
        assert_eq!(jobs.tasks()[0].state, "completed");
        assert_eq!(jobs.tasks()[0].label, "Run the full Rust test suite");
        assert_eq!(jobs.tasks()[0].elapsed_seconds, Some(600));
        jobs.observe(
            "claude-code",
            &json!({"type":"user","toolUseResult":{"isAsync":false,"backgroundTaskId":"sync1"}}),
        );
        assert_eq!(jobs.tasks().len(), 1);
    }

    /// A task says that its output can be read, never where it is.
    #[test]
    fn a_task_knows_where_its_output_is_and_tells_nobody() {
        use crate::task_output::TaskOutput;
        let mut jobs = TaskMonitor::default();
        jobs.observe("claude-code", &json!({"type":"user","timestamp":"2026-12-10T17:05:25Z",
            "toolUseResult":{"backgroundTaskId":"b1","backgroundOutputPath":"C:\\t\\tasks\\b1.output"}}));
        // Older Claude Code named no file, and a file that is not this task's is not read.
        jobs.observe(
            "claude-code",
            &json!({"type":"user","timestamp":"2026-12-10T17:05:25Z",
            "toolUseResult":{"backgroundTaskId":"b2"}}),
        );
        jobs.observe("claude-code", &json!({"type":"user","timestamp":"2026-12-10T17:05:25Z",
            "toolUseResult":{"backgroundTaskId":"b3","backgroundOutputPath":"/home/me/.ssh/id_rsa"}}));
        let tasks = jobs.tasks();
        assert_eq!(
            tasks[0].output,
            Some(TaskOutput::File("C:\\t\\tasks\\b1.output".into()))
        );
        assert_eq!((&tasks[1].output, &tasks[2].output), (&None, &None));
        let sent = serde_json::to_value(&tasks).expect("json");
        assert_eq!(
            (&sent[0]["output"], &sent[1]["output"]),
            (&json!(true), &json!(false))
        );
        assert!(!sent.to_string().contains("b1.output"));

        let mut agy = TaskMonitor::default();
        agy.observe("antigravity", &json!({"type":"GENERIC","created_at":"2026-12-10T17:05:25Z",
            "content":"Tool is running as a background task with task id: 4a5d/task-93\nTask Description: cargo test"}));
        assert_eq!(agy.tasks()[0].output, Some(TaskOutput::BesideLog));
        // A timer prints nothing.
        agy.observe("antigravity", &json!({"type":"GENERIC","created_at":"2026-12-10T17:05:25Z",
            "content":"Tool is running as a background task with task id: 4a5d/task-94\nTask Description: Timer: 10m"}));
        assert_eq!(agy.tasks()[1].output, None);
    }

    /// A Codex in its terminal hands its output to nobody: its log has what it read itself.
    #[test]
    fn what_codex_logged_of_a_command_is_put_together() {
        let row = |payload: Value| json!({"payload":payload});
        let mut rows = vec![
            row(
                json!({"type":"function_call_output","call_id":"a","output":"Wall time: 1.0 seconds\nProcess running with session ID 7\nOutput:\none\n"}),
            ),
            row(
                json!({"type":"function_call_output","call_id":"x","output":"Process running with session ID 8\nOutput:\nother\n"}),
            ),
            row(
                json!({"type":"function_call","name":"write_stdin","call_id":"b","arguments":"{\"session_id\":7}"}),
            ),
            row(
                json!({"type":"function_call_output","call_id":"b","output":"Process running with session ID 7\nOutput:\ntwo\n"}),
            ),
            row(
                json!({"type":"custom_tool_call_output","output":[{"type":"input_text","text":"{\"wall_time_seconds\":1.0,\"session_id\":7,\"output\":\"three\\n\"}"}]}),
            ),
        ];
        assert_eq!(codex_logged_output(&rows, 7), "one\ntwo\nthree\n");
        rows.push(row(json!({"type":"item_completed","item":{"process_id":"7","aggregated_output":"one\ntwo\nthree\nfour\n"}})));
        assert_eq!(codex_logged_output(&rows, 7), "one\ntwo\nthree\nfour\n");
        rows.push(row(json!({"type":"function_call_output","call_id":"c","output":"Process running with session ID 7\nOutput:\nnew\n"})));
        assert_eq!(codex_logged_output(&rows, 7), "new\n");
        assert_eq!(codex_logged_output(&rows, 9), "");
    }

    /// Newer Codex models call their tools from a script (`exec`): its result names the terminal
    /// session of a command that still runs, and Codex records the command itself when it ends.
    #[test]
    fn codex_commands_started_from_a_script_are_tracked_until_they_end() {
        use crate::task_output::TaskOutput;
        let mut jobs = TaskMonitor::default();
        let row = |ts: &str, kind: &str, payload: Value| json!({"timestamp":ts,"type":kind,"payload":payload});
        let call = |id: &str, input: &str| json!({"type":"custom_tool_call","name":"exec","call_id":id,"input":input});
        let output = |id: &str, text: &str| {
            json!({"type":"custom_tool_call_output","call_id":id,
            "output":[{"type":"input_text","text":"Script completed\nWall time 14.1 seconds\nOutput:\n"},{"type":"input_text","text":text}]})
        };
        let started = "const r = await tools.exec_command({cmd: '1..20 | ForEach-Object { \"tick $_\" }', yield_time_ms: 1000});\ntext(r);\n";
        jobs.observe(
            "codex",
            &row("2026-12-31T02:30:42Z", "response_item", call("c1", started)),
        );
        jobs.observe("codex", &row("2026-12-31T02:30:54Z", "response_item",
            output("c1", r#"{"chunk_id":"b","wall_time_seconds":10.0,"session_id":25456,"output":"tick 1\r\n"}"#)));
        let task = jobs.tasks().remove(0);
        assert_eq!(
            (task.id.as_str(), task.state.as_str()),
            ("exec-25456", "running")
        );
        assert_eq!(task.label, "1..20 | ForEach-Object { \"tick $_\" }");
        assert_eq!(task.output, Some(TaskOutput::Session(25456)));
        // Looking at it again changes nothing, nor does text that only mentions a session.
        jobs.observe(
            "codex",
            &row(
                "2026-12-31T02:30:55Z",
                "response_item",
                call(
                    "c2",
                    "text(await tools.write_stdin({session_id: 25456, chars: ''}))",
                ),
            ),
        );
        jobs.observe(
            "codex",
            &row(
                "2026-12-31T02:30:56Z",
                "response_item",
                output(
                    "c2",
                    r#"{"wall_time_seconds":1.0,"session_id":25456,"output":""}"#,
                ),
            ),
        );
        jobs.observe(
            "codex",
            &row(
                "2026-12-31T02:30:57Z",
                "response_item",
                call("c3", "text(await tools.exec_command({cmd: 'type log'}))"),
            ),
        );
        jobs.observe(
            "codex",
            &row(
                "2026-12-31T02:30:58Z",
                "response_item",
                output(
                    "c3",
                    r#"{"wall_time_seconds":0.1,"exit_code":0,"output":"{\"session_id\":7}"}"#,
                ),
            ),
        );
        assert_eq!(jobs.tasks().len(), 1);
        assert_eq!(jobs.tasks()[0].label, task.label);
        let ended = |process: &str, code: i64| {
            json!({"type":"item_completed","item":{"type":"CommandExecution","id":"exec-84","process_id":process,
            "command":["powershell.exe","-Command","x"],"exit_code":code,"status":"completed"}})
        };
        // A command that never went to the background is no task.
        jobs.observe(
            "codex",
            &row("2026-12-31T02:31:00Z", "event_msg", ended("9", 0)),
        );
        assert_eq!(jobs.tasks().len(), 1);
        jobs.observe(
            "codex",
            &row("2026-12-31T02:31:03Z", "event_msg", ended("25456", 1)),
        );
        assert_eq!(jobs.tasks()[0].state, "failed");
        // Codex may give a number again: that is another task.
        jobs.observe(
            "codex",
            &row(
                "2026-12-31T02:40:42Z",
                "response_item",
                call(
                    "c4",
                    "text(await tools.exec_command({cmd: \"npm run dev\"}))",
                ),
            ),
        );
        jobs.observe(
            "codex",
            &row(
                "2026-12-31T02:40:54Z",
                "response_item",
                output(
                    "c4",
                    r#"{"wall_time_seconds":10.0,"session_id":25456,"output":""}"#,
                ),
            ),
        );
        let tasks = jobs.tasks();
        assert_eq!(tasks.len(), 2);
        assert!(
            tasks
                .iter()
                .any(|it| it.label == "npm run dev" && it.state == "running")
        );
    }

    /// Codex records a long command as a terminal session: started by `exec_command`, polled
    /// and finished through `write_stdin` to the same session.
    #[test]
    fn codex_terminal_sessions_are_tracked_until_they_exit() {
        let mut jobs = TaskMonitor::default();
        let call = |ts: &str, id: &str, name: &str, args: Value| json!({"timestamp":ts,"type":"response_item","payload":{"type":"function_call","name":name,"arguments":args.to_string(),"call_id":id}});
        let output = |ts: &str, id: &str, text: &str| json!({"timestamp":ts,"type":"response_item","payload":{"type":"function_call_output","call_id":id,"output":text}});
        jobs.observe(
            "codex",
            &call(
                "2026-12-10T17:00:00Z",
                "call_a",
                "exec_command",
                json!({"cmd":"npm run dev","yield_time_ms":1000}),
            ),
        );
        jobs.observe("codex", &output("2026-12-10T17:00:01Z", "call_a", "Chunk ID: 1\nWall time: 1.0 seconds\nProcess running with session ID 51234\nOutput:\nready"));
        // A quick command that ends within its wait is no background job.
        jobs.observe(
            "codex",
            &call(
                "2026-12-10T17:00:02Z",
                "call_b",
                "exec_command",
                json!({"cmd":"ls"}),
            ),
        );
        jobs.observe(
            "codex",
            &output(
                "2026-12-10T17:00:03Z",
                "call_b",
                "Wall time: 0.1 seconds\nProcess exited with code 0\nOutput:\n",
            ),
        );
        let tasks = jobs.tasks();
        assert_eq!(tasks.len(), 1);
        assert_eq!(
            (
                tasks[0].id.as_str(),
                tasks[0].label.as_str(),
                tasks[0].state.as_str()
            ),
            ("call_a", "npm run dev", "running")
        );
        jobs.observe(
            "codex",
            &call(
                "2026-12-10T17:05:00Z",
                "call_c",
                "write_stdin",
                json!({"session_id":51234,"chars":""}),
            ),
        );
        jobs.observe(
            "codex",
            &output(
                "2026-12-10T17:05:05Z",
                "call_c",
                "Wall time: 5.0 seconds\nProcess running with session ID 51234\nOutput:\n",
            ),
        );
        assert_eq!(jobs.tasks()[0].state, "running");
        assert_eq!(jobs.tasks()[0].label, "npm run dev");
        jobs.observe(
            "codex",
            &call(
                "2026-12-10T17:10:00Z",
                "call_d",
                "write_stdin",
                json!({"session_id":51234,"chars":"\u{3}"}),
            ),
        );
        jobs.observe("codex", &json!({"timestamp":"2026-12-10T17:10:01Z","type":"response_item","payload":{"type":"function_call_output","call_id":"call_d","output":{"content":"Wall time: 0.5 seconds\nProcess exited with code 130\nOutput:\n"}}}));
        let task = &jobs.tasks()[0];
        assert_eq!(
            (task.state.as_str(), task.label.as_str()),
            ("failed", "npm run dev")
        );
        assert_eq!(task.elapsed_seconds, Some(600));
        // Other agents' rows are never read as Codex jobs.
        let mut other = TaskMonitor::default();
        other.observe(
            "antigravity",
            &call(
                "2026-12-10T17:00:00Z",
                "x",
                "exec_command",
                json!({"cmd":"a"}),
            ),
        );
        other.observe(
            "antigravity",
            &output(
                "2026-12-10T17:00:01Z",
                "x",
                "Process running with session ID 1",
            ),
        );
        assert!(other.tasks().is_empty());
        assert!(tracks_jobs("codex") && tracks_jobs("antigravity") && !tracks_jobs("opencode"));
    }

    /// Antigravity says when a command moves to the background, never when it ends.
    #[test]
    fn antigravity_background_commands_are_recorded_with_an_unknown_end() {
        let mut jobs = TaskMonitor::default();
        jobs.observe("antigravity", &json!({"step_index":111,"type":"PLANNER_RESPONSE","created_at":"2026-12-10T17:00:00Z",
            "tool_calls":[{"name":"run_command","args":{"CommandLine":"npm run build","WaitMsBeforeAsync":5000}}]}));
        jobs.observe("antigravity", &json!({"step_index":112,"type":"RUN_COMMAND","status":"RUNNING","created_at":"2026-12-10T17:00:05Z",
            "content":"Tool is running as a background task with task id /h/.gemini/antigravity/brain/c/.system_generated/tasks/task-112"}));
        // A command that finished within its wait starts no job.
        jobs.observe("antigravity", &json!({"step_index":114,"type":"RUN_COMMAND","status":"DONE","created_at":"2026-12-10T17:01:00Z",
            "content":"Exit code: 0\nOutput:\nok"}));
        let tasks = jobs.tasks();
        assert_eq!(tasks.len(), 1);
        assert_eq!(
            (
                tasks[0].id.as_str(),
                tasks[0].label.as_str(),
                tasks[0].state.as_str()
            ),
            ("task-112", "npm run build", "unknown")
        );
        assert_eq!(tasks[0].started_at.as_deref(), Some("2026-12-10T17:00:05Z"));
        assert_eq!(
            (tasks[0].elapsed_seconds, tasks[0].trust),
            (None, "unknown")
        );
        assert!(lifecycle_gap("antigravity").is_some() && lifecycle_gap("codex").is_none());
    }

    #[test]
    fn antigravity_2_generic_and_system_message_track_full_lifecycle() {
        let mut jobs = TaskMonitor::default();
        jobs.observe(
            "antigravity",
            &json!({
                "type": "GENERIC",
                "created_at": "2026-12-12T08:00:00Z",
                "content": "Created At: 2026-12-12T13:00:00+05:00\nTool is running as a background task with task id: conv-1/task-11\nTask Description: cargo test --workspace\nTask logs are available at: file:///tmp/task-11.log"
            }),
        );
        jobs.observe(
            "antigravity",
            &json!({
                "type": "GENERIC",
                "created_at": "2026-12-12T08:00:05Z",
                "content": "Tool is running as a background task with task id: conv-1/task-12\nTask Description: cargo clippy"
            }),
        );
        jobs.observe(
            "antigravity",
            &json!({
                "type": "GENERIC",
                "created_at": "2026-12-12T08:00:10Z",
                "content": "Tool is running as a background task with task id: conv-1/task-13\nTask Description: npm run lint"
            }),
        );

        let running = jobs.at("2026-12-12T08:00:30Z");
        assert_eq!(running.len(), 3);
        assert_eq!(running[0].id, "task-11");
        assert_eq!(running[0].label, "cargo test --workspace");
        assert_eq!(running[0].state, "running");
        assert_eq!(running[0].elapsed_seconds, Some(30));

        jobs.observe(
            "antigravity",
            &json!({
                "type": "SYSTEM_MESSAGE",
                "created_at": "2026-12-12T08:00:40Z",
                "content": "<SYSTEM_MESSAGE>\n[Message] timestamp=2026-12-12T08:00:40Z sender=conv-1/task-12 priority=MESSAGE_PRIORITY_HIGH content=Task id \"conv-1/task-12\" finished with result:\nDuration: 35s\nCommand exited with code 0.\n</SYSTEM_MESSAGE>"
            }),
        );
        jobs.observe(
            "antigravity",
            &json!({
                "type": "SYSTEM_MESSAGE",
                "created_at": "2026-12-12T08:00:45Z",
                "content": "<SYSTEM_MESSAGE>\n[Message] timestamp=2026-12-12T08:00:45Z sender=conv-1/task-13 priority=MESSAGE_PRIORITY_HIGH content=Task id \"conv-1/task-13\" finished with result:\nDuration: 35s\nCommand exited with code 1.\n</SYSTEM_MESSAGE>"
            }),
        );
        jobs.observe(
            "antigravity",
            &json!({
                "type": "SYSTEM_MESSAGE",
                "created_at": "2026-12-12T08:00:50Z",
                "content": "<SYSTEM_MESSAGE>\n[Message] timestamp=2026-12-12T08:00:50Z sender=conv-1/task-11 priority=MESSAGE_PRIORITY_LOW content=Task id \"conv-1/task-11\" was canceled with result:\nTool execution was canceled\n</SYSTEM_MESSAGE>"
            }),
        );

        let done = jobs.at("2026-12-12T08:01:00Z");
        assert_eq!(done[0].state, "stopped");
        assert_eq!(done[1].state, "completed");
        assert_eq!(done[2].state, "failed");
    }

    /// Issue #1009: the sandbox refused a command and Antigravity asked to run it outside. Noyce
    /// said it failed, while it waited for the person.
    #[test]
    fn an_antigravity_command_the_sandbox_refused_waits_for_the_person_and_goes_on() {
        let log = include_str!("../../../fixtures/antigravity/cli-1.6.7/transcript.jsonl");
        let rows: Vec<Value> = log
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let after = |rows: &[Value]| {
            let mut jobs = TaskMonitor::default();
            for row in rows {
                jobs.observe("antigravity", row);
            }
            jobs
        };
        let shown = |jobs: &TaskMonitor| -> Vec<(String, String)> {
            let tasks = jobs.tasks().into_iter();
            tasks.map(|task| (task.id, task.state)).collect()
        };
        let one = |id: &str, state: &str| vec![(id.to_owned(), state.to_owned())];
        assert_eq!(shown(&after(&rows[..5])), one("task-2", "failed"));
        let asked = after(&rows[..6]);
        assert_eq!(shown(&asked), one("task-2", "waiting"));
        // It waits as long as the person takes.
        let task = asked.at("2026-12-31T06:00:00Z").remove(0);
        assert_eq!(
            (task.state.as_str(), task.elapsed_seconds),
            ("waiting", None)
        );
        // Allowed: the same command runs, and is one task.
        assert_eq!(shown(&after(&rows[..7])), one("task-6", "running"));
        assert_eq!(shown(&after(&rows)), one("task-6", "completed"));
        // The other log of the same chat writes each argument as JSON text.
        let mut quoted = rows[..6].to_vec();
        for name in ["CommandLine", "BypassSandbox"] {
            let arg = &mut quoted[5]["tool_calls"][0]["args"][name];
            *arg = json!(arg.to_string());
        }
        assert_eq!(shown(&after(&quoted)), one("task-2", "waiting"));
        // Another command says nothing about this one.
        let mut other = rows[..6].to_vec();
        other[5]["tool_calls"][0]["args"]["CommandLine"] = json!("dir");
        assert_eq!(shown(&after(&other)), one("task-2", "failed"));
        // Not allowed, or over at once: the agent goes on, and the task has an end.
        for (status, content, state) in [
            ("ERROR", "The user denied permission", "failed"),
            ("DONE", "Command exited with code 0.", "completed"),
            ("DONE", "Command exited with code 3.", "failed"),
        ] {
            let mut rows = rows[..6].to_vec();
            rows.push(json!({"type":"GENERIC","status":status,"created_at":"2026-12-30T23:47:25Z","content":content}));
            rows.push(json!({"type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-12-30T23:47:27Z","content":"ok"}));
            assert_eq!(shown(&after(&rows)), one("task-2", state), "{content}");
        }
    }

    #[test]
    fn parse_antigravity_timer_duration_secs_handles_valid_and_invalid_labels() {
        assert_eq!(
            parse_antigravity_timer_duration_secs("Timer: 10s, Prompt: Check PR"),
            Some(10)
        );
        assert_eq!(
            parse_antigravity_timer_duration_secs("Timer: 3m, Prompt: Poll"),
            Some(180)
        );
        assert_eq!(
            parse_antigravity_timer_duration_secs("Timer: 1h30m, Prompt: Build"),
            Some(5400)
        );
        assert_eq!(
            parse_antigravity_timer_duration_secs("Timer: 2m30s, Prompt: Wait"),
            Some(150)
        );
        assert_eq!(
            parse_antigravity_timer_duration_secs("Cron: */5 * * * *, Prompt: Periodic"),
            None
        );
        assert_eq!(
            parse_antigravity_timer_duration_secs("Timer: bad, Prompt: x"),
            None
        );
        assert_eq!(
            parse_antigravity_timer_duration_secs("Timer: 0s, Prompt: x"),
            None
        );
    }

    #[test]
    fn antigravity_2_timer_completes_on_message_cancels_on_condition_and_expires_after_duration() {
        let mut jobs = TaskMonitor::default();

        // Active shell command task-10 alongside conditional Timer task-22.
        jobs.observe(
            "antigravity",
            &json!({
                "type": "GENERIC",
                "created_at": "2026-12-13T10:00:00Z",
                "content": "Tool is running as a background task with task id: conv-1/task-10\nTask Description: cargo test --workspace"
            }),
        );
        // Timer 1 (task-20, 10s): fires via [Message] sender=conv-1/task-20
        jobs.observe(
            "antigravity",
            &json!({
                "type": "GENERIC",
                "created_at": "2026-12-13T10:00:00Z",
                "content": "Tool is running as a background task with task id: conv-1/task-20\nTask Description: Timer: 10s, Prompt: Check PR"
            }),
        );
        // Timer 2 (task-21, 3m) with TimerCondition pointing at conv-1/task-10.
        jobs.observe(
            "antigravity",
            &json!({
                "type": "PLANNER_RESPONSE",
                "tool_calls": [{
                    "name": "schedule",
                    "args": {
                        "DurationSeconds": "180",
                        "Prompt": "\"Check workspace tests\"",
                        "TimerCondition": "\"conv-1/task-10\""
                    }
                }]
            }),
        );
        jobs.observe(
            "antigravity",
            &json!({
                "type": "GENERIC",
                "created_at": "2026-12-13T10:00:05Z",
                "content": "Tool is running as a background task with task id: conv-1/task-21\nTask Description: Timer: 3m, Prompt: Check workspace tests"
            }),
        );
        // Timer 3 (task-22, 12m) never logs a SYSTEM_MESSAGE (early-cancelled silently).
        jobs.observe(
            "antigravity",
            &json!({
                "type": "GENERIC",
                "created_at": "2026-12-13T10:00:05Z",
                "content": "Tool is running as a background task with task id: conv-1/task-22\nTask Description: Timer: 12m, Prompt: Check PR #670"
            }),
        );

        // At +8s all four are still running.
        assert_eq!(jobs.at("2026-12-13T10:00:08Z").len(), 4);

        // Timer 1 fires at +10s.
        jobs.observe(
            "antigravity",
            &json!({
                "type": "SYSTEM_MESSAGE",
                "created_at": "2026-12-13T10:00:10Z",
                "content": "<SYSTEM_MESSAGE>\n[Message] timestamp=2026-12-13T10:00:10Z sender=conv-1/task-20 priority=MESSAGE_PRIORITY_HIGH content=Check PR\n</SYSTEM_MESSAGE>"
            }),
        );

        // Shell task-10 finishes at +30s -> task-10 completed AND conditional Timer 2 stopped.
        jobs.observe(
            "antigravity",
            &json!({
                "type": "SYSTEM_MESSAGE",
                "created_at": "2026-12-13T10:00:30Z",
                "content": "<SYSTEM_MESSAGE>\n[Message] timestamp=2026-12-13T10:00:30Z sender=conv-1/task-10 priority=MESSAGE_PRIORITY_HIGH content=Task id \"conv-1/task-10\" finished with result:\nCommand exited with code 0.\n</SYSTEM_MESSAGE>"
            }),
        );

        let snap_5m = jobs.at("2026-12-13T10:05:00Z");
        let by_id = |id: &str| snap_5m.iter().find(|t| t.id == id).expect("task present");
        assert_eq!(by_id("task-10").state, "completed");
        assert_eq!(by_id("task-20").state, "completed");
        assert_eq!(by_id("task-20").label, "Timer: 10s, Prompt: Check PR");
        assert_eq!(by_id("task-21").state, "stopped");
        // Timer 3 (12m) is still running at +5m.
        assert_eq!(by_id("task-22").state, "running");

        // At +13m Timer 3 is past 12m + 5s -> marked stopped with estimated 720s duration.
        let snap_13m = jobs.at("2026-12-13T10:13:00Z");
        let t22_13m = snap_13m
            .iter()
            .find(|t| t.id == "task-22")
            .expect("task-22");
        assert_eq!(t22_13m.state, "stopped");
        assert_eq!(t22_13m.elapsed_seconds, Some(720));
        assert_eq!(t22_13m.trust, "estimated");

        // Past +1h13m (1h past timer expiration) Timer 3 ages out completely.
        let snap_late = jobs.at("2026-12-13T11:13:00Z");
        assert!(snap_late.iter().all(|t| t.id != "task-22"));

        // Force-cancellation notice marks any active tasks and timers stopped.
        jobs.observe(
            "antigravity",
            &json!({
                "type": "GENERIC",
                "created_at": "2026-12-13T10:02:00Z",
                "content": "Tool is running as a background task with task id: conv-1/task-30\nTask Description: long command"
            }),
        );
        jobs.observe(
            "antigravity",
            &json!({
                "type": "SYSTEM_MESSAGE",
                "created_at": "2026-12-13T10:02:10Z",
                "content": "<SYSTEM_MESSAGE>\n[Message] timestamp=2026-12-13T10:02:10Z sender=system priority=MESSAGE_PRIORITY_LOW content=[Notice] All your subagents and background tasks have been stopped due to user force cancellation.\n</SYSTEM_MESSAGE>"
            }),
        );
        let after_cancel = jobs.at("2026-12-13T10:02:20Z");
        assert_eq!(
            after_cancel
                .iter()
                .find(|t| t.id == "task-30")
                .expect("task-30")
                .state,
            "stopped"
        );

        // TimerCondition "any" cancels on the next non-system [Message], never on sender=system.
        jobs.observe(
            "antigravity",
            &json!({
                "type": "PLANNER_RESPONSE",
                "tool_calls": [{
                    "name": "schedule",
                    "args": { "DurationSeconds": "300", "TimerCondition": "\"any\"" }
                }]
            }),
        );
        jobs.observe(
            "antigravity",
            &json!({
                "type": "GENERIC",
                "created_at": "2026-12-13T10:03:00Z",
                "content": "Tool is running as a background task with task id: conv-1/task-40\nTask Description: Timer: 5m, Prompt: wait any"
            }),
        );
        jobs.observe(
            "antigravity",
            &json!({
                "type": "SYSTEM_MESSAGE",
                "created_at": "2026-12-13T10:03:05Z",
                "content": "<SYSTEM_MESSAGE>\n[Message] timestamp=2026-12-13T10:03:05Z sender=system priority=MESSAGE_PRIORITY_LOW content=system notice\n</SYSTEM_MESSAGE>"
            }),
        );
        assert_eq!(
            jobs.at("2026-12-13T10:03:06Z")
                .iter()
                .find(|t| t.id == "task-40")
                .expect("task-40")
                .state,
            "running"
        );
        jobs.observe(
            "antigravity",
            &json!({
                "type": "SYSTEM_MESSAGE",
                "created_at": "2026-12-13T10:03:10Z",
                "content": "<SYSTEM_MESSAGE>\n[Message] timestamp=2026-12-13T10:03:10Z sender=subagent-1 priority=MESSAGE_PRIORITY_HIGH content=done\n</SYSTEM_MESSAGE>"
            }),
        );
        assert_eq!(
            jobs.at("2026-12-13T10:03:11Z")
                .iter()
                .find(|t| t.id == "task-40")
                .expect("task-40")
                .state,
            "stopped"
        );
    }

    /// Antigravity never records a job's end, so its process says whether it still runs.
    #[test]
    fn a_job_with_no_recorded_end_runs_while_its_process_lives() {
        let mut jobs = TaskMonitor::default();
        jobs.observe(
            "antigravity",
            &json!({"type":"RUN_COMMAND","created_at":"2026-12-10T17:00:10Z",
            "content":"Tool is running as a background task with task id c/task-1"}),
        );
        let launch = DateTime::parse_from_rfc3339("2026-12-10T17:00:10Z")
            .unwrap()
            .timestamp();
        let start = |offset: i64| u64::try_from(launch + offset).unwrap();
        let now = "2026-12-10T17:01:00Z";
        // The command started 5 s before it moved to the background: running, estimated.
        let mut tasks = jobs.at(now);
        confirm_by_process(&mut tasks, &[start(-3600), start(-5)], now);
        assert_eq!(
            (
                tasks[0].state.as_str(),
                tasks[0].elapsed_seconds,
                tasks[0].trust
            ),
            ("running", Some(55), "estimated")
        );
        // Its process is gone, or only processes from other times are alive: unknown.
        for starts in [vec![], vec![start(-3600), start(30)]] {
            let mut tasks = jobs.at(now);
            confirm_by_process(&mut tasks, &starts, now);
            assert_eq!(
                (tasks[0].state.as_str(), tasks[0].trust),
                ("unknown", "unknown")
            );
        }
        // A job whose end is recorded is never changed by processes.
        let mut done = TaskMonitor::default();
        done.observe("claude-code", &json!({"type":"user","timestamp":"2026-12-10T17:00:10Z","message":{"content":"<task-notification><task-id>j</task-id><status>completed</status></task-notification>"}}));
        let mut tasks = done.at(now);
        confirm_by_process(&mut tasks, &[start(0)], now);
        assert_eq!(tasks[0].state, "completed");
    }

    #[test]
    fn a_job_in_a_quiet_log_is_no_longer_running() {
        let mut jobs = TaskMonitor::default();
        jobs.observe("claude-code", &json!({"timestamp":"2026-12-06T10:00:00Z","toolUseResult":{"isAsync":true,"backgroundTaskId":"j","description":"dev server"}}));
        let mut fresh = jobs.at("2026-12-06T11:00:00Z");
        settle_quiet_log(
            &mut fresh,
            "2026-12-06T10:00:00.5+00:00",
            "2026-12-06T11:00:00Z",
        );
        assert_eq!(fresh[0].state, "running");
        let mut quiet = jobs.at("2026-12-06T12:30:00Z");
        settle_quiet_log(
            &mut quiet,
            "2026-12-06T10:00:00.5+00:00",
            "2026-12-06T12:30:00Z",
        );
        assert_eq!(quiet[0].state, "unknown");
    }

    #[test]
    fn unknown_states_are_not_success_and_old_running_jobs_expire() {
        let mut jobs = TaskMonitor::default();
        jobs.observe("claude-code", &json!({"timestamp":"2026-12-01T10:00:00Z","toolUseResult":{"isAsync":true,"backgroundTaskId":"j","description":"TOKEN=secret"}}));
        let tasks = jobs.at("2026-12-06T10:00:00Z");
        assert_eq!(tasks[0].state, "unknown");
        assert!(!tasks[0].label.contains("secret"));
        jobs.observe("claude-code", &json!({"type":"user","message":{"content":"<task-notification><task-id>j</task-id><status>surprise</status></task-notification>"}}));
        assert_eq!(jobs.tasks()[0].state, "unknown");
    }
}

#[cfg(test)]
mod notification_tests {
    use super::*;
    use crate::notifications::NotificationSettings;
    #[test]
    fn only_fresh_terminal_jobs_notify_and_preferences_apply() {
        let mut monitor = TaskMonitor::default();
        monitor.observe("claude-code", &serde_json::json!({"timestamp":"2026-12-06T10:00:00Z","type":"user","message":{"content":"<task-notification><task-id>j</task-id><status>failed</status></task-notification>"}}));
        let task = &monitor.tasks()[0];
        assert!(
            task.notification(&NotificationSettings::default(), "2026-12-06T10:01:00Z")
                .is_some()
        );
        assert!(
            task.notification(&NotificationSettings::default(), "2026-12-06T11:00:00Z")
                .is_none()
        );
        assert!(
            task.notification(&NotificationSettings::default(), "2026-12-05T10:01:00Z")
                .is_none()
        );
        let settings = NotificationSettings {
            background_failed: false,
            ..NotificationSettings::default()
        };
        assert!(
            task.notification(&settings, "2026-12-06T10:01:00Z")
                .is_none()
        );
    }
}

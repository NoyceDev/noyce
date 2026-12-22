//! Codex tool calls and results for the chat ledger.
//!
//! Codex logs a call in one of three shapes: a function call with JSON arguments, a patch given as
//! plain text, or `exec`, a script that runs several tools (`await tools.exec_command({cmd:
//! "..."})`) and prints each result. A command that outlives its call is polled by a later one
//! (`write_stdin` for a command, `wait` for a whole script).

use crate::ParsedBatch;
use crate::steps::{
    CallResult, CallSite, Steps, new_step, number_after, patch_paths, step_from_call,
};
use chrono::{DateTime, Utc};
use noyce_core::ledger::{StepClass, ToolStep, classify_tool};
use serde_json::{Map, Value, json};

/// Marks the handle of a script that is still running, apart from a command's session id.
const CELL: &str = "cell:";

/// Records one `response_item`: a tool call, or the output of one.
pub(crate) fn record(
    steps: &mut Steps,
    site: CallSite<'_>,
    payload: &Map<String, Value>,
    batch: &mut ParsedBatch,
) {
    let field = |key: &str| payload.get(key).and_then(Value::as_str);
    let Some(call_id) = field("call_id") else {
        return;
    };
    let site = CallSite { call_id, ..site };
    match field("type") {
        Some("function_call") => {
            let input = field("arguments")
                .and_then(|raw| serde_json::from_str(raw).ok())
                .unwrap_or(Value::Null);
            let step = function_step(site, field("name").unwrap_or("tool"), &input);
            steps.start(step, batch);
        }
        Some("local_shell_call") => {
            let input = payload.get("action").unwrap_or(&Value::Null);
            steps.start(function_step(site, "local_shell", input), batch);
        }
        Some("custom_tool_call") => {
            let input = field("input").unwrap_or("");
            match field("name").unwrap_or("tool") {
                "exec" => {
                    for step in script_steps(site, input) {
                        steps.start(step, batch);
                    }
                }
                name => steps.start(patch_or_plain(site, name, input), batch),
            }
        }
        Some("function_call_output" | "custom_tool_call_output") => {
            finish(steps, site, payload.get("output"), batch);
        }
        _ => {}
    }
}

fn function_step(site: CallSite<'_>, name: &str, input: &Value) -> ToolStep {
    let cwd = input
        .get("workdir")
        .or_else(|| input.get("working_directory"))
        .and_then(Value::as_str)
        .or(site.cwd);
    let site = CallSite { cwd, ..site };
    if let Some(id) = poll_handle(name, input) {
        return poll_step(site, name, id);
    }
    // `shell` can carry a patch: `["apply_patch", "*** Begin Patch ..."]`.
    let raw = ["command", "cmd"]
        .iter()
        .find_map(|key| input.get(*key))
        .map(|command| match command {
            Value::String(text) => text.clone(),
            other => other
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(" "),
        });
    match raw {
        Some(command) if command.contains("*** Begin Patch") => {
            patch_or_plain(site, "apply_patch", &command)
        }
        _ => step_from_call(site, name, input),
    }
}

/// The id a polling call waits on.
fn poll_handle(name: &str, input: &Value) -> Option<String> {
    let (key, prefix) = match name {
        "write_stdin" => ("session_id", ""),
        "wait" => ("cell_id", CELL),
        _ => return None,
    };
    match input.get(key)? {
        Value::String(id) => Some(format!("{prefix}{id}")),
        Value::Number(id) => Some(format!("{prefix}{id}")),
        _ => None,
    }
}

fn poll_step(site: CallSite<'_>, name: &str, handle: String) -> ToolStep {
    let mut step = new_step(site, StepClass::Other, name, None, None, Vec::new(), None);
    step.handle = Some(handle);
    step
}

fn patch_or_plain(site: CallSite<'_>, name: &str, input: &str) -> ToolStep {
    let class = classify_tool(name);
    let paths = if class == StepClass::Edit {
        patch_paths(input)
    } else {
        Vec::new()
    };
    new_step(site, class, name, None, None, paths, None)
}

/// One step per tool a script calls, in order.
fn script_steps(site: CallSite<'_>, script: &str) -> Vec<ToolStep> {
    let mut steps = Vec::new();
    let mut rest = script;
    while let Some(at) = rest.find("tools.") {
        rest = &rest[at + "tools.".len()..];
        let end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(rest.len());
        let (name, after) = rest.split_at(end);
        if name.is_empty() || !after.trim_start().starts_with('(') {
            continue;
        }
        let args = arguments(after);
        let call_id = format!("{}:{}", site.call_id, steps.len());
        let site = CallSite {
            call_id: &call_id,
            ..site
        };
        let value = |keys: &[&str]| keys.iter().find_map(|key| js_value(args, key));
        let step = match name {
            // The patch may sit in a variable, so its headers are read from the whole script.
            "apply_patch" => patch_or_plain(site, name, &unescape(script)),
            "update_plan" => {
                // `{plan:[{step:"...",status:"..."},...]}`: one object per task.
                let plan: Vec<Value> = args
                    .split('{')
                    .filter_map(|item| {
                        let status = js_value(item, "status").unwrap_or_default();
                        Some(json!({"step": js_value(item, "step")?, "status": status}))
                    })
                    .collect();
                step_from_call(site, name, &json!({ "plan": plan }))
            }
            "write_stdin" => poll_step(site, name, value(&["session_id"]).unwrap_or_default()),
            _ => {
                let mut input = Map::new();
                for (from, to) in [
                    ("cmd", "cmd"),
                    ("command", "cmd"),
                    ("workdir", "workdir"),
                    ("path", "path"),
                    ("query", "query"),
                    ("q", "query"),
                    ("pattern", "pattern"),
                ] {
                    if let Some(text) = value(&[from]) {
                        input.entry(to).or_insert(json!(text));
                    }
                }
                function_step(site, name, &Value::Object(input))
            }
        };
        steps.push(step);
        rest = &after[args.len()..];
    }
    steps
}

/// The text from an opening bracket to the one that closes it, strings skipped.
fn arguments(text: &str) -> &str {
    let mut depth = 0_i32;
    let mut quote = None;
    let mut escaped = false;
    for (at, c) in text.char_indices() {
        if escaped {
            escaped = false;
        } else if let Some(open) = quote {
            match c {
                '\\' => escaped = true,
                _ if c == open => quote = None,
                _ => {}
            }
        } else {
            match c {
                '"' | '\'' | '`' => quote = Some(c),
                '(' | '{' | '[' => depth += 1,
                ')' | '}' | ']' => {
                    depth -= 1;
                    if depth == 0 {
                        return &text[..at + c.len_utf8()];
                    }
                }
                _ => {}
            }
        }
    }
    text
}

/// The literal value of `key` in a JavaScript object: a string or a number.
fn js_value(args: &str, key: &str) -> Option<String> {
    let mut from = 0;
    while let Some(found) = args[from..].find(key) {
        let start = from + found;
        from = start + key.len();
        let named = !args[..start]
            .ends_with(|c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '$'));
        let rest = args[from..].trim_start_matches(['"', '\'']).trim_start();
        let Some(value) = rest.strip_prefix(':').filter(|_| named) else {
            continue;
        };
        let value = value.trim_start();
        let Some(quote) = value
            .chars()
            .next()
            .filter(|c| matches!(c, '"' | '\'' | '`'))
        else {
            let end = value
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(value.len());
            return (end > 0).then(|| value[..end].to_owned());
        };
        let body = &value[1..];
        let mut escaped = false;
        let end = body.char_indices().find(|(_, c)| {
            let closes = *c == quote && !escaped;
            escaped = *c == '\\' && !escaped;
            closes
        });
        return Some(unescape(&body[..end.map_or(body.len(), |(at, _)| at)]));
    }
    None
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

/// What one result says about the command it belongs to.
struct Reading {
    exit_code: Option<i32>,
    /// Session id of a command that is still running.
    running: Option<String>,
    output: String,
}

fn read_result(text: &str) -> Reading {
    // What comes after "Output:" was printed by the command; only what is before it is Codex's.
    let (head, output) = match text.split_once("Output:\n") {
        Some((head, output)) => (head, output),
        None => (text, text),
    };
    let json = head
        .find('{')
        .and_then(|at| serde_json::from_str::<Value>(&text[at..]).ok());
    if let Some(value) = json.filter(|v| v.get("output").is_some() || v.get("exit_code").is_some())
    {
        let code = value
            .get("exit_code")
            .or_else(|| value.get("metadata")?.get("exit_code"))
            .and_then(Value::as_i64)
            .and_then(|code| i32::try_from(code).ok());
        let session = value.get("session_id").filter(|_| code.is_none());
        return Reading {
            exit_code: code,
            running: session.map(|id| id.to_string().trim_matches('"').to_owned()),
            output: value
                .get("output")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned(),
        };
    }
    // Plain text, or a JSON result Codex cut in the middle.
    let code = ["exited with code ", "Exit code: ", "\"exit_code\":"]
        .iter()
        .find_map(|label| number_after(head, label));
    let running = ["running with session ID ", "\"session_id\":"]
        .iter()
        .find_map(|label| number_after(head, label))
        .filter(|_| code.is_none());
    Reading {
        exit_code: code,
        running: running.map(|id| id.to_string()),
        output: output.to_owned(),
    }
}

fn finish(steps: &mut Steps, site: CallSite<'_>, output: Option<&Value>, batch: &mut ParsedBatch) {
    let parts: Vec<&str> = match output {
        Some(Value::String(text)) => vec![text.as_str()],
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|item| item.get("text").and_then(Value::as_str))
            .collect(),
        _ => Vec::new(),
    };
    // A result read here is for the call itself, or for the script a `wait` polled.
    let waited = steps
        .get(site.call_id)
        .and_then(|step| step.handle.clone())
        .filter(|handle| handle.starts_with(CELL));
    let owned = match &waited {
        Some(cell) => steps
            .matching(cell)
            .into_iter()
            .filter(|step| step.call_id != site.call_id)
            .collect(),
        None => steps.matching(&format!("{}:", site.call_id)),
    };
    let done = CallResult {
        failed: Some(false),
        ..CallResult::default()
    };
    if waited.is_some() {
        steps.finish(site.call_id, site.at, &done, batch);
    }
    let head = parts.first().copied().unwrap_or("");
    if owned.is_empty() {
        if waited.is_none() {
            settle(
                steps,
                site.call_id,
                site.at,
                &read_result(&parts.join("\n")),
                batch,
            );
        }
        return;
    }
    if let Some(rest) = head.strip_prefix("Script running with cell ID ") {
        let cell = rest.split_whitespace().next().unwrap_or("");
        for step in &owned {
            steps.background(&step.call_id, &format!("{CELL}{cell}"), batch);
        }
        return;
    }
    let failed = !head.starts_with("Script completed");
    let ran = |step: &&ToolStep| step.class == StepClass::Shell || step.tool_name == "write_stdin";
    let mut results: Vec<Reading> = parts
        .iter()
        .filter(|part| part.contains("\"wall_time_seconds\""))
        .map(|part| read_result(part))
        .collect();
    // Results come in the order of the calls. With another count (the script printed something of
    // its own) it is not clear whose they are, so none is used: only the script's end is known,
    // which can say that it failed and never that a command worked.
    if results.len() != owned.iter().filter(ran).count() {
        results.clear();
    }
    let mut results = results.into_iter();
    for step in owned.iter().filter(ran) {
        let reading = results.next().unwrap_or_else(|| Reading {
            exit_code: None,
            running: None,
            output: parts.get(1..).unwrap_or_default().join("\n"),
        });
        if failed && reading.exit_code.is_none() && reading.running.is_none() {
            fail(steps, step, site.at, &reading.output, batch);
        } else {
            settle(steps, &step.call_id, site.at, &reading, batch);
        }
    }
    for step in owned.iter().filter(|step| !ran(step)) {
        if failed {
            let text = parts.get(1..).unwrap_or_default().join("\n");
            fail(steps, step, site.at, &text, batch);
        } else {
            steps.finish(&step.call_id, site.at, &done, batch);
        }
    }
}

fn fail(
    steps: &mut Steps,
    step: &ToolStep,
    at: DateTime<Utc>,
    output: &str,
    batch: &mut ParsedBatch,
) {
    let result = CallResult {
        failed: Some(true),
        exit_code: None,
        output,
    };
    steps.finish(&step.call_id, at, &result, batch);
}

/// Applies one result to its call, and through a poll to the command it polled.
fn settle(
    steps: &mut Steps,
    call_id: &str,
    at: DateTime<Utc>,
    reading: &Reading,
    batch: &mut ParsedBatch,
) {
    let Some(step) = steps.get(call_id) else {
        return;
    };
    let is_command = step.class == StepClass::Shell;
    let polled = step.handle.clone().filter(|_| !is_command);
    let result = CallResult {
        // Other tools log no status; their failures come as an aborted or failed call.
        failed: (!is_command).then(|| reading.output.starts_with("aborted by user")),
        exit_code: reading.exit_code,
        output: &reading.output,
    };
    if let Some(handle) = polled {
        if reading.running.is_none()
            && let Some(command) = steps.running(&handle)
        {
            let result = CallResult {
                failed: None,
                ..result
            };
            steps.finish(&command, at, &result, batch);
        }
        let done = CallResult {
            failed: Some(false),
            ..CallResult::default()
        };
        steps.finish(call_id, at, &done, batch);
    } else if let Some(session) = &reading.running {
        steps.background(call_id, session, batch);
    } else {
        steps.finish(call_id, at, &result, batch);
    }
}

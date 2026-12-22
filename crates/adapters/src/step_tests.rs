//! Ledger tool steps, per agent, over logs in each agent's own format.

use crate::{
    FileCtx, ParsedBatch, SourceAdapter, antigravity::AntigravityAdapter, claude::ClaudeAdapter,
    codex::CodexAdapter, opencode::OpenCodeAdapter,
};
use noyce_core::ledger::{StepClass, StepOutcome, TodoStatus, ToolStep};

fn fixture(path: &str) -> String {
    std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures")
            .join(path),
    )
    .expect("fixture")
    .replace("\r\n", "\n")
}

/// One line per step, so a snapshot reads as the story of the session.
fn story(steps: &[ToolStep]) -> Vec<String> {
    steps
        .iter()
        .map(|s| {
            let mut line = format!(
                "{} {} {} {}",
                s.call_id,
                s.class.as_str(),
                s.tool_name,
                s.outcome.as_str()
            );
            for (label, value) in [
                ("paths", (!s.paths.is_empty()).then(|| s.paths.join(", "))),
                ("command", s.command.clone()),
                ("query", s.query.clone()),
                ("exit", s.exit_code.map(|c| c.to_string())),
                (
                    "test",
                    s.test.as_ref().map(|t| {
                        format!("{} {:?}/{:?} {:?}", t.runner, t.passed, t.failed, t.failing)
                    }),
                ),
                ("error", s.error_line.clone()),
                (
                    "todos",
                    s.todos.as_ref().map(|t| {
                        t.iter()
                            .map(|i| format!("{}={}", i.text, i.status.as_str()))
                            .collect::<Vec<_>>()
                            .join("; ")
                    }),
                ),
                ("running", s.handle.clone()),
            ] {
                if let Some(value) = value {
                    line.push_str(&format!(" | {label}: {value}"));
                }
            }
            line
        })
        .collect()
}

macro_rules! assert_story {
    ($name:literal, $batch:expr) => {
        insta::with_settings!({snapshot_path => std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("snapshots")}, {
            insta::assert_debug_snapshot!($name, story(&$batch.tool_steps));
        });
    };
}

/// Every line in a chunk of its own, each read by a new adapter that only knows what ingest hands
/// it: the calls stored without a result. This is how a live chat is read.
fn line_by_line<A: SourceAdapter>(log: &str, path: &str, new: impl Fn() -> A) -> Vec<ToolStep> {
    let mut stored: Vec<ToolStep> = Vec::new();
    let mut offset = 0;
    for line in log.split_inclusive('\n') {
        let ctx = FileCtx {
            source_path: path.to_owned(),
            source_offset: offset,
            fallback_cwd: Some("/workspace/shop".to_owned()),
            open_steps: stored
                .iter()
                .filter(|s| s.ended_at.is_none())
                .cloned()
                .collect(),
            ..FileCtx::default()
        };
        offset += line.len() as u64;
        for step in new().parse(&ctx, line.as_bytes()).tool_steps {
            match stored.iter_mut().find(|s| s.call_id == step.call_id) {
                Some(known) => *known = step,
                None => stored.push(step),
            }
        }
    }
    stored
}

fn assert_nothing_private(batch: &ParsedBatch) {
    let all = serde_json::to_string(&batch.tool_steps).expect("json");
    for body in [
        "BODY_OLD",
        "BODY_NEW",
        "FILE_BODY",
        "PROMPT_BODY",
        "abcdefghijklmnop",
    ] {
        assert!(!all.contains(body), "{body} must not be kept");
    }
}

const CLAUDE: &str = "claude-code/2026-12-ledger/session.jsonl";

#[test]
fn claude_steps_snapshot() {
    let batch = ClaudeAdapter::new().parse(&FileCtx::default(), fixture(CLAUDE).as_bytes());
    assert_story!("claude_ledger_steps", batch);
    assert_nothing_private(&batch);
}

#[test]
fn claude_result_in_later_chunk() {
    let log = fixture(CLAUDE);
    let whole = ClaudeAdapter::new()
        .parse(&FileCtx::default(), log.as_bytes())
        .tool_steps;
    let live = line_by_line(&log, "s.jsonl", ClaudeAdapter::new);
    assert_eq!(story(&live), story(&whole));
    // The call alone is reported as unfinished, then exactly once with its result.
    let failing: String = log
        .lines()
        .filter(|l| l.contains("toolu_04"))
        .map(|l| format!("{l}\n"))
        .collect();
    let (call, result) = failing.split_once('\n').expect("two lines");
    let mut adapter = ClaudeAdapter::new();
    let first = adapter
        .parse(&FileCtx::default(), format!("{call}\n").as_bytes())
        .tool_steps;
    assert_eq!((first.len(), first[0].ended_at), (1, None));
    let second = adapter
        .parse(&FileCtx::default(), result.as_bytes())
        .tool_steps;
    assert_eq!(second.len(), 1);
    assert_eq!(second[0].outcome, StepOutcome::Failed);
    assert_eq!(second[0].test.as_ref().and_then(|t| t.failed), Some(1));
}

/// Claude Code's newer list: one call per task, numbered by the result.
#[test]
fn claude_task_calls_emit_numbered_todos() {
    let call = |id: &str, name: &str, input: serde_json::Value| {
        serde_json::json!({"type":"assistant","sessionId":"s","uuid":id,"timestamp":"2026-12-20T10:00:00Z",
            "message":{"id":id,"role":"assistant","model":"m","content":[{"type":"tool_use","id":id,"name":name,"input":input}]}})
    };
    let result = |id: &str, text: &str| {
        serde_json::json!({"type":"user","sessionId":"s","uuid":format!("r{id}"),"timestamp":"2026-12-20T10:00:01Z",
            "message":{"role":"user","content":[{"type":"tool_result","tool_use_id":id,"content":text}]}})
    };
    let log: String = [
        call(
            "t1",
            "TaskCreate",
            serde_json::json!({"subject":"Parse the log","description":"PRIVATE"}),
        ),
        result("t1", "Task #7 created successfully: Parse the log"),
        call(
            "t2",
            "TaskUpdate",
            serde_json::json!({"taskId":"7","status":"completed"}),
        ),
        result("t2", "Updated task #7 status"),
        call(
            "t3",
            "TaskUpdate",
            serde_json::json!({"taskId":"8","status":"deleted"}),
        ),
        call("t4", "TaskList", serde_json::json!({})),
    ]
    .iter()
    .map(|line| format!("{line}\n"))
    .collect();
    let steps = line_by_line(&log, "s.jsonl", ClaudeAdapter::new);
    let todos: Vec<_> = steps
        .iter()
        .map(|s| {
            let item = s.todos.as_ref().and_then(|t| t.first());
            item.map(|t| (t.text.as_str(), t.status))
        })
        .collect();
    assert_eq!(
        todos,
        [
            Some(("#7 Parse the log", TodoStatus::Open)),
            Some(("#7", TodoStatus::Done)),
            Some(("#8", TodoStatus::Dropped)),
            None
        ]
    );
}

#[test]
fn claude_todowrite_emits_todos() {
    let steps = ClaudeAdapter::new()
        .parse(&FileCtx::default(), fixture(CLAUDE).as_bytes())
        .tool_steps;
    let todos = steps[0].todos.as_ref().expect("todos");
    assert_eq!(
        todos.iter().map(|t| t.status).collect::<Vec<_>>(),
        [TodoStatus::InProgress, TodoStatus::Open]
    );
}

#[test]
fn claude_unknown_tool_is_other() {
    let line = r#"{"type":"assistant","timestamp":"2026-12-22T09:00:00Z","sessionId":"s","message":{"role":"assistant","content":[{"type":"tool_use","id":"t1","name":"BrandNew","input":{"weird":[1,2]}},{"type":"tool_use","name":"NoId","input":{}}]}}"#;
    let steps = ClaudeAdapter::new()
        .parse(&FileCtx::default(), line.as_bytes())
        .tool_steps;
    assert_eq!(steps.len(), 1);
    assert_eq!(
        (steps[0].class, steps[0].outcome),
        (StepClass::Other, StepOutcome::Unknown)
    );
}

#[test]
fn claude_truncated_result_line_counts_parse_error() {
    let log = fixture(CLAUDE);
    let cut = &log[..log.len() - 40];
    let batch = ClaudeAdapter::new().parse(&FileCtx::default(), cut.as_bytes());
    assert_eq!(batch.parse_errors, 1);
    assert_eq!(batch.tool_steps.last().expect("step").ended_at, None);
}

const CODEX: &str = "codex/2026-12-ledger/rollout.jsonl";
const CODEX_PATH: &str = "rollout-2026-12-22T09-00-00-019b4000-0000-7000-8000-000000000001.jsonl";

fn codex_whole() -> ParsedBatch {
    let ctx = FileCtx {
        source_path: CODEX_PATH.to_owned(),
        ..FileCtx::default()
    };
    CodexAdapter::new().parse(&ctx, fixture(CODEX).as_bytes())
}

#[test]
fn codex_steps_snapshot() {
    let batch = codex_whole();
    assert_story!("codex_ledger_steps", batch);
    assert_nothing_private(&batch);
}

#[test]
fn codex_output_in_later_chunk() {
    let live = line_by_line(&fixture(CODEX), CODEX_PATH, CodexAdapter::new);
    // Later chunks do not name the folder, so their patch paths stay relative.
    let relative = |steps: &[ToolStep]| story(steps).join("\n").replace("/workspace/shop/", "");
    assert_eq!(relative(&live), relative(&codex_whole().tool_steps));
}

#[test]
fn codex_update_plan_emits_todos() {
    let steps = codex_whole().tool_steps;
    let last = steps
        .iter()
        .rev()
        .find_map(|s| s.todos.as_ref())
        .expect("todos");
    assert!(
        last.iter().all(|t| t.status == TodoStatus::Done),
        "{last:?}"
    );
}

#[test]
fn codex_patch_paths() {
    let steps = codex_whole().tool_steps;
    let edits: Vec<_> = steps
        .iter()
        .filter(|s| s.class == StepClass::Edit)
        .map(|s| s.paths.clone())
        .collect();
    assert_eq!(
        edits,
        [
            ["/workspace/shop/src/cart.py", "/workspace/shop/src/tax.py"],
            [
                "/workspace/shop/src/total.py",
                "/workspace/shop/src/rate.py"
            ],
        ]
    );
}

const AGY: &str = "antigravity/2026-12-ledger/transcript.jsonl";
const AGY_PATH: &str = "/home/u/.gemini/antigravity-cli/brain/aaaaaaaa-1111-4222-8333-444444444444/.system_generated/logs/transcript.jsonl";

fn agy_whole() -> ParsedBatch {
    let ctx = FileCtx {
        source_path: AGY_PATH.to_owned(),
        ..FileCtx::default()
    };
    AntigravityAdapter::new().parse(&ctx, fixture(AGY).as_bytes())
}

#[test]
fn antigravity_steps_snapshot() {
    let batch = agy_whole();
    assert_story!("antigravity_ledger_steps", batch);
    assert_nothing_private(&batch);
}

#[test]
fn antigravity_resolution_sets_outcome() {
    let live = line_by_line(&fixture(AGY), AGY_PATH, AntigravityAdapter::new);
    assert_eq!(story(&live), story(&agy_whole().tool_steps));
    let background = live
        .iter()
        .find(|s| s.command.as_deref() == Some("npx vitest run --coverage"))
        .expect("step");
    assert_eq!(background.outcome, StepOutcome::Ok);
    assert_eq!(background.test.as_ref().and_then(|t| t.passed), Some(3));
}

/// OpenCode's log carries messages and token counts, no tool parts: its chats hand over their
/// messages, topics and requests, and the files come from git.
#[test]
fn opencode_has_no_steps() {
    let batch = OpenCodeAdapter::new().parse(
        &FileCtx::default(),
        fixture("opencode/sample.jsonl").as_bytes(),
    );
    assert!(!batch.chat_events.is_empty() && batch.tool_steps.is_empty());
}

#[test]
fn codex_script_plan_and_unknown_results() {
    let line = |payload: serde_json::Value| {
        format!(
            "{}\n",
            serde_json::json!({"timestamp": "2026-12-22T09:00:00Z", "type": "response_item", "payload": payload})
        )
    };
    let call = |id: &str, input: &str| {
        line(
            serde_json::json!({"type": "custom_tool_call", "name": "exec", "call_id": id, "input": input}),
        )
    };
    let output = |id: &str, text: &str| {
        line(
            serde_json::json!({"type": "custom_tool_call_output", "call_id": id, "output": [
            {"type": "input_text", "text": "Script completed\nWall time 0 seconds\nOutput:\n"}, {"type": "input_text", "text": text}]}),
        )
    };
    let log = [
        call("a", r#"await tools.update_plan({plan:[{step:"One, two",status:"completed"},{"step":"Three","status":"pending"}]})"#),
        // The script prints a value of its own, so how the command ended is not known.
        call("b", r#"const r = await tools.exec_command({cmd:"make"}); text(r.output.length)"#),
        output("b", "812"),
        call("c", "tools.exec_command({cmd:"),
        call("d", "tools. tools.() \\"),
    ]
    .concat();
    let steps = CodexAdapter::new()
        .parse(&FileCtx::default(), log.as_bytes())
        .tool_steps;
    let todos = steps[0].todos.as_ref().expect("todos");
    assert_eq!(
        (todos[0].text.as_str(), todos[0].status, todos[1].status),
        ("One, two", TodoStatus::Done, TodoStatus::Open)
    );
    assert_eq!(
        (steps[1].outcome, steps[1].ended_at.is_some()),
        (StepOutcome::Unknown, true)
    );
    assert_eq!(steps.len(), 3, "a broken script is skipped, not fatal");
}

#[test]
fn antigravity_update_steps_emits_todos() {
    let line = r#"{"step_index":4,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-12-22T09:00:00Z","tool_calls":[{"name":"update_steps","args":{"steps":"[{\"status\":\"done\",\"title\":\"Add tax\"},{\"status\":\"in_progress\",\"title\":\"Run tests\"}]"}}]}"#;
    let steps = AntigravityAdapter::new()
        .parse(&FileCtx::default(), line.as_bytes())
        .tool_steps;
    assert_eq!(steps[0].class, StepClass::Todo);
    let todos = steps[0].todos.as_ref().expect("todos");
    assert_eq!(
        (todos[0].text.as_str(), todos[0].status),
        ("Add tax", TodoStatus::Done)
    );
    assert_eq!(todos[1].status, TodoStatus::InProgress);
}

/// A script that prints fewer results than it ran commands leaves unclear whose they are: a
/// failure must not land on the wrong command.
#[test]
fn codex_results_that_cannot_be_matched_are_unknown() {
    let line = |payload: serde_json::Value| {
        format!(
            "{}\n",
            serde_json::json!({"timestamp": "2026-12-22T09:00:00Z", "type": "response_item", "payload": payload})
        )
    };
    let log = line(
        serde_json::json!({"type": "custom_tool_call", "name": "exec", "call_id": "a", "input":
        "const a = await tools.exec_command({cmd:\"one\"}); text(await tools.exec_command({cmd:\"two\"}));"}),
    ) + &line(
        serde_json::json!({"type": "custom_tool_call_output", "call_id": "a", "output": [
            {"type": "input_text", "text": "Script completed\nOutput:\n"},
            {"type": "input_text", "text": "{\"wall_time_seconds\":1,\"exit_code\":2,\"output\":\"boom\"}"}]}),
    );
    let steps = CodexAdapter::new()
        .parse(&FileCtx::default(), log.as_bytes())
        .tool_steps;
    assert!(
        steps
            .iter()
            .all(|s| s.outcome == StepOutcome::Unknown && s.ended_at.is_some()),
        "{:?}",
        story(&steps)
    );
}

/// Without a time, a call cannot be told apart from one made before recording began or before
/// its chat was deleted, so a log read again would bring it back as new.
#[test]
fn calls_without_a_time_are_not_recorded() {
    let blank = |log: &str| {
        log.replace("\"2026-12-22T09", "\"no-time-")
            .replace("\"2026-12-22 09", "\"no-time-")
    };
    let read = |mut adapter: Box<dyn SourceAdapter>, log: &str, path: &str| {
        let ctx = FileCtx {
            source_path: path.into(),
            ..FileCtx::default()
        };
        adapter.parse(&ctx, blank(log).as_bytes()).tool_steps
    };
    let claude = read(Box::new(ClaudeAdapter::new()), &fixture(CLAUDE), "s.jsonl");
    let codex = read(Box::new(CodexAdapter::new()), &fixture(CODEX), CODEX_PATH);
    let agy = read(Box::new(AntigravityAdapter::new()), &fixture(AGY), AGY_PATH);
    assert_eq!((claude.len(), codex.len(), agy.len()), (0, 0, 0));
}

/// A command may print JSON of its own; what Codex says about the command comes before it.
#[test]
fn printed_json_does_not_override_the_exit_code() {
    let line = |payload: serde_json::Value| {
        serde_json::json!({"timestamp":"2026-12-22T09:00:00Z","type":"response_item","payload":payload})
            .to_string()
    };
    let log = [
        line(serde_json::json!({"type":"function_call","name":"exec_command","call_id":"c","arguments":"{\"cmd\":\"./check\"}"})),
        line(serde_json::json!({"type":"function_call_output","call_id":"c","output":"Process exited with code 1\nOutput:\n{\"exit_code\":0,\"output\":\"Process exited with code 0\"}"})),
    ]
    .join("\n");
    let ctx = FileCtx {
        source_path: CODEX_PATH.into(),
        ..FileCtx::default()
    };
    let steps = CodexAdapter::new().parse(&ctx, log.as_bytes()).tool_steps;
    assert_eq!(
        (steps[0].exit_code, steps[0].outcome),
        (Some(1), StepOutcome::Failed)
    );
}

//! Repeatable handoff quality evals (roadmap F3, ADR 0055).
//!
//! Each synthetic case under `fixtures/evals/handoff/` is a short conversation plus what a
//! handoff must keep. The runner builds the same context the daemon delivers to a new agent
//! (`continuation_prompt` over the newest events, after the same read-time cleaning) and the
//! zero-token packet summary, then scores both with `noyce_core::handoff_eval`. Fixtures are
//! synthetic: no real user data.

use crate::api::{AppState, validate_auth};
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use chrono::{DateTime, TimeZone as _, Utc};
use noyce_core::handoff_eval::{
    Comparison, EvalCaseResult, EvalReport, HandoffExpectation, build_report, compare, describe,
    score_handoff,
};
use noyce_core::ledger::{
    BriefOptions, BriefProfile, BriefTarget, LedgerInput, MAX_COMMAND, MAX_ERROR_LINE, StepClass,
    StepOutcome, TestOutcome, TodoItem, TodoStatus, ToolStep, WorkspaceState, bounded_redacted,
    build_view, render_brief,
};
use noyce_core::{ChatEvent, ChatRole, TrustLevel, handoff_summary};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use thiserror::Error;

/// History cap in `continuation_prompt` (32000) plus room for its framing and JSON escaping.
const DEFAULT_BUDGET_CHARS: usize = 34_000;
/// Upper bound on events one case may expand to, so a bad fixture cannot exhaust memory.
const MAX_EVENTS_PER_CASE: usize = 2_000;

const EMBEDDED: [&str; 10] = [
    include_str!("../../../fixtures/evals/handoff/dark-mode-css.json"),
    include_str!("../../../fixtures/evals/handoff/antigravity-to-claude.json"),
    include_str!("../../../fixtures/evals/handoff/login-redirect.json"),
    include_str!("../../../fixtures/evals/handoff/long-session.json"),
    include_str!("../../../fixtures/evals/handoff/mid-chat-decision.json"),
    include_str!("../../../fixtures/evals/handoff/orm-migration.json"),
    include_str!("../../../fixtures/evals/handoff/pricing-table.json"),
    include_str!("../../../fixtures/evals/handoff/secret-in-prompt.json"),
    include_str!("../../../fixtures/evals/handoff/small-budget.json"),
    include_str!("../../../fixtures/evals/handoff/tool-heavy.json"),
];

/// Cases for what only the ledger brief can know: tool results, requests, topics.
const EMBEDDED_BRIEF: [&str; 11] = [
    include_str!("../../../fixtures/evals/handoff/v2/deferred-ask-buried.json"),
    include_str!("../../../fixtures/evals/handoff/v2/failed-attempts.json"),
    include_str!("../../../fixtures/evals/handoff/v2/goal-field.json"),
    include_str!("../../../fixtures/evals/handoff/v2/secret-in-command.json"),
    include_str!("../../../fixtures/evals/handoff/v2/six-topics-return.json"),
    include_str!("../../../fixtures/evals/handoff/v2/subagent-edits.json"),
    include_str!("../../../fixtures/evals/handoff/v2/superseded-decision.json"),
    include_str!("../../../fixtures/evals/handoff/v2/task-list.json"),
    include_str!("../../../fixtures/evals/handoff/v2/tests-fixed-then-broken.json"),
    include_str!("../../../fixtures/evals/handoff/v2/three-topics.json"),
    include_str!("../../../fixtures/evals/handoff/v2/withdrawn-ask.json"),
];

/// Failure while loading or storing eval data.
#[derive(Debug, Error)]
pub enum EvalError {
    /// A fixture file is not valid.
    #[error("invalid eval fixture {name}: {reason}")]
    Fixture {
        /// File or case name.
        name: String,
        /// What is wrong.
        reason: String,
    },
    /// Reading or writing failed.
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    /// Storing the report failed.
    #[error("could not store report: {0}")]
    Store(#[from] noyce_platform::Error),
}

#[derive(Debug, Deserialize)]
struct FixtureEvent {
    role: String,
    #[serde(default)]
    content: String,
    #[serde(default)]
    tool_name: Option<String>,
    #[serde(default)]
    status: Option<String>,
    /// Emits this event several times, to model a long conversation compactly.
    #[serde(default)]
    repeat: Option<u32>,
    /// What a tool line stands for, as the chat ledger records it.
    #[serde(default)]
    step: Option<FixtureStep>,
}

/// A recorded tool call in short form.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct FixtureStep {
    class: String,
    paths: Vec<String>,
    command: Option<String>,
    /// The line that says why it failed.
    error: Option<String>,
    /// Test runner, for a test run.
    runner: Option<String>,
    passed: Option<u32>,
    failing: Vec<String>,
    /// Text and state of each task.
    todos: Vec<(String, String)>,
    /// Made by a subagent of the chat.
    subagent: bool,
}

#[derive(Debug, Deserialize)]
struct FixtureCase {
    id: String,
    title: String,
    source_agent: String,
    target_agent: String,
    repo_name: String,
    #[serde(default)]
    budget_chars: Option<usize>,
    #[serde(default)]
    touched_files: Vec<String>,
    events: Vec<FixtureEvent>,
    /// What the person typed into the switch dialog.
    #[serde(default)]
    goal: Option<String>,
    expect: HandoffExpectation,
}

fn parse_case(name: &str, text: &str) -> Result<FixtureCase, EvalError> {
    serde_json::from_str(text).map_err(|error| EvalError::Fixture {
        name: name.to_owned(),
        reason: error.to_string(),
    })
}

fn chat_events(case: &FixtureCase) -> Result<Vec<ChatEvent>, EvalError> {
    let bad = |reason: String| EvalError::Fixture {
        name: case.id.clone(),
        reason,
    };
    let session_id = format!("{}:eval-{}", case.source_agent, case.id);
    let mut events = Vec::new();
    for item in &case.events {
        let role = ChatRole::parse_role(&item.role)
            .ok_or_else(|| bad(format!("unknown role {}", item.role)))?;
        for _ in 0..item.repeat.unwrap_or(1).max(1) {
            if events.len() >= MAX_EVENTS_PER_CASE {
                return Err(bad("too many events".into()));
            }
            let index = events.len();
            let created_at: DateTime<Utc> = Utc
                .timestamp_opt(1_700_000_000 + i64::try_from(index).unwrap_or(0), 0)
                .single()
                .unwrap_or_default();
            events.push(ChatEvent {
                event_id: format!("{}-{index}", case.id),
                session_id: session_id.clone(),
                turn_index: i64::try_from(index).unwrap_or(0),
                role,
                // Match local storage; the handoff builder redacts on egress.
                content: if role == ChatRole::Tool {
                    String::new()
                } else {
                    item.content.clone()
                },
                tool_name: item.tool_name.clone(),
                status: item.status.clone(),
                created_at,
            });
        }
    }
    Ok(events)
}

fn run_case(case: &FixtureCase) -> Result<EvalCaseResult, EvalError> {
    let started = std::time::Instant::now();
    let mut events = chat_events(case)?;
    // Production fetches up to 1000 recent events plus the first retained request.
    const HANDOFF_FETCH_CAP: usize = 1_000;
    let original = events
        .iter()
        .find(|event| event.role == ChatRole::User)
        .cloned();
    if events.len() > HANDOFF_FETCH_CAP {
        events.drain(..events.len() - HANDOFF_FETCH_CAP);
    }
    if let Some(first) = original
        && !events.iter().any(|event| event.event_id == first.event_id)
    {
        events.insert(0, first);
    }
    let events = noyce_adapters::codex::clean_stored_conversation(
        noyce_adapters::antigravity::clean_stored_conversation(events),
    );
    let budget = case.budget_chars.unwrap_or(DEFAULT_BUDGET_CHARS);
    let delivered = crate::continuation_prompt(&events, "Continue the task.");
    let score = score_handoff(&delivered, &case.expect, budget);
    let packet = format!(
        "{}\nFiles: {}",
        handoff_summary(&events),
        case.touched_files.join(", ")
    );
    let packet_score = score_handoff(&packet, &case.expect, budget);
    Ok(EvalCaseResult {
        id: case.id.clone(),
        title: case.title.clone(),
        source_agent: case.source_agent.clone(),
        target_agent: case.target_agent.clone(),
        repo_name: case.repo_name.clone(),
        outcome: if score.passed { "passed" } else { "failed" }.to_owned(),
        score_pct: score.score_pct,
        trust_level: TrustLevel::Estimated,
        duration_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        summary: describe(&score),
        details: score,
        packet_score_pct: packet_score.score_pct,
    })
}

/// The tool calls of a case, at the times [`chat_events`] gives their lines.
fn recorded_steps(case: &FixtureCase) -> Result<Vec<ToolStep>, EvalError> {
    let session = format!("{}:eval-{}", case.source_agent, case.id);
    let mut out = Vec::new();
    let mut second = 1_700_000_000_i64;
    for item in &case.events {
        if let Some(step) = &item.step {
            let at = Utc.timestamp_opt(second, 0).single().unwrap_or_default();
            let status = |raw: &str| TodoStatus::parse(raw).unwrap_or(TodoStatus::Open);
            let failed = step.error.is_some() || !step.failing.is_empty();
            // What an adapter would keep of it: redacted and bounded.
            out.push(ToolStep {
                session_id: if step.subagent {
                    format!("{session}-helper")
                } else {
                    session.clone()
                },
                call_id: format!("{second}"),
                turn_index: second,
                started_at: at,
                ended_at: Some(at),
                class: StepClass::parse(&step.class).ok_or_else(|| EvalError::Fixture {
                    name: case.id.clone(),
                    reason: format!("unknown class {}", step.class),
                })?,
                tool_name: step.class.clone(),
                paths: step.paths.clone(),
                command: step
                    .command
                    .as_deref()
                    .map(|c| bounded_redacted(c, MAX_COMMAND)),
                query: None,
                outcome: if failed {
                    StepOutcome::Failed
                } else {
                    StepOutcome::Ok
                },
                exit_code: None,
                test: step.runner.clone().map(|runner| TestOutcome {
                    runner,
                    passed: step.passed,
                    failed: u32::try_from(step.failing.len()).ok(),
                    failing: step.failing.clone(),
                    trust: TrustLevel::Estimated,
                }),
                error_line: step
                    .error
                    .as_deref()
                    .map(|line| bounded_redacted(line, MAX_ERROR_LINE)),
                todos: (!step.todos.is_empty()).then(|| {
                    step.todos
                        .iter()
                        .map(|(text, state)| TodoItem {
                            text: text.clone(),
                            status: status(state),
                        })
                        .collect()
                }),
                handle: None,
            });
        }
        second += i64::from(item.repeat.unwrap_or(1).max(1));
    }
    Ok(out)
}

fn compare_case(case: &FixtureCase, for_brief: bool) -> Result<Comparison, EvalError> {
    let events = chat_events(case)?;
    let steps = recorded_steps(case)?;
    let view = build_view(&LedgerInput {
        messages: &events,
        steps: &steps,
        marks: &[],
        subagents: &std::collections::HashSet::from([format!(
            "{}:eval-{}-helper",
            case.source_agent, case.id
        )]),
        recorded_since: None,
    });
    let brief = render_brief(
        &view,
        &WorkspaceState {
            repo: case.repo_name.clone(),
            ..WorkspaceState::default()
        },
        &BriefOptions {
            target: BriefTarget::Switch,
            profile: BriefProfile::Lean,
            budget_tokens: None,
            goal: case.goal.as_deref(),
            note: None,
        },
    );
    // What the brief itself lists as open, not what its conversation happens to quote.
    let open: String = brief
        .text
        .split("\n\n## ")
        .filter(|part| part.starts_with("Asked for and not") || part.starts_with("Rules the"))
        .collect();
    // The same pre-cleaning a switch does before it builds the transcript.
    let events = noyce_adapters::codex::clean_stored_conversation(
        noyce_adapters::antigravity::clean_stored_conversation(events),
    );
    let transcript = crate::continuation_prompt(&events, case.goal.as_deref().unwrap_or(""));
    Ok(compare(
        &case.id,
        for_brief,
        &transcript,
        &brief.text,
        &open,
        &case.expect,
    ))
}

/// Compares the trimmed transcript with the ledger brief on every built-in case.
///
/// # Errors
/// Returns an error when a built-in fixture is invalid (a build defect, covered by tests).
pub fn compare_embedded() -> Result<Vec<Comparison>, EvalError> {
    let sets = [(&EMBEDDED[..], false), (&EMBEDDED_BRIEF[..], true)];
    let mut out = Vec::new();
    for (texts, for_brief) in sets {
        for text in texts {
            out.push(compare_case(&parse_case("embedded", text)?, for_brief)?);
        }
    }
    Ok(out)
}

fn run_cases(cases: &[FixtureCase]) -> Result<EvalReport, EvalError> {
    let results = cases.iter().map(run_case).collect::<Result<Vec<_>, _>>()?;
    Ok(build_report(Utc::now(), results))
}

/// Runs the eval set built into this binary.
///
/// # Errors
/// Returns an error when a built-in fixture is invalid (a build defect, covered by tests).
pub fn run_embedded() -> Result<EvalReport, EvalError> {
    let cases = EMBEDDED
        .iter()
        .enumerate()
        .map(|(index, text)| parse_case(&format!("embedded-{index}"), text))
        .collect::<Result<Vec<_>, _>>()?;
    run_cases(&cases)
}

/// Runs every `*.json` case in `dir`, sorted by file name.
///
/// # Errors
/// Returns an error when the directory cannot be read or a fixture is invalid.
pub fn run_dir(dir: &Path) -> Result<EvalReport, EvalError> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect();
    paths.sort();
    let cases = paths
        .iter()
        .map(|path| parse_case(&path.display().to_string(), &std::fs::read_to_string(path)?))
        .collect::<Result<Vec<_>, _>>()?;
    run_cases(&cases)
}

/// Where the latest report is stored.
#[must_use]
pub fn report_path() -> PathBuf {
    noyce_platform::noyce_home()
        .join("evals")
        .join("handoff-latest.json")
}

/// Stores a report atomically with owner-only access.
///
/// # Errors
/// Returns an error when the report cannot be written.
pub fn save_report(path: &Path, report: &EvalReport) -> Result<(), EvalError> {
    let bytes = serde_json::to_vec_pretty(report).map_err(|error| EvalError::Fixture {
        name: "report".into(),
        reason: error.to_string(),
    })?;
    noyce_platform::write_private_file(path, &bytes)?;
    Ok(())
}

/// Reads the stored report, or `None` when it is absent or unreadable.
#[must_use]
pub fn load_report(path: &Path) -> Option<EvalReport> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// The stored report, or a freshly run built-in report that is stored for next time.
///
/// # Errors
/// Returns an error only when a fresh run is needed and fails.
pub fn latest_at(path: &Path) -> Result<EvalReport, EvalError> {
    if let Some(report) = load_report(path) {
        return Ok(report);
    }
    let report = run_embedded()?;
    // A report that cannot be stored is still returned: serving it must not depend on disk.
    let _ = save_report(path, &report);
    Ok(report)
}

/// `GET /api/v1/evals/handoff`: the latest report (ADR 0038, 0055).
pub(crate) async fn get_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<Json<EvalReport>, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let report = tokio::task::spawn_blocking(|| latest_at(&report_path()))
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(report))
}

/// `POST /api/v1/evals/handoff`: runs the built-in cases now, stores the report and returns it.
/// The cases are synthetic and scored locally: no agent is started and no quota is used.
pub(crate) async fn run_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<Json<EvalReport>, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let report = tokio::task::spawn_blocking(|| {
        let report = run_embedded()?;
        // A report that cannot be stored is still returned, the same as the GET.
        let _ = save_report(&report_path(), &report);
        Ok::<_, EvalError>(report)
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(report))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_set_matches_the_fixture_directory() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/evals/handoff");
        let on_disk = std::fs::read_dir(&dir)
            .expect("fixtures")
            .filter_map(Result::ok)
            .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "json"))
            .count();
        assert_eq!(on_disk, EMBEDDED.len(), "add new fixtures to EMBEDDED");
    }

    #[test]
    fn the_brief_carries_no_less_than_the_transcript_on_any_case() {
        let all = compare_embedded().expect("compare");
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/evals/handoff/v2");
        let on_disk = std::fs::read_dir(&dir).expect("fixtures").count();
        assert_eq!(
            on_disk,
            EMBEDDED_BRIEF.len(),
            "add new fixtures to EMBEDDED_BRIEF"
        );
        assert_eq!(all.len(), EMBEDDED.len() + EMBEDDED_BRIEF.len());
        let failed: Vec<_> = all.iter().filter(|case| !case.passes()).collect();
        assert!(failed.is_empty(), "{failed:#?}");
    }

    #[test]
    fn embedded_run_is_repeatable_and_covers_every_provider() {
        let first = run_embedded().expect("run");
        let second = run_embedded().expect("run");
        let scores = |r: &EvalReport| -> Vec<(String, f64, f64)> {
            r.cases
                .iter()
                .map(|c| (c.id.clone(), c.score_pct, c.packet_score_pct))
                .collect()
        };
        assert_eq!(scores(&first), scores(&second));
        assert_eq!(first.summary.total_cases, 10);
        assert!(
            first
                .cases
                .iter()
                .find(|c| c.id == "mid-chat-decision")
                .is_some_and(|c| c.outcome == "passed"),
            "mid-chat-decision should pass"
        );
        let providers: Vec<&str> = first
            .by_provider
            .iter()
            .map(|p| p.target_agent.as_str())
            .collect();
        assert_eq!(providers, ["antigravity", "claude-code", "codex"]);
        assert!(
            first
                .cases
                .iter()
                .all(|c| c.trust_level == TrustLevel::Estimated)
        );
    }

    #[test]
    fn a_normal_handoff_keeps_goals_files_and_open_tasks() {
        let report = run_embedded().expect("run");
        let case = report
            .cases
            .iter()
            .find(|c| c.id == "login-redirect")
            .expect("case");
        assert_eq!(case.outcome, "passed", "{}", case.summary);
        assert_eq!(case.details.goals.hit, case.details.goals.total);
    }

    #[test]
    fn redaction_keeps_pasted_secrets_out_of_the_handoff() {
        let report = run_embedded().expect("run");
        let case = report
            .cases
            .iter()
            .find(|c| c.id == "secret-in-prompt")
            .expect("case");
        assert!(case.details.leaked.is_empty(), "{:?}", case.details.leaked);
    }

    #[test]
    fn a_goal_buried_under_a_long_session_is_preserved() {
        let report = run_embedded().expect("run");
        let case = report
            .cases
            .iter()
            .find(|c| c.id == "long-session")
            .expect("case");
        assert_eq!(case.outcome, "passed", "{}", case.summary);
        assert!(case.details.goals.missing.is_empty());
        assert_eq!(report.summary.passed_cases, 10);
    }

    #[test]
    fn run_dir_reads_custom_cases_and_rejects_bad_ones() {
        let dir = tempfile::tempdir().expect("dir");
        std::fs::write(dir.path().join("a.json"), EMBEDDED[0]).expect("write");
        assert_eq!(run_dir(dir.path()).expect("run").summary.total_cases, 1);
        std::fs::write(dir.path().join("b.json"), "{ not json").expect("write");
        assert!(matches!(
            run_dir(dir.path()),
            Err(EvalError::Fixture { .. })
        ));
        let unknown_role = EMBEDDED[0].replace("\"role\": \"user\"", "\"role\": \"robot\"");
        std::fs::write(dir.path().join("b.json"), unknown_role).expect("write");
        assert!(matches!(
            run_dir(dir.path()),
            Err(EvalError::Fixture { .. })
        ));
    }

    #[test]
    fn latest_runs_once_then_serves_the_stored_report() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("evals").join("handoff-latest.json");
        assert!(load_report(&path).is_none());
        let first = latest_at(&path).expect("first");
        assert!(path.is_file(), "report must be stored");
        let second = latest_at(&path).expect("second");
        assert_eq!(first.updated_at, second.updated_at);
        std::fs::write(&path, "corrupt").expect("corrupt");
        assert!(latest_at(&path).is_ok(), "a corrupt report is re-run");
    }

    #[tokio::test]
    async fn endpoint_requires_auth() {
        use axum::body::Body;
        use axum::http::Request;
        use tower::ServiceExt as _;
        let app = crate::api::build_router(AppState {
            db: std::sync::Arc::new(tokio::sync::Mutex::new(
                noyce_store::Database::open_in_memory().expect("database"),
            )),
            bearer_token: "eval-token".into(),
            orchestrator: None,
            remote: std::sync::Arc::new(crate::remote::RemoteManager::new()),
        });
        let request = Request::builder()
            .uri("/api/v1/evals/handoff")
            .header("Host", "127.0.0.1")
            .body(Body::empty())
            .expect("request");
        let response = app.oneshot(request).await.expect("response");
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }
}

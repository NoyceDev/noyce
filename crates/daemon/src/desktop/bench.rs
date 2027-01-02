//! What the desktop benchmark (`noyce evals desktop`) needs inside the tool: the limits of the arm
//! its daemon runs in, and a count of what was done.

use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use noyce_core::desktop::{Op, Step, Target};
use noyce_core::desktop_eval::Arm;
use serde_json::{Value, json};

/// The arm this daemon is limited to, from `NOYCE_DESKTOP_BENCH_ARM`. Only the benchmark sets it,
/// on a daemon of its own.
pub(super) fn arm() -> Result<Option<Arm>, String> {
    match noyce_core::env::var("DESKTOP_BENCH_ARM") {
        Err(_) => Ok(None),
        // A mistyped arm must not run without limits and be measured as that arm.
        Ok(word) => word.parse().map(Some),
    }
}

/// Whether a step stays within what a picture shows: a key, typing where the keyboard is, or a
/// point.
fn by_picture(step: &Step) -> bool {
    match &step.target {
        Some(Target::Point { .. }) => true,
        None => matches!(step.op, Op::Key | Op::Type),
        Some(_) => step.op == Op::Key,
    }
}

/// Refuses what the arm leaves out, and says what it allows so that the agent adapts.
pub(super) fn allows(arm: Arm, action: &str, steps: &Value) -> Result<(), String> {
    // Steps that cannot be read are refused, in better words, when they are run.
    // Counted as they were sent: steps that cannot be read are still steps.
    let count = if action == "act" {
        steps.as_array().map_or(0, Vec::len)
    } else {
        0
    };
    let steps: Vec<Step> = if action == "act" {
        serde_json::from_value(steps.clone()).unwrap_or_default()
    } else {
        Vec::new()
    };
    let fits = match arm {
        Arm::TreeBatch => true,
        Arm::TreeSingle => count <= 1,
        Arm::ScreenshotOnly => {
            action != "snapshot" && count <= 1 && steps.iter().all(by_picture)
        }
        Arm::Replay => matches!(
            action,
            "routine_run" | "routines" | "windows" | "snapshot" | "stop"
        ),
    };
    if fits {
        return Ok(());
    }
    Err(match arm {
        Arm::ScreenshotOnly if count > 1 => "act takes one step per call here. Send the first step alone, take a screenshot to see the window, then send the next: a key step, a type step without a target, or a step whose target is a point {x, y}.",
        Arm::ScreenshotOnly => "Only screenshots are available here, not snapshot. Use screenshot to see the window, and act with one step per call: a key step, a type step without a target, or any step whose target is a point {x, y}.",
        Arm::TreeSingle => "act takes one step per call here. Send the first step alone, then the next.",
        Arm::Replay => "Only saved routines are available here: use routines to list them and routine_run to replay one. windows, snapshot and stop work too.",
        Arm::TreeBatch => "This is not available here.",
    }
    .to_owned())
}

/// Whether a call may have the window's picture with its result: only in an arm that lets the
/// agent take a screenshot, so that `picture` is no way around an arm without pictures.
pub(super) fn allows_picture(arm: Arm) -> Result<(), String> {
    allows(arm, "screenshot", &Value::Null)
        .map_err(|_| "Pictures are not available here: leave picture out.".to_owned())
}

/// An answer without the controls that changed: in the screenshot arm the agent sees pictures only.
pub(super) fn without_tree(mut reply: Value) -> Value {
    if let Some(changes) = reply.pointer_mut("/desktop_content/changes") {
        *changes = json!("Take a screenshot to see what changed.");
    }
    reply
}

#[derive(Default)]
struct Count {
    steps: u64,
    stops: u64,
    gap_ms: u64,
    last_end: Option<Instant>,
}

static COUNT: Mutex<Count> = Mutex::new(Count {
    steps: 0,
    stops: 0,
    gap_ms: 0,
    last_end: None,
});

fn count() -> std::sync::MutexGuard<'static, Count> {
    COUNT.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A batch that began at `began` ended now, after trying `steps` steps.
pub(super) fn batch(began: Instant, steps: usize, stopped: bool) {
    let mut count = count();
    if let Some(end) = count.last_end {
        let gap = began.saturating_duration_since(end).as_millis();
        count.gap_ms += u64::try_from(gap).unwrap_or(0);
    }
    count.last_end = Some(Instant::now());
    count.steps += steps as u64;
    count.stops += u64::from(stopped);
}

/// The person stopped computer use between two batches, and the agent was told now.
pub(super) fn stopped() {
    count().stops += 1;
}

/// The count since this daemon started.
pub(super) fn stats() -> Value {
    let count = count();
    json!({
        "type": "desktop_bench_stats",
        "steps": count.steps,
        "stops": count.stops,
        "idle_gap_ms": count.gap_ms,
    })
}

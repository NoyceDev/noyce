//! The steps of a task, and when one has to stop.

use super::{AlertScope, JakeSettings, StepKind, Template, UsageAlert};
use crate::ledger::{StepClass, StepOutcome, ToolStep};
use chrono::{DateTime, Utc};
use std::collections::HashMap;

/// The steps of a template, in order.
#[must_use]
pub const fn steps_for(template: Template) -> &'static [StepKind] {
    match template {
        Template::Fix => &[StepKind::Implement, StepKind::Verify, StepKind::Draft],
        Template::ImplementOnly => &[StepKind::Implement, StepKind::Draft],
        Template::InvestigateOnly => &[StepKind::Investigate],
        Template::Review => &[StepKind::Review],
    }
}

/// The step after the ones that are done.
#[must_use]
pub fn next_step(template: Template, done: &[StepKind]) -> Option<StepKind> {
    steps_for(template)
        .iter()
        .copied()
        .find(|step| !done.contains(step))
}

/// Whether a token cap the person set is reached. Without a cap it never is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BudgetVerdict {
    /// Go on.
    Ok,
    /// The task's cap.
    TaskExceeded,
    /// The day's cap.
    DayExceeded,
}

/// Compares input tokens, cached reads included, with the person's caps.
#[must_use]
pub fn budget_verdict(task: u64, day: u64, settings: &JakeSettings) -> BudgetVerdict {
    let reached = |used, cap: Option<u64>| cap.is_some_and(|cap| used >= cap);
    if reached(task, settings.task_cap_input_tokens) {
        BudgetVerdict::TaskExceeded
    } else if reached(day, settings.day_cap_input_tokens) {
        BudgetVerdict::DayExceeded
    } else {
        BudgetVerdict::Ok
    }
}

/// The alerts of `scope` that usage passed on its way from `before` to `after`, each once. Usage
/// is input tokens and estimated cost; an unknown cost passes nothing.
#[must_use]
pub fn alerts_crossed(
    before: (u64, Option<f64>),
    after: (u64, Option<f64>),
    scope: AlertScope,
    settings: &JakeSettings,
) -> Vec<&UsageAlert> {
    settings
        .alerts
        .iter()
        .filter(|alert| {
            let tokens = alert
                .input_tokens
                .is_some_and(|at| before.0 < at && after.0 >= at);
            let cost = alert.cost_usd.is_some_and(|at| {
                before.1.unwrap_or(0.0) < at && after.1.is_some_and(|now| now >= at)
            });
            alert.scope == scope && (tokens || cost)
        })
        .collect()
}

/// How a step stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepVerdict {
    /// Go on.
    Running,
    /// The agent reported.
    Done,
    /// It took too long.
    TimedOut,
    /// One command keeps failing.
    RepeatedFailure {
        /// The redacted command.
        command: String,
    },
    /// A token cap is reached.
    OverBudget,
}

/// The command that failed `limit` times and has not passed since. Other commands and edits in
/// between do not make it a new problem.
#[must_use]
pub fn repeated_failure(steps: &[ToolStep], limit: u32) -> Option<String> {
    let mut failures: HashMap<&str, u32> = HashMap::new();
    for step in steps.iter().filter(|step| step.class == StepClass::Shell) {
        let Some(command) = step.command.as_deref() else {
            continue;
        };
        match step.outcome {
            StepOutcome::Ok => {
                failures.remove(command);
            }
            StepOutcome::Failed => *failures.entry(command).or_default() += 1,
            StepOutcome::Unknown => {}
        }
    }
    let most = failures
        .into_iter()
        .max_by_key(|(command, times)| (*times, *command))?;
    (most.1 >= limit).then(|| most.0.to_owned())
}

/// Whether a step that started at `started_at` goes on. A report counts even when it came late.
#[must_use]
pub fn step_verdict(
    started_at: DateTime<Utc>,
    now: DateTime<Utc>,
    reported: bool,
    steps: &[ToolStep],
    budget: BudgetVerdict,
    settings: &JakeSettings,
) -> StepVerdict {
    if reported {
        return StepVerdict::Done;
    }
    if let Some(command) = repeated_failure(steps, settings.repeat_failure_limit) {
        return StepVerdict::RepeatedFailure { command };
    }
    if budget != BudgetVerdict::Ok {
        return StepVerdict::OverBudget;
    }
    if now - started_at >= chrono::Duration::minutes(settings.step_timeout_minutes.into()) {
        return StepVerdict::TimedOut;
    }
    StepVerdict::Running
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, TimeZone};

    fn at(minute: i64) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 22, 3, 0, 0).unwrap() + Duration::minutes(minute)
    }

    fn ran(command: &str, outcome: StepOutcome) -> ToolStep {
        ToolStep {
            session_id: "s".into(),
            call_id: "c".into(),
            turn_index: 0,
            started_at: at(0),
            ended_at: Some(at(0)),
            class: StepClass::Shell,
            tool_name: "Bash".into(),
            paths: vec![],
            command: Some(command.into()),
            query: None,
            outcome,
            exit_code: None,
            test: None,
            error_line: None,
            todos: None,
            handle: None,
        }
    }

    fn failed(command: &str) -> ToolStep {
        ran(command, StepOutcome::Failed)
    }

    #[test]
    fn steps_follow_the_template() {
        use StepKind::{Draft, Implement, Investigate, Verify};
        assert_eq!(next_step(Template::Fix, &[]), Some(Implement));
        assert_eq!(next_step(Template::Fix, &[Implement]), Some(Verify));
        assert_eq!(next_step(Template::Fix, &[Implement, Verify]), Some(Draft));
        assert_eq!(next_step(Template::Fix, &[Implement, Verify, Draft]), None);
        assert_eq!(steps_for(Template::ImplementOnly), [Implement, Draft]);
        assert_eq!(steps_for(Template::InvestigateOnly), [Investigate]);
        assert_eq!(steps_for(Template::Review), [StepKind::Review]);
    }

    #[test]
    fn a_command_that_keeps_failing_stops_the_step() {
        let edit = ToolStep {
            class: StepClass::Edit,
            command: None,
            ..ran("", StepOutcome::Ok)
        };
        let build = ran("cargo build", StepOutcome::Ok);
        let steps = [
            failed("cargo test"),
            edit,
            build,
            failed("cargo test"),
            ran("cargo test", StepOutcome::Unknown),
            failed("cargo test"),
        ];
        assert_eq!(repeated_failure(&steps, 3).as_deref(), Some("cargo test"));
        assert_eq!(repeated_failure(&steps[..5], 3), None);
    }

    #[test]
    fn different_failures_or_a_pass_in_between_do_not_stop_it() {
        assert_eq!(
            repeated_failure(&[failed("a"), failed("b"), failed("c")], 3),
            None
        );
        let passed = ran("a", StepOutcome::Ok);
        assert_eq!(
            repeated_failure(&[failed("a"), failed("a"), passed.clone(), failed("a")], 3),
            None
        );
        assert_eq!(
            repeated_failure(&[failed("a"), failed("a"), failed("a"), passed], 3),
            None,
            "it was fixed"
        );
        let edit = ToolStep {
            class: StepClass::Edit,
            ..failed("a")
        };
        assert_eq!(
            repeated_failure(&[edit.clone(), edit.clone(), edit], 3),
            None
        );
    }

    #[test]
    fn a_step_ends_when_it_reports_repeats_overspends_or_takes_too_long() {
        let settings = JakeSettings::default();
        let verdict = |minute, reported, steps: &[ToolStep], budget| {
            step_verdict(at(0), at(minute), reported, steps, budget, &settings)
        };
        let ok = BudgetVerdict::Ok;
        assert_eq!(verdict(44, false, &[], ok), StepVerdict::Running);
        assert_eq!(verdict(45, false, &[], ok), StepVerdict::TimedOut);
        assert_eq!(verdict(50, true, &[], ok), StepVerdict::Done);
        assert_eq!(
            verdict(1, false, &[], BudgetVerdict::TaskExceeded),
            StepVerdict::OverBudget
        );
        let loops = [failed("a"), failed("a"), failed("a")];
        assert_eq!(
            verdict(1, false, &loops, ok),
            StepVerdict::RepeatedFailure {
                command: "a".into()
            }
        );
        assert_eq!(
            verdict(1, true, &loops, BudgetVerdict::DayExceeded),
            StepVerdict::Done
        );
    }

    #[test]
    fn only_a_cap_the_person_set_stops_anything() {
        let none = JakeSettings::default();
        assert_eq!(budget_verdict(u64::MAX, u64::MAX, &none), BudgetVerdict::Ok);
        let capped = JakeSettings {
            task_cap_input_tokens: Some(100),
            day_cap_input_tokens: Some(300),
            ..none
        };
        assert_eq!(budget_verdict(99, 299, &capped), BudgetVerdict::Ok);
        assert_eq!(
            budget_verdict(100, 299, &capped),
            BudgetVerdict::TaskExceeded
        );
        assert_eq!(budget_verdict(99, 300, &capped), BudgetVerdict::DayExceeded);
    }

    #[test]
    fn an_alert_fires_once_when_its_figure_is_passed() {
        let tokens = UsageAlert {
            scope: AlertScope::Day,
            input_tokens: Some(100),
            cost_usd: None,
        };
        let cost = UsageAlert {
            scope: AlertScope::Day,
            input_tokens: None,
            cost_usd: Some(2.0),
        };
        let task = UsageAlert {
            scope: AlertScope::Task,
            ..tokens.clone()
        };
        let settings = JakeSettings {
            alerts: vec![tokens.clone(), cost.clone(), task],
            ..JakeSettings::default()
        };
        let day = |before, after| alerts_crossed(before, after, AlertScope::Day, &settings);
        assert_eq!(day((99, Some(0.5)), (100, Some(1.0))), [&tokens]);
        assert!(
            day((100, Some(1.0)), (500, Some(1.5))).is_empty(),
            "already told"
        );
        assert_eq!(day((500, Some(1.5)), (600, Some(2.5))), [&cost]);
        assert_eq!(
            day((500, None), (600, Some(2.5))),
            [&cost],
            "the first known cost counts"
        );
        assert!(
            day((500, Some(1.0)), (600, None)).is_empty(),
            "an unknown cost passes nothing"
        );
    }
}

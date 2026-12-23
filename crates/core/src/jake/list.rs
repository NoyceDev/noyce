//! A task the person described as a list of steps: whose turn it is, and what a check said.

use serde::{Deserialize, Serialize};

/// How often work is checked before the person is asked.
pub const ROUNDS: u32 = 2;
/// Most steps in one list.
pub const MOST_STEPS: usize = 12;

/// One step as the person asked for it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WantedStep {
    /// What is to be done, in words.
    pub what: String,
    /// Agent slug; any that may when absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// Its model; the agent's own when absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// How hard it thinks; the agent's own when absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// The computer it runs on; the one Jake is on when absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on: Option<String>,
    /// Whether it may edit. Otherwise it only reads.
    pub changes: bool,
    /// The step it checks, counted from one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checks: Option<u32>,
    /// A chat whose plan or answer it needs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from_chat: Option<String>,
    /// How often this check may run, once the person allowed more than [`ROUNDS`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rounds: Option<u32>,
    /// The person said to go on, whatever this check says.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub go_on: bool,
}

/// What a check said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// Nothing has to change.
    Ok,
    /// Its report has the points.
    Changes,
    /// It did not say.
    Unclear,
}

/// A step that is done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Did {
    /// Its place in the list, from one.
    pub place: u32,
    /// The first time is one; each time a check sent it back is one more.
    pub round: u32,
    /// What it said, when it is a check.
    pub answer: Option<Answer>,
}

/// What comes next in a list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Turn {
    /// This step.
    Run {
        /// Its place in the list.
        place: u32,
        /// Which time it is.
        round: u32,
    },
    /// The person says how to go on after this check.
    Ask {
        /// The check's place in the list.
        place: u32,
    },
    /// All is done.
    End,
}

fn at(list: &[WantedStep], place: u32) -> Option<&WantedStep> {
    list.get(usize::try_from(place).ok()?.checked_sub(1)?)
}

/// Whose turn it is after `done`, oldest first.
#[must_use]
pub fn turn(list: &[WantedStep], done: &[Did]) -> Turn {
    let from = |place| match at(list, place) {
        Some(_) => Turn::Run { place, round: 1 },
        None => Turn::End,
    };
    let Some(last) = done.last() else {
        return from(1);
    };
    let step = at(list, last.place);
    if step.is_some_and(|it| it.go_on) {
        return from(last.place + 1);
    }
    let rounds = step.and_then(|it| it.rounds).unwrap_or(ROUNDS);
    match (step.and_then(|it| it.checks), last.answer) {
        (None, _) if last.round > 1 => {
            // Sent back by a check, which now looks again.
            let check = done.iter().rfind(|it| it.answer == Some(Answer::Changes));
            check.map_or(Turn::End, |it| Turn::Run {
                place: it.place,
                round: last.round,
            })
        }
        (None, _) | (_, Some(Answer::Ok)) => from(last.place + 1),
        (Some(place), Some(Answer::Changes)) if last.round < rounds => Turn::Run {
            place,
            round: last.round + 1,
        },
        _ => Turn::Ask { place: last.place },
    }
}

/// How a check has to end its report.
pub(super) const SAY: &str = "End it with one line of its own: \"VERDICT: ok\" when nothing has to \
     change, or \"VERDICT: changes needed\" when something has to.";

/// What the report of a check says. Only the line it was asked for counts.
#[must_use]
pub fn answer_of(report: &str) -> Answer {
    let line = report.lines().rev().find_map(|line| {
        let line = line.replace(['*', '`', '_', '"', '#'], "").to_lowercase();
        let said = line.trim().strip_prefix("verdict:")?;
        Some(said.trim().trim_end_matches('.').to_owned())
    });
    match line.as_deref() {
        Some("ok") => Answer::Ok,
        Some("changes needed") => Answer::Changes,
        _ => Answer::Unclear,
    }
}

/// Why a list cannot be done as it is.
#[must_use]
pub fn list_trouble(list: &[WantedStep]) -> Option<String> {
    if list.len() > MOST_STEPS {
        return Some(format!("A task has at most {MOST_STEPS} steps."));
    }
    (1..).zip(list).find_map(|(place, step)| {
        if step.what.trim().is_empty() {
            return Some(format!("Pass what for step {place}: what is to be done."));
        }
        let checks = step.checks?;
        // A check of a check would send points to somebody who made nothing.
        let made = checks < place && at(list, checks).is_some_and(|it| it.checks.is_none());
        (!made).then(|| {
            format!("checks of step {place} has to be the number of an earlier step that is no check itself, not {checks}.")
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jake::Wanted;

    fn step(changes: bool, checks: Option<u32>) -> WantedStep {
        WantedStep {
            what: "do it".into(),
            agent: Some("codex".into()),
            changes,
            checks,
            ..WantedStep::default()
        }
    }

    fn did(place: u32, round: u32, answer: Option<Answer>) -> Did {
        Did {
            place,
            round,
            answer,
        }
    }

    const fn run(place: u32, round: u32) -> Turn {
        Turn::Run { place, round }
    }

    #[test]
    fn steps_run_in_the_order_they_were_said() {
        let list = [step(false, None), step(true, None)];
        assert_eq!(turn(&list, &[]), run(1, 1));
        assert_eq!(turn(&list, &[did(1, 1, None)]), run(2, 1));
        let all = [did(1, 1, None), did(2, 1, None)];
        assert_eq!(turn(&list, &all), Turn::End);
    }

    #[test]
    fn a_check_that_wants_changes_goes_back_and_then_checks_again() {
        // Something between the work and its check is not done twice.
        let list = [step(true, None), step(true, None), step(false, Some(1))];
        let mut done = vec![did(1, 1, None), did(2, 1, None)];
        done.push(did(3, 1, Some(Answer::Changes)));
        assert_eq!(turn(&list, &done), run(1, 2));
        done.push(did(1, 2, None));
        assert_eq!(turn(&list, &done), run(3, 2));
        done.push(did(3, 2, Some(Answer::Ok)));
        assert_eq!(turn(&list, &done), Turn::End);
    }

    #[test]
    fn after_two_rounds_he_asks_and_one_more_is_one_more() {
        let mut list = [step(true, None), step(false, Some(1)), step(true, None)];
        let mut done = vec![
            did(1, 1, None),
            did(2, 1, Some(Answer::Changes)),
            did(1, 2, None),
            did(2, 2, Some(Answer::Changes)),
        ];
        assert_eq!(turn(&list, &done), Turn::Ask { place: 2 });
        let mut anyway = list.clone();
        anyway[1].go_on = true;
        assert_eq!(turn(&anyway, &done), run(3, 1));
        list[1].rounds = Some(3);
        assert_eq!(turn(&list, &done), run(1, 3));
        done.extend([did(1, 3, None), did(2, 3, Some(Answer::Changes))]);
        assert_eq!(turn(&list, &done), Turn::Ask { place: 2 });
    }

    #[test]
    fn no_clear_answer_is_a_question_and_never_a_yes() {
        let list = [step(true, None), step(false, Some(1))];
        for answer in [None, Some(Answer::Unclear)] {
            let done = [did(1, 1, None), did(2, 1, answer)];
            assert_eq!(turn(&list, &done), Turn::Ask { place: 2 });
            let mut anyway = list.clone();
            anyway[1].go_on = true;
            assert_eq!(turn(&anyway, &done), Turn::End);
        }
    }

    #[test]
    fn a_check_says_ok_or_what_has_to_change() {
        for (report, answer) in [
            ("All tests pass.\n\nVERDICT: ok", Answer::Ok),
            ("Fine.\n**Verdict: OK.**\n", Answer::Ok),
            ("1. It crashes.\n\nVERDICT: changes needed", Answer::Changes),
            ("`VERDICT: changes needed`", Answer::Changes),
            ("It is ok, I think.", Answer::Unclear),
            ("VERDICT: ok, but the export crashes", Answer::Unclear),
            ("VERDICT: ok or changes needed", Answer::Unclear),
            // Quoted from the instructions; the last one counts.
            ("VERDICT: ok\nVERDICT: changes needed", Answer::Changes),
            ("", Answer::Unclear),
        ] {
            assert_eq!(answer_of(report), answer, "{report}");
        }
    }

    #[test]
    fn a_list_that_cannot_be_done_says_why() {
        let of = |steps: &[WantedStep]| list_trouble(steps);
        assert_eq!(of(&[step(false, None), step(true, Some(1))]), None);
        assert!(of(&[step(true, Some(1))]).unwrap().contains("step 1"));
        assert!(of(&[step(true, None), step(false, Some(3))]).is_some());
        assert!(of(&[step(true, None), step(false, Some(0))]).is_some());
        let silent = WantedStep {
            what: " ".into(),
            ..step(true, None)
        };
        assert!(of(&[silent]).unwrap().contains("what"));
        assert!(of(&vec![step(true, None); MOST_STEPS + 1]).is_some());
    }

    #[test]
    fn a_task_from_before_has_no_list_and_a_list_is_kept_as_said() {
        let old: Wanted = serde_json::from_str(r#"{"agent":"codex"}"#).unwrap();
        assert!(old.steps.is_empty());
        assert!(!serde_json::to_string(&old).unwrap().contains("steps"));
        let wanted = Wanted {
            steps: vec![step(true, None)],
            ..Wanted::default()
        };
        let text = serde_json::to_string(&wanted).unwrap();
        assert_eq!(serde_json::from_str::<Wanted>(&text).unwrap(), wanted);
    }
}

//! How Jake is, for his face, his clothes and the line under his name.

use super::types::{StepKind, TaskStatus};
use crate::ledger::word_enum;
use chrono::{DateTime, Duration, Utc};

word_enum! {
    /// What his face shows.
    Mood {
        /// Nothing is going on.
        Watching => "watching",
        /// An agent works on something.
        Working => "working",
        /// He needs the person.
        Waiting => "waiting",
        /// Something was just finished.
        Done => "done",
    }
}

word_enum! {
    /// What he wears, by what he does now. The first that fits, in this order.
    Outfit {
        /// Something waits for the person's yes.
        Bouncer => "bouncer",
        /// An agent of his changes code.
        Builder => "builder",
        /// An agent of his reads or checks somebody's work.
        Reviewer => "reviewer",
        /// An agent of his looks into something and changes nothing.
        Detective => "detective",
        /// Calendar, mail, reminders and lists.
        Secretary => "secretary",
        /// He just said good morning.
        Morning => "morning",
        /// Quiet hours, and what a rule started in them.
        Night => "night",
        /// Everything else, and whatever cannot be told apart.
        Plain => "plain",
    }
}

/// How long he is pleased.
const PLEASED: Duration = Duration::minutes(2);

/// A task as his mood sees it.
#[derive(Debug, Clone)]
pub struct Doing {
    /// What the person calls it.
    pub name: String,
    /// Where it stands.
    pub status: TaskStatus,
    /// The step an agent is on now.
    pub step: Option<StepKind>,
    /// Whether a rule of the person started it, not they themselves.
    pub by_rule: bool,
    /// Whether it waits for the person.
    pub needs_them: bool,
    /// When it last changed.
    pub at: DateTime<Utc>,
}

/// What goes on around his tasks.
#[derive(Debug, Clone, Copy, Default)]
pub struct Around {
    /// He keeps an eye on tickets.
    pub watches: bool,
    /// The person paused him.
    pub paused: bool,
    /// He sees to the calendar, mail, reminders or lists.
    pub desk: bool,
    /// He just said good morning.
    pub morning: bool,
    /// The person's quiet hours.
    pub quiet: bool,
}

/// What he wears.
#[must_use]
pub fn outfit(tasks: &[Doing], around: Around) -> Outfit {
    if tasks.iter().any(|it| it.needs_them) {
        return Outfit::Bouncer;
    }
    let runs = |it: &&Doing| it.status == TaskStatus::Running && it.step.is_some();
    let works: Vec<&Doing> = tasks.iter().filter(runs).collect();
    let on = |steps: &[StepKind]| {
        works
            .iter()
            .any(|it| it.step.is_some_and(|it| steps.contains(&it)))
    };
    // Before the kind of work: a rule only ever starts work of some kind, so below it this never shows.
    if around.quiet && !works.is_empty() && works.iter().all(|it| it.by_rule) {
        Outfit::Night
    } else if on(&[StepKind::Implement]) {
        Outfit::Builder
    } else if on(&[StepKind::Review, StepKind::Verify]) {
        Outfit::Reviewer
    } else if on(&[StepKind::Investigate]) {
        Outfit::Detective
    } else if around.desk {
        Outfit::Secretary
    } else if around.morning {
        Outfit::Morning
    } else if around.quiet {
        Outfit::Night
    } else {
        Outfit::Plain
    }
}

/// His mood, and what he says about it. What the person can unblock comes first.
#[must_use]
pub fn mood(tasks: &[Doing], around: Around, now: DateTime<Utc>) -> (Mood, String) {
    let needs: Vec<&Doing> = tasks.iter().filter(|it| it.needs_them).collect();
    let runs = |it: &&Doing| matches!(it.status, TaskStatus::Running | TaskStatus::Publishing);
    let works: Vec<&Doing> = tasks.iter().filter(runs).collect();
    let just = |it: &&Doing| it.status == TaskStatus::Published && now - it.at < PLEASED;
    match (&needs[..], &works[..], tasks.iter().find(just)) {
        ([one], ..) => (Mood::Waiting, format!("Needs you for {}", one.name)),
        ([_, ..], ..) => (
            Mood::Waiting,
            format!("Needs you for {} things", needs.len()),
        ),
        (_, [one], _) => {
            let does = match one.step {
                Some(StepKind::Review) => "Reviewing",
                Some(StepKind::Verify) => "Checking",
                Some(StepKind::Investigate) => "Looking into",
                _ => "Working on",
            };
            (Mood::Working, format!("{does} {}", one.name))
        }
        (_, [_, ..], _) => (Mood::Working, format!("Working on {} things", works.len())),
        (.., Some(done)) => (Mood::Done, format!("Finished {}", done.name)),
        _ if around.desk => (
            Mood::Watching,
            "Seeing to your calendar, mail and lists".to_owned(),
        ),
        _ if around.paused => (Mood::Watching, "Paused".to_owned()),
        _ if around.quiet => (Mood::Watching, "Quiet hours".to_owned()),
        _ if around.watches => (Mood::Watching, "Keeping an eye on your tickets".to_owned()),
        _ => (Mood::Watching, "Here when you need me".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(name: &str, status: TaskStatus, step: Option<StepKind>) -> Doing {
        Doing {
            name: name.into(),
            status,
            step,
            needs_them: status == TaskStatus::Drafted,
            by_rule: false,
            at: Utc::now(),
        }
    }

    #[test]
    fn what_the_person_can_unblock_comes_first() {
        let now = Utc::now();
        let runs = task("NOY-1", TaskStatus::Running, Some(StepKind::Implement));
        let waits = task("NOY-2", TaskStatus::Drafted, None);
        let sent = task("NOY-3", TaskStatus::Published, None);
        let mut old = sent.clone();
        old.at = now - Duration::minutes(60);
        let watches = Around {
            watches: true,
            ..Around::default()
        };
        let is = |tasks: &[Doing]| mood(tasks, watches, now);
        let all = [runs.clone(), waits.clone(), sent.clone()];
        assert_eq!(is(&all), (Mood::Waiting, "Needs you for NOY-2".into()));
        assert_eq!(is(&[runs, sent.clone()]).0, Mood::Working);
        assert_eq!(is(&[sent]).0, Mood::Done);
        assert_eq!(is(&[old]).0, Mood::Watching);
        assert_eq!(is(&[waits.clone(), waits]).1, "Needs you for 2 things");
        let paused = Around {
            paused: true,
            ..watches
        };
        assert_eq!(mood(&[], paused, now).1, "Paused");
    }

    #[test]
    fn each_kind_of_work_has_its_clothes_and_the_first_that_fits_wins() {
        let runs = |step| task("NOY-1", TaskStatus::Running, Some(step));
        let day = Around::default();
        let ladder = [
            (task("NOY-2", TaskStatus::Drafted, None), Outfit::Bouncer),
            (runs(StepKind::Implement), Outfit::Builder),
            (runs(StepKind::Review), Outfit::Reviewer),
            (runs(StepKind::Investigate), Outfit::Detective),
        ];
        for (at, (_, wears)) in ladder.iter().enumerate() {
            // Whatever else goes on below it, in any order.
            let mut tasks: Vec<Doing> = ladder[at..].iter().map(|it| it.0.clone()).collect();
            let busy = Around {
                desk: true,
                morning: true,
                quiet: true,
                ..day
            };
            assert_eq!(outfit(&tasks, busy), *wears);
            tasks.reverse();
            assert_eq!(outfit(&tasks, busy), *wears);
            assert_eq!(
                outfit(
                    &ladder[at..=at]
                        .iter()
                        .map(|it| it.0.clone())
                        .collect::<Vec<_>>(),
                    day
                ),
                *wears
            );
        }
        assert_eq!(outfit(&[runs(StepKind::Verify)], day), Outfit::Reviewer);
        let (desk, morning, quiet) = (
            Around { desk: true, ..day },
            Around {
                morning: true,
                ..day
            },
            Around { quiet: true, ..day },
        );
        assert_eq!(outfit(&[], desk), Outfit::Secretary);
        assert_eq!(outfit(&[], morning), Outfit::Morning);
        assert_eq!(outfit(&[], quiet), Outfit::Night);
        assert_eq!(
            outfit(
                &[],
                Around {
                    morning: true,
                    quiet: true,
                    ..desk
                }
            ),
            Outfit::Secretary
        );
        assert_eq!(
            outfit(
                &[],
                Around {
                    quiet: true,
                    ..morning
                }
            ),
            Outfit::Morning
        );
    }

    #[test]
    fn work_a_rule_started_in_the_quiet_hours_is_the_night_shift() {
        let mut own = task("NOY-1", TaskStatus::Running, Some(StepKind::Implement));
        own.by_rule = true;
        let asked = task("NOY-2", TaskStatus::Running, Some(StepKind::Implement));
        let quiet = Around {
            quiet: true,
            ..Around::default()
        };
        assert_eq!(outfit(std::slice::from_ref(&own), quiet), Outfit::Night);
        assert_eq!(
            outfit(std::slice::from_ref(&own), Around::default()),
            Outfit::Builder
        );
        assert_eq!(
            outfit(&[own, asked], quiet),
            Outfit::Builder,
            "they are up and asked for it"
        );
    }

    #[test]
    fn he_is_himself_when_nothing_goes_on_or_it_cannot_be_told() {
        let day = Around {
            watches: true,
            ..Around::default()
        };
        assert_eq!(outfit(&[], day), Outfit::Plain);
        let idle = [
            TaskStatus::Proposed,
            TaskStatus::Queued,
            TaskStatus::Waiting,
            TaskStatus::Published,
            TaskStatus::Failed,
        ];
        for status in idle {
            let it = task("NOY-1", status, Some(StepKind::Implement));
            assert_eq!(outfit(&[it], day), Outfit::Plain, "{status:?}");
        }
        assert_eq!(
            outfit(&[task("NOY-1", TaskStatus::Running, None)], day),
            Outfit::Plain
        );
        let drafts = task("NOY-1", TaskStatus::Running, Some(StepKind::Draft));
        assert_eq!(outfit(&[drafts], day), Outfit::Plain);
    }

    #[test]
    fn the_line_says_what_his_clothes_show() {
        let now = Utc::now();
        let says = |step| {
            let it = task("NOY-1", TaskStatus::Running, Some(step));
            mood(&[it], Around::default(), now).1
        };
        assert_eq!(says(StepKind::Implement), "Working on NOY-1");
        assert_eq!(says(StepKind::Review), "Reviewing NOY-1");
        assert_eq!(says(StepKind::Verify), "Checking NOY-1");
        assert_eq!(says(StepKind::Investigate), "Looking into NOY-1");
        let desk = Around {
            desk: true,
            quiet: true,
            ..Around::default()
        };
        assert_eq!(
            mood(&[], desk, now),
            (
                Mood::Watching,
                "Seeing to your calendar, mail and lists".into()
            )
        );
        let quiet = Around {
            desk: false,
            ..desk
        };
        assert_eq!(mood(&[], quiet, now).1, "Quiet hours");
    }
}

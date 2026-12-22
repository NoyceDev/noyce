//! How Jake is, for his face and the line under his name.

use super::types::TaskStatus;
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

/// How long he is pleased.
const PLEASED: Duration = Duration::minutes(2);

/// A task as his mood sees it.
#[derive(Debug, Clone)]
pub struct Doing {
    /// What the person calls it.
    pub name: String,
    /// Where it stands.
    pub status: TaskStatus,
    /// Whether it waits for the person.
    pub needs_them: bool,
    /// When it last changed.
    pub at: DateTime<Utc>,
}

/// His mood, and what he says about it. What the person can unblock comes first.
#[must_use]
pub fn mood(tasks: &[Doing], watches: bool, paused: bool, now: DateTime<Utc>) -> (Mood, String) {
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
        (_, [one], _) => (Mood::Working, format!("Working on {}", one.name)),
        (_, [_, ..], _) => (Mood::Working, format!("Working on {} things", works.len())),
        (.., Some(done)) => (Mood::Done, format!("Finished {}", done.name)),
        _ if paused => (Mood::Watching, "Paused".to_owned()),
        _ if watches => (Mood::Watching, "Keeping an eye on your tickets".to_owned()),
        _ => (Mood::Watching, "Here when you need me".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_person_can_unblock_comes_first() {
        let now = Utc::now();
        let task = |name: &str, status, needs_them, minutes| Doing {
            name: name.into(),
            status,
            needs_them,
            at: now - Duration::minutes(minutes),
        };
        let runs = task("NOY-1", TaskStatus::Running, false, 0);
        let waits = task("NOY-2", TaskStatus::Drafted, true, 90);
        let sent = task("NOY-3", TaskStatus::Published, false, 1);
        let old = task("NOY-4", TaskStatus::Published, false, 60);
        let is = |tasks: &[Doing]| mood(tasks, true, false, now);
        let all = [runs.clone(), waits.clone(), sent.clone()];
        assert_eq!(is(&all), (Mood::Waiting, "Needs you for NOY-2".into()));
        assert_eq!(is(&[runs, sent.clone()]).0, Mood::Working);
        assert_eq!(is(&[sent]).0, Mood::Done);
        assert_eq!(is(&[old]).0, Mood::Watching);
        assert_eq!(is(&[waits.clone(), waits]).1, "Needs you for 2 things");
        assert_eq!(mood(&[], true, true, now).1, "Paused");
    }
}

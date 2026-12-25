//! Rules for a tidy chat list: how long a snooze lasts, which finished chats leave the list by
//! themselves, and which worktrees may be offered for removal.
//!
//! Pure: the daemon gathers the facts and acts on the answers.

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

/// The longest a chat may be snoozed.
const MAX_SNOOZE_DAYS: i64 = 366;
/// The most days a finished chat may stay before it is archived.
const MAX_ARCHIVE_DAYS: u32 = 365;

/// What Noyce tidies by itself. All of it is off until the person turns it on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TidySettings {
    /// Archives a chat nobody used for this many days; `None` never does.
    #[serde(default)]
    pub archive_after_days: Option<u32>,
    /// Offers worktrees that are merged and clean for removal. Nothing is removed unasked.
    #[serde(default)]
    pub offer_worktrees: bool,
}

impl TidySettings {
    /// Keeps the number of days between 1 and a year.
    #[must_use]
    pub fn sanitized(self) -> Self {
        Self {
            archive_after_days: self
                .archive_after_days
                .map(|days| days.clamp(1, MAX_ARCHIVE_DAYS)),
            ..self
        }
    }

    /// Chats last used before this moment are old enough to archive.
    #[must_use]
    pub fn archive_before(self, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        self.archive_after_days
            .map(|days| now - Duration::days(i64::from(days)))
    }
}

/// Reads the moment a snooze ends, as RFC 3339 text.
///
/// # Errors
/// Says in plain words why this moment cannot be used.
pub fn snooze_until(text: &str, now: DateTime<Utc>) -> Result<DateTime<Utc>, &'static str> {
    let until = DateTime::parse_from_rfc3339(text.trim())
        .map_err(|_| "Choose a date and time for this chat to come back.")?
        .with_timezone(&Utc);
    if until <= now {
        return Err("Choose a time in the future for this chat to come back.");
    }
    if until > now + Duration::days(MAX_SNOOZE_DAYS) {
        return Err("Choose a time within a year for this chat to come back.");
    }
    Ok(until)
}

/// What to do with a snoozed chat now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Snooze {
    /// It stays away.
    Sleep,
    /// What it was already waiting for when it was snoozed is settled: a new question wakes it.
    Settled,
    /// It comes back to the list.
    Wake,
}

/// Whether a snoozed chat comes back: at its time, or as soon as it needs the person anew.
/// `waited` says that it already needed them when they snoozed it, which they knew.
#[must_use]
pub fn snooze(until: DateTime<Utc>, waited: bool, waits: bool, now: DateTime<Utc>) -> Snooze {
    if until <= now || (waits && !waited) {
        Snooze::Wake
    } else if waited && !waits {
        Snooze::Settled
    } else {
        Snooze::Sleep
    }
}

/// Reasons to leave an old chat in the list.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Holds {
    /// Its agent is running.
    pub running: bool,
    /// It needs the person.
    pub waiting: bool,
    /// A message of the person's is not delivered yet.
    pub queued: bool,
    /// It belongs to a worker, which has a cleanup of its own.
    pub worker: bool,
    /// Its worktree holds work that is not merged, or that could not be checked.
    pub unfinished: bool,
}

impl Holds {
    /// True when nothing keeps the chat in the list.
    #[must_use]
    pub const fn none(self) -> bool {
        !(self.running || self.waiting || self.queued || self.worker || self.unfinished)
    }
}

/// What Git says about a worktree. `None` means that Git could not tell.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WorktreeFacts {
    /// Its folder is there.
    pub exists: bool,
    /// It is still on the branch Noyce made for it.
    pub own_branch: bool,
    /// It has no uncommitted or untracked files.
    pub clean: Option<bool>,
    /// Commits made in it.
    pub commits: Option<u64>,
    /// Commits its base branch does not have.
    pub unmerged: Option<u64>,
}

impl WorktreeFacts {
    /// Work would be lost, or nobody can tell: anything but a clean "no" counts.
    #[must_use]
    pub fn unfinished(self) -> bool {
        self.unmerged != Some(0) || (self.exists && !(self.own_branch && self.clean == Some(true)))
    }

    /// Work was done in it, all of it is merged, and nothing is left behind.
    #[must_use]
    pub fn spent(self) -> bool {
        self.exists && !self.unfinished() && self.commits.is_some_and(|made| made > 0)
    }
}

/// What would be gone for good with a worktree. `None` means that Git could not tell.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WorktreeLoss {
    /// Commits that no other branch it is measured against has.
    pub commits: Option<u64>,
    /// Changed and new files that are not committed.
    pub files: Option<u64>,
}

impl WorktreeLoss {
    /// Everything in it was counted, so a person can decide about it.
    #[must_use]
    pub const fn known(self) -> bool {
        self.commits.is_some() && self.files.is_some()
    }

    /// Certainly nothing would be lost.
    #[must_use]
    pub fn nothing(self) -> bool {
        self.commits == Some(0) && self.files == Some(0)
    }
}

/// The files named by `git status --porcelain=v2 -z`, each once.
#[must_use]
pub fn changed_files(status: &str) -> Vec<&str> {
    let mut entries = status.split('\0');
    let mut files = Vec::new();
    while let Some(entry) = entries.next() {
        // Fields before the name; a renamed file is followed by the name it had.
        let fields = match entry.as_bytes().first() {
            Some(b'1') => 9,
            Some(b'2') => {
                entries.next();
                10
            }
            Some(b'u') => 11,
            Some(b'?') => 2,
            _ => continue,
        };
        // An entry that cannot be read is still a change.
        files.push(entry.splitn(fields, ' ').nth(fields - 1).unwrap_or(entry));
    }
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> DateTime<Utc> {
        text.parse().expect("time")
    }

    #[test]
    fn everything_is_off_until_it_is_turned_on() {
        let off = TidySettings::default();
        assert_eq!(off.archive_before(at("2026-12-25T10:00:00Z")), None);
        assert!(!off.offer_worktrees);
        assert_eq!(
            serde_json::from_str::<TidySettings>("{}").expect("empty"),
            off
        );
    }

    #[test]
    fn days_stay_between_one_and_a_year() {
        let days = |days| {
            TidySettings {
                archive_after_days: Some(days),
                offer_worktrees: false,
            }
            .sanitized()
            .archive_after_days
        };
        assert_eq!(
            (days(0), days(14), days(9999)),
            (Some(1), Some(14), Some(365))
        );
    }

    #[test]
    fn a_snooze_ends_in_the_future_and_within_a_year() {
        let now = at("2026-12-25T10:00:00Z");
        assert_eq!(
            snooze_until("2026-12-26T09:00:00+05:00", now),
            Ok(at("2026-12-26T04:00:00Z"))
        );
        for wrong in [
            "",
            "tomorrow",
            "2026-12-25T10:00:00Z",
            "2028-01-01T00:00:00Z",
        ] {
            assert!(snooze_until(wrong, now).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_snoozed_chat_comes_back_at_its_time_or_for_a_new_question() {
        let (now, later) = (at("2026-12-25T10:00:00Z"), at("2026-12-26T09:00:00Z"));
        assert_eq!(snooze(later, false, false, now), Snooze::Sleep);
        assert_eq!(snooze(later, false, true, now), Snooze::Wake);
        assert_eq!(snooze(now, false, false, now), Snooze::Wake);
        // The person knew of this question when they snoozed the chat; only the next one wakes it.
        assert_eq!(snooze(later, true, true, now), Snooze::Sleep);
        assert_eq!(snooze(later, true, false, now), Snooze::Settled);
    }

    #[test]
    fn any_hold_keeps_a_chat_in_the_list() {
        assert!(Holds::default().none());
        let one = |set: fn(&mut Holds)| {
            let mut holds = Holds::default();
            set(&mut holds);
            holds.none()
        };
        assert!(!one(|it| it.running = true));
        assert!(!one(|it| it.waiting = true));
        assert!(!one(|it| it.queued = true));
        assert!(!one(|it| it.worker = true));
        assert!(!one(|it| it.unfinished = true));
    }

    #[test]
    fn a_loss_is_only_ruled_out_when_everything_was_counted() {
        let loss = |commits, files| WorktreeLoss { commits, files };
        assert!(loss(Some(0), Some(0)).nothing());
        assert!(loss(Some(3), Some(0)).known() && !loss(Some(3), Some(0)).nothing());
        assert!(!loss(Some(0), Some(1)).nothing());
        for open in [loss(None, Some(0)), loss(Some(0), None)] {
            assert!(!open.known() && !open.nothing());
        }
    }

    #[test]
    fn every_kind_of_change_is_counted_once_with_its_whole_name() {
        let status = [
            "1 .M N... 100644 100644 100644 aaa aaa my notes.txt",
            "2 R. N... 100644 100644 100644 aaa aaa R100 new name.txt",
            "old name.txt",
            "u UU N... 100644 100644 100644 100644 aaa bbb ccc both.txt",
            "? fresh file.txt",
            "",
        ]
        .join("\0");
        assert_eq!(
            changed_files(&status),
            ["my notes.txt", "new name.txt", "both.txt", "fresh file.txt"]
        );
        assert!(changed_files("").is_empty());
    }

    #[test]
    fn only_a_merged_and_clean_worktree_is_spent() {
        let merged = WorktreeFacts {
            exists: true,
            own_branch: true,
            clean: Some(true),
            commits: Some(2),
            unmerged: Some(0),
        };
        assert!(merged.spent() && !merged.unfinished());
        for kept in [
            WorktreeFacts {
                clean: Some(false),
                ..merged
            },
            WorktreeFacts {
                clean: None,
                ..merged
            },
            WorktreeFacts {
                unmerged: Some(1),
                ..merged
            },
            WorktreeFacts {
                unmerged: None,
                ..merged
            },
            WorktreeFacts {
                own_branch: false,
                ..merged
            },
        ] {
            assert!(!kept.spent() && kept.unfinished(), "{kept:?}");
        }
        // Nothing was done in it yet: nothing to lose, but nothing was merged either.
        let fresh = WorktreeFacts {
            commits: Some(0),
            ..merged
        };
        assert!(!fresh.spent() && !fresh.unfinished());
        let gone = WorktreeFacts {
            exists: false,
            ..merged
        };
        assert!(!gone.spent() && !gone.unfinished());
    }
}

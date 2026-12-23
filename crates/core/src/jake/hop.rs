//! Which of the person's machines Jake runs on. A lease that only one of them can hold says who
//! it is; these rules say when to take it and when to stop.

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

/// One machine Jake may run on.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct JakeMachine {
    /// Its id in the account's list of computers.
    pub id: String,
    /// What the person calls it.
    pub name: String,
}

impl JakeMachine {
    /// Whether the person means this one, by its id or its name.
    #[must_use]
    pub fn is(&self, called: &str) -> bool {
        self.id == called || self.name.eq_ignore_ascii_case(called.trim())
    }
}

/// Not renewed for this long, he starts and sends nothing.
const QUIET: i64 = 75;
/// Not renewed for this long, what runs is stopped.
const STOP: i64 = 100;
/// How long a lease has to be free before another machine takes it.
const FREE: i64 = 60;
/// Each lower place waits this much longer, so the best one is first.
const PER_RANK: i64 = 30;

/// Whether a holder that last renewed at `renewed` still runs him.
#[must_use]
pub fn holds(renewed: DateTime<Utc>, now: DateTime<Utc>) -> bool {
    (Duration::minutes(-1)..Duration::seconds(QUIET)).contains(&(now - renewed))
}

/// Whether a holder has to stop what runs, because another may start soon.
#[must_use]
pub fn must_stop(renewed: DateTime<Utc>, now: DateTime<Utc>) -> bool {
    !(Duration::minutes(-1)..Duration::seconds(STOP)).contains(&(now - renewed))
}

/// Whether `me` may take a lease that was seen free since `free`. With `stay` only the first
/// machine ever does.
#[must_use]
pub fn may_claim(
    machines: &[JakeMachine],
    me: &str,
    stay: bool,
    free: DateTime<Utc>,
    now: DateTime<Utc>,
) -> bool {
    let Some(rank) = machines.iter().position(|it| it.id == me) else {
        return false;
    };
    let rank = i64::try_from(rank).unwrap_or(i64::MAX / PER_RANK);
    (rank == 0 || !stay) && now - free >= Duration::seconds(FREE + rank * PER_RANK)
}

/// Machines he would rather run on than on `me`, best first.
#[must_use]
pub fn better<'a>(machines: &'a [JakeMachine], me: &str) -> &'a [JakeMachine] {
    let rank = machines.iter().position(|it| it.id == me);
    &machines[..rank.unwrap_or(0)]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How long the relay keeps a lease that nobody renews.
    const LEASE: i64 = 60;

    fn all() -> Vec<JakeMachine> {
        let one = |id: &str| JakeMachine {
            id: id.into(),
            ..JakeMachine::default()
        };
        vec![one("laptop"), one("vm"), one("wsl")]
    }

    #[test]
    fn a_holder_that_lost_the_relay_is_quiet_before_anybody_takes_over() {
        let now = Utc::now();
        let ago = |secs| now - Duration::seconds(secs);
        assert!(holds(ago(74), now) && !holds(ago(75), now));
        assert!(!must_stop(ago(99), now) && must_stop(ago(100), now));
        // Nobody sees the lease free before the relay lets go of it.
        let free = ago(0);
        let soonest = (0..300)
            .find(|it| may_claim(&all(), "laptop", false, free, now + Duration::seconds(*it)));
        assert!(soonest.unwrap() + LEASE > STOP);
        // A clock that was put back says nothing about the lease.
        assert!(!holds(now + Duration::hours(1), now));
        assert!(must_stop(now + Duration::hours(1), now));
    }

    #[test]
    fn the_best_machine_is_first_and_the_only_one_when_he_stays() {
        let now = Utc::now();
        let may =
            |me: &str, stay, secs| may_claim(&all(), me, stay, now - Duration::seconds(secs), now);
        assert!(may("laptop", false, 60) && !may("vm", false, 60) && may("vm", false, 90));
        assert!(may("laptop", true, 60) && !may("vm", true, 9_000));
        assert!(!may("stranger", false, 9_000));
        assert_eq!(better(&all(), "wsl").len(), 2);
        assert!(better(&all(), "laptop").is_empty() && better(&all(), "stranger").is_empty());
    }
}

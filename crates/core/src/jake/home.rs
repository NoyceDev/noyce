//! Which computer Jake lives on once he is stored in the account: how long the one that has him
//! may go on without a word from the account's database, and when the next one in the person's order
//! may take him.
//!
//! The database keeps the time: it says how long ago the one that has him was heard of, and a
//! computer never compares its clock with another one's. What two computers write at the same moment
//! is decided by the epoch; these times keep them from both running something.

use chrono::{DateTime, Duration, Utc};

use super::JakeMachine;

/// The one that has him renews this often, in seconds.
pub const RENEW: i64 = 10;
/// Not renewed for this long, he begins and sends nothing new.
pub const QUIET: i64 = 20;
/// Not renewed for this long, what runs is told to stop.
pub const STOP: i64 = 25;
/// How often the one that has him has to look at [`turn`], also while it is busy.
pub const CHECK: i64 = 1;
/// How long what runs may take to be gone; after that it is killed.
pub const STOP_TAKES: i64 = 5;
/// How long the database keeps him for a computer that says nothing.
pub const LEASE: i64 = 30;
/// How often the others ask who has him.
pub const LOOK: i64 = 3;
/// After a time that ran out, everybody waits this much longer: whoever lost its connection has
/// stopped by then.
pub const SURE: i64 = 5;
/// Each lower place waits this much longer, so a better one that is on has looked before.
pub const PER_PLACE: i64 = 5;

/// What the computer that has him may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Turn {
    /// Everything.
    Go,
    /// Begin and send nothing new; what runs goes on.
    Quiet,
    /// Stop what runs: another computer may start soon.
    Stop,
}

/// How he became free.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Freed {
    /// Given back by a computer that had stopped before.
    Released,
    /// Not heard of any more, so nobody knows what that computer still does.
    RanOut,
}

const QUIET_MS: i64 = QUIET * 1_000;
const STOP_MS: i64 = STOP * 1_000;

/// The epoch this computer got when it took Jake. Writes carry it, and the database refuses them
/// once somebody else took him.
///
/// It is made from the database's answer to this computer's own call and from nothing else, never
/// from the holder's row, which everybody can read: the database checks the number, not who sends
/// it. It cannot be stored, so a computer that was started again takes him again.
#[derive(Debug, PartialEq, Eq)]
pub struct Epoch(i64);

impl Epoch {
    /// What `noyce_jake_take` answered to this computer.
    #[must_use]
    pub fn taken(answer: i64) -> Self {
        Self(answer)
    }

    /// The number to write with.
    #[must_use]
    pub fn number(&self) -> i64 {
        self.0
    }
}

/// What a computer that has him may do now. `renewed` is when the last renewal that was answered
/// was sent, not when the answer came; neither sleep nor a changed clock may make it younger.
#[must_use]
pub fn turn(renewed: DateTime<Utc>, now: DateTime<Utc>) -> Turn {
    match (now - renewed).num_milliseconds() {
        0..QUIET_MS => Turn::Go,
        QUIET_MS..STOP_MS => Turn::Quiet,
        _ => Turn::Stop,
    }
}

/// Whether `me` may take him, who was seen free since `since`. `order` is the person's, best first;
/// with `stay` only the first one ever does.
#[must_use]
pub fn may_take(
    order: &[JakeMachine],
    me: &str,
    stay: bool,
    freed: Freed,
    since: DateTime<Utc>,
    now: DateTime<Utc>,
) -> bool {
    let Some(place) = order.iter().position(|it| it.id == me) else {
        return false;
    };
    let sure = match freed {
        Freed::Released => 0,
        Freed::RanOut => SURE,
    };
    let place = i64::try_from(place).unwrap_or(i64::MAX / PER_PLACE - SURE);
    (place == 0 || !stay) && now - since >= Duration::seconds(sure + place * PER_PLACE)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn order(count: usize) -> Vec<JakeMachine> {
        (0..count)
            .map(|place| JakeMachine {
                id: place.to_string(),
                ..JakeMachine::default()
            })
            .collect()
    }

    #[test]
    fn without_a_renewal_he_goes_quiet_and_then_stops() {
        let now = Utc::now();
        let after = |secs| turn(now - Duration::seconds(secs), now);
        assert_eq!((after(0), after(19)), (Turn::Go, Turn::Go));
        assert_eq!((after(20), after(24)), (Turn::Quiet, Turn::Quiet));
        // Also after an hour of sleep.
        assert_eq!((after(25), after(3_600)), (Turn::Stop, Turn::Stop));
        // A renewal that is still to come says nothing.
        assert_eq!(after(-1), Turn::Stop);
    }

    #[test]
    fn the_next_one_takes_him_in_the_persons_order() {
        let now = Utc::now();
        let may = |me: &str, stay, freed, secs| {
            may_take(
                &order(3),
                me,
                stay,
                freed,
                now - Duration::seconds(secs),
                now,
            )
        };
        // Given back: the first at once, the others only when the better ones do not come.
        assert!(may("0", false, Freed::Released, 0));
        assert!(!may("1", false, Freed::Released, 4) && may("1", false, Freed::Released, 5));
        assert!(!may("2", false, Freed::Released, 9) && may("2", false, Freed::Released, 10));
        // Run out: everybody waits longer.
        assert!(!may("0", false, Freed::RanOut, 4) && may("0", false, Freed::RanOut, 5));
        assert!(!may("1", false, Freed::RanOut, 9) && may("1", false, Freed::RanOut, 10));
        // Stay on: only the first, however long it is off.
        assert!(may("0", true, Freed::RanOut, 5));
        assert!(!may("1", true, Freed::Released, 90_000));
        // One that is not on the list, and a clock that was put back.
        assert!(!may("stranger", false, Freed::Released, 90_000));
        assert!(!may("0", false, Freed::Released, -1));
        // The better ones have looked at least once before a lower place is allowed.
        const { assert!(PER_PLACE > LOOK) };
    }

    /// Plays both computers in steps of a tenth of a second. The connection goes after a renewal
    /// that was sent at 0 and took `way` to the database. The one that had him looks at its turn at
    /// the phase `check`, with a clock that is off by `drift` in a thousand; the one at `place`
    /// asks at the phase `look`. Returns when the last thing the first one ran is
    /// gone, and when the other one starts.
    fn lose(way: i64, check: i64, drift: i64, place: usize, look: i64) -> (i64, i64) {
        let order = order(3);
        let zero = DateTime::<Utc>::UNIX_EPOCH;
        let at = |tenths: i64| zero + Duration::milliseconds(tenths * 100);
        let own = |tenths: i64| zero + Duration::milliseconds(tenths * (1_000 - drift) / 10);
        let told = (0..1_000)
            .filter(|it| it % (CHECK * 10) == check)
            .find(|it| turn(zero, own(*it)) == Turn::Stop)
            .unwrap();
        let free = way + LEASE * 10;
        let looks: Vec<i64> = (free..1_000)
            .filter(|it| it % (LOOK * 10) == look)
            .collect();
        let me = &order[place].id;
        let next = looks
            .iter()
            .find(|it| may_take(&order, me, false, Freed::RanOut, at(looks[0]), at(**it)))
            .unwrap();
        (told + STOP_TAKES * 10, *next)
    }

    #[test]
    fn a_computer_that_lost_its_connection_has_stopped_before_the_next_one_starts() {
        let mut slowest = 0;
        for way in [0, 1, 20] {
            for check in 0..CHECK * 10 {
                for drift in [-10, 0, 10] {
                    for look in 0..LOOK * 10 {
                        for place in 0..3 {
                            let (gone, next) = lose(way, check, drift, place, look);
                            assert!(gone < next, "gone at {gone}, next at {next}");
                            if place == 1 && way < 20 {
                                slowest = slowest.max(next);
                            }
                        }
                    }
                }
            }
        }
        // With two computers the other one has him within 45 seconds of the last renewal.
        assert!(slowest <= 450, "{slowest}");
        const { assert!(STOP + CHECK + STOP_TAKES < LEASE + SURE) };
    }

    #[test]
    fn an_epoch_is_the_answer_to_ones_own_call() {
        assert_eq!(Epoch::taken(7).number(), 7);
    }
}

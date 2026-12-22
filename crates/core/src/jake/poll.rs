//! How often a source is asked for news.

use chrono::{DateTime, Utc};
use std::time::Duration;

/// Wait while a source is busy.
const BUSY: Duration = Duration::from_secs(60);
/// Wait while it is quiet.
const QUIET: Duration = Duration::from_secs(5 * 60);
/// Wait on battery, and the longest wait after errors.
const SLOW: Duration = Duration::from_secs(15 * 60);
/// How long a source counts as busy after a change.
const BUSY_FOR: chrono::Duration = chrono::Duration::minutes(30);

/// What the computer runs on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PowerState {
    /// On battery; `None` when the system does not say.
    pub on_battery: Option<bool>,
    /// Asleep or going to sleep.
    pub asleep: bool,
}

/// How long to wait before asking a source again; `None` means not at all.
#[must_use]
pub fn next_poll_delay(
    last_change: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
    power: PowerState,
    paused: bool,
    backoff: Option<Duration>,
) -> Option<Duration> {
    if paused || power.asleep {
        return None;
    }
    let wait = if power.on_battery == Some(true) {
        SLOW
    } else if last_change.is_some_and(|at| now - at <= BUSY_FOR) {
        BUSY
    } else {
        QUIET
    };
    Some(wait.max(backoff.unwrap_or_default()))
}

/// How long to leave a source alone after it refused or failed. Its own `Retry-After` wins.
#[must_use]
pub fn backoff_after_error(previous: Option<Duration>, retry_after: Option<Duration>) -> Duration {
    retry_after.unwrap_or_else(|| previous.map_or(BUSY, |wait| (wait * 2).min(SLOW)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLUGGED: PowerState = PowerState {
        on_battery: Some(false),
        asleep: false,
    };

    fn after(minutes_since_change: Option<i64>, power: PowerState) -> Option<u64> {
        let now = Utc::now();
        let changed = minutes_since_change.map(|ago| now - chrono::Duration::minutes(ago));
        next_poll_delay(changed, now, power, false, None).map(|wait| wait.as_secs())
    }

    #[test]
    fn a_busy_source_is_asked_every_minute_and_a_quiet_one_every_five() {
        assert_eq!(after(Some(29), PLUGGED), Some(60));
        assert_eq!(after(Some(31), PLUGGED), Some(300));
        assert_eq!(after(None, PLUGGED), Some(300));
        assert_eq!(
            after(Some(1), PowerState::default()),
            Some(60),
            "unknown power is not battery"
        );
    }

    #[test]
    fn battery_slows_it_down() {
        let battery = PowerState {
            on_battery: Some(true),
            asleep: false,
        };
        assert_eq!(after(Some(1), battery), Some(900));
    }

    #[test]
    fn paused_or_asleep_asks_nothing() {
        assert_eq!(
            after(
                Some(1),
                PowerState {
                    asleep: true,
                    ..PLUGGED
                }
            ),
            None
        );
        assert_eq!(next_poll_delay(None, Utc::now(), PLUGGED, true, None), None);
    }

    #[test]
    fn a_backoff_counts_only_when_it_is_longer() {
        let wait = |secs| {
            next_poll_delay(
                None,
                Utc::now(),
                PLUGGED,
                false,
                Some(Duration::from_secs(secs)),
            )
        };
        assert_eq!(wait(600), Some(Duration::from_secs(600)));
        assert_eq!(wait(60), Some(QUIET));
    }

    #[test]
    fn errors_double_the_wait_up_to_fifteen_minutes() {
        let mut wait = None;
        let mut seen = Vec::new();
        for _ in 0..6 {
            wait = Some(backoff_after_error(wait, None));
            seen.extend(wait.map(|it| it.as_secs()));
        }
        assert_eq!(seen, [60, 120, 240, 480, 900, 900]);
        let hour = Duration::from_secs(3600);
        assert_eq!(backoff_after_error(wait, Some(hour)), hour);
    }
}

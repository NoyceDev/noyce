//! When a scheduled task runs next, and what happens to a run whose time passed while Noyce was
//! not running. Pure functions of an explicit clock and time zone so every case is testable.

use chrono::{DateTime, Datelike, Duration, LocalResult, NaiveTime, TimeZone, Utc, Weekday};
use serde::{Deserialize, Serialize};

/// Shortest and longest gap between runs of an "every N minutes" task.
pub(crate) const MIN_INTERVAL_MINUTES: u64 = 5;
pub(crate) const MAX_INTERVAL_MINUTES: u64 = 10_080;

/// A due time this much in the past means Noyce was closed or the computer was asleep, not
/// that the one-second scheduler loop is a little behind.
pub(crate) const MISSED_AFTER: Duration = Duration::minutes(2);

/// How a scheduled task repeats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Repeat {
    /// Every `interval_minutes`, counted from when the task was saved.
    #[default]
    Interval,
    /// Every day at `time_of_day` on this computer's clock.
    Daily,
    /// Monday to Friday at `time_of_day` on this computer's clock.
    Weekdays,
}

/// What to do with a run whose time passed while Noyce was not running.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Missed {
    /// Run once as soon as Noyce is back, however many times were missed.
    #[default]
    RunOnce,
    /// Wait for the next scheduled time.
    Skip,
}

/// Parses `HH:MM` (24-hour clock).
pub(crate) fn parse_time(value: &str) -> Option<NaiveTime> {
    let (hours, minutes) = value.trim().split_once(':')?;
    if hours.is_empty() || hours.len() > 2 || minutes.len() != 2 {
        return None;
    }
    NaiveTime::from_hms_opt(hours.parse().ok()?, minutes.parse().ok()?, 0)
}

/// The first run time strictly after `after`.
///
/// `Interval` steps from `anchor` (the previous due time) so a schedule keeps its rhythm.
/// `Daily` and `Weekdays` use the wall clock of `zone`: a time that does not exist on a
/// daylight-saving change day runs an hour later, and a time that happens twice runs once.
pub(crate) fn next_after<Tz: TimeZone>(
    repeat: Repeat,
    interval_minutes: u64,
    time_of_day: Option<NaiveTime>,
    anchor: DateTime<Utc>,
    after: DateTime<Utc>,
    zone: &Tz,
) -> DateTime<Utc> {
    match repeat {
        Repeat::Interval => {
            let step = Duration::minutes(
                interval_minutes.clamp(MIN_INTERVAL_MINUTES, MAX_INTERVAL_MINUTES) as i64,
            );
            if anchor > after {
                return anchor;
            }
            // Whole steps from the anchor, so a long sleep does not loop step by step.
            let behind = (after - anchor).num_seconds() / step.num_seconds() + 1;
            anchor + step * behind as i32
        }
        Repeat::Daily | Repeat::Weekdays => {
            let at = time_of_day.unwrap_or(NaiveTime::MIN);
            let mut day = after.with_timezone(zone).date_naive();
            // Eight days always reach the next weekday occurrence.
            for _ in 0..9 {
                let skip = repeat == Repeat::Weekdays
                    && matches!(day.weekday(), Weekday::Sat | Weekday::Sun);
                if !skip && let Some(when) = local(zone, day.and_time(at)) {
                    let when = when.with_timezone(&Utc);
                    if when > after {
                        return when;
                    }
                }
                day = day.succ_opt().unwrap_or(day);
            }
            after + Duration::days(1)
        }
    }
}

fn local<Tz: TimeZone>(zone: &Tz, at: chrono::NaiveDateTime) -> Option<DateTime<Tz>> {
    match zone.from_local_datetime(&at) {
        LocalResult::Single(when) => Some(when),
        LocalResult::Ambiguous(first, _) => Some(first),
        // Clocks jumped over this time: run when the hour exists again.
        LocalResult::None => zone
            .from_local_datetime(&(at + Duration::hours(1)))
            .earliest(),
    }
}

/// What the scheduler does with a task whose due time has come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Decision {
    /// Not due yet.
    Wait,
    /// Start a run now.
    Run { missed: bool },
    /// Do not run; record why and move on to the next time.
    Skip(SkipReason),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SkipReason {
    /// The previous run of this task is still going.
    StillRunning,
    /// The time passed while Noyce was not running and the task is set to skip.
    Missed,
}

/// Decides whether a due task runs, given whether its previous run is still going.
pub(crate) fn decide(
    due: DateTime<Utc>,
    now: DateTime<Utc>,
    missed: Missed,
    previous_running: bool,
) -> Decision {
    if now < due {
        return Decision::Wait;
    }
    let late = now - due > MISSED_AFTER;
    if late && missed == Missed::Skip {
        return Decision::Skip(SkipReason::Missed);
    }
    if previous_running {
        return Decision::Skip(SkipReason::StillRunning);
    }
    Decision::Run { missed: late }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;

    fn utc(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text)
            .expect("time")
            .with_timezone(&Utc)
    }

    #[test]
    fn interval_keeps_its_rhythm_and_jumps_whole_steps_after_a_long_sleep() {
        let anchor = utc("2026-12-01T10:00:00Z");
        let zone = Utc;
        assert_eq!(
            next_after(Repeat::Interval, 60, None, anchor, anchor, &zone),
            utc("2026-12-01T11:00:00Z")
        );
        // Asleep for three days: the next time is the next slot on the original rhythm.
        assert_eq!(
            next_after(
                Repeat::Interval,
                60,
                None,
                anchor,
                utc("2026-12-04T13:20:00Z"),
                &zone
            ),
            utc("2026-12-04T14:00:00Z")
        );
        // Below the minimum is raised to five minutes.
        assert_eq!(
            next_after(Repeat::Interval, 1, None, anchor, anchor, &zone),
            utc("2026-12-01T10:05:00Z")
        );
    }

    #[test]
    fn daily_runs_at_the_local_wall_clock_time() {
        let lahore = FixedOffset::east_opt(5 * 3600).expect("zone");
        let nine = parse_time("09:00");
        // 03:00 UTC is 08:00 in Lahore: today at 09:00 local is 04:00 UTC.
        let now = utc("2026-12-04T03:00:00Z");
        assert_eq!(
            next_after(Repeat::Daily, 0, nine, now, now, &lahore),
            utc("2026-12-04T04:00:00Z")
        );
        // Exactly at the time: the next one is tomorrow.
        let at = utc("2026-12-04T04:00:00Z");
        assert_eq!(
            next_after(Repeat::Daily, 0, nine, at, at, &lahore),
            utc("2026-12-05T04:00:00Z")
        );
    }

    #[test]
    fn weekdays_skip_saturday_and_sunday() {
        let zone = Utc;
        let nine = parse_time("9:00");
        // Friday 2026-12-04 at 10:00: next is Monday 2026-12-07 at 09:00.
        let friday = utc("2026-12-04T10:00:00Z");
        assert_eq!(
            next_after(Repeat::Weekdays, 0, nine, friday, friday, &zone),
            utc("2026-12-07T09:00:00Z")
        );
    }

    #[test]
    fn parse_time_accepts_only_real_clock_times() {
        assert!(parse_time("09:30").is_some());
        assert!(parse_time("23:59").is_some());
        for bad in ["24:00", "9", "09:5", "aa:bb", "", "-1:00", "09:60"] {
            assert!(parse_time(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn due_tasks_run_skip_when_still_running_and_follow_the_missed_choice() {
        let due = utc("2026-12-04T09:00:00Z");
        let early = due - Duration::seconds(1);
        let on_time = due + Duration::seconds(1);
        let after_sleep = due + Duration::hours(5);
        assert_eq!(decide(due, early, Missed::RunOnce, false), Decision::Wait);
        assert_eq!(
            decide(due, on_time, Missed::Skip, false),
            Decision::Run { missed: false }
        );
        assert_eq!(
            decide(due, on_time, Missed::RunOnce, true),
            Decision::Skip(SkipReason::StillRunning)
        );
        assert_eq!(
            decide(due, after_sleep, Missed::RunOnce, false),
            Decision::Run { missed: true }
        );
        assert_eq!(
            decide(due, after_sleep, Missed::Skip, false),
            Decision::Skip(SkipReason::Missed)
        );
    }
}

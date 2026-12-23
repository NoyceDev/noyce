//! When something the person asked for later is due. Times are the person's own.

use chrono::{Datelike as _, Days, Months, NaiveDateTime, TimeDelta};
use std::fmt;

/// How often it comes back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Repeat {
    /// Once.
    Never,
    /// Every so many minutes.
    Minutes(u32),
    /// Every so many days.
    Days(u32),
    /// Every so many months on the same day, or the last one when a month is shorter.
    Months(u32),
    /// On some days of the week, Monday first.
    On([bool; 7]),
}

const DAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
const WEEKDAYS: Repeat = Repeat::On([true, true, true, true, true, false, false]);
/// Nothing comes back more often, in minutes.
const LEAST: u32 = 5;

impl Repeat {
    /// Reads `daily`, `weekdays`, `weekly`, `monthly`, `every 2 hours` or `mon,thu`.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim().to_lowercase();
        match text.as_str() {
            "never" => return Some(Self::Never),
            "hourly" => return Some(Self::Minutes(60)),
            "daily" => return Some(Self::Days(1)),
            "weekdays" => return Some(WEEKDAYS),
            "weekly" => return Some(Self::Days(7)),
            "monthly" => return Some(Self::Months(1)),
            "yearly" => return Some(Self::Months(12)),
            _ => {}
        }
        if let Some(rest) = text.strip_prefix("every ") {
            let (many, unit) = match rest.split_once(' ') {
                Some((many, unit)) if many.starts_with(|it: char| it.is_ascii_digit()) => {
                    (many, unit)
                }
                _ => ("1", rest),
            };
            let many: u32 = many.parse().ok().filter(|it| (1..=1000).contains(it))?;
            match unit.trim().trim_end_matches('s') {
                "minute" => return (many >= LEAST).then_some(Self::Minutes(many)),
                "hour" => return Some(Self::Minutes(many * 60)),
                "day" => return Some(Self::Days(many)),
                "week" => return Some(Self::Days(many * 7)),
                "month" => return Some(Self::Months(many)),
                "year" => return Some(Self::Months(many * 12)),
                _ => {}
            }
        }
        let mut on = [false; 7];
        let days = text.strip_prefix("every ").unwrap_or(&text);
        for day in days
            .split([',', ' '])
            .filter(|it| !it.is_empty() && *it != "and")
        {
            on[DAYS.iter().position(|it| day.starts_with(it))?] = true;
        }
        on.contains(&true).then_some(Self::On(on))
    }
}

/// As [`Repeat::parse`] reads it.
impl fmt::Display for Repeat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let every = |f: &mut fmt::Formatter<'_>, many: u32, unit| {
            let s = if many == 1 { "" } else { "s" };
            write!(f, "every {many} {unit}{s}")
        };
        match *self {
            Self::Never => f.write_str("never"),
            Self::Days(1) => f.write_str("daily"),
            Self::Days(7) => f.write_str("weekly"),
            Self::Months(1) => f.write_str("monthly"),
            Self::Months(12) => f.write_str("yearly"),
            it if it == WEEKDAYS => f.write_str("weekdays"),
            Self::Minutes(it) if it % 60 == 0 => every(f, it / 60, "hour"),
            Self::Minutes(it) => every(f, it, "minute"),
            Self::Days(it) if it % 7 == 0 => every(f, it / 7, "week"),
            Self::Days(it) => every(f, it, "day"),
            Self::Months(it) => every(f, it, "month"),
            Self::On(on) => {
                let days = DAYS.iter().zip(on).filter(|it| it.1);
                f.write_str(&days.map(|it| *it.0).collect::<Vec<_>>().join(","))
            }
        }
    }
}

impl serde::Serialize for Repeat {
    fn serialize<S: serde::Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.collect_str(self)
    }
}

/// The next time after `now` for something first due at `first`. Times that passed while Noyce
/// was closed are not made up for.
#[must_use]
pub fn next_due(first: NaiveDateTime, repeat: Repeat, now: NaiveDateTime) -> Option<NaiveDateTime> {
    let day = |at: &NaiveDateTime| at.weekday().num_days_from_monday() as usize;
    if first > now && !matches!(repeat, Repeat::On(on) if !on[day(&first)]) {
        return Some(first);
    }
    // The first one can still be ahead, on a day that is not one of them.
    let now = now.max(first);
    let days = u64::try_from((now.date() - first.date()).num_days()).unwrap_or(0);
    match repeat {
        Repeat::Never => None,
        Repeat::Minutes(many) => {
            let gone = (now - first).num_minutes() / i64::from(many) + 1;
            first.checked_add_signed(TimeDelta::minutes(gone * i64::from(many)))
        }
        Repeat::Days(many) => {
            let many = u64::from(many);
            let at = |days| first.checked_add_days(Days::new(days));
            at(days - days % many)
                .filter(|it| *it > now)
                .or_else(|| at(days - days % many + many))
        }
        Repeat::On(on) => (days..=days + 7)
            .filter_map(|it| first.checked_add_days(Days::new(it)))
            .find(|it| *it > now && on[day(it)]),
        Repeat::Months(many) => {
            // From the first one, so the 31st stays the 31st.
            let gone = (now.year() - first.year()) * 12 + now.month0().cast_signed()
                - first.month0().cast_signed();
            let gone = u32::try_from(gone).unwrap_or(0);
            let at = |months| first.checked_add_months(Months::new(months));
            at(gone - gone % many)
                .filter(|it| *it > now)
                .or_else(|| at(gone - gone % many + many))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M").unwrap()
    }

    #[test]
    fn it_comes_back_at_the_same_local_time() {
        // 23 December 2026 is a Wednesday.
        for (first, repeat, now, next) in [
            (
                "2026-12-24 09:00",
                Repeat::Never,
                "2026-12-23 09:00",
                Some("2026-12-24 09:00"),
            ),
            ("2026-12-23 09:00", Repeat::Never, "2026-12-23 09:00", None),
            (
                "2026-12-23 09:00",
                Repeat::Days(1),
                "2026-12-23 09:00",
                Some("2026-12-24 09:00"),
            ),
            (
                "2026-12-01 09:00",
                Repeat::Days(1),
                "2026-12-23 08:59",
                Some("2026-12-23 09:00"),
            ),
            (
                "2026-12-25 17:00",
                WEEKDAYS,
                "2026-12-25 17:00",
                Some("2026-12-28 17:00"),
            ),
            (
                "2026-12-26 09:00",
                WEEKDAYS,
                "2026-12-23 10:00",
                Some("2026-12-28 09:00"),
            ),
            (
                "2026-12-04 17:00",
                Repeat::Days(7),
                "2026-12-23 10:00",
                Some("2026-12-25 17:00"),
            ),
            (
                "2026-12-04 17:00",
                Repeat::Days(7),
                "2026-12-25 17:00",
                Some("2027-01-01 17:00"),
            ),
            (
                "2027-01-31 08:00",
                Repeat::Months(1),
                "2027-02-01 00:00",
                Some("2027-02-28 08:00"),
            ),
            (
                "2027-01-31 08:00",
                Repeat::Months(1),
                "2027-02-28 08:00",
                Some("2027-03-31 08:00"),
            ),
            (
                "2026-12-23 09:00",
                Repeat::Minutes(120),
                "2026-12-23 13:00",
                Some("2026-12-23 15:00"),
            ),
            (
                "2026-12-22 09:00",
                Repeat::parse("mon and thursday").unwrap(),
                "2026-12-23 13:00",
                Some("2026-12-24 09:00"),
            ),
            (
                "2026-12-24 09:00",
                Repeat::parse("mon,thu").unwrap(),
                "2026-12-24 09:00",
                Some("2026-12-28 09:00"),
            ),
        ] {
            let got = next_due(at(first), repeat, at(now));
            assert_eq!(got, next.map(at), "{first} {repeat:?} {now}");
        }
    }

    #[test]
    fn any_interval_and_any_days_can_be_said() {
        for (said, kept) in [
            ("daily", "daily"),
            ("Weekdays", "weekdays"),
            ("every day", "daily"),
            ("every 2 hours", "every 2 hours"),
            ("hourly", "every 1 hour"),
            ("every 90 minutes", "every 90 minutes"),
            ("every 2 weeks", "every 2 weeks"),
            ("every 3 months", "every 3 months"),
            ("yearly", "yearly"),
            ("every Monday, Thursday", "mon,thu"),
        ] {
            let repeat = Repeat::parse(said).unwrap_or_else(|| panic!("{said}"));
            assert_eq!(repeat.to_string(), kept);
            assert_eq!(Repeat::parse(kept), Some(repeat));
        }
        for wrong in [
            "",
            "every 0 days",
            "every 1 minute",
            "sometimes",
            "every 9999999 days",
        ] {
            assert_eq!(Repeat::parse(wrong), None, "{wrong}");
        }
    }
}

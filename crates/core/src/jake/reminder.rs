//! When something the person asked for later is due. Times are the person's own.

use crate::ledger::word_enum;
use chrono::{Datelike as _, Days, Months, NaiveDateTime, Weekday};

word_enum! {
    /// How often it comes back.
    Repeat {
        /// Once.
        Never => "never",
        /// Every day.
        Daily => "daily",
        /// Monday to Friday.
        Weekdays => "weekdays",
        /// The same day every week.
        Weekly => "weekly",
        /// The same day every month, or its last day when the month is shorter.
        Monthly => "monthly",
    }
}

/// The next time after `now` for something first due at `first`. Times that passed while Noyce
/// was closed are not made up for.
#[must_use]
pub fn next_due(first: NaiveDateTime, repeat: Repeat, now: NaiveDateTime) -> Option<NaiveDateTime> {
    let weekend = |at: NaiveDateTime| matches!(at.weekday(), Weekday::Sat | Weekday::Sun);
    if first > now && !(repeat == Repeat::Weekdays && weekend(first)) {
        return Some(first);
    }
    // The first one can still be ahead: on a weekend, for weekdays.
    let now = now.max(first);
    let days = u64::try_from((now.date() - first.date()).num_days()).unwrap_or(0);
    let every = |step: u64| {
        let at = first.checked_add_days(Days::new(days - days % step))?;
        if at > now {
            Some(at)
        } else {
            at.checked_add_days(Days::new(step))
        }
    };
    match repeat {
        Repeat::Never => None,
        Repeat::Daily => every(1),
        Repeat::Weekly => every(7),
        Repeat::Weekdays => {
            let mut at = every(1)?;
            while weekend(at) {
                at = at.checked_add_days(Days::new(1))?;
            }
            Some(at)
        }
        Repeat::Monthly => {
            // From the first one, so the 31st stays the 31st.
            let months = (now.year() - first.year()) * 12 + now.month0().cast_signed()
                - first.month0().cast_signed();
            let months = u32::try_from(months).unwrap_or(0);
            let at = first.checked_add_months(Months::new(months))?;
            if at > now {
                Some(at)
            } else {
                first.checked_add_months(Months::new(months + 1))
            }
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
                Repeat::Daily,
                "2026-12-23 09:00",
                Some("2026-12-24 09:00"),
            ),
            (
                "2026-12-01 09:00",
                Repeat::Daily,
                "2026-12-23 08:59",
                Some("2026-12-23 09:00"),
            ),
            (
                "2026-12-25 17:00",
                Repeat::Weekdays,
                "2026-12-25 17:00",
                Some("2026-12-28 17:00"),
            ),
            (
                "2026-12-26 09:00",
                Repeat::Weekdays,
                "2026-12-23 10:00",
                Some("2026-12-28 09:00"),
            ),
            (
                "2026-12-04 17:00",
                Repeat::Weekly,
                "2026-12-23 10:00",
                Some("2026-12-25 17:00"),
            ),
            (
                "2026-12-04 17:00",
                Repeat::Weekly,
                "2026-12-25 17:00",
                Some("2027-01-01 17:00"),
            ),
            (
                "2027-01-31 08:00",
                Repeat::Monthly,
                "2027-02-01 00:00",
                Some("2027-02-28 08:00"),
            ),
            (
                "2027-01-31 08:00",
                Repeat::Monthly,
                "2027-02-28 08:00",
                Some("2027-03-31 08:00"),
            ),
        ] {
            let got = next_due(at(first), repeat, at(now));
            assert_eq!(got, next.map(at), "{first} {repeat:?} {now}");
        }
    }
}

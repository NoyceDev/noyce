//! The time where the person is. Jake moves between their computers, and a server's clock mostly
//! shows UTC: "at 8:30" is 8:30 for the person, wherever he runs.

use crate::{Database, Error};
use chrono::{
    DateTime, FixedOffset, Local, LocalResult, NaiveDate, NaiveDateTime, Offset, TimeZone, Utc,
};
use chrono_tz::Tz;

/// The person's time zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zone {
    /// This computer's, until a device of theirs said its own.
    Here,
    /// The one of the device they last talked to Jake from.
    Named(Tz),
}

impl Zone {
    /// The zone of a name like `Asia/Karachi`.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        name.parse().ok().map(Self::Named)
    }

    /// What their clock shows now.
    #[must_use]
    pub fn now(self) -> DateTime<Self> {
        Utc::now().with_timezone(&self)
    }

    const fn at(self, fixed: FixedOffset) -> ZoneOffset {
        ZoneOffset { zone: self, fixed }
    }
}

/// How far a [`Zone`] is from UTC at one time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ZoneOffset {
    zone: Zone,
    fixed: FixedOffset,
}

impl Offset for ZoneOffset {
    fn fix(&self) -> FixedOffset {
        self.fixed
    }
}

impl std::fmt::Display for ZoneOffset {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.fixed.fmt(f)
    }
}

impl TimeZone for Zone {
    type Offset = ZoneOffset;

    fn from_offset(offset: &ZoneOffset) -> Self {
        offset.zone
    }

    fn offset_from_local_date(&self, day: &NaiveDate) -> LocalResult<ZoneOffset> {
        self.offset_from_local_datetime(&day.and_time(chrono::NaiveTime::MIN))
    }

    fn offset_from_local_datetime(&self, at: &NaiveDateTime) -> LocalResult<ZoneOffset> {
        match self {
            Self::Here => Local.offset_from_local_datetime(at),
            Self::Named(zone) => zone.offset_from_local_datetime(at).map(|it| it.fix()),
        }
        .map(|it| self.at(it))
    }

    fn offset_from_utc_date(&self, day: &NaiveDate) -> ZoneOffset {
        self.offset_from_utc_datetime(&day.and_time(chrono::NaiveTime::MIN))
    }

    fn offset_from_utc_datetime(&self, at: &NaiveDateTime) -> ZoneOffset {
        self.at(match self {
            Self::Here => Local.offset_from_utc_datetime(at),
            Self::Named(zone) => zone.offset_from_utc_datetime(at).fix(),
        })
    }
}

impl Database {
    /// The person's time zone.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite query failure.
    pub fn zone(&self) -> Result<Zone, Error> {
        let name = self.jake_settings()?.time_zone;
        Ok(name
            .and_then(|name| Zone::named(&name))
            .unwrap_or(Zone::Here))
    }

    /// Takes in the time zone of the device the person uses. Without `talks` they only have Noyce
    /// open there, which counts until they talk to Jake from one.
    ///
    /// # Errors
    /// Returns [`Error`] if persistence fails.
    pub fn jake_told_zone(&self, name: &str, talks: bool) -> Result<(), Error> {
        let mut settings = self.jake_settings()?;
        let known = settings.time_zone.as_deref();
        if !settings.met
            || known == Some(name)
            || known.is_some() && !talks
            || Zone::named(name).is_none()
        {
            return Ok(());
        }
        settings.time_zone = Some(name.to_owned());
        self.jake_set_settings(&settings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> DateTime<Utc> {
        text.parse().unwrap()
    }

    #[test]
    fn the_clock_is_the_one_of_the_place_also_in_summer() {
        let shows = |zone: &str, at: DateTime<Utc>| {
            let there = at.with_timezone(&Zone::named(zone).unwrap());
            // The place is not lost on the way.
            assert_eq!(there.timezone(), Zone::named(zone).unwrap());
            there.format("%H:%M").to_string()
        };
        assert_eq!(shows("Asia/Karachi", at("2026-12-26T03:30:00Z")), "08:30");
        assert_eq!(shows("Asia/Kathmandu", at("2026-12-26T03:30:00Z")), "09:15");
        assert_eq!(shows("Europe/London", at("2026-12-26T08:30:00Z")), "08:30");
        assert_eq!(shows("Europe/London", at("2026-07-26T08:30:00Z")), "09:30");
        let now = Utc::now();
        assert_eq!(
            now.with_timezone(&Zone::Here).naive_local(),
            now.with_timezone(&Local).naive_local()
        );
    }

    #[test]
    fn an_hour_the_clocks_skip_or_show_twice_is_said_as_such() {
        let london = Zone::named("Europe/London").unwrap();
        let find = |text: &str| london.from_local_datetime(&text.parse().unwrap());
        assert_eq!(find("2026-03-29T01:30:00"), LocalResult::None);
        assert!(matches!(
            find("2026-10-25T01:30:00"),
            LocalResult::Ambiguous(..)
        ));
    }

    #[test]
    fn the_device_they_talk_from_says_the_zone() {
        let db = Database::open_in_memory().unwrap();
        // Nobody uses him here: nothing is noted.
        db.jake_told_zone("Asia/Karachi", true).unwrap();
        assert_eq!(db.zone().unwrap(), Zone::Here);
        let mut settings = db.jake_settings().unwrap();
        settings.met = true;
        db.jake_set_settings(&settings).unwrap();
        db.jake_told_zone("Asia/Karachi", false).unwrap();
        assert_eq!(db.zone().unwrap(), Zone::named("Asia/Karachi").unwrap());
        // A window that is only open somewhere else changes nothing, and neither does nonsense.
        db.jake_told_zone("UTC", false).unwrap();
        db.jake_told_zone("Nowhere/Else", true).unwrap();
        assert_eq!(db.zone().unwrap(), Zone::named("Asia/Karachi").unwrap());
        db.jake_told_zone("Europe/London", true).unwrap();
        assert_eq!(db.zone().unwrap(), Zone::named("Europe/London").unwrap());
    }
}

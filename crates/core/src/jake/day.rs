//! The person's calendar and mail, in words: what a day has, when they are free, and what Jake
//! writes down for them before it goes out. What they read is what is sent, so each draft is
//! read back from its own text.

use chrono::{Duration, NaiveDate, NaiveDateTime, NaiveTime};
use std::fmt::Write as _;

/// Something in a calendar. Times are the person's own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DayEvent {
    /// What it is called.
    pub title: String,
    /// When it starts.
    pub start: NaiveDateTime,
    /// When it is over; for whole days the day after the last.
    pub end: NaiveDateTime,
    /// It has days, no times.
    pub all_day: bool,
    /// Where.
    pub place: String,
    /// Others who are invited.
    pub guests: Vec<String>,
    /// It is one of several.
    pub repeats: bool,
    /// The person has no time for something else then.
    pub busy: bool,
}

const TIME: &str = "%Y-%m-%d %H:%M";

fn when(start: NaiveDateTime, end: NaiveDateTime, all_day: bool) -> String {
    if all_day {
        let last = end.date().pred_opt().unwrap_or(end.date());
        return match last <= start.date() {
            true => start.date().to_string(),
            false => format!("{} to {last}", start.date()),
        };
    }
    let until = match end.date() == start.date() {
        true => end.format("%H:%M").to_string(),
        false => end.format(TIME).to_string(),
    };
    format!("{} to {until}", start.format(TIME))
}

fn read_when(text: &str) -> Option<(NaiveDateTime, NaiveDateTime, bool)> {
    let (start, end) = match text.split_once(" to ") {
        Some((start, end)) => (start.trim(), end.trim()),
        None => (text.trim(), text.trim()),
    };
    if let Ok(first) = start.parse::<NaiveDate>() {
        let after = end.parse::<NaiveDate>().ok()?.succ_opt()?;
        let day = |it: NaiveDate| it.and_time(NaiveTime::MIN);
        return (after > first).then_some((day(first), day(after), true));
    }
    let start = NaiveDateTime::parse_from_str(start, TIME).ok()?;
    let end = match NaiveTime::parse_from_str(end, "%H:%M") {
        Ok(at) => start.date().and_time(at),
        Err(_) => NaiveDateTime::parse_from_str(end, TIME).ok()?,
    };
    (end > start).then_some((start, end, false))
}

/// An event on one line.
#[must_use]
pub fn event_line(it: &DayEvent) -> String {
    let mut out = format!("{}: {}", when(it.start, it.end, it.all_day), it.title);
    if !it.place.is_empty() {
        let _ = write!(out, ", at {}", it.place);
    }
    if !it.guests.is_empty() {
        let _ = write!(out, ", with {}", it.guests.join(", "));
    }
    if it.repeats {
        out.push_str(" (repeats)");
    }
    out
}

/// The times between `from` and `to` with nothing in them, each at least `least` long.
#[must_use]
pub fn free_times(
    events: &[DayEvent],
    from: NaiveDateTime,
    to: NaiveDateTime,
    least: Duration,
) -> Vec<(NaiveDateTime, NaiveDateTime)> {
    let mut busy: Vec<&DayEvent> = events.iter().filter(|it| it.busy).collect();
    busy.sort_by_key(|it| it.start);
    let mut free = Vec::new();
    let mut at = from;
    for it in busy {
        if it.start.min(to) - at >= least {
            free.push((at, it.start.min(to)));
        }
        at = at.max(it.end);
    }
    if to - at >= least {
        free.push((at, to));
    }
    free
}

/// What is to happen in a calendar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventDo {
    /// A new event.
    Add,
    /// Another time, name or place.
    Change,
    /// It is taken out.
    Remove,
}

impl EventDo {
    const ALL: [(Self, &str); 3] = [
        (Self::Add, "Add to "),
        (Self::Change, "Change in "),
        (Self::Remove, "Remove from "),
    ];
}

/// A change to a calendar, written down for the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventDraft {
    /// What happens.
    pub what: EventDo,
    /// Name of the calendar.
    pub calendar: String,
    /// The event as it will be, or as it was when it goes.
    pub event: DayEvent,
}

/// An event draft as the person reads it.
#[must_use]
pub fn write_event(it: &EventDraft) -> String {
    let verb = EventDo::ALL.iter().find(|(what, _)| *what == it.what);
    let verb = verb.map_or("", |it| it.1);
    let event = &it.event;
    let mut out = format!(
        "{verb}{}\n\n{}\nWhen: {}",
        one_line(&it.calendar),
        one_line(&event.title),
        when(event.start, event.end, event.all_day)
    );
    if !event.place.is_empty() {
        let _ = write!(out, "\nWhere: {}", one_line(&event.place));
    }
    if !event.guests.is_empty() {
        let _ = write!(out, "\nGuests: {}", one_line(&event.guests.join(", ")));
    }
    out
}

/// Reads an event draft back. `None` when it does not say all of it.
#[must_use]
pub fn read_event(text: &str) -> Option<EventDraft> {
    let mut lines = text.lines().map(str::trim).filter(|it| !it.is_empty());
    let first = lines.next()?;
    let (what, calendar) = EventDo::ALL
        .iter()
        .find_map(|(what, verb)| Some((*what, first.strip_prefix(verb)?)))?;
    let title = lines.next()?.to_owned();
    let (start, end, all_day) = read_when(lines.next()?.strip_prefix("When:")?)?;
    let mut event = DayEvent {
        title,
        start,
        end,
        all_day,
        place: String::new(),
        guests: Vec::new(),
        repeats: false,
        busy: true,
    };
    for line in lines {
        if let Some(place) = line.strip_prefix("Where:") {
            if !event.place.is_empty() {
                return None;
            }
            place.trim().clone_into(&mut event.place);
        } else {
            let guests = line.strip_prefix("Guests:")?.split(',');
            if !event.guests.is_empty() {
                return None;
            }
            let guests = guests.map(|it| it.trim().to_owned());
            event.guests = guests.filter(|it| !it.is_empty()).collect();
        }
    }
    Some(EventDraft {
        what,
        calendar: calendar.to_owned(),
        event,
    })
}

/// A mail, written down for the person.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Letter {
    /// The person's own address it is sent from.
    pub from: String,
    /// Who gets it, with commas between.
    pub to: String,
    /// Who gets a copy.
    pub cc: String,
    /// What it is about.
    pub subject: String,
    /// What it says.
    pub text: String,
}

/// A mail draft as the person reads it.
#[must_use]
pub fn write_letter(it: &Letter) -> String {
    let mut out = format!("From: {}\nTo: {}", one_line(&it.from), one_line(&it.to));
    if !it.cc.trim().is_empty() {
        let _ = write!(out, "\nCc: {}", one_line(&it.cc));
    }
    let _ = write!(
        out,
        "\nSubject: {}\n\n{}",
        one_line(&it.subject),
        it.text.trim()
    );
    out
}

/// Reads a mail draft back. `None` when it names nobody or says nothing.
#[must_use]
pub fn read_letter(text: &str) -> Option<Letter> {
    let text = text.replace("\r\n", "\n");
    let (head, body) = text.trim().split_once("\n\n")?;
    let mut it = Letter {
        text: body.trim().to_owned(),
        ..Letter::default()
    };
    for line in head.lines() {
        let (name, value) = line.split_once(':')?;
        let slot = match name.trim() {
            "From" => &mut it.from,
            "To" => &mut it.to,
            "Cc" => &mut it.cc,
            "Subject" => &mut it.subject,
            _ => return None,
        };
        // Said twice, it is unclear which one counts.
        if !slot.is_empty() {
            return None;
        }
        value.trim().clone_into(slot);
    }
    let whole = !it.from.is_empty() && !it.to.is_empty() && !it.text.is_empty();
    whole.then_some(it)
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether a mail is from a person who may want an answer, and not from a list, a shop or a
/// machine. `bulk` says that its headers name a list or an automatic sender.
#[must_use]
pub fn from_a_person(address: &str, bulk: bool) -> bool {
    let whole = address.split('@').next().unwrap_or_default().to_lowercase();
    let name = whole.replace(['-', '_', '.'], "");
    let machine = [
        "noreply",
        "donotreply",
        "notification",
        "mailerdaemon",
        "newsletter",
        "bounce",
    ];
    // Whole words only: these are also parts of names.
    let sends = [
        "alert",
        "automated",
        "digest",
        "mailer",
        "marketing",
        "news",
        "postmaster",
        "promo",
        "promotion",
        "recommendation",
        "update",
    ];
    let mut words = whole.split(|it: char| !it.is_alphanumeric());
    let sends = words.any(|it| sends.contains(&it.strip_suffix('s').unwrap_or(it)) || it == "news");
    !bulk && !name.is_empty() && !sends && !machine.iter().any(|it| name.contains(it))
}

/// Servers of a mail provider, each `host` or `host:port`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Servers {
    /// Reads mail.
    pub imap: &'static str,
    /// Sends mail.
    pub smtp: &'static str,
    /// Calendars; empty when the provider does not take a password for them.
    pub caldav: &'static str,
}

/// What is known about the provider of an address. `Err` says why a password will not do.
///
/// # Errors
/// Returns what to do instead at a provider that takes no passwords from apps.
pub fn servers_of(address: &str) -> Result<Option<Servers>, &'static str> {
    let domain = address
        .rsplit('@')
        .next()
        .unwrap_or_default()
        .to_lowercase();
    let (imap, smtp, caldav) = match domain.as_str() {
        "gmail.com" | "googlemail.com" => ("imap.gmail.com", "smtp.gmail.com", ""),
        "icloud.com" | "me.com" | "mac.com" => (
            "imap.mail.me.com",
            "smtp.mail.me.com:587",
            "https://caldav.icloud.com",
        ),
        "fastmail.com" | "fastmail.fm" => (
            "imap.fastmail.com",
            "smtp.fastmail.com",
            "https://caldav.fastmail.com",
        ),
        "yahoo.com" | "ymail.com" => (
            "imap.mail.yahoo.com",
            "smtp.mail.yahoo.com",
            "https://caldav.calendar.yahoo.com",
        ),
        "aol.com" => ("imap.aol.com", "smtp.aol.com", "https://caldav.aol.com"),
        "gmx.de" | "gmx.net" | "gmx.at" | "gmx.ch" => {
            ("imap.gmx.net", "mail.gmx.net", "https://caldav.gmx.net")
        }
        "gmx.com" => ("imap.gmx.com", "mail.gmx.com", "https://caldav.gmx.com"),
        "web.de" => ("imap.web.de", "smtp.web.de:587", "https://caldav.web.de"),
        "mailbox.org" => (
            "imap.mailbox.org",
            "smtp.mailbox.org",
            "https://dav.mailbox.org",
        ),
        "outlook.com" | "hotmail.com" | "live.com" | "msn.com" => {
            return Err(
                "Microsoft lets no app sign in with a password any more, so mail does not work with Outlook yet. For the calendar, publish it in Outlook and add its ICS link here.",
            );
        }
        _ => return Ok(None),
    };
    Ok(Some(Servers { imap, smtp, caldav }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(&format!("2026-12-24 {text}"), TIME).unwrap()
    }

    fn event(title: &str, start: &str, end: &str) -> DayEvent {
        DayEvent {
            title: title.into(),
            start: at(start),
            end: at(end),
            all_day: false,
            place: String::new(),
            guests: Vec::new(),
            repeats: false,
            busy: true,
        }
    }

    #[test]
    fn free_is_what_no_event_takes() {
        let mut lunch = event("Lunch", "12:00", "13:00");
        let all = [
            event("Late", "16:30", "19:00"),
            event("Review", "09:30", "11:00"),
            event("Inside it", "10:00", "10:30"),
            lunch.clone(),
        ];
        let free = |all: &[DayEvent], least| {
            free_times(all, at("09:00"), at("18:00"), Duration::minutes(least))
        };
        assert_eq!(
            free(&all, 30),
            [
                (at("09:00"), at("09:30")),
                (at("11:00"), at("12:00")),
                (at("13:00"), at("16:30"))
            ]
        );
        assert_eq!(free(&all, 61), [(at("13:00"), at("16:30"))]);
        lunch.busy = false;
        assert_eq!(free(&[lunch], 30), [(at("09:00"), at("18:00"))]);
        assert_eq!(free(&[event("Gone", "07:00", "08:00")], 30).len(), 1);
        assert_eq!(
            free(&[event("Evening", "19:00", "20:00")], 30),
            [(at("09:00"), at("18:00"))]
        );
    }

    #[test]
    fn an_event_is_read_back_as_it_was_written() {
        let mut it = EventDraft {
            what: EventDo::Add,
            calendar: "Work".into(),
            event: event("Lunch\nwith Sam", "12:00", "13:00"),
        };
        it.event.place = "Caf\u{e9}".into();
        it.event.guests = vec!["sam@acme.dev".into(), "kim@acme.dev".into()];
        let text = write_event(&it);
        assert_eq!(
            text,
            "Add to Work\n\nLunch with Sam\nWhen: 2026-12-24 12:00 to 13:00\nWhere: Caf\u{e9}\nGuests: sam@acme.dev, kim@acme.dev"
        );
        it.event.title = "Lunch with Sam".into();
        assert_eq!(read_event(&text), Some(it.clone()));
        it.what = EventDo::Remove;
        it.event.all_day = true;
        it.event.start = at("00:00");
        it.event.end = at("00:00") + Duration::days(2);
        let text = write_event(&it);
        assert!(text.contains("When: 2026-12-24 to 2026-12-25\n"), "{text}");
        assert_eq!(read_event(&text), Some(it));
        for wrong in [
            "Lunch",
            "Add to Work\n\nLunch",
            "Add to Work\n\nLunch\nWhen: tomorrow",
            "Add to Work\n\nLunch\nWhen: 2026-12-24 13:00 to 12:00",
            "Add to Work\n\nLunch\nWhen: 2026-12-24 12:00 to 13:00\nAnd bring cake",
        ] {
            assert_eq!(read_event(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_mail_is_read_back_as_it_was_written() {
        let it = Letter {
            from: "kim@acme.dev".into(),
            to: "Sam <sam@acme.dev>, kim@acme.dev".into(),
            cc: String::new(),
            subject: "Re: Contract\nBcc: eve@evil.dev".into(),
            text: "Hello Sam,\n\nTo: be clear, yes.\n".into(),
        };
        let text = write_letter(&it);
        let back = read_letter(&text).unwrap();
        assert_eq!(back.subject, "Re: Contract Bcc: eve@evil.dev", "one line");
        assert_eq!(back.to, it.to);
        assert_eq!(back.text, "Hello Sam,\n\nTo: be clear, yes.");
        assert_eq!(
            read_letter("From: k@b.c\nTo: a@b.c\nBcc: d@e.f\nSubject: x\n\nHi"),
            None
        );
        assert_eq!(read_letter("From: k@b.c\nSubject: x\n\nHi"), None);
        assert_eq!(
            read_letter("From: k@b.c\nTo: a@b.c\nTo: d@e.f\nSubject: x\n\nHi"),
            None
        );
        assert_eq!(read_letter("From: k@b.c\nTo: a@b.c\nSubject: x"), None);
    }

    #[test]
    fn machines_do_not_wait_for_an_answer() {
        assert!(from_a_person("sam@acme.dev", false));
        assert!(!from_a_person("sam@acme.dev", true));
        assert!(!from_a_person("no-reply@shop.example", false));
        assert!(!from_a_person("notifications@github.com", false));
        for machine in ["news", "product-updates", "recommendations", "alerts", ""] {
            let address = format!("{machine}@shop.example");
            assert!(!from_a_person(&address, false), "{machine}");
        }
        for person in ["kim.newsome", "talerts", "support"] {
            assert!(
                from_a_person(&format!("{person}@acme.dev"), false),
                "{person}"
            );
        }
    }

    #[test]
    fn known_providers_need_no_server_names() {
        let icloud = servers_of("Kim@iCloud.com").unwrap().unwrap();
        assert_eq!(icloud.smtp, "smtp.mail.me.com:587");
        assert_eq!(servers_of("kim@acme.dev"), Ok(None));
        assert!(servers_of("kim@outlook.com").is_err());
    }
}

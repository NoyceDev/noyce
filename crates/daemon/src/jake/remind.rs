//! What the person asked for later: Jake says it, or does it, when it is time. Works whether or
//! not he is turned on for tickets.

use super::tools::{one, text, word};
use crate::automation::store;
use chrono::{DateTime, Local, NaiveDateTime, Utc};
use noyce_core::jake::{DUE, REMINDER, Repeat, next_due};
use noyce_core::redact::redact_chat_content;
use noyce_store::{Database, Error, Reminder};
use serde_json::Value;
use std::fmt::Write as _;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;

/// Reminders one person can have. An agent that loops stops here.
const MOST: usize = 200;
/// Later than this it says when it was meant for.
const LATE: chrono::Duration = chrono::Duration::minutes(5);

/// Keeps the time for as long as Noyce runs.
pub(super) async fn serve(db: Arc<Mutex<Database>>) {
    loop {
        let next = match store(&db, |db| ring(db, Local::now())).await {
            Ok((rang, next)) => {
                if rang {
                    crate::changes::notify(&["jake"], Vec::new());
                    super::chat::spawn(&db);
                }
                next
            }
            Err(error) => {
                tracing::warn!("Jake could not look at his reminders: {error}");
                None
            }
        };
        // A computer that slept, or a new reminder, is noticed within the longest wait.
        let left = next.and_then(|at| (at - Utc::now()).to_std().ok());
        let wait = left.unwrap_or(Duration::MAX);
        tokio::time::sleep(wait.clamp(Duration::from_millis(200), Duration::from_secs(15))).await;
    }
}

/// Says or hands over all that is due at `now`. Answers whether anything was, and when the next is.
fn ring<Z: chrono::TimeZone>(
    db: &Database,
    now: DateTime<Z>,
) -> Result<(bool, Option<DateTime<Utc>>), Error> {
    let zone = now.timezone();
    let (local, now) = (now.naive_local(), now.with_timezone(&Utc));
    let mut rang = false;
    for mut it in db.jake_reminders()? {
        if it.due_at > now {
            return Ok((rang, Some(it.due_at)));
        }
        let meant = it.due_at.with_timezone(&zone).naive_local();
        let mut said = it.text.clone();
        if now - it.due_at > LATE {
            let _ = write!(said, "\n\n(This was for {}.)", spoken(meant));
        }
        // The same id when Noyce closes before the reminder is moved: said once.
        let id = format!("reminder-{}-{}", it.id, it.due_at.timestamp());
        if it.act {
            db.jake_add_own(&id, DUE, &said, now)?;
        } else {
            db.jake_add_own(&id, REMINDER, &said, now)?;
            db.automation_notice(&id, "", &said)?;
        }
        match next_due(it.first_local, it.repeat, local).and_then(|at| utc(&zone, at)) {
            Some(at) => {
                it.due_at = at;
                db.jake_save_reminder(&it, now)?;
            }
            None => {
                db.jake_remove_reminder(it.id)?;
            }
        }
        rang = true;
    }
    Ok((rang, None))
}

/// A time on the person's clock. One the clock skips in spring is an hour later.
fn utc<Z: chrono::TimeZone>(zone: &Z, at: NaiveDateTime) -> Option<DateTime<Utc>> {
    let on = |at| zone.from_local_datetime(&at).earliest();
    on(at)
        .or_else(|| on(at + chrono::Duration::hours(1)))
        .map(|at| at.with_timezone(&Utc))
}

fn spoken(at: NaiveDateTime) -> String {
    at.format("%A, %-d %B %Y at %H:%M").to_string()
}

fn line(it: &Reminder) -> String {
    let mut out = format!(
        "{}: {}",
        spoken(it.due_at.with_timezone(&Local).naive_local()),
        it.text
    );
    if it.repeat != Repeat::Never {
        let _ = write!(out, " ({})", it.repeat.as_str());
    }
    if it.act {
        out.push_str(" [you do this]");
    }
    out
}

/// `noyce_jake remind`.
pub(super) fn add(db: &Database, args: &Value) -> Result<String, String> {
    let what = word(args, "text").ok_or("Pass text: what to remind them of, or what to do.")?;
    let now = Local::now();
    let local = now.naive_local();
    let repeat = match word(args, "repeat") {
        Some(it) => Repeat::parse(it).ok_or("repeat is daily, weekdays, weekly or monthly.")?,
        None => Repeat::Never,
    };
    let first = match (args["in_minutes"].as_u64(), word(args, "at")) {
        (Some(minutes), _) => i64::try_from(minutes)
            .ok()
            .and_then(chrono::Duration::try_minutes)
            .and_then(|it| local.checked_add_signed(it))
            .ok_or("That is too far away.")?,
        (None, Some(at)) => NaiveDateTime::parse_from_str(&at.replace('T', " "), "%Y-%m-%d %H:%M")
            .map_err(|_| "Pass at as their local time: YYYY-MM-DD HH:MM.")?,
        (None, None) => return Err("Pass at, or in_minutes. Ask them when.".to_owned()),
    };
    let due = next_due(first, repeat, local).ok_or("That time has passed. Ask them when.")?;
    let mut it = Reminder {
        id: 0,
        text: redact_chat_content(what),
        first_local: first,
        repeat,
        act: args["act"] == true,
        due_at: utc(&Local, due).ok_or("There is no such time.")?,
    };
    if db.jake_reminders().map_err(text)?.len() >= MOST {
        return Err("There are too many reminders. Cancel some first.".to_owned());
    }
    it.id = db.jake_save_reminder(&it, now.to_utc()).map_err(text)?;
    Ok(format!("Set. {}", line(&it)))
}

/// `noyce_jake reminders`.
pub(super) fn list(db: &Database) -> Result<String, String> {
    let all: Vec<String> = db
        .jake_reminders()
        .map_err(text)?
        .iter()
        .map(line)
        .collect();
    Ok(if all.is_empty() {
        "No reminders are set.".to_owned()
    } else {
        all.join("\n")
    })
}

/// `noyce_jake unremind`.
pub(super) fn cancel(db: &Database, args: &Value) -> Result<String, String> {
    let wanted = word(args, "text").ok_or("Pass text: which reminder.")?;
    let it = one(db.jake_reminders().map_err(text)?, wanted, |it| &it.text)?;
    db.jake_remove_reminder(it.id).map_err(text)?;
    Ok(format!("Cancelled: {}", line(&it)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;
    use serde_json::json;

    fn at(text: &str) -> DateTime<FixedOffset> {
        DateTime::parse_from_rfc3339(text).unwrap()
    }

    fn set(db: &Database, what: &str, first: &str, repeat: Repeat, act: bool) {
        let first = at(first);
        let it = Reminder {
            id: 0,
            text: what.into(),
            first_local: first.naive_local(),
            repeat,
            act,
            due_at: first.to_utc(),
        };
        db.jake_save_reminder(&it, first.to_utc()).unwrap();
    }

    #[test]
    fn it_is_said_once_and_again_when_it_repeats() {
        let db = Database::open_in_memory().unwrap();
        set(
            &db,
            "Call the bank",
            "2026-12-24T09:00:00+05:00",
            Repeat::Never,
            false,
        );
        set(
            &db,
            "Stand-up",
            "2026-12-24T09:30:00+05:00",
            Repeat::Weekdays,
            false,
        );
        let early = ring(&db, at("2026-12-24T08:59:00+05:00")).unwrap();
        assert_eq!(
            early,
            (false, Some(at("2026-12-24T09:00:00+05:00").to_utc()))
        );
        let first = ring(&db, at("2026-12-24T09:00:00+05:00")).unwrap();
        assert_eq!(
            first,
            (true, Some(at("2026-12-24T09:30:00+05:00").to_utc()))
        );
        // The computer was off over Christmas: the stand-up is said once, with its time.
        assert!(ring(&db, at("2026-12-26T12:00:00+05:00")).unwrap().0);
        assert!(!ring(&db, at("2026-12-26T12:01:00+05:00")).unwrap().0);
        let said = db.jake_messages(DateTime::UNIX_EPOCH).unwrap();
        let said: Vec<_> = said.iter().map(|it| (it.mine, it.text.as_str())).collect();
        assert_eq!(
            said,
            [
                (false, "Call the bank"),
                (
                    false,
                    "Stand-up\n\n(This was for Thursday, 24 December 2026 at 09:30.)"
                ),
            ]
        );
        let left = db.jake_reminders().unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].due_at, at("2026-12-28T09:30:00+05:00").to_utc());
        assert!(
            db.jake_unanswered().unwrap().is_empty(),
            "no agent is needed"
        );
    }

    #[test]
    fn work_that_is_due_goes_to_his_agent() {
        let db = Database::open_in_memory().unwrap();
        set(
            &db,
            "Sum up my open tasks",
            "2026-12-24T09:00:00+05:00",
            Repeat::Never,
            true,
        );
        assert!(ring(&db, at("2026-12-24T09:00:00+05:00")).unwrap().0);
        let waiting = db.jake_unanswered().unwrap();
        assert_eq!(waiting.len(), 1);
        assert_eq!(waiting[0].about.as_deref(), Some(DUE));
        assert!(!waiting[0].mine);
    }

    #[test]
    fn his_agent_sets_lists_and_cancels_them() {
        let db = Database::open_in_memory().unwrap();
        let set = |args: Value| add(&db, &args);
        assert!(
            set(json!({"text": "tea", "in_minutes": 25}))
                .unwrap()
                .contains("tea")
        );
        let hours = json!({"text": "hours", "at": "2026-01-02 17:00", "repeat": "weekly"});
        assert!(set(hours).unwrap().contains("Friday"));
        for wrong in [
            json!({"text": "gone", "at": "2026-01-02 17:00"}),
            json!({"text": "when?"}),
            json!({"text": "x", "at": "tomorrow"}),
            json!({"text": "x", "in_minutes": 5, "repeat": "hourly"}),
            json!({"text": "x", "in_minutes": u64::MAX}),
        ] {
            assert!(set(wrong.clone()).is_err(), "{wrong}");
        }
        assert_eq!(list(&db).unwrap().lines().count(), 2);
        assert!(cancel(&db, &json!({"text": "TEA"})).is_ok());
        assert!(!list(&db).unwrap().contains("tea"));
    }
}

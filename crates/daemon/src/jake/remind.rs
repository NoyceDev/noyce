//! What the person asked for later: Jake says it, or does it, when it is time. Works whether or
//! not he is turned on for tickets.

use super::desk::Desk;
use super::local::ended;
use super::tools::{one, text, word};
use crate::automation::store;
use crate::automation_runs::RunStatus;
use crate::repo_triggers::TriggerKind;
use crate::schedule::Repeat as Runs;
use chrono::{DateTime, LocalResult, NaiveDateTime, Utc};
use noyce_core::jake::{
    BriefKind, DUE, EventSource, MORNING, Morning, MorningPart, News, REMINDER, Repeat, TaskStatus,
    morning, morning_notice, next_due,
};
use noyce_core::redact::redact_chat_content;
use noyce_store::{Database, Error, JAKE, JakeTask, Reminder, Zone};
use serde_json::Value;
use std::fmt::Write as _;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;

/// Reminders one person can have. An agent that loops stops here.
const MOST: usize = 200;
/// A computer that was asleep still says good morning this long after.
const STILL_MORNING: chrono::Duration = chrono::Duration::hours(3);
/// Later than this it says when it was meant for.
const LATE: chrono::Duration = chrono::Duration::minutes(5);

/// Keeps the time for as long as Noyce runs.
pub(super) async fn serve(db: Arc<Mutex<Database>>) {
    let mut looked = None;
    loop {
        if !super::hop::here() {
            tokio::time::sleep(Duration::from_secs(5)).await;
            continue;
        }
        let greets = store(&db, |db| {
            let out = db.jake_settings()?.morning_without;
            let looks = !out.contains(&MorningPart::Day) || !out.contains(&MorningPart::Mail);
            Ok(looks && morning_due(db, &db.zone()?.now())?.is_some())
        });
        let desk = match greets.await {
            Ok(true) => super::desk::today(&db).await,
            _ => super::desk::Desk::default(),
        };
        let due = store(&db, move |db| {
            let now = db.zone()?.now();
            let greeted = greet(db, &now, desk)?;
            let (rang, next) = ring(db, now)?;
            if rang {
                super::desk::busy();
            }
            Ok((rang || greeted, next, super::control::look(db)?.2))
        });
        let next = match due.await {
            Ok((rang, next, wears)) => {
                // Clothes also change with the clock, when nothing else does.
                if rang || looked.replace(wears) != Some(wears) {
                    crate::changes::notify(&["jake"], Vec::new());
                }
                if rang {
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

/// The id of the good morning of a day.
fn morning_id(day: chrono::NaiveDate) -> String {
    format!("{MORNING}-{day}")
}

/// Whether he said good morning in the last hour.
pub(super) fn greeted<Z: chrono::TimeZone>(
    db: &Database,
    now: &DateTime<Z>,
) -> Result<bool, Error> {
    let at = db.jake_message_at(&morning_id(now.naive_local().date()))?;
    Ok(at.is_some_and(|at| now.to_utc() - at < chrono::Duration::hours(1)))
}

/// The id of today's good morning, when it is time for it and the person asked for one.
fn morning_due<Z: chrono::TimeZone>(
    db: &Database,
    now: &DateTime<Z>,
) -> Result<Option<String>, Error> {
    let Some(at) = db.jake_settings()?.morning_at else {
        return Ok(None);
    };
    let local = now.naive_local();
    let late = local - local.date().and_time(at);
    let id = morning_id(local.date());
    if late < chrono::Duration::zero() || late > STILL_MORNING || db.jake_message_exists(&id)? {
        return Ok(None);
    }
    Ok(Some(id))
}

/// Says good morning, once a day.
fn greet<Z: chrono::TimeZone>(db: &Database, now: &DateTime<Z>, desk: Desk) -> Result<bool, Error> {
    let Some(id) = morning_due(db, now)? else {
        return Ok(false);
    };
    let utc = now.to_utc();
    let mut day = day(db, now)?;
    day.today.extend(desk.today);
    (day.mail, day.unread) = (desk.mail, desk.unread);
    automations(db, now, &mut day)?;
    let said = morning(&day.without(&db.jake_settings()?.morning_without));
    db.jake_add_own(&id, MORNING, &said, utc)?;
    db.automation_notice(&id, JAKE, &morning_notice(&said))?;
    Ok(true)
}

/// What the person calls a task in a list.
fn called(task: JakeTask) -> String {
    match task.source {
        EventSource::Local => task.title,
        _ => task.ticket_key,
    }
}

/// What the person's day looks like.
fn day<Z: chrono::TimeZone>(db: &Database, now: &DateTime<Z>) -> Result<Morning, Error> {
    let zone = now.timezone();
    let utc = now.to_utc();
    let mut day = Morning::default();
    for task in db.jake_tasks(true)? {
        match task.status {
            TaskStatus::Drafted => day.finished.push(called(task)),
            TaskStatus::Proposed => day.offered.push(called(task)),
            _ => {}
        }
    }
    let news = db.jake_brief_items(false)?.into_iter();
    let news = news.filter(|it| utc - it.created_at < chrono::Duration::days(1));
    let news = news.map(|it| News {
        kind: it.kind,
        id: it.event.external_id,
        title: it.event.title,
    });
    day.news = news.collect();
    for it in db.jake_reminders()? {
        let at = it.due_at.with_timezone(&zone).naive_local();
        if at.date() == now.naive_local().date() {
            day.today.push((at.format("%H:%M").to_string(), it.text));
        }
    }
    Ok(day)
}

/// How the scheduled tasks and bots of this computer went since yesterday, and which run today.
fn automations<Z: chrono::TimeZone>(
    db: &Database,
    now: &DateTime<Z>,
    day: &mut Morning,
) -> Result<(), Error> {
    let (zone, utc) = (now.timezone(), now.to_utc());
    let recent = |at: DateTime<Utc>| at <= utc && utc - at < chrono::Duration::days(1);
    let time = |at: &str| DateTime::parse_from_rfc3339(at).ok();
    let once = |all: &mut Vec<String>, name: String| {
        if !all.contains(&name) {
            all.push(name);
        }
    };
    // Failed runs are news only while he takes on tickets; here they are told either way.
    let away = db.jake_brief_items(true)?.into_iter();
    let away = away.filter(|it| it.kind == BriefKind::RunFailed && it.dismissed_at.is_some());
    let away: Vec<String> = away.map(|it| it.event.external_id).collect();
    day.news.retain(|it| it.kind != BriefKind::RunFailed);
    for run in crate::automation_runs::load(db).unwrap_or_default() {
        if run.request.jakes() {
            continue;
        }
        let name = redact_chat_content(&run.request.name);
        let waits = run.needs_you.is_some() || run.status == RunStatus::AwaitingApproval;
        if run.status.active() && waits {
            once(&mut day.stuck, name);
        } else if !ended(&run).is_some_and(recent) {
        } else if run.status == RunStatus::Completed {
            once(&mut day.ran, name);
        } else if run.status == RunStatus::Failed {
            let id = format!("run:{}", run.id);
            if !away.contains(&id) {
                day.news.push(News {
                    kind: BriefKind::RunFailed,
                    id,
                    title: name,
                });
            }
        }
    }
    for job in crate::repo_triggers::load_jobs(db).unwrap_or_default() {
        if job.paused || job.cancelled {
            continue;
        }
        let name = redact_chat_content(&job.name);
        if let Some(skip) = &job.last_skip
            && matches!(skip.reason.as_str(), "could_not_start" | "missed")
            && time(&skip.at).is_some_and(|at| recent(at.to_utc()))
        {
            once(&mut day.not_run, name.clone());
        }
        let next = time(&job.next_run_at).map(|at| at.with_timezone(&zone).naive_local());
        if let Some(next) = next
            && next.date() == now.naive_local().date()
            && job.trigger_kind == TriggerKind::Interval
            && job.repeat != Runs::Interval
        {
            day.runs_today
                .push((next.format("%H:%M").to_string(), name));
        }
    }
    Ok(())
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
            db.automation_notice(&id, JAKE, &said)?;
        }
        match next(&zone, it.first_local, it.repeat, local, now) {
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

/// The next time after `now`, which the person's clock shows as `local`. A time the clock skips
/// in spring is an hour later; one it shows twice in autumn is the first that is still ahead.
fn next<Z: chrono::TimeZone>(
    zone: &Z,
    first: NaiveDateTime,
    repeat: Repeat,
    local: NaiveDateTime,
    now: DateTime<Utc>,
) -> Option<DateTime<Utc>> {
    let on = |at: NaiveDateTime| {
        let found = match zone.from_local_datetime(&at) {
            LocalResult::None => zone.from_local_datetime(&(at + chrono::Duration::hours(1))),
            found => found,
        };
        let ahead = |at: &DateTime<Utc>| *at > now;
        let [a, b] = [found.clone().earliest(), found.latest()];
        let mut both = [a, b].into_iter().flatten().map(|at| at.to_utc());
        both.find(ahead)
    };
    let due = next_due(first, repeat, local)?;
    on(due).or_else(|| on(next_due(first, repeat, due)?))
}

fn spoken(at: NaiveDateTime) -> String {
    at.format("%A, %-d %B %Y at %H:%M").to_string()
}

fn line(it: &Reminder, zone: Zone) -> String {
    let mut out = format!(
        "{}: {}",
        spoken(it.due_at.with_timezone(&zone).naive_local()),
        it.text
    );
    if it.repeat != Repeat::Never {
        let _ = write!(out, " ({})", it.repeat);
    }
    if it.act {
        out.push_str(" [you do this]");
    }
    out
}

/// A time as an agent writes it.
pub(super) fn time(at: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(&at.replace('T', " "), "%Y-%m-%d %H:%M").ok()
}

/// `noyce_jake remind`.
pub(super) fn add(db: &Database, args: &Value) -> Result<String, String> {
    let what = word(args, "text").ok_or("Pass text: what to remind them of, or what to do.")?;
    let zone = db.zone().map_err(text)?;
    let now = zone.now();
    let local = now.naive_local();
    let repeat = match word(args, "repeat") {
        Some(it) => Repeat::parse(it).ok_or("repeat is daily, weekdays, weekly, monthly, like every 2 hours (5 minutes at least) or like mon,thu.")?,
        None => Repeat::Never,
    };
    let after = |minutes: u64| {
        let minutes = chrono::Duration::try_minutes(i64::try_from(minutes).ok()?)?;
        now.checked_add_signed(minutes)
    };
    let first = match (args["in_minutes"].as_u64(), word(args, "at")) {
        (Some(minutes), _) => after(minutes).ok_or("That is too far away.")?.naive_local(),
        (None, Some(at)) => time(at).ok_or("Pass at as their local time: YYYY-MM-DD HH:MM.")?,
        (None, None) => return Err("Pass at, or in_minutes. Ask them when.".to_owned()),
    };
    // Counted in real minutes, also over a change of the clock.
    let due = match args["in_minutes"].as_u64().and_then(after) {
        Some(at) => Some(at.to_utc()),
        None => next(&zone, first, repeat, local, now.to_utc()),
    };
    let mut it = Reminder {
        id: 0,
        text: redact_chat_content(what),
        first_local: first,
        repeat,
        act: args["act"] == true,
        due_at: due.ok_or("That time has passed. Ask them when.")?,
    };
    if db.jake_reminders().map_err(text)?.len() >= MOST {
        return Err("There are too many reminders. Cancel some first.".to_owned());
    }
    it.id = db.jake_save_reminder(&it, now.to_utc()).map_err(text)?;
    Ok(format!("Set. {}", line(&it, zone)))
}

/// `noyce_jake reminders`.
pub(super) fn list(db: &Database) -> Result<String, String> {
    let zone = db.zone().map_err(text)?;
    let all: Vec<String> = db
        .jake_reminders()
        .map_err(text)?
        .iter()
        .map(|it| line(it, zone))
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
    let zone = db.zone().map_err(text)?;
    let it = one(db.jake_reminders().map_err(text)?, wanted, |it| &it.text)?;
    db.jake_remove_reminder(it.id).map_err(text)?;
    Ok(format!("Cancelled: {}", line(&it, zone)))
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
    fn he_says_good_morning_once_and_only_when_asked_to() {
        let db = Database::open_in_memory().unwrap();
        let greet = |now: &str| super::greet(&db, &at(now), Desk::default()).unwrap();
        assert!(
            !greet("2026-12-23T08:30:00+05:00"),
            "off until they turn it on"
        );
        let mut settings = db.jake_settings().unwrap();
        settings.morning_at = Some("08:30".parse().unwrap());
        db.jake_set_settings(&settings).unwrap();
        set(
            &db,
            "Call the bank",
            "2026-12-23T15:00:00+05:00",
            Repeat::Never,
            false,
        );
        set(
            &db,
            "Tomorrow",
            "2026-12-24T15:00:00+05:00",
            Repeat::Never,
            false,
        );
        assert!(!greet("2026-12-23T08:29:00+05:00"));
        assert!(greet("2026-12-23T08:30:10+05:00"));
        assert!(!greet("2026-12-23T08:31:00+05:00"), "once a day");
        let greeted = |now: &str| super::greeted(&db, &at(now)).unwrap();
        assert!(greeted("2026-12-23T08:31:00+05:00"));
        assert!(
            !greeted("2026-12-23T09:31:00+05:00"),
            "an hour later it is just a day"
        );
        assert!(!greet("2026-12-24T11:31:00+05:00"), "the morning is over");
        assert!(
            greet("2026-12-25T11:00:00+05:00"),
            "the computer was asleep"
        );
        let said = db.jake_messages(DateTime::UNIX_EPOCH).unwrap();
        assert_eq!(said[0].text, "Good morning.\n\n15:00: Call the bank");
        let told = db.claim_automation_notices().unwrap();
        assert_eq!(told[0].message, "Good morning.\n15:00: Call the bank");
        assert!(
            db.jake_unanswered().unwrap().is_empty(),
            "no agent reads it"
        );
    }

    /// What ran on its own overnight, what is stuck, and what runs today. His own runs are tasks.
    #[test]
    fn his_good_morning_tells_how_the_automations_went() {
        let db = Database::open_in_memory().unwrap();
        let mut settings = db.jake_settings().unwrap();
        settings.morning_at = Some("08:30".parse().unwrap());
        db.jake_set_settings(&settings).unwrap();
        let run = |name: &str, source: &str, status: &str, at: &str, needs: Option<&str>| {
            json!({
                "id": format!("{name}-{at}"), "source": source, "source_id": "s", "event_key": name,
                "name": name, "repo": "/r", "agent": "codex", "prompt": "p", "budget_usd": null,
                "session_id": name, "approval_id": null, "status": status, "created_at": at,
                "updated_at": at, "error": null, "saw_busy": false, "needs_you": needs,
                "finished_at": needs.is_none().then_some(at),
            })
        };
        let night = "2026-12-22T22:00:00Z";
        let runs = json!([
            run("Links", "job", "completed", "2026-12-20T22:00:00Z", None),
            run(
                "Dependencies",
                "job",
                "completed",
                "2026-12-22T20:00:00Z",
                None
            ),
            run("Dependencies", "job", "completed", night, None),
            run("Tests", "job", "failed", night, None),
            run(
                "Triage",
                "bot",
                "running",
                night,
                Some("May I run npm test?")
            ),
            run("NOY-1", "jake", "completed", night, None),
            run(
                "Approve me",
                "job",
                "awaiting_approval",
                night,
                Some("Start it?")
            ),
        ]);
        db.conn_execute_pref("automation_runs", &runs.to_string())
            .unwrap();
        let job = |name: &str, repeat: &str, next: &str, paused: bool, skip: Value| {
            json!({
                "id": name, "name": name, "repo": "/r", "trigger_kind": "interval",
                "interval_minutes": 60, "timezone_offset_minutes": 0, "prompt": "p",
                "paused": paused, "cancelled": false, "requires_approval": false,
                "next_run_at": next, "last_run_at": null, "last_run_key": null, "repeat": repeat,
                "time_of_day": "09:00", "last_skip": skip,
            })
        };
        let today = "2026-12-23T04:00:00Z";
        let missed = json!({"at": night, "reason": "could_not_start", "detail": "No folder"});
        let jobs = json!([
            job("Report", "daily", today, false, Value::Null),
            job("Paused", "daily", today, true, Value::Null),
            job("Hourly", "interval", today, false, Value::Null),
            job("Backup", "daily", "2026-12-23T22:00:00Z", false, missed),
        ]);
        db.conn_execute_pref("automation_jobs", &jobs.to_string())
            .unwrap();
        assert!(greet(&db, &at("2026-12-23T08:30:10+05:00"), Desk::default()).unwrap());
        assert_eq!(
            db.jake_messages(DateTime::UNIX_EPOCH).unwrap()[0].text,
            "Good morning.\n\n1 run failed:\n- Tests\n\n\
             Automations waiting for you: Triage, Approve me.\n\nDid not start: Backup.\n\n\
             Ran since yesterday: Dependencies.\n\n09:00: Report runs"
        );

        settings.morning_without = vec![MorningPart::Automations];
        db.jake_set_settings(&settings).unwrap();
        assert!(greet(&db, &at("2026-12-24T08:30:10+05:00"), Desk::default()).unwrap());
        assert_eq!(
            db.jake_messages(DateTime::UNIX_EPOCH).unwrap()[1].text,
            "Good morning. Nothing is waiting for you."
        );
    }

    /// Jake moves to a server whose clock shows UTC. For the person it is 8:30 when it is 8:30.
    #[test]
    fn on_a_computer_with_another_clock_it_is_still_the_persons_time() {
        let db = Database::open_in_memory().unwrap();
        let mut settings = db.jake_settings().unwrap();
        settings.met = true;
        settings.morning_at = Some("08:30".parse().unwrap());
        db.jake_set_settings(&settings).unwrap();
        db.jake_told_zone("Asia/Karachi", true).unwrap();
        let zone = db.zone().unwrap();
        let there = |utc: &str| utc.parse::<DateTime<Utc>>().unwrap().with_timezone(&zone);
        let greet = |utc: &str| super::greet(&db, &there(utc), Desk::default()).unwrap();
        assert!(!greet("2026-12-26T03:29:00Z"));
        assert!(greet("2026-12-26T03:30:10Z"), "half past eight for them");
        // "Tomorrow at 8:30", every day.
        let day = zone.now().date_naive() + chrono::Duration::days(1);
        let asked = json!({"text": "Pill", "at": format!("{day} 08:30"), "repeat": "daily"});
        let said = add(&db, &asked).unwrap();
        assert!(said.contains("at 08:30: Pill (daily)"), "{said}");
        let due = db.jake_reminders().unwrap()[0].due_at;
        assert_eq!(due.to_rfc3339(), format!("{day}T03:30:00+00:00"));
        assert!(ring(&db, due.with_timezone(&zone)).unwrap().0);
        let next = db.jake_reminders().unwrap()[0].due_at;
        assert_eq!(next - due, chrono::Duration::days(1));
        assert!(list(&db).unwrap().contains("at 08:30: Pill"));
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
            Repeat::parse("weekdays").unwrap(),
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

    /// UTC+1, and UTC+2 between 28 March and 31 October 2027, each time at 01:00 UTC.
    #[derive(Clone)]
    struct Summer;

    impl chrono::TimeZone for Summer {
        type Offset = FixedOffset;
        fn from_offset(_: &FixedOffset) -> Self {
            Self
        }
        fn offset_from_local_date(&self, _: &chrono::NaiveDate) -> LocalResult<FixedOffset> {
            LocalResult::None
        }
        fn offset_from_local_datetime(&self, at: &NaiveDateTime) -> LocalResult<FixedOffset> {
            let hours = [2, 1].map(|it| FixedOffset::east_opt(it * 3600).unwrap());
            let fits = |it: &&FixedOffset| self.offset_from_utc_datetime(&(*at - **it)) == **it;
            match hours.iter().filter(fits).collect::<Vec<_>>()[..] {
                [one] => LocalResult::Single(*one),
                [one, two] => LocalResult::Ambiguous(*one, *two),
                _ => LocalResult::None,
            }
        }
        fn offset_from_utc_date(&self, at: &chrono::NaiveDate) -> FixedOffset {
            self.offset_from_utc_datetime(&at.and_hms_opt(12, 0, 0).unwrap())
        }
        fn offset_from_utc_datetime(&self, at: &NaiveDateTime) -> FixedOffset {
            let change = |month, day| {
                let day = chrono::NaiveDate::from_ymd_opt(2027, month, day).unwrap();
                day.and_hms_opt(1, 0, 0).unwrap()
            };
            let summer = (change(3, 28)..change(10, 31)).contains(at);
            FixedOffset::east_opt(if summer { 7200 } else { 3600 }).unwrap()
        }
    }

    #[test]
    fn a_change_of_the_clock_neither_loses_nor_repeats_it() {
        let due = |first: &str, now: &str| {
            let first = NaiveDateTime::parse_from_str(first, "%Y-%m-%d %H:%M").unwrap();
            let now = at(now).to_utc();
            let local = now.with_timezone(&Summer).naive_local();
            next(&Summer, first, Repeat::Days(1), local, now).unwrap()
        };
        let is = |time: &str| at(time).to_utc();
        // The night has 02:45 twice: the first, the second when that is over, then the next day.
        let first = "2027-10-01 02:45";
        assert_eq!(
            due(first, "2027-10-31T02:30:00+02:00"),
            is("2027-10-31T02:45:00+02:00")
        );
        assert_eq!(
            due(first, "2027-10-31T02:30:00+01:00"),
            is("2027-10-31T02:45:00+01:00")
        );
        assert_eq!(
            due(first, "2027-10-31T02:45:00+02:00"),
            is("2027-11-01T02:45:00+01:00")
        );
        // In spring there is no 02:45 that night.
        let spring = due("2027-03-01 02:45", "2027-03-27T12:00:00+01:00");
        assert_eq!(spring, is("2027-03-28T03:45:00+02:00"));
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
            json!({"text": "x", "in_minutes": 5, "repeat": "sometimes"}),
            json!({"text": "x", "in_minutes": u64::MAX}),
        ] {
            assert!(set(wrong.clone()).is_err(), "{wrong}");
        }
        assert_eq!(list(&db).unwrap().lines().count(), 2);
        assert!(cancel(&db, &json!({"text": "TEA"})).is_ok());
        assert!(!list(&db).unwrap().contains("tea"));
    }
}

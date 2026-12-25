//! The person's calendars: a private link (read only) or CalDAV.

use super::accounts::{self, Account, Calendar};
use calcard::common::timezone::Tz;
use calcard::icalendar::dates::TimeOrDelta;
use calcard::icalendar::{
    ICalendar, ICalendarComponent, ICalendarComponentType as Kind, ICalendarEntry,
    ICalendarParameterName, ICalendarProperty as Property, ICalendarStatus, ICalendarTransparency,
};
use chrono::{DateTime, Duration, NaiveDateTime, NaiveTime, TimeZone as _, Utc};
use noyce_core::jake::DayEvent;
use noyce_store::Zone;
use reqwest::{Client, Method, RequestBuilder, Response, StatusCode};
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::sync::{LazyLock, Mutex as StdMutex, PoisonError};
use std::time::Instant;

/// Largest calendar read.
const MAX_BYTES: usize = 20 * 1024 * 1024;
/// Most times one repeating event is followed: an hourly one for twenty years.
const MAX_REPEATS: usize = 200_000;
/// How long a calendar link is not read again.
const FRESH: std::time::Duration = std::time::Duration::from_secs(5 * 60);

/// Where an event is, so it can be changed.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct Place {
    pub(super) account: String,
    /// The calendar's address; empty for a link.
    pub(super) calendar: String,
    /// The event's own address there.
    pub(super) href: String,
    pub(super) etag: String,
}

#[derive(Debug, Clone)]
pub(super) struct Found {
    pub(super) event: DayEvent,
    pub(super) place: Place,
    pub(super) calendar: String,
    pub(super) writable: bool,
}

/// `follows` is off where the password goes along: whoever is sent on to would get it too.
fn client(url: &str, follows: bool) -> Result<Client, String> {
    let parsed = reqwest::Url::parse(url).map_err(|_| "That is no address.".to_owned())?;
    let here = parsed.host_str().is_some_and(accounts::is_here);
    if parsed.scheme() != "https" && !(here && parsed.scheme() == "http") {
        return Err("The address has to start with https://.".to_owned());
    }
    Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .user_agent("noyce")
        .https_only(!here)
        .redirect(if follows {
            reqwest::redirect::Policy::limited(5)
        } else {
            reqwest::redirect::Policy::none()
        })
        .build()
        .map_err(|_| "Noyce could not open a connection.".to_owned())
}

const SILENT: &str = "The server did not answer.";

async fn body(mut response: Response) -> Result<String, String> {
    let mut all = Vec::new();
    loop {
        match response.chunk().await {
            Ok(Some(part)) if all.len() + part.len() <= MAX_BYTES => all.extend_from_slice(&part),
            Ok(None) => return Ok(String::from_utf8_lossy(&all).into_owned()),
            Ok(Some(_)) => return Err("That calendar is too large.".to_owned()),
            Err(_) => return Err("The server stopped in the middle.".to_owned()),
        }
    }
}

async fn send(request: RequestBuilder) -> Result<Response, String> {
    // An error of reqwest names the address, and a private link is a secret.
    let sent = request.send().await;
    checked(sent.map_err(|_| SILENT.to_owned())?)
}

fn checked(response: Response) -> Result<Response, String> {
    match response.status() {
        it if it.is_success() => Ok(response),
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
            Err("The server did not accept the sign-in. Most need an app password.".to_owned())
        }
        StatusCode::PRECONDITION_FAILED => {
            Err("The event was changed somewhere else meanwhile. Look at it again.".to_owned())
        }
        StatusCode::NOT_FOUND | StatusCode::GONE => Err("It is not there any more.".to_owned()),
        it => Err(format!("The server answered with {}.", it.as_u16())),
    }
}

/// Reads a calendar link.
pub(super) async fn read_link(link: &str) -> Result<String, String> {
    let text = body(send(client(link, true)?.get(link)).await?).await?;
    if !text
        .trim_start_matches('\u{feff}')
        .trim_start()
        .starts_with("BEGIN:VCALENDAR")
    {
        return Err(
            "That is no calendar link. Copy the address that ends in .ics from your calendar's settings."
                .to_owned(),
        );
    }
    Ok(text)
}

fn method(name: &'static str) -> Method {
    Method::from_bytes(name.as_bytes()).unwrap_or(Method::GET)
}

async fn propfind(
    client: &Client,
    account: &Account,
    password: &str,
    url: &str,
    depth: &str,
    props: &str,
) -> Result<(String, String), String> {
    let ask = format!(
        r#"<?xml version="1.0" encoding="utf-8"?><d:propfind xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:prop>{props}</d:prop></d:propfind>"#
    );
    let mut at = url.to_owned();
    for _ in 0..5 {
        let request = client
            .request(method("PROPFIND"), &at)
            .basic_auth(&account.user, Some(password))
            .header("Depth", depth)
            .header("Content-Type", "application/xml; charset=utf-8")
            .body(ask.clone());
        let sent = request.send().await;
        let response = sent.map_err(|_| SILENT.to_owned())?;
        let on = response.headers().get("location");
        match on.and_then(|it| it.to_str().ok()) {
            Some(on) if response.status().is_redirection() => at = join(&at, on)?,
            _ => return Ok((at, body(checked(response)?).await?)),
        }
    }
    Err("The server sends in circles.".to_owned())
}

type Node<'a> = roxmltree::Node<'a, 'a>;

fn all<'a>(node: Node<'a>, name: &'static str) -> impl Iterator<Item = Node<'a>> {
    node.descendants()
        .filter(move |it| it.is_element() && it.tag_name().name() == name)
}

fn text_of(node: Node<'_>, name: &'static str) -> Option<String> {
    let found = all(node, name).next()?;
    let text: String = found
        .descendants()
        .filter(Node::is_text)
        .filter_map(|it| it.text())
        .collect();
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// An address the server names. The password goes there, so it has to be the server the person
/// named; only Apple keeps each person's calendars on a server of its own.
pub(super) fn join(at: &str, href: &str) -> Result<String, String> {
    let no = || "The server gave an address Noyce does not follow.".to_owned();
    let base = reqwest::Url::parse(at).map_err(|_| no())?;
    let url = base.join(href.trim()).map_err(|_| no())?;
    let apple = |it: &reqwest::Url| {
        let host = it.host_str().unwrap_or_default();
        it.scheme() == "https" && it.port().is_none() && host.ends_with(".icloud.com")
    };
    if url.origin() == base.origin() || (apple(&url) && apple(&base)) {
        return Ok(url.into());
    }
    Err(match url.host_str() {
        Some(host) if url.scheme() == "https" => format!(
            "The server sends on to {host}. If that is right, connect it with https://{host} as the calendar server."
        ),
        _ => no(),
    })
}

/// Finds the calendars of an account.
pub(super) async fn discover(account: &Account, password: &str) -> Result<Vec<Calendar>, String> {
    let client = client(&account.caldav, false)?;
    let who = "<d:current-user-principal/>";
    let known = join(&account.caldav, "/.well-known/caldav")?;
    let mut principal = None;
    let mut why = String::new();
    for start in [account.caldav.clone(), known] {
        match propfind(&client, account, password, &start, "0", who).await {
            Ok((at, xml)) => {
                let doc = parse(&xml)?;
                if let Some(it) = text_of(doc.root_element(), "current-user-principal") {
                    principal = Some(join(&at, &it)?);
                    break;
                }
            }
            Err(error) => why = error,
        }
    }
    let principal = principal.ok_or(if why.is_empty() {
        "There is no calendar at that address.".to_owned()
    } else {
        why
    })?;
    let home = "<c:calendar-home-set/>";
    let (at, xml) = propfind(&client, account, password, &principal, "0", home).await?;
    let home = text_of(parse(&xml)?.root_element(), "calendar-home-set");
    let home = join(&at, &home.ok_or("The server names no calendars.")?)?;
    let props = "<d:resourcetype/><d:displayname/><d:current-user-privilege-set/><c:supported-calendar-component-set/>";
    let (at, xml) = propfind(&client, account, password, &home, "1", props).await?;
    let doc = parse(&xml)?;
    let mut found = Vec::new();
    for it in all(doc.root_element(), "response") {
        let is_calendar = all(it, "resourcetype").any(|it| all(it, "calendar").next().is_some());
        let mut parts = all(it, "comp")
            .filter_map(|it| it.attribute("name"))
            .peekable();
        let events = parts.peek().is_none() || parts.any(|it| it == "VEVENT");
        let Some(href) = text_of(it, "href").filter(|_| is_calendar && events) else {
            continue;
        };
        let mut may = all(it, "privilege").peekable();
        let writes = |it: Node<'_>| {
            let names = ["all", "write", "write-content", "bind"];
            it.children()
                .any(|it| names.contains(&it.tag_name().name()))
        };
        found.push(Calendar {
            name: text_of(it, "displayname").unwrap_or_else(|| "Calendar".to_owned()),
            url: join(&at, &href)?,
            writable: may.peek().is_none() || may.any(writes),
        });
    }
    if found.is_empty() {
        return Err("There is no calendar in that account.".to_owned());
    }
    Ok(found)
}

fn parse(xml: &str) -> Result<roxmltree::Document<'_>, String> {
    roxmltree::Document::parse(xml)
        .map_err(|_| "The server's answer is no calendar answer.".to_owned())
}

/// The events of all accounts that touch the time between, in order, and what could not be read.
pub(super) async fn events(
    accounts: &[Account],
    from: NaiveDateTime,
    to: NaiveDateTime,
    zone: Zone,
) -> (Vec<Found>, Vec<String>) {
    let asked = accounts.iter().filter(|it| !it.calendars.is_empty());
    let asked = asked.map(|it| async move {
        let read = async {
            let secret = accounts::secret(&it.id).await?;
            events_of(it, &secret, from, to, zone).await
        };
        read.await.map_err(|why| format!("{}: {why}", it.user))
    });
    let mut found = Vec::new();
    let mut failed = Vec::new();
    for answer in futures_util::future::join_all(asked).await {
        match answer {
            Ok(events) => found.extend(events),
            Err(why) => failed.push(why),
        }
    }
    found.sort_by(|a, b| (a.event.start, &a.event.title).cmp(&(b.event.start, &b.event.title)));
    (found, failed)
}

/// Calendar links read lately.
type Links = StdMutex<HashMap<String, (Instant, String)>>;
static LINKS: LazyLock<Links> = LazyLock::new(StdMutex::default);

pub(super) async fn events_of(
    account: &Account,
    secret: &str,
    from: NaiveDateTime,
    to: NaiveDateTime,
    zone: Zone,
) -> Result<Vec<Found>, String> {
    let mut out = Vec::new();
    for calendar in &account.calendars {
        let mut texts = Vec::new();
        if calendar.url.is_empty() {
            let kept = {
                let mut links = LINKS.lock().unwrap_or_else(PoisonError::into_inner);
                links.retain(|_, it| it.0.elapsed() < FRESH);
                links.get(secret).map(|it| it.1.clone())
            };
            let text = match kept {
                Some(text) => text,
                None => {
                    let text = read_link(secret).await?;
                    let mut links = LINKS.lock().unwrap_or_else(PoisonError::into_inner);
                    links.insert(secret.to_owned(), (Instant::now(), text.clone()));
                    text
                }
            };
            texts.push((text, Place::default()));
        } else {
            texts = report(account, secret, calendar, from, to, zone).await?;
        }
        let (name, writable) = (calendar.name.clone(), calendar.writable);
        let (user, id) = (account.user.clone(), account.id.clone());
        let read =
            tokio::task::spawn_blocking(move || {
                let mut found = Vec::new();
                for (text, place) in texts {
                    let place = Place {
                        account: id.clone(),
                        ..place
                    };
                    found.extend(read_events(&text, &user, from, to, zone).into_iter().map(
                        |event| Found {
                            event,
                            place: place.clone(),
                            calendar: name.clone(),
                            writable,
                        },
                    ));
                }
                found
            });
        out.extend(read.await.map_err(|_| "That calendar could not be read.")?);
    }
    Ok(out)
}

async fn report(
    account: &Account,
    password: &str,
    calendar: &Calendar,
    from: NaiveDateTime,
    to: NaiveDateTime,
    zone: Zone,
) -> Result<Vec<(String, Place)>, String> {
    let stamp = |it: NaiveDateTime| utc(it, zone).format("%Y%m%dT%H%M%SZ").to_string();
    let ask = format!(
        r#"<?xml version="1.0" encoding="utf-8"?><c:calendar-query xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:prop><d:getetag/><c:calendar-data/></d:prop><c:filter><c:comp-filter name="VCALENDAR"><c:comp-filter name="VEVENT"><c:time-range start="{}" end="{}"/></c:comp-filter></c:comp-filter></c:filter></c:calendar-query>"#,
        stamp(from),
        stamp(to)
    );
    let request = client(&calendar.url, false)?
        .request(method("REPORT"), &calendar.url)
        .basic_auth(&account.user, Some(password))
        .header("Depth", "1")
        .header("Content-Type", "application/xml; charset=utf-8")
        .body(ask);
    let xml = body(send(request).await?).await?;
    let doc = parse(&xml)?;
    let mut found = Vec::new();
    for it in all(doc.root_element(), "response") {
        let (Some(href), Some(data)) = (text_of(it, "href"), text_of(it, "calendar-data")) else {
            continue;
        };
        let place = Place {
            account: String::new(),
            calendar: calendar.url.clone(),
            href: join(&calendar.url, &href)?,
            etag: text_of(it, "getetag").unwrap_or_default(),
        };
        found.push((data, place));
    }
    Ok(found)
}

/// The person's time as the world's.
fn utc(at: NaiveDateTime, zone: Zone) -> DateTime<Utc> {
    let local = zone.from_local_datetime(&at).earliest();
    // An hour that is skipped in spring.
    let local = local.or_else(|| {
        zone.from_local_datetime(&(at + Duration::hours(1)))
            .earliest()
    });
    local.map_or_else(|| at.and_utc(), |it| it.to_utc())
}

/// Whether the clocks show this time exactly once. Twice a year an hour is skipped or comes again.
pub(super) fn real<Z: chrono::TimeZone>(zone: &Z, at: NaiveDateTime) -> Result<(), String> {
    match zone.from_local_datetime(&at) {
        chrono::LocalResult::Single(_) => Ok(()),
        _ => Err(format!(
            "The clocks change that night, so {} is not one clear time. Take another.",
            at.format("%H:%M")
        )),
    }
}

/// The person's own time. What has no zone means the time where they are.
fn local(at: &DateTime<Tz>, zone: Zone) -> NaiveDateTime {
    if at.timezone().is_floating() {
        at.naive_local()
    } else {
        at.with_timezone(&zone).naive_local()
    }
}

/// The events in a calendar's text that touch the time between. `user` is who reads it.
pub(super) fn read_events(
    text: &str,
    user: &str,
    from: NaiveDateTime,
    to: NaiveDateTime,
    zone: Zone,
) -> Vec<DayEvent> {
    let Ok(all) = ICalendar::parse(text) else {
        return Vec::new();
    };
    // An event with its changed repeats is looked at on its own, so one that repeats without
    // end uses up nobody else's turns.
    let mut series: BTreeMap<&str, Vec<&ICalendarComponent>> = BTreeMap::new();
    let mut once: Vec<&ICalendarComponent> = Vec::new();
    for it in all
        .components
        .iter()
        .filter(|it| it.component_type == Kind::VEvent)
    {
        match it.uid().filter(|_| it.is_recurrent_or_override()) {
            Some(uid) => series.entry(uid).or_default().push(it),
            None => once.push(it),
        }
    }
    let zones = ICalendar {
        components: all
            .components
            .iter()
            .filter(|it| is_zone(it))
            .cloned()
            .collect(),
    };
    let mut out = Vec::new();
    for group in series.into_values().chain([once]) {
        out.extend(expand(&zones, &group, user, from, to, zone));
    }
    out
}

fn is_zone(it: &ICalendarComponent) -> bool {
    matches!(
        it.component_type,
        Kind::VTimezone | Kind::Standard | Kind::Daylight
    )
}

fn expand(
    zones: &ICalendar,
    group: &[&ICalendarComponent],
    user: &str,
    from: NaiveDateTime,
    to: NaiveDateTime,
    zone: Zone,
) -> Vec<DayEvent> {
    let mut one = zones.clone();
    let first = one.components.len();
    one.components.extend(group.iter().map(|it| (*it).clone()));
    let repeats = group.iter().any(|it| it.is_recurrent());
    let began = group.iter().filter_map(|it| {
        let start = it.property(&Property::Dtstart)?.values.first()?;
        start.as_partial_date_time()?.to_date_time()
    });
    let began = began.map(|it| it.date_time).min().unwrap_or(from);
    // Once a day is what most do; one that repeats more often is followed further.
    let mut limit = usize::try_from((to - began).num_days() + 2).unwrap_or(1);
    let times = loop {
        let times = one.expand_dates(Tz::Floating, limit).events;
        let there = times.len() < limit || times.iter().any(|it| local(&it.start, zone) >= to);
        if there || limit >= MAX_REPEATS {
            break times;
        }
        limit = limit.saturating_mul(8).min(MAX_REPEATS);
    };
    let mut out = Vec::new();
    for it in times {
        let Some(from_there) = one
            .components
            .get(it.comp_id as usize)
            .filter(|_| it.comp_id as usize >= first)
        else {
            continue;
        };
        let start = local(&it.start, zone);
        let end = match &it.end {
            TimeOrDelta::Time(at) => local(at, zone),
            TimeOrDelta::Delta(long) => local(&(it.start + *long), zone),
        };
        let day = from_there.property(&Property::Dtstart);
        let all_day = day
            .and_then(|it| it.values.first()?.as_partial_date_time())
            .is_some_and(|it| !it.has_time());
        let end = match all_day {
            true if end <= start => start + Duration::days(1),
            _ => end.max(start),
        };
        if start >= to || (end <= from && !(start == end && start >= from)) {
            continue;
        }
        if let Some(event) = event_of(from_there, user, (start, end, all_day), repeats) {
            out.push(event);
        }
    }
    out
}

fn words(it: &ICalendarComponent, name: &Property) -> String {
    let found = it
        .property(name)
        .and_then(|it| it.values.first()?.as_text());
    let found = found.unwrap_or_default();
    found.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn event_of(
    it: &ICalendarComponent,
    user: &str,
    (start, end, all_day): (NaiveDateTime, NaiveDateTime, bool),
    repeats: bool,
) -> Option<DayEvent> {
    if it.status() == Some(&ICalendarStatus::Cancelled) {
        return None;
    }
    let mut guests = Vec::new();
    for guest in it.properties(&Property::Attendee) {
        let Some(address) = guest.calendar_address() else {
            continue;
        };
        if !address.eq_ignore_ascii_case(user) {
            guests.push(address.to_owned());
        } else if guest
            .parameter(&ICalendarParameterName::Partstat)
            .and_then(|it| it.as_text())
            .is_some_and(|it| it.eq_ignore_ascii_case("declined"))
        {
            return None;
        }
    }
    let title = words(it, &Property::Summary);
    Some(DayEvent {
        title: if title.is_empty() {
            "Busy".to_owned()
        } else {
            title
        },
        start,
        end,
        all_day,
        place: words(it, &Property::Location),
        guests,
        repeats,
        busy: it.transparency() != Some(&ICalendarTransparency::Transparent),
    })
}

/// Text in a calendar, as its rules want it.
fn escaped(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '\\' | ';' | ',' => out.extend(['\\', c]),
            '\n' => out.push_str("\\n"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

fn stamps(event: &DayEvent, zone: Zone) -> (String, String) {
    if event.all_day {
        let day = |it: NaiveDateTime| format!(";VALUE=DATE:{}", it.format("%Y%m%d"));
        return (day(event.start), day(event.end));
    }
    let time = |it| format!(":{}", utc(it, zone).format("%Y%m%dT%H%M%SZ"));
    (time(event.start), time(event.end))
}

/// A new event as a calendar takes it.
fn new_text(event: &DayEvent, uid: &str, user: &str, zone: Zone) -> String {
    let (start, end) = stamps(event, zone);
    let now = Utc::now().format("%Y%m%dT%H%M%SZ");
    let mut lines = vec![
        "BEGIN:VCALENDAR".to_owned(),
        "VERSION:2.0".to_owned(),
        "PRODID:-//Noyce//Jake//EN".to_owned(),
        "BEGIN:VEVENT".to_owned(),
        format!("UID:{uid}"),
        format!("DTSTAMP:{now}"),
        format!("DTSTART{start}"),
        format!("DTEND{end}"),
        format!("SUMMARY:{}", escaped(&event.title)),
    ];
    if !event.place.is_empty() {
        lines.push(format!("LOCATION:{}", escaped(&event.place)));
    }
    if !event.guests.is_empty() {
        // The server writes to them.
        lines.push(format!("ORGANIZER:mailto:{user}"));
        lines.push(format!("ATTENDEE;PARTSTAT=ACCEPTED:mailto:{user}"));
        let ask = |it: &String| format!("ATTENDEE;PARTSTAT=NEEDS-ACTION;RSVP=TRUE:mailto:{it}");
        lines.extend(event.guests.iter().map(ask));
    }
    lines.extend(["END:VEVENT".to_owned(), "END:VCALENDAR".to_owned()]);
    lines.iter().fold(String::new(), |mut all, line| {
        fold(line, &mut all);
        all
    })
}

/// A line of at most 75 bytes; the rest goes on in the next, after a space.
fn fold(line: &str, out: &mut String) {
    let mut used = 0;
    for c in line.chars() {
        if used + c.len_utf8() > 74 {
            out.push_str("\r\n ");
            used = 1;
        }
        out.push(c);
        used += c.len_utf8();
    }
    out.push_str("\r\n");
}

/// The text of an event with another time, name or place. The rest of it stays.
fn changed_text(text: &str, event: &DayEvent, zone: Zone) -> Result<String, String> {
    let mut all = ICalendar::parse(text)
        .map_err(|_| "Noyce cannot read that event, so it leaves it alone.".to_owned())?;
    let mut events = all
        .components
        .iter_mut()
        .filter(|it| it.component_type == Kind::VEvent);
    let (Some(it), None) = (events.next(), events.next()) else {
        return Err(REPEATS.to_owned());
    };
    if it.is_recurrent_or_override() {
        return Err(REPEATS.to_owned());
    }
    // What is new, read the way a calendar would.
    let new = ICalendar::parse(new_text(event, "x", "", zone)).map_err(|_| "That is no event.")?;
    let new = new
        .components
        .into_iter()
        .find(|it| it.component_type == Kind::VEvent);
    let new = new.ok_or("That is no event.")?;
    let ours = [
        Property::Dtstart,
        Property::Dtend,
        Property::Duration,
        Property::Summary,
        Property::Location,
        Property::Dtstamp,
    ];
    let version = it.property(&Property::Sequence);
    let version = version
        .and_then(|it| it.values.first()?.as_integer())
        .unwrap_or(0);
    it.entries
        .retain(|it| !ours.contains(&it.name) && it.name != Property::Sequence);
    let mut entries: Vec<ICalendarEntry> = new.entries;
    entries.retain(|it| ours.contains(&it.name));
    it.entries.extend(entries);
    it.add_sequence(version + 1);
    Ok(all.to_string())
}

pub(super) const REPEATS: &str =
    "That event repeats. Change it in your calendar app, so it is clear which of them you mean.";

pub(super) const NO_VERSION: &str = "That calendar does not say whether an event was changed meanwhile. Change it in your calendar app.";

/// Does what the person said yes to. `place` is where the event is, or the calendar for a new
/// one. `id` is the same when it is tried again, so an event is never there twice.
pub(super) async fn put(
    account: &Account,
    password: &str,
    place: &Place,
    what: noyce_core::jake::EventDo,
    event: &DayEvent,
    id: &str,
    zone: Zone,
) -> Result<(), String> {
    use noyce_core::jake::EventDo;
    if what != EventDo::Add && place.etag.is_empty() {
        return Err(NO_VERSION.to_owned());
    }
    let client = client(&place.calendar, false)?;
    let auth = |it: RequestBuilder| it.basic_auth(&account.user, Some(password));
    let calendar = "text/calendar; charset=utf-8";
    match what {
        EventDo::Add => {
            let mut url = place.calendar.trim_end_matches('/').to_owned();
            let _ = write!(url, "/{id}.ics");
            let put = auth(client.put(&url))
                .header("If-None-Match", "*")
                .header("Content-Type", calendar)
                .body(new_text(event, id, &account.user, zone));
            match put.send().await {
                Ok(it) if it.status() == StatusCode::PRECONDITION_FAILED => {
                    let there = body(send(auth(client.get(&url))).await?).await?;
                    let there = read_events(&there, &account.user, event.start, event.end, zone);
                    let same = |it: &DayEvent| {
                        (&it.title, it.start, it.end) == (&event.title, event.start, event.end)
                    };
                    // It got there the last time.
                    match there.iter().any(same) {
                        true => Ok(()),
                        false => Err("An earlier try is in the calendar already, as it was worded then. Change it there.".to_owned()),
                    }
                }
                Ok(it) if it.status().is_success() => Ok(()),
                Ok(it) => Err(format!(
                    "The server answered with {}.",
                    it.status().as_u16()
                )),
                Err(_) => Err(SILENT.to_owned()),
            }
        }
        EventDo::Change => {
            let now = send(auth(client.get(&place.href))).await?;
            let text = changed_text(&body(now).await?, event, zone)?;
            let put = auth(client.put(&place.href)).header("Content-Type", calendar);
            send(put.header("If-Match", &place.etag).body(text))
                .await
                .map(|_| ())
        }
        EventDo::Remove => {
            let gone = auth(client.delete(&place.href)).header("If-Match", &place.etag);
            send(gone).await.map(|_| ())
        }
    }
}

/// The start of a day.
pub(super) fn midnight(day: chrono::NaiveDate) -> NaiveDateTime {
    day.and_time(NaiveTime::MIN)
}

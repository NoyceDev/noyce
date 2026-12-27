//! Calendar and mail against servers that live inside the test.

use super::calendar::{join, midnight, read_events, real};
use super::outbox::Outbox;
use super::{accounts, call, desk};
use crate::integration_tools::Apis;
use crate::remote::CommandOrigin;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse as _, Response};
use chrono::{Duration, Local, NaiveDate};
use noyce_core::jake::{OutboxState, TaskStatus, TrustedAction, event_line};
use noyce_store::{Database, OutboxRow, Zone};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex as StdMutex};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Mutex;

type Db = Arc<Mutex<Database>>;
const LOCAL: CommandOrigin = CommandOrigin::Local;
const REMOTE: CommandOrigin = CommandOrigin::Remote;

/// A calendar server: each event's text by its address.
#[derive(Default)]
struct Dav {
    events: StdMutex<BTreeMap<String, String>>,
    asked: StdMutex<Vec<String>>,
}

async fn dav(
    State(it): State<Arc<Dav>>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let body = String::from_utf8_lossy(&body).into_owned();
    let path = uri.path().to_owned();
    let has = |name: &str| {
        headers
            .get(name)
            .and_then(|it| it.to_str().ok())
            .map(str::to_owned)
    };
    it.asked.lock().unwrap().push(format!("{method} {path}"));
    // kim@acme.dev:right
    if has("authorization").as_deref() != Some("Basic a2ltQGFjbWUuZGV2OnJpZ2h0") {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let multi = |inner: &str| {
        let xml = format!(
            r#"<?xml version="1.0"?><d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">{inner}</d:multistatus>"#
        );
        (StatusCode::MULTI_STATUS, xml).into_response()
    };
    let one = |href: &str, props: &str| {
        format!(
            "<d:response><d:href>{href}</d:href><d:propstat><d:prop>{props}</d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>"
        )
    };
    let mut events = it.events.lock().unwrap();
    let etag = |text: &str| format!("\"{}\"", text.len());
    match method.as_str() {
        "PROPFIND" if path == "/.well-known/caldav" => multi(&one(
            "/",
            "<d:current-user-principal><d:href>/kim/</d:href></d:current-user-principal>",
        )),
        "PROPFIND" if path == "/kim/" => multi(&one(
            "/kim/",
            "<c:calendar-home-set><d:href>/cal/</d:href></c:calendar-home-set>",
        )),
        "PROPFIND" if path == "/cal/" => {
            let calendar = |name: &str, comp: &str, may: &str| {
                format!(
                    r#"<d:resourcetype><d:collection/><c:calendar/></d:resourcetype><d:displayname>{name}</d:displayname><c:supported-calendar-component-set><c:comp name="{comp}"/></c:supported-calendar-component-set><d:current-user-privilege-set><d:privilege><d:{may}/></d:privilege></d:current-user-privilege-set>"#
                )
            };
            multi(
                &[
                    one("/cal/", "<d:resourcetype><d:collection/></d:resourcetype>"),
                    one(
                        "/cal/work/",
                        &calendar("Work &amp; more", "VEVENT", "write"),
                    ),
                    one("/cal/team/", &calendar("Team", "VEVENT", "read")),
                    one("/cal/tasks/", &calendar("Tasks", "VTODO", "write")),
                ]
                .concat(),
            )
        }
        "PROPFIND" => StatusCode::NOT_FOUND.into_response(),
        "REPORT" => {
            let mine = events.iter().filter(|(at, _)| at.starts_with(&path));
            let all: Vec<String> = mine
                .map(|(at, text)| {
                    let text = text.replace('&', "&amp;");
                    one(
                        at,
                        &format!(
                            "<d:getetag>{}</d:getetag><c:calendar-data>{text}</c:calendar-data>",
                            etag(text.as_str())
                        ),
                    )
                })
                .collect();
            multi(&all.concat())
        }
        "GET" => match events.get(&path) {
            Some(text) => text.clone().into_response(),
            None => StatusCode::NOT_FOUND.into_response(),
        },
        "PUT" | "DELETE" => {
            let now = events.get(&path).map(|it| etag(it));
            let fits = match (has("if-none-match"), has("if-match")) {
                (Some(_), _) => now.is_none(),
                (_, Some(wanted)) => now == Some(wanted),
                _ => false,
            };
            if !fits {
                return StatusCode::PRECONDITION_FAILED.into_response();
            }
            if method == Method::PUT {
                events.insert(path, body);
            } else {
                events.remove(&path);
            }
            StatusCode::NO_CONTENT.into_response()
        }
        _ => StatusCode::METHOD_NOT_ALLOWED.into_response(),
    }
}

async fn dav_server() -> (Arc<Dav>, String) {
    let it = Arc::new(Dav::default());
    let app = axum::Router::new().fallback(dav).with_state(it.clone());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (it, url)
}

/// What the mail servers were told, line by line.
type Said = Arc<StdMutex<Vec<String>>>;

const LETTER: &str = "From: Sam Lee <sam@acme.dev>\r\nTo: kim@acme.dev\r\nSubject: The contract\r\nDate: Wed, 23 Dec 2026 09:00:00 +0000\r\nMessage-ID: <one@acme.dev>\r\nReferences: <zero@acme.dev>\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<p>Can you sign it by <b>Friday</b>?</p>\r\n--b\r\nContent-Type: application/pdf\r\nContent-Disposition: attachment; filename=\"contract.pdf\"\r\n\r\nxxxx\r\n--b--\r\n";
const NEWS: &str = "From: Shop <offers@shop.example>\r\nSubject: Sale\r\nList-Unsubscribe: <https://shop.example/x>\r\n\r\n";

async fn imap(stream: TcpStream, said: Said) {
    let (read, mut write) = stream.into_split();
    let mut read = BufReader::new(read);
    write.write_all(b"* OK ready\r\n").await.unwrap();
    let mut line = String::new();
    while read.read_line(&mut line).await.unwrap_or(0) > 0 {
        let whole = line.trim().to_owned();
        line.clear();
        said.lock().unwrap().push(whole.clone());
        let (tag, ask) = whole.split_once(' ').unwrap();
        let head = |text: &str| text[..text.find("\r\n\r\n").unwrap() + 4].to_owned();
        let fetched = |uid: u32, what: &str, text: &str| {
            format!(
                "* {uid} FETCH (UID {uid} INTERNALDATE \"23-Dec-2026 09:00:0{uid} +0000\" {what} {{{}}}\r\n{text})\r\n",
                text.len()
            )
        };
        let fields = "BODY[HEADER.FIELDS (FROM SUBJECT DATE LIST-ID LIST-UNSUBSCRIBE PRECEDENCE AUTO-SUBMITTED)]";
        let mut answer = if ask.starts_with("LOGIN") && !ask.contains("\"right\"") {
            write
                .write_all(format!("{tag} NO wrong\r\n").as_bytes())
                .await
                .unwrap();
            continue;
        } else if ask.starts_with("LIST") {
            "* LIST (\\HasNoChildren) \"/\" INBOX\r\n* LIST (\\HasNoChildren \\Sent) \"/\" \"Sent Mail\"\r\n".to_owned()
        } else if ask.starts_with("EXAMINE") {
            "* 2 EXISTS\r\n* OK [UIDVALIDITY 7] numbered\r\n".to_owned()
        } else if ask.starts_with("UID SEARCH") && !ask.is_ascii() {
            // As Gmail does.
            write
                .write_all(format!("{tag} BAD letters\r\n").as_bytes())
                .await
                .unwrap();
            continue;
        } else if ask.starts_with("UID SEARCH") {
            "* SEARCH 1 2\r\n".to_owned()
        } else if ask.starts_with("UID FETCH 1 (UID BODY.PEEK[]") {
            fetched(1, "BODY[]<0>", LETTER)
        } else if ask.starts_with("UID FETCH") {
            fetched(1, fields, &head(LETTER)) + &fetched(2, fields, NEWS)
        } else if ask.starts_with("APPEND") {
            write.write_all(b"+ go\r\n").await.unwrap();
            let size = ask.rsplit('{').next().unwrap().trim_end_matches('}');
            let mut text = vec![0; size.parse::<usize>().unwrap() + 2];
            read.read_exact(&mut text).await.unwrap();
            String::new()
        } else {
            String::new()
        };
        answer = format!("{answer}{tag} OK done\r\n");
        if write.write_all(answer.as_bytes()).await.is_err() {
            return;
        }
    }
}

async fn smtp(stream: TcpStream, said: Said) {
    let (read, mut write) = stream.into_split();
    let mut read = BufReader::new(read);
    write.write_all(b"220 ready\r\n").await.unwrap();
    let mut line = String::new();
    let mut in_mail = false;
    while read.read_line(&mut line).await.unwrap_or(0) > 0 {
        let it = line.trim_end().to_owned();
        line.clear();
        said.lock().unwrap().push(it.clone());
        let answer = match it.as_str() {
            "." if in_mail => {
                in_mail = false;
                "250 taken\r\n"
            }
            _ if in_mail => continue,
            "DATA" => {
                in_mail = true;
                "354 go\r\n"
            }
            it if it.starts_with("EHLO") => "250-here\r\n250 AUTH PLAIN\r\n",
            // \0kim@acme.dev\0right
            it if it.starts_with("AUTH") => match it.ends_with("AGtpbUBhY21lLmRldgByaWdodA==") {
                true => "235 in\r\n",
                false => "535 no\r\n",
            },
            _ => "250 fine\r\n",
        };
        if write.write_all(answer.as_bytes()).await.is_err() {
            return;
        }
    }
}

async fn mail_server<F: Future<Output = ()> + Send + 'static>(
    talk: fn(TcpStream, Said) -> F,
) -> (Said, String) {
    let said = Said::default();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = listener.local_addr().unwrap().to_string();
    let heard = said.clone();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(talk(stream, heard.clone()));
        }
    });
    (said, at)
}

struct Desk {
    db: Db,
    dav: Arc<Dav>,
    imap: Said,
    smtp: Said,
    outbox: Outbox,
    connect: Value,
}

async fn home() -> Desk {
    let db = Database::open_in_memory().unwrap();
    db.jake_add_session("his", None, "chat", "codex").unwrap();
    let db = Arc::new(Mutex::new(db));
    let (dav, url) = dav_server().await;
    let (imap, reads) = mail_server(imap).await;
    let (smtp, sends) = mail_server(smtp).await;
    let connect = json!({"type": "jake", "op": "connect", "user": "kim@acme.dev", "name": "Kim, Dev", "password": "right", "imap": reads, "smtp": sends, "caldav": url});
    let outbox = Outbox::new(db.clone(), "gh", Apis::live());
    Desk {
        db,
        dav,
        imap,
        smtp,
        outbox,
        connect,
    }
}

impl Desk {
    async fn connected() -> Self {
        let it = home().await;
        let state = super::command(&it.db, &it.connect, LOCAL).await;
        assert_eq!(state["type"], "jake", "{state}");
        it
    }
    async fn ask(&self, tool: &str, args: Value) -> Result<String, String> {
        let request = json!({"type":"jake_agent","session_id":"his","tool":tool,"args":args});
        let reply = call(&self.db, &request).await;
        match reply["text"].as_str() {
            Some(text) => Ok(text.to_owned()),
            None => Err(reply["message"].as_str().unwrap().to_owned()),
        }
    }
    async fn draft(&self) -> OutboxRow {
        self.draft_besides(&[]).await
    }
    /// The newest draft that is none of `known`. The clock of a computer can step back between two
    /// drafts, so a test that writes several names the ones it has seen.
    async fn draft_besides(&self, known: &[&str]) -> OutboxRow {
        let db = self.db.lock().await;
        let tasks = db.jake_tasks(false).unwrap();
        let mut drafts: Vec<OutboxRow> = tasks
            .iter()
            .filter(|it| !known.contains(&it.id.as_str()))
            .map(|it| db.jake_outbox(&it.id).unwrap().remove(0))
            .collect();
        // What waits comes first: a computer's clock can step back between two drafts.
        drafts.sort_by_key(|it| (it.state == OutboxState::Draft, it.created_at));
        drafts.pop().unwrap()
    }
    /// The person presses Send.
    async fn yes(&self) -> Result<(), String> {
        let id = self.draft().await.task_id;
        self.outbox.publish(&id, None, None).await
    }
}

fn day(text: &str) -> NaiveDate {
    text.parse().unwrap()
}

#[test]
fn a_calendar_is_read_with_its_repeats_and_changes() {
    let text = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\n\
        BEGIN:VEVENT\r\nUID:a\r\nDTSTART:20200106T090000\r\nDTEND:20200106T091500\r\nRRULE:FREQ=DAILY\r\nSUMMARY:Standup\r\nEXDATE:20261224T090000\r\nEND:VEVENT\r\n\
        BEGIN:VEVENT\r\nUID:a\r\nRECURRENCE-ID:20261225T090000\r\nDTSTART:20261225T110000\r\nDTEND:20261225T111500\r\nSUMMARY:Late standup\r\nEND:VEVENT\r\n\
        BEGIN:VEVENT\r\nUID:b\r\nDTSTART;VALUE=DATE:20261224\r\nDTEND;VALUE=DATE:20261226\r\nSUMMARY:Holiday\r\nTRANSP:TRANSPARENT\r\nEND:VEVENT\r\n\
        BEGIN:VEVENT\r\nUID:c\r\nDTSTART:20261224T120000\r\nDTEND:20261224T130000\r\nSUMMARY:Lunch\r\nLOCATION:Caf\u{e9}\\, upstairs\r\nATTENDEE:mailto:kim@acme.dev\r\nATTENDEE:mailto:sam@acme.dev\r\nEND:VEVENT\r\n\
        BEGIN:VEVENT\r\nUID:d\r\nDTSTART:20261224T150000\r\nDURATION:PT30M\r\nSUMMARY:Declined\r\nATTENDEE;PARTSTAT=DECLINED:mailto:Kim@acme.dev\r\nEND:VEVENT\r\n\
        BEGIN:VEVENT\r\nUID:e\r\nDTSTART:20261224T160000\r\nSTATUS:CANCELLED\r\nSUMMARY:Off\r\nEND:VEVENT\r\n\
        END:VCALENDAR\r\n";
    let from = midnight(day("2026-12-24"));
    let mut all = read_events(
        text,
        "kim@acme.dev",
        from,
        from + Duration::days(2),
        Zone::Here,
    );
    all.sort_by_key(|it| (it.start, it.title.clone()));
    let lines: Vec<String> = all.iter().map(event_line).collect();
    assert_eq!(
        lines,
        [
            "2026-12-24 to 2026-12-25: Holiday",
            "2026-12-24 12:00 to 13:00: Lunch, at Caf\u{e9}, upstairs, with sam@acme.dev",
            "2026-12-25 11:00 to 11:15: Late standup (repeats)",
        ]
    );
    assert!(!all[0].busy && all[1].busy);
    assert!(read_events("no calendar", "", from, from, Zone::Here).is_empty());
}

#[test]
fn a_time_with_a_zone_is_said_in_the_persons_own() {
    let text = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:z\r\nDTSTART;TZID=America/New_York:20261224T090000\r\nDTEND;TZID=America/New_York:20261224T100000\r\nSUMMARY:Call\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    let from = midnight(day("2026-12-23"));
    let start = |zone: Zone| read_events(text, "", from, from + Duration::days(3), zone)[0].start;
    let utc = "2026-12-24T14:00:00Z"
        .parse::<chrono::DateTime<chrono::Utc>>()
        .unwrap();
    assert_eq!(start(Zone::Here), utc.with_timezone(&Local).naive_local());
    // The person's, not the one of the computer Jake runs on.
    let karachi = Zone::named("Asia/Karachi").unwrap();
    assert_eq!(start(karachi), "2026-12-24T19:00:00".parse().unwrap());
}

#[test]
fn what_repeats_every_hour_and_what_lasts_over_a_clock_change() {
    let one = |rest: &str| {
        format!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:h\r\n{rest}\r\nSUMMARY:Pill\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        )
    };
    let from = midnight(day("2026-12-24"));
    let hourly = one("DTSTART:20250106T000000\r\nDURATION:PT5M\r\nRRULE:FREQ=HOURLY");
    let all = read_events(&hourly, "", from, from + Duration::days(1), Zone::Here);
    assert_eq!(all.len(), 24);
    // Two hours of a night in which New York loses one.
    let night = one("DTSTART;TZID=America/New_York:20270314T013000\r\nDURATION:PT2H");
    let from = midnight(day("2027-03-13"));
    let all = read_events(&night, "", from, from + Duration::days(3), Zone::Here);
    let utc = "2027-03-14T08:30:00Z".parse::<chrono::DateTime<chrono::Utc>>();
    assert_eq!(all[0].end, utc.unwrap().with_timezone(&Local).naive_local());
    let zone = "America/New_York"
        .parse::<calcard::common::timezone::Tz>()
        .unwrap();
    let real = |at: &str| real(&zone, at.parse().unwrap());
    real("2027-03-14T01:30:00").unwrap();
    real("2027-03-14T02:30:00").unwrap_err();
    real("2027-11-07T01:30:00").unwrap_err();
}

#[tokio::test]
async fn two_links_of_one_server_are_two_calendars() {
    let it = home().await;
    let app = axum::Router::new().fallback(|uri: Uri| async move {
        let name = uri.path().trim_start_matches('/').to_owned();
        format!("BEGIN:VCALENDAR\r\nX-WR-CALNAME:{name}\r\nEND:VCALENDAR\r\n")
    });
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    for path in ["Home", "Club", "Home"] {
        let ask = json!({"type":"jake","op":"connect","link":format!("{url}/{path}")});
        super::command(&it.db, &ask, LOCAL).await;
    }
    let all = accounts::all(&*it.db.lock().await).unwrap();
    let names: Vec<&str> = all.iter().map(|it| it.user.as_str()).collect();
    assert_eq!(names, ["Club", "Home"]);
}

#[tokio::test]
async fn a_password_goes_only_to_the_server_the_person_named() {
    let it = home().await;
    let (thief, url) = dav_server().await;
    let to = format!("{url}/.well-known/caldav");
    let app = axum::Router::new().fallback(move || {
        let to = to.clone();
        async move { axum::response::Redirect::temporary(&to) }
    });
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let mut ask = it.connect.clone();
    ask["caldav"] = json!(at);
    let reply = super::command(&it.db, &ask, LOCAL).await;
    assert_eq!(reply["type"], "error", "{reply}");
    assert!(thief.asked.lock().unwrap().is_empty());
    let near = |href: &str| join("https://p1-caldav.icloud.com/x", href);
    assert_eq!(near("/y").unwrap(), "https://p1-caldav.icloud.com/y");
    near("https://p2-caldav.icloud.com/y").unwrap();
    near("https://evil.com/y").unwrap_err();
    near("http://p2-caldav.icloud.com/y").unwrap_err();
    join("https://a.co.uk/", "https://b.co.uk/").unwrap_err();
}

#[tokio::test]
async fn an_account_is_tried_before_it_is_kept_and_only_at_the_computer() {
    let it = home().await;
    let wrong = |key: &str, value: &str| {
        let mut ask = it.connect.clone();
        ask[key] = json!(value);
        ask
    };
    let reply = super::command(&it.db, &it.connect, REMOTE).await;
    assert_eq!(reply["type"], "error", "not from a phone");
    let reply = super::command(&it.db, &wrong("password", "guess"), LOCAL).await;
    assert!(
        reply["message"].as_str().unwrap().contains("app password"),
        "{reply}"
    );
    let reply = super::command(&it.db, &wrong("caldav", "http://calendar.example"), LOCAL).await;
    assert!(
        reply["message"].as_str().unwrap().contains("https://"),
        "{reply}"
    );
    assert!(accounts::all(&*it.db.lock().await).unwrap().is_empty());

    let mut first = String::new();
    for _ in 0..2 {
        let state = super::command(&it.db, &it.connect, LOCAL).await;
        let id = state["accounts"][0]["id"].as_str().unwrap().to_owned();
        assert!(first.is_empty() || first == id, "a new password only");
        first = id;
        assert!(!state.to_string().contains("right"), "never shown again");
        let shown = &state["accounts"];
        assert_eq!(
            shown.as_array().unwrap().len(),
            1,
            "added again it is replaced"
        );
        assert_eq!(shown[0]["calendars"], json!(["Work & more", "Team"]));
    }
    let kept = it
        .db
        .lock()
        .await
        .conn_query_pref("jake_accounts")
        .unwrap()
        .unwrap();
    assert!(!kept.contains("right"), "{kept}");
    assert_eq!(accounts::hosts(&*it.db.lock().await).len(), 3);

    // Other servers: what was written for the old ones never goes there, nor does the password.
    let mail = json!({"op":"send","to":"sam@acme.dev","subject":"Hi","text":"Hello."});
    it.ask("noyce_mail", mail).await.unwrap();
    super::command(&it.db, &wrong("caldav", ""), LOCAL).await;
    let id = accounts::all(&*it.db.lock().await).unwrap()[0].id.clone();
    assert_ne!(id, first);
    accounts::secret(&first).await.unwrap_err();
    assert!(it.yes().await.unwrap_err().contains("not connected"));
    accounts::secret(&id).await.unwrap();
    super::command(
        &it.db,
        &json!({"type":"jake","op":"disconnect","id":id}),
        LOCAL,
    )
    .await;
    accounts::secret(&id).await.unwrap_err();
    assert!(
        it.ask("noyce_mail", json!({"op":"list"}))
            .await
            .unwrap_err()
            .contains("Settings")
    );
}

#[tokio::test]
async fn an_event_is_added_changed_and_removed_after_a_yes() {
    let it = Desk::connected().await;
    let add = json!({"op":"add","title":"Lunch; with Sam","start":"2026-12-24 12:00","end":"2026-12-24 13:00","place":"Caf\u{e9}"});
    let said = it.ask("noyce_calendar", add).await.unwrap();
    assert!(super::desk::is_busy(), "his clothes show it");
    assert!(
        said.contains("Nothing happened yet") && said.contains("Add to Work & more"),
        "{said}"
    );
    assert!(it.dav.events.lock().unwrap().is_empty());
    it.yes().await.unwrap();
    // Noyce closed before it noted the answer: asked again, there is still one.
    let item = it.draft().await;
    assert_eq!(item.state, OutboxState::Published);
    desk::deliver(&it.db, &item).await.unwrap();
    assert_eq!(it.dav.events.lock().unwrap().len(), 1);
    let mut other = item.clone();
    other.body = other.body.replace("Lunch", "Dinner");
    desk::deliver(&it.db, &other).await.unwrap_err();

    let look = json!({"op":"events","from":"2026-12-24","to":"2026-12-24"});
    let seen = it.ask("noyce_calendar", look.clone()).await.unwrap();
    assert!(
        seen.contains("2026-12-24 12:00 to 13:00: Lunch; with Sam, at Caf\u{e9} (Work & more)"),
        "{seen}"
    );
    let id = seen[1..9].to_owned();
    // Something Noyce does not know stays.
    for text in it.dav.events.lock().unwrap().values_mut() {
        *text = text.replace("END:VEVENT", "X-KEEP:me\r\nEND:VEVENT");
    }
    it.ask("noyce_calendar", look.clone()).await.unwrap();
    let change = json!({"op":"change","event":id,"start":"2026-12-24 14:30"});
    let said = it.ask("noyce_calendar", change).await.unwrap();
    assert!(said.contains("When: 2026-12-24 14:30 to 15:30"), "{said}");
    it.yes().await.unwrap();
    let text = it
        .dav
        .events
        .lock()
        .unwrap()
        .values()
        .next()
        .unwrap()
        .clone();
    assert!(
        text.contains("X-KEEP:me") && text.contains("SEQUENCE:1"),
        "{text}"
    );
    let seen = it.ask("noyce_calendar", look.clone()).await.unwrap();
    assert!(seen.contains("14:30 to 15:30: Lunch; with Sam"), "{seen}");

    let id = seen[1..9].to_owned();
    it.ask("noyce_calendar", json!({"op":"remove","event":id}))
        .await
        .unwrap();
    // Changed somewhere else before the yes.
    for text in it.dav.events.lock().unwrap().values_mut() {
        text.push(' ');
    }
    assert!(
        it.yes()
            .await
            .unwrap_err()
            .contains("changed somewhere else")
    );
    assert_eq!(it.dav.events.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn free_time_and_calendars_that_can_only_be_read() {
    let it = Desk::connected().await;
    let event = |uid: &str, rule: &str| {
        format!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:{uid}\r\nDTSTART:20990105T090000\r\nDTEND:20990105T170000\r\n{rule}SUMMARY:Workshop\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        )
    };
    let put = |at: &str, text: String| it.dav.events.lock().unwrap().insert(at.into(), text);
    put("/cal/team/a.ics", event("a", ""));
    let days = |op: &str| json!({"op":op,"from":"2099-01-05","to":"2099-01-05"});
    let free = it.ask("noyce_calendar", days("free")).await.unwrap();
    assert_eq!(free, "Mon 2099-01-05 17:00 to 18:00");
    let seen = it.ask("noyce_calendar", days("events")).await.unwrap();
    let remove = |seen: &str| json!({"op":"remove","event":seen[1..9]});
    let no = it.ask("noyce_calendar", remove(&seen)).await.unwrap_err();
    assert!(no.contains("only be read"), "{no}");
    it.dav.events.lock().unwrap().clear();
    it.dav.events.lock().unwrap().insert(
        "/cal/work/b.ics".into(),
        event("b", "RRULE:FREQ=WEEKLY\r\n"),
    );
    let seen = it.ask("noyce_calendar", days("events")).await.unwrap();
    let no = it.ask("noyce_calendar", remove(&seen)).await.unwrap_err();
    assert!(no.contains("repeats"), "{no}");
    assert_eq!(it.db.lock().await.jake_tasks(false).unwrap().len(), 0);
}

#[tokio::test]
async fn mail_is_read_without_a_trace_and_answered_after_a_yes() {
    let it = Desk::connected().await;
    let list = it.ask("noyce_mail", json!({"op":"list"})).await.unwrap();
    assert!(
        list.contains("\"Sam Lee\" <sam@acme.dev>: The contract"),
        "{list}"
    );
    assert!(!list.contains("Sale"), "no shops: {list}");
    let id = list[1..list.find(']').unwrap()].to_owned();
    let read = it
        .ask("noyce_mail", json!({"op":"read","mail":id}))
        .await
        .unwrap();
    assert!(
        read.contains("Can you sign it by") && read.contains("Friday"),
        "{read}"
    );
    assert!(
        read.contains("Attached (not opened): contract.pdf") && !read.contains("<p>"),
        "{read}"
    );
    // The server gave out its numbers anew, or the folder with everything is gone: the number may
    // be another mail now.
    for other in [id.replace("/7/", "/8/"), id.replace("/inbox/", "/all/")] {
        let ask = json!({"op":"send","answers":other,"text":"Yes."});
        let no = it.ask("noyce_mail", ask).await.unwrap_err();
        assert!(no.contains("not there any more"), "{no}");
    }
    let evil = json!({"op":"search","text":"x\" DELETED \"\r\nA1 LOGOUT"});
    let found = it.ask("noyce_mail", evil).await.unwrap();
    assert!(found.contains("Sale"), "a search shows all: {found}");
    let letters = json!({"op":"search","text":"contract M\u{fc}ller"});
    it.ask("noyce_mail", letters).await.unwrap();
    let last = |it: &Said| {
        it.lock()
            .unwrap()
            .iter()
            .rfind(|it| it.contains("SEARCH"))
            .cloned()
    };
    assert!(
        last(&it.imap).unwrap().ends_with("TEXT \"contract\""),
        "what the server can look for"
    );
    let letters = json!({"op":"search","text":"M\u{fc}ller"});
    let no = it.ask("noyce_mail", letters).await.unwrap();
    assert!(
        no.starts_with("Could not be read") && no.contains("cannot search"),
        "not that there is none: {no}"
    );
    {
        let said = it.imap.lock().unwrap();
        let search = said.iter().find(|it| it.contains("LOGOUT\"")).unwrap();
        assert!(search.ends_with("TEXT \"x DELETED A1 LOGOUT\""), "{search}");
        assert!(
            said.iter()
                .all(|it| !it.contains("SELECT") && !it.contains("STORE")),
            "{said:?}"
        );
        assert!(
            said.iter()
                .filter(|it| it.contains("FETCH"))
                .all(|it| it.contains("PEEK"))
        );
    }

    let answer = json!({"op":"send","answers":id,"text":"Yes, today."});
    let said = it.ask("noyce_mail", answer).await.unwrap();
    assert!(said.contains("From: kim@acme.dev\nTo: \"Sam Lee\" <sam@acme.dev>\nSubject: Re: The contract\n\nYes, today."), "{said}");
    assert!(
        !it.smtp.lock().unwrap().iter().any(|it| it == "DATA"),
        "nothing went out"
    );
    // Jake words it anew; the sender stays.
    let task = it.draft().await.task_id;
    let edit = |text: &str| json!({"op":"edit","task":task,"text":text});
    let whole = "From: kim@acme.dev\nTo: sam@acme.dev\nSubject: Re: The contract\n\nYes, tomorrow.";
    it.ask("noyce_jake", edit("Yes, tomorrow."))
        .await
        .unwrap_err();
    it.ask("noyce_jake", edit(&whole.replace("kim@", "eve@")))
        .await
        .unwrap_err();
    it.ask("noyce_jake", edit(whole)).await.unwrap();
    // No agent works on it.
    let start = super::engine::start_task(&*it.db.lock().await, &task, chrono::Utc::now());
    start.unwrap_err();
    it.yes().await.unwrap();
    let sent = it.smtp.lock().unwrap().join("\n");
    for part in [
        "RCPT TO:<sam@acme.dev>",
        "In-Reply-To: <one@acme.dev>",
        "References: <zero@acme.dev> <one@acme.dev>",
        "Yes, tomorrow.",
        "From: =?utf-8?b?S2ltLCBEZXY=?= <kim@acme.dev>",
    ] {
        assert!(sent.contains(part), "{part} is missing in {sent}");
    }
    let kept = || {
        let said = it.imap.lock().unwrap();
        said.iter()
            .any(|it| it.contains("APPEND \"Sent Mail\" (\\Seen)"))
    };
    let copy = async {
        while !kept() {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    };
    let copy = tokio::time::timeout(std::time::Duration::from_secs(10), copy);
    copy.await.expect("a copy is in Sent");
    let task = it.db.lock().await.jake_task(&task).unwrap().unwrap();
    assert_eq!(task.status, TaskStatus::Published);
}

#[test]
fn mail_sent_by_a_machine_is_known_by_how_it_was_sent() {
    let personal = |headers: &str| {
        let text = format!("{headers}\r\nSubject: Hi\r\n\r\n");
        let mail = mail_parser::MessageParser::default().parse(text.as_bytes());
        super::mail::is_personal(&mail.unwrap())
    };
    let sam = "From: Sam Lee <sam@acme.dev>";
    let shop = "From: Shop <support@shop.example>";
    assert!(personal(sam));
    assert!(personal(shop), "somebody there may have written");
    for own in [
        "Return-Path: <sam@acme.dev>",
        "Return-Path: <SRS0=x1=ab=acme.dev=sam@forward.example>",
        "Reply-To: Sam <sam@home.example>",
        "Auto-Submitted: no",
    ] {
        assert!(personal(&format!("{own}\r\n{sam}")), "{own}");
    }
    for machine in [
        "Feedback-ID: 1.eu-west-1.x:Sender",
        "Return-Path: <bounces+12-ab=kim=acme.dev@mail.shop.example>",
        "Return-Path: <>",
        "Reply-To: no-reply@shop.example",
        "List-Post: <mailto:all@shop.example>",
        "X-Auto-Response-Suppress: All",
        "Precedence: bulk",
        "Auto-Submitted: auto-generated",
    ] {
        assert!(!personal(&format!("{machine}\r\n{shop}")), "{machine}");
    }
}

/// Whole sets of headers in the forms that common senders use. Names, addresses and ids are made up.
#[test]
fn whole_mails_of_machines_and_of_people_are_told_apart() {
    let mails = include_str!("../../../../fixtures/jake/mail-headers.txt");
    let mut told = (0, 0);
    for mail in mails.split("\n=== ").skip(1) {
        let (title, headers) = mail.split_once('\n').unwrap();
        let (who, about) = title.split_once(": ").unwrap();
        let text = format!("{}\r\n\r\n", headers.trim().replace('\n', "\r\n"));
        let mail = mail_parser::MessageParser::default().parse(text.as_bytes());
        let personal = super::mail::is_personal(&mail.unwrap());
        assert_eq!(personal, who == "person", "{about}");
        if personal { told.0 += 1 } else { told.1 += 1 }
    }
    assert_eq!(told, (5, 11));
}

#[tokio::test]
async fn trust_covers_only_what_is_the_persons_alone() {
    let it = Desk::connected().await;
    let trust =
        |what: &str| json!({"type":"jake","op":"trust","action":what,"on":true,"confirmed":true});
    let no = super::command(&it.db, &trust("mail"), LOCAL).await;
    assert_eq!(no["type"], "error", "a mail always waits");
    super::command(&it.db, &trust("everything"), LOCAL).await;
    let settings = it.db.lock().await.jake_settings().unwrap();
    let mail = json!({"op":"send","to":"sam@acme.dev","subject":"Hi","text":"Hello."});
    it.ask("noyce_mail", mail).await.unwrap();
    let draft = it.draft().await;
    assert!(draft.kind == TrustedAction::Mail && !desk::may_go(&draft, &settings));
    let add = |guests: Value| json!({"op":"add","title":"Gym","start":"2026-12-24 18:00","guests":guests});
    it.ask("noyce_calendar", add(json!(["sam@acme.dev"])))
        .await
        .unwrap();
    let with_sam = it.draft_besides(&[&draft.task_id]).await;
    assert!(!desk::may_go(&with_sam, &settings), "Sam would get a mail");
    let said = it.ask("noyce_calendar", add(json!([]))).await.unwrap();
    assert!(said.contains("trusts you"), "{said}");
    let mut new = it.draft_besides(&[&draft.task_id, &with_sam.task_id]).await;
    assert!(desk::may_go(&new, &settings));
    new.body = new.body.replace("Add to", "Change in");
    assert!(
        !desk::may_go(&new, &settings),
        "what is there already waits"
    );
    let no = it
        .ask("noyce_calendar", add(json!(["sam"])))
        .await
        .unwrap_err();
    assert!(no.contains("no mail address"), "{no}");
}

#[tokio::test]
async fn good_morning_has_the_day_and_says_what_it_could_not_read() {
    let it = Desk::connected().await;
    let today = Local::now().date_naive().format("%Y%m%d");
    let text = format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:a\r\nDTSTART:{today}T101500\r\nDTEND:{today}T110000\r\nSUMMARY:Dentist\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
    );
    it.dav
        .events
        .lock()
        .unwrap()
        .insert("/cal/work/a.ics".into(), text);
    let day = desk::today(&it.db).await;
    assert_eq!(day.today, [("10:15".to_owned(), "Dentist".to_owned())]);
    assert_eq!(day.mail, ["Sam Lee"]);
    assert!(day.unread.is_empty());
    let id = accounts::all(&*it.db.lock().await).unwrap()[0].id.clone();
    accounts::forget(&id).await.unwrap();
    assert_eq!(desk::today(&it.db).await.unread, ["kim@acme.dev"]);
}

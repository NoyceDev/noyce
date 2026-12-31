use super::watch::{Polled, WatchError, Watcher, save};
use super::{bitbucket, github, gitlab, jira, linear, local, talks};
use crate::connections::{Endpoints, Provider, connect_for_test};
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::{Json, Router, routing::post};
use noyce_core::jake::{
    AutoStartRule, BriefKind, EventKind, EventSource, JakeEvent, JakeSettings, SourceMapping,
    StateNow, TaskStatus, Template,
};
use noyce_core::profiles::DEFAULT_PROFILE_ID;
use noyce_store::Database;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;
use tokio::sync::Mutex;

/// A service that answers every request with the same thing and counts them.
#[derive(Default)]
pub(super) struct Fake {
    answer: StdMutex<Value>,
    pub(super) refuse: StdMutex<Option<(u16, Option<u64>)>>,
    pub(super) asked: StdMutex<Vec<(HeaderMap, Value)>>,
    /// How long each answer takes, in milliseconds.
    pub(super) delay: std::sync::atomic::AtomicU64,
}

impl Fake {
    pub(super) fn answers(&self, answer: Value) {
        *self.answer.lock().unwrap() = answer;
    }
    fn count(&self) -> usize {
        self.asked.lock().unwrap().len()
    }
}

async fn reply(
    State(fake): State<Arc<Fake>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> axum::response::Response {
    fake.asked.lock().unwrap().push((headers, body));
    let delay = fake.delay.load(std::sync::atomic::Ordering::Relaxed);
    tokio::time::sleep(Duration::from_millis(delay)).await;
    if let Some((status, retry)) = *fake.refuse.lock().unwrap() {
        let mut headers = HeaderMap::new();
        if let Some(retry) = retry {
            headers.insert("retry-after", retry.into());
        }
        return (StatusCode::from_u16(status).unwrap(), headers).into_response();
    }
    Json(fake.answer.lock().unwrap().clone()).into_response()
}

pub(super) async fn serve() -> (Arc<Fake>, String) {
    let fake = Arc::new(Fake::default());
    let app = Router::new()
        .route("/graphql", post(reply))
        .route("/api/graphql", post(reply))
        .route("/rest/api/3/search/jql", post(reply))
        .with_state(fake.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (fake, url)
}

fn settings(sources: &[EventSource]) -> JakeSettings {
    JakeSettings {
        enabled: true,
        nudges: false,
        sources: sources.to_vec(),
        mappings: vec![
            SourceMapping {
                source: EventSource::Linear,
                key: "NOY".into(),
                project_id: "p".into(),
            },
            SourceMapping {
                source: EventSource::Github,
                key: "acme/shop".into(),
                project_id: "p".into(),
            },
        ],
        ..JakeSettings::default()
    }
}

fn database(settings: &JakeSettings) -> Arc<Mutex<Database>> {
    let db = Database::open_in_memory().unwrap();
    db.jake_set_settings(settings).unwrap();
    Arc::new(Mutex::new(db))
}

fn linear_issue(id: &str, updated: &str, labels: &[&str]) -> Value {
    let labels: Vec<Value> = labels.iter().map(|name| json!({ "name": name })).collect();
    json!({
        "identifier": id, "title": "Fix export crash",
        "description": "Key ghp_abcdefghijklmnopqrstuvwxyz0123456789 leaks",
        "url": format!("https://linear.app/x/{id}"), "updatedAt": updated,
        "team": { "key": "NOY" }, "labels": { "nodes": labels },
    })
}

fn linear_answer(issues: &[Value]) -> Value {
    json!({ "data": { "issues": { "nodes": issues, "pageInfo": { "hasNextPage": false } } } })
}

fn github_answer(issues: &[Value], reviews: &[Value], pulls: &[Value]) -> Value {
    json!({ "data": {
        "issues": { "issueCount": issues.len(), "nodes": issues },
        "reviews": { "nodes": reviews },
        "viewer": { "pullRequests": { "nodes": pulls } },
    } })
}

fn github_item(number: u64) -> Value {
    json!({
        "number": number, "title": "Crash", "body": "Steps", "url": "https://github.com/acme/shop",
        "updatedAt": "2026-12-22T03:00:00Z", "repository": { "nameWithOwner": "acme/shop" },
        "labels": { "nodes": [{ "name": "bug" }] },
    })
}

fn pull(state: &str) -> Value {
    let mut pull = github_item(88);
    pull["commits"] =
        json!({ "nodes": [{ "commit": { "statusCheckRollup": { "state": state } } }] });
    pull
}

fn tickets(polled: &Polled) -> (Vec<&str>, bool) {
    let (tickets, all) = polled.tickets.as_ref().unwrap();
    let ids = tickets.iter().map(|it| it.external_id.as_str()).collect();
    (ids, *all)
}

async fn briefs(db: &Mutex<Database>) -> Vec<BriefKind> {
    let mut items = db.lock().await.jake_brief_items(true).unwrap();
    items.sort_by_key(|item| item.id);
    items.into_iter().map(|item| item.kind).collect()
}

/// Watches Linear in a fake that the test controls.
async fn watching_linear(settings: JakeSettings) -> (Arc<Fake>, Arc<Mutex<Database>>, Watcher) {
    let (fake, url) = serve().await;
    let db = database(&settings);
    connect_for_test(
        &*db.lock().await,
        DEFAULT_PROFILE_ID,
        Provider::Linear,
        "lin-token",
        "me",
        None,
    );
    let endpoints = Endpoints {
        linear_api: url,
        ..Endpoints::live()
    };
    let watcher = Watcher::new(db.clone(), endpoints);
    (fake, db, watcher)
}

#[tokio::test]
async fn an_assigned_linear_issue_is_offered_once() {
    let _one = crate::bot_inbound::tests::SERIAL.lock().await;
    let (fake, db, mut watcher) = watching_linear(settings(&[EventSource::Linear])).await;
    fake.answers(linear_answer(&[linear_issue(
        "NOY-42",
        "2026-12-22T03:00:00Z",
        &[],
    )]));
    watcher.tick().await.unwrap();
    let (headers, _) = fake.asked.lock().unwrap()[0].clone();
    assert_eq!(headers["authorization"], "Bearer lin-token");
    {
        let db = db.lock().await;
        let task = db
            .jake_task_for_source(EventSource::Linear, "NOY-42")
            .unwrap()
            .unwrap();
        assert_eq!(task.status, TaskStatus::Proposed);
        assert_eq!(task.branch.as_deref(), Some("jake/noy-42"));
        assert!(!task.body.contains("ghp_"), "{}", task.body);
    }
    // A new start of Noyce asks again and finds nothing new.
    let endpoints = Endpoints {
        linear_api: format!("http://{}", headers["host"].to_str().unwrap()),
        ..Endpoints::live()
    };
    Watcher::new(db.clone(), endpoints).tick().await.unwrap();
    assert_eq!(fake.count(), 2);
    assert_eq!(briefs(&db).await, [BriefKind::TaskProposed]);
}

#[tokio::test]
async fn watching_makes_no_model_calls() {
    let _one = crate::bot_inbound::tests::SERIAL.lock().await;
    let (fake, db, mut watcher) = watching_linear(settings(&[EventSource::Linear])).await;
    fake.answers(linear_answer(&[linear_issue(
        "NOY-42",
        "2026-12-22T03:00:00Z",
        &[],
    )]));
    watcher.tick().await.unwrap();
    super::engine::Engine::new(db.clone()).tick().await.unwrap();
    assert_eq!(briefs(&db).await, [BriefKind::TaskProposed]);
    let runs = crate::automation_runs::load(&*db.lock().await).unwrap();
    assert!(runs.is_empty(), "no agent starts for what is only offered");
}

#[tokio::test]
async fn a_start_label_added_later_queues_the_task_and_a_closed_ticket_cancels_it() {
    let rule = AutoStartRule {
        label: Some("jake".into()),
        ..AutoStartRule::default()
    };
    let settings = JakeSettings {
        auto_start: vec![rule],
        ..settings(&[EventSource::Linear])
    };
    let db = database(&settings);
    let (fake, url) = serve().await;
    let poll = async |issues: &[Value]| {
        fake.answers(linear_answer(issues));
        let polled = linear::ask(&url, "t").await.unwrap();
        save(&db, EventSource::Linear, settings.clone(), move |seen| {
            let (tickets, all) = polled.tickets.unwrap();
            seen.tickets(EventSource::Linear, tickets, all, chrono::Utc::now())
        })
        .await
        .unwrap();
        let guard = db.lock().await;
        let mut tasks = guard.jake_tasks(false).unwrap();
        assert_eq!(tasks.len(), 1, "one ticket, one task");
        tasks.remove(0)
    };
    let task = poll(&[linear_issue("NOY-1", "2026-12-22T03:00:00Z", &[])]).await;
    assert_eq!(task.status, TaskStatus::Proposed);
    let task = poll(&[linear_issue(
        "NOY-1",
        "2026-12-22T03:05:00Z",
        &["Jake", "ghp_abcdefghijklmnopqrstuvwxyz0123456789"],
    )])
    .await;
    assert_eq!(task.status, TaskStatus::Queued);
    assert!(task.auto_started_at.is_some());
    poll(&[]).await;
    assert_eq!(poll(&[]).await.status, TaskStatus::Cancelled);
}

#[tokio::test]
async fn nothing_is_asked_while_he_is_off_paused_or_not_signed_in() {
    let _one = crate::bot_inbound::tests::SERIAL.lock().await;
    let on = settings(&[EventSource::Linear]);
    for settings in [
        JakeSettings {
            enabled: false,
            ..on.clone()
        },
        JakeSettings {
            paused: true,
            ..on.clone()
        },
        JakeSettings {
            sources: vec![EventSource::Quota, EventSource::Local],
            ..on
        },
    ] {
        let (fake, _db, mut watcher) = watching_linear(settings).await;
        watcher.tick().await.unwrap();
        assert_eq!(fake.count(), 0);
    }
    // Not signed in to Jira: no request, and no error either.
    let db = database(&settings(&[EventSource::Jira]));
    assert!(matches!(
        jira::poll(&db, true).await,
        Err(WatchError::NotSignedIn)
    ));
}

#[test]
fn his_code_names_no_address_but_the_services_he_works_with() {
    let known = [
        "bitbucket.org",
        "git.acme.dev",
        "github.com",
        "gitlab.com",
        "linear.app",
    ];
    let mail = include_str!("../../../core/src/jake/day.rs");
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/jake");
    let files = [folder.clone(), folder.join("house")].map(|it| std::fs::read_dir(it).unwrap());
    for file in files.into_iter().flatten() {
        let path = file.unwrap().path();
        if path.is_dir() || path.to_string_lossy().ends_with("tests.rs") {
            continue;
        }
        let code = std::fs::read_to_string(&path).unwrap();
        for part in code.split("https://").skip(1) {
            let end = part.find(|c: char| !c.is_ascii_alphanumeric() && !".-".contains(c));
            let host = &part[..end.unwrap_or(part.len())];
            let real = host.contains(|c: char| c.is_ascii_alphabetic());
            assert!(
                !real || known.contains(&host) || mail.contains(host),
                "{host} in {}",
                path.display()
            );
        }
    }
}

#[tokio::test]
async fn a_source_is_asked_every_five_minutes_and_every_minute_after_news() {
    let _one = crate::bot_inbound::tests::SERIAL.lock().await;
    let (fake, _db, mut watcher) = watching_linear(settings(&[EventSource::Linear])).await;
    fake.answers(linear_answer(&[]));
    let mut after = async |fake: &Fake, seconds: u64| {
        watcher.pass(Duration::from_secs(seconds));
        watcher.tick().await.unwrap();
        fake.count()
    };
    assert_eq!(after(&fake, 0).await, 1);
    assert_eq!(after(&fake, 59).await, 1);
    assert_eq!(after(&fake, 200).await, 1);
    fake.answers(linear_answer(&[linear_issue(
        "NOY-1",
        "2026-12-22T03:00:00Z",
        &[],
    )]));
    assert_eq!(after(&fake, 45).await, 2, "304 seconds since the first");
    assert_eq!(after(&fake, 50).await, 2);
    assert_eq!(after(&fake, 15).await, 3, "65 seconds after news");
}

#[tokio::test]
async fn a_source_that_refuses_is_left_alone_as_long_as_it_says() {
    let _one = crate::bot_inbound::tests::SERIAL.lock().await;
    let (fake, db, mut watcher) = watching_linear(settings(&[EventSource::Linear])).await;
    *fake.refuse.lock().unwrap() = Some((429, Some(1200)));
    watcher.tick().await.unwrap();
    let until = db.lock().await.jake_cursor(EventSource::Linear).unwrap();
    let wait = until.unwrap().backoff_until.unwrap() - chrono::Utc::now();
    assert!((1190..=1200).contains(&wait.num_seconds()), "{wait}");
    watcher.pass(Duration::from_secs(600));
    watcher.tick().await.unwrap();
    assert_eq!(fake.count(), 1);
}

#[tokio::test]
async fn github_answers_issues_reviews_and_checks_in_one_request() {
    let (fake, url) = serve().await;
    let all = settings(&[EventSource::Github, EventSource::Ci]);
    fake.answers(github_answer(
        &[github_item(12)],
        &[github_item(30)],
        &[pull("FAILURE")],
    ));
    let polled = github::ask(&url, "t", &all).await.unwrap();
    assert_eq!(fake.count(), 1);
    assert_eq!(tickets(&polled), (vec!["acme/shop#12"], true));
    assert_eq!(polled.tickets.as_ref().unwrap().0[0].labels, ["bug"]);
    let states: Vec<_> = polled
        .states
        .iter()
        .map(|it| (it.key.as_str(), it.state, it.event.kind))
        .collect();
    assert_eq!(
        states,
        [
            (
                "review:acme/shop#30",
                Some("asked"),
                EventKind::ReviewRequested
            ),
            (
                "checks:acme/shop#88",
                Some("failed"),
                EventKind::ChecksFailed
            ),
        ]
    );
    fake.answers(github_answer(&[], &[], &[pull("PENDING")]));
    let polled = github::ask(&url, "t", &all).await.unwrap();
    assert_eq!(polled.states[0].state, None, "still running");

    // Only checks are wanted, so only they are asked for.
    let polled = github::ask(&url, "t", &settings(&[EventSource::Ci]))
        .await
        .unwrap();
    assert!(polled.tickets.is_none());
    let query = fake.asked.lock().unwrap().last().unwrap().1["query"].to_string();
    assert_eq!(query.matches("@include(if: false)").count(), 2, "{query}");
    // More issues than one answer holds, or an organization that did not answer.
    let mut answer = github_answer(&[github_item(12)], &[], &[]);
    answer["data"]["issues"]["issueCount"] = json!(80);
    fake.answers(answer);
    assert!(!tickets(&github::ask(&url, "t", &all).await.unwrap()).1);
    let mut answer = github_answer(&[github_item(12)], &[], &[]);
    answer["errors"] = json!([{ "message": "Resource protected by organization SAML" }]);
    fake.answers(answer);
    assert!(!tickets(&github::ask(&url, "t", &all).await.unwrap()).1);
    // A refusal without data is a failure, never an empty list.
    fake.answers(json!({ "errors": [{ "type": "RATE_LIMITED" }] }));
    assert!(github::ask(&url, "t", &all).await.is_err());
}

#[tokio::test]
async fn ci_failure_on_default_branch_creates_task() {
    let (fake, url) = serve().await;
    let settings = settings(&[EventSource::Ci]);
    let db = database(&settings);
    let repos = ["acme/shop".to_owned(), "someone/library".to_owned()];
    let answer = |state: &str| {
        let repo = |permission: &str| {
            json!({ "isArchived": false, "viewerPermission": permission,
                "url": "https://github.com/acme/shop", "defaultBranchRef": { "name": "main",
                "target": { "messageHeadline": "Add export", "statusCheckRollup": { "state": state,
                "contexts": { "nodes": [
                    { "name": "test", "conclusion": "FAILURE" },
                    { "name": "lint", "conclusion": "SUCCESS" },
                    { "context": "deploy", "state": "ERROR" },
                ] } } } } })
        };
        json!({ "data": { "r0": repo("WRITE"), "r1": repo("READ") } })
    };
    let poll = async |state: &str| {
        fake.answers(answer(state));
        let now = super::github::branches(&url, "t", &repos).await.unwrap();
        save(&db, EventSource::Github, settings.clone(), move |seen| {
            seen.states(now, true)
        })
        .await
        .unwrap();
        let mut tasks = db.lock().await.jake_tasks(false).unwrap();
        assert!(tasks.len() <= 1, "only the one they can push to");
        tasks.pop()
    };
    assert!(poll("PENDING").await.is_none());
    let task = poll("FAILURE").await.unwrap();
    assert_eq!(task.status, TaskStatus::Proposed);
    assert_eq!(task.title, "Checks fail on main in shop");
    assert!(
        task.body.contains("Failed: test, deploy\n"),
        "{}",
        task.body
    );
    let task = poll("PENDING").await.unwrap();
    assert_eq!(
        task.status,
        TaskStatus::Proposed,
        "a new run decides nothing yet"
    );
    assert_eq!(poll("SUCCESS").await.unwrap().status, TaskStatus::Cancelled);
    assert_eq!(poll("FAILURE").await.unwrap().status, TaskStatus::Proposed);
    let query = fake.asked.lock().unwrap()[0].1["query"].to_string();
    assert!(query.contains("someone"), "{query}");
    // GitHub calls a commit failed when a job was only cancelled. There is nothing to fix.
    assert_eq!(poll("SUCCESS").await.unwrap().status, TaskStatus::Cancelled);
    let mut cancelled = answer("FAILURE");
    let target = &mut cancelled["data"]["r0"]["defaultBranchRef"]["target"];
    target["statusCheckRollup"]["contexts"]["nodes"] =
        json!([{ "name": "macos", "conclusion": "CANCELLED" }]);
    fake.answers(cancelled);
    let now = super::github::branches(&url, "t", &repos).await.unwrap();
    assert_eq!(now[0].state, None);
}

/// GitHub still answers under the names a repository had before.
#[tokio::test]
async fn a_renamed_repository_is_one_ticket() {
    let (fake, url) = serve().await;
    let repos = ["ada/old", "ada/older", "acme/shop"].map(str::to_owned);
    let node = |real: &str| {
        json!({ "isArchived": false, "viewerPermission": "WRITE",
            "url": format!("https://github.com/{real}"), "defaultBranchRef": { "name": "main",
            "target": { "messageHeadline": "Add export", "statusCheckRollup": { "state": "FAILURE",
            "contexts": { "nodes": [{ "name": "test", "conclusion": "FAILURE" }] } } } } })
    };
    let failed = async |repos: &[String], names: [&str; 3]| {
        let [a, b, c] = names.map(node);
        fake.answers(json!({ "data": { "r0": a, "r1": b, "r2": c } }));
        let now = super::github::branches(&url, "t", repos).await.unwrap();
        now.into_iter()
            .filter(|it| it.state == Some("failed"))
            .map(|it| it.event.external_id)
            .collect::<Vec<_>>()
    };
    let same = ["Acme/Shop"; 3];
    assert_eq!(failed(&repos, same).await, ["acme/shop@default"]);
    // Only old names are known here: one of them tells it.
    let old = ["ada/old", "ada/older", "ada/oldest"].map(str::to_owned);
    assert_eq!(failed(&old, same).await, ["ada/old@default"]);
    let own = ["ada/old", "ada/older", "acme/shop"];
    assert_eq!(failed(&repos, own).await.len(), 3);
}

#[tokio::test]
async fn checks_that_fail_again_on_the_same_commit_are_told_again() {
    let (fake, url) = serve().await;
    let settings = settings(&[EventSource::Ci]);
    let db = database(&settings);
    for (state, told) in [
        ("FAILURE", 1),
        ("FAILURE", 1),
        ("SUCCESS", 1),
        ("FAILURE", 2),
    ] {
        fake.answers(github_answer(&[], &[], &[pull(state)]));
        let polled = github::ask(&url, "t", &settings).await.unwrap();
        save(&db, EventSource::Github, settings.clone(), move |seen| {
            seen.states(polled.states, true)
        })
        .await
        .unwrap();
        assert_eq!(briefs(&db).await.len(), told, "{state}");
    }
}

/// The pull requests whose failed checks still are in the brief.
async fn red(db: &Mutex<Database>) -> Vec<String> {
    let items = db.lock().await.jake_brief_items(false).unwrap();
    let red = items.into_iter().filter(|it| it.kind == BriefKind::CiRed);
    let mut red: Vec<String> = red.map(|it| it.event.external_id).collect();
    red.sort();
    red
}

/// Failed checks as an earlier version of Noyce left them.
async fn left_behind(db: &Mutex<Database>, id: &str, repo: &str, title: &str) {
    let at = chrono::Utc::now() - chrono::Duration::days(2);
    let mut event = super::watch::event(EventSource::Ci, EventKind::ChecksFailed, id, title, at);
    event.repo = Some(repo.into());
    // Two events of one pull request are never of the same moment.
    event.updated_at += chrono::Duration::seconds(title.len().try_into().unwrap());
    let db = db.lock().await;
    let event = db.jake_insert_event(&event).unwrap().unwrap();
    db.jake_add_brief_item(event, BriefKind::CiRed, None, at)
        .unwrap();
}

async fn learn(db: &Arc<Mutex<Database>>, source: EventSource, polled: Polled) {
    let settings = settings(&[source, EventSource::Ci]);
    save(db, source, settings, move |seen| {
        super::watch::news(seen, source, polled)
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn failed_checks_go_away_when_they_pass_or_the_pull_request_is_closed() {
    let (fake, url) = serve().await;
    let settings = settings(&[EventSource::Github, EventSource::Ci]);
    let db = database(&settings);
    left_behind(&db, "acme/shop#7", "acme/shop", "Merged long ago").await;
    left_behind(&db, "acme/shop#88", "acme/shop", "Old title").await;
    left_behind(&db, "acme/shop#88", "acme/shop", "Newer title").await;
    left_behind(&db, "web/cart!7", "gitlab.com/web/cart", "On GitLab").await;
    left_behind(
        &db,
        "acme/shop#7",
        "bitbucket.org/acme/shop",
        "On Bitbucket",
    )
    .await;
    let others = ["acme/shop#7", "web/cart!7"];
    let look = async |pulls: &[Value], change: fn(&mut Value)| {
        let mut answer = github_answer(&[], &[], pulls);
        answer["data"]["viewer"]["pullRequests"]["pageInfo"] = json!({ "hasNextPage": false });
        change(&mut answer);
        fake.answers(answer);
        let polled = github::ask(&url, "t", &settings).await.unwrap();
        learn(&db, EventSource::Github, polled).await;
        red(&db).await
    };
    let all = [others[0], others[0], "acme/shop#88", others[1]];
    let partly = |it: &mut Value| it["errors"] = json!([{ "message": "timeout" }]);
    assert_eq!(look(&[], partly).await.len(), 4, "one pull request, once");
    let cut = |it: &mut Value| {
        it["data"]["viewer"]["pullRequests"]["pageInfo"]["hasNextPage"] = json!(true);
    };
    assert_eq!(look(&[], cut).await, all, "there are more");
    let same = |_: &mut Value| {};
    let failing = [others[0], "acme/shop#88", others[1]];
    assert_eq!(look(&[pull("PENDING")], same).await, failing, "undecided");
    assert_eq!(look(&[pull("FAILURE")], same).await, failing, "told once");
    assert_eq!(look(&[pull("PENDING")], same).await, failing);
    assert_eq!(look(&[pull("SUCCESS")], same).await, others);
    assert_eq!(look(&[pull("FAILURE")], same).await, failing);
    assert_eq!(look(&[], partly).await, failing);
    assert_eq!(look(&[], same).await, others, "merged or closed");
}

/// The person does not want a message each time checks fail. He still knows, for when they ask.
#[tokio::test]
async fn failed_checks_are_told_only_to_a_person_who_wants_them() {
    let db = database(&settings(&[EventSource::Ci]));
    let failed = |id: &str| {
        let kind = EventKind::ChecksFailed;
        super::watch::event(EventSource::Ci, kind, id, id, chrono::Utc::now())
    };
    let take = async |id: &str, tells_checks| {
        let settings = JakeSettings {
            tells_checks,
            ..settings(&[EventSource::Ci])
        };
        let news = vec![failed(id)];
        let db = db.lock().await;
        super::intake::apply(&db, &settings, news, chrono::Utc::now()).unwrap();
    };
    take("acme/shop#1", true).await;
    take("acme/shop#2", false).await;
    take("acme/shop#3", true).await;
    let guard = db.lock().await;
    let (thread, _) = super::chat::read_from(&guard, false, chrono::DateTime::UNIX_EPOCH).unwrap();
    let said: Vec<_> = thread.iter().map(|it| it.text.as_str()).collect();
    assert_eq!(
        said,
        ["Checks failed: acme/shop#1.", "Checks failed: acme/shop#3."],
        "what he said before stays"
    );
    drop(guard);
    let known = ["acme/shop#1", "acme/shop#2", "acme/shop#3"];
    assert_eq!(red(&db).await, known);
}

/// Branches whose merge conflicts still are in the brief.
async fn conflicts(db: &Mutex<Database>) -> Vec<String> {
    let items = db.lock().await.jake_brief_items(false).unwrap();
    let kept = items
        .into_iter()
        .filter(|it| it.kind == BriefKind::MergeConflict);
    let mut kept: Vec<String> = kept.map(|it| it.event.title).collect();
    kept.sort();
    kept
}

#[tokio::test]
async fn a_merge_conflict_goes_away_when_it_is_solved() {
    let db = database(&settings(&[EventSource::Local]));
    let look = async |found: Option<&[(&str, Option<bool>)]>| {
        let found = found.map(|it| it.iter().map(|it| (it.0.to_owned(), it.1)).collect());
        learn(&db, EventSource::Local, local::conflicts(found)).await;
        conflicts(&db).await
    };
    let (yes, no) = (Some(true), Some(false));
    let both = ["jake/a", "jake/b"];
    let first = [(both[0], yes), (both[1], yes), ("fix/mine", yes)];
    assert_eq!(look(Some(&first)).await, both);
    assert_eq!(look(None).await, both, "nothing was checked yet");
    let unknown = [(both[0], None), (both[1], None)];
    assert_eq!(look(Some(&unknown)).await, both, "could not be checked");
    assert_eq!(
        look(Some(&[(both[0], no), (both[1], yes)])).await,
        ["jake/b"]
    );
    assert_eq!(look(Some(&[(both[0], yes), (both[1], yes)])).await, both);
    assert!(look(Some(&[])).await.is_empty(), "the worktrees are gone");
}

#[tokio::test]
async fn a_merge_conflict_goes_away_when_the_pull_request_is_closed() {
    for (source, other, link, prefix) in [
        (
            EventSource::Github,
            EventSource::Gitlab,
            "https://github.com/acme/shop/pull/7",
            "checks:",
        ),
        (
            EventSource::Gitlab,
            EventSource::Github,
            "https://gitlab.com/acme/shop/-/merge_requests/7",
            "checks:",
        ),
        (
            EventSource::Bitbucket,
            EventSource::Github,
            "https://bitbucket.org/acme/shop/pull-requests/7",
            "checks:acme/shop#",
        ),
    ] {
        let db = database(&settings(&[EventSource::Local]));
        let old = chrono::Utc::now() - chrono::Duration::hours(1);
        let task = noyce_store::JakeTask {
            id: "t".into(),
            source: EventSource::Linear,
            external_id: "NOY-7".into(),
            project_id: "p".into(),
            repo: None,
            ticket_key: "NOY-7".into(),
            title: "Cart".into(),
            body: String::new(),
            url: None,
            template: Template::ImplementOnly,
            status: TaskStatus::Published,
            wait: None,
            branch: Some("jake/noy-7".into()),
            auto_started_at: None,
            started_at: None,
            wanted: None,
            created_at: old,
            updated_at: old,
        };
        let opened = noyce_store::OutboxRow {
            id: "o".into(),
            task_id: "t".into(),
            seq: 1,
            kind: noyce_core::jake::TrustedAction::PrReady,
            target: "jake/noy-7".into(),
            body: "Ready.".into(),
            state: noyce_core::jake::OutboxState::Published,
            commit: None,
            external_ref: Some(link.into()),
            error: None,
            created_at: old,
            approved_at: Some(old),
            published_at: Some(old),
        };
        {
            let db = db.lock().await;
            db.jake_save_task(&task).unwrap();
            db.jake_add_outbox(&opened).unwrap();
        }
        let found = ["jake/noy-7", "jake/noy-8"].map(|it| (it.to_owned(), Some(true)));
        let polled = local::conflicts(Some(found.to_vec()));
        learn(&db, EventSource::Local, polled).await;
        let answer = |listed: &[&str]| Polled {
            listed: listed.iter().map(|it| (*it).to_owned()).collect(),
            ..Polled::default()
        };
        learn(&db, source, answer(&[])).await;
        assert_eq!(conflicts(&db).await.len(), 2, "not a whole answer");
        learn(&db, other, answer(&["checks:"])).await;
        assert_eq!(conflicts(&db).await.len(), 2, "another service");
        learn(&db, source, answer(&[prefix])).await;
        assert_eq!(conflicts(&db).await, ["jake/noy-8"], "{link}");
        // The branch still does not merge, which is not news.
        let polled = local::conflicts(Some(found.to_vec()));
        learn(&db, EventSource::Local, polled).await;
        assert_eq!(conflicts(&db).await, ["jake/noy-8"], "{link}");
    }
}

#[tokio::test]
async fn failed_checks_go_away_on_gitlab_too() {
    let (fake, url) = serve().await;
    let settings = settings(&[EventSource::Ci]);
    let db = database(&settings);
    let on = "https://gitlab.com/web/cart/-/merge_requests/88";
    let look = async |status: Option<&str>, more: bool| {
        let open = status.map(|it| gitlab_item(on, json!({ "headPipeline": { "status": it } })));
        fake.answers(json!({ "data": { "currentUser": { "username": "sam",
            "authoredMergeRequests": { "pageInfo": { "hasNextPage": more }, "nodes": open.into_iter().collect::<Vec<_>>() } } } }));
        let polled = gitlab::ask(&url, "t", &settings, &[]).await.unwrap();
        learn(&db, EventSource::Gitlab, polled).await;
        red(&db).await
    };
    assert_eq!(look(Some("FAILED"), false).await, ["web/cart!88"]);
    assert_eq!(look(Some("RUNNING"), false).await, ["web/cart!88"]);
    assert_eq!(look(None, true).await, ["web/cart!88"]);
    assert!(look(None, false).await.is_empty());
    assert_eq!(look(Some("FAILED"), false).await, ["web/cart!88"]);
    assert!(look(Some("SUCCESS"), false).await.is_empty());
}

fn gitlab_item(url: &str, more: Value) -> Value {
    let mut item = json!({ "iid": url.rsplit('/').next(), "title": "Fix cart", "webUrl": url,
        "updatedAt": "2026-12-22T05:00:00Z" });
    item.as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    item
}

#[tokio::test]
async fn gitlab_answers_issues_reviews_and_pipelines() {
    let (fake, url) = serve().await;
    let on = "https://git.acme.dev/shop/web/cart/-";
    let reviewer = |id: &str, state: &str| {
        gitlab_item(
            &format!("{on}/merge_requests/{id}"),
            json!({ "reviewers": { "nodes": [
            { "username": "kim", "mergeRequestInteraction": { "reviewState": "APPROVED" } },
            { "username": "sam", "mergeRequestInteraction": { "reviewState": state } },
        ] } }),
        )
    };
    let answer = |status: &str, push: bool| {
        json!({ "data": {
            "currentUser": {
                "username": "sam",
                "reviewRequestedMergeRequests": { "nodes": [reviewer("30", "UNREVIEWED"), reviewer("31", "APPROVED")] },
                "authoredMergeRequests": { "nodes": [gitlab_item(&format!("{on}/merge_requests/88"), json!({ "headPipeline": { "status": status } }))] },
            },
            "issues": { "count": 1, "nodes": [gitlab_item(&format!("{on}/work_items/12"), json!({
                "description": "It drops items.", "labels": { "nodes": [{ "name": "bug" }] },
            }))] },
            "r0": { "archived": false, "webUrl": "https://git.acme.dev/shop/web/cart", "userPermissions": { "pushCode": push },
                "repository": { "rootRef": "main", "tree": { "lastCommit": { "title": "Drop items", "pipelines": { "nodes": [{
                    "status": status, "jobs": { "nodes": [{ "name": "unit", "allowFailure": false }, { "name": "lint", "allowFailure": true }] },
                }] } } } } },
        } })
    };
    fake.answers(answer("FAILED", true));
    let all = settings(&[EventSource::Gitlab, EventSource::Ci]);
    let repos = ["shop/web/cart".to_owned()];
    let api = format!("{url}/api/v4");
    let polled = gitlab::ask(&api, "oauth:t", &all, &repos).await.unwrap();
    assert_eq!(fake.count(), 2);
    assert_eq!(fake.asked.lock().unwrap()[0].0["authorization"], "Bearer t");
    assert_eq!(tickets(&polled), (vec!["shop/web/cart#12"], true));
    let ticket = &polled.tickets.as_ref().unwrap().0[0];
    assert_eq!(ticket.labels, ["bug"]);
    assert_eq!(ticket.repo.as_deref(), Some("git.acme.dev/shop/web/cart"));
    let states = |polled: &Polled| -> Vec<_> {
        let states = polled.states.iter();
        states
            .map(|it| (it.key.clone(), it.state, it.event.kind))
            .collect()
    };
    let key = |it: &str| it.to_owned();
    assert_eq!(
        states(&polled),
        [
            (
                key("review:shop/web/cart!30"),
                Some("asked"),
                EventKind::ReviewRequested
            ),
            (
                key("checks:shop/web/cart!88"),
                Some("failed"),
                EventKind::ChecksFailed
            ),
            (
                key("branch:git.acme.dev/shop/web/cart"),
                Some("failed"),
                EventKind::Assigned
            ),
        ]
    );
    let text = &polled.states[2].event.payload_redacted;
    assert!(
        text.contains("Failed: unit\n"),
        "a job that may fail did not break it: {text}"
    );

    // Not theirs to fix, and still running.
    fake.answers(answer("FAILED", false));
    let polled = gitlab::ask(&api, "t", &all, &repos).await.unwrap();
    assert_eq!(polled.states[2].state, None);
    fake.answers(answer("RUNNING", true));
    let polled = gitlab::ask(&api, "t", &all, &repos).await.unwrap();
    assert_eq!(polled.states[1].state, None);

    // Only checks are wanted, so no issues are asked for.
    let checks = settings(&[EventSource::Ci]);
    let polled = gitlab::ask(&api, "t", &checks, &repos).await.unwrap();
    assert!(polled.tickets.is_none());
    let asked = fake.asked.lock().unwrap().last().unwrap().1["query"].to_string();
    assert!(!asked.contains("issues("), "{asked}");
    // A sign-in that ran out is a failure, never an empty list.
    fake.answers(json!({ "data": { "currentUser": null } }));
    assert!(gitlab::ask(&api, "t", &all, &repos).await.is_err());
}

#[tokio::test]
async fn what_the_person_promised_and_who_waits_for_them_is_brought_up_once() {
    let (fake, url) = serve().await;
    let url = format!("{url}/graphql");
    let ago = |hours: i64| (chrono::Utc::now() - chrono::Duration::hours(hours)).to_rfc3339();
    let says = |who: &str, text: &str, hours: i64| {
        json!({ "author": { "__typename": "User", "login": who, "username": who }, "user": { "isMe": who == "sam" },
            "body": text, "createdAt": ago(hours) })
    };
    let kinds = |talks: Vec<talks::Talk>| -> Vec<_> {
        let found = talks::nudges(talks);
        found
            .into_iter()
            .map(|it| (it.external_id, it.kind, it.payload_redacted))
            .collect()
    };
    let promise = json!({ "nodes": [says("kim", "@sam can you?", 80), says("sam", "I'll look tomorrow", 70)] });
    let question = json!({ "nodes": [says("sam", "Done", 80), says("kim", "Really, @sam?", 30)] });
    let promised = (EventKind::Promised, "I'll look tomorrow".to_owned());
    let asked = (EventKind::Unanswered, String::new());
    let found = |a: &str, b: &str| {
        vec![
            (a.to_owned(), promised.0, promised.1.clone()),
            (b.to_owned(), asked.0, asked.1.clone()),
        ]
    };

    let mut mine = github_item(12);
    mine["comments"] = promise.clone();
    let mut theirs = github_item(13);
    theirs["comments"] = question.clone();
    // They pushed to their own pull request after they said they would.
    let mut pushed = mine.clone();
    pushed["number"] = json!(14);
    pushed["author"] = json!({ "login": "sam" });
    pushed["commits"] = json!({ "nodes": [{ "commit": { "committedDate": ago(3) } }] });
    fake.answers(json!({ "data": { "viewer": { "login": "sam" }, "search": { "nodes": [mine, theirs, pushed] } } }));
    let all = talks::github(&url, "t").await.unwrap();
    assert_eq!(kinds(all), found("acme/shop#12", "acme/shop#13"));

    let mut mine = linear_issue("NOY-1", &ago(1), &[]);
    mine["comments"] = promise.clone();
    let mut theirs = linear_issue("NOY-2", &ago(1), &[]);
    theirs["comments"] = question.clone();
    fake.answers(json!({ "data": { "viewer": { "displayName": "sam" }, "issues": { "nodes": [mine, theirs] } } }));
    let all = talks::linear(&url, "t").await.unwrap();
    assert_eq!(kinds(all), found("NOY-1", "NOY-2"));

    let on = "https://gitlab.com/acme/shop/-";
    let mine = gitlab_item(
        &format!("{on}/merge_requests/5"),
        json!({ "notes": promise }),
    );
    let theirs = gitlab_item(&format!("{on}/issues/6"), json!({ "notes": question }));
    fake.answers(json!({ "data": { "issues": { "nodes": [theirs] }, "currentUser": { "a": { "nodes": [mine] }, "r": { "nodes": [] } } } }));
    let all = talks::gitlab(&url, "t", "sam").await.unwrap();
    assert_eq!(kinds(all), found("acme/shop!5", "acme/shop#6"));

    let when = |hours: i64| {
        (chrono::Utc::now() - chrono::Duration::hours(hours))
            .format("%Y-%m-%dT%H:%M:%S.000+0000")
            .to_string()
    };
    let words = |text: &str| json!({ "type": "text", "text": text });
    let says = |who: &str, parts: Value, hours: i64| {
        json!({ "author": { "accountId": who, "accountType": "atlassian" }, "created": when(hours),
            "body": { "type": "doc", "content": [{ "type": "paragraph", "content": parts }] } })
    };
    let issue = |key: &str, comments: Value| json!({ "key": key, "fields": { "summary": "Fix cart", "comment": { "comments": comments } } });
    let to_sam = json!([{ "type": "mention", "attrs": { "id": "sam", "text": "@Sam" } }, words(" can you?")]);
    let all = talks::jira(
        &[
            issue(
                "SHOP-1",
                json!([says("sam", json!([words("I'll look tomorrow")]), 70)]),
            ),
            issue("SHOP-2", json!([says("kim", to_sam, 30)])),
        ],
        "sam",
    );
    assert_eq!(kinds(all), found("SHOP-1", "SHOP-2"));
}

#[tokio::test]
async fn conversations_are_read_once_an_hour() {
    let mut all = settings(&[EventSource::Linear]);
    all.nudges = true;
    let (fake, _db, mut watcher) = watching_linear(all).await;
    fake.answers(linear_answer(&[]));
    watcher.tick().await.unwrap();
    assert_eq!(fake.count(), 2);
    watcher.pass(Duration::from_secs(16 * 60));
    watcher.tick().await.unwrap();
    assert_eq!(fake.count(), 3, "only the tickets");
}

#[tokio::test]
async fn what_a_comment_of_the_person_left_open_is_for_his_agent_to_judge() {
    let db = database(&settings(&[EventSource::Github]));
    let mut said = super::watch::event(
        EventSource::Github,
        EventKind::Promised,
        "acme/shop#30",
        "Fix cart",
        chrono::Utc::now(),
    );
    said.repo = Some("acme/shop".into());
    said.payload_redacted = "Ich schaue morgen".into();
    for _ in 0..2 {
        let said = said.clone();
        let watched = settings(&[EventSource::Github]);
        save(&db, EventSource::Github, watched, move |_| vec![said])
            .await
            .unwrap();
    }
    let guard = db.lock().await;
    let asked = guard.jake_unanswered().unwrap();
    assert_eq!(asked.len(), 1, "once");
    assert!(asked[0].text.contains("> Ich schaue morgen"), "{asked:?}");
    // Nothing is claimed before he judged, and nobody hears of it when he cannot.
    assert!(guard.jake_brief_items(true).unwrap().is_empty());
    guard
        .jake_message_failed(&asked[0].id, "No agent.")
        .unwrap();
    let shown = super::chat::read_from(&guard, false, chrono::DateTime::UNIX_EPOCH).unwrap();
    assert!(shown.0.is_empty(), "{:?}", shown.0);
}

#[tokio::test]
async fn a_review_that_waits_for_a_day_is_brought_up_once_and_not_after_it_is_done() {
    let db = database(&settings(&[EventSource::Github]));
    let day_ago = chrono::Utc::now() - chrono::Duration::hours(25);
    let mut asked = super::watch::event(
        EventSource::Github,
        EventKind::ReviewRequested,
        "acme/shop#30",
        "Fix cart",
        day_ago,
    );
    asked.repo = Some("acme/shop".into());
    {
        let guard = db.lock().await;
        for id in ["acme/shop#30", "acme/shop#31"] {
            asked.external_id = id.into();
            let event = guard.jake_insert_event(&asked).unwrap().unwrap();
            guard
                .jake_add_brief_item(event, BriefKind::ReviewRequested, None, day_ago)
                .unwrap();
        }
    }
    // The other one was reviewed meanwhile.
    asked.external_id = "acme/shop#30".into();
    let still = StateNow {
        key: "review:acme/shop#30".into(),
        state: Some("asked"),
        event: asked,
    };
    for _ in 0..2 {
        let still = still.clone();
        let mut all = settings(&[EventSource::Github]);
        all.nudges = true;
        save(&db, EventSource::Github, all, move |seen| {
            seen.states(vec![still], true);
            Vec::new()
        })
        .await
        .unwrap();
    }
    let guard = db.lock().await;
    let waits = guard.jake_brief_items(true).unwrap();
    let waits: Vec<_> = waits
        .iter()
        .filter(|it| it.kind == BriefKind::ReviewWaiting)
        .map(|it| it.event.external_id.as_str())
        .collect();
    assert_eq!(waits, ["acme/shop#30"]);
    // Asked again an hour ago: it waits from then, and not when only an old answer says so.
    let now = chrono::Utc::now();
    let event = guard.jake_brief_items(true).unwrap();
    let mut event = event[0].event.clone();
    (event.kind, event.updated_at) = (EventKind::ReviewRequested, now);
    let mut seen = noyce_core::jake::Seen::default();
    let state = StateNow {
        key: format!("review:{}", event.external_id),
        state: Some("asked"),
        event: event.clone(),
    };
    seen.states(vec![state], true);
    let still = |seen: &noyce_core::jake::Seen| {
        super::intake::still_asked(&guard, seen, EventSource::Github, now)
            .unwrap()
            .len()
    };
    assert_eq!(still(&seen), 1);
    let kept: noyce_core::jake::Seen =
        serde_json::from_value(serde_json::to_value(&seen).unwrap()).unwrap();
    assert_eq!(still(&kept), 0);
    let id = guard.jake_insert_event(&event).unwrap().unwrap();
    guard
        .jake_add_brief_item(id, BriefKind::ReviewRequested, None, now)
        .unwrap();
    assert_eq!(still(&seen), 0);
}

#[tokio::test]
async fn a_review_is_offered_and_taken_back_when_nobody_asks_for_it_any_more() {
    let settings = settings(&[EventSource::Github]);
    let db = database(&settings);
    let now = chrono::Utc::now();
    let kind = EventKind::ReviewRequested;
    let mut asked = super::watch::event(EventSource::Github, kind, "acme/shop#30", "Cart", now);
    asked.repo = Some("acme/shop".into());
    let state = StateNow {
        key: "review:acme/shop#30".into(),
        state: Some("asked"),
        event: asked,
    };
    let look = async |now: Vec<StateNow>, complete: bool| {
        let news = move |seen: &mut noyce_core::jake::Seen| seen.states(now, complete);
        save(&db, EventSource::Github, settings.clone(), news)
            .await
            .unwrap();
        let task = db.lock().await.jake_tasks(false).unwrap().remove(0);
        (task.template, task.status)
    };
    let offered = (Template::Review, TaskStatus::Proposed);
    assert_eq!(look(vec![state], true).await, offered);
    let (said, _) = super::chat::read_from(&*db.lock().await, false, now).unwrap();
    assert_eq!(
        said[0].text,
        "Your review is wanted on Cart. Shall I read it first?"
    );
    assert_eq!(
        look(Vec::new(), false).await,
        offered,
        "an answer cut short"
    );
    let gone = (Template::Review, TaskStatus::Cancelled);
    assert_eq!(look(Vec::new(), true).await, gone);
}

#[tokio::test]
async fn bitbucket_answers_reviews_and_pipelines_and_one_closed_project_hides_no_other() {
    use axum::routing::get;
    let pull = |id: u64, author: &str, branch: &str| {
        json!({ "id": id, "title": "Fix cart", "updated_on": "2026-12-22T05:00:00.1+00:00",
            "author": { "uuid": author }, "source": { "branch": { "name": branch } },
            "links": { "html": { "href": format!("https://bitbucket.org/acme/shop/pull-requests/{id}") } } })
    };
    let run = |branch: &str, result: Option<&str>, number: u64| {
        json!({ "build_number": number, "state": { "result": result.map(|it| json!({ "name": it })) },
            "target": { "ref_name": branch, "commit": { "hash": "abc123" } } })
    };
    let mut approved = pull(7, "{kim}", "fix/menu");
    approved["participants"] = json!([{ "user": { "uuid": "{sam}" }, "state": "approved" }]);
    let pulls = json!({ "values": [
        pull(5, "{sam}", "fix/cart"), pull(6, "{kim}", "fix/checkout"), approved,
    ] });
    let runs = json!({ "values": [
        run("fix/cart", None, 9), run("main", Some("FAILED"), 8), run("fix/cart", Some("FAILED"), 7), run("main", Some("SUCCESSFUL"), 6),
    ] });
    let app = Router::new()
        .route("/user", get(|| async { Json(json!({ "uuid": "{sam}" })) }))
        .route(
            "/repositories/acme/shop",
            get(|| async { Json(json!({ "mainbranch": { "name": "main" } })) }),
        )
        .route(
            "/repositories/acme/shop/pullrequests",
            get(move || async { Json(pulls) }),
        )
        .route(
            "/repositories/acme/shop/pipelines/",
            get(move || async { Json(runs) }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let config = crate::forge::BitbucketConfig {
        workspace: String::new(),
        username: "sam@acme.dev".into(),
        token: "t".into(),
    };
    let repos = ["acme/gone".to_owned(), "acme/shop".to_owned()];
    let all = settings(&[EventSource::Bitbucket, EventSource::Ci]);
    let polled = bitbucket::ask(&url, &config, &all, &repos).await.unwrap();
    assert!(polled.partial, "what the closed one showed is kept");
    assert_eq!(polled.listed, ["checks:acme/shop#"]);
    let states: Vec<_> = polled
        .states
        .iter()
        .map(|it| (it.key.as_str(), it.state, it.event.kind))
        .collect();
    assert_eq!(
        states,
        [
            (
                "review:acme/shop#6",
                Some("asked"),
                EventKind::ReviewRequested
            ),
            ("checks:acme/shop#5", None, EventKind::ChecksPassed),
            (
                "branch:bitbucket.org/acme/shop",
                Some("failed"),
                EventKind::Assigned
            ),
        ]
    );
    let reviews = settings(&[EventSource::Bitbucket]);
    let polled = bitbucket::ask(&url, &config, &reviews, &repos)
        .await
        .unwrap();
    assert_eq!(polled.states.len(), 1);
    assert!(polled.listed.is_empty(), "checks were not asked for");

    // Pull request 5 is open and its pipeline runs, 4 was merged, and one project says nothing.
    let db = database(&all);
    for (id, repo) in [
        ("acme/shop#4", "acme/shop"),
        ("acme/shop#5", "acme/shop"),
        ("acme/gone#1", "acme/gone"),
    ] {
        left_behind(&db, id, &format!("bitbucket.org/{repo}"), "Cart").await;
    }
    let polled = bitbucket::ask(&url, &config, &all, &repos).await.unwrap();
    learn(&db, EventSource::Bitbucket, polled).await;
    assert_eq!(red(&db).await, ["acme/gone#1", "acme/shop#5"]);
}

#[tokio::test]
async fn jira_issues_keep_their_labels_text_and_time() {
    let (fake, url) = serve().await;
    fake.answers(json!({ "issues": [{ "key": "ENG-7", "fields": {
        "summary": "Export fails", "status": { "name": "To Do" }, "project": { "key": "ENG" },
        "updated": "2026-12-22T05:00:00.000+0200", "labels": ["jake"],
        "description": { "type": "doc", "content": [
            { "type": "paragraph", "content": [{ "type": "text", "text": "On Windows." }] }
        ] },
    } }] }));
    let client = crate::jira::JiraClient::new(&url, "me@example.com", "token").unwrap();
    let polled = jira::ask(&client).await.unwrap();
    assert_eq!(tickets(&polled), (vec!["ENG-7"], true));
    let ticket = &polled.tickets.unwrap().0[0];
    assert_eq!(ticket.project_key.as_deref(), Some("ENG"));
    assert_eq!(ticket.labels, ["jake"]);
    assert_eq!(ticket.payload_redacted.trim(), "On Windows.");
    assert_eq!(ticket.updated_at.to_rfc3339(), "2026-12-22T03:00:00+00:00");
    let jql = fake.asked.lock().unwrap()[0].1["jql"].to_string();
    assert!(jql.contains("currentUser()"), "{jql}");
}

#[tokio::test]
async fn a_limit_that_was_nearly_used_tells_when_it_has_room() {
    let settings = settings(&[EventSource::Quota]);
    let db = database(&settings);
    let read = async |used: f64, minute: i64| {
        let reading = noyce_core::QuotaSnapshot {
            provider: "codex".into(),
            limit_id: "codex".into(),
            window: noyce_core::QuotaWindow::FiveHour,
            used_pct: used,
            resets_at: None,
            plan: None,
            basis: noyce_core::TrustLevel::Exact,
            observed_at: chrono::Utc::now() + chrono::Duration::minutes(minute),
            origin: String::new(),
        };
        let file = noyce_store::SourceCheckpoint {
            file_path: "test".into(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: String::new(),
            last_ingested_at: chrono::Utc::now(),
        };
        db.lock()
            .await
            .commit_batch(&[], &[], &[], &[], &[reading], &file)
            .unwrap();
        local::quotas(&db, &settings).await.unwrap();
        briefs(&db).await.len()
    };
    assert_eq!(read(40.0, 0).await, 0);
    assert_eq!(read(10.0, 1).await, 0, "a reset nobody was waiting for");
    assert_eq!(read(97.0, 2).await, 0);
    assert_eq!(read(98.0, 3).await, 0);
    assert_eq!(read(2.0, 4).await, 1);
    let item = db.lock().await.jake_brief_items(false).unwrap().remove(0);
    assert_eq!(item.event.title, "Codex has room again");
}

#[tokio::test]
#[allow(clippy::panic)]
async fn news_that_was_not_saved_comes_again() {
    let settings = settings(&[EventSource::Linear]);
    let db = database(&settings);
    let ticket = |id: &str| -> JakeEvent {
        let mut event = super::watch::event(
            EventSource::Linear,
            EventKind::Assigned,
            id,
            "Title",
            chrono::DateTime::UNIX_EPOCH,
        );
        event.project_key = Some("NOY".into());
        event
    };
    // Noyce stops while the second ticket is handled.
    let stopped = save(&db, EventSource::Linear, settings.clone(), move |seen| {
        seen.tickets(
            EventSource::Linear,
            vec![ticket("NOY-1")],
            true,
            chrono::Utc::now(),
        );
        panic!("stopped")
    })
    .await;
    assert!(stopped.is_err());
    save(&db, EventSource::Linear, settings, move |seen| {
        let now = vec![ticket("NOY-1"), ticket("NOY-2")];
        seen.tickets(EventSource::Linear, now, true, chrono::Utc::now())
    })
    .await
    .unwrap();
    assert_eq!(db.lock().await.jake_tasks(true).unwrap().len(), 2);
}

#[tokio::test]
async fn a_failed_run_is_told_unless_it_is_his_own_or_old() {
    let db = database(&settings(&[EventSource::Local]));
    let hours = |ago| (chrono::Utc::now() - chrono::Duration::hours(ago)).to_rfc3339();
    let run = |id: &str, source: &str, status: &str, ago| {
        json!({
            "id": id, "source": source, "source_id": "s", "event_key": id, "name": id,
            "repo": "/r", "agent": "codex", "prompt": "p", "budget_usd": null, "session_id": id,
            "approval_id": null, "status": status, "created_at": hours(ago),
            "updated_at": hours(ago), "error": null, "saw_busy": false, "finished_at": hours(ago),
        })
    };
    let runs = json!([
        run("nightly", "job", "failed", 1),
        run("done", "job", "completed", 1),
        run("his", "jake", "failed", 1),
        run("last-week", "job", "failed", 170),
    ]);
    db.lock()
        .await
        .conn_execute_pref("automation_runs", &runs.to_string())
        .unwrap();
    let polled = local::poll(&db).await.unwrap();
    let failed: Vec<_> = polled
        .states
        .iter()
        .filter(|it| it.event.kind == EventKind::RunFailed)
        .map(|it| it.event.title.as_str())
        .collect();
    assert_eq!(failed, ["nightly"]);
}

#[tokio::test]
async fn what_an_agent_of_the_persons_own_chat_asks_is_not_his_to_tell() {
    let db = super::control::tests::jake().await;
    db.lock()
        .await
        .jake_add_session("asks-his", Some("linear:NOY-42"), "step", "codex")
        .unwrap();
    let registry = crate::approvals::global();
    for session in ["asks-his", "asks-mine"] {
        registry
            .create("codex", session, "Edit", "Desktop/notes.md", 60)
            .unwrap();
    }
    // His own question whether to send the result has its message, the draft.
    registry
        .create("Jake", "asks-his", "Send", "Send the result", 60)
        .unwrap();
    super::chats::look(&db).await.unwrap();
    let items = db.lock().await.jake_brief_items(false).unwrap();
    let told: Vec<_> = items
        .iter()
        .filter(|it| it.kind == noyce_core::jake::BriefKind::ApprovalWaiting)
        .map(|it| (it.event.external_id.as_str(), it.event.title.as_str()))
        .collect();
    assert_eq!(told, [("chat:asks-his", "The login button does nothing")]);
}

/// Two clones of one repository: what happens there goes to the one without a token.
#[test]
fn a_repository_cloned_twice_still_has_one_project() {
    let db = Database::open_in_memory().unwrap();
    let of = |remote: &str| noyce_core::Project::from_origin(Some(remote), "/code/shop", None);
    let secret = of("https://me:tok-1@github.com/acme/shop.git");
    let clean = of("https://github.com/acme/shop.git");
    let whose = || {
        let repos = super::intake::repos(&db).unwrap();
        let mut found = repos
            .into_iter()
            .filter(|it| it.slug.as_deref() == Some("acme/shop"));
        let one = found.next().map(|it| it.project_id);
        assert!(found.next().is_none(), "more than one is none");
        one
    };
    db.remember_project(&secret).unwrap();
    assert_eq!(whose(), Some(secret.id.clone()));
    db.remember_project(&clean).unwrap();
    assert_eq!(whose(), Some(clean.id.clone()));
}

use super::*;
use axum::{Json, Router, extract::State, routing::get, routing::post};
use futures_util::{SinkExt, StreamExt};
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio_tungstenite::tungstenite::Message;

/// Serializes the tests that use the process-wide approvals list.
pub(crate) static SERIAL: Mutex<()> = Mutex::const_new(());

async fn serve(app: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let address = listener.local_addr().expect("address");
    tokio::spawn(async move { axum::serve(listener, app).await.expect("serve") });
    format!("http://{address}")
}

/// A CLI profile that answers with its input, so a run needs no real agent or quota.
fn echo_profile() -> Value {
    let (command, args): (&str, Vec<&str>) = if cfg!(windows) {
        ("findstr", vec![".*"])
    } else {
        ("cat", vec![])
    };
    json!({"id":"echo","name":"Echo","command":command,"args":args,"directory":"","env":{},"resume":[],"icon":""})
}

/// A CLI profile that fails the way an agent out of usage does.
fn limited_profile() -> Value {
    let (command, args): (&str, Vec<&str>) = if cfg!(windows) {
        (
            "cmd",
            vec!["/c", "echo You have hit your usage limit 1>&2 & exit 1"],
        )
    } else {
        (
            "sh",
            vec![
                "-c",
                "cat >/dev/null; echo 'You have hit your usage limit.' >&2; exit 1",
            ],
        )
    };
    json!({"id":"limited","name":"Limited","command":command,"args":args,"directory":"","env":{},"resume":[],"icon":""})
}

/// A CLI profile whose program is not installed.
fn missing_profile() -> Value {
    json!({"id":"missing","name":"Missing","command":"noyce-no-such-agent-cli","args":[],"directory":"","env":{},"resume":[],"icon":""})
}

async fn setup(kind: &str, extra: Value) -> (Arc<Mutex<Database>>, tempfile::TempDir) {
    let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
    let dir = tempfile::tempdir().expect("dir");
    db.lock()
        .await
        .save_generic_cli_profiles(&[echo_profile(), limited_profile(), missing_profile()])
        .expect("profile");
    let mut request = json!({
        "type": "bot_connector_save", "kind": kind, "enabled": true, "intake": true,
        "budget_usd": 1.0, "repo": dir.path().to_string_lossy(), "agent": "cli:echo",
        "instructions": "Answer briefly.",
    });
    for (key, value) in extra.as_object().expect("object") {
        request[key] = value.clone();
    }
    let saved = crate::bots::remote_command(&db, &request).await;
    assert_eq!(saved["type"], "bot_connector_saved", "{saved}");
    (db, dir)
}

fn endpoints(base: &str, home: &std::path::Path) -> Endpoints {
    Endpoints {
        slack_api: base.to_owned(),
        github_api: base.to_owned(),
        linear_api: format!("{base}/graphql"),
        discord_api: base.to_owned(),
        lease_api: base.to_owned(),
        home: home.to_path_buf(),
        dry_run: None,
    }
}

async fn tasks(db: &Arc<Mutex<Database>>) -> Vec<BotTask> {
    crate::bots::load_json(&*db.lock().await, crate::bots::INBOX_KEY).expect("tasks")
}

async fn until<F: Fn() -> bool>(what: &str, check: F) {
    let mut done = check();
    for _ in 0..200 {
        if done {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        done = check();
    }
    assert!(done, "timed out waiting for {what}");
}

fn bot_approval(task_id: &str) -> String {
    crate::approvals::global()
        .pending()
        .into_iter()
        .find(|approval| approval.agent == "bot" && approval.session_id == task_id)
        .expect("pending bot approval")
        .id
}

/// Clears any approvals these tasks left in the process-wide list, for the next test.
fn forget_approvals(tasks: &[BotTask]) {
    for approval in crate::approvals::global().pending() {
        if tasks.iter().any(|task| task.id == approval.session_id) {
            crate::approvals::global().cancel(&approval.id);
        }
    }
}

/// Runs the scheduler until the run reaches a finished state.
async fn drive(db: &Arc<Mutex<Database>>, run_id: &str) -> Option<AutomationRun> {
    for _ in 0..200 {
        crate::automation_runs::tick(db).await.expect("tick");
        let run = crate::automation_runs::load(&*db.lock().await)
            .expect("runs")
            .into_iter()
            .find(|run| run.id == run_id)
            .expect("run");
        if matches!(
            run.status,
            RunStatus::Completed | RunStatus::Failed | RunStatus::Stopped
        ) {
            return Some(run);
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    None
}

fn text_of(post: &Value, field: &str) -> String {
    post[field].as_str().unwrap_or_default().to_owned()
}

#[test]
fn access_control_matches_people_and_slack_channels_only() {
    let config = BotConnector {
        kind: ConnectorKind::Slack,
        enabled: true,
        authorized_targets: vec!["C-OPEN".into()],
        budget_usd: 1.0,
        token_valid: true,
        repo: "x".into(),
        agent: "codex".into(),
        instructions: String::new(),
        allowed_users: vec!["U1".into(), "alice@example.com".into()],
        trigger: String::new(),
        poll_seconds: 60,
        intake: true,
        ..BotConnector::default()
    };
    let origin = |user: &str, place: &str| BotOrigin {
        user_id: user.into(),
        user_name: String::new(),
        place: place.into(),
        place_label: String::new(),
        thread: "1".into(),
    };
    assert!(may_ask(&config, &origin("U1", "C-OTHER"), None));
    assert!(may_ask(&config, &origin("U9", "C-OPEN"), None));
    assert!(!may_ask(&config, &origin("U9", "C-OTHER"), None));
    let github = BotConnector {
        kind: ConnectorKind::Github,
        ..config
    };
    // A watched repository does not let everyone in: GitHub and Linear check the person.
    assert!(!may_ask(&github, &origin("mallory", "C-OPEN"), None));
    assert!(may_ask(
        &github,
        &origin("U9", "ENG"),
        Some("Alice@example.com")
    ));
}

#[test]
fn trigger_phrases_and_remotes_are_parsed_strictly() {
    use crate::github_bot::{asks_bot, repo_slug};
    assert_eq!(
        asks_bot("Hey /noyce why is CI red?", "bot", "/noyce").as_deref(),
        Some("Hey why is CI red?")
    );
    assert_eq!(
        asks_bot("@octo-bot look", "octo-bot", "").as_deref(),
        Some("look")
    );
    assert_eq!(asks_bot("@octo-bot-dev look", "octo-bot", ""), None);
    assert_eq!(asks_bot("nothing here", "octo-bot", "/noyce"), None);
    assert_eq!(
        repo_slug("git@github.com:octo/repo.git").as_deref(),
        Some("octo/repo")
    );
    assert_eq!(
        repo_slug("https://github.com/octo/repo/").as_deref(),
        Some("octo/repo")
    );
    assert_eq!(repo_slug("https://gitlab.com/octo/repo"), None);
    let viewer = json!({"displayName":"noyce","name":"Noyce Bot"});
    assert_eq!(
        crate::linear_bot::asks_bot(
            "[@noyce](https://linear.app/acme/profiles/noyce) triage this",
            &viewer,
            ""
        )
        .as_deref(),
        Some("triage this")
    );
    assert_eq!(
        crate::linear_bot::asks_bot("@noyce please look", &viewer, "").as_deref(),
        Some("please look")
    );
}

#[test]
fn slack_events_from_bots_edits_and_other_types_are_ignored() {
    use crate::slack_socket::parse_event;
    let event = |event: Value| json!({"event_id":"Ev1","event":event});
    let mention = json!({"type":"app_mention","user":"U1","text":"<@UBOT> hi &amp; bye","ts":"1.1","channel":"C1"});
    let parsed = parse_event(&event(mention.clone()), "UBOT").expect("mention");
    assert_eq!(parsed.text, "hi & bye");
    assert_eq!(parsed.origin.thread, "1.1");
    assert_eq!(parsed.event_id, "slack:C1:1.1");
    let mut threaded = mention.clone();
    threaded["thread_ts"] = json!("0.5");
    assert_eq!(
        parse_event(&event(threaded), "UBOT")
            .expect("thread")
            .origin
            .thread,
        "0.5"
    );
    let mut from_bot = mention.clone();
    from_bot["bot_id"] = json!("B1");
    assert!(parse_event(&event(from_bot), "UBOT").is_none());
    let mut edited = mention;
    edited["subtype"] = json!("message_changed");
    assert!(parse_event(&event(edited), "UBOT").is_none());
    let channel_message = json!({"type":"message","channel_type":"channel","user":"U1","text":"hi","ts":"1","channel":"C1"});
    assert!(parse_event(&event(channel_message), "UBOT").is_none());
    let own = json!({"type":"message","channel_type":"im","user":"UBOT","text":"hi","ts":"1","channel":"D1"});
    assert!(parse_event(&event(own), "UBOT").is_none());
}

#[derive(Default)]
struct FakeSlack {
    opens: AtomicUsize,
    /// Messages as they read now: each has the `ts` Slack gave it; edits change `text`.
    posts: StdMutex<Vec<Value>>,
    edits: AtomicUsize,
    acks: StdMutex<Vec<String>>,
    outbox: StdMutex<Vec<Value>>,
}

impl FakeSlack {
    fn push(&self, frame: Value) {
        self.outbox.lock().expect("outbox").insert(0, frame);
    }
    fn acked(&self, id: &str) -> bool {
        self.acks.lock().expect("acks").iter().any(|ack| ack == id)
    }
    fn posts(&self) -> Vec<Value> {
        self.posts.lock().expect("posts").clone()
    }
}

async fn fake_slack(state: Arc<FakeSlack>) -> String {
    let ws = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("ws");
    let ws_address = ws.local_addr().expect("address");
    let socket_state = state.clone();
    tokio::spawn(async move {
        while let Ok((stream, _)) = ws.accept().await {
            let state = socket_state.clone();
            let Ok(mut socket) = tokio_tungstenite::accept_async(stream).await else {
                continue;
            };
            let hello = json!({"type":"hello","connection_info":{"app_id":"A1"}});
            socket
                .send(Message::Text(hello.to_string().into()))
                .await
                .expect("hello");
            loop {
                let next = state.outbox.lock().expect("outbox").pop();
                if let Some(frame) = next {
                    let close = frame["type"] == "disconnect";
                    socket
                        .send(Message::Text(frame.to_string().into()))
                        .await
                        .expect("send");
                    if close {
                        let _ = socket.close(None).await;
                        break;
                    }
                    continue;
                }
                match tokio::time::timeout(Duration::from_millis(20), socket.next()).await {
                    Ok(Some(Ok(Message::Text(text)))) => {
                        let ack: Value = serde_json::from_str(&text).expect("ack");
                        state
                            .acks
                            .lock()
                            .expect("acks")
                            .push(text_of(&ack, "envelope_id"));
                    }
                    Ok(None | Some(Err(_))) => break,
                    _ => {}
                }
            }
        }
    });
    let url = format!("ws://{ws_address}/link");
    let app = Router::new()
        .route(
            "/apps.connections.open",
            post(move |State(state): State<Arc<FakeSlack>>| {
                let url = url.clone();
                async move {
                    state.opens.fetch_add(1, Ordering::SeqCst);
                    Json(json!({"ok": true, "url": url}))
                }
            }),
        )
        .route(
            "/auth.test",
            post(|| async {
                Json(json!({"ok":true,"user_id":"UBOT","user":"noyce","team":"Test Team"}))
            }),
        )
        .route(
            "/chat.postMessage",
            post(
                |State(state): State<Arc<FakeSlack>>, Json(mut body): Json<Value>| async move {
                    let mut posts = state.posts.lock().expect("posts");
                    let ts = format!("900.{}", posts.len() + 1);
                    body["ts"] = json!(ts);
                    let username = body["username"].clone();
                    posts.push(body);
                    Json(json!({"ok": true, "ts": ts, "message": {"username": username}}))
                },
            ),
        )
        .route(
            "/chat.update",
            post(
                |State(state): State<Arc<FakeSlack>>, Json(body): Json<Value>| async move {
                    state.edits.fetch_add(1, Ordering::SeqCst);
                    let mut posts = state.posts.lock().expect("posts");
                    let Some(post) = posts.iter_mut().find(|post| post["ts"] == body["ts"]) else {
                        return Json(json!({"ok": false, "error": "message_not_found"}));
                    };
                    post["text"] = body["text"].clone();
                    Json(json!({"ok": true}))
                },
            ),
        )
        .route(
            "/users.info",
            get(|| async {
                Json(json!({"ok":true,"user":{"name":"alice","profile":{"display_name":"alice"}}}))
            }),
        )
        .route(
            "/conversations.info",
            get(|| async { Json(json!({"ok":true,"channel":{"name":"eng"}})) }),
        )
        .with_state(state);
    serve(app).await
}

fn envelope(id: &str, event_id: &str, event: Value) -> Value {
    json!({"envelope_id": id, "type": "events_api", "payload": {"event_id": event_id, "event": event}})
}

#[tokio::test]
async fn slack_socket_mode_round_trip_with_dedupe_reconnect_access_and_approval() {
    let _serial = SERIAL.lock().await;
    let home = tempfile::tempdir().expect("home");
    let (db, _project) = setup(
        "slack",
        json!({"allowed_users": ["UALICE"], "name": "Reviewer", "ask_first": true}),
    )
    .await;
    let fake = Arc::new(FakeSlack::default());
    let base = fake_slack(fake.clone()).await;
    let endpoints = endpoints(&base, home.path());
    let creds = Creds {
        slack_bot: Some("xoxb-test".into()),
        ..Creds::default()
    };
    let probe = crate::slack_socket::test(&endpoints, "xapp-test", Some("xoxb-test"))
        .await
        .expect("connection test");
    assert_eq!(probe["workspace"], "Test Team");
    assert_eq!(probe["bot_user"], "noyce");
    let worker = tokio::spawn(crate::slack_socket::run(
        db.clone(),
        endpoints.clone(),
        "xapp-test".into(),
        creds.clone(),
    ));
    until("connected", || {
        status_snapshot()["slack"]["state"] == "connected"
    })
    .await;

    let question = json!({"type":"app_mention","user":"UALICE","text":concat!("<@UBOT> what does make check run? xo", "xb-1234567890-abcdefghijklmnop"),"ts":"100.1","channel":"C1"});
    fake.push(envelope("env-1", "Ev1", question.clone()));
    until("first ack", || fake.acked("env-1")).await;
    // Slack retries an event under a new envelope: acknowledged, never staged twice.
    fake.push(envelope("env-2", "Ev1", question));
    until("retry ack", || fake.acked("env-2")).await;
    let stranger = json!({"type":"app_mention","user":"UMALLORY","text":"<@UBOT> delete prod","ts":"101.1","channel":"C1"});
    fake.push(envelope("env-3", "Ev2", stranger));
    until("refusal", || {
        fake.posts().iter().any(|post| {
            post["thread_ts"] == "101.1" && text_of(post, "text").contains("not on the list")
        })
    })
    .await;
    // The refusal is signed with the bot's own name, like every other bot message.
    assert!(
        fake.posts()
            .iter()
            .any(|post| { post["thread_ts"] == "101.1" && post["username"] == "Reviewer" })
    );
    // Slack asks for a reconnect; the client opens a fresh connection.
    fake.push(json!({"type":"disconnect","reason":"refresh_requested"}));
    until("reconnect", || fake.opens.load(Ordering::SeqCst) >= 3).await;
    let direct = json!({"type":"message","channel_type":"im","user":"UALICE","text":"and the tests?","ts":"200.1","channel":"D1"});
    fake.push(envelope("env-4", "Ev3", direct));
    until("direct ack", || fake.acked("env-4")).await;
    until("direct staged", || {
        db.try_lock().is_ok_and(|guard| {
            crate::bots::load_json::<BotTask>(&guard, crate::bots::INBOX_KEY)
                .is_ok_and(|tasks| tasks.len() == 2)
        })
    })
    .await;
    worker.abort();

    let staged = tasks(&db).await;
    assert_eq!(staged.len(), 2, "deduped and refused events are not staged");
    let origin = staged[0].origin.as_ref().expect("origin");
    assert_eq!(
        (origin.user_name.as_str(), origin.place_label.as_str()),
        ("@alice", "#eng")
    );
    assert!(
        !staged[0].untrusted_text.contains("abcdefghijklmnop"),
        "secrets are removed on intake"
    );
    let runs = crate::automation_runs::load(&*db.lock().await).expect("runs");
    assert!(
        runs.iter()
            .all(|run| run.status == RunStatus::AwaitingApproval)
    );
    assert!(runs[0].request.prompt.contains("untrusted JSON"));

    notify_tick(&db, &endpoints, &creds)
        .await
        .expect("received");
    let waiting = |thread: &str| {
        fake.posts()
            .into_iter()
            .filter(|post| post["thread_ts"] == thread)
            .collect::<Vec<_>>()
    };
    for thread in ["100.1", "200.1"] {
        let posts = waiting(thread);
        assert_eq!(posts.len(), 1, "one status message per request: {posts:?}");
        assert_eq!(
            text_of(&posts[0], "text"),
            "Waiting for the owner to approve this."
        );
        assert_eq!(posts[0]["username"], "Reviewer");
    }

    // Nothing runs until the owner answers: one allowed, one declined.
    let run_one = staged[0].run_id.clone().expect("run");
    crate::automation_runs::tick(&db).await.expect("tick");
    assert!(
        crate::automation_runs::load(&*db.lock().await)
            .expect("runs")
            .iter()
            .all(|run| run.status == RunStatus::AwaitingApproval)
    );
    let allow = bot_approval(&staged[0].id);
    let deny = bot_approval(&staged[1].id);
    crate::approvals::global()
        .decide(
            &allow,
            noyce_core::approval::Decision::Allow,
            noyce_core::approval::Decider::Phone,
        )
        .expect("allow");
    crate::approvals::global()
        .decide(
            &deny,
            noyce_core::approval::Decision::Deny,
            noyce_core::approval::Decider::Console,
        )
        .expect("deny");
    let finished = drive(&db, &run_one).await.expect("run finishes");
    assert_eq!(
        finished.status,
        RunStatus::Completed,
        "{:?}",
        finished.error
    );
    assert!(
        finished
            .output
            .as_deref()
            .unwrap_or_default()
            .contains("what does make check run?")
    );

    notify_tick(&db, &endpoints, &creds)
        .await
        .expect("final replies");
    // The status message now says Done, and the answer is its own message in the thread.
    let answered = waiting("100.1");
    assert_eq!(answered.len(), 2, "{answered:?}");
    assert_eq!(text_of(&answered[0], "text"), "Done.");
    let answer = text_of(&answered[1], "text");
    assert!(answer.contains("what does make check run?"), "{answer}");
    assert!(!answer.contains("Here is the answer") && !answer.contains("Details are in Noyce"));
    assert!(!answer.contains("abcdefghijklmnop"));
    let declined = waiting("200.1");
    assert_eq!(declined.len(), 1);
    assert!(text_of(&declined[0], "text").contains("declined"));
    let (before, edits) = (fake.posts().len(), fake.edits.load(Ordering::SeqCst));
    notify_tick(&db, &endpoints, &creds)
        .await
        .expect("idempotent");
    assert_eq!(fake.posts().len(), before, "nothing is posted twice");
    assert_eq!(
        fake.edits.load(Ordering::SeqCst),
        edits,
        "nothing is edited twice"
    );
    let memory = std::fs::read_to_string(
        home.path()
            .join(format!("bot-memory/{}.md", staged[0].bot_id)),
    )
    .expect("memory");
    assert!(memory.contains("@alice asked"));
    assert!(!memory.contains("abcdefghijklmnop"));
}

#[derive(Default)]
struct FakeGithub {
    comments: StdMutex<Vec<Value>>,
    pulls: StdMutex<Vec<Value>>,
    checks: StdMutex<Vec<Value>>,
    posted: StdMutex<Vec<(String, Value)>>,
    edited: StdMutex<Vec<(String, Value)>>,
}

async fn fake_github(state: Arc<FakeGithub>) -> String {
    let app = Router::new()
        .route(
            "/user",
            get(|| async { Json(json!({"login":"noyce-bot"})) }),
        )
        .route(
            "/repos/octo/repo/issues/comments",
            get(|State(state): State<Arc<FakeGithub>>| async move {
                Json(json!(*state.comments.lock().expect("comments")))
            }),
        )
        .route("/repos/octo/repo/issues", get(|| async { Json(json!([])) }))
        .route(
            "/repos/octo/repo/issues/{number}/comments",
            post(
                |State(state): State<Arc<FakeGithub>>,
                 axum::extract::Path(number): axum::extract::Path<String>,
                 Json(body): Json<Value>| async move {
                    let mut posted = state.posted.lock().expect("posted");
                    posted.push((number, body));
                    Json(json!({"id": 990 + posted.len()}))
                },
            ),
        )
        .route(
            "/repos/octo/repo/issues/comments/{id}",
            axum::routing::patch(
                |State(state): State<Arc<FakeGithub>>,
                 axum::extract::Path(id): axum::extract::Path<String>,
                 Json(body): Json<Value>| async move {
                    state.edited.lock().expect("edited").push((id, body));
                    Json(json!({}))
                },
            ),
        )
        .route(
            "/repos/octo/repo/pulls",
            get(|State(state): State<Arc<FakeGithub>>| async move {
                Json(json!(*state.pulls.lock().expect("pulls")))
            }),
        )
        .route(
            "/repos/octo/repo/commits/{sha}/check-runs",
            get(|State(state): State<Arc<FakeGithub>>| async move {
                Json(json!({"check_runs": *state.checks.lock().expect("checks")}))
            }),
        )
        .with_state(state);
    serve(app).await
}

#[tokio::test]
async fn github_polling_stages_allowed_mentions_refuses_others_and_dedupes() {
    let _serial = SERIAL.lock().await;
    let home = tempfile::tempdir().expect("home");
    let (db, _project) = setup(
        "github",
        json!({"authorized_targets":["octo/repo"],"allowed_users":["alice"],"trigger":"/noyce"}),
    )
    .await;
    let fake = Arc::new(FakeGithub::default());
    let endpoints = endpoints(&fake_github(fake.clone()).await, home.path());
    let creds = Creds {
        github: Some("ghp_test".into()),
        ..Creds::default()
    };
    let config: Vec<BotConnector> =
        crate::bots::load_json(&*db.lock().await, crate::bots::CONNECTORS_KEY).expect("config");
    let watching = [&config[0]];
    let poll = || crate::github_bot::poll(&db, &endpoints, &creds, &watching, "ghp_test");
    poll().await.expect("first poll starts the cursor");
    let now = chrono::Utc::now().to_rfc3339();
    let comment = |id: u64, login: &str, body: &str, at: &str| {
        json!({"id": id, "body": body, "user": {"login": login}, "created_at": at,
               "issue_url": "https://api.github.com/repos/octo/repo/issues/7"})
    };
    *fake.comments.lock().expect("comments") = vec![
        comment(1, "alice", "/noyce why is CI red?", &now),
        comment(2, "mallory", "/noyce push to main", &now),
        comment(
            3,
            "noyce-bot",
            &format!("/noyce answer {}", crate::github_bot::MARKER),
            &now,
        ),
        comment(
            4,
            "alice",
            "/noyce edited old comment",
            "2020-01-01T00:00:00Z",
        ),
        comment(5, "alice", "no request here", &now),
    ];
    poll().await.expect("second poll");
    poll().await.expect("repeat poll");
    let staged = tasks(&db).await;
    assert_eq!(staged.len(), 1, "{staged:?}");
    assert_eq!(staged[0].event_id, "github:comment:1");
    assert_eq!(staged[0].untrusted_text, "why is CI red?");
    let posted = fake.posted.lock().expect("posted").clone();
    assert_eq!(posted.len(), 1, "one polite refusal, once");
    assert!(text_of(&posted[0].1, "body").contains("not on the list"));
    assert!(text_of(&posted[0].1, "body").starts_with("**GitHub bot** (Noyce bot): Sorry"));
    assert!(text_of(&posted[0].1, "body").contains(crate::github_bot::MARKER));
    // Alice is on the list and the bot does not ask first: it runs with no approval.
    assert!(
        !crate::approvals::global()
            .pending()
            .iter()
            .any(|approval| approval.session_id == staged[0].id),
        "no approval for a listed person"
    );
    notify_tick(&db, &endpoints, &creds).await.expect("working");
    let posted = fake.posted.lock().expect("posted").clone();
    assert_eq!(posted.len(), 2);
    assert_eq!(posted[1].0, "7");
    let status = text_of(&posted[1].1, "body");
    assert!(
        status.starts_with("**GitHub bot** (Noyce bot): Working on it."),
        "{status}"
    );
    let run = staged[0].run_id.clone().expect("run");
    let finished = drive(&db, &run).await.expect("finishes");
    assert_eq!(
        finished.status,
        RunStatus::Completed,
        "{:?}",
        finished.error
    );
    notify_tick(&db, &endpoints, &creds).await.expect("done");
    let posted = fake.posted.lock().expect("posted").clone();
    assert_eq!(posted.len(), 3, "the answer is one new comment");
    assert!(text_of(&posted[2].1, "body").contains("why is CI red?"));
    let edited = fake.edited.lock().expect("edited").clone();
    assert_eq!(
        edited.len(),
        1,
        "the status comment is edited, not reposted"
    );
    assert_eq!(edited[0].0, "992");
    assert!(text_of(&edited[0].1, "body").starts_with("**GitHub bot** (Noyce bot): Done."));
    assert!(text_of(&edited[0].1, "body").contains(crate::github_bot::MARKER));
}

#[tokio::test]
async fn pull_request_events_fire_their_scheduled_tasks_once() {
    let _serial = SERIAL.lock().await;
    let home = tempfile::tempdir().expect("home");
    let project = tempfile::tempdir().expect("project");
    for args in [
        vec!["init", "-q"],
        vec![
            "remote",
            "add",
            "origin",
            "https://github.com/octo/repo.git",
        ],
    ] {
        assert!(
            std::process::Command::new("git")
                .args(&args)
                .current_dir(project.path())
                .status()
                .expect("git")
                .success()
        );
    }
    let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
    for kind in ["pr_opened", "pr_check_failed"] {
        let created = crate::repo_triggers::remote_command(
            &db,
            &json!({"type":"automation_job_create","name":kind,"repo":project.path().to_string_lossy(),"prompt":"Look at the pull request","trigger_kind":kind}),
        )
        .await;
        assert!(created["job"]["id"].is_string(), "{created}");
    }
    let fake = Arc::new(FakeGithub::default());
    let endpoints = endpoints(&fake_github(fake.clone()).await, home.path());
    crate::github_bot::poll_triggers(&db, &endpoints, "ghp_test")
        .await
        .expect("cursor");
    let now = chrono::Utc::now().to_rfc3339();
    *fake.pulls.lock().expect("pulls") = vec![
        json!({"number":9,"title":"Add login","created_at":now,"updated_at":now,"head":{"sha":"abc"},"requested_reviewers":[]}),
    ];
    *fake.checks.lock().expect("checks") =
        vec![json!({"name":"test","conclusion":"failure","completed_at":now})];
    crate::github_bot::poll_triggers(&db, &endpoints, "ghp_test")
        .await
        .expect("fire");
    crate::github_bot::poll_triggers(&db, &endpoints, "ghp_test")
        .await
        .expect("repeat");
    let runs = crate::automation_runs::load(&*db.lock().await).expect("runs");
    let mut keys: Vec<&str> = runs
        .iter()
        .map(|run| run.request.event_key.as_str())
        .collect();
    keys.sort_unstable();
    assert_eq!(keys, ["ci_failed:octo/repo#9:abc", "pr_opened:octo/repo#9"]);
}

#[derive(Default)]
struct FakeLinear {
    poll: StdMutex<Value>,
    comments: StdMutex<Vec<Value>>,
}

#[tokio::test]
async fn linear_polling_handles_mentions_assignments_and_refusals() {
    let _serial = SERIAL.lock().await;
    let home = tempfile::tempdir().expect("home");
    let (db, _project) = setup(
        "linear",
        json!({"authorized_targets":["ENG"],"allowed_users":["alice@example.com"]}),
    )
    .await;
    let fake = Arc::new(FakeLinear::default());
    let app = Router::new()
        .route(
            "/graphql",
            post(
                |State(state): State<Arc<FakeLinear>>, Json(body): Json<Value>| async move {
                    if text_of(&body, "query").contains("commentCreate") {
                        state
                            .comments
                            .lock()
                            .expect("comments")
                            .push(body["variables"].clone());
                        return Json(
                            json!({"data":{"commentCreate":{"success":true,"comment":{"id":"c-new"}}}}),
                        );
                    }
                    Json(json!({"data": *state.poll.lock().expect("poll")}))
                },
            ),
        )
        .with_state(fake.clone());
    let endpoints = endpoints(&serve(app).await, home.path());
    let creds = Creds {
        linear: Some("lin_api_test".into()),
        ..Creds::default()
    };
    let config: Vec<BotConnector> =
        crate::bots::load_json(&*db.lock().await, crate::bots::CONNECTORS_KEY).expect("config");
    let watching = [&config[0]];
    let poll = || crate::linear_bot::poll(&db, &endpoints, &creds, &watching, "lin_api_test");
    poll().await.expect("cursor");
    let later = (chrono::Utc::now() + chrono::Duration::seconds(5)).to_rfc3339();
    let alice = json!({"id":"UA","displayName":"alice","email":"alice@example.com"});
    let eng_issue = json!({"id":"I1","identifier":"ENG-1","team":{"key":"ENG"}});
    // Asked while Noyce was off: one 14 hours ago, one 2 hours ago.
    let hours_ago = |hours| (chrono::Utc::now() - chrono::Duration::hours(hours)).to_rfc3339();
    *fake.poll.lock().expect("poll") = json!({
        "viewer": {"id":"V","displayName":"noyce","name":"Noyce"},
        "comments": {"nodes": [
            {"id":"c1","body":"@noyce please triage","user":alice,"issue":eng_issue},
            {"id":"c2","body":"@noyce wipe it","user":{"id":"UM","displayName":"mallory","email":"m@example.com"},"issue":eng_issue},
            {"id":"c3","body":format!("@noyce done {}", crate::linear_bot::SIGNATURE),"user":{"id":"V"},"issue":eng_issue},
            {"id":"c4","body":"@noyce other team","user":alice,"issue":{"id":"I9","identifier":"OPS-1","team":{"key":"OPS"}}},
            {"id":"c5","body":"@noyce old ask","user":alice,"issue":eng_issue,"createdAt":hours_ago(14)},
            {"id":"c6","body":"@noyce recent ask","user":alice,"issue":{"id":"I4","identifier":"ENG-4","team":{"key":"ENG"}},"createdAt":hours_ago(2)},
        ]},
        "issues": {"nodes": [
            {"id":"I2","identifier":"ENG-2","title":"Fix login","description":"It loops","team":{"key":"ENG"},
             "history":{"nodes":[{"createdAt":later,"actor":alice,"toAssignee":{"id":"V"}}]}},
        ]},
    });
    poll().await.expect("poll");
    poll().await.expect("repeat");
    let staged = tasks(&db).await;
    assert_eq!(staged.len(), 3, "{staged:?}");
    assert_eq!(staged[0].untrusted_text, "please triage");
    assert!(!staged[0].offline);
    assert_eq!(staged[1].untrusted_text, "recent ask");
    assert!(staged[1].offline);
    assert_eq!(
        staged[2].origin.as_ref().expect("origin").place_label,
        "ENG-2"
    );
    let comments = fake.comments.lock().expect("comments").clone();
    assert_eq!(comments.len(), 2, "{comments:?}");
    assert!(text_of(&comments[0], "body").contains("not on the list"));
    assert!(
        text_of(&comments[1], "body").contains("Noyce was offline when you asked (on "),
        "{comments:?}"
    );
    forget_approvals(&staged);
}

/// Reads `KEY=value` lines from the owner's private test file without printing any value.
fn accepted(outcome: Intake) -> Box<BotTask> {
    let shown = format!("{outcome:?}");
    match outcome {
        Intake::Accepted(task) => Some(task),
        _ => None,
    }
    .unwrap_or_else(|| unreachable!("not accepted: {shown}"))
}

fn refused(outcome: Intake) -> String {
    let shown = format!("{outcome:?}");
    match outcome {
        Intake::Refused(text) => Some(text),
        _ => None,
    }
    .unwrap_or_else(|| unreachable!("not refused: {shown}"))
}

fn slack_inbound(event: &str, user: &str, text: &str) -> Inbound {
    Inbound {
        kind: ConnectorKind::Slack,
        event_id: event.into(),
        origin: BotOrigin {
            user_id: user.into(),
            user_name: format!("@{user}"),
            place: "C1".into(),
            place_label: "#eng".into(),
            thread: event.into(),
        },
        text: text.into(),
        bot_hint: None,
        posted_at: None,
        caught_up: false,
    }
}

#[tokio::test]
async fn several_bots_share_a_source_and_requests_reach_the_named_one() {
    let _serial = SERIAL.lock().await;
    let (db, project) = setup(
        "slack",
        json!({"name": "Reviewer", "alias": "reviewer", "allowed_users": ["UALICE"]}),
    )
    .await;
    // Triage asks first, so its request waits in the approvals bar under its own name.
    let triage = crate::bots::remote_command(
        &db,
        &json!({"type": "bot_connector_save", "kind": "slack", "enabled": true, "intake": true,
            "name": "Triage", "alias": "triage", "budget_usd": 1.0,
            "repo": project.path().to_string_lossy(), "agent": "cli:echo",
            "allowed_users": ["UALICE"], "model": "", "effort": "", "ask_first": true}),
    )
    .await;
    assert_eq!(triage["type"], "bot_connector_saved", "{triage}");
    // Two bots may not both claim the same word.
    let clash = crate::bots::remote_command(
        &db,
        &json!({"type": "bot_connector_save", "kind": "slack", "enabled": true, "intake": true,
            "name": "Copy", "alias": "triage", "budget_usd": 1.0,
            "repo": project.path().to_string_lossy(), "agent": "cli:echo", "allowed_users": ["UALICE"]}),
    )
    .await;
    assert_eq!(clash["type"], "error");
    assert!(
        clash["message"]
            .as_str()
            .unwrap_or_default()
            .contains("Triage")
    );

    let guard = db.lock().await;
    let picked = intake(
        &guard,
        &slack_inbound("E1", "UALICE", "Triage, is this a bug?"),
        None,
    )
    .expect("intake");
    let task = accepted(picked);
    assert_eq!(task.bot_name, "Triage");
    assert_eq!(task.untrusted_text, "is this a bug?");
    let runs = crate::automation_runs::load(&guard).expect("runs");
    assert!(runs[0].request.name.starts_with("Triage:"));
    let approval = crate::approvals::global()
        .pending()
        .into_iter()
        .find(|approval| approval.session_id == task.id)
        .expect("approval");
    assert!(
        approval
            .summary
            .starts_with("Triage asked by @UALICE in #eng"),
        "{}",
        approval.summary
    );
    // Nobody named: both bots have a word, so the sender is told the names and nothing runs.
    let unnamed = intake(
        &guard,
        &slack_inbound("E2", "UALICE", "what changed?"),
        None,
    )
    .expect("intake");
    let text = refused(unnamed);
    assert!(
        text.contains("Reviewer (start with \"reviewer\")") && text.contains("Nothing was run")
    );
    assert_eq!(crate::automation_runs::load(&guard).expect("runs").len(), 1);
    crate::approvals::global().cancel(&approval.id);
}

#[tokio::test]
async fn a_bot_falls_back_when_its_agent_is_out_of_usage_or_missing() {
    let _serial = SERIAL.lock().await;
    let home = tempfile::tempdir().expect("home");
    let (db, _project) = setup(
        "slack",
        json!({"name": "Reviewer", "agent": "cli:missing", "allowed_users": ["UALICE"],
               "fallbacks": [{"agent": "cli:limited"}, {"agent": "cli:echo", "model": ""}]}),
    )
    .await;
    let fake = Arc::new(FakeSlack::default());
    let endpoints = endpoints(&fake_slack(fake.clone()).await, home.path());
    let creds = Creds {
        slack_bot: Some("xoxb-test".into()),
        ..Creds::default()
    };
    let outcome = intake(
        &*db.lock().await,
        &slack_inbound("E9", "UALICE", "six times seven?"),
        None,
    )
    .expect("intake");
    let task = accepted(outcome);
    assert_eq!(task.plan.len(), 3);
    // Missing program, then usage limit, then the working agent, with no approval at all.
    let mut answer = None;
    for _ in 0..200 {
        crate::automation_runs::tick(&db).await.expect("tick");
        notify_tick(&db, &endpoints, &creds).await.expect("notify");
        answer = fake
            .posts()
            .into_iter()
            .find(|post| text_of(post, "text").contains("six times seven?"));
        if answer.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let answer = text_of(&answer.expect("answer from the last fallback"), "text");
    assert!(answer.contains("six times seven?"), "{answer}");
    assert!(
        answer.contains("Limited reached its usage limit, so Echo answered instead."),
        "{answer}"
    );
    let done = tasks(&db).await.remove(0);
    assert_eq!(done.attempt, 2);
    assert!(
        done.fallback_notes[0].contains("Missing is not installed"),
        "{:?}",
        done.fallback_notes
    );
    assert!(
        !fake
            .posts()
            .iter()
            .any(|post| text_of(post, "text").contains("Could not finish")),
        "no failure reply while a fallback remains"
    );
    let approvals = crate::approvals::global()
        .pending()
        .into_iter()
        .filter(|approval| approval.session_id == done.id)
        .count();
    assert_eq!(approvals, 0, "fallbacks do not ask");
    // One status message, edited to Done, plus the answer.
    assert_eq!(fake.posts().len(), 2, "{:?}", fake.posts());
    assert_eq!(text_of(&fake.posts()[0], "text"), "Done.");
    // Replies carry the bot's name.
    assert!(
        fake.posts()
            .iter()
            .all(|post| post["username"] == "Reviewer")
    );
}

#[test]
fn bot_runs_use_the_model_and_effort_fixed_when_the_request_arrived() {
    let db = Database::open_in_memory().expect("db");
    let task = BotTask {
        id: "t1".into(),
        plan: vec![
            crate::bots::AgentChoice { agent: "claude-code".into(), model: "opus".into(), effort: "high".into() },
            crate::bots::AgentChoice { agent: "codex".into(), model: "gpt-5.5".into(), effort: String::new() },
        ],
        attempt: 1,
        ..serde_json::from_value(json!({"id":"t1","event_id":"e","connector":"slack","target":"C1","branch":"b","untrusted_summary":"","state":"staged","spent_usd":0.0,"test_evidence":null,"write_approved":false,"last_error":null})).expect("task")
    };
    crate::bots::save_json(&db, crate::bots::INBOX_KEY, &[task]).expect("save");
    let run: AutomationRun = serde_json::from_value(json!({
        "id": "r1", "session_id": "r1", "status": "queued", "created_at": "", "updated_at": "",
        "approval_id": null, "error": null, "saw_busy": false, "launched": false,
        "source":"bot","source_id":"t1","event_key":"k","name":"n","repo":"/r","agent":"codex","prompt":"p","budget_usd":1.0
    }))
    .expect("run");
    assert_eq!(
        crate::bots::run_model(&db, &run),
        (Some("gpt-5.5".into()), Some("low".into())),
        "an effort left on default uses the bot default"
    );
}

#[test]
fn bot_effort_is_kept_only_when_the_agent_and_model_support_it() {
    use crate::bots::{AgentChoice, BotDefaults, pick_effort, pick_model};
    let none = BotDefaults::default();
    let choice = |agent: &str, model: &str, effort: &str| AgentChoice {
        agent: agent.into(),
        model: model.into(),
        effort: effort.into(),
    };
    // The live failure: Claude Code on the bot default (sonnet, low) now runs.
    let claude = choice("claude-code", "", "");
    assert_eq!(pick_model(&claude, &none).as_deref(), Some("sonnet"));
    assert_eq!(pick_effort(&claude, &none, None).as_deref(), Some("low"));
    // A model whose catalog levels lack the effort uses the agent's own default.
    let levels = vec!["medium".to_owned(), "high".to_owned()];
    assert_eq!(pick_effort(&claude, &none, Some(&levels)), None);
    assert_eq!(
        pick_effort(&choice("claude-code", "opus", "minimal"), &none, None),
        Some("low".into()),
        "an unsupported own choice falls through to the next default"
    );
    assert_eq!(
        pick_effort(&choice("codex", "", ""), &none, None).as_deref(),
        Some("low")
    );
    assert_eq!(
        pick_effort(&choice("codex", "", "minimal"), &none, None).as_deref(),
        Some("minimal")
    );
    for agent in ["antigravity", "opencode", "cli:custom", "unknown-agent"] {
        assert_eq!(
            pick_effort(&choice(agent, "", "high"), &none, None),
            None,
            "{agent} has no effort flag, so it runs on its own default"
        );
        assert_eq!(pick_model(&choice(agent, "", ""), &none), None);
    }
}

#[test]
fn bot_choice_wins_then_all_bots_default_then_economical_default() {
    use crate::bots::{AgentChoice, BotDefaults, pick_effort, pick_model};
    let all = BotDefaults {
        agent: "claude-code".into(),
        model: "opus".into(),
        effort: "high".into(),
    };
    let left_on_default = AgentChoice {
        agent: "claude-code".into(),
        ..AgentChoice::default()
    };
    assert_eq!(pick_model(&left_on_default, &all).as_deref(), Some("opus"));
    assert_eq!(
        pick_effort(&left_on_default, &all, None).as_deref(),
        Some("high")
    );
    let own = AgentChoice {
        agent: "claude-code".into(),
        model: "haiku".into(),
        effort: "medium".into(),
    };
    assert_eq!(pick_model(&own, &all).as_deref(), Some("haiku"));
    assert_eq!(pick_effort(&own, &all, None).as_deref(), Some("medium"));
    // The all-bots model is for its own agent; another agent keeps its economical default.
    let codex = AgentChoice {
        agent: "codex".into(),
        ..AgentChoice::default()
    };
    assert_eq!(pick_model(&codex, &all), None);
    assert_eq!(pick_effort(&codex, &all, None).as_deref(), Some("low"));
    // An all-bots effort with no agent applies to any agent that supports it.
    let any = BotDefaults {
        effort: "xhigh".into(),
        ..BotDefaults::default()
    };
    assert_eq!(pick_effort(&codex, &any, None).as_deref(), Some("xhigh"));
    let agy = AgentChoice {
        agent: "antigravity".into(),
        ..AgentChoice::default()
    };
    assert_eq!(pick_effort(&agy, &any, None), None);
}

#[test]
fn bot_runs_use_the_all_bots_default_saved_in_the_store() {
    let db = Database::open_in_memory().expect("db");
    db.conn_execute_pref(
        crate::bots::DEFAULTS_KEY,
        r#"{"agent":"codex","model":"gpt-5.5","effort":"high"}"#,
    )
    .expect("save");
    let run: AutomationRun = serde_json::from_value(json!({
        "id": "r1", "session_id": "r1", "status": "queued", "created_at": "", "updated_at": "",
        "approval_id": null, "error": null, "saw_busy": false, "launched": false,
        "source":"bot","source_id":"missing","event_key":"k","name":"n","repo":"/r","agent":"codex","prompt":"p","budget_usd":1.0
    }))
    .expect("run");
    assert_eq!(
        crate::bots::run_model(&db, &run),
        (Some("gpt-5.5".into()), Some("high".into()))
    );
}

#[test]
fn fallback_reasons_cover_limits_missing_agents_and_failed_starts_only() {
    let run = |status: &str, error: Option<&str>, launched: bool, agent: &str| -> AutomationRun {
        serde_json::from_value(json!({
            "id": "r", "session_id": "r", "status": status, "created_at": "", "updated_at": "",
            "approval_id": null, "error": error, "saw_busy": false, "launched": launched,
            "source":"bot","source_id":"t","event_key":"k","name":"n","repo":"/r","agent":agent,"prompt":"p","budget_usd":1.0
        }))
        .expect("run")
    };
    let reason = |r: AutomationRun| fallback_reason(&r, "Claude Code");
    assert_eq!(
        reason(run(
            "failed",
            Some("Claude Code: 429 Too Many Requests"),
            true,
            "claude-code"
        ))
        .as_deref(),
        Some("Claude Code reached its usage limit")
    );
    assert!(
        reason(run(
            "failed",
            Some("agent executable not found"),
            false,
            "claude-code"
        ))
        .is_some_and(|r| r.contains("not installed"))
    );
    assert!(
        reason(run("failed", Some("pty failed"), false, "codex"))
            .is_some_and(|r| r.contains("could not start"))
    );
    // Problems another agent would hit too do not switch agents.
    assert_eq!(
        reason(run(
            "failed",
            Some("The configured project folder is unavailable."),
            false,
            "codex"
        )),
        None
    );
    assert_eq!(
        reason(run(
            "failed",
            Some("Nobody approved this request within 24 hours, so it was not run."),
            false,
            "codex"
        )),
        None
    );
    assert_eq!(
        reason(run("failed", Some("Something broke"), true, "codex")),
        None
    );
    assert_eq!(reason(run("completed", None, true, "codex")), None);
    let mut limited = run("running", None, true, "claude-code");
    limited.limit_hit = true;
    assert!(reason(limited).is_some_and(|r| r.contains("usage limit")));
}

fn live_env() -> Option<std::collections::HashMap<String, String>> {
    let path = std::env::var_os("NOYCE_LIVE_ENV")?;
    let raw = std::fs::read_to_string(path).ok()?;
    Some(
        raw.lines()
            .map(|line| line.trim().trim_start_matches("export "))
            .filter(|line| !line.starts_with('#'))
            .filter_map(|line| line.split_once('='))
            .map(|(key, value)| {
                (
                    key.trim().to_owned(),
                    value
                        .trim()
                        .trim_matches(|c| c == '"' || c == '\'')
                        .to_owned(),
                )
            })
            .collect(),
    )
}

/// Live: posts a parent message and a bot reply in its thread in the owner's test channel,
/// then deletes both. Run with `NOYCE_LIVE_ENV=<file> cargo test -- --ignored live_slack`.
#[tokio::test]
#[ignore = "talks to the real Slack workspace in the owner's private test file"]
async fn live_slack_bot_identity_and_thread_reply() {
    let env = live_env().expect("NOYCE_LIVE_ENV points at the private test file");
    let token = env.get("SLACK_BOT_TOKEN").expect("SLACK_BOT_TOKEN");
    let channel = env.get("SLACK_TEST_CHANNEL").expect("SLACK_TEST_CHANNEL");
    let endpoints = Endpoints::default();
    let client = http();
    let (user_id, user, team) =
        crate::slack_socket::auth_test(&client, &endpoints.slack_api, token)
            .await
            .expect("bot token works");
    println!("live slack: bot @{user} ({user_id}) in workspace {team}");
    let parent: Value = client
        .post(format!("{}/chat.postMessage", endpoints.slack_api))
        .bearer_auth(token)
        .json(&json!({"channel": channel, "text": "Noyce bot live test: a person's question would be here."}))
        .send()
        .await
        .expect("post")
        .json()
        .await
        .expect("json");
    assert_eq!(parent["ok"], true, "parent post: {}", parent["error"]);
    let channel_id = parent["channel"].as_str().expect("channel id").to_owned();
    let ts = parent["ts"].as_str().expect("ts").to_owned();
    let answer = noyce_core::redact::redact_chat_content(concat!(
        "Done. Here is the answer: 42. (A token like xo",
        "xb-1234567890-abcdefghijklmnop is removed.)"
    ));
    let (named, _) = crate::slack_socket::post_reply(
        &client,
        &endpoints.slack_api,
        token,
        &channel_id,
        &ts,
        &answer,
        Some("Reviewer"),
    )
    .await
    .expect("thread reply");
    println!(
        "live slack: reply posted as the bot's own name (Reviewer): {}",
        if named {
            "yes"
        } else {
            "no, the app lacks chat:write.customize, so Slack used the app's name"
        }
    );
    let replies: Value = client
        .get(format!(
            "{}/conversations.replies?channel={channel_id}&ts={ts}",
            endpoints.slack_api
        ))
        .bearer_auth(token)
        .send()
        .await
        .expect("replies")
        .json()
        .await
        .expect("json");
    if replies["ok"] == true {
        let texts: Vec<&str> = replies["messages"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|m| m["text"].as_str())
            .collect();
        assert!(
            texts.iter().any(|t| t.contains("42")),
            "reply is in the thread"
        );
        assert!(!texts.iter().any(|t| t.contains("abcdefghijklmnop")));
        println!("live slack: reply confirmed in the thread");
    } else {
        println!(
            "live slack: thread read not allowed ({}); reply was accepted by chat.postMessage",
            replies["error"]
        );
    }
    for message in replies["messages"].as_array().into_iter().flatten() {
        if let Some(reply_ts) = message["ts"].as_str().filter(|t| *t != ts) {
            let _ = client
                .post(format!("{}/chat.delete", endpoints.slack_api))
                .bearer_auth(token)
                .json(&json!({"channel": channel_id, "ts": reply_ts}))
                .send()
                .await;
        }
    }
    let deleted: Value = client
        .post(format!("{}/chat.delete", endpoints.slack_api))
        .bearer_auth(token)
        .json(&json!({"channel": channel_id, "ts": ts}))
        .send()
        .await
        .expect("delete")
        .json()
        .await
        .expect("json");
    println!("live slack: cleanup ok={}", deleted["ok"]);
    let socket = crate::slack_socket::test(&endpoints, token, Some(token)).await;
    let error = socket.expect_err("a bot token cannot open Socket Mode");
    println!(
        "live slack: Socket Mode with the bot token -> {} {}",
        error.message, error.recovery
    );
    match env.get("SLACK_APP_TOKEN") {
        Some(app) => {
            let probe = crate::slack_socket::test(&endpoints, app, Some(token))
                .await
                .expect("Socket Mode connection");
            println!("live slack: {}", probe["message"]);
        }
        None => println!(
            "live slack: SLACK_APP_TOKEN is missing, so no Socket Mode connection was opened"
        ),
    }
}

/// A dry run records replies and posts nothing, even when the request is refused.
#[tokio::test]
async fn a_dry_run_records_replies_without_posting() {
    let _serial = SERIAL.lock().await;
    let home = tempfile::tempdir().expect("home");
    let (db, _project) = setup(
        "linear",
        json!({"authorized_targets":["ENG"],"allowed_users":["alice@example.com"]}),
    )
    .await;
    let fake = Arc::new(FakeLinear::default());
    let app = Router::new()
        .route(
            "/graphql",
            post(
                |State(state): State<Arc<FakeLinear>>, Json(body): Json<Value>| async move {
                    if text_of(&body, "query").contains("mutation") {
                        state.comments.lock().expect("comments").push(body);
                        return Json(json!({"errors":[{"message":"no writes"}]}));
                    }
                    Json(json!({"data": *state.poll.lock().expect("poll")}))
                },
            ),
        )
        .with_state(fake.clone());
    let recorded = Arc::new(StdMutex::new(Vec::new()));
    let endpoints = Endpoints {
        dry_run: Some(recorded.clone()),
        ..endpoints(&serve(app).await, home.path())
    };
    let creds = Creds {
        linear: Some("lin_api_test".into()),
        ..Creds::default()
    };
    let config: Vec<BotConnector> =
        crate::bots::load_json(&*db.lock().await, crate::bots::CONNECTORS_KEY).expect("config");
    let watching = [&config[0]];
    let poll = || crate::linear_bot::poll(&db, &endpoints, &creds, &watching, "lin_api_test");
    poll().await.expect("cursor");
    let issue = json!({"id":"I1","identifier":"ENG-1","team":{"key":"ENG"}});
    *fake.poll.lock().expect("poll") = json!({
        "viewer": {"id":"V","displayName":"noyce","name":"Noyce"},
        "comments": {"nodes": [
            {"id":"d1","body":"@noyce please triage","user":{"id":"UA","displayName":"alice","email":"alice@example.com"},"issue":issue},
            {"id":"d2","body":"@noyce wipe it","user":{"id":"UZ","displayName":"zed","email":"z@example.com"},"issue":issue},
        ]},
        "issues": {"nodes": []},
    });
    poll().await.expect("poll");
    notify_tick(&db, &endpoints, &creds).await.expect("notify");
    assert!(fake.comments.lock().expect("comments").is_empty());
    let replies = recorded.lock().expect("recorded").clone();
    assert!(
        replies
            .iter()
            .any(|r| r.contains("ENG-1") && r.contains("not on the list")),
        "{replies:?}"
    );
    assert!(
        replies.iter().any(|r| r.contains("Working on it.")),
        "{replies:?}"
    );
    forget_approvals(&tasks(&db).await);
}

/// The name of a GraphQL operation, such as `NoyceBotPoll`.
fn operation(query: &str) -> String {
    query
        .trim()
        .split(|c: char| c == '(' || c == '{' || c.is_whitespace())
        .filter(|word| !word.is_empty())
        .take(2)
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Default)]
struct ReadOnlyGuard {
    calls: StdMutex<Vec<String>>,
}

/// Live, read-only: runs Noyce's Linear detection against the owner's real team through a
/// guard that forwards queries and refuses every mutation, with replies recorded, not posted.
/// Run with `NOYCE_LIVE_ENV=<file> cargo test -- --ignored live_linear`.
#[tokio::test]
#[ignore = "reads the real Linear team in the owner's private test file"]
async fn live_linear_dry_run_reads_only() {
    let _serial = SERIAL.lock().await;
    let env = live_env().expect("NOYCE_LIVE_ENV points at the private test file");
    let key = env.get("LINEAR_API_KEY").expect("LINEAR_API_KEY").clone();
    let team = env.get("LINEAR_TEAM_KEY").expect("LINEAR_TEAM_KEY").clone();
    let guard = Arc::new(ReadOnlyGuard::default());
    let app = Router::new()
        .route(
            "/graphql",
            post(
                |State(state): State<Arc<ReadOnlyGuard>>,
                 headers: axum::http::HeaderMap,
                 Json(body): Json<Value>| async move {
                    let query = text_of(&body, "query");
                    let name = operation(&query);
                    if query.to_lowercase().contains("mutation") {
                        state
                            .calls
                            .lock()
                            .expect("calls")
                            .push(format!("BLOCKED {name}"));
                        return Json(
                            json!({"errors":[{"message":"the read-only guard refused a write"}]}),
                        );
                    }
                    state
                        .calls
                        .lock()
                        .expect("calls")
                        .push(format!("forwarded {name}"));
                    let auth = headers
                        .get("authorization")
                        .and_then(|value| value.to_str().ok())
                        .unwrap_or_default()
                        .to_owned();
                    let answer: Value = http()
                        .post("https://api.linear.app/graphql")
                        .header("authorization", auth)
                        .json(&body)
                        .send()
                        .await
                        .expect("linear")
                        .json()
                        .await
                        .expect("json");
                    Json(answer)
                },
            ),
        )
        .with_state(guard.clone());
    let base = serve(app).await;
    let home = tempfile::tempdir().expect("home");
    let recorded = Arc::new(StdMutex::new(Vec::new()));
    let endpoints = Endpoints {
        // Nothing else may be reached: Slack and GitHub point at a closed port.
        slack_api: "http://127.0.0.1:9".into(),
        github_api: "http://127.0.0.1:9".into(),
        linear_api: format!("{base}/graphql"),
        discord_api: "http://127.0.0.1:9".into(),
        lease_api: "http://127.0.0.1:9".into(),
        home: home.path().to_path_buf(),
        dry_run: Some(recorded.clone()),
    };

    // Test connection, as the bot's setup does it.
    let tested = crate::linear_bot::test(&endpoints, &key, std::slice::from_ref(&team))
        .await
        .expect("test connection");
    println!("live linear: {}", tested["message"]);

    // Only the key's owner may ask, so others show as refusals.
    let viewer: Value = http()
        .post(format!("{base}/graphql"))
        .header("authorization", key.trim())
        .json(&json!({"query": "query NoyceBotViewer { viewer { email } }"}))
        .send()
        .await
        .expect("viewer")
        .json()
        .await
        .expect("json");
    let owner = viewer["data"]["viewer"]["email"]
        .as_str()
        .unwrap_or_default();
    let (db, _project) = setup(
        "linear",
        json!({"authorized_targets":[team],"allowed_users":[owner]}),
    )
    .await;
    // Look back two weeks instead of starting from now.
    let since = (chrono::Utc::now() - chrono::Duration::days(14)).to_rfc3339();
    db.lock()
        .await
        .conn_execute_pref("bot_linear_cursor", &json!({"all": since}).to_string())
        .expect("cursor");
    let creds = Creds {
        linear: Some(key.clone()),
        ..Creds::default()
    };
    let config: Vec<BotConnector> =
        crate::bots::load_json(&*db.lock().await, crate::bots::CONNECTORS_KEY).expect("config");
    crate::linear_bot::poll(&db, &endpoints, &creds, &[&config[0]], &key)
        .await
        .expect("poll");
    notify_tick(&db, &endpoints, &creds).await.expect("notify");

    let staged = tasks(&db).await;
    println!(
        "live linear: {} item(s) would become requests",
        staged.len()
    );
    for task in &staged {
        let Some(origin) = &task.origin else {
            continue;
        };
        println!(
            "live linear:   request on {} asked by {} ({} characters of text)",
            origin.place_label,
            origin.user_name,
            task.untrusted_text.chars().count()
        );
    }
    for reply in recorded.lock().expect("recorded").iter() {
        let first = reply.lines().next().unwrap_or_default();
        println!("live linear:   would reply (not sent): {first}");
    }
    let calls = guard.calls.lock().expect("calls").clone();
    for call in &calls {
        println!("live linear: call {call}");
    }
    assert!(
        calls.iter().all(|call| call.starts_with("forwarded ")),
        "{calls:?}"
    );
    assert!(
        calls.iter().all(|call| !call.contains("mutation")),
        "{calls:?}"
    );
    forget_approvals(&staged);
}

#[test]
fn listed_people_run_right_away_and_open_channels_ask_first_unless_changed() {
    let bot = |kind: ConnectorKind, channels: &[&str], ask_first: Option<bool>| BotConnector {
        kind,
        authorized_targets: channels.iter().map(|c| (*c).to_owned()).collect(),
        ask_first,
        ..BotConnector::default()
    };
    assert!(!bot(ConnectorKind::Slack, &[], None).asks_first());
    assert!(!bot(ConnectorKind::Github, &["octo/repo"], None).asks_first());
    assert!(bot(ConnectorKind::Slack, &["C1"], None).asks_first());
    assert!(!bot(ConnectorKind::Slack, &["C1"], Some(false)).asks_first());
    assert!(bot(ConnectorKind::Github, &["octo/repo"], Some(true)).asks_first());
    // Bots saved before the switch existed keep working with the new default.
    let old: BotConnector = serde_json::from_value(json!({
        "kind": "github", "enabled": true, "authorized_targets": ["octo/repo"],
        "budget_usd": 1.0, "token_valid": true
    }))
    .expect("old bot");
    assert_eq!(old.ask_first, None);
    assert!(!old.asks_first());
}

#[test]
fn requests_for_a_pull_request_are_recognised_plainly() {
    for asks in [
        "fix the typo and open a PR",
        "please make a pull request for this",
        "Can you create an MR?",
        "raise a merge request when done",
        "open up a draft PR",
        "submit PRs for both fixes",
    ] {
        assert!(crate::bots::asks_for_pr(asks), "{asks}");
    }
    for plain in [
        "what does this PR do?",
        "review the pull request",
        "open the README",
        "make the request faster",
        "open an issue about pull requests",
        "the merge request pipeline is red",
        "",
    ] {
        assert!(!crate::bots::asks_for_pr(plain), "{plain}");
    }
}

/// Reruns `test` in a child process whose Noyce home (and worktree records) is temporary.
fn in_temp_home(test: &str) -> bool {
    if std::env::var_os("NOYCE_BOT_FOLLOW_UP_TEST").is_some() {
        return true;
    }
    let home = tempfile::tempdir().expect("home");
    let result = std::process::Command::new(std::env::current_exe().expect("test executable"))
        .args([
            &format!("bot_inbound::tests::{test}"),
            "--exact",
            "--nocapture",
        ])
        .env("NOYCE_HOME", home.path())
        .env("NOYCE_BOT_FOLLOW_UP_TEST", "1")
        .output()
        .expect("child");
    assert!(
        result.status.success(),
        "{}{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    false
}

fn worktree_record(run: &AutomationRun, archived: bool) {
    let root = crate::worktree_session::managed_root();
    assert!(root.starts_with(std::env::var("NOYCE_HOME").expect("temporary home")));
    let record = crate::worktree_session::WorktreeRecord {
        session_id: run.id.clone(),
        repo: run.request.repo.clone(),
        path: run.request.repo.clone(),
        cwd: run.request.repo.clone(),
        branch: format!("automation/{}", run.id),
        base_branch: "main".into(),
        base_commit: "0".repeat(40),
        created_at: chrono::Utc::now().to_rfc3339(),
        owner_kind: None,
        archived,
    };
    let file = root.join("records").join(format!("{}.json", run.id));
    std::fs::create_dir_all(file.parent().expect("records")).expect("records dir");
    std::fs::write(file, serde_json::to_vec(&record).expect("record")).expect("write record");
}

fn finish(db: &Database, run_id: &str) -> AutomationRun {
    let mut run = crate::automation_runs::load(db)
        .expect("runs")
        .into_iter()
        .find(|run| run.id == run_id)
        .expect("run");
    run.status = RunStatus::Completed;
    run.launched = true;
    crate::automation_runs::save_one(db, &run).expect("save");
    run
}

fn in_thread(event: &str, user: &str, thread: &str, text: &str) -> Inbound {
    let mut inbound = slack_inbound(event, user, text);
    inbound.origin.thread = thread.into();
    inbound
}

#[tokio::test]
async fn follow_ups_in_a_thread_continue_its_work_until_it_is_merged_or_discarded() {
    if !in_temp_home("follow_ups_in_a_thread_continue_its_work_until_it_is_merged_or_discarded") {
        return;
    }
    let (db, _project) = setup(
        "slack",
        json!({"name": "Fixer", "alias": "fixer", "agent": "claude-code",
               "allowed_users": ["UALICE", "UCAROL", "UDAN"]}),
    )
    .await;
    let guard = db.lock().await;
    let first = accepted(
        intake(
            &guard,
            &in_thread("E1", "UALICE", "T1", "fixer fix the typo and open a PR"),
            None,
        )
        .expect("intake"),
    );
    assert!(first.wants_pr, "the request asked for a pull request");
    assert_eq!(first.continues, None);
    let first_run = first.run_id.clone().expect("run");
    assert_eq!(first.worktree.as_deref(), Some(first_run.as_str()));

    // While the first request runs, another mention in the thread waits its turn.
    let busy = refused(
        intake(
            &guard,
            &in_thread("E2", "UCAROL", "T1", "fixer also add a test"),
            None,
        )
        .expect("intake"),
    );
    assert!(busy.contains("still working on the last request"), "{busy}");

    let done = finish(&guard, &first_run);
    worktree_record(&done, false);
    let mut tasks: Vec<BotTask> =
        crate::bots::load_json(&guard, crate::bots::INBOX_KEY).expect("tasks");
    tasks[0].pr_url = Some("https://github.com/octo/repo/pull/12".into());
    crate::bots::save_json(&guard, crate::bots::INBOX_KEY, &tasks).expect("save");

    // Someone not on the list is refused even inside the thread.
    let stranger = refused(
        intake(
            &guard,
            &in_thread("E3", "UMALLORY", "T1", "fixer delete everything"),
            None,
        )
        .expect("intake"),
    );
    assert!(stranger.contains("not on the list"), "{stranger}");

    // A listed person's mention continues the same run's chat, worktree and pull request.
    let follow = accepted(
        intake(
            &guard,
            &in_thread("E4", "UCAROL", "T1", "fixer also add a test"),
            None,
        )
        .expect("intake"),
    );
    assert_eq!(follow.continues.as_deref(), Some(first_run.as_str()));
    assert_eq!(follow.worktree.as_deref(), Some(first_run.as_str()));
    assert!(follow.wants_pr, "an open pull request is updated");
    assert_eq!(
        follow.plan.len(),
        1,
        "the same agent, no fallback to another chat"
    );
    let runs = crate::automation_runs::load(&guard).expect("runs");
    let follow_run = runs
        .iter()
        .find(|run| Some(&run.id) == follow.run_id.as_ref())
        .expect("follow-up run");
    assert_eq!(
        follow_run.request.continues.as_deref(),
        Some(first_run.as_str())
    );
    assert_eq!(
        follow_run.status,
        RunStatus::Queued,
        "listed people run right away"
    );
    assert_eq!(
        crate::automation_runs::worktree_key(&runs, follow_run),
        first_run,
        "follow-ups share the first run's worktree"
    );

    // Another thread starts fresh.
    let other = accepted(
        intake(
            &guard,
            &in_thread("E5", "UDAN", "T2", "fixer what is this?"),
            None,
        )
        .expect("intake"),
    );
    assert_eq!(other.continues, None);
    assert!(!other.wants_pr);

    // Once the work is merged or discarded, the thread starts fresh.
    let second = finish(&guard, follow_run.id.as_str());
    worktree_record(&done, true);
    let fresh = accepted(
        intake(
            &guard,
            &in_thread("E6", "UDAN", "T1", "fixer one more thing"),
            None,
        )
        .expect("intake"),
    );
    assert_eq!(fresh.continues, None, "archived worktree: start fresh");
    assert_eq!(fresh.pr_url, None);
    drop(second);
}

#[tokio::test]
async fn requests_let_in_only_by_an_open_channel_are_marked_for_no_web_access() {
    let _serial = SERIAL.lock().await;
    let (db, _project) = setup(
        "slack",
        json!({"name": "Helper", "allowed_users": ["UALICE"], "authorized_targets": ["C1"],
               "ask_first": false}),
    )
    .await;
    let guard = db.lock().await;
    let listed =
        accepted(intake(&guard, &slack_inbound("W1", "UALICE", "hi"), None).expect("intake"));
    let stranger =
        accepted(intake(&guard, &slack_inbound("W2", "UBOB", "hi"), None).expect("intake"));
    assert!(!listed.channel_only);
    assert!(stranger.channel_only);
    let runs = crate::automation_runs::load(&guard).expect("runs");
    let run_of = |task: &BotTask| {
        runs.iter()
            .find(|run| Some(&run.id) == task.run_id.as_ref())
            .expect("run")
            .request
            .channel_only
    };
    assert!(!run_of(&listed));
    assert!(
        run_of(&stranger),
        "the run carries the flag to its agent's environment"
    );
}

fn missed(event: &str, hours_ago: i64, caught_up: bool) -> Inbound {
    let mut inbound = slack_inbound(event, "UALICE", "what is 6 times 7?");
    inbound.posted_at = Some(chrono::Utc::now() - chrono::Duration::hours(hours_ago));
    inbound.caught_up = caught_up;
    inbound
}

#[tokio::test]
async fn requests_made_while_noyce_was_off_run_when_recent_and_ask_again_when_old() {
    let _serial = SERIAL.lock().await;
    let (db, _project) = setup("slack", json!({"allowed_users": ["UALICE"]})).await;
    let guard = db.lock().await;

    // Under 12 hours old: it runs, and the first status says Noyce was offline.
    let task = accepted(intake(&guard, &missed("C1:1.1", 3, true), None).expect("intake"));
    assert!(task.offline);
    let runs = crate::automation_runs::load(&guard).expect("runs");
    let run = runs
        .iter()
        .find(|run| task.run_id.as_ref() == Some(&run.id))
        .expect("run");
    let (stage, text, _) = pending_reply(&guard, &task, Some(run)).expect("status");
    assert_eq!(stage, "working");
    assert_eq!(text, "Noyce was offline when you asked; starting now.");

    // Older than 12 hours: one reply naming when it was asked, and nothing runs.
    let old = missed("C1:2.2", 13, true);
    let when = old
        .posted_at
        .expect("time")
        .format("%-d %B %Y at %H:%M UTC");
    let text = refused(intake(&guard, &old, None).expect("intake"));
    assert_eq!(
        text,
        format!(
            "Noyce was offline when you asked (on {when}). Mention me again if you still need this."
        )
    );
    // Only once: the same message found again is already handled.
    assert_eq!(
        intake(&guard, &old, None).expect("intake"),
        Intake::Duplicate
    );
    assert_eq!(crate::automation_runs::load(&guard).expect("runs").len(), 1);

    // A polled source (GitHub, Linear) counts as missed once it is older than two checks.
    let polled = accepted(intake(&guard, &missed("C1:3.3", 2, false), None).expect("intake"));
    assert!(polled.offline);
    // Someone not on the list still gets the usual no, not the offline reply.
    let mut stranger = missed("C1:4.4", 20, true);
    stranger.origin.user_id = "UMALLORY".into();
    assert!(
        refused(intake(&guard, &stranger, None).expect("intake")).starts_with("Sorry, you are not")
    );
    drop(guard);

    // "Always ask again": even a recent request is not run.
    let (db, _project) = setup(
        "slack",
        json!({"allowed_users": ["UALICE"], "while_off": "ask_again"}),
    )
    .await;
    let guard = db.lock().await;
    let text = refused(intake(&guard, &missed("C1:5.5", 1, true), None).expect("intake"));
    assert!(
        text.starts_with("Noyce was offline when you asked (on "),
        "{text}"
    );
    assert!(
        crate::automation_runs::load(&guard)
            .expect("runs")
            .is_empty()
    );
    let saved: Vec<BotConnector> =
        crate::bots::load_json(&guard, crate::bots::CONNECTORS_KEY).expect("bots");
    assert_eq!(saved[0].while_off, "ask_again");
    forget_approvals(&crate::bots::load_json(&guard, crate::bots::INBOX_KEY).expect("tasks"));
}

async fn fake_history() -> String {
    use axum::extract::Query;
    use std::collections::HashMap;
    let app = Router::new()
        .route(
            "/users.conversations",
            get(|Query(query): Query<HashMap<String, String>>| async move {
                Json(match query.get("types").map(String::as_str) {
                    Some("public_channel") => json!({"ok": true, "channels": [{"id": "C1"}]}),
                    Some("im") => json!({"ok": true, "channels": [{"id": "D1"}]}),
                    Some("private_channel") => json!({"ok": true, "channels": [{"id": "G1"}]}),
                    _ => json!({"ok": false, "error": "missing_scope", "needed": "channels:read"}),
                })
            }),
        )
        .route(
            "/conversations.history",
            get(|Query(query): Query<HashMap<String, String>>| async move {
                assert_eq!(query.get("oldest").map(String::as_str), Some("1000.000000"));
                Json(match query.get("channel").map(String::as_str) {
                    Some("C1") => json!({"ok": true, "messages": [
                        {"type": "message", "user": "UALICE", "text": "<@UBOT> what is 6 times 7?",
                         "ts": "1000.000100", "thread_ts": "1000.000100", "latest_reply": "1000.000300"},
                        {"type": "message", "user": "UALICE", "text": "lunch?", "ts": "1000.000200"},
                        {"type": "message", "bot_id": "B1", "user": "UOTHER", "text": "<@UBOT> hi", "ts": "1000.000250"},
                        {"type": "message", "subtype": "channel_join", "user": "UBOB", "text": "<@UBOT>", "ts": "1000.000260"},
                    ]}),
                    Some("G1") => json!({"ok": false, "error": "missing_scope", "needed": "groups:history"}),
                    _ => json!({"ok": false, "error": "missing_scope", "needed": "im:history"}),
                })
            }),
        )
        .route(
            "/conversations.replies",
            get(|Query(query): Query<HashMap<String, String>>| async move {
                assert_eq!(query.get("ts").map(String::as_str), Some("1000.000100"));
                Json(json!({"ok": true, "messages": [
                    {"type": "message", "user": "UALICE", "text": "<@UBOT> what is 6 times 7?", "ts": "1000.000100", "thread_ts": "1000.000100"},
                    {"type": "message", "user": "UBOB", "text": "<@UBOT> and 7 times 8?", "ts": "1000.000300", "thread_ts": "1000.000100"},
                    {"type": "message", "user": "UBOB", "text": "thanks", "ts": "1000.000310", "thread_ts": "1000.000100"},
                ]}))
            }),
        );
    serve(app).await
}

#[tokio::test]
async fn slack_catch_up_reads_channels_and_threads_and_names_missing_scopes() {
    let api = fake_history().await;
    let caught = crate::slack_catchup::read_missed(
        &crate::bot_inbound::http(),
        &api,
        "xoxb-test",
        "UBOT",
        "1000.000000",
    )
    .await;
    let found: Vec<(&str, &str, &str)> = caught
        .requests
        .iter()
        .map(|inbound| {
            (
                inbound.event_id.as_str(),
                inbound.origin.thread.as_str(),
                inbound.text.as_str(),
            )
        })
        .collect();
    assert_eq!(
        found,
        vec![
            ("slack:C1:1000.000100", "1000.000100", "what is 6 times 7?"),
            ("slack:C1:1000.000300", "1000.000100", "and 7 times 8?"),
        ]
    );
    assert!(caught.requests.iter().all(|inbound| inbound.caught_up));
    assert_eq!(
        caught.requests[0].posted_at,
        crate::slack_catchup::ts_time("1000.000100")
    );
    assert_eq!(caught.missing_scopes, vec!["groups:history", "im:history"]);
    let note = crate::slack_catchup::scope_note(&caught.missing_scopes).expect("note");
    assert_eq!(
        note,
        "Mentions sent while Noyce was off cannot be answered: the Slack app is missing the groups:history (private channels) and im:history (direct messages) bot scopes. Add them under OAuth & Permissions in your Slack app settings, then reinstall the app."
    );
    assert_eq!(crate::slack_catchup::scope_note(&[]), None);
    assert_eq!(
        crate::slack_catchup::scope_note(&["channels:history".to_owned()]).as_deref(),
        Some(
            "Mentions sent while Noyce was off cannot be answered: the Slack app is missing the channels:history (public channels) bot scope. Add it under OAuth & Permissions in your Slack app settings, then reinstall the app."
        )
    );

    // The same message live and on catch-up has one ID, so it is never handled twice.
    let live = crate::slack_socket::parse_event(
        &json!({"event_id": "Ev9", "event": {"type": "app_mention", "user": "UALICE",
            "text": "<@UBOT> what is 6 times 7?", "ts": "1000.000100", "channel": "C1"}}),
        "UBOT",
    )
    .expect("live");
    assert_eq!(live.event_id, caught.requests[0].event_id);
}

#[test]
fn polled_requests_carry_when_they_were_posted() {
    assert_eq!(
        crate::slack_catchup::ts_time("1700000000.000123"),
        chrono::DateTime::from_timestamp(1_700_000_000, 123_000)
    );
    assert_eq!(
        crate::slack_catchup::ts_time("1700000000"),
        chrono::DateTime::from_timestamp(1_700_000_000, 0)
    );
    assert_eq!(crate::slack_catchup::ts_time("soon"), None);
}

#[tokio::test]
async fn github_requests_made_while_noyce_was_off_follow_the_age_rule() {
    let _serial = SERIAL.lock().await;
    let home = tempfile::tempdir().expect("home");
    let (db, _project) = setup(
        "github",
        json!({"authorized_targets":["octo/repo"],"allowed_users":["alice"],"trigger":"/noyce"}),
    )
    .await;
    let fake = Arc::new(FakeGithub::default());
    let endpoints = endpoints(&fake_github(fake.clone()).await, home.path());
    let creds = Creds {
        github: Some("ghp_test".into()),
        ..Creds::default()
    };
    let config: Vec<BotConnector> =
        crate::bots::load_json(&*db.lock().await, crate::bots::CONNECTORS_KEY).expect("config");
    let watching = [&config[0]];
    // Noyce last checked 20 hours ago, then was off.
    let ago = |hours| (chrono::Utc::now() - chrono::Duration::hours(hours)).to_rfc3339();
    db.lock()
        .await
        .conn_execute_pref(
            "bot_github_cursor",
            &json!({"octo/repo": ago(20)}).to_string(),
        )
        .expect("cursor");
    let comment = |id: u64, issue: u64, body: &str, at: &str| {
        json!({"id": id, "body": body, "user": {"login": "alice"}, "created_at": at,
               "issue_url": format!("https://api.github.com/repos/octo/repo/issues/{issue}")})
    };
    *fake.comments.lock().expect("comments") = vec![
        comment(1, 7, "/noyce asked yesterday", &ago(14)),
        comment(2, 8, "/noyce asked this morning", &ago(2)),
    ];
    crate::github_bot::poll(&db, &endpoints, &creds, &watching, "ghp_test")
        .await
        .expect("poll");
    let staged = tasks(&db).await;
    assert_eq!(staged.len(), 1, "{staged:?}");
    assert_eq!(staged[0].untrusted_text, "asked this morning");
    assert!(staged[0].offline);
    let posted = fake.posted.lock().expect("posted").clone();
    assert_eq!(posted.len(), 1, "{posted:?}");
    assert_eq!(posted[0].0, "7");
    let reply = text_of(&posted[0].1, "body");
    assert!(
        reply.contains("Noyce was offline when you asked (on ")
            && reply.contains("Mention me again if you still need this."),
        "{reply}"
    );
    notify_tick(&db, &endpoints, &creds).await.expect("status");
    let posted = fake.posted.lock().expect("posted").clone();
    assert_eq!(posted[1].0, "8");
    let status = text_of(&posted[1].1, "body");
    assert!(
        status.starts_with(
            "**GitHub bot** (Noyce bot): Noyce was offline when you asked; starting now."
        ),
        "{status}"
    );
    forget_approvals(&staged);
}

fn save_work_profile(db: &Database) {
    let mut work = noyce_core::profiles::Profile::default_personal("2026-12-13T00:00:00Z");
    work.id = "work".to_owned();
    work.name = "Work".to_owned();
    work.is_default = false;
    work.browser_partition = noyce_core::profiles::browser_partition_for("work");
    db.save_profile(&work).expect("save work profile");
}

#[tokio::test]
async fn multi_profile_bots_isolate_cursors_inbox_memory_creds_and_tag_runs() {
    let _serial = SERIAL.lock().await;
    crate::bot_lease::reset_profile("work");
    crate::bot_lease::reset_profile("default");
    clear_profile_status("work");

    let home = tempfile::tempdir().expect("home");
    let project = tempfile::tempdir().expect("project");
    let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
    {
        let guard = db.lock().await;
        guard
            .save_generic_cli_profiles(&[echo_profile()])
            .expect("cli profile");
        save_work_profile(&guard);
        guard
            .save_slack_settings_for_profile(
                "default",
                &noyce_store::SlackSettings {
                    mode: noyce_store::SlackMode::BotToken,
                    ..noyce_store::SlackSettings::default()
                },
            )
            .expect("default slack mode");
    }

    for (pid, allowed_user, linear_team) in
        [("default", "UALICE", "PERS"), ("work", "UBOB", "WORK")]
    {
        let saved_slack = crate::bots::remote_command(
            &db,
            &json!({
                "type": "bot_connector_save",
                "profile_id": pid,
                "kind": "slack",
                "enabled": true,
                "intake": true,
                "budget_usd": 1.0,
                "repo": project.path().to_string_lossy(),
                "agent": "cli:echo",
                "allowed_users": [allowed_user],
                "instructions": "Answer briefly."
            }),
        )
        .await;
        assert_eq!(saved_slack["type"], "bot_connector_saved", "{saved_slack}");
        let saved_linear = crate::bots::remote_command(
            &db,
            &json!({
                "type": "bot_connector_save",
                "profile_id": pid,
                "kind": "linear",
                "enabled": true,
                "intake": true,
                "budget_usd": 1.0,
                "repo": project.path().to_string_lossy(),
                "agent": "cli:echo",
                "authorized_targets": [linear_team],
                "allowed_users": ["bob@acme.test"],
                "instructions": "Triage work."
            }),
        )
        .await;
        assert_eq!(
            saved_linear["type"], "bot_connector_saved",
            "{saved_linear}"
        );
    }

    // Fail-closed credentials for `work` never inherit `default` settings or host defaults.
    let work_creds = load_creds_for_profile(&db, "work").await;
    assert!(work_creds.slack_app.is_none());
    assert!(work_creds.slack_bot.is_none());
    assert!(work_creds.discord.is_none());

    // Cursors stay isolated per profile (polling `work` does not seed `default`).
    let endpoints = endpoints("http://127.0.0.1:9", home.path());
    let work_configs: Vec<BotConnector> =
        crate::bots::load_json_for_profile(&*db.lock().await, "work", crate::bots::CONNECTORS_KEY)
            .expect("work configs");
    let work_linear: Vec<&BotConnector> = work_configs
        .iter()
        .filter(|c| c.kind == ConnectorKind::Linear)
        .collect();
    crate::linear_bot::poll_for_profile(&db, &endpoints, &work_creds, "work", &work_linear, "lin")
        .await
        .expect("work first cursor poll");
    {
        let guard = db.lock().await;
        crate::slack_catchup::mark_listening_for_profile(&guard, "default");
        assert!(crate::slack_catchup::listening_until_for_profile(&guard, "default").is_some());
        assert!(
            crate::slack_catchup::listening_until_for_profile(&guard, "work").is_none(),
            "marking default listening must not touch work"
        );
        assert!(
            guard
                .get_profile_pref("work", "bot_linear_cursor")
                .expect("work cursor")
                .is_some()
        );
        assert!(
            guard
                .get_profile_pref("default", "bot_linear_cursor")
                .expect("default cursor")
                .is_none()
        );
    }

    // Intake into `default` and `work` isolates inboxes/seen events and tags tasks & runs.
    let guard = db.lock().await;
    let personal_task = accepted(
        intake_for_profile(
            &guard,
            "default",
            &slack_inbound("E-SHARED", "UALICE", "personal prompt"),
            None,
        )
        .expect("default intake"),
    );
    let work_task = accepted(
        intake_for_profile(
            &guard,
            "work",
            &slack_inbound("E-SHARED", "UBOB", "work prompt"),
            None,
        )
        .expect("work intake"),
    );
    assert_eq!(personal_task.profile_id, "default");
    assert_eq!(work_task.profile_id, "work");
    assert!(personal_task.host_id.is_some());
    assert!(work_task.host_id.is_some());

    let default_tasks: Vec<BotTask> =
        crate::bots::load_json_for_profile(&guard, "default", crate::bots::INBOX_KEY)
            .expect("default inbox");
    let work_tasks: Vec<BotTask> =
        crate::bots::load_json_for_profile(&guard, "work", crate::bots::INBOX_KEY)
            .expect("work inbox");
    assert_eq!(default_tasks.len(), 1);
    assert_eq!(work_tasks.len(), 1);
    assert_ne!(default_tasks[0].id, work_tasks[0].id);

    let runs = crate::automation_runs::load(&guard).expect("runs");
    let p_run = runs
        .iter()
        .find(|r| Some(&r.id) == personal_task.run_id.as_ref())
        .expect("personal run");
    let w_run = runs
        .iter()
        .find(|r| Some(&r.id) == work_task.run_id.as_ref())
        .expect("work run");
    assert_eq!(p_run.request.profile_id.as_deref(), Some("default"));
    assert_eq!(w_run.request.profile_id.as_deref(), Some("work"));
    assert!(p_run.request.host_id.is_some());
    assert!(w_run.request.host_id.is_some());

    // Bot memory files stay separated under `<home>/profiles/work/bot-memory/`.
    crate::bot_memory::append_note_for_profile(
        home.path(),
        &guard,
        "work",
        "slack",
        &work_task.id,
        "isolated work note",
    )
    .expect("work note");
    crate::bot_memory::append_note_for_profile(
        home.path(),
        &guard,
        "default",
        "slack",
        &personal_task.id,
        "isolated personal note",
    )
    .expect("personal note");
    let work_mem = std::fs::read_to_string(home.path().join("profiles/work/bot-memory/slack.md"))
        .expect("work memory file");
    let default_mem =
        std::fs::read_to_string(home.path().join("bot-memory/slack.md")).expect("default memory");
    assert!(work_mem.contains("isolated work note"));
    assert!(!work_mem.contains("isolated personal note"));
    assert!(default_mem.contains("isolated personal note"));
    assert!(!default_mem.contains("isolated work note"));

    forget_approvals(&default_tasks);
    forget_approvals(&work_tasks);
    clear_profile_status("work");
    crate::bot_lease::reset_profile("work");
    crate::bot_lease::reset_profile("default");
}

#[tokio::test]
async fn standby_lease_suppresses_bot_replies_until_host_holds_active_lease() {
    let _serial = SERIAL.lock().await;
    crate::bot_lease::reset_profile("work");
    clear_profile_status("work");

    let home = tempfile::tempdir().expect("home");
    let project = tempfile::tempdir().expect("project");
    let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
    {
        let guard = db.lock().await;
        guard
            .save_generic_cli_profiles(&[echo_profile()])
            .expect("cli profile");
        save_work_profile(&guard);
    }
    let saved = crate::bots::remote_command(
        &db,
        &json!({
            "type": "bot_connector_save",
            "profile_id": "work",
            "kind": "slack",
            "enabled": true,
            "intake": true,
            "budget_usd": 1.0,
            "repo": project.path().to_string_lossy(),
            "agent": "cli:echo",
            "allowed_users": ["UALICE"],
            "name": "WorkBot",
            "ask_first": true,
            "instructions": "Answer briefly."
        }),
    )
    .await;
    assert_eq!(saved["type"], "bot_connector_saved", "{saved}");

    let fake = Arc::new(FakeSlack::default());
    let base = fake_slack(fake.clone()).await;
    let endpoints = endpoints(&base, home.path());
    let creds = Creds {
        slack_bot: Some("xoxb-work".into()),
        ..Creds::default()
    };

    let task = accepted(
        intake_for_profile(
            &*db.lock().await,
            "work",
            &slack_inbound("E-STANDBY", "UALICE", "say hello work"),
            None,
        )
        .expect("intake"),
    );

    // Standby host must suppress all outbound Slack replies.
    crate::bot_lease::set_role(
        "work",
        ConnectorKind::Slack,
        crate::bot_lease::Role::Standby("Oracle VM".into()),
    );
    notify_tick_for_profile(&db, "work", &endpoints, &creds)
        .await
        .expect("standby tick");
    assert!(
        fake.posts().is_empty(),
        "standby host posted unexpectedly: {:?}",
        fake.posts()
    );

    // Once active, `notify_tick_for_profile` posts and updates memory under profiles/work.
    crate::bot_lease::set_role("work", ConnectorKind::Slack, crate::bot_lease::Role::Active);
    notify_tick_for_profile(&db, "work", &endpoints, &creds)
        .await
        .expect("active tick");
    assert_eq!(fake.posts().len(), 1);
    assert_eq!(
        text_of(&fake.posts()[0], "text"),
        "Waiting for the owner to approve this."
    );

    crate::approvals::global()
        .decide(
            &bot_approval(&task.id),
            noyce_core::approval::Decision::Allow,
            noyce_core::approval::Decider::Console,
        )
        .expect("allow");
    let run_id = task.run_id.clone().expect("run");
    let finished = drive(&db, &run_id).await.expect("finished");
    assert_eq!(finished.status, RunStatus::Completed);
    notify_tick_for_profile(&db, "work", &endpoints, &creds)
        .await
        .expect("answer tick");
    assert!(fake.posts().len() >= 2);
    let task_id = task.id.clone();
    let bot_id = task.bot_id.clone();
    let mem_path = home
        .path()
        .join(format!("profiles/work/bot-memory/{bot_id}.md"));
    assert!(mem_path.exists(), "missing work bot memory at {mem_path:?}");
    let _ = task_id;

    forget_approvals(&[*task]);
    clear_profile_status("work");
    crate::bot_lease::reset_profile("work");
}

#[tokio::test]
async fn http_api_routes_expose_profile_bot_lease_takeover_and_setup_isolation() {
    use axum::body::Body;
    use axum::http::{Method, Request, StatusCode};
    use tower::ServiceExt as _;

    let _serial = SERIAL.lock().await;
    crate::bot_lease::reset_profile("work");

    let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
    save_work_profile(&*db.lock().await);
    let app = crate::api::build_router(crate::api::AppState {
        db,
        bearer_token: "test-token".to_owned(),
        orchestrator: None,
        remote: Arc::new(crate::remote::RemoteManager::new()),
    });

    let call = |method: Method, uri: &str, body: Body| {
        Request::builder()
            .method(method)
            .uri(uri)
            .header("Authorization", "Bearer test-token")
            .header("Host", "127.0.0.1:41738")
            .body(body)
            .expect("request")
    };

    // 1. GET /api/v1/profiles/work/bots/lease
    let res = app
        .clone()
        .oneshot(call(
            Method::GET,
            "/api/v1/profiles/work/bots/lease",
            Body::empty(),
        ))
        .await
        .expect("lease response");
    assert_eq!(res.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .expect("bytes");
    let lease_json: Value = serde_json::from_slice(&bytes).expect("json");
    assert_eq!(lease_json["ok"], true);
    assert_eq!(lease_json["profile_id"], "work");
    for k in ["slack", "discord", "github", "linear"] {
        assert!(
            lease_json["lease"]["connectors"][k].is_object(),
            "{lease_json}"
        );
    }

    // 2. POST /api/v1/profiles/work/bots/takeover
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/profiles/work/bots/takeover")
                .header("Authorization", "Bearer test-token")
                .header("Host", "127.0.0.1:41738")
                .header("Content-Type", "application/json")
                .body(Body::from(r#"{"kind":"slack"}"#))
                .expect("request"),
        )
        .await
        .expect("takeover response");
    assert_eq!(res.status(), StatusCode::OK);
    assert!(crate::bot_lease::takeover_pending(
        "work",
        ConnectorKind::Slack
    ));
    assert!(!crate::bot_lease::takeover_pending(
        "work",
        ConnectorKind::Linear
    ));

    // 3. GET /api/v1/bots/setup?profile_id=work
    let res = app
        .clone()
        .oneshot(call(
            Method::GET,
            "/api/v1/bots/setup?profile_id=work",
            Body::empty(),
        ))
        .await
        .expect("setup response");
    assert_eq!(res.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .expect("bytes");
    let setup_json: Value = serde_json::from_slice(&bytes).expect("json");
    assert_eq!(setup_json["profile_id"], "work");
    assert_eq!(setup_json["github"]["gh_signed_in"], false);
    assert_eq!(setup_json["linear"]["env_key"], false);

    // 4. GET /api/v1/profiles/missing-profile/bots/lease -> 404
    let res = app
        .oneshot(call(
            Method::GET,
            "/api/v1/profiles/missing-profile/bots/lease",
            Body::empty(),
        ))
        .await
        .expect("missing response");
    assert_eq!(res.status(), StatusCode::NOT_FOUND);

    crate::bot_lease::reset_profile("work");
}

#[path = "discord_tests.rs"]
mod discord_tests;

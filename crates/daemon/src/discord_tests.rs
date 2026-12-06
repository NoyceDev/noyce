//! Discord bot against a local fake of the Gateway and REST API. Nothing here reaches Discord.

use super::*;
use axum::extract::Path;
use axum::http::StatusCode;
use axum::routing::{patch, put};

/// What the fake Discord saw and what it should send next.
#[derive(Default)]
struct FakeDiscord {
    identifies: AtomicUsize,
    resumes: AtomicUsize,
    /// `(channel, body)` for every message the bot posted.
    posts: StdMutex<Vec<(String, Value)>>,
    edits: StdMutex<Vec<(String, Value)>>,
    /// Messages a thread was started from (the thread has the same ID).
    threads: StdMutex<Vec<String>>,
    commands: StdMutex<Vec<String>>,
    callbacks: StdMutex<Vec<Value>>,
    originals: StdMutex<Vec<Value>>,
    followups: StdMutex<Vec<Value>>,
    /// Gateway frames to send, oldest last.
    outbox: StdMutex<Vec<Value>>,
    /// Status `/users/@me` answers with; 0 means 200.
    me_status: AtomicUsize,
}

impl FakeDiscord {
    fn push(&self, frame: Value) {
        self.outbox.lock().expect("outbox").insert(0, frame);
    }
    fn dispatch(&self, kind: &str, data: Value) {
        self.push(json!({"op": 0, "t": kind, "s": 1, "d": data}));
    }
    fn posts(&self) -> Vec<(String, Value)> {
        self.posts.lock().expect("posts").clone()
    }
    fn followups(&self) -> Vec<Value> {
        self.followups.lock().expect("followups").clone()
    }
}

fn discord_error(code: u64, message: &str, status: StatusCode) -> (StatusCode, Json<Value>) {
    (status, Json(json!({"code": code, "message": message})))
}

async fn fake_discord(state: Arc<FakeDiscord>) -> String {
    let ws = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("ws");
    let ws_url = format!("ws://{}", ws.local_addr().expect("address"));
    let socket_state = state.clone();
    let resume_url = ws_url.clone();
    tokio::spawn(async move {
        while let Ok((stream, _)) = ws.accept().await {
            let state = socket_state.clone();
            let resume_url = resume_url.clone();
            tokio::spawn(async move {
                let Ok(mut socket) = tokio_tungstenite::accept_async(stream).await else {
                    return;
                };
                let hello = json!({"op": 10, "d": {"heartbeat_interval": 200}});
                if socket
                    .send(Message::Text(hello.to_string().into()))
                    .await
                    .is_err()
                {
                    return;
                }
                loop {
                    let next = state.outbox.lock().expect("outbox").pop();
                    if let Some(frame) = next {
                        if let Some(code) = frame["close"].as_u64() {
                            let close = tokio_tungstenite::tungstenite::protocol::CloseFrame {
                                code: u16::try_from(code).expect("code").into(),
                                reason: "".into(),
                            };
                            let _ = socket.close(Some(close)).await;
                            return;
                        }
                        let reconnect = frame["op"] == 7;
                        if socket
                            .send(Message::Text(frame.to_string().into()))
                            .await
                            .is_err()
                            || reconnect
                        {
                            return;
                        }
                        continue;
                    }
                    let incoming =
                        tokio::time::timeout(Duration::from_millis(20), socket.next()).await;
                    let text = match incoming {
                        Ok(Some(Ok(Message::Text(text)))) => text.to_string(),
                        Ok(None | Some(Err(_) | Ok(Message::Close(_)))) => return,
                        _ => continue,
                    };
                    let frame: Value = serde_json::from_str(&text).expect("frame");
                    let answer = match frame["op"].as_u64() {
                        Some(1) => json!({"op": 11}),
                        Some(2) => {
                            state.identifies.fetch_add(1, Ordering::SeqCst);
                            state.dispatch("GUILD_CREATE", json!({"id": "G1"}));
                            json!({"op": 0, "t": "READY", "s": 1, "d": {
                                "session_id": "S1", "resume_gateway_url": resume_url,
                                "user": {"id": "BOT", "username": "noyce"},
                                "guilds": [{"id": "G1", "unavailable": true}],
                            }})
                        }
                        Some(6) => {
                            state.resumes.fetch_add(1, Ordering::SeqCst);
                            json!({"op": 0, "t": "RESUMED", "s": 2, "d": {}})
                        }
                        _ => continue,
                    };
                    if socket
                        .send(Message::Text(answer.to_string().into()))
                        .await
                        .is_err()
                    {
                        return;
                    }
                }
            });
        }
    });
    let gateway = ws_url.clone();
    let app = Router::new()
        .route(
            "/users/@me",
            get(|State(state): State<Arc<FakeDiscord>>| async move {
                match state.me_status.load(Ordering::SeqCst) {
                    0 => (
                        StatusCode::OK,
                        Json(json!({"id": "BOT", "username": "noyce"})),
                    ),
                    _ => discord_error(0, "401: Unauthorized", StatusCode::UNAUTHORIZED),
                }
            }),
        )
        .route(
            "/oauth2/applications/@me",
            get(|| async { Json(json!({"id": "APP1"})) }),
        )
        .route(
            "/gateway/bot",
            get(move || {
                let url = gateway.clone();
                async move { Json(json!({"url": url})) }
            }),
        )
        .route(
            "/channels/{id}",
            get(|Path(id): Path<String>| async move {
                Json(json!({"id": id, "type": 0, "name": "noyce-bot-test"}))
            }),
        )
        .route(
            "/channels/{id}/messages",
            post(
                |State(state): State<Arc<FakeDiscord>>,
                 Path(channel): Path<String>,
                 Json(body): Json<Value>| async move {
                    // A message ID is not a channel until a thread is started from it.
                    if channel.starts_with('M')
                        && !state.threads.lock().expect("threads").contains(&channel)
                    {
                        return discord_error(10003, "Unknown Channel", StatusCode::NOT_FOUND);
                    }
                    let mut posts = state.posts.lock().expect("posts");
                    posts.push((channel, body));
                    (
                        StatusCode::OK,
                        Json(json!({"id": format!("P{}", posts.len())})),
                    )
                },
            ),
        )
        .route(
            "/channels/{channel}/messages/{message}/threads",
            post(
                |State(state): State<Arc<FakeDiscord>>,
                 Path((_, message)): Path<(String, String)>| async move {
                    state.threads.lock().expect("threads").push(message.clone());
                    Json(json!({"id": message, "type": 11}))
                },
            ),
        )
        .route(
            "/channels/{channel}/messages/{message}",
            patch(
                |State(state): State<Arc<FakeDiscord>>,
                 Path((channel, message)): Path<(String, String)>,
                 Json(body): Json<Value>| async move {
                    state.edits.lock().expect("edits").push((channel, body));
                    Json(json!({"id": message}))
                },
            ),
        )
        .route(
            "/applications/{app}/guilds/{guild}/commands",
            put(
                |State(state): State<Arc<FakeDiscord>>,
                 Path((_, guild)): Path<(String, String)>,
                 Json(body): Json<Value>| async move {
                    assert_eq!(body[0]["name"], "noyce");
                    state.commands.lock().expect("commands").push(guild);
                    Json(body)
                },
            ),
        )
        .route(
            "/interactions/{id}/{token}/callback",
            post(
                |State(state): State<Arc<FakeDiscord>>, Json(body): Json<Value>| async move {
                    state.callbacks.lock().expect("callbacks").push(body);
                    StatusCode::NO_CONTENT
                },
            ),
        )
        .route(
            "/webhooks/{app}/{token}/messages/@original",
            patch(
                |State(state): State<Arc<FakeDiscord>>,
                 Path((_, token)): Path<(String, String)>,
                 Json(body): Json<Value>| async move {
                    state.originals.lock().expect("originals").push(body);
                    Json(json!({"id": format!("M-ORIG-{token}")}))
                },
            ),
        )
        .route(
            "/webhooks/{app}/{token}",
            post(
                |State(state): State<Arc<FakeDiscord>>, Json(body): Json<Value>| async move {
                    state.followups.lock().expect("followups").push(body);
                    Json(json!({"id": "F1"}))
                },
            ),
        )
        .with_state(state);
    serve(app).await
}

fn mention(id: &str, user: &str, text: &str) -> Value {
    json!({
        "id": id, "type": 0, "channel_id": "C1", "guild_id": "G1",
        "author": {"id": user, "username": user.to_lowercase()},
        "mentions": [{"id": "BOT"}],
        "content": format!("<@BOT> {text}"),
    })
}

fn click(id: &str, user: &str, custom_id: &str) -> Value {
    json!({
        "id": id, "token": format!("tok-{id}"), "application_id": "APP1", "type": 3,
        "channel_id": "M1", "guild_id": "G1",
        "member": {"user": {"id": user, "username": user.to_lowercase()}},
        "data": {"custom_id": custom_id, "component_type": 2},
    })
}

#[test]
fn messages_from_bots_and_unmentioned_server_messages_are_ignored() {
    use crate::discord::parse_message;
    let parsed = parse_message(&mention("M1", "UALICE", "  fix <@!BOT> the build "), "BOT")
        .expect("mention");
    assert_eq!(parsed.text, "fix the build");
    assert_eq!(parsed.event_id, "discord:C1:M1");
    assert_eq!(
        (parsed.origin.place.as_str(), parsed.origin.thread.as_str()),
        ("C1", "M1")
    );
    let mut from_bot = mention("M2", "UOTHER", "hi");
    from_bot["author"]["bot"] = json!(true);
    assert!(parse_message(&from_bot, "BOT").is_none());
    let mut quiet = mention("M3", "UALICE", "hi");
    quiet["mentions"] = json!([]);
    quiet["content"] = json!("just chatting");
    assert!(parse_message(&quiet, "BOT").is_none());
    let mut join = mention("M4", "UALICE", "hi");
    join["type"] = json!(7);
    assert!(parse_message(&join, "BOT").is_none());
    let direct = json!({"id": "M5", "channel_id": "D1", "author": {"id": "UALICE", "username": "alice"}, "content": "and the tests?"});
    let parsed = parse_message(&direct, "BOT").expect("direct message");
    assert_eq!(parsed.origin.place_label, "a direct message");
    assert_eq!(
        parsed.origin.thread, "D1",
        "direct messages reply in the conversation"
    );
}

#[test]
fn long_replies_split_and_buttons_parse_strictly() {
    use crate::discord::{chunks, parse_button};
    let long = "line\n".repeat(900);
    let parts = chunks(&long);
    assert!(parts.len() >= 3);
    assert!(parts.iter().all(|part| part.chars().count() <= 2000));
    assert_eq!(parts.concat(), long);
    assert_eq!(chunks(&"x".repeat(4500)).len(), 3);
    assert!(parse_button("noyce:approve:req-1").is_some());
    assert!(parse_button("noyce:deny:req-1").is_some());
    assert!(parse_button("noyce:delete:req-1").is_none());
    assert!(parse_button("noyce:approve:").is_none());
    assert!(parse_button("other:approve:req-1").is_none());
    // View Channels through Send Messages in Threads.
    assert_eq!(crate::discord::permission_bits(), 309_237_763_072);
}

#[test]
fn gateway_close_codes_explain_how_to_recover() {
    use crate::discord_gateway::close_error;
    let token = close_error(4004).expect("bad token");
    assert!(token.fatal && token.message.contains("rejected the bot token"));
    assert!(token.recovery.contains("Reset Token"));
    assert!(close_error(4014).expect("intents").fatal);
    assert!(close_error(4000).is_none(), "unknown errors reconnect");
    assert!(close_error(1000).is_none());
}

#[tokio::test]
async fn discord_test_reports_a_rejected_token_with_recovery() {
    let fake = Arc::new(FakeDiscord::default());
    fake.me_status.store(401, Ordering::SeqCst);
    let home = tempfile::tempdir().expect("home");
    let base = fake_discord(fake.clone()).await;
    let error = crate::discord_gateway::test(&endpoints(&base, home.path()), "a.b.c")
        .await
        .expect_err("rejected");
    assert_eq!(error.message, "Discord rejected the bot token.");
    assert!(error.recovery.contains("Settings, Discord"));
    assert!(error.fatal);
}

#[tokio::test]
async fn discord_gateway_round_trip_with_threads_resume_buttons_and_slash_commands() {
    let _serial = SERIAL.lock().await;
    let home = tempfile::tempdir().expect("home");
    let (db, _project) = setup(
        "discord",
        json!({"allowed_users": ["UALICE"], "name": "Reviewer", "ask_first": true}),
    )
    .await;
    let fake = Arc::new(FakeDiscord::default());
    let base = fake_discord(fake.clone()).await;
    let endpoints = endpoints(&base, home.path());
    let token = "bot.test.token";
    let creds = Creds {
        discord: Some(token.into()),
        ..Creds::default()
    };

    let probe = crate::discord_gateway::test(&endpoints, token)
        .await
        .expect("connection test");
    assert_eq!(probe["bot_user"], "noyce");
    assert_eq!(probe["servers"], 1);
    assert!(
        text_of(&probe, "install_url").contains("client_id=APP1&scope=bot%20applications.commands")
    );

    let worker = tokio::spawn(crate::discord_gateway::run(
        db.clone(),
        endpoints.clone(),
        token.into(),
        creds.clone(),
    ));
    until("connected", || {
        status_snapshot()["discord"]["state"] == "connected"
    })
    .await;
    until("slash command registered", || {
        fake.commands
            .lock()
            .expect("commands")
            .contains(&"G1".to_owned())
    })
    .await;

    // A listed person mentions the bot; the text carries a secret that must not be kept.
    let secret = concat!(
        "MTk4NjIyNDgzNDcxOTI1MjQ4",
        ".Cl2FMQ.",
        "ZnCjm1XVW7vRze4b7Cq4se7kKWs"
    );
    fake.dispatch(
        "MESSAGE_CREATE",
        mention(
            "M1",
            "UALICE",
            &format!("what does make check run? {secret}"),
        ),
    );
    // Someone not on the list is refused in a thread started from their message.
    fake.dispatch("MESSAGE_CREATE", mention("M2", "UMALLORY", "delete prod"));
    until("refusal in a thread", || {
        fake.posts().iter().any(|(channel, body)| {
            channel == "M2" && text_of(body, "content").contains("not on the list")
        })
    })
    .await;
    assert!(
        fake.threads
            .lock()
            .expect("threads")
            .contains(&"M2".to_owned())
    );
    assert!(
        fake.posts()
            .iter()
            .all(|(_, body)| body["allowed_mentions"]["parse"] == json!([])),
        "replies never ping anyone"
    );

    // Discord asks for a reconnect: the session resumes, with no second login.
    fake.push(json!({"op": 7, "d": null}));
    until("resumed", || fake.resumes.load(Ordering::SeqCst) >= 1).await;
    assert_eq!(
        fake.identifies.load(Ordering::SeqCst),
        2,
        "one for Test, one for the bot"
    );

    let direct = json!({"id": "M5", "channel_id": "D1", "author": {"id": "UALICE", "username": "alice"}, "content": "and the tests?"});
    fake.dispatch("MESSAGE_CREATE", direct);
    until("both staged", || {
        db.try_lock().is_ok_and(|guard| {
            crate::bots::load_json::<BotTask>(&guard, crate::bots::INBOX_KEY)
                .is_ok_and(|tasks| tasks.len() == 2)
        })
    })
    .await;
    let staged = tasks(&db).await;
    assert!(
        !staged[0].untrusted_text.contains("ZnCjm1XVW7"),
        "secrets are removed on intake"
    );
    let origin = staged[0].origin.as_ref().expect("origin");
    assert_eq!(
        (
            origin.place.as_str(),
            origin.thread.as_str(),
            origin.place_label.as_str()
        ),
        ("C1", "M1", "#noyce-bot-test")
    );

    // The waiting status goes in the request's thread with Approve and Deny buttons.
    notify_tick(&db, &endpoints, &creds).await.expect("status");
    let approval = bot_approval(&staged[0].id);
    let (_, waiting) = fake
        .posts()
        .into_iter()
        .find(|(channel, body)| channel == "M1" && text_of(body, "content").contains("Waiting"))
        .expect("waiting status in thread");
    assert_eq!(
        waiting["components"][0]["components"][0]["custom_id"],
        format!("noyce:approve:{approval}")
    );
    let dm = fake
        .posts()
        .into_iter()
        .find(|(channel, _)| channel == "D1");
    assert!(
        dm.is_some(),
        "the direct message is answered in the conversation"
    );

    // A click from someone not on the list is acknowledged and refused privately.
    fake.dispatch(
        "INTERACTION_CREATE",
        click("I1", "UMALLORY", &format!("noyce:approve:{approval}")),
    );
    until("private refusal", || {
        fake.followups().iter().any(|body| {
            body["flags"] == 64
                && text_of(body, "content").contains("Only people on this bot's list")
        })
    })
    .await;
    assert_eq!(
        crate::approvals::global().state(&approval),
        Some(noyce_core::approval::State::Pending)
    );
    // A listed person approves: recorded, buttons removed, and who decided is shown.
    fake.dispatch(
        "INTERACTION_CREATE",
        click("I2", "UALICE", &format!("noyce:approve:{approval}")),
    );
    until("approved", || {
        crate::approvals::global().state(&approval) == Some(noyce_core::approval::State::Allowed)
    })
    .await;
    until("decision shown", || {
        fake.followups()
            .iter()
            .any(|body| text_of(body, "content") == "Approved by @ualice.")
    })
    .await;
    assert!(
        fake.callbacks
            .lock()
            .expect("callbacks")
            .iter()
            .all(|body| body["type"] == 6),
        "clicks are acknowledged before any slow work"
    );
    assert!(
        fake.originals
            .lock()
            .expect("originals")
            .iter()
            .any(|body| body["components"] == json!([]))
    );

    // `/noyce run` shows the request, then takes it like a mention, threaded off that message.
    fake.dispatch(
        "INTERACTION_CREATE",
        json!({
            "id": "I3", "token": "tok3", "application_id": "APP1", "type": 2,
            "channel_id": "C1", "guild_id": "G1",
            "member": {"user": {"id": "UALICE", "username": "alice"}},
            "data": {"name": "noyce", "options": [{"type": 1, "name": "run", "options": [
                {"type": 3, "name": "prompt", "value": "summarize the open issues"}
            ]}]},
        }),
    );
    until("slash staged", || {
        db.try_lock().is_ok_and(|guard| {
            crate::bots::load_json::<BotTask>(&guard, crate::bots::INBOX_KEY)
                .is_ok_and(|tasks| tasks.len() == 3)
        })
    })
    .await;
    let slash = tasks(&db).await.pop().expect("slash task");
    assert_eq!(slash.untrusted_text, "summarize the open issues");
    assert_eq!(slash.origin.as_ref().expect("origin").thread, "M-ORIG-tok3");
    assert!(
        fake.callbacks
            .lock()
            .expect("callbacks")
            .iter()
            .any(|body| body["type"] == 5),
        "the command is deferred first"
    );

    worker.abort();
    forget_approvals(&tasks(&db).await);
}

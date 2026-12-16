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
    /// Approval whose state each follow-up records when it arrives, to check ordering.
    watched: StdMutex<Option<String>>,
    /// `(follow-up text, watched approval's state then)`.
    states_at_followup: StdMutex<Vec<(String, Option<noyce_core::approval::State>)>>,
    /// Gateway frames to send, oldest last.
    outbox: StdMutex<Vec<Value>>,
    /// Channel history for catch-up, newest first like Discord.
    history: StdMutex<Vec<Value>>,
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
            )
            .get(|State(state): State<Arc<FakeDiscord>>| async move {
                Json(Value::from(state.history.lock().expect("history").clone()))
            }),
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
                    let watched = state.watched.lock().expect("watched").clone();
                    if let Some(id) = watched {
                        state.states_at_followup.lock().expect("states").push((
                            text_of(&body, "content"),
                            crate::approvals::global().state(&id),
                        ));
                    }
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
}

#[test]
fn install_link_asks_for_exactly_the_permissions_the_bot_uses() {
    use crate::discord::{PERMISSION_BITS, PERMISSIONS, install_url, permission_bits};
    // View Channels, Send Messages, Read Message History, Create Public Threads, Send
    // Messages in Threads.
    assert_eq!(PERMISSION_BITS, 309_237_713_920);
    assert_eq!(permission_bits(), PERMISSION_BITS);
    assert_eq!(
        PERMISSION_BITS,
        (1 << 10) | (1 << 11) | (1 << 16) | (1 << 35) | (1 << 38)
    );
    let names: Vec<&str> = PERMISSIONS.iter().map(|(name, _)| *name).collect();
    assert!(!names.contains(&"Embed Links") && !names.contains(&"Attach Files"));
    assert!(!names.contains(&"Administrator"));
    assert_eq!(
        install_url("123456789012345678"),
        "https://discord.com/oauth2/authorize?client_id=123456789012345678&scope=bot%20applications.commands&permissions=309237713920"
    );
    // The privileged Message Content intent (1 << 15) is not needed: mentions and direct
    // messages carry their text without it.
    assert_eq!(crate::discord::INTENTS & (1 << 15), 0);
}

#[test]
fn application_ids_must_be_snowflakes() {
    use crate::discord::app_id_shape;
    assert!(app_id_shape("123456789012345678"));
    assert!(app_id_shape("12345678901234567"));
    assert!(!app_id_shape("1234"));
    assert!(!app_id_shape("12345678901234567a"));
    assert!(!app_id_shape("abc.def.ghi"));
    assert!(!app_id_shape(""));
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
    crate::discord_lease::set_role(crate::discord_lease::Role::Active);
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
    *fake.watched.lock().expect("watched") = Some(approval.clone());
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
    // "Approved by" is posted while the request still waits, so the run it lets start cannot
    // post its result above it in the thread.
    assert!(
        fake.states_at_followup
            .lock()
            .expect("states")
            .iter()
            .any(|(text, state)| text == "Approved by @ualice."
                && *state == Some(noyce_core::approval::State::Pending)),
        "the approval notice comes before the run starts"
    );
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

/// The relay's lease rules (`workers/remote-relay/fly/lease.mjs`), for one key, in memory.
#[derive(Default)]
struct FakeLease {
    lease: StdMutex<Option<Value>>,
}

async fn fake_lease(state: Arc<FakeLease>) -> String {
    let app = Router::new()
        .route(
            "/lease/{key}",
            post(
                |State(state): State<Arc<FakeLease>>, Path(key): Path<String>, Json(body): Json<Value>| async move {
                    assert_eq!(key.len(), 64, "only a token HMAC is sent");
                    let mut lease = state.lease.lock().expect("lease");
                    let holder = body["holder"].clone();
                    let view = |lease: &Option<Value>| lease.clone().unwrap_or(json!({"holder": null, "label": null, "previous": null}));
                    match body["action"].as_str() {
                        Some("read") => (StatusCode::OK, Json(view(&lease))),
                        Some("renew") => {
                            if let Some(current) = lease.as_mut().filter(|l| l["holder"] != holder) {
                                if current["previous"] == holder {
                                    current["previous"] = Value::Null;
                                }
                                return (StatusCode::CONFLICT, Json(current.clone()));
                            }
                            let previous = lease.as_ref().map_or(Value::Null, |l| l["previous"].clone());
                            *lease = Some(json!({"holder": holder, "label": body["label"], "previous": previous}));
                            (StatusCode::OK, Json(view(&lease)))
                        }
                        Some("take") => {
                            let previous = lease.as_ref().filter(|l| l["holder"] != holder).map_or(Value::Null, |l| l["holder"].clone());
                            *lease = Some(json!({"holder": holder, "label": body["label"], "previous": previous}));
                            (StatusCode::OK, Json(view(&lease)))
                        }
                        _ => (StatusCode::BAD_REQUEST, Json(json!({}))),
                    }
                },
            ),
        )
        .with_state(state);
    serve(app).await
}

#[tokio::test]
async fn one_computer_runs_the_bot_and_takeover_waits_for_the_other_to_stop() {
    use crate::discord_lease::{Role, open, seal, set_role, snapshot, tick};
    let _serial = SERIAL.lock().await;
    let home = tempfile::tempdir().expect("home");
    let lease = Arc::new(FakeLease::default());
    let api = fake_lease(lease.clone()).await;
    let client = crate::bot_inbound::http();
    let token = "lease.test.token";
    set_role(Role::Unknown);

    // Nobody holds it: this computer claims it.
    tick(&client, &api, home.path(), token).await;
    assert!(crate::discord_lease::active());
    let sealed = lease.lock_label();
    assert!(
        !sealed.contains(&crate::discord_lease::machine_name()),
        "the name is sealed"
    );
    assert_eq!(
        open(token, &sealed),
        Some(crate::discord_lease::machine_name())
    );
    assert_eq!(open("other.token.value", &sealed), None);

    // Another computer takes it over: this one stops on its next check and says where it runs.
    *lease.lease.lock().expect("lease") = Some(json!({
        "holder": "m-other-computer", "label": seal(token, "Office PC"), "previous": "x"
    }));
    tick(&client, &api, home.path(), token).await;
    assert!(!crate::discord_lease::active());
    assert_eq!(snapshot()["role"], "standby");
    assert_eq!(snapshot()["other"], "Office PC");

    // Use on this machine: it waits until the other computer has heard, then runs.
    crate::discord_lease::request_takeover();
    tick(&client, &api, home.path(), token).await;
    assert_eq!(snapshot()["role"], "switching");
    assert!(!crate::discord_lease::active(), "never both at once");
    lease.lease.lock().expect("lease").as_mut().expect("held")["previous"] = Value::Null;
    tick(&client, &api, home.path(), token).await;
    assert!(crate::discord_lease::active());

    // The relay is unreachable: the running computer keeps running and says why.
    tick(&client, "http://127.0.0.1:9", home.path(), token).await;
    assert!(crate::discord_lease::active());
    assert!(text_of(&snapshot(), "message").contains("could not check"));
    set_role(Role::Active);
}

impl FakeLease {
    fn lock_label(&self) -> String {
        self.lease
            .lock()
            .expect("lease")
            .as_ref()
            .map(|l| text_of(l, "label"))
            .unwrap_or_default()
    }
}

#[test]
fn catch_up_never_reaches_past_a_takeover_or_a_day() {
    use crate::discord_catchup::{floor, snowflake_at};
    let now = chrono::Utc::now();
    let hour = chrono::Duration::hours(1);
    assert_eq!(
        floor(None, None, now),
        None,
        "never listened: nothing was missed"
    );
    assert_eq!(floor(Some(now - hour), None, now), Some(now - hour));
    assert_eq!(
        floor(Some(now - hour * 48), None, now),
        Some(now - hour * 24)
    );
    assert_eq!(
        floor(Some(now - hour * 5), Some(now - hour), now),
        Some(now - hour)
    );
    let at = chrono::DateTime::parse_from_rfc3339("2015-01-01T00:00:01Z")
        .expect("time")
        .with_timezone(&chrono::Utc);
    assert_eq!(snowflake_at(at), 1000 << 22);
}

#[test]
fn notifications_carry_metadata_only() {
    let event = crate::slack::SlackEvent {
        kind: crate::slack::SlackEventKind::AgentNeedsInput,
        project_name: "noyce\nweb".into(),
        project_key: None,
        agent_name: "Codex".into(),
        summary: Some("token ghp_1234567890abcdefghijklmnopqrstuvwx".into()),
        link_url: Some("https://github.com/o/r/pull/1".into()),
    };
    let text = crate::discord_notify::format(&event);
    assert!(text.starts_with("[Noyce] noyce web - Codex needs input or approval"));
    assert!(!text.contains("ghp_1234"));
    assert!(text.ends_with("<https://github.com/o/r/pull/1>"));
}

#[tokio::test]
async fn catch_up_answers_missed_mentions_once_and_respects_the_allow_list() {
    let _serial = SERIAL.lock().await;
    let home = tempfile::tempdir().expect("home");
    let (db, _project) = setup(
        "discord",
        json!({"allowed_users": ["UALICE"], "name": "Reviewer"}),
    )
    .await;
    let fake = Arc::new(FakeDiscord::default());
    let base = fake_discord(fake.clone()).await;
    let endpoints = endpoints(&base, home.path());
    let creds = Creds {
        discord: Some("bot.test.token".into()),
        ..Creds::default()
    };
    crate::discord_lease::set_role(crate::discord_lease::Role::Active);
    let minutes_ago = |m: i64| (chrono::Utc::now() - chrono::Duration::minutes(m)).to_rfc3339();
    db.lock()
        .await
        .conn_execute_pref("bot_discord_listening_until", &minutes_ago(60))
        .expect("pref");
    // Alice asked in C1 before, live, so catch-up reads C1.
    let earlier = mention("M0", "UALICE", "earlier question");
    crate::bot_inbound::receive(
        &db,
        &endpoints,
        &creds,
        crate::discord::parse_message(&earlier, "BOT").expect("m0"),
        None,
    )
    .await
    .expect("earlier");

    let missed = |id: &str, user: &str, text: &str, ago: i64| {
        let mut message = mention(id, user, text);
        message.as_object_mut().expect("object").remove("guild_id");
        message["timestamp"] = json!(minutes_ago(ago));
        message
    };
    let mut quiet = missed("M12", "UALICE", "x", 9);
    quiet["mentions"] = json!([]);
    quiet["content"] = json!("talking among ourselves");
    *fake.history.lock().expect("history") = vec![
        missed("M13", "USTRANGER", "delete prod", 8),
        quiet,
        missed("M11", "UALICE", "did the build pass?", 10),
        missed("M0", "UALICE", "earlier question", 30),
    ];
    let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
    crate::discord_catchup::catch_up(
        db.clone(),
        endpoints.clone(),
        creds.clone(),
        "bot.test.token".into(),
        "BOT".into(),
        done.clone(),
    )
    .await;
    assert!(done.load(Ordering::SeqCst));
    let staged = tasks(&db).await;
    assert_eq!(
        staged.len(),
        2,
        "the earlier request is not run again; strangers and chatter are not staged"
    );
    let caught = staged
        .iter()
        .find(|task| task.untrusted_text == "did the build pass?")
        .expect("missed request");
    assert!(caught.offline, "it says Noyce was offline when asked");
    let again = Arc::new(std::sync::atomic::AtomicBool::new(false));
    crate::discord_catchup::catch_up(
        db.clone(),
        endpoints,
        creds,
        "bot.test.token".into(),
        "BOT".into(),
        again,
    )
    .await;
    assert_eq!(
        tasks(&db).await.len(),
        2,
        "running catch-up again finds nothing new"
    );
    forget_approvals(&tasks(&db).await);
}

/// Sets the run behind a staged request to a finished state.
async fn finish_run(
    db: &Arc<Mutex<Database>>,
    task: &BotTask,
    change: impl FnOnce(&mut AutomationRun),
) {
    let guard = db.lock().await;
    let mut runs = crate::automation_runs::load(&guard).expect("runs");
    let run = runs
        .iter_mut()
        .find(|run| Some(&run.id) == task.run_id.as_ref())
        .expect("the request has a run");
    run.launched = true;
    change(run);
    crate::automation_runs::save(&guard, &runs).expect("save runs");
}

#[test]
fn a_follow_up_counts_only_its_own_spending_toward_the_budget() {
    // The first request in a thread spent $3.13 in the agent's session; the follow-up continues
    // that session and must not be stopped for spending it did not do.
    let before = Some(3.13);
    assert_eq!(
        crate::automation_runs::spent_by_run(Some(3.20), before).map(|s| (s * 100.0).round()),
        Some(7.0)
    );
    assert_eq!(
        crate::automation_runs::spent_by_run(Some(3.13), before),
        Some(0.0)
    );
    assert_eq!(
        crate::automation_runs::spent_by_run(Some(0.4), None),
        Some(0.4)
    );
    assert_eq!(crate::automation_runs::spent_by_run(None, before), None);
}

#[tokio::test]
async fn stopped_runs_say_why_and_the_answer_follows_the_status_in_order() {
    let _serial = SERIAL.lock().await;
    let home = tempfile::tempdir().expect("home");
    let (db, _project) = setup(
        "discord",
        json!({"allowed_users": ["UALICE"], "name": "Reviewer"}),
    )
    .await;
    let fake = Arc::new(FakeDiscord::default());
    let base = fake_discord(fake.clone()).await;
    let endpoints = endpoints(&base, home.path());
    let creds = Creds {
        discord: Some("bot.test.token".into()),
        ..Creds::default()
    };
    crate::discord_lease::set_role(crate::discord_lease::Role::Active);
    for (id, text) in [("M1", "say hi"), ("M2", "what files are here?")] {
        crate::bot_inbound::receive(
            &db,
            &endpoints,
            &creds,
            crate::discord::parse_message(&mention(id, "UALICE", text), "BOT").expect("parsed"),
            None,
        )
        .await
        .expect("staged");
    }
    notify_tick(&db, &endpoints, &creds)
        .await
        .expect("first status");
    let staged = tasks(&db).await;

    // The run the owner saw stopped "by the owner" was stopped at its spending limit.
    finish_run(&db, &staged[0], |run| {
        run.status = RunStatus::Stopped;
        run.error = Some(crate::automation_runs::budget_message(Some(1.0)));
    })
    .await;
    // The other finishes with an answer.
    finish_run(&db, &staged[1], |run| {
        run.status = RunStatus::Completed;
        run.output = Some("Only README.md.".into());
    })
    .await;
    let posts_before = fake.posts().len();
    notify_tick(&db, &endpoints, &creds)
        .await
        .expect("final status");

    let edits = fake.edits.lock().expect("edits").clone();
    let stopped = edits
        .iter()
        .find(|(channel, _)| channel == "M1")
        .map(|(_, body)| text_of(body, "content"))
        .expect("stopped status");
    assert!(stopped.contains("spending limit of $1.00"), "{stopped}");
    assert!(stopped.contains("Raise the budget"), "{stopped}");
    assert!(!stopped.contains("owner stopped"), "{stopped}");

    let done = edits
        .iter()
        .find(|(channel, _)| channel == "M2")
        .map(|(_, body)| text_of(body, "content"))
        .expect("done status");
    assert!(
        done.contains("Done. The answer is below.") && !done.contains("Only README.md."),
        "the status points down to the answer: {done}"
    );
    let posts = fake.posts();
    assert_eq!(
        posts.len(),
        posts_before + 1,
        "the answer is one new message"
    );
    assert!(
        text_of(&posts[posts.len() - 1].1, "content").contains("Only README.md."),
        "the answer comes last in the thread"
    );
    let after = tasks(&db).await;
    assert!(after[1].notified.iter().any(|n| n == "answer"));
    assert_eq!(after[1].answer.as_deref(), Some("Only README.md."));
    forget_approvals(&after);
}

#[test]
fn bot_runs_default_to_an_economical_model_and_low_effort() {
    assert_eq!(
        crate::bots::bot_default("claude-code"),
        (Some("sonnet"), Some("low"))
    );
    assert_eq!(crate::bots::bot_default("codex"), (None, Some("low")));
    assert_eq!(
        crate::bots::bot_default("some-cli-agent"),
        (None, None),
        "unknown agents keep their own default"
    );
}

#[test]
fn user_and_bot_role_mentions_count_and_other_roles_do_not() {
    use crate::discord::{Dropped, parse_message_with};
    let roles = vec!["RBOT".to_owned()];
    let quiet = |id: &str, content: &str| {
        let mut message = mention(id, "UALICE", content);
        message["mentions"] = json!([]);
        message["content"] = json!(content);
        message
    };
    let plain = parse_message_with(&quiet("M1", "<@BOT> list files"), "BOT", &roles)
        .expect("plain user mention");
    assert_eq!(plain.text, "list files");
    let nick = parse_message_with(&quiet("M2", "<@!BOT> list files"), "BOT", &roles)
        .expect("nickname mention");
    assert_eq!(nick.text, "list files");
    let role = parse_message_with(&quiet("M3", "<@&RBOT> what files are here?"), "BOT", &roles)
        .expect("bot role mention");
    assert_eq!(role.text, "what files are here?");
    let mut listed = quiet("M4", "<@&RBOT> hi");
    listed["mention_roles"] = json!(["RBOT"]);
    assert!(parse_message_with(&listed, "BOT", &roles).is_ok());
    let mut other = quiet("M5", "<@&RSTAFF> standup in 5");
    other["mention_roles"] = json!(["RSTAFF"]);
    assert_eq!(
        parse_message_with(&other, "BOT", &roles).err(),
        Some(Dropped::Quiet)
    );
    // Without knowing the bot's role, a role mention is not a mention.
    assert!(parse_message_with(&quiet("M6", "<@&RBOT> hi"), "BOT", &[]).is_err());
}

#[test]
fn bot_roles_are_learned_from_the_server_and_the_bot_member() {
    crate::discord::learn_bot_roles(
        &json!({
            "roles": [
                {"id": "RLEARN", "tags": {"bot_id": "BOTLEARN"}},
                {"id": "RNOTBOT", "tags": {"bot_id": "SOMEONE"}},
                {"id": "REVERYONE"},
            ],
            "members": [{"user": {"id": "BOTLEARN"}, "roles": ["RGIVEN"]}],
        }),
        "BOTLEARN",
    );
    let message = |content: &str| {
        json!({"id": "M1", "channel_id": "C1", "guild_id": "G1", "type": 0,
            "author": {"id": "UALICE", "username": "alice"}, "mentions": [], "content": content})
    };
    assert!(crate::discord::parse_message(&message("<@&RLEARN> hi"), "BOTLEARN").is_some());
    assert!(crate::discord::parse_message(&message("<@&RGIVEN> hi"), "BOTLEARN").is_some());
    assert!(crate::discord::parse_message(&message("<@&RNOTBOT> hi"), "BOTLEARN").is_none());
}

#[test]
fn a_mention_with_no_text_is_dropped_with_a_reason() {
    use crate::discord::{Dropped, parse_message_with};
    let mut empty = mention("M1", "UALICE", "");
    empty["content"] = json!("");
    assert!(matches!(
        parse_message_with(&empty, "BOT", &[]),
        Err(Dropped::Because(reason)) if reason.contains("Message Content")
    ));
}

#[test]
fn failed_catch_up_reads_explain_what_to_do() {
    assert_eq!(crate::discord_catchup::catch_up_note(&[]), None);
    let note = crate::discord_catchup::catch_up_note(&["channel C1: Missing Access".to_owned()])
        .expect("note");
    assert!(note.contains("one channel"));
    assert!(note.contains("Read Message History"));
}

#[tokio::test]
async fn pasted_application_id_builds_the_install_link_and_bad_ids_are_explained() {
    use crate::discord_settings::{install_url_for, remote_command, saved_app_id};
    let db = Arc::new(Mutex::new(Database::open_in_memory().expect("database")));
    let profile = noyce_core::profiles::DEFAULT_PROFILE_ID;
    let reply = remote_command(
        &db,
        &json!({"type": "discord_app_id_save", "value": "MTIz.abc.def"}),
    )
    .await;
    assert_eq!(reply["type"], "error");
    assert!(text_of(&reply, "message").starts_with("That is not a Discord Application ID."));
    assert!(text_of(&reply, "recovery").contains("General Information"));
    assert!(saved_app_id(&*db.lock().await, profile).is_none());

    db.lock()
        .await
        .set_profile_pref(profile, "discord_app_id", "123456789012345678")
        .expect("pref");
    let guard = db.lock().await;
    assert_eq!(
        saved_app_id(&guard, profile).as_deref(),
        Some("123456789012345678")
    );
    assert_eq!(
        install_url_for(&guard, profile).as_deref(),
        Some(
            "https://discord.com/oauth2/authorize?client_id=123456789012345678&scope=bot%20applications.commands&permissions=309237713920"
        )
    );
}

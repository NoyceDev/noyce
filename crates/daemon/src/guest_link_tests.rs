//! Guests over a relay that works like the real one: two ends in a room, sealed frames only.
#![allow(clippy::panic)]

use super::*;
use noyce_core::{ChatEvent, ChatRole};
use tokio::net::TcpListener;

/// Everything that went through the relay, to look for words that must not be readable there.
type Seen = Arc<StdMutex<Vec<u8>>>;
type Rooms = Arc<Mutex<HashMap<String, Room>>>;

#[derive(Default)]
struct Room {
    ends: HashMap<String, mpsc::UnboundedSender<Message>>,
    /// Browsers that left and whose computer has not said yet that it knows.
    settling: u32,
}

/// A relay as `workers/remote-relay/fly/server.mjs` is one.
async fn relay() -> (String, Seen) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("listener");
    let base = format!("ws://{}/relay", listener.local_addr().expect("address"));
    let (seen, rooms) = (Seen::default(), Rooms::default());
    let all = Arc::clone(&seen);
    tokio::spawn(async move {
        while let Ok((tcp, _)) = listener.accept().await {
            let (rooms, seen) = (Arc::clone(&rooms), Arc::clone(&seen));
            tokio::spawn(async move {
                let mut asked = String::new();
                #[expect(clippy::result_large_err, reason = "the library's own callback type")]
                let see = |request: &tokio_tungstenite::tungstenite::handshake::server::Request,
                           response| {
                    asked = request.uri().to_string();
                    Ok(response)
                };
                let Ok(socket) = tokio_tungstenite::accept_hdr_async(tcp, see).await else {
                    return;
                };
                let (room, query) = asked
                    .trim_start_matches("/relay/")
                    .split_once('?')
                    .expect("room");
                let role = if query.contains("role=desktop") {
                    "desktop"
                } else {
                    "phone"
                };
                let other = if role == "desktop" {
                    "phone"
                } else {
                    "desktop"
                };
                let (send, mut out) = mpsc::unbounded_channel();
                let room = room.to_owned();
                // Who comes back gets in once the connection before is gone, as in the real one.
                loop {
                    let mut rooms = rooms.lock().await;
                    let it = rooms.entry(room.clone()).or_default();
                    if !it.ends.contains_key(role) {
                        it.ends.insert(role.to_owned(), send);
                        if role == "desktop" {
                            it.settling = 0;
                        }
                        break;
                    }
                    drop(rooms);
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                let (mut writer, mut reader) = socket.split();
                loop {
                    tokio::select! {
                        Some(message) = out.recv() => {
                            let ends = matches!(message, Message::Close(_));
                            if writer.send(message).await.is_err() || ends { break; }
                        }
                        read = reader.next() => {
                            let Some(Ok(message)) = read else { break };
                            let Message::Binary(bytes) = &message else {
                                if matches!(message, Message::Close(_)) { break; }
                                if let (Message::Text(_), Some(it)) = (&message, rooms.lock().await.get_mut(&room)) {
                                    it.settling = it.settling.saturating_sub(1);
                                }
                                continue;
                            };
                            assert!(bytes.len() <= MAX_FRAME, "the relay would end the link");
                            seen.lock().expect("seen").extend_from_slice(bytes);
                            let rooms = rooms.lock().await;
                            let Some(it) = rooms.get(&room) else { continue };
                            // What was meant for the browser before is not for this one.
                            if role == "desktop" && it.settling > 0 { continue; }
                            if let Some(peer) = it.ends.get(other) {
                                let _ = peer.send(message);
                            }
                        }
                    }
                }
                let mut rooms = rooms.lock().await;
                if let Some(it) = rooms.get_mut(&room) {
                    it.ends.remove(role);
                    if let Some(peer) = it.ends.get(other) {
                        let left = if other == "desktop" {
                            it.settling += 1;
                            Message::Text(crate::remote::PHONE_LEFT.into())
                        } else {
                            Message::Close(None)
                        };
                        let _ = peer.send(left);
                    }
                }
            });
        }
    });
    (base, all)
}

/// The browser of a guest.
struct Browser {
    socket: Socket,
    channel: RemoteChannel,
}

impl Browser {
    async fn open(base: &str, link: &str, own: u8) -> Self {
        let (_, parts) = link.split_once("/join#").expect("link");
        let parts: Vec<&str> = parts.split('.').collect();
        let url = format!("{base}/{}?role=phone", parts[0]);
        let keys = RemoteKeyPair::from_private([own; 32]);
        for _ in 0..100 {
            let (mut socket, _) = tokio_tungstenite::connect_async(&url).await.expect("relay");
            let hello = json!({"type":"hello","public_key":keys.public_key_hex()});
            socket
                .send(Message::Binary(hello.to_string().into()))
                .await
                .expect("hello");
            // This computer may still be on its way to the room.
            let wait = tokio::time::timeout(Duration::from_millis(300), socket.next());
            let Ok(Some(Ok(Message::Binary(bytes)))) = wait.await else {
                continue;
            };
            let challenge: Value = serde_json::from_slice(&bytes).expect("challenge");
            let context = format!(
                "{}:{}",
                parts[0],
                challenge["nonce"].as_str().expect("nonce")
            );
            let computer = RemoteKeyPair::parse_public_hex(parts[1]).expect("key");
            let channel =
                RemoteChannel::new(&keys, computer, &context, PeerRole::Phone).expect("channel");
            return Self { socket, channel };
        }
        panic!("the room never opened");
    }

    /// Opens the link and asks to come in.
    async fn join(base: &str, link: &str, own: u8, name: &str) -> (Self, Value) {
        let mut browser = Self::open(base, link, own).await;
        let secret = link.rsplit('.').next().expect("secret");
        browser
            .say(&json!({"type":"guest_join","secret":secret,"name":name}))
            .await;
        let state = browser.hear("guest_state").await;
        (browser, state)
    }

    async fn say(&mut self, value: &Value) {
        let frame = self
            .channel
            .seal(value.to_string().as_bytes())
            .expect("seal");
        let bytes = serde_json::to_vec(&frame).expect("frame");
        self.socket
            .send(Message::Binary(bytes.into()))
            .await
            .expect("sent");
    }

    /// The next message, or `None` when the connection is over.
    async fn next(&mut self) -> Option<Value> {
        let mut text = String::new();
        loop {
            let wait = tokio::time::timeout(Duration::from_secs(10), self.socket.next());
            let bytes = match wait.await.expect("in time") {
                Some(Ok(Message::Binary(bytes))) => bytes,
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
                _ => return None,
            };
            let frame: EncryptedRemoteFrame = serde_json::from_slice(&bytes).expect("sealed");
            let part: Value =
                serde_json::from_slice(&self.channel.open(&frame).expect("open")).expect("part");
            text.push_str(part["data"].as_str().expect("data"));
            if part["final"] == true {
                return Some(serde_json::from_str(&text).expect("message"));
            }
        }
    }

    async fn hear(&mut self, kind: &str) -> Value {
        loop {
            let it = self.next().await.expect("connected");
            if it["type"] == kind {
                return it;
            }
        }
    }

    async fn ask(&mut self, mut request: Value) -> Value {
        let id = random_hex(4).expect("id");
        request["request_id"] = id.clone().into();
        self.say(&request).await;
        loop {
            let it = self.next().await.expect("connected");
            if it["request_id"] == id.as_str() {
                return it;
            }
        }
    }

    async fn is_over(&mut self) -> bool {
        while let Some(it) = self.next().await {
            assert!(
                it["type"] == "guest_state" || it["type"] == "guest_changed",
                "{it}"
            );
        }
        true
    }
}

fn say_in(db: &Database, chat: &str, id: &str, role: ChatRole, text: &str) {
    db.insert_chat_event(&ChatEvent {
        event_id: id.into(),
        session_id: chat.into(),
        turn_index: 0,
        role,
        content: text.into(),
        created_at: chrono::Utc::now(),
        tool_name: (role == ChatRole::Tool).then(|| "Bash".into()),
        status: None,
    })
    .expect("event");
}

fn session(id: &str, agent: noyce_core::AgentId, model: &str) -> noyce_core::Session {
    noyce_core::Session {
        id: id.to_owned(),
        agent,
        surface: noyce_core::Surface::Cli,
        project_id: noyce_core::Project::from_origin(None, "/fixture", None).id,
        parent_session_id: None,
        model: Some(model.to_owned()),
        title: None,
        state: noyce_core::SessionState::Idle,
        pid: None,
        started_at: chrono::Utc::now(),
        last_event_at: chrono::Utc::now(),
    }
}

async fn computer() -> Db {
    let mut db = Database::open_in_memory().expect("database");
    let checkpoint = noyce_store::SourceCheckpoint {
        file_path: "/fixture.jsonl".to_owned(),
        last_read_offset: 0,
        file_size: 0,
        fingerprint: "fp".to_owned(),
        last_ingested_at: chrono::Utc::now(),
    };
    let codex = noyce_core::AgentId::Codex;
    db.commit_batch(
        &[noyce_core::Project::from_origin(None, "/fixture", None)],
        &[
            session("codex:shared", codex, "gpt-5-codex"),
            session("codex:secret", codex, "gpt-5-codex"),
        ],
        &[],
        &[],
        &[],
        &checkpoint,
    )
    .expect("sessions");
    for (chat, text) in [
        ("codex:shared", "Fix the tests"),
        ("codex:secret", "My salary"),
    ] {
        db.save_conversation_launch(chat, "codex", "/fixture", None)
            .expect("chat");
        say_in(&db, chat, &format!("{chat}-1"), ChatRole::User, text);
    }
    say_in(
        &db,
        "codex:shared",
        "s-2",
        ChatRole::Tool,
        "cat /home/me/.env",
    );
    say_in(
        &db,
        "codex:shared",
        "s-3",
        ChatRole::Assistant,
        "They pass now.",
    );
    Arc::new(Mutex::new(db))
}

async fn invited(db: &Db, base: &str, level: &str) -> (String, String) {
    let ask = json!({"chat":"codex:shared","level":level,"hours":24});
    let made = invite(db, &ask, base.to_owned()).await.expect("invited");
    let (id, link) = (made["id"].as_str(), made["link"].as_str());
    (id.expect("id").to_owned(), link.expect("link").to_owned())
}

async fn guest_row(db: &Db, id: &str) -> Value {
    let all = list(db, None).await;
    let guests = all["guests"].as_array().expect("guests");
    guests
        .iter()
        .find(|it| it["id"] == id)
        .expect("guest")
        .clone()
}

async fn op(db: &Db, request: Value) -> Said {
    command(db, &request).await
}

/// Lets a guest in the way the owner does: by the code both see.
async fn let_in(db: &Db, id: &str, browser: &mut Browser) {
    let row = guest_row(db, id).await;
    assert_eq!(row["code"], browser.channel.verify_code());
    op(db, json!({"op":"admit","id":id,"code":row["code"]}))
        .await
        .expect("admitted");
    assert_eq!(browser.hear("guest_state").await["state"], "in");
}

#[tokio::test]
async fn a_guest_reads_the_shared_chat_and_no_other() {
    let (base, seen) = relay().await;
    let db = computer().await;
    let (id, link) = invited(&db, &base, "view").await;
    let (mut mia, state) = Browser::join(&base, &link, 5, "Mia").await;
    assert_eq!(
        (&state["state"], &state["name"]),
        (&json!("asking"), &json!("Mia"))
    );
    // Nothing before the owner compared the code.
    let early = mia.ask(json!({"type":"guest_chats"})).await;
    assert_eq!(early["message"], NOT_SHARED);
    let wrong = op(&db, json!({"op":"admit","id":id,"code":"not it"})).await;
    assert!(wrong.is_err());
    let_in(&db, &id, &mut mia).await;

    let chats = mia.ask(json!({"type":"guest_chats"})).await;
    let list = chats["chats"].as_array().expect("chats");
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["id"], "codex:shared");
    let chat = mia
        .ask(json!({"type":"guest_chat","chat":"codex:shared"}))
        .await;
    let said: Vec<_> = chat["messages"]
        .as_array()
        .expect("messages")
        .iter()
        .map(|it| {
            (
                it["role"].as_str().unwrap(),
                it["text"].as_str(),
                it["tool"].as_str(),
            )
        })
        .collect();
    // Of a tool only its name: what it read or ran is the owner's.
    assert_eq!(
        said,
        [
            ("user", Some("Fix the tests"), None),
            ("tool", None, Some("Bash")),
            ("assistant", Some("They pass now."), None),
        ]
    );
    assert_eq!(
        chat["more"], false,
        "nothing comes before the first message"
    );
    let last = mia
        .ask(json!({"type":"guest_chat","chat":"codex:shared","limit":1}))
        .await;
    assert_eq!(last["more"], true);
    for (kind, chat) in [
        ("guest_chat", "codex:secret"),
        ("guest_writing", "codex:secret"),
        ("guest_chat", ""),
        ("guest_suggest", "codex:shared"),
        ("chat", "codex:shared"),
        ("sessions", ""),
        ("prompt", "codex:shared"),
        ("terminal_input", "codex:shared"),
    ] {
        let no = mia
            .ask(json!({"type":kind,"chat":chat,"session_id":chat,"id":"x","text":"x"}))
            .await;
        assert_eq!(
            (&no["type"], &no["message"]),
            (&json!("error"), &json!(NOT_SHARED)),
            "{kind}"
        );
    }
    let seen = String::from_utf8_lossy(&seen.lock().expect("seen")).into_owned();
    for word in ["Fix the tests", "Mia", "codex:shared", "salary"] {
        assert!(!seen.contains(word), "{word} was readable at the relay");
    }
}

#[tokio::test]
async fn a_link_lets_one_browser_in_and_that_one_again() {
    let (base, _) = relay().await;
    let db = computer().await;
    let (id, link) = invited(&db, &base, "view").await;
    let forged = format!("{}{}", &link[..link.len() - 64], "0".repeat(64));
    let (mut thief, state) = Browser::join(&base, &forged, 9, "Eve").await;
    assert_eq!(state["state"], "refused");
    assert!(thief.is_over().await);
    assert_eq!(
        guest_row(&db, &id).await["state"],
        "invited",
        "the link still works"
    );

    let (mut mia, _) = Browser::join(&base, &link, 5, "Mia").await;
    let_in(&db, &id, &mut mia).await;
    drop(mia);
    // Whoever has the link now is too late, also with a frame of the right shape.
    let (mut thief, state) = Browser::join(&base, &link, 9, "Eve").await;
    assert_eq!(state["state"], "refused");
    assert!(thief.is_over().await);
    let mut thief = Browser::open(&base, &link, 9).await;
    thief.say(&json!({"type":"guest_back"})).await;
    assert_eq!(thief.hear("guest_state").await["state"], "refused");
    drop(thief);
    let mut mia = Browser::open(&base, &link, 5).await;
    mia.say(&json!({"type":"guest_back"})).await;
    assert_eq!(mia.hear("guest_state").await["state"], "in");
    let chats = mia.ask(json!({"type":"guest_chats"})).await;
    assert_eq!(chats["chats"][0]["id"], "codex:shared");
}

#[tokio::test]
async fn a_browser_that_never_heard_the_answer_asks_again_with_the_same_link() {
    let (base, _) = relay().await;
    let db = computer().await;
    let (id, link) = invited(&db, &base, "view").await;
    let mut mia = Browser::open(&base, &link, 5).await;
    let secret = link.rsplit('.').next().expect("secret");
    mia.say(&json!({"type":"guest_join","secret":secret,"name":"Mia"}))
        .await;
    while guest_row(&db, &id).await["state"] != "asking" {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    drop(mia);
    let (mut mia, state) = Browser::join(&base, &link, 5, "Mia").await;
    assert_eq!(state["state"], "asking");
    let_in(&db, &id, &mut mia).await;
}

#[tokio::test]
async fn a_reloaded_page_says_hello_on_the_same_connection_and_gets_a_new_code() {
    let (base, _) = relay().await;
    let db = computer().await;
    let (id, link) = invited(&db, &base, "view").await;
    let (mut mia, _) = Browser::join(&base, &link, 5, "Mia").await;
    let before = guest_row(&db, &id).await["code"].clone();
    assert_eq!(before, mia.channel.verify_code());
    let hello =
        json!({"type":"hello","public_key":RemoteKeyPair::from_private([5; 32]).public_key_hex()});
    mia.socket
        .send(Message::Binary(hello.to_string().into()))
        .await
        .expect("hello");
    while !guest_row(&db, &id).await["code"].is_null() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let old = op(&db, json!({"op":"admit","id":id,"code":before})).await;
    assert!(old.is_err(), "the code of a connection that is gone");
}

#[tokio::test]
async fn taking_access_away_ends_the_connection_and_the_link() {
    let (base, _) = relay().await;
    let db = computer().await;
    let (id, link) = invited(&db, &base, "view").await;
    let (mut mia, _) = Browser::join(&base, &link, 5, "Mia").await;
    let_in(&db, &id, &mut mia).await;
    assert_eq!(guest_row(&db, &id).await["here"], true);
    op(&db, json!({"op":"end","id":id})).await.expect("ended");
    assert_eq!(mia.hear("guest_state").await["state"], "ended");
    assert!(mia.is_over().await);
    for _ in 0..100 {
        if !links().contains_key(&id) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(!links().contains_key(&id), "the room is closed");
    let row = guest_row(&db, &id).await;
    assert_eq!(
        (&row["state"], &row["here"]),
        (&json!("ended"), &json!(false))
    );
    assert!(
        op(&db, json!({"op":"level","id":id,"level":"suggest"}))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn access_that_runs_out_ends_without_anyone_doing_anything() {
    let (base, _) = relay().await;
    let db = computer().await;
    let (id, room, secret) = ("soon-over", random_hex(16).unwrap(), "a".repeat(64));
    let guest = Guest {
        id: id.into(),
        room: room.clone(),
        name: String::new(),
        level: Level::View,
        state: GuestState::Invited,
        peer_key: None,
        created_at: now(),
        ends_at: now() + 3,
        chats: vec!["codex:shared".into()],
    };
    let hash = guest::hash_secret(&secret).expect("hash");
    assert!(db.lock().await.invite_guest(&guest, &hash).expect("kept"));
    let key = room_key(&noyce_platform::noyce_home(), &room).expect("key");
    let link = format!(
        "https://noyce.dev/join#{room}.{}.{secret}",
        key.public_key_hex()
    );
    start(&db, base.clone(), guest);
    let (mut mia, _) = Browser::join(&base, &link, 5, "Mia").await;
    let_in(&db, id, &mut mia).await;
    assert!(mia.is_over().await);
    let late = answer(&db, id, &json!({"type":"guest_chats"})).await;
    assert_eq!(late["message"], NOT_SHARED);
}

#[tokio::test]
async fn a_suggestion_waits_for_the_owner_and_goes_out_as_they_read_it() {
    let (base, _) = relay().await;
    let db = computer().await;
    let (id, link) = invited(&db, &base, "view").await;
    let (mut mia, _) = Browser::join(&base, &link, 5, "Mia").await;
    let_in(&db, &id, &mut mia).await;
    op(&db, json!({"op":"level","id":id,"level":"suggest"}))
        .await
        .expect("level");
    assert_eq!(mia.hear("guest_state").await["level"], "suggest");
    let write =
        |text: &str| json!({"type":"guest_suggest","chat":"codex:shared","id":"one","text":text});
    let bad = mia.ask(write("Run \u{202e}this")).await;
    assert!(bad["message"].as_str().unwrap().contains("cannot be seen"));
    let kept = mia.ask(write("Run the linter too")).await;
    assert_eq!(kept["type"], "guest_suggested");
    let again = mia.ask(write("Run the linter too")).await;
    assert_eq!(again["id"], kept["id"], "a retry is the same one");

    let waiting = list(&db, None).await["suggestions"].clone();
    assert_eq!(waiting.as_array().expect("list").len(), 1);
    assert_eq!(
        (
            &waiting[0]["name"],
            &waiting[0]["text"],
            &waiting[0]["chat"]
        ),
        (
            &json!("Mia"),
            &json!("Run the linter too"),
            &json!("codex:shared")
        )
    );
    // Nothing reached the agent by itself.
    let queued = db
        .lock()
        .await
        .scheduled_messages("codex:shared")
        .expect("queue");
    assert!(queued.is_empty());
    let other = op(
        &db,
        json!({"op":"accept","id":kept["id"],"text":"Delete everything"}),
    )
    .await;
    assert!(other.is_err());
    // No agent runs here, so the yes cannot be carried out: it waits again and says why.
    let failed = op(
        &db,
        json!({"op":"accept","id":kept["id"],"text":"Run the linter too"}),
    )
    .await;
    assert!(failed.is_err(), "{failed:?}");
    let mine = mia
        .ask(json!({"type":"guest_suggestions","chat":"codex:shared"}))
        .await;
    assert_eq!(mine["suggestions"][0]["state"], "waiting");
    op(&db, json!({"op":"decline","id":kept["id"]}))
        .await
        .expect("no");
    let mine = mia
        .ask(json!({"type":"guest_suggestions","chat":"codex:shared"}))
        .await;
    assert_eq!(mine["suggestions"][0]["state"], "declined");
    let late = mia
        .ask(json!({"type":"guest_take_back","chat":"codex:shared","id":kept["id"]}))
        .await;
    assert_eq!(late["type"], "error");
}

#[tokio::test]
async fn two_guests_know_nothing_of_each_other() {
    let (base, _) = relay().await;
    let db = computer().await;
    let (one, link_one) = invited(&db, &base, "suggest").await;
    let ask = json!({"chat":"codex:secret","level":"suggest","hours":24});
    let made = invite(&db, &ask, base.clone()).await.expect("invited");
    let (two, link_two) = (made["id"].as_str().unwrap(), made["link"].as_str().unwrap());
    let (mut mia, _) = Browser::join(&base, &link_one, 5, "Mia").await;
    let (mut tom, _) = Browser::join(&base, link_two, 6, "Tom").await;
    let_in(&db, &one, &mut mia).await;
    let_in(&db, two, &mut tom).await;
    let kept = mia
        .ask(json!({"type":"guest_suggest","chat":"codex:shared","id":"one","text":"Hi"}))
        .await;
    for request in [
        json!({"type":"guest_chat","chat":"codex:shared"}),
        json!({"type":"guest_suggestions","chat":"codex:shared"}),
        json!({"type":"guest_take_back","chat":"codex:shared","id":kept["id"]}),
    ] {
        assert_eq!(tom.ask(request).await["message"], NOT_SHARED);
    }
    let taken = tom
        .ask(json!({"type":"guest_take_back","chat":"codex:secret","id":kept["id"]}))
        .await;
    assert_eq!(taken["type"], "error");
    op(&db, json!({"op":"end","id":two})).await.expect("ended");
    assert!(tom.is_over().await);
    let still = mia.ask(json!({"type":"guest_chats"})).await;
    assert_eq!(still["chats"][0]["id"], "codex:shared");
}

#[tokio::test]
async fn the_owner_sees_the_guests_of_the_chat_they_look_at() {
    let (base, _) = relay().await;
    let db = computer().await;
    let (id, _) = invited(&db, &base, "view").await;
    let here = list(&db, Some("codex:shared")).await;
    assert_eq!(here["guests"][0]["id"], id.as_str());
    let there = list(&db, Some("codex:secret")).await;
    assert_eq!(there["guests"], json!([]));
}

#[tokio::test]
async fn news_of_a_chat_reaches_only_who_sees_it() {
    let db = computer().await;
    let guest = |chats: &[&str]| Guest {
        id: "g".into(),
        room: "r".into(),
        name: "Mia".into(),
        level: Level::View,
        state: GuestState::In,
        peer_key: None,
        created_at: 0,
        ends_at: i64::MAX,
        chats: chats.iter().map(|it| (*it).to_owned()).collect(),
    };
    let news = || vec!["codex:secret".to_owned()];
    assert!(theirs(&db, &guest(&["codex:secret"]), news()).await);
    assert!(!theirs(&db, &guest(&["codex:shared"]), news()).await);
    assert!(!theirs(&db, &guest(&["codex:shared"]), Vec::new()).await);
}

#[tokio::test]
async fn a_guest_hears_what_became_of_their_own_suggestion_and_nobody_elses() {
    let (base, _) = relay().await;
    let db = computer().await;
    let (mia_id, link) = invited(&db, &base, "suggest").await;
    let (noor_id, _) = invited(&db, &base, "suggest").await;
    let (mut mia, _) = Browser::join(&base, &link, 5, "Mia").await;
    let_in(&db, &mia_id, &mut mia).await;
    let kept = mia
        .ask(json!({"type":"guest_suggest","chat":"codex:shared","id":"one","text":"Run it"}))
        .await;
    let of = async |id: &str| {
        let guests = db.lock().await.guests().expect("guests");
        let guest = guests.into_iter().find(|it| it.id == id).expect("guest");
        suggested(&db, &guest).await
    };
    let id = kept["id"].as_str().expect("id").to_owned();
    assert_eq!(of(&mia_id).await, [(id.clone(), "waiting")]);
    // The news of having suggested it comes before or after the answer: it is over before the
    // owner decides.
    let quiet = Duration::from_millis(300);
    while tokio::time::timeout(quiet, mia.next()).await.is_ok() {}
    op(&db, json!({"op":"decline","id":id})).await.expect("no");
    mia.hear("guest_changed").await;
    assert_eq!(of(&mia_id).await, [(id, "declined")]);
    assert!(of(&noor_id).await.is_empty(), "nobody else hears of it");
}

#[tokio::test]
async fn an_invitation_is_for_a_chat_that_is_here_and_not_jakes() {
    let db = computer().await;
    db.lock()
        .await
        .jake_add_session("codex:jake", None, "chat", "codex")
        .expect("jake");
    db.lock()
        .await
        .save_conversation_launch("codex:jake", "codex", "/fixture", None)
        .expect("chat");
    let base = "ws://127.0.0.1:1/relay".to_owned();
    for (ask, why) in [
        (
            json!({"chat":"codex:jake","level":"view","hours":24}),
            "Jake's",
        ),
        (
            json!({"chat":"codex:none","level":"view","hours":24}),
            "not on this computer",
        ),
        (
            json!({"chat":"codex:shared","level":"full","hours":24}),
            "View or Suggest",
        ),
        (
            json!({"chat":"codex:shared","level":"view","hours":0}),
            "how long",
        ),
        (
            json!({"chat":"codex:shared","level":"view","hours":9999}),
            "how long",
        ),
        (json!({"level":"view","hours":24}), "missing"),
    ] {
        let said = invite(&db, &ask, base.clone()).await.expect_err("refused");
        assert!(said.contains(why), "{said}");
    }
    assert!(
        list(&db, None).await["guests"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn each_room_has_a_key_of_its_own_that_stays() {
    let home = tempfile::tempdir().expect("home");
    let key = |room: &str| room_key(home.path(), room).expect("key").public_key_hex();
    assert_eq!(key("a"), key("a"));
    assert_ne!(key("a"), key("b"));
    // A damaged file opens no room, and is not replaced: links that work would stop working.
    std::fs::write(home.path().join("guest-key"), b"short").expect("damage");
    assert!(room_key(home.path(), "a").is_none());
}

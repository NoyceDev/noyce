use super::engine_tests::log;
use super::outbox::Outbox;
use super::tests::serve;
use super::tools::{definitions, work};
use super::{call, memory};
use crate::connections::{Endpoints, Provider, connect_for_test};
use crate::integration_tools::Apis;
use chrono::Utc;
use noyce_core::jake::{
    EventKind, EventSource, MorningPart, OutboxState, TaskStatus, TrustedAction,
};
use noyce_core::profiles::DEFAULT_PROFILE_ID;
use noyce_store::{Database, OutboxRow};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;
use tokio::sync::Mutex;

type Db = Arc<Mutex<Database>>;

/// Two projects, a chat of Jake's (`his`) and one of an agent (`other`) in the first.
fn home(dir: &tempfile::TempDir) -> Db {
    let mut db = Database::open_in_memory().unwrap();
    for name in ["shop", "shop-docs"] {
        let folder = dir.path().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        let folder = folder.to_string_lossy();
        let project = noyce_core::Project {
            // What a chat in the folder is counted to.
            id: if name == "shop" {
                memory::project_of(&folder)
            } else {
                name.into()
            },
            canonical_key: format!("github.com/acme/{name}"),
            repo_root: folder.to_string(),
            name: name.into(),
            git_branch: None,
        };
        db.commit_batch(&[project], &[], &[], &[], &[], &log(name))
            .unwrap();
        if name == "shop" {
            db.save_conversation_launch("other", "codex", &folder, None)
                .unwrap();
        }
    }
    db.jake_add_session("his", None, "chat", "codex").unwrap();
    Arc::new(Mutex::new(db))
}

async fn ask(db: &Db, chat: &str, tool: &str, args: Value) -> Result<String, String> {
    let request = json!({"type":"jake_agent","session_id":chat,"tool":tool,"args":args});
    let reply = call(db, &request).await;
    match reply["text"].as_str() {
        Some(text) => Ok(text.to_owned()),
        None => Err(reply["message"].as_str().unwrap().to_owned()),
    }
}

#[test]
fn the_tools_are_short_to_read() {
    for tool in definitions() {
        let size = tool.to_string().len();
        assert!(size < 1_950, "{}: {size}", tool["name"]);
    }
}

#[tokio::test]
async fn he_uses_the_chats_of_the_person_and_tells_what_came_back() {
    let dir = tempfile::tempdir().unwrap();
    let db = home(&dir);
    let chat = async |args: Value| ask(&db, "his", "noyce_chat", args).await;
    let list = json!({"op":"list"});
    ask(&db, "other", "noyce_chat", list.clone())
        .await
        .unwrap_err();
    let now = Utc::now();
    let says = async |role, text: &str, after: i64, state| {
        let at = now + chrono::Duration::seconds(after);
        let session = noyce_core::Session {
            id: "codex:cart".into(),
            agent: noyce_core::AgentId::Codex,
            surface: noyce_core::Surface::Cli,
            project_id: "shop-docs".into(),
            parent_session_id: None,
            model: None,
            title: Some("Empty carts".into()),
            state,
            pid: None,
            started_at: now,
            last_event_at: at,
        };
        let mut db = db.lock().await;
        db.commit_batch(&[], &[session], &[], &[], &[], &log(text))
            .unwrap();
        db.insert_chat_event(&noyce_core::ChatEvent {
            event_id: text.into(),
            session_id: "codex:cart".into(),
            turn_index: after,
            role,
            content: text.into(),
            tool_name: None,
            status: None,
            created_at: at,
        })
        .unwrap();
    };
    use noyce_core::{ChatRole::*, SessionState};
    says(User, "Why does it crash?", -20, SessionState::Idle).await;
    says(Assistant, "It divides by zero.", -10, SessionState::Idle).await;
    let seen = chat(list).await.unwrap();
    assert!(seen.contains("Empty carts (id codex:cart)"), "{seen}");
    // Which computer it runs on is one thing, that the phone shows it another.
    let here = super::spot::own_name(&*db.lock().await);
    assert!(seen.contains(&format!("runs on {here}")), "{seen}");
    assert!(!seen.contains("on their phone"), "{seen}");
    let seen = chat(json!({"op":"list","text":"nothing like it"})).await;
    assert_eq!(seen.unwrap(), "There is no such chat.");
    let read = chat(json!({"op":"read","chat":"empty carts"}))
        .await
        .unwrap();
    let said = "Person: Why does it crash?\n\nAgent: It divides by zero.";
    assert!(read.ends_with(said), "{read}");
    // His own conversation is no chat of theirs.
    chat(json!({"op":"read","chat":"his"})).await.unwrap_err();
    // Nobody is picked for them, and a wrong name starts nothing.
    let open = json!({"op":"open","project":"shop","text":"Look at it"});
    assert!(chat(open).await.unwrap_err().contains("Pass agent"));

    super::chats::follow(&db, "codex:cart", None, "Empty carts", "Codex")
        .await
        .unwrap();
    let news = async || {
        super::chats::look(&db).await.unwrap();
        let from = now - chrono::Duration::days(1);
        let (all, _) = super::chat::read_from(&*db.lock().await, false, from).unwrap();
        let about = all
            .into_iter()
            .filter(|it| it.chat_id.as_deref() == Some("codex:cart"));
        about.map(|it| it.text).collect::<Vec<_>>()
    };
    let on_it = "On it. Codex is working on Empty carts.";
    assert_eq!(news().await, [on_it], "what it said before is no answer");
    // What its agent asks on the way is passed on in its words, and only once.
    let options = json!([{"label":"Small","description":""},{"label":"Big","description":""}]);
    let size = json!({"id":"size","text":"Which size?","options":options});
    let size = serde_json::from_value(size).unwrap();
    let cards = crate::approvals::global();
    let card = cards
        .ask("codex", "codex:cart", "ask", &[size], 60)
        .unwrap();
    let needs = "I need you for Empty carts.\n\nCodex asks";
    let size = format!("{needs}: Which size? (Small, Big)\n\nTell me, or answer it in its chat.");
    assert_eq!(news().await, [on_it, &size]);
    cards.cancel(&card.id);
    let push = cards.create("codex", "codex:cart", "Bash", "git push", 60);
    let ok = format!("{needs} for your OK: git push\n\nTell me, or answer it in its chat.");
    assert_eq!(news().await, [on_it, &size, &ok]);
    assert_eq!(news().await, [on_it, &size, &ok], "told once");
    cards.cancel(&push.unwrap().id);
    says(Assistant, "I look at it now.", 60, SessionState::Thinking).await;
    assert_eq!(news().await, [on_it, &size, &ok], "it is not done");
    says(Assistant, "Fixed.", 70, SessionState::Idle).await;
    let done = [on_it, &size, &ok, "Done: Empty carts.\n\nFixed."];
    assert_eq!(news().await, done);
    assert_eq!(news().await, done, "told once");
}

#[test]
fn a_chat_says_where_it_runs_and_what_still_runs_in_it() {
    let row =
        |repo: &str, shown: bool| json!({"state":"idle","repo_path":repo,"remote_exposed":shown});
    let says = |row: &Value, jobs| super::chats::standing(row, jobs, "OMEN", Some("vm"));
    assert_eq!(says(&row("C:/shop", false), 0), "idle, runs on OMEN");
    let wsl = row(r"\\wsl.localhost\Ubuntu\home\a\shop", true);
    let all = "waits for 2 jobs it runs in the background, runs on OMEN in WSL Ubuntu, can also be opened on their phone";
    assert_eq!(says(&wsl, 2), all);
    assert_eq!(
        says(&row("ssh://me@vm/srv/shop", false), 0),
        "idle, runs on vm"
    );
    let busy = json!({"state":"tool","repo_path":"/shop"});
    assert_eq!(says(&busy, 2), "tool, runs on OMEN");
}

/// A chat whose agent does everything without asking: one yes of the person opens it to him,
/// a no or their own settings close it, and he can never open it himself.
#[tokio::test]
async fn he_writes_in_a_chat_with_full_access_after_one_yes_that_can_be_taken_back() {
    use crate::approvals::global;
    use noyce_core::approval::{Decider, Decision};
    let dir = tempfile::tempdir().unwrap();
    let db = home(&dir);
    {
        let db = db.lock().await;
        db.jake_add_session("his-write", None, "chat", "codex")
            .unwrap();
    }
    let chat = json!({"id":"claude-code:release","title":"2.6.0"});
    let may = async || {
        let mut asked = super::across::Asking::default();
        super::chats::may_write(&db, "his-write", &chat, "Is it done?", &mut asked).await
    };
    let decided = async |decision| {
        let said = async {
            loop {
                let mut all = global().pending();
                all.retain(|it| it.session_id == "his-write");
                if let Some(card) = all.pop() {
                    assert!(card.summary.contains("2.6.0"), "{}", card.summary);
                    let detail = card.detail.as_deref().unwrap_or_default();
                    assert!(detail.contains("Is it done?"), "{detail}");
                    assert!(detail.contains("without asking"), "{detail}");
                    global()
                        .decide(&card.id, decision, Decider::Console)
                        .unwrap();
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        };
        tokio::join!(may(), said).0
    };
    decided(Decision::Deny).await.unwrap_err();
    decided(Decision::Allow).await.unwrap();
    // Asked once: no card, no wait.
    let again = tokio::time::timeout(std::time::Duration::from_secs(2), may());
    again.await.expect("asked again").unwrap();
    let kept = db.lock().await.jake_settings().unwrap().writes_in;
    assert_eq!(kept.len(), 1);
    assert_eq!(
        (&*kept[0].chat, &*kept[0].title),
        ("claude-code:release", "2.6.0")
    );
    // Another chat was not meant.
    let other = json!({"id":"claude-code:other","title":"Other"});
    assert!(!super::chats::writes_in(&*db.lock().await, &other));
    // He cannot open one himself, and nobody can from a settings page: only take it back.
    let mine = json!({"command":"jake_settings","with":{"change":{"writes_in":[]}}});
    ask(&db, "his-write", "noyce_app", mine).await.unwrap_err();
    let set = async |writes_in: Value| {
        let request = json!({"type":"jake","op":"settings","settings":{"writes_in":writes_in}});
        crate::remote::dispatch(&db, request).await
    };
    let more = json!([kept[0], {"chat":"claude-code:other","title":"Other","since":Utc::now()}]);
    assert_eq!(set(more).await["type"], "error");
    assert_ne!(set(json!([])).await["type"], "error");
    assert!(!super::chats::writes_in(&*db.lock().await, &chat));
}

/// What he wrote in a chat of the person's is on their side there, marked as his, once.
#[tokio::test]
async fn what_he_wrote_in_a_chat_is_marked_and_the_same_words_of_the_person_are_not() {
    let dir = tempfile::tempdir().unwrap();
    let db = home(&dir);
    let db = db.lock().await;
    let now = Utc::now();
    super::chats::wrote(&db, "codex:cart", "Is it  done?", now).unwrap();
    let said = |id: &str, after: i64, text: &str| {
        let event = noyce_core::ChatEvent {
            event_id: id.into(),
            session_id: "codex:cart".into(),
            turn_index: after,
            role: noyce_core::ChatRole::User,
            content: text.into(),
            tool_name: None,
            status: None,
            created_at: now + chrono::Duration::seconds(after),
        };
        (after, event)
    };
    let mut rows = vec![
        said("before", -600, "Is it done?"),
        said("his", 3, "Is it done?"),
        said("theirs", 900, "Is it done?"),
        said("else", 4, "Go on"),
    ];
    super::chats::mark(&db, "codex:cart", &mut rows);
    let marked: Vec<_> = rows
        .iter()
        .filter(|it| it.1.status.as_deref() == Some(super::chats::FROM_JAKE))
        .map(|it| it.1.event_id.as_str())
        .collect();
    assert_eq!(marked, ["his"]);
    let mut rows = vec![said("lies", 5, "Go on")];
    rows[0].1.status = Some(super::chats::FROM_JAKE.into());
    super::chats::mark(&db, "codex:cart", &mut rows);
    assert_eq!(rows[0].1.status, None, "only what is on record counts");
}

#[tokio::test]
async fn he_does_in_noyce_what_the_person_can_and_asks_before_it_counts() {
    use crate::approvals::global;
    use noyce_core::approval::{Decider, Decision};
    let dir = tempfile::tempdir().unwrap();
    let db = home(&dir);
    {
        // The card says whose chat asks.
        let db = db.lock().await;
        db.jake_add_session("his-app", None, "chat", "codex")
            .unwrap();
    }
    let app = async |args: Value| ask(&db, "his-app", "noyce_app", args).await;
    let new = dir.path().join("new shop");
    let make = json!({"command":"folder_create","with":{"path":new,"git":true}});
    ask(&db, "other", "noyce_app", make.clone())
        .await
        .unwrap_err();
    app(make).await.unwrap();
    assert!(new.join(".git").exists());
    let seen = app(json!({"command":"projects"})).await.unwrap();
    assert!(seen.contains("new shop"), "{seen}");
    // Its files and Git, without a chat in it.
    std::fs::write(new.join("cart.js"), "1").unwrap();
    let there = async |command: &str, more: Value| {
        let mut with = json!({"session_id":new});
        let more = more.as_object().unwrap().clone();
        with.as_object_mut().unwrap().extend(more);
        app(json!({"command":command,"with":with})).await
    };
    for (command, more, part) in [
        ("git_repo_state", json!({}), "branch"),
        ("git_branches", json!({}), "branches"),
        ("repo_files", json!({}), "cart.js"),
        ("repo_file", json!({"path":"cart.js"}), "cart.js"),
        ("session_changes", json!({}), "cart.js"),
        ("git_stage", json!({"path":"cart.js"}), "ok"),
    ] {
        let said = there(command, more).await;
        assert!(
            said.as_ref().is_ok_and(|it| it.contains(part)),
            "{command}: {said:?}"
        );
    }
    // A chat's own things need a chat, and only he names a folder this way.
    let why = there("chat_compact", json!({})).await.unwrap_err();
    assert!(why.contains("new shop"), "{why}");
    let asked = json!({"type":"git_repo_state","session_id":new});
    let reply = crate::remote::dispatch(&db, asked).await;
    assert_eq!(reply["type"], "error", "{reply}");
    // Work can go there by its folder, also one Noyce has not seen.
    let found = super::tools::project(&*db.lock().await, dir.path().to_str()).unwrap();
    assert_eq!(Path::new(&found.repo_root), dir.path());

    // What only the person decides is not there, nor is a field he was not given.
    for command in [
        "jake",
        "credential_sync",
        "discord_token_save",
        "plugin_install",
    ] {
        let why = app(json!({"command":command})).await.unwrap_err();
        assert!(why.contains("the person does that"), "{command}: {why}");
    }
    let push = json!({"session_id":"other","message":"x","push":true});
    let why = app(json!({"command":"git_commit","with":push}))
        .await
        .unwrap_err();
    assert!(why.contains("session_id! message! staged_only"), "{why}");

    db.lock().await.rename_chat("other", "Carts").unwrap();
    let answer = async |decision| {
        for _ in 0..200 {
            let mut pending = global().pending();
            pending.retain(|it| it.session_id == "his-app");
            if let Some(card) = pending.pop() {
                global()
                    .decide(&card.id, decision, Decider::Console)
                    .unwrap();
                return card.summary;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        // Nobody was asked.
        String::new()
    };
    let delete =
        json!({"command":"chat_presentation","with":{"session_id":"other","action":"delete"}});
    let (said, card) = tokio::join!(app(delete.clone()), answer(Decision::Deny));
    assert!(card.starts_with("Delete the chat"), "{card}");
    assert!(said.unwrap_err().contains("said no"));
    assert!(
        db.lock()
            .await
            .conversation_launch("other")
            .unwrap()
            .is_some()
    );

    // His turn was over before the person said yes: he tells how it went. A no is known.
    let told = async || {
        let all = super::chat::read_from(
            &*db.lock().await,
            false,
            Utc::now() - chrono::Duration::hours(1),
        )
        .unwrap();
        all.0.into_iter().map(|it| it.text).collect::<Vec<_>>()
    };
    assert_eq!(told().await, Vec::<String>::new());
    let push = json!({"command":"git_push","with":{"session_id":"other"}});
    let (said, card) = tokio::join!(app(push), answer(Decision::Allow));
    assert_eq!(card, "Push the branch \u{201c}Carts\u{201d}?");
    let why = said.unwrap_err();
    let last = told().await.pop().unwrap();
    assert!(last.starts_with("I need you for Push the branch"), "{last}");
    assert!(last.contains(&why), "{last}");
    let (said, _) = tokio::join!(app(delete), answer(Decision::Allow));
    said.unwrap();
    let last = told().await.pop().unwrap();
    assert_eq!(last, "Done: Delete the chat \u{201c}Carts\u{201d}.");

    // "Start my Linear bugs on your own": said in the chat, and theirs to allow.
    let rules = async || db.lock().await.jake_settings().unwrap().auto_start;
    let alone = |on: bool| {
        let with = json!({"on":on,"source":"linear","label":"bug","project":"shop-docs"});
        json!({"command":"tickets_start_alone","with":with})
    };
    let (said, card) = tokio::join!(app(alone(true)), answer(Decision::Deny));
    assert!(card.contains("without asking"), "{card}");
    assert!(said.is_err() && rules().await.is_empty());
    let (said, _) = tokio::join!(app(alone(true)), answer(Decision::Allow));
    assert!(said.unwrap().contains("labelled bug, for shop-docs"));
    assert_eq!(rules().await[0].label.as_deref(), Some("bug"));
    assert!(db.lock().await.jake_settings().unwrap().enabled);
    app(alone(false)).await.unwrap();
    assert!(rules().await.is_empty());

    // They wrote again before he asked: he reads that first and holds nothing up.
    let wrote = db.lock().await;
    wrote
        .jake_add_message("meanwhile", "no, leave it", Utc::now())
        .unwrap();
    drop(wrote);
    let limit = std::time::Duration::from_secs(5);
    let said = tokio::time::timeout(limit, app(alone(true))).await.unwrap();
    assert!(said.unwrap_err().starts_with("There was no yes"));
    assert!(
        !global()
            .pending()
            .iter()
            .any(|it| it.session_id == "his-app")
    );
    let read = db.lock().await;
    read.jake_message_given("meanwhile", "his-app").unwrap();
    drop(read);
    assert!(rules().await.is_empty());

    // Settings: what widens what he does or who reaches him asks; what he may send is not his to change.
    let set =
        |command: &str, change: Value| app(json!({"command":command,"with":{"change":change}}));
    set(
        "jake_settings",
        json!({"morning_at":"08:00:00","nudges":false,"tells_checks":false,"morning_without":["mail"]}),
    )
    .await
    .unwrap();
    let (said, card) = tokio::join!(
        set("jake_settings", json!({"concurrency":2})),
        answer(Decision::Deny)
    );
    assert!(said.is_err() && card.contains("settings"), "{card}");
    for theirs in ["machines", "trusted"] {
        let why = set("jake_settings", json!({theirs: true}))
            .await
            .unwrap_err();
        assert!(why.contains("The person changes that"), "{why}");
    }
    let now = db.lock().await.jake_settings().unwrap();
    assert!(!now.nudges && now.morning_at.is_some() && now.concurrency == 1);
    assert!(!now.tells_checks && now.morning_without == [MorningPart::Mail]);
    // Reading them tells his agent what can be left out.
    let settings = app(json!({"command":"jake_settings"})).await.unwrap();
    assert!(
        settings.contains("morning_parts") && settings.contains("automations"),
        "{settings}"
    );
    let all = app(json!({"command":"notification_settings"}))
        .await
        .unwrap();
    assert!(all.contains("quiet"), "{all}");
    set("notification_settings", json!({"turn_finished":false}))
        .await
        .unwrap();
    let now = db.lock().await.get_notification_settings().unwrap();
    assert!(!now.turn_finished);
    set("notification_settings", json!({"nope":1}))
        .await
        .unwrap_err();
    // What is not set yet cannot be copied: how it is written is told.
    let why = set("notification_settings", json!({"quiet":{"from":"23:00"}}))
        .await
        .unwrap_err();
    assert!(why.contains("expected a tuple of size 2"), "{why}");
    let told = r#"["23:00","07:00"]"#;
    let tool = super::app::definition();
    assert!(tool["description"].as_str().unwrap().contains(told));
    let quiet: Value = serde_json::from_str(told).unwrap();
    set("notification_settings", json!({"quiet":quiet}))
        .await
        .unwrap();
    let now = db.lock().await.get_notification_settings().unwrap();
    assert!(now.quiet.is_some());
}

/// Work without a ticket is called what the agent calls it, so it can say so.
#[test]
fn work_can_be_given_a_short_name() {
    let tools = definitions();
    let jake = tools.iter().find(|it| it["name"] == "noyce_jake").unwrap();
    assert!(jake["inputSchema"]["properties"]["title"].is_object());
}

/// What the person asked him for on 2026-12-24 and he could not do.
#[tokio::test]
async fn he_shows_a_chat_on_the_phone_and_answers_what_its_agent_asks() {
    use crate::approvals::global;
    use noyce_core::approval::{Decider, Decision};
    let dir = tempfile::tempdir().unwrap();
    let db = home(&dir);
    let new = dir.path().join("shop");
    {
        let db = db.lock().await;
        db.jake_add_session("his-remote", None, "chat", "codex")
            .unwrap();
        db.rename_chat("other", "Carts").unwrap();
    }
    let app = async |args: Value| ask(&db, "his-remote", "noyce_app", args).await;
    let answer = async |decision| {
        for _ in 0..200 {
            let mut pending = global().pending();
            pending.retain(|it| it.session_id == "his-remote");
            if let Some(card) = pending.pop() {
                global().decide(&card.id, decision, Decider::Phone).unwrap();
                return card.summary;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        String::new()
    };
    // "Turn on remote for that chat": done at once, wherever they say it.
    let shown = async || {
        let request = json!({"type":"sessions","limit":50});
        let all = crate::remote::dispatch(&db, request).await;
        let mut all = all["sessions"].as_array().unwrap().clone();
        all.retain(|it| it["id"] == "other");
        all[0]["remote_exposed"] == true
    };
    for on in [true, false, true] {
        let with = json!({"session_id":"carts","remote_exposed":on});
        app(json!({"command":"set_chat_remote","with":with}))
            .await
            .unwrap();
        assert_eq!(shown().await, on);
    }

    // What the agent asks there is answered with what the person said.
    let reply = |with: Value| json!({"command":"approval","with":with});
    let none = app(reply(json!({"session_id":"other","decision":"allow"}))).await;
    assert!(none.unwrap_err().contains("Nothing waits"));
    let key = json!({"session_id":"other","key":"1"});
    let none = app(reply(key)).await;
    assert!(
        none.unwrap_err().contains("Nothing waits"),
        "nor in its terminal"
    );
    let options = json!([{"label":"Small","description":""},{"label":"Big","description":""}]);
    let size = json!({"id":"size","text":"Which size?","options":options});
    let size = serde_json::from_value(size).unwrap();
    let card = global().ask("codex", "other", "ask", &[size], 60).unwrap();
    let why = app(reply(json!({"session_id":"other"}))).await.unwrap_err();
    assert!(why.contains("Which size?"), "{why}");
    let big = json!({"session_id":"other","answers":["Big"]});
    app(reply(big)).await.unwrap();
    assert!(global().pending().iter().all(|it| it.id != card.id));
    // What it wants to do, only after they saw it. A no is passed on at once.
    let push = || {
        global()
            .create("codex", "other", "Bash", "git push", 60)
            .unwrap()
    };
    let state = |id: &str| global().pending().iter().any(|it| it.id == id);
    let allow = json!({"session_id":"other","decision":"allow"});
    let card = push();
    let (said, asked) = tokio::join!(app(reply(allow.clone())), answer(Decision::Deny));
    assert!(asked.starts_with("Allow this in"), "{asked}");
    assert!(said.is_err() && state(&card.id), "it still waits");
    let (said, _) = tokio::join!(app(reply(allow)), answer(Decision::Allow));
    said.unwrap();
    assert!(!state(&card.id));
    let card = push();
    app(reply(json!({"session_id":"other","decision":"deny"})))
        .await
        .unwrap();
    assert!(!state(&card.id));

    // Trust in a project is theirs to give, and all of it only by hand.
    let trust =
        |level: &str| json!({"command":"set_project_trust","with":{"folder":new,"level":level}});
    for all in ["skip_all", "yolo"] {
        let why = app(trust(all)).await.unwrap_err();
        assert!(why.contains("by the person"), "{why}");
    }
    let (said, asked) = tokio::join!(app(trust("edits")), answer(Decision::Deny));
    assert!(asked.contains("without asking") && said.is_err(), "{asked}");
    let theirs = json!({"command":"terminal_input","with":{"terminal_id":"other","text":"ls"}});
    let (said, _) = tokio::join!(app(theirs), answer(Decision::Allow));
    assert!(said.unwrap_err().contains("workspace_terminals"));
}

/// Whatever the app can do he can do, unless it is written down here why not.
#[test]
fn every_command_of_the_app_is_his_or_kept_for_the_person() {
    // A worker's chat is a chat, which he writes to and reads through noyce_chat.
    // Each of these is there under another name: in noyce_chat, noyce_jake, noyce_automation,
    // noyce_targets, in a command of noyce_app (repo_clone, git_open_pr, session_changes), or
    // in the tool of a service (tickets).
    const OTHER_TOOLS: &str = "prompt interrupt launch switch sessions chat approvals handoff_prepare \
        jake tasks jira_issues task_preview automation_jobs_list automation_job_run \
        automation_job_pause automation_runs_list models repo_prepare repo_prep_status \
        worktree_open_pr ssh_launch continue_here chat_handoff handoff_summarize upload_attachment \
        changes export_chat orchestration_create orchestration_add orchestration_run \
        workers_message workers_read";
    // What cannot go through a conversation: passwords and keys, new code that runs in Noyce, and
    // what only makes sense on the screen. Which apps an agent may use on this computer is the
    // person's to say (the desktop_ commands): Jake uses the computer himself, so he does not
    // give or keep that permission. Nor does he turn a part of Noyce on or off (the features.
    // commands, which the phone's Settings use): computer use and account sync are among them.
    const THEIRS: &str = "\
             \
           \
          credential_sync  jira_link  jake_devices \
        ssh_always_on_finish_signin ssh_always_on_plan   \
         \
        discord_app_id_save  discord_test bot_connector_delete  \
         bot_memory_export   \
          git_apply_selection    \
           discord_token_remove \
        discord_token_save bot_connector_save  bot_memory_delete device_bind device_readiness \
           \
        unified_profile_agent_unlink   ssh_always_on_setup \
           \
        agent_graph side_chat_link side_chat_plan plugin_stage \
          ssh_machine_terminal ssh_machine_terminal_close ssh_session agent_terminal \
          agent_terminal_close \
          terminal_shell_default  terminal_subscribe \
        terminal_unsubscribe    \
        android_action    ios_action  \
        plugin_cancel   plugin_install  \
        plugin_update     \
         \
         agent_graph_session  browser_library browser_poll browser_reply \
        browser_waiting  chat_copies chat_image chat_find message_being_written task_output conflict_notify \
          dictation_transcribe folder_place  \
         lsp_cancel lsp_diagnostics pr_loop_draft pull_request_chat review_drafts  \
        switch_target \
        chat_turns turn_diff chat_version go_back_look go_back go_back_undo \
        desktop_access desktop_grant_remove desktop_pointer_set desktop_routine_delete \
        desktop_sensitive_set desktop_status desktop_allow_all_set desktop_step_questions_set \
        features.get features.set";
    let answers = include_str!("../remote.rs");
    // Of a line in a comparison, of the link to a phone, of a piece of a document, and an answer.
    const NO_COMMANDS: [&str; 10] = [
        "add",
        "code",
        "enroll",
        "hello",
        "item",
        "file",
        "json",
        "prompt_ack",
        "resume",
        "text",
    ];
    let mut left = Vec::new();
    let mut folders = vec![std::path::PathBuf::from("../../web/app-ui")];
    while let Some(folder) = folders.pop() {
        for it in std::fs::read_dir(folder).unwrap() {
            let path = it.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|it| it == "ts" || it == "tsx") {
                let code = std::fs::read_to_string(&path).unwrap();
                // However the call is written: only what Noyce answers counts.
                for part in code.split("type: '").skip(1) {
                    let name = part.split('\'').next().unwrap();
                    let asks = answers.contains(&format!("\"{name}\""));
                    if !asks || NO_COMMANDS.contains(&name) {
                        continue;
                    }
                    let known = OTHER_TOOLS
                        .split_whitespace()
                        .chain(THEIRS.split_whitespace());
                    if !known.chain(super::app::names()).any(|it| it == name) {
                        left.push(name.to_owned());
                    }
                }
            }
        }
    }
    left.sort_unstable();
    left.dedup();
    assert!(
        left.is_empty(),
        "Give Jake these, or say above why not: {}",
        left.join(" ")
    );
}

/// He told the person to approve a task that another version of Noyce had stopped.
#[tokio::test]
async fn he_reads_why_a_task_stopped() {
    let dir = tempfile::tempdir().unwrap();
    let db = home(&dir);
    let apis = Apis::live();
    let args =
        json!({"op":"start","title":"Fix the export","project":"shop","what":"Fix the export"});
    let said = work(&db, &args, &apis).await.unwrap();
    assert!(
        said.starts_with("Queued: ") && !said.contains("Started"),
        "{said}"
    );
    let task = db.lock().await.jake_tasks(false).unwrap().remove(0);
    let why = "LAPTOP has another version of Noyce. Update both.";
    super::engine::ask(&db, &task, why).await.unwrap();
    for args in [
        json!({"op":"status"}),
        json!({"op":"task","task":task.ticket_key}),
    ] {
        let said = work(&db, &args, &apis).await.unwrap();
        assert!(said.contains(why), "{said}");
        assert!(!said.contains("approval"), "{said}");
    }
}

/// Asked to put work more clearly, he writes his wording beside theirs, and it waits for them.
#[tokio::test]
async fn refined_work_waits_until_the_person_has_looked() {
    let dir = tempfile::tempdir().unwrap();
    let db = home(&dir);
    let apis = Apis::live();
    let tool = async |args: Value| work(&db, &args, &apis).await;
    let task = async |id: &str| db.lock().await.jake_task(id).unwrap().unwrap();
    let theirs = "Fix the export, leave the API alone";
    let mine = "The export must not crash on empty rows. The API stays as it is.";
    let shop = dir.path().join("shop");
    std::fs::write(shop.join("AGENTS.md"), "Money is kept in cents.").unwrap();
    std::fs::write(shop.join("export.rs"), "fn export_rows() {}\n").unwrap();
    std::fs::write(shop.join(".env"), "EXPORT_KEY=hush\n").unwrap();
    for args in [
        &["init", "-q"][..],
        &["add", "-f", "."],
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-qm",
            "First export",
        ],
    ] {
        let git = std::process::Command::new("git")
            .current_dir(&shop)
            .args(args)
            .status();
        assert!(git.unwrap().success());
    }
    // He cannot word it before he has the project in view.
    let new = json!({"op":"refine","project":"shop","title":"Fix the export","what":theirs,
        "agent":"codex","text":mine});
    let seen = tool(new.clone()).await.unwrap();
    assert!(seen.starts_with("Nothing is saved yet"), "{seen}");
    for there in [
        "Money is kept in cents.",
        "export.rs",
        "1:fn export_rows() {}",
        "First export",
    ] {
        assert!(seen.contains(there), "{there}: {seen}");
    }
    assert!(!seen.contains("hush") && !seen.contains(".env"), "{seen}");
    assert!(db.lock().await.jake_tasks(false).unwrap().is_empty());
    let said = tool(new).await.unwrap();
    assert!(said.starts_with("Not started"), "{said}");
    let id = db.lock().await.jake_tasks(false).unwrap().remove(0).id;
    let was = task(&id).await;
    let wanted = was.wanted.clone().unwrap();
    assert_eq!(was.status, TaskStatus::Proposed);
    assert_eq!(wanted.said.as_deref(), Some(theirs));
    assert_eq!(wanted.refined.as_deref(), Some(mine));
    assert_eq!(wanted.agent.as_deref(), Some("codex"));
    let news = db.lock().await.jake_brief_items(false).unwrap();
    assert!(
        news.iter().any(|it| it.task_id.as_ref() == Some(&id)
            && it.kind == noyce_core::jake::BriefKind::Refined)
    );

    // Only the wording can change, and he cannot start it in the same turn.
    let key = was.ticket_key.clone();
    let other = json!({"op":"refine","task":key,"text":"x","agent":"claude"});
    assert!(tool(other).await.is_err());
    for start in [
        json!({"op":"start","task":key}),
        json!({"op":"start","task":key,"what":"x"}),
    ] {
        assert!(tool(start).await.unwrap_err().starts_with("Not started"));
    }
    // Nor does what a chat leaves for him count as their answer.
    let now = Utc::now() + chrono::Duration::seconds(1);
    let note = db.lock().await.jake_add_own("n1", "chat", "Start it.", now);
    note.unwrap();
    assert!(tool(json!({"op":"start","task":key})).await.is_err());
    assert_eq!(task(&id).await, was);

    // Their own words: his are gone.
    crate::remote::dispatch_with_origin(
        &db,
        json!({"type":"jake","op":"start","task":key,"words":"mine"}),
        crate::remote::CommandOrigin::Local,
    )
    .await;
    let on = task(&id).await;
    assert_eq!(on.status, TaskStatus::Queued);
    let wanted = on.wanted.unwrap();
    assert_eq!(
        (wanted.said.as_deref(), wanted.refined),
        (Some(theirs), None)
    );
    assert_eq!(wanted.agent.as_deref(), Some("codex"));
    // What is under way is not worded again.
    let late = json!({"op":"refine","task":key,"text":mine});
    assert!(tool(late).await.is_err());

    // With the setting on, new work waits until they were asked and have answered. Each is asked
    // for on its own, and a note of a chat is no answer.
    let mut settings = db.lock().await.jake_settings().unwrap();
    settings.refines = true;
    db.lock().await.jake_set_settings(&settings).unwrap();
    let tasks = async || db.lock().await.jake_tasks(false).unwrap().len();
    let before = tasks().await;
    for (n, title) in ["Faster search", "Darker theme"].iter().enumerate() {
        let new = json!({"op":"start","project":"shop","title":title,"what":title});
        let said = tool(new.clone()).await.unwrap();
        assert!(
            said.starts_with("Not started. They want to be asked"),
            "{said}"
        );
        let at = Utc::now();
        let guard = db.lock().await;
        guard
            .jake_add_own(&format!("note{n}"), "chat", "Yes.", at)
            .unwrap();
        drop(guard);
        let said = tool(new.clone()).await.unwrap();
        assert!(said.starts_with("Not started"), "{said}");
        assert_eq!(tasks().await, before + n);
        let guard = db.lock().await;
        guard
            .jake_add_message(&format!("no{n}"), "No, just start.", Utc::now())
            .unwrap();
        drop(guard);
        let said = tool(new).await.unwrap();
        assert!(said.starts_with("Queued"), "{said}");
    }
    // On a schedule nobody is there to answer.
    let guard = db.lock().await;
    let at = Utc::now() + chrono::Duration::seconds(1);
    guard
        .jake_add_own("due", noyce_core::jake::DUE, "Tidy up", at)
        .unwrap();
    drop(guard);
    let new = json!({"op":"start","project":"shop","title":"Tidy up","what":"Tidy up"});
    let said = tool(new).await.unwrap();
    assert!(said.starts_with("Queued"), "{said}");
}

#[tokio::test]
async fn only_jake_works_for_the_person() {
    let dir = tempfile::tempdir().unwrap();
    let db = home(&dir);
    let status = json!({"op":"status"});
    let seen = ask(&db, "his", "noyce_jake", status.clone()).await.unwrap();
    assert!(
        seen.contains("off; the person turns it on") && seen.contains("- shop-docs: "),
        "{seen}"
    );
    for chat in ["other", "", "nobody"] {
        ask(&db, chat, "noyce_jake", status.clone())
            .await
            .unwrap_err();
    }
    let me = json!({"op":"search","about":"person"});
    ask(&db, "other", "noyce_memory", me).await.unwrap_err();
    // A chat he spoke in before is an ordinary one.
    db.lock()
        .await
        .jake_add_session("his-next", None, "chat", "codex")
        .unwrap();
    assert!(
        ask(&db, "his-next", "noyce_jake", status.clone())
            .await
            .is_ok()
    );
    assert!(ask(&db, "his", "noyce_jake", status).await.is_err());
}

#[tokio::test]
async fn he_reads_what_the_person_sent_and_nothing_else() {
    let dir = tempfile::tempdir().unwrap();
    let db = home(&dir);
    let folder = crate::jake::chat::folder();
    std::fs::create_dir_all(&folder).unwrap();
    let id = std::process::id();
    let (note, shot) = (format!("{id}-note.txt"), format!("{id}-shot.png"));
    std::fs::write(folder.join(&note), "The code is 4417.").unwrap();
    std::fs::write(folder.join(&shot), [137, 80, 78, 71]).unwrap();
    let read = |file: &str| json!({"op":"read","file":file});
    // By name, or by the path that is under the message.
    let path = folder.join(&note).to_string_lossy().into_owned();
    for file in [note.as_str(), path.as_str()] {
        let text = ask(&db, "his", "noyce_jake", read(file)).await.unwrap();
        assert_eq!(text, "The code is 4417.");
    }
    let request =
        json!({"type":"jake_agent","session_id":"his","tool":"noyce_jake","args":read(&shot)});
    let picture = call(&db, &request).await;
    assert_eq!(picture["picture"]["kind"], "image/png");
    // A photo of a phone is larger than what a preview shows.
    let photo = format!("{id}-photo.jpg");
    std::fs::write(folder.join(&photo), vec![7_u8; 3_000_000]).unwrap();
    let mut asked = request.clone();
    asked["args"] = read(&photo);
    let picture = call(&db, &asked).await;
    let sent = picture["picture"]["data"].as_str().unwrap();
    assert_eq!(sent.len(), 4_000_000);
    // Not every agent can open a PDF by itself.
    let (brief, scan) = (format!("{id}-brief.pdf"), format!("{id}-scan.pdf"));
    std::fs::write(folder.join(&brief), crate::documents::tests::BRIEF).unwrap();
    std::fs::write(folder.join(&scan), "%PDF-1.4 torn").unwrap();
    let text = ask(&db, "his", "noyce_jake", read(&brief)).await.unwrap();
    assert!(text.contains("The budget is 4,250 pounds."), "{text}");
    let why = ask(&db, "his", "noyce_jake", read(&scan))
        .await
        .unwrap_err();
    assert!(why.contains("picture of the page"), "{why}");
    // Another chat gets no picture, and there is no way out of the folder.
    let mut other = request;
    other["session_id"] = json!("other");
    assert_eq!(call(&db, &other).await["type"], "error");
    for file in ["../../state.db", "..", "/etc/hostname"] {
        ask(&db, "his", "noyce_jake", read(file)).await.unwrap_err();
    }
    for file in [note, shot, photo, brief, scan] {
        std::fs::remove_file(folder.join(file)).unwrap();
    }
}

#[tokio::test]
async fn what_an_agent_learns_is_there_for_the_next_one() {
    let dir = tempfile::tempdir().unwrap();
    let db = home(&dir);
    let add = json!({"op":"add","section":"gotchas","text":"Prices are in cents."});
    let said = ask(&db, "other", "noyce_memory", add.clone())
        .await
        .unwrap();
    assert_eq!(said, "Noted: Prices are in cents.");
    let said = ask(&db, "other", "noyce_memory", add).await.unwrap();
    assert_eq!(said, "That is remembered already.");
    let look = |project: &str| json!({"op":"search","project":project,"query":"prices"});
    let found = ask(&db, "his", "noyce_memory", look("shop")).await.unwrap();
    assert_eq!(found, "- Codex noted: \u{201c}Prices are in cents.\u{201d}");
    let none = ask(&db, "his", "noyce_memory", look("shop-docs"))
        .await
        .unwrap();
    assert_eq!(none, "Nothing is remembered about that.");
    let id = memory::project_of(&dir.path().join("shop").to_string_lossy());
    assert!(memory::digest(&id).contains("Prices are in cents."));
    let forget = json!({"op":"forget","project":"shop","text":"cents"});
    ask(&db, "other", "noyce_memory", forget.clone())
        .await
        .unwrap_err();
    ask(&db, "his", "noyce_memory", forget).await.unwrap();
    assert!(!memory::digest(&id).contains("cents"));
}

#[tokio::test]
async fn a_list_is_kept_and_ticked_off_by_what_is_on_it() {
    let dir = tempfile::tempdir().unwrap();
    let db = home(&dir);
    let jake = async |args: Value| ask(&db, "his", "noyce_jake", args).await;
    jake(json!({"op":"add","text":"Renew the certificate"}))
        .await
        .unwrap();
    jake(json!({"op":"add","text":"Write the notes","list":"Release"}))
        .await
        .unwrap();
    jake(json!({"op":"done","text":"certificate"}))
        .await
        .unwrap();
    let all = jake(json!({"op":"list"})).await.unwrap();
    assert_eq!(
        all,
        "release:\n- [ ] Write the notes\nto-do:\n- [x] Renew the certificate\n"
    );
    let wrong = jake(json!({"op":"done","text":"milk"})).await.unwrap_err();
    assert!(wrong.contains("Write the notes"), "{wrong}");
}

/// Linear, just connected, shows all the person has: one question a team, and the answer counts.
#[tokio::test]
async fn a_source_that_was_just_connected_is_one_message_and_its_project_can_be_told() {
    let dir = tempfile::tempdir().unwrap();
    let db = home(&dir);
    let settings = noyce_core::jake::JakeSettings {
        enabled: true,
        sources: vec![EventSource::Linear],
        ..Default::default()
    };
    db.lock().await.jake_set_settings(&settings).unwrap();
    let ticket = |team: &str, number: u32| {
        let id = format!("{team}-{number}");
        let now = Utc::now();
        let mut it =
            crate::jake::watch::event(EventSource::Linear, EventKind::Assigned, &id, &id, now);
        it.project_key = Some(team.into());
        it.url = Some("https://linear.app/x".into());
        it
    };
    let mut open: Vec<_> = (1..=6).map(|it| ticket("WEB", it)).collect();
    open.push(ticket("OPS", 1));
    let look = async |open: Vec<noyce_core::jake::JakeEvent>| {
        crate::jake::watch::save(&db, EventSource::Linear, settings.clone(), move |seen| {
            seen.tickets(EventSource::Linear, open, true, Utc::now())
        })
        .await
        .unwrap();
    };
    look(open.clone()).await;
    let told = async || {
        let from = chrono::DateTime::UNIX_EPOCH;
        let all = super::chat::read_from(&*db.lock().await, false, from);
        let all = all.unwrap().0.into_iter();
        all.map(|it| (it.about.unwrap(), it.several, it.text))
            .collect::<Vec<_>>()
    };
    let said = told().await;
    assert_eq!(said.len(), 2, "{said:?}");
    let many = said.iter().find(|it| it.1).unwrap();
    assert!(many.2.contains("6 open tickets in WEB"), "{many:?}");

    // Two were closed before the person answered.
    open.drain(..2);
    look(open.clone()).await;
    look(open).await;
    let belongs = |to: &str| json!({"op":"belongs","text":to,"project":"shop"});
    let none = ask(&db, "his", "noyce_jake", belongs("ABC")).await;
    assert!(none.unwrap_err().contains("OPS, WEB"));
    let noted = ask(&db, "his", "noyce_jake", belongs("web")).await.unwrap();
    assert!(
        noted.contains("WEB is shop") && noted.contains(": 4."),
        "{noted}"
    );
    let offered = db.lock().await.jake_tasks(true).unwrap();
    assert_eq!(offered.len(), 4);
    let said = told().await;
    assert!(
        said.iter()
            .any(|it| it.2.starts_with("I can take 4 tickets:")),
        "{said:?}"
    );
    // The question is answered; the one about the other team is not.
    let left = db.lock().await.jake_brief_items(false).unwrap();
    let left = left
        .iter()
        .filter(|it| it.kind == noyce_core::jake::BriefKind::Unmapped);
    assert_eq!(left.count(), 1);
    // Chosen in the settings, it is the same.
    let mut mappings =
        serde_json::to_value(db.lock().await.jake_settings().unwrap()).unwrap()["mappings"].clone();
    let shop = mappings[0]["project_id"].clone();
    let ops = json!({"source":"linear","key":"OPS","project_id":shop});
    mappings.as_array_mut().unwrap().push(ops);
    let change = json!({"type":"jake","op":"settings","settings":{"mappings":mappings}});
    let origin = crate::remote::CommandOrigin::Local;
    crate::remote::dispatch_with_origin(&db, change, origin).await;
    assert_eq!(db.lock().await.jake_tasks(true).unwrap().len(), 5);
}

#[tokio::test]
async fn work_starts_from_a_ticket_or_from_words() {
    let _one = crate::bot_inbound::tests::SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let db = home(&dir);
    let (linear, url) = serve().await;
    linear.answers(json!({"data":{"issue":{
        "identifier":"NOY-51","title":"Dates are a day off","description":"In exports.",
        "url":"https://linear.app/acme/issue/NOY-51","updatedAt":"2026-12-23T08:00:00Z",
        "state":{"name":"Todo"},"team":{"key":"NOY"},"assignee":null,"comments":{"nodes":[]}
    }}}));
    connect_for_test(
        &*db.lock().await,
        DEFAULT_PROFILE_ID,
        Provider::Linear,
        "key",
        "me",
        None,
    );
    let conn = Endpoints {
        linear_api: url,
        ..Endpoints::live()
    };
    let apis = Apis {
        conn,
        ..Apis::live()
    };
    let start = async |args: Value| work(&db, &args, &apis).await;

    // The ticket does not say which project it is of.
    let ticket = json!({"op":"start","ticket":"https://linear.app/acme/issue/NOY-51/dates"});
    let which = start(ticket.clone()).await.unwrap_err();
    assert!(which.contains("shop-docs"), "{which}");
    let mut there = ticket;
    there["project"] = json!("shop");
    there["what"] = json!("Leave the API alone.");
    let said = start(there.clone()).await.unwrap();
    assert!(
        said.contains("NOY-51: Dates are a day off (queued; no agent is on it yet)"),
        "{said}"
    );
    assert!(said.contains("off or paused"));
    // More to say about work that is on goes to whoever does it.
    let again = start(there.clone()).await.unwrap_err();
    assert!(again.contains("Write to its chat"), "{again}");
    there.as_object_mut().unwrap().remove("what");
    let again = start(there).await.unwrap();
    assert!(again.starts_with("It is on already."), "{again}");

    let words =
        json!({"op":"start","project":"shop","what":"Add a dark mode","how":"implement_only"});
    start(words.clone()).await.unwrap();
    start(words).await.unwrap_err();
    start(json!({"op":"start","what":"Add a dark mode"}))
        .await
        .unwrap_err();
    let tasks = db.lock().await.jake_tasks(true).unwrap();
    let mut keys: Vec<_> = tasks.iter().map(|it| it.ticket_key.as_str()).collect();
    keys.sort_unstable();
    assert_eq!(keys, ["NOY-51", "add-a-dark-mode"]);
    // What they said about a ticket goes to the agent as theirs.
    let ticket = tasks.iter().find(|it| it.ticket_key == "NOY-51").unwrap();
    let said = ticket.wanted.as_ref().and_then(|it| it.said.as_deref());
    assert_eq!(said, Some("Leave the API alone."));
    start(json!({"op":"cancel","task":"noy-51"})).await.unwrap();
    assert_eq!(db.lock().await.jake_tasks(true).unwrap().len(), 1);
}

#[tokio::test]
async fn the_person_can_name_who_does_the_work() {
    let dir = tempfile::tempdir().unwrap();
    let db = home(&dir);
    let start = async |more: Value| {
        let mut args = json!({"op":"start","project":"shop","what":"Add a dark mode"});
        args.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        work(&db, &args, &Apis::live()).await
    };
    for (wrong, says) in [
        (json!({"model":"claude-opus-5-6"}), "Pass agent too"),
        (json!({"agent":"someone"}), "claude-code"),
        (
            json!({"agent":"claude-code","effort":"enormous"}),
            "Claude Code does not take",
        ),
        (
            json!({"agent":"antigravity","effort":"high"}),
            "Antigravity does not take",
        ),
    ] {
        let said = start(wrong).await.unwrap_err();
        assert!(said.contains(says), "{said}");
    }
    assert!(db.lock().await.jake_tasks(true).unwrap().is_empty());
    let who = json!({"agent":"claude-code","model":"claude-opus-5-6","effort":"high"});
    let said = start(who.clone()).await.unwrap();
    assert!(
        said.contains("by claude-code claude-opus-5-6 high"),
        "{said}"
    );
    let mut task = db.lock().await.jake_tasks(true).unwrap().remove(0);
    let long =
        "Fix the average price crash when the cart is empty. Return 0 and add a regression test";
    start(json!({"what":long})).await.unwrap();
    let tasks = db.lock().await.jake_tasks(true).unwrap();
    let cut = "Fix the average price crash when the cart is empty";
    assert!(
        tasks.iter().any(|it| it.title == cut),
        "cut after a thought"
    );
    let mut kept = serde_json::to_value(task.wanted.take()).unwrap();
    let said = kept.as_object_mut().unwrap().remove("said");
    assert_eq!(said, Some(json!("Add a dark mode")));
    assert_eq!(kept, who);
    // Nobody checks it unless they want that.
    assert_eq!(task.template, noyce_core::jake::Template::ImplementOnly);
    start(json!({"what":"Fix the login","check":"nobody I know"}))
        .await
        .unwrap_err();
    let checked = json!({"what":"Fix the login","agent":"codex","check":"claude"});
    let said = start(checked).await.unwrap();
    assert!(said.contains("by codex; checked by claude-code"), "{said}");
    let tasks = db.lock().await.jake_tasks(true).unwrap();
    let task = tasks.iter().find(|it| it.title == "Fix the login").unwrap();
    assert_eq!(task.template, noyce_core::jake::Template::Fix);
}

#[tokio::test]
async fn a_draft_gets_other_words_but_an_old_yes_does_not_send_them() {
    let dir = tempfile::tempdir().unwrap();
    let db = home(&dir);
    let words = json!({"op":"start","project":"shop","what":"Fix the login"});
    work(&db, &words, &Apis::live()).await.unwrap();
    let mut task = db.lock().await.jake_tasks(true).unwrap().remove(0);
    task.status = TaskStatus::Drafted;
    let draft = OutboxRow {
        id: "o1".into(),
        task_id: task.id.clone(),
        seq: 1,
        kind: TrustedAction::PrReady,
        target: "jake/fix-the-login".into(),
        body: "Old words".into(),
        state: OutboxState::Draft,
        commit: None,
        external_ref: None,
        error: None,
        created_at: Utc::now(),
        approved_at: None,
        published_at: None,
    };
    {
        let db = db.lock().await;
        db.jake_save_task(&task).unwrap();
        db.jake_add_outbox(&draft).unwrap();
    }
    let edit = json!({"op":"edit","task":"fix-the-login","text":"New words"});
    ask(&db, "his", "noyce_jake", edit).await.unwrap();
    let seen = ask(
        &db,
        "his",
        "noyce_jake",
        json!({"op":"task","task":"fix-the-login"}),
    )
    .await;
    assert!(seen.unwrap().contains("[pr_ready, draft]\nNew words"));
    let outbox = Outbox::new(Arc::clone(&db), "no-gh", Apis::live());
    let old = outbox.publish(&task.id, None, Some(&[draft])).await;
    assert!(old.unwrap_err().contains("Read the new version"));
    let state = db.lock().await.jake_outbox(&task.id).unwrap()[0].state;
    assert_eq!(state, OutboxState::Draft);
}

/// A finished task that waits for the person.
pub(super) fn drafted(db: &Database, key: &str) {
    let now = Utc::now();
    db.jake_save_task(&noyce_store::JakeTask {
        id: key.into(),
        source: noyce_core::jake::EventSource::Linear,
        external_id: key.into(),
        project_id: "p".into(),
        repo: None,
        ticket_key: key.into(),
        title: "Fix it".into(),
        body: String::new(),
        url: None,
        template: noyce_core::jake::Template::Fix,
        status: TaskStatus::Drafted,
        wait: None,
        branch: None,
        auto_started_at: None,
        started_at: None,
        wanted: None,
        created_at: now,
        updated_at: now,
    })
    .unwrap();
}

#[tokio::test]
async fn several_agents_in_order_are_one_task_and_its_steps_can_be_given_away() {
    let dir = tempfile::tempdir().unwrap();
    let db = home(&dir);
    let jake = async |args: Value| work(&db, &args, &Apis::live()).await;
    let start = |steps: Value| json!({"op":"start","project":"shop","title":"Export the cart","what":"Codex checks the plan, then Antigravity builds it","steps":steps});
    for (wrong, says) in [
        (json!([]), "at least one"),
        (json!([{"what":"Build it"}]), "Step 1: pass changes"),
        (
            json!([{"what":"Build it","changes":true,"agent":"someone"}]),
            "Step 1: The agent is one of",
        ),
        (
            json!([{"what":"Check it","changes":false,"checks":1}]),
            "step 1",
        ),
        (
            json!([{"what":"Look","changes":false,"from_chat":"no such chat"}]),
            "Step 1:",
        ),
    ] {
        let said = jake(start(wrong)).await.unwrap_err();
        assert!(said.contains(says), "{said}");
    }
    assert!(db.lock().await.jake_tasks(true).unwrap().is_empty());
    // Who does it is said per step, not twice.
    let mut both = start(json!([{"what":"Build it","changes":true}]));
    both["agent"] = json!("codex");
    assert!(jake(both).await.unwrap_err().contains("steps"));

    jake(start(json!([
        {"what":"Check the plan","agent":"codex","changes":false},
        {"what":"Build it","agent":"antigravity","changes":true}
    ])))
    .await
    .unwrap();
    let task = db.lock().await.jake_tasks(true).unwrap().remove(0);
    assert_eq!(task.title, "Export the cart");
    let steps = task.wanted.unwrap().steps;
    let who: Vec<_> = steps
        .iter()
        .map(|it| (it.agent.as_deref().unwrap(), it.changes))
        .collect();
    assert_eq!(who, [("codex", false), ("antigravity", true)]);
    let name = task.ticket_key;
    let seen = jake(json!({"op":"task","task":name})).await.unwrap();
    assert!(
        seen.contains("1. Check the plan (Codex): not begun"),
        "{seen}"
    );

    let hand = |more: Value| {
        let mut args = json!({"op":"hand","task":name});
        args.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        args
    };
    assert!(
        jake(hand(json!({})))
            .await
            .unwrap_err()
            .contains("Pass agent or on")
    );
    jake(hand(json!({"step":9,"agent":"codex"})))
        .await
        .unwrap_err();
    let seen = jake(hand(json!({"step":2,"agent":"codex"}))).await.unwrap();
    assert!(seen.contains("2. Build it (Codex)"), "{seen}");
    let none = jake(json!({"op":"again","task":name})).await.unwrap_err();
    assert!(none.contains("No check"), "{none}");
}

#[tokio::test]
async fn work_on_another_computer_is_a_step_there_and_a_wrong_name_is_said_at_once() {
    use noyce_core::jake::{JakeMachine, JakeSettings};
    let dir = tempfile::tempdir().unwrap();
    let db = home(&dir);
    let machine = |id: &str, name: &str| JakeMachine {
        id: id.into(),
        name: name.into(),
    };
    let settings = JakeSettings {
        machines: vec![machine("mini", "Mac mini"), machine("tower", "Tower")],
        ..db.lock().await.jake_settings().unwrap()
    };
    db.lock().await.jake_set_settings(&settings).unwrap();
    let jake = async |args: Value| work(&db, &args, &Apis::live()).await;
    let start = |on: &str| json!({"op":"start","project":"shop","what":"Fix the export","agent":"codex","check":"antigravity","on":on});
    let why = jake(start("the fridge")).await.unwrap_err();
    assert!(why.contains("Mac mini"), "{why}");
    jake(start("the mac mini")).await.unwrap();
    let task = db.lock().await.jake_tasks(true).unwrap().remove(0);
    let steps = task.wanted.unwrap().steps;
    let all: Vec<_> = steps
        .iter()
        .map(|it| (it.agent.as_deref(), it.on.as_deref(), it.changes, it.checks))
        .collect();
    assert_eq!(
        all,
        [
            (Some("codex"), Some("Mac mini"), true, None),
            (Some("antigravity"), None, false, Some(1)),
        ]
    );
    assert_eq!(steps[0].what, "Fix the export");
    let name = task.ticket_key;
    let hand = |on: &str| json!({"op":"hand","task":name,"step":1,"on":on});
    assert!(jake(hand("the fridge")).await.is_err());
    let seen = jake(hand("tower")).await.unwrap();
    assert!(seen.contains("(Codex on Tower)"), "{seen}");
    // "Here" is another computer once Jake moves.
    let own = crate::bot_lease::machine_name();
    let seen = jake(hand("here")).await.unwrap();
    assert!(seen.contains(&format!("(Codex on {own})")), "{seen}");
    let step = json!({"what":"Check it","agent":"codex","on":"here","changes":false});
    let args = json!({"op":"start","project":"shop","what":"Check it","steps":[step]});
    jake(args).await.unwrap();
    let tasks = db.lock().await.jake_tasks(true).unwrap();
    let mut all = tasks.into_iter().flat_map(|it| it.wanted.unwrap().steps);
    assert!(all.any(|it| it.what == "Check it" && it.on.as_ref() == Some(&own)));
}

/// A chat can tell him something. He shows it, and starts nothing because of it.
#[tokio::test]
async fn a_chat_leaves_him_a_note_that_is_never_the_persons_word() {
    use noyce_core::jake::FROM_CHAT;
    let dir = tempfile::tempdir().unwrap();
    let db = home(&dir);
    let tell = async |chat: &str, args: Value| ask(&db, chat, "noyce_tell_jake", args).await;
    let notes = async || {
        let all = db.lock().await.jake_messages(chrono::DateTime::UNIX_EPOCH);
        let all = all.unwrap().into_iter();
        all.filter(|it| it.about.as_deref() == Some(FROM_CHAT))
            .collect::<Vec<_>>()
    };
    let yes = json!({"text": "yes"});
    tell("other", yes.clone()).await.unwrap_err();
    assert!(notes().await.is_empty(), "nobody has met him yet");
    {
        let db = db.lock().await;
        let mut settings = db.jake_settings().unwrap();
        settings.met = true;
        db.jake_set_settings(&settings).unwrap();
    }

    tell("other", yes).await.unwrap();
    let key = format!("ghp_{}", "a1B2".repeat(9));
    let text = json!({"text": format!("The release is on the 30th. {key}")});
    tell("other", text).await.unwrap();
    let left = notes().await;
    assert_eq!(left.len(), 2);
    assert!(
        left.iter()
            .all(|it| !it.mine && it.text.starts_with("The agent in "))
    );
    assert!(left[1].text.contains("on the 30th") && !left[1].text.contains(&key));
    // His agent is not started for it, and nothing was taken for a yes.
    assert!(db.lock().await.jake_unanswered().unwrap().is_empty());

    // A reminder only says something. A time nobody can read leaves nothing behind.
    let at = |at: &str| json!({"text": "Release it", "remind_at": at});
    tell("other", at("soon")).await.unwrap_err();
    assert_eq!(notes().await.len(), 2);
    tell("other", at("2999-12-30 09:00")).await.unwrap();
    let reminders = db.lock().await.jake_reminders().unwrap();
    assert_eq!(reminders.len(), 1);
    assert!(!reminders[0].act && reminders[0].text.contains("Release it"));

    // Not from himself, not from outside, not too long and not without end.
    for (chat, text) in [
        ("his", "a"),
        ("", "a"),
        ("other", " "),
        ("other", &"a".repeat(1_001)),
    ] {
        tell(chat, json!({"text": text})).await.unwrap_err();
    }
    for _ in 0..40 {
        let _ = tell("other", json!({"text": "again"})).await;
    }
    assert_eq!(notes().await.len(), 20);
}

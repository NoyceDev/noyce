//! Jake on one computer, the person's chats on another: a `server` he is on and a `laptop`, each
//! with its own database. The test stands in for the line between them.

use super::across::{Kind, Line, stand_in};
use super::engine_tests::log;
use super::{call, chats};
use crate::approvals::global;
use chrono::{Duration, Utc};
use noyce_core::approval::{Decider, Decision};
use noyce_core::jake::{JakeMachine, JakeSettings};
use noyce_core::{ChatRole, SessionState};
use noyce_store::Database;
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::sync::Mutex;

type Db = Arc<Mutex<Database>>;

struct Two {
    server: Db,
    laptop: Db,
    /// Jake's chat and the laptop's id: of this test alone.
    his: String,
    id: String,
    _dir: tempfile::TempDir,
}

/// What a chat of the test is: its id, title, project, and what its agent said.
type Chat<'a> = (&'a str, &'a str, &'a str, &'a str);

async fn says(db: &Db, chat: Chat<'_>, role: ChatRole, after: i64, state: SessionState) {
    let (id, title, project, text) = chat;
    let at = Utc::now() + Duration::seconds(after);
    let session = noyce_core::Session {
        id: id.into(),
        agent: noyce_core::AgentId::Codex,
        surface: noyce_core::Surface::Cli,
        project_id: project.into(),
        parent_session_id: None,
        model: None,
        title: Some(title.into()),
        state,
        pid: None,
        started_at: at,
        last_event_at: at,
    };
    let mut db = db.lock().await;
    let name = format!("{id}{after}");
    db.commit_batch(&[], &[session], &[], &[], &[], &log(&name))
        .unwrap();
    db.insert_chat_event(&noyce_core::ChatEvent {
        event_id: name,
        session_id: id.into(),
        turn_index: after,
        role,
        content: text.into(),
        tool_name: None,
        status: None,
        created_at: at,
    })
    .unwrap();
}

async fn two(name: &str) -> Two {
    let dir = tempfile::tempdir().unwrap();
    let computer = |of: &str, projects: &[&str]| {
        let mut db = Database::open_in_memory().unwrap();
        for name in projects {
            let folder = dir.path().join(of).join(name);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join(format!("in-{name}.txt")), "x").unwrap();
            let project = noyce_core::Project {
                id: (*name).into(),
                canonical_key: format!("github.com/acme/{name}"),
                repo_root: folder.to_string_lossy().into_owned(),
                name: (*name).into(),
                git_branch: None,
            };
            db.commit_batch(&[project], &[], &[], &[], &[], &log(name))
                .unwrap();
        }
        Arc::new(Mutex::new(db))
    };
    let (server, laptop) = (
        computer("server", &["shop"]),
        computer("laptop", &["bakery"]),
    );
    let two = Two {
        his: format!("his-{name}"),
        id: format!("laptop-{name}"),
        server,
        laptop,
        _dir: dir,
    };
    let machine = |id: &str, name: &str| JakeMachine {
        id: id.into(),
        name: name.into(),
    };
    // Without an account a computer's own id is empty.
    let lists = [
        (
            &two.server,
            vec![machine("", "Attic"), machine(&two.id, "Wren")],
        ),
        (&two.laptop, vec![machine("", "Wren")]),
    ];
    for (db, machines) in lists {
        let settings = JakeSettings {
            enabled: true,
            met: true,
            machines,
            ..JakeSettings::default()
        };
        db.lock().await.jake_set_settings(&settings).unwrap();
    }
    two.server
        .lock()
        .await
        .jake_add_session(&two.his, None, "chat", "codex")
        .unwrap();
    two.line(Line::Up);
    let idle = SessionState::Idle;
    let here = ("codex:cart", "Empty carts", "shop", "It divides by zero.");
    says(&two.server, here, ChatRole::Assistant, -60, idle).await;
    let there = (
        "codex:oven",
        "Oven plan",
        "bakery",
        "Compare the sourdough suppliers.",
    );
    says(&two.laptop, there, ChatRole::Assistant, -30, idle).await;
    two
}

impl Two {
    fn line(&self, line: Line) {
        let kind = Kind {
            system: "windows".into(),
            laptop: true,
        };
        stand_in(&self.id, &self.laptop, line, kind);
    }
    async fn ask(&self, tool: &str, args: Value) -> Result<String, String> {
        let request = json!({"type":"jake_agent","session_id":self.his,"tool":tool,"args":args});
        let reply = call(&self.server, &request).await;
        match reply["text"].as_str() {
            Some(text) => Ok(text.to_owned()),
            None => Err(reply["message"].as_str().unwrap().to_owned()),
        }
    }
    async fn chat(&self, args: Value) -> Result<String, String> {
        self.ask("noyce_chat", args).await
    }
    /// Asks, and answers the one card that comes of it. Says what the card asked.
    async fn decided(
        &self,
        (tool, args): (&str, Value),
        decision: Decision,
    ) -> (Result<String, String>, String) {
        let said = async {
            loop {
                let mut all = global().pending();
                all.retain(|it| it.session_id == self.his);
                if let Some(card) = all.pop() {
                    global()
                        .decide(&card.id, decision, Decider::Console)
                        .unwrap();
                    return format!("{} {}", card.summary, card.detail.unwrap_or_default());
                }
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        };
        tokio::join!(self.ask(tool, args), said)
    }
}

#[tokio::test]
async fn he_sees_the_chats_of_every_computer_and_says_which_one_is_missing() {
    let two = two("list").await;
    let all = two.chat(json!({"op":"list"})).await.unwrap();
    let lines: Vec<&str> = all.lines().collect();
    assert_eq!(lines.len(), 2, "{all}");
    assert!(
        lines[0].contains("Oven plan (id codex:oven): bakery"),
        "{all}"
    );
    assert!(lines[0].contains("runs on Wren"), "the newest first: {all}");
    assert!(lines[1].contains("Empty carts"), "{all}");
    // By its title, its project, or what was said in it.
    for text in ["oven", "bakery oven", "sourdough"] {
        let found = two.chat(json!({"op":"list","text":text})).await.unwrap();
        assert!(found.contains("codex:oven"), "{text}: {found}");
        assert!(!found.contains("codex:cart"), "{text}: {found}");
    }
    let found = two.chat(json!({"op":"list","project":"bakery"})).await;
    assert!(found.unwrap().contains("codex:oven"));
    // Only one of them, however they call it.
    for on in ["Wren", "my laptop", "the Windows one"] {
        let found = two.chat(json!({"op":"list","on":on})).await.unwrap();
        assert!(found.contains("codex:oven"), "{on}: {found}");
        assert!(!found.contains("codex:cart"), "{on}: {found}");
    }
    let found = two.chat(json!({"op":"list","on":"here"})).await.unwrap();
    assert!(!found.contains("codex:oven"), "{found}");
    // One that is off is never taken for one without chats.
    two.line(Line::Down);
    let all = two.chat(json!({"op":"list"})).await.unwrap();
    assert!(all.contains("Empty carts"), "{all}");
    assert!(all.contains("Wren does not answer"), "{all}");
    let none = two.chat(json!({"op":"list","text":"oven"})).await.unwrap();
    assert!(none.contains("Wren does not answer"), "{none}");
    let gone = two.chat(json!({"op":"read","chat":"Oven plan"})).await;
    assert!(gone.unwrap_err().contains("Wren does not answer"));
    let wrong = two.chat(json!({"op":"list","on":"the fridge"})).await;
    let wrong = wrong.unwrap_err();
    assert!(wrong.contains("no computer called the fridge"), "{wrong}");
    assert!(wrong.contains("Wren"), "{wrong}");
}

#[tokio::test]
async fn he_reads_a_chat_there_by_name_id_or_computer() {
    let two = two("read").await;
    for args in [
        json!({"op":"read","chat":"oven plan"}),
        json!({"op":"read","chat":"oven"}),
        json!({"op":"read","chat":"codex:oven"}),
        json!({"op":"read","chat":"oven","on":"my laptop"}),
    ] {
        let read = two.chat(args.clone()).await.unwrap();
        assert!(
            read.contains("Agent: Compare the sourdough"),
            "{args}: {read}"
        );
        assert!(read.contains("runs on Wren"), "{args}: {read}");
    }
    // The same name on both: which one is asked, not guessed.
    let same = ("codex:oven-2", "Oven plan", "shop", "Another one.");
    says(
        &two.server,
        same,
        ChatRole::Assistant,
        -5,
        SessionState::Idle,
    )
    .await;
    let which = two.chat(json!({"op":"read","chat":"Oven plan"})).await;
    let which = which.unwrap_err();
    assert!(
        which.contains("Which one?") && which.contains("Wren"),
        "{which}"
    );
    let read = two.chat(json!({"op":"read","chat":"Oven plan","on":"Wren"}));
    assert!(read.await.unwrap().contains("sourdough"));
    // An agent of a chat that is not his gets nothing of this.
    let request =
        json!({"type":"jake_agent","session_id":"other","tool":"noyce_chat","args":{"op":"list"}});
    assert_eq!(call(&two.server, &request).await["type"], "error");
}

#[tokio::test]
async fn what_he_does_in_the_app_goes_to_the_computer_they_named() {
    let two = two("app").await;
    let files = json!({"command":"repo_files","on":"laptop","with":{"session_id":"bakery"}});
    let there = two.ask("noyce_app", files).await.unwrap();
    assert!(there.contains("in-bakery.txt"), "{there}");
    // What he looked up on one computer is not taken for all there is.
    let here = two.ask("noyce_app", json!({"command":"projects"})).await;
    let here = here.unwrap();
    assert!(
        here.contains("about Attic only") && here.contains("Wren"),
        "{here}"
    );
    // A chat there is found without naming the computer.
    let rename = json!({"command":"chat_presentation","with":{"session_id":"Oven plan","action":"rename","title":"New oven"}});
    two.ask("noyce_app", rename).await.unwrap();
    let list = two.chat(json!({"op":"list","on":"Wren"})).await.unwrap();
    assert!(list.contains("New oven"), "{list}");
    // What needs a yes is asked where he is, and says where it happens.
    let delete = || {
        let with = json!({"session_id":"New oven","action":"delete"});
        (
            "noyce_app",
            json!({"command":"chat_presentation","with":with}),
        )
    };
    let (no, card) = two.decided(delete(), Decision::Deny).await;
    assert!(no.unwrap_err().contains("said no"));
    assert!(card.contains("New oven") && card.contains("Wren"), "{card}");
    let list = async || two.chat(json!({"op":"list","on":"Wren"})).await.unwrap();
    assert!(list().await.contains("New oven"));
    two.decided(delete(), Decision::Allow).await.0.unwrap();
    assert!(!list().await.contains("New oven"));
    // His own settings are where he is, whatever the computer.
    let mine = json!({"command":"jake_settings","on":"Wren"});
    let mine = two.ask("noyce_app", mine).await.unwrap();
    assert!(mine.contains("Wren"), "{mine}");
}

#[tokio::test]
async fn the_other_tools_take_a_computer_too() {
    let two = two("tools").await;
    let ask = async |on: Option<&str>| {
        let args = json!({"kind":"profiles","on":on});
        two.ask("noyce_targets", args).await
    };
    assert!(ask(Some("laptop")).await.unwrap().contains("profiles"));
    assert!(ask(Some("here")).await.unwrap().contains("profiles"));
    two.line(Line::Down);
    let gone = ask(Some("laptop")).await.unwrap_err();
    assert!(
        gone.contains("does not answer") || gone.contains("no computer"),
        "{gone}"
    );
    assert!(ask(Some("here")).await.is_ok());
    // An older Noyce there says so in plain words.
    two.line(Line::Old);
    let old = two.chat(json!({"op":"list","on":"Wren"})).await;
    let old = old.unwrap();
    assert!(old.contains("Wren has an older Noyce"), "{old}");
}

#[tokio::test]
async fn he_writes_there_after_one_yes_and_brings_the_answer_back() {
    let two = two("write").await;
    let chat = |text| ("oven-write", "Night bake", "bakery", text);
    says(
        &two.laptop,
        chat("Which ones?"),
        ChatRole::Assistant,
        -20,
        SessionState::Idle,
    )
    .await;
    // Its agent does everything without asking.
    let level = crate::project_trust::Level::SkipAll.as_str();
    std::fs::create_dir_all(noyce_pty::sessions_dir()).unwrap();
    std::fs::write(noyce_pty::sessions_dir().join("oven-write.trust"), level).unwrap();
    let write = || json!({"op":"write","chat":"Night bake","text":"Ask two more"});
    let (_, card) = two.decided(("noyce_chat", write()), Decision::Allow).await;
    assert!(
        card.contains("Night bake") && card.contains("Ask two more"),
        "{card}"
    );
    // The yes is kept where he is, so it can be taken back there, and is not asked for again.
    let kept = async |db: &Db| db.lock().await.jake_settings().unwrap().writes_in;
    assert_eq!(kept(&two.server).await[0].chat, "oven-write");
    assert!(kept(&two.laptop).await.is_empty());
    let again = tokio::time::timeout(std::time::Duration::from_secs(5), two.chat(write()));
    let _ = again.await.expect("asked again");

    // The agent there answers, and he tells it here.
    let on = Some(two.id.as_str());
    chats::follow(&two.server, "oven-write", on, "Night bake", "Codex")
        .await
        .unwrap();
    let news = async |db: &Db| {
        super::across::answers(db).await.unwrap();
        let from = Utc::now() - Duration::days(1);
        let (all, _) = super::chat::read_from(&*db.lock().await, false, from).unwrap();
        let about = all.into_iter().filter(|it| it.chat_id.is_some());
        about
            .map(|it| (it.chat_id.unwrap(), it.chat_on, it.text))
            .collect::<Vec<_>>()
    };
    let told = |text: &str| {
        (
            "oven-write".to_owned(),
            Some(two.id.clone()),
            text.to_owned(),
        )
    };
    let on_it = told("On it. Codex is working on Night bake.");
    assert_eq!(news(&two.server).await, std::slice::from_ref(&on_it));
    let push = global().create("codex", "oven-write", "Bash", "git push", 60);
    let asks = told(
        "I need you for Night bake.\n\nCodex asks for your OK: git push\n\nTell me, or answer it in its chat.",
    );
    assert_eq!(news(&two.server).await, [on_it.clone(), asks.clone()]);
    assert_eq!(news(&two.server).await.len(), 2, "told once");
    global().cancel(&push.unwrap().id);
    // While it is away he keeps waiting.
    two.line(Line::Down);
    assert_eq!(news(&two.server).await.len(), 2);
    two.line(Line::Up);
    says(
        &two.laptop,
        chat("Two more asked."),
        ChatRole::Assistant,
        60,
        SessionState::Idle,
    )
    .await;
    let end = told("Done: Night bake.\n\nTwo more asked.");
    assert_eq!(news(&two.server).await, [on_it, asks, end]);
    assert_eq!(news(&two.server).await.len(), 3, "told once");
    assert!(news(&two.laptop).await.is_empty(), "he says it where he is");
}

#[tokio::test]
async fn a_new_chat_opens_on_the_computer_they_named() {
    let two = two("open").await;
    let open = |project: &str| json!({"op":"open","project":project,"text":"Look at it","agent":"codex","on":"my laptop"});
    // That computer looks for the project itself.
    let no = two.chat(open("shop")).await.unwrap_err();
    assert!(no.contains("Wren"), "{no}");
    assert!(!no.contains("this computer"), "{no}");
}

#[tokio::test]
async fn the_chat_screen_shows_a_chat_there_only_while_it_is_shared() {
    let two = two("screen").await;
    let ask = async |request: Value| {
        let request = json!({"type":"jake","op":"step_chat","machine":two.id,"chat":"codex:oven","request":request});
        crate::remote::dispatch(&two.server, request).await
    };
    let read = json!({"type":"chat","session_id":"codex:oven","limit":50});
    let no = ask(read.clone()).await;
    assert!(
        no["message"].as_str().unwrap().contains("not shown"),
        "{no}"
    );
    let share = |on| {
        let laptop = two.laptop.clone();
        async move {
            let db = laptop.lock().await;
            db.set_conversation_remote_exposed("codex:oven", on)
                .unwrap();
        }
    };
    share(true).await;
    let seen = ask(read).await;
    let text = &seen["reply"]["events"][0]["content"];
    assert_eq!(text, "Compare the sourdough suppliers.", "{seen}");
    let no = ask(json!({"type":"terminal_input","session_id":"codex:oven","data":"x"})).await;
    assert_eq!(no["type"], "error");
}

use super::*;
use crate::remote::{CommandOrigin, dispatch, dispatch_with_origin};
use crate::turn_files::tests::{CHAT, World, git};
use chrono::DateTime;
use noyce_core::{ChatEvent, ChatRole, SessionState};

/// The chat `one` in the repository of [`World`], started by Noyce in Codex.
async fn world() -> World {
    let world = World::new(&[CHAT, "codex:other"]).await;
    {
        let db = world.db.lock().await;
        let top = world.top.to_string_lossy();
        db.save_conversation_launch("one", "codex", &top, None)
            .expect("chat");
        db.bind_conversation_host("one", CHAT).expect("session");
    }
    world
}

async fn replies(world: &World, event: &str) {
    stored(world, event, ChatRole::Assistant, Utc::now()).await;
}

async fn stored(world: &World, event: &str, role: ChatRole, created_at: DateTime<Utc>) {
    let db = world.db.lock().await;
    db.insert_chat_event(&ChatEvent {
        event_id: event.into(),
        session_id: CHAT.into(),
        turn_index: db.newest_chat_seq().expect("seq") + 1,
        role,
        content: event.into(),
        created_at,
        tool_name: None,
        status: None,
    })
    .expect("message");
}

/// Two turns: the first changes `a.txt` and makes `new.txt`, the second changes `a.txt` again
/// and takes `new.txt` away. The person writes `mine.txt` in between.
async fn two_turns(world: &World) {
    world
        .turn("one", "first", |world| {
            world.write("a.txt", "one\ntwo\n");
            world.write("new.txt", "new\n");
        })
        .await;
    replies(world, "first done").await;
    world.write("mine.txt", "mine\n");
    world
        .turn("one", "second", |world| {
            world.write("a.txt", "three\n");
            std::fs::remove_file(world.top.join("new.txt")).expect("remove");
        })
        .await;
    replies(world, "second done").await;
}

async fn ask(world: &World, request: Value) -> Value {
    let mut request = request;
    if request["session_id"].is_null() {
        request["session_id"] = json!("one");
    }
    dispatch(&world.db, request).await
}

async fn look(world: &World, event: &str) -> Value {
    let answer = ask(world, json!({"type":"go_back_look","event_id":event})).await;
    assert_eq!(answer["type"], "go_back_look", "{answer}");
    answer
}

async fn back(world: &World, event: &str, files: Value) -> Value {
    ask(
        world,
        json!({"type":"go_back","event_id":event,"files":files}),
    )
    .await
}

async fn shown(world: &World) -> Vec<String> {
    let chat = ask(world, json!({"type":"chat"})).await;
    let events = chat["events"].as_array().expect("events").iter();
    events
        .map(|event| event["content"].as_str().expect("text").to_owned())
        .collect()
}

fn on_disk(world: &World, name: &str) -> Option<String> {
    std::fs::read_to_string(world.top.join(name)).ok()
}

fn paths(list: &Value) -> Vec<(&str, &str)> {
    let list = list.as_array().expect("list").iter();
    list.map(|file| {
        (
            file["path"].as_str().unwrap(),
            file["change"].as_str().unwrap(),
        )
    })
    .collect()
}

#[tokio::test]
async fn each_turn_lists_its_own_changes_and_opens_as_a_diff() {
    let world = world().await;
    two_turns(&world).await;
    let answer = ask(&world, json!({"type":"chat_turns"})).await;
    let turns = answer["turns"].as_array().expect("turns");
    let brief: Vec<_> = turns
        .iter()
        .map(|turn| (turn["event_id"].as_str().unwrap(), turn["files"].as_u64()))
        .collect();
    assert_eq!(brief, [("first", Some(2)), ("second", Some(2))]);

    let diff = |turn: &Value, more: Value| {
        let mut request = json!({"type":"turn_diff","turn":turn["id"]});
        for (key, value) in more.as_object().expect("fields") {
            request[key] = value.clone();
        }
        ask(&world, request)
    };
    let second = diff(&turns[1], json!({})).await;
    let files: Vec<_> = second["files"]
        .as_array()
        .expect("files")
        .iter()
        .map(|file| {
            (
                file["path"].as_str().unwrap(),
                file["state"].as_str().unwrap(),
                file["added"].as_u64().unwrap(),
                file["removed"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        files,
        [("a.txt", "modified", 1, 2), ("new.txt", "deleted", 0, 1)],
        "without the person's own file from between the turns"
    );
    let one = diff(&turns[0], json!({"path":"new.txt","context":1000})).await;
    assert_eq!(one["files"].as_array().map(Vec::len), Some(1));
    assert_eq!(one["files"][0]["state"], "added");
    let text = one["diff"].as_str().expect("diff");
    assert!(text.contains("+new") && !text.contains("a.txt"), "{text}");
    let none = diff(&turns[0], json!({"path":"mine.txt"})).await;
    assert_eq!(none["type"], "error");
    // Another chat cannot read it by its id.
    let other = diff(&turns[0], json!({"session_id":"codex:other"})).await;
    assert_eq!(other["message"], NOT_KEPT);
}

#[tokio::test]
async fn the_chat_alone_goes_back_and_its_earlier_version_stays_readable() {
    let world = world().await;
    two_turns(&world).await;
    let whole = ask(&world, json!({"type":"chat"})).await;
    let seen = whole["last_seq"].clone();
    let answer = back(&world, "second", Value::Null).await;
    assert_eq!(answer["type"], "go_back", "{answer}");
    assert_eq!(
        (&answer["files"], &answer["undo"]),
        (&json!(0), &json!(false))
    );
    assert_eq!(shown(&world).await, ["first", "first done"]);
    assert_eq!(on_disk(&world, "a.txt").as_deref(), Some("three\n"));

    // A phone that has the old messages gets the chat whole, not what is new since.
    let after = ask(&world, json!({"type":"chat","after_seq":seen})).await;
    assert_ne!(after["delta"], true, "{after}");
    assert_eq!(after["events"].as_array().map(Vec::len), Some(2));

    let state = ask(&world, json!({"type":"chat_turns"})).await;
    let version = &state["versions"][0];
    assert_eq!(version["after_event"], "first done");
    assert_eq!(
        (&version["messages"], &version["undo"]),
        (&json!(2), &json!(false))
    );
    for find in [
        json!({"type":"chat_version","id":version["id"]}),
        json!({"type":"chat_version","event_id":"second done"}),
    ] {
        let old = ask(&world, find).await;
        let texts: Vec<_> = old["events"]
            .as_array()
            .expect("events")
            .iter()
            .map(|event| event["content"].as_str().unwrap())
            .collect();
        assert_eq!(texts, ["second", "second done"]);
        assert_eq!(old["before"], Value::Null, "there is no more of it");
    }
    let db = world.db.lock().await;
    let (_, native, told) = db.conversation_target("one").unwrap().unwrap();
    assert_eq!((native, told), (None, true), "a new session, told the talk");
    let launch = db.conversation_launch("one").unwrap().unwrap();
    assert_eq!(launch.agent, "codex");
    assert_eq!(launch.repo, world.top.to_string_lossy());
    drop(db);
    let again = back(&world, "second", Value::Null).await;
    assert_eq!(again["message"], GONE);
}

/// Going back closes the chat's agent. A worker that was at work there read as failed, and a
/// finished one went on to its pull request and merge with what the person went back from.
#[tokio::test]
async fn a_worker_waits_for_the_next_message_after_going_back_in_its_chat() {
    worker_goes_back("running", "running").await;
    worker_goes_back("finished", "completed").await;
}

async fn worker_goes_back(state: &str, status: &str) {
    let world = world().await;
    two_turns(&world).await;
    let workers = json!([crate::workers::tests::saved("one", state)]);
    let plans = json!([{"id": "p", "title": "P", "repo_path": "/r", "max_concurrency": 1, "state": "running",
        "workers": [{"id": "w1", "label": "One", "agent": "codex", "prompt": "x",
            "session_id": "one", "status": status}]}]);
    {
        let db = world.db.lock().await;
        for (key, value) in [
            ("agent_workers", &workers),
            (crate::orchestration::PLANS_KEY, &plans),
        ] {
            db.conn_execute_pref(key, &value.to_string())
                .expect("worker");
        }
    }
    let answer = back(&world, "second", Value::Null).await;
    assert_eq!(answer["type"], "go_back", "{answer}");
    let db = world.db.lock().await;
    for (kind, pause) in [
        ("one task", crate::workers::pause_of(&db, "one")),
        ("plan", crate::orchestration::pause_of(&db, "one")),
    ] {
        let (paused, pause) = pause.unwrap_or_else(|| panic!("{kind}: not paused"));
        assert!(paused, "{kind}");
        assert!(pause.note.is_some_and(|note| note.contains("went back")));
    }
}

#[tokio::test]
async fn the_files_of_the_chats_own_turns_go_back_and_undo_brings_them_again() {
    let world = world().await;
    two_turns(&world).await;
    // The person changed a file of the agent after its last turn.
    world.write("a.txt", "three\nand mine\n");
    let answer = look(&world, "second").await;
    let files = &answer["files"];
    assert_eq!(
        paths(&files["list"]),
        [("a.txt", "changes"), ("new.txt", "returns")]
    );
    assert_eq!(files["list"][0]["later"], true);
    assert_eq!(files["list"][1]["later"], false);
    let files = &look(&world, "first").await["files"];
    assert_eq!(paths(&files["list"]), [("a.txt", "changes")]);
    assert_eq!(files["left"], json!(["mine.txt"]), "not the chat's own");

    let done = back(&world, "first", files["token"].clone()).await;
    assert_eq!(
        (&done["files"], &done["undo"]),
        (&json!(1), &json!(true)),
        "{done}"
    );
    assert_eq!(on_disk(&world, "a.txt").as_deref(), Some("one\n"));
    assert_eq!(on_disk(&world, "mine.txt").as_deref(), Some("mine\n"));
    assert!(shown(&world).await.is_empty());
    assert_eq!(git(&world.top, &["log", "--oneline"]).lines().count(), 1);

    let version = ask(&world, json!({"type":"chat_turns"})).await["versions"][0].clone();
    assert_eq!(version["undo"], true);
    let undo = json!({"type":"go_back_undo","id":version["id"]});
    // Work since then would be lost: nothing is undone.
    world.write("a.txt", "one\nnewer\n");
    let refused = ask(&world, undo.clone()).await;
    let why = refused["message"].as_str().expect("why");
    assert!(why.contains("a.txt") && !why.contains("mine.txt"), "{why}");
    assert_eq!(on_disk(&world, "a.txt").as_deref(), Some("one\nnewer\n"));
    world.write("a.txt", "one\n");
    world.write("mine.txt", "mine, and newer\n");
    let undone = ask(&world, undo.clone()).await;
    assert_eq!(
        (&undone["type"], &undone["files"]),
        (&json!("go_back_undo"), &json!(1))
    );
    assert_eq!(
        on_disk(&world, "a.txt").as_deref(),
        Some("three\nand mine\n")
    );
    assert_eq!(
        on_disk(&world, "mine.txt").as_deref(),
        Some("mine, and newer\n")
    );
    assert_eq!(ask(&world, undo).await["type"], "error", "only once");
    let state = ask(&world, json!({"type":"chat_turns"})).await;
    assert_eq!(state["versions"][0]["undo"], false);
    assert_eq!(state["turns"].as_array().map(Vec::len), Some(2), "{state}");
}

#[tokio::test]
async fn only_the_list_the_person_saw_is_put_back() {
    let world = world().await;
    two_turns(&world).await;
    let token = look(&world, "first").await["files"]["token"].clone();
    world.write("a.txt", "written meanwhile\n");
    for wrong in [token, json!("0000"), json!("")] {
        let answer = back(&world, "first", wrong).await;
        assert_eq!(answer["message"], Problem::Moved.to_string());
    }
    assert_eq!(
        on_disk(&world, "a.txt").as_deref(),
        Some("written meanwhile\n")
    );
    assert_eq!(shown(&world).await.len(), 4, "the chat stays too");
}

/// Each time the reason is said, and the chat alone can still go back.
#[tokio::test]
async fn files_stay_when_putting_them_back_would_not_be_safe() {
    let world = world().await;
    two_turns(&world).await;
    let why = |answer: Value| {
        assert_eq!(answer["files"], Value::Null, "{answer}");
        answer["why"].as_str().expect("why").to_owned()
    };
    let token = look(&world, "second").await["files"]["token"].clone();

    world
        .state("codex:other", SessionState::Thinking, &[])
        .await;
    assert!(why(look(&world, "second").await).contains("at work"));
    let refused = back(&world, "second", token).await;
    assert!(refused["message"].as_str().unwrap().contains("at work"));
    assert_eq!(shown(&world).await.len(), 4);
    world.state("codex:other", SessionState::Idle, &[]).await;

    let merge = world.top.join(".git").join("MERGE_HEAD");
    std::fs::write(&merge, git(&world.top, &["rev-parse", "HEAD"])).expect("merge");
    assert!(why(look(&world, "second").await).contains("A merge is not finished"));
    std::fs::remove_file(&merge).expect("merge over");

    git(&world.top, &["checkout", "-q", "-b", "else"]);
    assert!(why(look(&world, "second").await).contains("another branch"));
    git(&world.top, &["checkout", "-q", "main"]);

    // Times that do not depend on a clock that may be set back while this runs.
    let mut last = world.turns(CHAT).await.pop().unwrap();
    let typed = last.started_at + chrono::Duration::seconds(1);
    last.ended_at = Some(typed + chrono::Duration::seconds(1));
    world.db.lock().await.save_turn_files(&last).unwrap();
    stored(&world, "typed while it worked", ChatRole::User, typed).await;
    assert!(why(look(&world, "typed while it worked").await).contains("was at work"));

    git(&world.top, &["add", "a.txt"]);
    git(&world.top, &["commit", "-qm", "second"]);
    assert!(why(look(&world, "second").await).contains("Commits were made"));

    {
        let db = world.db.lock().await;
        let turns = db.chat_turn_files("one").unwrap();
        db.delete_turn_files(&turns.into_iter().map(|turn| turn.id).collect::<Vec<_>>())
            .unwrap();
    }
    assert!(why(look(&world, "second").await).contains("no picture"));
    dispatch(
        &world.db,
        json!({"type":"features.set","features":{"turn_pictures_enabled":false}}),
    )
    .await;
    assert_eq!(why(look(&world, "second").await), OFF);
    let alone = back(&world, "second", Value::Null).await;
    assert_eq!(alone["type"], "go_back", "{alone}");
    assert_eq!(on_disk(&world, "a.txt").as_deref(), Some("three\n"));
}

#[tokio::test]
async fn without_git_only_the_chat_goes_back() {
    let world = world().await;
    let plain = tempfile::tempdir().expect("dir");
    {
        let db = world.db.lock().await;
        let folder = plain.path().to_string_lossy();
        db.record_session_cwd("codex:other", &folder).unwrap();
        db.save_conversation_launch("plain", "codex", &folder, None)
            .unwrap();
        db.bind_conversation_host("plain", "codex:other").unwrap();
    }
    world.says("codex:other", "hello").await;
    let request = |kind: &str| json!({"type":kind,"session_id":"plain","event_id":"hello"});
    let answer = ask(&world, request("go_back_look")).await;
    assert_eq!(answer["why"], NO_GIT);
    assert_eq!(ask(&world, request("go_back")).await["type"], "go_back");
    let db = world.db.lock().await;
    let (_, _, told) = db.conversation_target("plain").unwrap().unwrap();
    assert!(!told, "nothing was said before the first message");
}

#[tokio::test]
async fn a_chat_noyce_cannot_take_back_says_why() {
    let world = world().await;
    world.says("codex:other", "outside").await;
    let ask = |chat: &str| {
        ask(
            &world,
            json!({"type":"go_back","session_id":chat,"event_id":"outside"}),
        )
    };
    let outside = ask("codex:other").await;
    assert!(
        outside["message"]
            .as_str()
            .unwrap()
            .contains("outside Noyce")
    );
    let ssh = ask("ssh-12").await;
    assert!(ssh["message"].as_str().unwrap().contains("SSH"));
    let none = dispatch(
        &world.db,
        json!({"type":"chat_turns","session_id":"ssh-12"}),
    )
    .await;
    assert_eq!(none["turns"], json!([]));
    {
        let db = world.db.lock().await;
        db.save_conversation_launch("codex:other", "generic-cli", "/w", None)
            .unwrap();
    }
    let terminal = ask("codex:other").await;
    assert!(terminal["message"].as_str().unwrap().contains("terminal"));
    world.state(CHAT, SessionState::Thinking, &[]).await;
    world.says(CHAT, "busy").await;
    assert_eq!(back(&world, "busy", Value::Null).await["message"], BUSY);
    world.state(CHAT, SessionState::Idle, &[]).await;
    {
        let db = world.db.lock().await;
        db.jake_add_session("one", None, "chat", "codex").unwrap();
    }
    let his = back(&world, "busy", Value::Null).await;
    assert!(
        his["message"].as_str().unwrap().contains("coding agent"),
        "{his}"
    );
}

/// A phone gets all of it for a chat shared with it, and nothing for any other.
#[tokio::test]
async fn a_phone_goes_back_only_in_a_shared_chat() {
    let world = world().await;
    two_turns(&world).await;
    let phone = |request: Value| dispatch_with_origin(&world.db, request, CommandOrigin::Remote);
    let request = |kind: &str| json!({"type":kind,"session_id":"one","event_id":"second","id":"x"});
    let kinds = [
        "chat_turns",
        "turn_diff",
        "chat_version",
        "go_back_look",
        "go_back",
        "go_back_undo",
    ];
    let share = |on: bool| {
        dispatch(
            &world.db,
            json!({"type":"set_chat_remote","session_id":"one","remote_exposed":on}),
        )
    };
    share(false).await;
    for kind in kinds {
        let answer = phone(request(kind)).await;
        assert_eq!(answer["type"], "error", "{kind}: {answer}");
        assert!(answer.get("files").is_none() && answer.get("events").is_none());
    }
    assert_eq!(shown(&world).await.len(), 4);
    share(true).await;
    let files = phone(request("go_back_look")).await["files"].clone();
    let mut go = request("go_back");
    go["files"] = files["token"].clone();
    assert_eq!(phone(go).await["files"], 2);
    assert_eq!(on_disk(&world, "new.txt").as_deref(), Some("new\n"));
}

/// Stand-ins for both agents: each writes down what it was asked, and answers as the real one.
#[cfg(unix)]
mod own_copy {
    use super::*;
    use std::os::unix::fs::PermissionsExt as _;

    fn stand_in(dir: &Path, name: &str, body: &str) {
        let path = dir.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("script");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("mode");
    }

    /// The chat `id` of `agent` whose session `abc` has `lines` as its log; the last one is the
    /// person's message `last`.
    async fn chat_with_log(world: &World, dir: &Path, agent: &str, lines: &[Value]) -> String {
        let id = format!("chat-{agent}");
        let native = format!("{agent}:abc");
        let log = dir.join(format!("{agent}-abc.jsonl"));
        let text: Vec<String> = lines.iter().map(|line| format!("{line}\n")).collect();
        std::fs::write(&log, text.concat()).expect("log");
        world.state(&native, SessionState::Idle, &[]).await;
        let mut db = world.db.lock().await;
        let checkpoint = noyce_store::SourceCheckpoint {
            file_path: log.to_string_lossy().into_owned(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: String::new(),
            last_ingested_at: Utc::now(),
        };
        db.commit_batch(&[], &[], &[], &[], &[], &checkpoint)
            .expect("log");
        let top = world.top.to_string_lossy();
        db.record_session_cwd(&native, &top).expect("folder");
        db.save_conversation_launch(&id, agent, &top, None)
            .expect("chat");
        db.bind_conversation_host(&id, &native).expect("session");
        let last: usize = text[..text.len() - 1].iter().map(String::len).sum();
        for (event, at) in [("start", 0), ("last", last)] {
            db.insert_chat_event(&ChatEvent {
                event_id: format!("{agent}-{event}"),
                session_id: native.clone(),
                turn_index: i64::try_from(at).unwrap(),
                role: ChatRole::User,
                content: event.into(),
                created_at: Utc::now(),
                tool_name: None,
                status: None,
            })
            .expect("message");
        }
        id
    }

    async fn go(world: &World, agent: &str) -> (Option<String>, bool) {
        let chat = format!("chat-{agent}");
        let answer = ask(
            world,
            json!({"type":"go_back","session_id":chat,"event_id":format!("{agent}-last")}),
        )
        .await;
        assert_eq!(answer["type"], "go_back", "{answer}");
        let db = world.db.lock().await;
        let (_, native, told) = db.conversation_target(&chat).unwrap().unwrap();
        (native, told)
    }

    #[test]
    fn the_agent_copies_its_own_session_and_keeps_what_it_knew() {
        let agents = tempfile::tempdir().expect("dir");
        let mut path = agents.path().as_os_str().to_owned();
        path.push(":");
        path.push(std::env::var_os("PATH").unwrap_or_default());
        if std::env::var_os("NOYCE_STAND_INS").is_none() {
            assert!(!crate::isolated_with(
                "go_back::tests::own_copy::the_agent_copies_its_own_session_and_keeps_what_it_knew",
                &[
                    ("PATH", &path),
                    ("NOYCE_STAND_INS", agents.path().as_os_str())
                ],
            ));
            return;
        }
        let agents = PathBuf::from(std::env::var_os("NOYCE_STAND_INS").expect("folder"));
        tokio::runtime::Runtime::new()
            .expect("runtime")
            .block_on(copies(&agents));
    }

    async fn copies(agents: &Path) {
        let world = world().await;
        let asked = agents.join("asked");
        // Claude Code saves the copy beside the log, under the id it is given.
        stand_in(
            agents,
            "claude",
            &format!(
                r#"printf '%s\n' "$@" > "{asked}"
while [ $# -gt 0 ]; do [ "$1" = --session-id ] && id=$2; shift; done
printf 'copied\n' > "{dir}/$id.jsonl"
printf '{{"type":"result","session_id":"%s"}}\n' "$id""#,
                asked = asked.display(),
                dir = agents.display(),
            ),
        );
        let user =
            |uuid: &str, parent: Value| json!({"type":"user","uuid":uuid,"parentUuid":parent});
        let lines = [
            user("u1", Value::Null),
            json!({"type":"assistant","uuid":"a1","parentUuid":"u1"}),
            user("u2", json!("a1")),
        ];
        chat_with_log(&world, agents, "claude-code", &lines).await;
        let (native, told) = go(&world, "claude-code").await;
        let words = std::fs::read_to_string(&asked).expect("asked");
        let words: Vec<&str> = words.lines().collect();
        let after = |flag: &str| {
            let at = words.iter().position(|word| *word == flag);
            words[at.expect(flag) + 1]
        };
        assert_eq!(
            (words[0], words[1]),
            ("-p", "/cost"),
            "no words for a model"
        );
        assert_eq!(after("--resume"), "abc");
        assert_eq!(after("--resume-session-at"), "a1");
        assert!(words.contains(&"--fork-session"));
        assert!(!words.iter().any(|word| word.contains("dangerously")));
        assert_eq!(
            native,
            Some(format!("claude-code:{}", after("--session-id")))
        );
        assert!(!told, "the copy knows it all");
        {
            // What the copy's log repeats is not shown again; what comes after it is.
            let db = world.db.lock().await;
            for (event, at) in [("again", 0), ("other", 7)] {
                db.insert_chat_event(&ChatEvent {
                    event_id: event.into(),
                    session_id: native.clone().unwrap(),
                    turn_index: at,
                    role: ChatRole::User,
                    content: event.into(),
                    created_at: Utc::now(),
                    tool_name: None,
                    status: None,
                })
                .unwrap();
            }
            let texts: Vec<String> = db
                .conversation_chat_with_seq("chat-claude-code", None, None)
                .unwrap()
                .into_iter()
                .map(|(_, event)| event.content)
                .collect();
            assert_eq!(texts, ["start", "other"]);
        }

        // Codex answers over its app-server.
        stand_in(
            agents,
            "codex",
            &format!(
                r#"while read -r line; do
  printf '%s\n' "$line" >> "{asked}.codex"
  case "$line" in *thread/fork*) printf '{{"id":2,"result":{{"thread":{{"id":"fork","path":"{dir}/none"}}}}}}\n';; esac
done"#,
                asked = asked.display(),
                dir = agents.display(),
            ),
        );
        let started = |turn: &str| json!({"type":"event_msg","payload":{"type":"task_started","turn_id":turn}});
        let said = json!({"type":"response_item","payload":{"type":"message","role":"user"}});
        let lines = [started("t1"), said.clone(), started("t2"), said];
        chat_with_log(&world, agents, "codex", &lines).await;
        assert_eq!(
            go(&world, "codex").await,
            (Some("codex:fork".into()), false)
        );
        let words = std::fs::read_to_string(agents.join("asked.codex")).expect("asked");
        let fork: Value = serde_json::from_str(words.lines().last().unwrap()).unwrap();
        assert_eq!(
            fork["params"],
            json!({"threadId":"abc","lastTurnId":"t1","excludeTurns":true})
        );
        let db = world.db.lock().await;
        let started = db.get_session_focus_target("codex:fork").unwrap().unwrap();
        assert_eq!(
            started.repo_root.as_deref(),
            Some(&*world.top.to_string_lossy()),
            "the next message can start it"
        );
        drop(db);

        // An agent that says no: a new session that is told the talk so far.
        stand_in(agents, "claude", "echo unknown option >&2; exit 1");
        let lines = [user("u1", Value::Null), user("u2", json!("u1"))];
        let other = tempfile::tempdir().expect("dir");
        let world = super::world().await;
        chat_with_log(&world, other.path(), "claude-code", &lines).await;
        assert_eq!(go(&world, "claude-code").await, (None, true));
    }
}

//! Find in chat: every place one conversation shows some words, however little of it is open.
//!
//! The whole conversation is read in the order the chat shows it and matched against what each
//! message shows (`noyce_core::find`), so punctuation, code, parts of words and languages without
//! spaces are found and the count is exact. The words looked for are neither stored nor logged.

use noyce_core::ChatEvent;
use noyce_core::find::{Needle, shown_text};
use noyce_store::Database;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::Mutex;

/// Longer words than this are refused, as in the search across chats.
const MAX_QUERY_CHARS: usize = 200;
/// Messages with hits listed on each side of the place asked about; more are fetched as the
/// person moves on. The totals always cover the whole chat.
const LISTED: usize = 200;

/// Whether the first look through the agents' own files since Noyce started has finished.
/// Until then a chat may miss messages written while Noyce was closed.
static HISTORY_READ: AtomicBool = AtomicBool::new(false);

/// Notes that the agents' files have been read once.
pub(crate) fn history_read() {
    HISTORY_READ.store(true, Ordering::Release);
}

const NOT_FOUND: &str = "Could not search this chat right now. Wait a moment and try again.";

/// `{type: "chat_find", session_id, query, near?}`. `near` is the event the person is looking at,
/// or `start` for the start of the chat; without it the end of the chat is meant.
///
/// The reply counts every hit (`total`) and lists the messages with hits around `near` as
/// `[event id, hits]`: `skipped` hits come before the list, `next` is the place in it of the first
/// message at or after `near`. `reading` says older history is still being read in.
pub(crate) async fn find(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let Some(id) = chat_id(request) else {
        return json!({"type":"error","message":"Pick a chat to search, then try again."});
    };
    let query = request["query"].as_str().unwrap_or_default();
    if query.chars().count() > MAX_QUERY_CHARS {
        return json!({"type":"error","message":format!("Search for at most {MAX_QUERY_CHARS} characters.")});
    }
    let Some(needle) = Needle::new(query) else {
        return json!({"type":"error","message":"Type something to find in this chat."});
    };
    let near = request["near"].as_str().map(str::to_owned);
    let session = id.clone();
    let found = crate::reads::read(db, move |db| {
        let events = crate::remote::whole_conversation(db, &session)?;
        let reading = !HISTORY_READ.load(Ordering::Acquire) || db.chat_format_needs_repair()?;
        Ok::<_, noyce_store::Error>((look(&events, &needle, near.as_deref()), reading))
    })
    .await;
    match found {
        Some(Ok((found, reading))) => json!({
            "type": "chat_find",
            "session_id": id,
            "total": found.total,
            "skipped": found.skipped,
            "messages": found.messages,
            "next": found.next,
            "reading": reading,
        }),
        _ => json!({"type":"error","message":NOT_FOUND}),
    }
}

/// `{type: "chat", session_id, from, lead?, limit?}`: the messages from the event `from` on, that
/// one included, with up to `lead` of those before it.
pub(crate) async fn page(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let from = request["from"].as_str().filter(|from| from.len() <= 256);
    let (Some(id), Some(from)) = (chat_id(request), from) else {
        return json!({"type":"error","message":"Invalid cursor"});
    };
    let count = |name: &str, usual: u64| {
        usize::try_from(request[name].as_u64().unwrap_or(usual).min(1500)).unwrap_or(0)
    };
    let (lead, limit) = (count("lead", 0), count("limit", 200));
    let (session, cursor) = (id.clone(), from.to_owned());
    let events = crate::reads::read(db, move |db| {
        crate::remote::conversation_chat_around(db, &session, &cursor, lead, limit)
    })
    .await;
    match events {
        Some(Ok(rows)) => {
            let (events, _) = crate::remote::clean_and_serialize_chat_events(rows, None);
            json!({"type":"chat","session_id":id,"from":from,"events":events,"delta":false})
        }
        _ => json!({"type":"error","message":"Could not load chat"}),
    }
}

fn chat_id(request: &Value) -> Option<String> {
    let id = request["session_id"].as_str()?;
    (!id.is_empty() && id.len() <= 128).then(|| id.to_owned())
}

#[derive(Debug, PartialEq, Eq)]
struct Found {
    total: usize,
    skipped: usize,
    messages: Vec<(String, usize)>,
    next: usize,
}

fn look(events: &[ChatEvent], needle: &Needle, near: Option<&str>) -> Found {
    let mut hits: Vec<(String, usize)> = Vec::new();
    // Without a known place the end of the chat is meant.
    let mut next = (near == Some("start")).then_some(0);
    for event in events {
        if next.is_none() && near == Some(event.event_id.as_str()) {
            next = Some(hits.len());
        }
        let count = shown_text(event).map_or(0, |shown| needle.count_in(&shown));
        if count > 0 {
            hits.push((event.event_id.clone(), count));
        }
    }
    let next = next.unwrap_or(hits.len());
    let start = next.saturating_sub(LISTED);
    let end = (next + LISTED).min(hits.len());
    let count = |hits: &[(String, usize)]| hits.iter().map(|(_, count)| count).sum();
    Found {
        total: count(&hits),
        skipped: count(&hits[..start]),
        messages: hits[start..end].to_vec(),
        next: next - start,
    }
}

#[cfg(test)]
mod tests {
    use super::{find, page};
    use noyce_core::{ChatEvent, ChatRole};
    use noyce_store::Database;
    use serde_json::{Value, json};
    use std::sync::Arc;
    use tokio::sync::Mutex;

    fn say(db: &Database, session: &str, turn: i64, role: ChatRole, text: &str) {
        db.insert_chat_event(&ChatEvent {
            event_id: format!("{session}-{turn}"),
            session_id: session.into(),
            turn_index: turn,
            role,
            content: text.into(),
            tool_name: (role == ChatRole::Tool).then(|| "Bash".to_owned()),
            status: None,
            created_at: chrono::Utc::now(),
        })
        .expect("message");
    }

    /// A chat that began in Codex and went on in Claude Code.
    fn two_parts(db: &Database) {
        for (host, native, agent) in [
            ("host-one", "codex:one", "codex"),
            ("host-two", "claude-code:two", "claude-code"),
        ] {
            if host == "host-two" {
                db.continue_conversation("host-one", host)
                    .expect("continue");
            } else {
                db.save_conversation_launch(host, agent, "/w", None)
                    .expect("launch");
            }
            db.bind_conversation_host(host, native).expect("bind");
        }
    }

    fn sessions(db: &mut Database, ids: &[&str]) {
        let now = chrono::Utc::now();
        let project = noyce_core::Project::from_origin(None, "/w", None);
        let sessions: Vec<_> = ids
            .iter()
            .map(|id| noyce_core::Session {
                id: (*id).into(),
                agent: if id.starts_with("codex") {
                    noyce_core::AgentId::Codex
                } else {
                    noyce_core::AgentId::ClaudeCode
                },
                surface: noyce_core::Surface::Cli,
                project_id: project.id.clone(),
                parent_session_id: None,
                model: None,
                title: None,
                state: noyce_core::SessionState::Idle,
                pid: None,
                started_at: now,
                last_event_at: now,
            })
            .collect();
        let checkpoint = noyce_store::SourceCheckpoint {
            file_path: "fixture-find".into(),
            last_read_offset: 1,
            file_size: 1,
            fingerprint: "find".into(),
            last_ingested_at: now,
        };
        db.commit_batch(&[project], &sessions, &[], &[], &[], &checkpoint)
            .expect("sessions");
    }

    async fn ask(db: &Arc<Mutex<Database>>, query: &str, near: Option<&str>) -> Value {
        find(
            db,
            &json!({"session_id": "host-two", "query": query, "near": near}),
        )
        .await
    }

    #[tokio::test]
    async fn every_part_of_a_chat_is_searched_in_the_order_it_is_shown() {
        let mut raw = Database::open_in_memory().expect("db");
        sessions(&mut raw, &["codex:one", "claude-code:two"]);
        two_parts(&raw);
        say(&raw, "codex:one", 1, ChatRole::User, "Where is foo_bar()?");
        say(
            &raw,
            "codex:one",
            2,
            ChatRole::Tool,
            "grep -rn \"foo_bar()\" src/app",
        );
        say(
            &raw,
            "codex:one",
            3,
            ChatRole::Assistant,
            "`foo_bar()` is in **src/app**.ts; foo_bar(1) is not.",
        );
        say(
            &raw,
            "codex:one",
            4,
            ChatRole::System,
            "foo_bar() compacted",
        );
        say(
            &raw,
            "claude-code:two",
            1,
            ChatRole::User,
            "\u{691c}\u{7d22}\u{3057}\u{3066} FOO_BAR()",
        );
        let db = Arc::new(Mutex::new(raw));

        let all = ask(&db, "foo_bar()", None).await;
        assert_eq!(all["total"], 4, "{all}");
        assert_eq!(
            all["messages"],
            json!([
                ["codex:one-1", 1],
                ["codex:one-2", 1],
                ["codex:one-3", 1],
                ["claude-code:two-1", 1]
            ])
        );
        // Without a place the end of the chat is meant; with one, the next hit from there.
        assert_eq!(all["next"], 4);
        assert_eq!(ask(&db, "foo_bar()", Some("codex:one-3")).await["next"], 2);
        assert_eq!(ask(&db, "foo_bar()", Some("codex:one-4")).await["next"], 3);
        // A shown path, across the marks around it, and a language without spaces.
        assert_eq!(ask(&db, "src/app.ts", None).await["total"], 1);
        assert_eq!(ask(&db, "\u{7d22}\u{3057}", None).await["total"], 1);
        assert_eq!(ask(&db, "nowhere", None).await["total"], 0);
        assert_eq!(ask(&db, "  ", None).await["type"], "error");
        assert_eq!(ask(&db, &"a".repeat(201), None).await["type"], "error");
    }

    #[tokio::test]
    async fn a_long_chat_is_counted_whole_and_listed_around_the_place() {
        let mut raw = Database::open_in_memory().expect("db");
        sessions(&mut raw, &["codex:one", "claude-code:two"]);
        two_parts(&raw);
        say(
            &raw,
            "codex:one",
            0,
            ChatRole::User,
            "the needle needle, once at the start",
        );
        for turn in 1..=1500 {
            let text = if turn % 2 == 0 { "a needle" } else { "hay" };
            say(&raw, "claude-code:two", turn, ChatRole::Assistant, text);
        }
        let db = Arc::new(Mutex::new(raw));
        let end = ask(&db, "needle", None).await;
        assert_eq!(end["total"], 752, "{end}");
        assert_eq!(end["messages"].as_array().expect("list").len(), 200);
        assert_eq!(end["skipped"], 552);
        let middle = ask(&db, "needle", Some("claude-code:two-700")).await;
        let next = usize::try_from(middle["next"].as_u64().expect("next")).expect("place");
        assert_eq!(middle["messages"][next], json!(["claude-code:two-700", 1]));
        assert_eq!(middle["messages"].as_array().expect("list").len(), 400);
        let first = ask(&db, "needle", Some("codex:one-0")).await;
        assert_eq!((&first["next"], &first["skipped"]), (&json!(0), &json!(0)));
        assert_eq!(first["messages"][0], json!(["codex:one-0", 2]));

        assert_eq!(
            ask(&db, "needle", Some("start")).await["messages"],
            first["messages"]
        );

        // The messages around the first hit, and on from there.
        let around = page(
            &db,
            &json!({"session_id":"host-two","from":"claude-code:two-3","lead":10,"limit":4}),
        )
        .await;
        let ids = |reply: &Value| -> Vec<String> {
            reply["events"]
                .as_array()
                .expect("events")
                .iter()
                .map(|event| event["event_id"].as_str().expect("id").to_owned())
                .collect()
        };
        let two = |turn| format!("claude-code:two-{turn}");
        assert_eq!(
            ids(&around),
            [
                "codex:one-0".to_owned(),
                two(1),
                two(2),
                two(3),
                two(4),
                two(5),
                two(6)
            ]
        );
        assert!(
            ids(&page(
                &db,
                &json!({"session_id":"host-two","from":"gone","lead":5})
            )
            .await)
            .is_empty()
        );
    }

    /// Prints how long a search of a very long chat takes; run by hand with `--ignored --nocapture`.
    #[tokio::test]
    #[ignore = "a measurement, not a check"]
    async fn measure_a_very_long_chat() {
        let folder = tempfile::tempdir().expect("folder");
        let path = folder.path().join("long.sqlite");
        let mut raw = Database::open(&path).expect("db");
        sessions(&mut raw, &["codex:one", "claude-code:two"]);
        two_parts(&raw);
        let reply = "The **scheduler** keeps `next_run_at` in UTC. See [the notes](docs/x.md).\n\n- one\n- two\n\n```rust\nfn tick() { run_due(now()); }\n```\n".repeat(4);
        let messages: i64 = 30_000;
        for turn in 0..messages {
            let (session, role) = (
                if turn < messages / 2 {
                    "codex:one"
                } else {
                    "claude-code:two"
                },
                match turn % 5 {
                    0 => ChatRole::User,
                    1 => ChatRole::Assistant,
                    _ => ChatRole::Tool,
                },
            );
            say(
                &raw,
                session,
                turn,
                role,
                if role == ChatRole::Assistant {
                    &reply
                } else {
                    "cargo test -p noyce-core"
                },
            );
        }
        let size = std::fs::metadata(&path).map_or(0, |file| file.len());
        let db = Arc::new(Mutex::new(raw));
        crate::reads::register(&db, path);
        println!("{messages} messages, {} MB on disk", size / 1_000_000);
        for query in ["run_due(now())", "e", "nowhere at all"] {
            for _ in 0..3 {
                let started = std::time::Instant::now();
                let found = ask(&db, query, None).await;
                println!(
                    "{query:?}: {} hits in {:?}",
                    found["total"],
                    started.elapsed()
                );
            }
        }
        let started = std::time::Instant::now();
        page(
            &db,
            &json!({"session_id":"host-two","from":"codex:one-0","lead":50,"limit":100}),
        )
        .await;
        println!("messages around the first one: {:?}", started.elapsed());
    }
}

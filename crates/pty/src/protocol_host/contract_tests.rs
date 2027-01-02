//! One contract for every agent with a live side: what the person sees and what the agent hears
//! when a chat starts, answers, asks, is stopped, reaches a limit, ends by itself or asks for
//! something Noyce does not offer.
//!
//! Each case plays a file: `noyce` lines are what the host must send, word for word, `agent`
//! lines are what the agent sends, `person` lines are what the person does. The Codex files are
//! recorded from Codex 0.179.0 against a stand-in model (`refused` has two lines written by
//! hand, `stop_early` is `stop` with the person quicker), Antigravity's start from 1.6.4. The ACP files are written from the protocol's own
//! documentation, version 1.

#![allow(clippy::panic)]

use super::*;
use std::path::PathBuf;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, BufReader, duplex};
use tokio::sync::Mutex as AsyncMutex;

/// An agent under test.
#[derive(Clone, Copy)]
struct Agent {
    kind: Kind,
    id: &'static str,
    name: &'static str,
    /// Folder of its files under `fixtures/`.
    files: &'static str,
    /// The person's own agent: a CLI profile.
    profile: Option<&'static str>,
}

const CODEX: Agent = Agent {
    kind: Kind::Codex,
    id: "codex",
    name: "Codex",
    files: "codex/v0.179/live",
    profile: None,
};
const ANTIGRAVITY: Agent = Agent {
    kind: Kind::Acp,
    id: "antigravity",
    name: "Antigravity",
    files: "acp/live",
    profile: None,
};
const OWN: Agent = Agent {
    kind: Kind::Acp,
    id: "acp",
    name: "Example",
    files: "acp/live",
    profile: Some("cli-1"),
};

/// How a played file ended.
struct Played {
    /// Everything the chat's terminal showed.
    screen: String,
    limit: Option<String>,
    busy: bool,
    /// The host's last words.
    ended: String,
}

fn screen(term: &Term) -> String {
    let scrollback = term.scrollback.lock().expect("scrollback");
    let bytes: Vec<u8> = scrollback.bytes.iter().copied().collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

fn context(agent: Agent, resume: Option<&str>, port: u16) -> Context {
    Context {
        kind: agent.kind,
        session_id: format!("contract-{}", agent.id),
        agent: agent.id,
        name: agent.name.to_owned(),
        cwd: "/work".to_owned(),
        profile: agent.profile.map(str::to_owned),
        log: Mutex::new(None),
        workspace: "/work".to_owned(),
        ready: Arc::default(),
        model: None,
        effort: None,
        daemon: Arc::new(move || Some((port, "token".to_owned()))),
        tools_note: None,
        skip_all_permissions: false,
        talks: false,
        trusted: false,
        refuse_listed: false,
        refused: AtomicBool::new(false),
        resume: resume.map(str::to_owned),
    }
}

/// The daemon's side of a card: says when one is shown, then waits for the person's answer.
async fn cards() -> (
    u16,
    mpsc::UnboundedReceiver<()>,
    mpsc::UnboundedSender<Value>,
) {
    use axum::routing::{get, post};
    let (shown, seen) = mpsc::unbounded_channel();
    let (answer, answers) = mpsc::unbounded_channel::<Value>();
    let answers = Arc::new(AsyncMutex::new(answers));
    let app = axum::Router::new()
        .route(
            "/api/v1/approvals",
            post(|| async { axum::Json(json!({"hold": true, "id": "abc"})) }),
        )
        .route(
            "/api/v1/approvals/abc/wait",
            get(move || async move {
                let _ = shown.send(());
                axum::Json(answers.lock().await.recv().await.unwrap_or(Value::Null))
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let port = listener.local_addr().expect("addr").port();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (port, seen, answer)
}

async fn play(agent: Agent, case: &str, resume: Option<&str>) -> Played {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(agent.files)
        .join(format!("{case}.jsonl"));
    let file = std::fs::read_to_string(&path).expect("fixture");
    let at = format!("{} {case}", agent.id);

    let (host_out, agent_in) = duplex(256 * 1024);
    let (mut agent_out, host_in) = duplex(256 * 1024);
    let (prompt_tx, prompt_rx) = mpsc::unbounded_channel();
    let (cancel_tx, cancel_rx) = mpsc::unbounded_channel::<()>();
    let (_steer_tx, steer_rx) = mpsc::unbounded_channel::<crate::Steer>();
    let (port, mut card_shown, card_answer) = cards().await;
    let busy = Arc::new(AtomicBool::new(false));
    let term = Term {
        scrollback: Arc::new(Mutex::new(Scrollback::new(64 * 1024))),
        tx: broadcast::channel(256).0,
    };
    let ctx = context(agent, resume, port);
    let host = tokio::spawn({
        let (term, busy) = (term.clone(), Arc::clone(&busy));
        async move {
            drive(
                &ctx,
                term,
                BufReader::new(host_in),
                host_out,
                prompt_rx,
                cancel_rx,
                steer_rx,
                busy,
                Arc::new(crate::PlanMode::default()),
            )
            .await
        }
    });

    let play = async {
        let mut from_host = BufReader::new(agent_in).lines();
        for line in file.lines() {
            let step: Value = serde_json::from_str(line).expect("fixture line");
            if let Some(expected) = step.get("noyce") {
                let said = from_host.next_line().await.expect("io");
                let Some(said) = said else {
                    panic!("{at}: the host ended before {expected}")
                };
                let mut said: Value = serde_json::from_str(&said).expect("json");
                if said["method"] == "initialize" {
                    said["params"]["clientInfo"]["version"] =
                        expected["params"]["clientInfo"]["version"].clone();
                }
                assert_eq!(&said, expected, "{at}");
            } else if let Some(message) = step.get("agent") {
                agent_out
                    .write_all(format!("{message}\n").as_bytes())
                    .await
                    .expect("write");
            } else if let Some(text) = step.pointer("/person/say").and_then(Value::as_str) {
                prompt_tx.send(text.to_owned()).expect("prompt");
            } else if let Some(outcome) = step.pointer("/person/card") {
                card_shown.recv().await.expect("card");
                let mut answer = json!({"outcome": outcome});
                if let Some(answers) = step.pointer("/person/answers") {
                    answer["answers"] = answers.clone();
                }
                card_answer.send(answer).expect("answer");
            } else {
                assert_eq!(step, json!({"person": {"stop": true}}), "{at}");
                if case == "stop_while_asked" {
                    card_shown.recv().await.expect("card");
                }
                while !busy.load(Ordering::Relaxed) {
                    tokio::time::sleep(Duration::from_millis(2)).await;
                }
                cancel_tx.send(()).expect("stop");
                // Seen by the host before the agent says anything more.
                while !screen(&term).contains("[CANCEL]") {
                    tokio::time::sleep(Duration::from_millis(2)).await;
                }
            }
        }
        // The agent's program ends, so the host has read every line once it returns.
        drop(agent_out);
        let ended = host.await.expect("host");
        // Nothing more was said to the agent than the file has.
        assert_eq!(from_host.next_line().await.expect("io"), None, "{at}");
        ended
    };
    let ended = tokio::time::timeout(Duration::from_secs(20), play)
        .await
        .unwrap_or_else(|_| panic!("{at}: stuck after\n{}", screen(&term)));
    let limit = term
        .scrollback
        .lock()
        .expect("scrollback")
        .limit_message
        .clone();
    Played {
        screen: screen(&term),
        limit,
        busy: busy.load(Ordering::Relaxed),
        ended: ended.err().map(|e| e.to_string()).unwrap_or_default(),
    }
}

/// What the person sees, in this order, and whether the turn is over at the end.
const CASES: &[(&str, &[&str], bool)] = &[
    (
        "message",
        &["protocol session ready", "Hello from the agent.", "[DONE]"],
        true,
    ),
    (
        "approval",
        &[
            "[RUN]",
            "touch made-by-agent.txt",
            "[WAIT] approval needed:",
            "touch made-by-agent.txt",
            "[ALLOW] approved once",
            "Hello from the agent.",
            "[DONE]",
        ],
        true,
    ),
    (
        "question",
        &[
            "[WAIT] the agent is asking a question",
            "[ANSWER] sent",
            "Hello from the agent.",
            "[DONE]",
        ],
        true,
    ),
    ("stop", &["[CANCEL] stopping this turn"], true),
    (
        "stop_while_asked",
        &[
            "[WAIT] approval needed:",
            "[CANCEL] no decision; request cancelled",
            "[CANCEL] stopping this turn",
        ],
        true,
    ),
    ("limit", &["[ERROR]", "usage limit"], true),
    ("crash", &["protocol session ready"], false),
    (
        "refused",
        &[
            "[SKIP]",
            "which Noyce does not offer",
            "Hello from the agent.",
            "[DONE]",
        ],
        true,
    ),
];

#[tokio::test]
async fn every_live_agent_keeps_the_same_contract() {
    for agent in [CODEX, ANTIGRAVITY, OWN] {
        for (case, shows, over) in CASES {
            let played = play(agent, case, None).await;
            let at = format!("{} {case}:\n{}", agent.id, played.screen);
            let mut rest = played.screen.to_lowercase();
            for words in *shows {
                let Some(found) = rest.find(&words.to_lowercase()) else {
                    panic!("{words:?} is missing from {at}")
                };
                rest = rest.split_off(found + words.len());
            }
            assert_eq!(played.busy, !over, "{at}");
            assert_eq!(played.limit.is_some(), *case == "limit", "{at}");
            if let Some(limit) = &played.limit {
                assert!(limit.contains("9:30 PM"), "{limit}");
                assert_eq!(played.screen.matches("[ERROR]").count(), 1, "{at}");
            }
            let ended = format!(
                "{} stopped by itself. Send a message to start it again.",
                agent.name
            );
            assert!(played.ended.contains(&ended), "{}", played.ended);
        }
    }
}

/// Codex can only stop a turn it has named: a Stop before that is kept until it does.
#[tokio::test]
async fn a_stop_before_codex_names_its_turn_still_stops_it() {
    let played = play(CODEX, "stop_early", None).await;
    assert!(played.screen.contains("[CANCEL] turn interrupted"));
    assert!(!played.busy);
}

/// Only Codex tells that it tries again; the turn goes on meanwhile.
#[tokio::test]
async fn an_agent_that_tries_again_is_still_working() {
    let played = play(CODEX, "retry", None).await;
    assert!(played.screen.contains("[WAIT] Reconnecting... 1/2"));
    assert!(!played.screen.contains("[ERROR]"), "{}", played.screen);
    assert!(played.screen.contains("Hello from the agent."));
    assert!(!played.busy);
}

#[tokio::test]
async fn an_agent_without_a_sign_in_says_what_to_do() {
    let agent = Agent {
        files: "antigravity/cli-1.6.4/live",
        ..ANTIGRAVITY
    };
    let played = play(agent, "not_signed_in", None).await;
    assert!(played.ended.contains(AGY_NOT_SIGNED_IN), "{}", played.ended);
}

fn log(session: &str) -> Vec<Value> {
    let path = noyce_platform::noyce_home()
        .join("acp")
        .join(format!("{session}.jsonl"));
    std::fs::read_to_string(path)
        .expect("log")
        .lines()
        .map(|line| serde_json::from_str(line).expect("json"))
        .collect()
}

/// A chat of the person's own agent goes on after its program ended, and its history has each
/// message once, although the agent repeats the old ones.
#[tokio::test]
async fn a_reopened_chat_goes_on_and_keeps_one_history() {
    let played = play(OWN, "reopen", Some("sess-reopen")).await;
    assert!(played.screen.contains("Hello from the agent."));
    let lines = log("sess-reopen");
    let kinds: Vec<&str> = lines.iter().filter_map(|it| it["type"].as_str()).collect();
    assert_eq!(kinds, ["session", "user", "assistant", "done"]);
    assert_eq!(lines[0]["profile"], "cli-1");
    assert_eq!(lines[1]["text"], "Go on");
    assert_eq!(lines[2]["text"], "Hello from the agent.");
}

/// What this agent does not offer is refused with the reason, and nothing is sent for it.
#[tokio::test]
async fn what_an_agent_does_not_offer_is_refused_with_the_reason() {
    let (host_out, agent_in) = duplex(64 * 1024);
    let (mut agent_out, host_in) = duplex(64 * 1024);
    let (prompt_tx, prompt_rx) = mpsc::unbounded_channel();
    let (_cancel_tx, cancel_rx) = mpsc::unbounded_channel::<()>();
    let (steer_tx, steer_rx) = mpsc::unbounded_channel::<crate::Steer>();
    drop(steer_tx);
    let term = Term {
        scrollback: Arc::new(Mutex::new(Scrollback::new(64 * 1024))),
        tx: broadcast::channel(64).0,
    };
    let ctx = context(OWN, None, 1);
    let shown = term.clone();
    let host = tokio::spawn(async move {
        drive(
            &ctx,
            shown,
            BufReader::new(host_in),
            host_out,
            prompt_rx,
            cancel_rx,
            steer_rx,
            Arc::default(),
            Arc::new(crate::PlanMode::default()),
        )
        .await
    });
    for text in ["/plan on", "/model other", "hello"] {
        prompt_tx.send(text.to_owned()).expect("prompt");
    }
    let mut from_host = BufReader::new(agent_in).lines();
    let mut asked = Vec::new();
    for result in [
        json!({"protocolVersion": 1, "agentCapabilities": {}}),
        json!({"sessionId": "sess-offers-little"}),
        json!({"stopReason": "end_turn"}),
    ] {
        let line = from_host.next_line().await.expect("io").expect("line");
        let request: Value = serde_json::from_str(&line).expect("json");
        asked.push(request["method"].as_str().unwrap_or_default().to_owned());
        agent_out
            .write_all(format!("{}\n", json!({"id": request["id"], "result": result})).as_bytes())
            .await
            .expect("write");
    }
    drop(agent_out);
    let _ = host.await;
    assert_eq!(asked, ["initialize", "session/new", "session/prompt"]);
    let screen = screen(&term);
    assert!(
        screen.contains("[ERROR] Example has no plan mode"),
        "{screen}"
    );
    assert!(
        screen.contains("[ERROR] Example does not let Noyce choose its model"),
        "{screen}"
    );
    // A chat it cannot reopen is refused before anything is asked of it.
    let (host_out, agent_in) = duplex(4096);
    let (mut agent_out, host_in) = duplex(4096);
    let ctx = context(OWN, Some("sess-1"), 1);
    agent_out
        .write_all(b"{\"id\":1,\"result\":{\"protocolVersion\":1,\"agentCapabilities\":{}}}\n")
        .await
        .expect("write");
    let mut wire = Wire {
        out: host_out,
        next_id: 1,
    };
    let refused = open_acp_session(&ctx, &mut wire, &mut BufReader::new(host_in).lines()).await;
    drop(wire);
    let reason = refused.expect_err("refused").to_string();
    assert!(
        reason.contains("Example cannot reopen a chat it has closed"),
        "{reason}"
    );
    let mut from_host = BufReader::new(agent_in).lines();
    let _ = from_host.next_line().await;
    assert_eq!(from_host.next_line().await.expect("io"), None);
}

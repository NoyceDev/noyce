//! An agent of the person's own that speaks the Agent Client Protocol is a chat like any other:
//! added as a CLI profile, noticed by its command, with messages, tool steps and approvals, and
//! it goes on after its program ended. The agent here is a small script.

#![cfg(unix)]
#![allow(clippy::expect_used, clippy::panic)]

use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

mod common;

const AGENT: &str = r#"#!/bin/sh
update() { printf '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"fake-1","update":%s}}\n' "$1"; }
say() { update "{\"sessionUpdate\":\"agent_message_chunk\",\"content\":{\"type\":\"text\",\"text\":\"$1\"}}"; }
reply() { printf '{"jsonrpc":"2.0","id":%s,"result":%s}\n' "$1" "$2"; }
turn=0
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  case "$line" in
    *'"method":"initialize"'*) reply "$id" '{"protocolVersion":1,"agentCapabilities":{"loadSession":true}}' ;;
    *'"method":"session/new"'*) reply "$id" '{"sessionId":"fake-1"}' ;;
    *'"method":"session/load"'*) say 'An old answer.'; reply "$id" null ;;
    *please-exit-now*) exit 3 ;;
    *'"method":"session/prompt"'*)
      turn=$id
      update '{"sessionUpdate":"tool_call","toolCallId":"t1","title":"make the file","kind":"edit","status":"pending"}'
      printf '{"jsonrpc":"2.0","id":90,"method":"session/request_permission","params":{"sessionId":"fake-1","toolCall":{"toolCallId":"t1"},"options":[{"optionId":"once","name":"Allow","kind":"allow_once"},{"optionId":"no","name":"Reject","kind":"reject_once"}]}}\n' ;;
    *'"optionId":"once"'*)
      update '{"sessionUpdate":"tool_call_update","toolCallId":"t1","status":"completed"}'
      say 'The file is made.'
      reply "$turn" '{"stopReason":"end_turn"}' ;;
  esac
done
"#;

/// The daemon, and the chat's host, which outlives it.
struct Running<'a> {
    daemon: std::process::Child,
    home: &'a Path,
    chat: String,
}

impl Running<'_> {
    /// `noyce stop` with the chat's own id.
    fn stop(&self) -> bool {
        common::noyce(self.home)
            .args(["stop", &self.chat])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    }
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        if !self.chat.is_empty() {
            let _ = self.stop();
        }
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}

#[derive(Clone)]
struct Api {
    client: reqwest::Client,
    base: String,
    token: String,
}

impl Api {
    async fn post(&self, path: &str, body: Value) -> Value {
        let reply = self
            .client
            .post(format!("{}/{path}", self.base))
            .bearer_auth(&self.token)
            .json(&body)
            .send()
            .await
            .expect("request");
        let text = reply.text().await.expect("body");
        serde_json::from_str(&text).unwrap_or(Value::String(text))
    }

    /// Sends `body` until `done` finds what it waits for in the answer.
    async fn until<T>(&self, what: &str, body: Value, done: impl Fn(&Value) -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(45);
        loop {
            let reply = self.post("command", body.clone()).await;
            if let Some(found) = done(&reply) {
                return found;
            }
            assert!(Instant::now() < deadline, "{what}: {reply}");
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
    }

    /// The approvals that wait, asked the way the console does: only that makes Noyce hold one,
    /// because it has someone who can answer.
    async fn waiting(&self) -> Value {
        let reply = self.client.get(format!("{}/approvals", self.base));
        let reply = reply.bearer_auth(&self.token).send().await;
        reply.expect("request").json().await.expect("approvals")
    }

    /// Sends a message, allows the step the agent asks about, and waits for the `nth` answer.
    async fn turn(&self, chat: &str, text: &str, nth: usize) -> String {
        self.until(
            "the message is taken",
            json!({"type": "prompt", "session_id": chat, "text": text}),
            |reply| (reply["type"] != "error").then_some(()),
        )
        .await;
        let deadline = Instant::now() + Duration::from_secs(45);
        let card = loop {
            let reply = self.waiting().await;
            if let Some(card) = reply["items"].as_array().and_then(|items| items.first()) {
                break card.clone();
            }
            if Instant::now() >= deadline {
                let screen = json!({"type": "terminal_screen", "session_id": chat});
                panic!("no approval: {}", self.post("command", screen).await);
            }
            tokio::time::sleep(Duration::from_millis(150)).await;
        };
        assert!(card.to_string().contains("make the file"), "{card}");
        let id = card["id"].as_str().expect("id");
        let allowed = self
            .post(
                &format!("approvals/{id}/decision"),
                json!({"decision": "allow", "scope": "once"}),
            )
            .await;
        assert_eq!(allowed["ok"], true, "{allowed}");
        self.until(
            "the answer",
            json!({"type": "chat", "session_id": chat}),
            |reply| {
                let shown = reply.to_string();
                (shown.matches("The file is made.").count() >= nth).then_some(shown)
            },
        )
        .await
    }
}

#[tokio::test]
async fn an_acp_agent_added_as_a_command_is_a_chat_with_approvals_that_goes_on() {
    let home = tempfile::tempdir().expect("home");
    let work = tempfile::tempdir().expect("work");
    let program = home.path().join("fake-acp");
    std::fs::write(&program, AGENT).expect("agent");
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).expect("mode");
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .expect("free port")
        .port();
    let daemon = common::noyce(home.path())
        .args(["daemon", "--headless", "--port", &port.to_string()])
        .env("NOYCE_AUTO_UPDATE", "0")
        .env("NOYCE_DISABLE_WSL", "1")
        .env("PATH", "/usr/bin:/bin")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("daemon");
    let mut running = Running {
        daemon,
        home: home.path(),
        chat: String::new(),
    };
    let info = home.path().join(".noyce/daemon.json");
    let deadline = Instant::now() + Duration::from_secs(60);
    let info: Value = loop {
        if let Ok(text) = std::fs::read_to_string(&info)
            && let Ok(info) = serde_json::from_str(&text)
        {
            break info;
        }
        assert!(Instant::now() < deadline, "the daemon did not start");
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    let api = Api {
        client: reqwest::Client::builder()
            .no_proxy()
            .build()
            .expect("client"),
        base: format!("http://127.0.0.1:{port}/api/v1"),
        token: info["token"].as_str().expect("token").to_owned(),
    };

    // The console is open: it asks for approvals every four seconds.
    let console = api.clone();
    tokio::spawn(async move {
        loop {
            console.waiting().await;
            tokio::time::sleep(Duration::from_secs(4)).await;
        }
    });

    let profile = api
        .post(
            "generic-cli/profiles",
            json!({"id": "", "name": "Fake", "command": program, "args": [], "directory": "",
                "env": {}, "resume": [], "icon": ""}),
        )
        .await;
    let started = api
        .post(
            "sessions/launch",
            json!({"agent": "generic-cli", "profile_id": profile["id"], "repo_path": work.path()}),
        )
        .await;
    started["session_id"]
        .as_str()
        .unwrap_or_else(|| panic!("not started: {started}"))
        .clone_into(&mut running.chat);
    let chat = running.chat.clone();

    let shown = api.turn(&chat, "Make a file", 1).await;
    assert!(shown.contains("Make a file"), "{shown}");
    assert!(
        shown.contains(r#""tool_name":"edit""#) && shown.contains(r#""content":"make the file""#),
        "{shown}"
    );

    // The program ends by itself; the next message starts it again on the same conversation.
    api.post(
        "command",
        json!({"type": "prompt", "session_id": chat, "text": "please-exit-now"}),
    )
    .await;
    let record = home.path().join(format!(".noyce/sessions/{chat}.json"));
    let deadline = Instant::now() + Duration::from_secs(30);
    while record.exists() {
        assert!(Instant::now() < deadline, "the host is still there");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let shown = api.turn(&chat, "Make it again", 2).await;
    assert!(shown.contains("Make it again"), "{shown}");
    assert!(!shown.contains("An old answer."), "{shown}");

    // It runs in a second host now; Stop with the chat's id still reaches it.
    assert!(running.stop(), "the agent goes on after Stop");
    let left = std::fs::read_dir(home.path().join(".noyce/sessions"))
        .expect("sessions")
        .flatten()
        .filter(|file| file.path().extension().is_some_and(|ext| ext == "json"))
        .count();
    assert_eq!(left, 0, "a host is left");
}

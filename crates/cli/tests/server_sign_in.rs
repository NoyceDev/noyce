//! Noyce on a Linux server runs as a service, without the variables of the SSH terminal where the
//! person signed their agents in. Every agent still finds its sign-in, and is given nothing else.
#![cfg(target_os = "linux")]
#![allow(clippy::expect_used)]

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

mod common;

/// Stops the daemon when the test ends, also when an assertion fails first.
struct Stop(std::process::Child);

impl Drop for Stop {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A stand-in agent. It notes how it was started, and lists a model as Antigravity does: signed in
/// with a file, it looks for that file only when it runs over SSH.
fn stand_in(home: &Path, binary: &str) {
    let folder = home.join(".local").join("bin");
    std::fs::create_dir_all(&folder).expect("folder");
    let path = folder.join(binary);
    let script = format!(
        r#"#!/bin/sh
echo "{binary}|${{SSH_TTY:-none}}|$*" >> "$HOME/started"
case "$1" in
  --version) echo "1.0.0" ;;
  models)
    if [ -z "$SSH_TTY" ]; then echo "Error: Please sign in to view available models." >&2; exit 1; fi
    printf 'gemini-test\tGemini Test\n' ;;
  *) [ -t 0 ] && sleep 30 ;;
esac
"#
    );
    std::fs::write(&path, script).expect("agent");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("mode");
}

#[tokio::test]
async fn every_agent_on_a_server_finds_the_sign_in_made_over_ssh() {
    let home = tempfile::tempdir().expect("home");
    let repo = tempfile::tempdir().expect("repo");
    let sign_in = home.path().join(".gemini").join("antigravity-cli");
    std::fs::create_dir_all(&sign_in).expect("folder");
    std::fs::write(sign_in.join("antigravity-oauth-token-unified"), "x").expect("sign-in");
    let agents = &noyce_core::agent_cli::AGENT_CLIS;
    for cli in agents {
        stand_in(home.path(), cli.binary);
    }
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .expect("free port")
        .port();
    let mut command = common::noyce(home.path());
    for name in [
        "SSH_TTY",
        "SSH_CONNECTION",
        "SSH_CLIENT",
        "DISPLAY",
        "WAYLAND_DISPLAY",
    ] {
        command.env_remove(name);
    }
    let _daemon = Stop(
        command
            .args(["daemon", "--headless", "--port", &port.to_string()])
            .env("NOYCE_AUTO_UPDATE", "0")
            // As a service has it, and without the agents installed on this computer.
            .env("PATH", "/usr/local/bin:/usr/bin:/bin")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("daemon"),
    );
    let info = home.path().join(".noyce").join("daemon.json");
    let deadline = Instant::now() + Duration::from_secs(60);
    while !info.is_file() {
        assert!(Instant::now() < deadline, "the daemon did not start");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let info: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&info).expect("info")).expect("info");
    let token = info["token"].as_str().expect("token");
    let http = reqwest::Client::new();
    let catalog: serde_json::Value = http
        .get(format!("http://127.0.0.1:{port}/api/v1/model-catalog"))
        .bearer_auth(token)
        .send()
        .await
        .expect("answer")
        .json()
        .await
        .expect("catalog");

    // A chat in the terminal of each agent.
    let mut sessions = Vec::new();
    for cli in agents {
        let answer = http
            .post(format!("http://127.0.0.1:{port}/api/v1/sessions/launch"))
            .bearer_auth(token)
            .json(&serde_json::json!({"agent": cli.agent, "repo_path": repo.path()}))
            .send()
            .await
            .expect("answer");
        let said = answer.text().await.unwrap_or_default();
        let id = serde_json::from_str::<serde_json::Value>(&said)
            .ok()
            .and_then(|it| it["session_id"].as_str().map(str::to_owned));
        assert!(id.is_some(), "{}: {said}", cli.agent);
        sessions.extend(id);
    }
    let started = || std::fs::read_to_string(home.path().join("started")).unwrap_or_default();
    // What is no question of Noyce's own (its version, models or sign-in) is the chat.
    let chat = |binary: &str| {
        started().lines().any(|line| {
            let mut parts = line.splitn(3, '|');
            parts.next() == Some(binary)
                && parts.nth(1).is_some_and(|args| {
                    ![
                        "--version",
                        "models",
                        "auth",
                        "login",
                        "--print",
                        "conversations",
                    ]
                    .iter()
                    .any(|own| args.starts_with(own))
                })
        })
    };
    let deadline = Instant::now() + Duration::from_secs(60);
    while !agents.iter().all(|cli| chat(cli.binary)) && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    for session in &sessions {
        let _ = common::noyce(home.path())
            .args(["stop", session])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }

    let started = started();
    for cli in agents {
        assert!(chat(cli.binary), "no chat of {}:\n{started}", cli.binary);
        for line in started.lines() {
            let mut parts = line.splitn(3, '|');
            if parts.next() == Some(cli.binary) {
                let expected = if cli.binary == "agy" {
                    "/dev/null"
                } else {
                    "none"
                };
                assert_eq!(parts.next(), Some(expected), "{line}");
            }
        }
    }
    let antigravity = catalog["providers"]
        .as_array()
        .and_then(|all| all.iter().find(|it| it["agent"] == "antigravity"))
        .expect("antigravity");
    assert!(
        antigravity["models"]
            .as_array()
            .is_some_and(|models| models.iter().any(|it| it["model"] == "gemini-test")),
        "{antigravity}"
    );
}

//! Phase 2 PTY launcher, models, and process lifecycle / fail-open tests.

use std::process::Command;
use std::time::Duration;

#[test]
fn models_command_reports_missing_catalog_without_inventing_models() {
    let root = tempfile::tempdir().expect("root");
    let binary = env!("CARGO_BIN_EXE_gnomcode");
    let output = Command::new(binary)
        .arg("models")
        .env("GNOMCODE_HOME", root.path())
        .env("CODEX_HOME", root.path())
        .env("HOME", root.path())
        .env("USERPROFILE", root.path())
        .env("APPDATA", root.path())
        .env("LOCALAPPDATA", root.path())
        .env("PATH", root.path())
        .output()
        .expect("models command");

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    for provider in ["OpenAI Codex", "Claude Code", "Antigravity"] {
        assert!(stdout.contains(&format!("{provider} [unavailable]")));
    }
    assert!(
        !stdout.lines().any(|line| line.starts_with("  ")),
        "absent CLIs must produce no model choices"
    );
}

#[test]
fn launch_command_rejects_unsafe_permission_escalation_flags() {
    let repo = tempfile::tempdir().expect("repo");
    for bad_flag in ["--dangerously-skip-permissions", "-yolo", ""] {
        assert!(gnomcode_pty::launch_command("claude", repo.path(), Some(bad_flag)).is_err());
    }
}

#[tokio::test]
async fn fail_open_agent_process_survives_independent_lifecycle() {
    // Starts a real host: run it in a child process with its own Gnomcode home, so the host
    // never shows up in, or leaves records in, the person's real Gnomcode.
    if std::env::var_os("GNOMCODE_ISOLATED_HOME_TEST").is_none() {
        let home = tempfile::tempdir().expect("isolated home");
        let output = std::process::Command::new(std::env::current_exe().expect("test binary"))
            .args([
                "--exact",
                "fail_open_agent_process_survives_independent_lifecycle",
                "--nocapture",
            ])
            .env("GNOMCODE_ISOLATED_HOME_TEST", "1")
            .env("GNOMCODE_HOME", home.path())
            .output()
            .expect("isolated test process");
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && stdout.contains("1 passed"),
            "{stdout}\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    let dir = tempfile::tempdir().expect("dir");
    let session_id = format!("failopen-{}", std::process::id());

    #[cfg(windows)]
    let override_cmd = Some(("cmd.exe", &["/c", "ping -n 30 127.0.0.1 >nul"][..]));
    #[cfg(not(windows))]
    let override_cmd = Some(("sh", &["-c", "sleep 30"][..]));

    let s_id = session_id.clone();
    let repo = dir.path().to_path_buf();

    // Start independent PTY host
    let host_handle = tokio::spawn(async move {
        let _ = gnomcode_pty::run_pty_host(&s_id, "claude", &repo, None, override_cmd).await;
    });

    // Wait for session record
    let mut record = None;
    for _ in 0..40 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        if let Ok(r) = gnomcode_pty::load_session_record(&session_id) {
            record = Some(r);
            break;
        }
    }
    let record = record.expect("session record exists");
    let child_pid = record.child_pid;
    assert!(child_pid > 0);

    // Verify child is running
    assert!(gnomcode_pty::is_pid_alive(child_pid));

    // Stop session cleanly via authenticated stop endpoint
    gnomcode_pty::stop_session(&session_id)
        .await
        .expect("stop session");
    let _ = host_handle.await;

    // Verify cleanup
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(gnomcode_pty::load_session_record(&session_id).is_err());
}

#[test]
fn policy_command_gets_and_sets_routing_mode() {
    let root = tempfile::tempdir().expect("root");
    let binary = env!("CARGO_BIN_EXE_gnomcode");

    // 1. Get default policy
    let get_out = Command::new(binary)
        .arg("policy")
        .env("GNOMCODE_HOME", root.path())
        .output()
        .expect("get policy");
    assert!(get_out.status.success());
    let get_str = String::from_utf8_lossy(&get_out.stdout);
    assert!(get_str.contains("ask_first"));

    // 2. Set policy to automatic
    let set_out = Command::new(binary)
        .args(["policy", "--set", "automatic"])
        .env("GNOMCODE_HOME", root.path())
        .output()
        .expect("set policy");
    assert!(set_out.status.success());
    let set_str = String::from_utf8_lossy(&set_out.stdout);
    assert!(set_str.contains("automatic"));

    // 3. Confirm policy persisted
    let confirm_out = Command::new(binary)
        .arg("policy")
        .env("GNOMCODE_HOME", root.path())
        .output()
        .expect("confirm policy");
    assert!(confirm_out.status.success());
    let confirm_str = String::from_utf8_lossy(&confirm_out.stdout);
    assert!(confirm_str.contains("automatic"));
}

#[test]
fn switch_and_resume_commands_execute() {
    let root = tempfile::tempdir().expect("root");
    let binary = env!("CARGO_BIN_EXE_gnomcode");

    // 1. Switch
    let switch_out = Command::new(binary)
        .args(["switch", "sess-test", "--model", "o3"])
        .env("GNOMCODE_HOME", root.path())
        .output()
        .expect("switch");
    assert!(!switch_out.status.success());

    // 2. Resume
    let resume_out = Command::new(binary)
        .args(["resume", "sess-test", "--prompt", "continue work"])
        .env("GNOMCODE_HOME", root.path())
        .output()
        .expect("resume");
    assert!(!resume_out.status.success());
}

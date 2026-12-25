//! CLI smoke tests.

mod common;

#[test]
fn noyce_binary_shows_product_version() {
    {
        let home = tempfile::tempdir().expect("home");
        let output = common::noyce(home.path())
            .arg("--version")
            .output()
            .expect("version");
        assert!(output.status.success());
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).trim(),
            format!("noyce {}", env!("CARGO_PKG_VERSION"))
        );
    }
}

#[test]
fn noyce_cli_runs_offline_with_custom_home() {
    let root = tempfile::tempdir().expect("root");
    {
        let output = common::noyce(root.path())
            .arg("doctor")
            .env("NOYCE_HOME", root.path())
            .env("CLAUDE_CONFIG_DIR", root.path())
            .env("CODEX_HOME", root.path())
            .env("GEMINI_HOME", root.path())
            .output()
            .expect("doctor");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(String::from_utf8_lossy(&output.stdout).contains("Diagnostics complete."));
    }
}

#[test]
fn doctor_network_discloses_opt_in_remote_and_pricing_without_connecting() {
    let root = tempfile::tempdir().expect("root");
    let output = common::noyce(root.path())
        .args(["doctor", "--network"])
        .env("NOYCE_HOME", root.path())
        .env("CLAUDE_CONFIG_DIR", root.path())
        .env("CODEX_HOME", root.path())
        .env("GEMINI_HOME", root.path())
        .output()
        .expect("doctor");
    assert!(output.status.success());
    let text = String::from_utf8_lossy(&output.stdout);
    for destination in [
        "Update check",
        "Remote relay",
        "Notification service",
        "Price list",
        "api.anthropic.com",
        "raw.githubusercontent.com",
        "Slack",
    ] {
        assert!(text.contains(destination), "{destination} is listed");
    }
    // A fresh install is signed out, so nothing account-bound is on.
    assert!(text.contains("[OFF       ] Remote relay"));
    assert!(text.contains("[OFF       ] Account"));
    assert!(text.contains("Agents, the embedded browser"));
}

#[test]
fn doctor_json_reports_all_checks_and_exits_nonzero_on_fail_without_leaking_tokens() {
    let root = tempfile::tempdir().expect("root");
    let expired_ms = (chrono::Utc::now() - chrono::Duration::hours(1)).timestamp_millis();
    std::fs::write(
        root.path().join(".credentials.json"),
        serde_json::json!({
            "claudeAiOauth": {
                "accessToken": "super-secret-oauth-token",
                "expiresAt": expired_ms
            }
        })
        .to_string(),
    )
    .expect("creds");

    let output = common::noyce(root.path())
        .args(["doctor", "--json"])
        .env("NOYCE_HOME", root.path())
        .env("CLAUDE_CONFIG_DIR", root.path())
        .env("CODEX_HOME", root.path())
        .env("GEMINI_HOME", root.path())
        .output()
        .expect("doctor --json");
    // Expired with no refresh token: Claude Code cannot renew it, so the person is signed out.
    assert!(!output.status.success(), "expired sign-in must fail doctor");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(!stdout.contains("super-secret-oauth-token"));
    assert!(!stdout.contains("super-secret-refresh-token"));
    let parsed: serde_json::Value = serde_json::from_str(&stdout).expect("doctor json");
    assert_eq!(parsed["status"], "fail");
    assert_eq!(parsed["ok"], false);
    let checks = parsed["checks"].as_array().expect("checks array");
    assert!(
        checks.len() >= 8,
        "expected at least 8 doctor checks, got {}",
        checks.len()
    );
    let signin = checks
        .iter()
        .find(|c| c["id"] == "claude_signin")
        .expect("claude_signin check");
    assert_eq!(signin["status"], "fail");
    assert!(signin["fix"].as_str().is_some_and(|s| !s.is_empty()));

    // With a refresh token, Claude Code renews the expired access token on its next run.
    std::fs::write(
        root.path().join(".credentials.json"),
        serde_json::json!({
            "claudeAiOauth": {
                "accessToken": "super-secret-oauth-token",
                "refreshToken": "super-secret-refresh-token",
                "expiresAt": expired_ms
            }
        })
        .to_string(),
    )
    .expect("creds");
    let output = common::noyce(root.path())
        .args(["doctor", "--json"])
        .env("NOYCE_HOME", root.path())
        .env("CLAUDE_CONFIG_DIR", root.path())
        .env("CODEX_HOME", root.path())
        .env("GEMINI_HOME", root.path())
        .output()
        .expect("doctor --json");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(!stdout.contains("super-secret-refresh-token"));
    let parsed: serde_json::Value = serde_json::from_str(&stdout).expect("doctor json");
    let signin = parsed["checks"]
        .as_array()
        .expect("checks array")
        .iter()
        .find(|c| c["id"] == "claude_signin")
        .expect("claude_signin check")
        .clone();
    assert_eq!(signin["status"], "warn");
}

#[test]
fn statusline_records_only_limits_and_never_fails() {
    use std::io::Write as _;
    let home = tempfile::tempdir().expect("home");
    let run = |input: &str| {
        let mut child = common::noyce(home.path())
            .arg("statusline")
            .env("NOYCE_HOME", home.path())
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("statusline");
        child
            .stdin
            .take()
            .expect("stdin")
            .write_all(input.as_bytes())
            .expect("write");
        child.wait_with_output().expect("output")
    };
    let output = run(
        r#"{"session_id":"secret-session","cwd":"/private","rate_limits":{"five_hour":{"used_percentage":58,"resets_at":1794480000},"seven_day":{"used_percentage":20}}}"#,
    );
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "5h 42% left · week 80% left"
    );
    let saved = std::fs::read_to_string(home.path().join("claude-limits.json")).expect("limits");
    assert!(
        saved.contains("rate_limits")
            && !saved.contains("secret-session")
            && !saved.contains("/private")
    );
    assert!(run("not json").status.success());
}

#[test]
fn integrate_keeps_a_custom_status_line_and_removes_only_its_own() {
    let config = tempfile::tempdir().expect("config");
    let settings = config.path().join("settings.json");
    let integrate = |remove: bool| {
        let mut command = common::noyce(config.path());
        command
            .args(["integrate", "claude"])
            .env("CLAUDE_CONFIG_DIR", config.path());
        if remove {
            command.arg("--remove");
        }
        assert!(command.output().expect("integrate").status.success());
        serde_json::from_slice::<serde_json::Value>(&std::fs::read(&settings).expect("settings"))
            .expect("json")
    };
    let installed = integrate(false);
    assert!(
        installed["statusLine"]["command"]
            .as_str()
            .is_some_and(|command| command.ends_with(" statusline"))
    );
    assert!(integrate(true).get("statusLine").is_none());

    std::fs::write(
        &settings,
        r#"{"statusLine":{"type":"command","command":"my-line"}}"#,
    )
    .expect("custom");
    assert_eq!(integrate(false)["statusLine"]["command"], "my-line");
    assert_eq!(integrate(true)["statusLine"]["command"], "my-line");
}

/// Setting up again after Noyce moved replaces the entries that ran the old program, with no
/// duplicates, and keeps the person's own hooks.
#[test]
fn integrate_replaces_entries_of_a_noyce_that_moved() {
    let config = tempfile::tempdir().expect("config");
    let settings = config.path().join("settings.json");
    let old = "/mnt/c/Users/u/AppData/Local/Gnomcode/desktop/resources/bin/noyce.exe";
    let stale = serde_json::json!({
        "hooks": {
            "PreToolUse": [{"hooks": [
                {"type": "command", "command": old, "args": ["hook"], "timeout": 1},
                {"type": "command", "command": "mine.sh"}
            ]}],
            "PermissionRequest": [{"hooks": [{"type": "command", "command": old, "args": ["hook"]}]}],
            "Notification": [{"matcher": "permission_prompt", "hooks": [{"type": "command", "command": old, "args": ["hook"]}]}]
        },
        "statusLine": {"type": "command", "command": format!("\"{old}\" statusline --origin wsl:U")},
        "permissions": {"allow": ["mcp__gnomcode__gnomcode_browser"]}
    });
    std::fs::write(&settings, stale.to_string()).expect("stale");
    let output = common::noyce(config.path())
        .args(["integrate", "claude"])
        .env("CLAUDE_CONFIG_DIR", config.path())
        .env_remove("NOYCE_STATUS_ORIGIN")
        .env_remove("NOYCE_HOOK_EXE")
        .output()
        .expect("integrate");
    assert!(output.status.success());
    let after: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&settings).expect("settings")).expect("json");
    let text = after.to_string();
    assert!(!text.contains("Gnomcode/desktop"), "{text}");
    for event in ["PreToolUse", "PermissionRequest", "Notification"] {
        let ours = after["hooks"][event]
            .as_array()
            .expect("event")
            .iter()
            .flat_map(|group| group["hooks"].as_array().cloned().unwrap_or_default())
            .filter(|handler| handler["args"] == serde_json::json!(["hook"]))
            .count();
        assert_eq!(ours, 1, "{event}: {text}");
    }
    assert!(text.contains("mine.sh"));
    // Setting up again (never Noyce starting) carries Gnomcode-era tool choices over.
    assert_eq!(
        after["permissions"]["allow"],
        serde_json::json!([
            "mcp__gnomcode__gnomcode_browser",
            "mcp__noyce__noyce_browser"
        ])
    );
    assert!(
        after["statusLine"]["command"]
            .as_str()
            .is_some_and(|command| command.ends_with("\" statusline"))
    );
}

#[test]
fn doctor_headless_and_profile_bundle_export_import_smoke() {
    let root = tempfile::tempdir().expect("root");
    let src_db = root.path().join("src.db");
    let dst_db = root.path().join("dst.db");
    let bundle = root.path().join("default.noyce-profile");

    let doctor = common::noyce(root.path())
        .args(["doctor", "--headless", "--json"])
        .env("NOYCE_HOME", root.path())
        .env("NOYCE_HEADLESS", "1")
        .output()
        .expect("doctor headless");
    let parsed: serde_json::Value =
        serde_json::from_slice(&doctor.stdout).expect("doctor json output");
    let checks = parsed["checks"].as_array().expect("checks array");
    assert!(checks.iter().any(|c| c["id"] == "git_cli"));
    assert!(checks.iter().any(|c| c["id"] == "secret_store"));
    assert!(checks.iter().any(|c| c["id"] == "system_memory"));

    let exported = common::noyce(root.path())
        .args([
            "--db",
            &src_db.to_string_lossy(),
            "profile",
            "export",
            "--id",
            "default",
            "--out",
            &bundle.to_string_lossy(),
            "--passphrase",
            "cli-smoke-passphrase",
        ])
        .env("NOYCE_HEADLESS", "1")
        .env("NOYCE_HOME", root.path())
        .output()
        .expect("profile export");
    assert!(
        exported.status.success(),
        "{}",
        String::from_utf8_lossy(&exported.stderr)
    );
    assert!(bundle.is_file());

    let imported = common::noyce(root.path())
        .args([
            "--db",
            &dst_db.to_string_lossy(),
            "profile",
            "import",
            "--file",
            &bundle.to_string_lossy(),
            "--overwrite",
            "--passphrase",
            "cli-smoke-passphrase",
        ])
        .env("NOYCE_HEADLESS", "1")
        .env("NOYCE_HOME", root.path())
        .output()
        .expect("profile import");
    assert!(
        imported.status.success(),
        "{}",
        String::from_utf8_lossy(&imported.stderr)
    );
}

#[test]
fn integrate_tags_a_wsl_distro_and_keeps_the_first_backup() {
    let config = tempfile::tempdir().expect("config");
    let settings = config.path().join("settings.json");
    std::fs::write(&settings, r#"{"model":"mine"}"#).expect("original");
    let integrate = |origin: Option<&str>| {
        let mut command = common::noyce(config.path());
        command
            .args(["integrate", "claude"])
            .env("CLAUDE_CONFIG_DIR", config.path())
            .env_remove("NOYCE_STATUS_ORIGIN");
        if let Some(origin) = origin {
            command.env("NOYCE_STATUS_ORIGIN", origin);
        }
        command.output().expect("integrate")
    };
    assert!(integrate(None).status.success());
    // Setting up again from Settings upgrades the untagged line to this distro's own.
    assert!(integrate(Some("wsl:Ubuntu-24.04")).status.success());
    let installed: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&settings).expect("settings")).expect("json");
    assert!(
        installed["statusLine"]["command"]
            .as_str()
            .is_some_and(|command| command.ends_with(" statusline --origin wsl:Ubuntu-24.04")),
        "{installed}"
    );
    // The backup is still the person's own settings from before Noyce, not a later copy.
    let backup =
        std::fs::read_to_string(config.path().join("settings.json.noyce.bak")).expect("backup");
    assert_eq!(backup, r#"{"model":"mine"}"#);

    // A name that cannot be kept apart must fail, never fall back to the host's limits.
    let before = std::fs::read(&settings).expect("settings");
    let refused = integrate(Some("wsl:My Distro"));
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("My Distro"));
    assert_eq!(std::fs::read(&settings).expect("settings"), before);
}

#[test]
fn a_document_is_read_in_a_process_of_its_own() {
    let home = tempfile::tempdir().expect("home");
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/documents");
    let read = |file: &std::path::Path, picture: Option<&str>| {
        let mut noyce = common::noyce(home.path());
        noyce.arg("read-document").arg(file);
        noyce.args(picture.map(|it| format!("--entry={it}")));
        let out = noyce.output().expect("noyce");
        assert!(out.status.success(), "{out:?}");
        out.stdout
    };
    for name in ["brief.docx", "talk.pptx", "budget.xlsx", "lease.pdf"] {
        let words = read(&folder.join(name), None);
        assert!(words.starts_with(br#"{"Ok":"#), "{name}");
    }
    let picture = read(&folder.join("talk.pptx"), Some("ppt/media/image1.png"));
    assert!(picture.starts_with(b"\x89PNG"));
    // The daemon gets a sentence for the person, not a failure.
    let torn = home.path().join("a.pdf");
    std::fs::write(&torn, "%PDF-1.4 torn").expect("write");
    assert!(read(&torn, None).starts_with(br#"{"Err":"It is damaged"#));
}

/// A command of this system's shell that says `word` and ends with 7.
fn shell(word: &str) -> [String; 3] {
    let (shell, flag, and) = if cfg!(windows) {
        ("cmd", "/c", "&")
    } else {
        ("sh", "-c", ";")
    };
    [shell, flag, &format!("echo {word}{and} exit 7")].map(str::to_owned)
}

#[test]
fn a_heavy_command_simply_runs_when_noyce_is_closed() {
    let home = tempfile::tempdir().expect("home");
    let turn = |args: &[String]| {
        common::noyce(home.path())
            .env("NOYCE_HOME", home.path())
            .env_remove("NOYCE_TURN")
            .args(["turn", "--"])
            .args(args)
            .output()
            .expect("turn")
    };
    let started = std::time::Instant::now();
    let ran = turn(&shell("built"));
    assert_eq!(ran.status.code(), Some(7), "its own exit code");
    assert_eq!(String::from_utf8_lossy(&ran.stdout).trim(), "built");
    // What a crashed Noyce leaves behind names a port nobody listens on.
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|it| it.local_addr())
        .expect("port")
        .port();
    let info = serde_json::json!({"pid": 1, "port": port, "token": "t", "started_at": ""});
    std::fs::write(home.path().join("daemon.json"), info.to_string()).expect("info");
    assert_eq!(turn(&shell("built")).status.code(), Some(7));
    assert!(started.elapsed() < std::time::Duration::from_secs(8));
    assert_eq!(
        turn(&["no-such-command".to_owned()]).status.code(),
        Some(127)
    );
}

#[test]
fn a_heavy_command_waits_for_its_turn_and_gives_its_place_back() {
    use std::io::{Read as _, Write as _};
    let home = tempfile::tempdir().expect("home");
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listen");
    let port = listener.local_addr().expect("address").port();
    let info = serde_json::json!({"pid": 1, "port": port, "token": "t", "started_at": ""});
    std::fs::write(home.path().join("daemon.json"), info.to_string()).expect("info");
    let noyce = std::thread::spawn(move || {
        let mut asked = Vec::new();
        for stream in listener.incoming() {
            let mut stream = stream.expect("request");
            let mut raw = String::new();
            let mut buffer = [0_u8; 4096];
            let request: serde_json::Value = loop {
                let read = stream.read(&mut buffer).expect("read");
                raw.push_str(&String::from_utf8_lossy(&buffer[..read]));
                let body = raw.split_once("\r\n\r\n").map(|(_, body)| body);
                if let Some(request) = body.and_then(|it| serde_json::from_str(it).ok()) {
                    break request;
                }
                assert!(read > 0, "a whole request: {raw}");
            };
            let reply = if asked.is_empty() {
                serde_json::json!({"type": "turn", "go": false, "ahead": 1, "running": "cargo test"})
            } else {
                serde_json::json!({"type": "turn", "go": true})
            }
            .to_string();
            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", reply.len());
            stream.write_all((head + &reply).as_bytes()).expect("reply");
            let last = request["type"] == "turn_free";
            asked.push(request);
            if last {
                break;
            }
        }
        asked
    });
    let ran = common::noyce(home.path())
        .env("NOYCE_HOME", home.path())
        .env("NOYCE_HOST_SESSION_ID", "worker-1")
        .env_remove("NOYCE_TURN")
        .args(["turn", "--"])
        .args(shell("built"))
        .output()
        .expect("turn");
    assert_eq!(ran.status.code(), Some(7));
    let said = String::from_utf8_lossy(&ran.stderr).into_owned();
    assert!(
        said.contains("1 command is ahead. Running now: cargo test"),
        "{said}"
    );
    let asked = noyce.join().expect("requests");
    assert_eq!(asked[0]["type"], "turn_take");
    assert_eq!(asked[0]["chat"], "worker-1");
    assert!(asked.iter().all(|it| it["id"] == asked[0]["id"]));
}

/// The script a worker in WSL gets. Here `noyce` is a program of this system, not of Windows.
#[cfg(unix)]
#[test]
fn the_wsl_script_runs_the_command_with_and_without_noyce() {
    let home = tempfile::tempdir().expect("home");
    let noyce = common::noyce(home.path());
    let noyce = noyce.get_program().to_str().expect("path");
    for program in [noyce, "/no/such/noyce"] {
        let script =
            include_str!("../../daemon/src/turn.sh").replace("@NOYCE@", &format!("'{program}'"));
        let file = home.path().join("turn.sh");
        std::fs::write(&file, script).expect("script");
        // The isolated folders of `common::noyce`, for the `noyce` the script starts.
        let isolated = common::noyce(home.path());
        let mut command = std::process::Command::new("sh");
        for (key, value) in isolated.get_envs() {
            match value {
                Some(value) => command.env(key, value),
                None => command.env_remove(key),
            };
        }
        let ran = command
            .env("NOYCE_HOME", home.path())
            .env_remove("NOYCE_TURN")
            .arg(&file)
            .args(shell("built"))
            .output()
            .expect("script");
        assert_eq!(ran.status.code(), Some(7), "{program}: {ran:?}");
        assert_eq!(String::from_utf8_lossy(&ran.stdout).trim(), "built");
    }
}

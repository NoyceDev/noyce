use super::*;

const REPLY: &str = "me@example.org";

fn r(text: &str) -> String {
    redact(text, Some(REPLY))
}

#[test]
fn removes_known_token_shapes() {
    let anthropic = "sk-ant-api03-AbCdEfGhIjKlMnOpQrStUvWxYz0123456789_-abcdEFGH";
    let github = "ghp_1234567890abcdefghijklmnopqrstuvwxyzAB";
    let pat = "github_pat_11ABCDEFG0abcdefghijkl_mnopqrstuvwxyz0123456789";
    // Built at runtime so secret scanners do not mistake the sample for a real token.
    let slack = &["xoxb", "1234567890", "abcdefghijklmnopqrstuv"].join("-");
    let out = r(&format!(
        "key {anthropic} and {github} and {pat} and {slack} end"
    ));
    for secret in [anthropic, github, pat, slack] {
        assert!(!out.contains(secret), "{out}");
    }
    assert!(out.starts_with("key [redacted] and [redacted]"));
    assert!(out.ends_with("end"));
}

#[test]
fn removes_bearer_and_authorization_headers() {
    let out = r(
        "GET /v1 HTTP/1.1\nAuthorization: Bearer abc.def-ghi_123\nAccept: json\nhdr Bearer zzzzzz1234 done",
    );
    assert!(!out.contains("abc.def-ghi_123"));
    assert!(!out.contains("zzzzzz1234"));
    assert!(out.contains("Authorization: [redacted]\nAccept: json"));
    assert!(out.contains("Bearer [redacted] done"));
}

#[test]
fn removes_jwts() {
    let jwt = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxMjM0NTY3ODkwIiwibmFtZSI6IkpvaG4ifQ.SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV_adQssw5c";
    let out = r(&format!("session {jwt}."));
    assert!(!out.contains("eyJ"));
    assert!(out.ends_with("[redacted]."));
}

#[test]
fn removes_json_and_kv_secrets() {
    let out = r(
        r#"{"access_token":"ya29.a0AfH6SMBx","refresh_token": "1//0gAbCdEf","user":"kept","expires_in":3600}"#,
    );
    assert!(!out.contains("ya29"));
    assert!(!out.contains("1//0g"));
    assert!(out.contains(r#""access_token":"[redacted]""#));
    assert!(out.contains(r#""user":"kept""#));
    assert!(out.contains(r#""expires_in":3600"#));

    let out = r("api_key = hunter2hunter2 password: 'p@ss word' x-api-key=abc123 next=1");
    assert!(!out.contains("hunter2"));
    assert!(!out.contains("p@ss"));
    assert!(!out.contains("abc123"));
    assert!(out.contains("next=1"));
}

#[test]
fn keeps_plain_values_and_null_tokens() {
    let out = r(r#"{"token":null,"notes":"nothing secret here"}"#);
    assert_eq!(out, r#"{"token":null,"notes":"nothing secret here"}"#);
}

#[test]
fn removes_url_credentials() {
    let out = r("clone https://oauth2:glsecretvalue@gitlab.example.com/a/b.git ok");
    assert!(!out.contains("glsecretvalue"));
    assert!(out.contains("https://[redacted]@gitlab.example.com/a/b.git"));
}

#[test]
fn keeps_only_the_reply_email() {
    let out = r("from me@example.org and Other.Person+x@corp.example.com, also ME@Example.org.");
    assert!(out.contains("me@example.org"));
    assert!(out.contains("ME@Example.org"));
    assert!(!out.contains("corp.example.com"));
    assert!(out.contains("[email],"));
    assert_eq!(redact("a@b.co", None), "[email]");
    // Handles that are not addresses stay.
    assert_eq!(r("@scope/package and 5 @ 3"), "@scope/package and 5 @ 3");
}

#[test]
fn removes_home_directory_user_names() {
    // A name that is not this machine's own user. The real home folder is replaced with `~`
    // before the `C:\Users\NAME\` rule runs, so hard-coding a name that happens to be the user
    // running the tests would assert the wrong shape on that machine only.
    let home = noyce_platform::user_home_dir();
    let own = home
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let other = if own.eq_ignore_ascii_case("Dana") {
        "Jordan"
    } else {
        "Dana"
    };
    let out = r(&format!(
        "/home/alice/proj/a.rs C:\\Users\\{other}\\AppData\\x /Users/sam/code /mnt/c/Users/{other}/Documents {{\"p\":\"C:\\\\Users\\\\{other}\\\\x\"}}",
    ));
    assert!(!out.to_lowercase().contains(&other.to_lowercase()), "{out}");
    assert!(!out.contains("sam") && !out.contains("alice"), "{out}");
    assert!(out.contains("/home/[user]/proj/a.rs"), "{out}");
    assert!(out.contains("C:\\Users\\[user]\\AppData"), "{out}");
    assert!(out.contains("/mnt/c/Users/[user]/Documents"), "{out}");
    assert!(
        out.contains("{\"p\":\"C:\\\\Users\\\\[user]\\\\x\"}"),
        "{out}"
    );
}

#[test]
fn removes_the_real_home_folder_whatever_it_is_called() {
    let home = noyce_platform::user_home_dir();
    let home = home.to_string_lossy();
    if home.len() <= 3 || home == "." {
        return;
    }
    let out = r(&format!("opened {home}/notes.txt just now"));
    assert!(!out.contains(home.as_ref()), "{out}");
    assert!(
        out.contains("~/notes.txt") || out.contains("[user]"),
        "{out}"
    );
}

#[test]
fn redaction_is_idempotent_and_leaves_ordinary_text() {
    let line = "2026-12-05T10:00:00Z INFO daemon started on 127.0.0.1:41738 commit 3f2a9c1b7d5e4a60918273645f1e2d3c4b5a6978";
    assert_eq!(r(line), line);
    let noisy = "token: abc123456789 Authorization: Bearer xyz987654321";
    assert_eq!(r(&r(noisy)), r(noisy));
}

#[test]
fn log_files_are_tailed_and_redacted() {
    let dir = tempfile::tempdir().expect("dir");
    std::fs::write(
        dir.path().join("daemon.log"),
        "start\nAuthorization: Bearer secretsecret1\nuser other@corp.io\n",
    )
    .expect("write");
    std::fs::write(dir.path().join("notes.md"), "ignored").expect("write");
    let (text, files) = collect_logs(dir.path(), Some(REPLY));
    assert_eq!(files, 1);
    assert!(text.contains("===== daemon.log ====="));
    assert!(
        !text.contains("secretsecret1") && !text.contains("corp.io") && !text.contains("ignored")
    );
    let (empty, none) = collect_logs(&dir.path().join("missing"), None);
    assert_eq!(none, 0);
    assert!(empty.contains("No Noyce log files"));
}

#[test]
fn the_daemons_own_lines_come_first_and_chromium_noise_is_left_out() {
    let dir = tempfile::tempdir().expect("dir");
    let mut daemon = String::new();
    for i in 0..3 {
        daemon.push_str(&format!(
            "[12345:6789:1217/024838.123:ERROR:cache_util_win.cc(20)] Unable to move the cache: Access is denied. (0x5)\n2026-12-17T21:48:3{i}Z  WARN noyce_daemon: daemon line {i}\n"
        ));
    }
    std::fs::write(dir.path().join("daemon.log"), &daemon).expect("write");
    // A newer, large file of another kind must not push the daemon's lines out.
    std::fs::write(dir.path().join("discord.log"), "x\n".repeat(400 * 1024)).expect("write");
    // The desktop app's own log sits in the same folder and is sent too.
    std::fs::write(
        dir.path().join("desktop.log"),
        "2026-12-17T21:48:40Z renderer stopped responding; reloading\n",
    )
    .expect("write");
    let (text, files) = collect_logs(dir.path(), None);
    assert_eq!(files, 3);
    let desktop_at = text
        .find("===== desktop.log =====")
        .expect("desktop section");
    assert!(
        desktop_at
            < text
                .find("===== discord.log =====")
                .expect("discord section")
    );
    assert!(text.contains("renderer stopped responding"), "{text}");
    let daemon_at = text.find("===== daemon.log =====").expect("daemon section");
    assert!(
        daemon_at
            < text
                .find("===== discord.log =====")
                .expect("discord section")
    );
    for i in 0..3 {
        assert!(text.contains(&format!("daemon line {i}")), "{text}");
    }
    assert!(!text.contains("Unable to move the cache"));
    assert!(text.contains("[3 lines of Chromium cache messages were left out.]"));
    assert!(text.contains("[Older lines were left out"));
    assert!(text.len() <= MAX_ATTACHMENT_BYTES + 128);
}

#[test]
fn keep_tail_cuts_on_a_line_and_says_so() {
    let text = "aaaa\nbbbb\ncccc\n";
    let out = keep_tail(text, 8);
    assert!(out.starts_with("[Older lines were left out"));
    assert!(out.ends_with("cccc\n") && !out.contains("aaaa"));
    assert_eq!(keep_tail(text, 100), text);
}

fn input(kind: &str, description: &str) -> ReportInput {
    ReportInput {
        kind: kind.to_owned(),
        description: description.to_owned(),
        email: None,
        logs: None,
        device_details: None,
    }
}

#[test]
fn payload_validation_has_recoverable_messages() {
    assert_eq!(build_payload(input("oops", "x")).unwrap_err().code, "kind");
    assert_eq!(
        build_payload(input("bug", "   ")).unwrap_err().code,
        "description"
    );
    let long = "x".repeat(MAX_DESCRIPTION_CHARS + 1);
    assert_eq!(
        build_payload(input("bug", &long)).unwrap_err().code,
        "description_too_long"
    );
    let mut bad = input("bug", "x");
    bad.email = Some("not an email".into());
    assert_eq!(build_payload(bad).unwrap_err().code, "email");
    let mut huge = input("bug", "x");
    huge.logs = Some("a".repeat(MAX_ATTACHMENT_BYTES * 2 + 1));
    assert_eq!(build_payload(huge).unwrap_err().status, 413);
}

#[test]
fn payload_sends_only_what_was_opted_in_and_redacts_again() {
    let plain = build_payload(input("feedback", "  Love it  ")).expect("payload");
    let json = serde_json::to_value(&plain).expect("json");
    assert_eq!(json["description"], "Love it");
    assert_eq!(json["app_version"], env!("CARGO_PKG_VERSION"));
    assert!(
        json.get("logs").is_none()
            && json.get("device_details").is_none()
            && json.get("email").is_none()
    );

    let mut full = input("bug", "Crash with token: sk-ant-api03-ABCDEFGHIJKLMNOP");
    full.email = Some(REPLY.into());
    full.logs =
        Some("Authorization: Bearer leakedleaked1 by other@corp.io and me@example.org".into());
    full.device_details = Some("ok".into());
    let sent = build_payload(full).expect("payload");
    assert!(!sent.description.contains("sk-ant"));
    let logs = sent.logs.expect("logs");
    assert!(!logs.contains("leakedleaked1") && !logs.contains("corp.io") && logs.contains(REPLY));
    assert_eq!(sent.device_details.as_deref(), Some("ok"));
}

async fn fake_site(
    status: StatusCodeLike,
    body: Value,
) -> (String, tokio::sync::oneshot::Receiver<Value>) {
    use axum::{Router, extract::Json as J, routing::post};
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx = std::sync::Arc::new(std::sync::Mutex::new(Some(tx)));
    let app = Router::new().route(
        "/api/report",
        post(move |J(got): J<Value>| {
            let tx = tx.clone();
            let body = body.clone();
            async move {
                if let Some(tx) = tx.lock().expect("lock").take() {
                    let _ = tx.send(got);
                }
                (
                    axum::http::StatusCode::from_u16(status).expect("status"),
                    J(body),
                )
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let url = format!("http://{}/api/report", listener.local_addr().expect("addr"));
    tokio::spawn(async move { axum::serve(listener, app).await.expect("serve") });
    (url, rx)
}
type StatusCodeLike = u16;

#[tokio::test]
async fn send_report_posts_the_payload_and_reports_success_only_when_accepted() {
    let (url, rx) = fake_site(200, json!({"ok": true, "confirmation_sent": true})).await;
    let mut i = input("bug", "It broke");
    i.email = Some(REPLY.into());
    let payload = build_payload(i).expect("payload");
    let ok = send_report(&url, &payload).await.expect("sent");
    assert_eq!(ok["confirmation_sent"], true);
    let got = rx.await.expect("received");
    assert_eq!(got["description"], "It broke");
    assert_eq!(got["email"], REPLY);
}

#[tokio::test]
async fn send_report_never_fakes_success() {
    let payload = build_payload(input("bug", "x")).expect("payload");
    let (url, _rx) = fake_site(503, json!({"error": "not configured"})).await;
    let err = send_report(&url, &payload).await.unwrap_err();
    assert!(err.message.contains("your text is kept"), "{}", err.message);
    let (url, _rx) = fake_site(429, json!({"error": "slow down"})).await;
    assert!(
        send_report(&url, &payload)
            .await
            .unwrap_err()
            .message
            .contains("Wait a few minutes")
    );
    // A 200 without ok:true is not a success.
    let (url, _rx) = fake_site(200, json!({})).await;
    assert!(send_report(&url, &payload).await.is_err());
    // Nothing is listening.
    let err = send_report("http://127.0.0.1:9/api/report", &payload)
        .await
        .unwrap_err();
    assert_eq!(err.code, "unreachable");
    assert!(err.message.starts_with("Couldn't reach noyce.dev."));
}

#[test]
fn the_real_home_folder_never_survives() {
    let home = noyce_platform::user_home_dir()
        .to_string_lossy()
        .into_owned();
    if home.len() > 3 && home != "." {
        let out = r(&format!("opened {home}/work/file.txt"));
        assert!(!out.contains(&home), "{out}");
        assert!(out.contains("~/work/file.txt"), "{out}");
    }
}

#[test]
fn device_details_list_agents_and_strip_secrets() {
    let agents = vec![
        crate::doctor::AgentCliStatus {
            agent: "claude".into(),
            detected: true,
            binary: None,
            version: Some("2.1.0 (Claude Code)".into()),
            error: None,
            problem: None,
        },
        crate::doctor::AgentCliStatus {
            agent: "codex".into(),
            detected: false,
            binary: None,
            version: None,
            error: None,
            problem: None,
        },
    ];
    let settings = json!({"notify_quota_warning": true, "api_key": "sk-ant-api03-ZZZZZZZZZZZZZZZZ", "owner": "x@corp.io"});
    let text = device_details(&agents, &settings, None);
    assert!(
        text.contains("Noyce version:")
            && text.contains("Operating system:")
            && text.contains("Architecture:")
    );
    assert!(text.contains("claude: 2.1.0 (Claude Code)") && text.contains("codex: not installed"));
    assert!(text.contains("\"notify_quota_warning\": true"));
    assert!(!text.contains("sk-ant") && !text.contains("corp.io"));
}

async fn call(
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> (axum::http::StatusCode, Value) {
    use tower::ServiceExt as _;
    let app = crate::api::build_router(crate::api::AppState {
        db: std::sync::Arc::new(tokio::sync::Mutex::new(
            noyce_store::Database::open_in_memory().expect("db"),
        )),
        bearer_token: "secret".to_owned(),
        orchestrator: None,
        remote: std::sync::Arc::new(crate::remote::RemoteManager::new()),
    });
    let mut req = axum::http::Request::builder()
        .method(method)
        .uri(uri)
        .header("Host", "127.0.0.1:41738");
    if let Some(t) = token {
        req = req.header("Authorization", format!("Bearer {t}"));
    }
    let req = match body {
        Some(b) => req
            .header("Content-Type", "application/json")
            .body(axum::body::Body::from(b.to_string())),
        None => req.body(axum::body::Body::empty()),
    }
    .expect("request");
    let response = app.oneshot(req).await.expect("response");
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body");
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[test]
fn a_screen_error_is_logged_as_places_only() {
    let line = |body: Value| {
        serde_json::from_value::<ScreenError>(body)
            .ok()
            .and_then(|error| error.line())
    };
    assert_eq!(
        line(
            json!({"where":"message","kind":"TypeError","react":31,"at":["app.js:12:3456","app.js:1:2"]})
        )
        .as_deref(),
        Some(
            "message could not be drawn: TypeError (React error 31) at app.js:12:3456 < app.js:1:2"
        )
    );
    // Words, wherever they are put, are refused: they could be from a chat.
    for body in [
        json!({"where":"message","kind":"TypeError","message":"my secret plan"}),
        json!({"where":"my secret plan","kind":"TypeError"}),
        json!({"where":"view","kind":"my secret plan"}),
        json!({"where":"view","kind":"TypeError","at":["my secret plan"]}),
        json!({"where":"view","kind":"TypeError","at":["my secret.js:1:2"]}),
        json!({"where":"view","kind":"TypeError","at":["app.js:1:2 my secret plan"]}),
    ] {
        assert_eq!(line(body.clone()), None, "{body}");
    }
}

#[tokio::test]
async fn screen_errors_are_taken_with_the_token_only() {
    let uri = "/api/v1/support/screen-error";
    let body = || Some(json!({"where":"view","kind":"TypeError","at":["app.js:1:2"]}));
    let (status, _) = call("POST", uri, None, body()).await;
    assert_eq!(status, axum::http::StatusCode::UNAUTHORIZED);
    let (status, reply) = call("POST", uri, Some("secret"), body()).await;
    assert_eq!(status, axum::http::StatusCode::OK);
    assert_eq!(reply["ok"], true);
    let (status, _) = call(
        "POST",
        uri,
        Some("secret"),
        Some(json!({"where":"view","kind":"a b"})),
    )
    .await;
    assert_eq!(status, axum::http::StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn support_endpoints_require_the_bearer_token() {
    let (status, _) = call("GET", "/api/v1/support/diagnostics", None, None).await;
    assert_eq!(status, axum::http::StatusCode::UNAUTHORIZED);
    let (status, _) = call("GET", "/api/v1/support/diagnostics", Some("wrong"), None).await;
    assert_eq!(status, axum::http::StatusCode::UNAUTHORIZED);
    let (status, _) = call(
        "POST",
        "/api/v1/support/report",
        None,
        Some(json!({"kind":"bug","description":"x"})),
    )
    .await;
    assert_eq!(status, axum::http::StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn report_endpoint_rejects_bad_input_before_sending_anything() {
    let (status, body) = call(
        "POST",
        "/api/v1/support/report",
        Some("secret"),
        Some(json!({"kind":"bug","description":"  "})),
    )
    .await;
    assert_eq!(status, axum::http::StatusCode::BAD_REQUEST);
    assert_eq!(body["code"], "description");
    assert!(
        body["error"]
            .as_str()
            .expect("message")
            .contains("send again")
    );
}

#[tokio::test]
async fn diagnostics_returns_redacted_logs_and_device_details() {
    let dir = tempfile::tempdir().expect("dir");
    std::fs::write(
        dir.path().join("daemon.log"),
        "ok\n{\"access_token\":\"abcdef123456\"} other@corp.io me@example.org\n",
    )
    .expect("write");
    let body = diagnostics(
        &noyce_core::UserSettings::default(),
        dir.path(),
        Some(REPLY),
    )
    .await;
    assert_eq!(body["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(body["log_files"], 1);
    let logs = body["logs"].as_str().expect("logs");
    assert!(!logs.contains("abcdef123456") && !logs.contains("corp.io") && logs.contains(REPLY));
    let device = body["device_details"].as_str().expect("device details");
    assert!(device.contains("Operating system:") && device.contains("Settings (secrets removed):"));
}

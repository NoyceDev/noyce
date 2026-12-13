use super::*;
use std::collections::HashMap;

/// The token tests share process-wide state (the in-memory token), so they run one at a time.
static LOCK: Mutex<()> = Mutex::const_new(());

/// A token-shaped value built from parts, so no token-like string sits in the source.
fn fake_token() -> String {
    ["fake", "oat", "token", "for", "tests", "only", "wxyz"].join("_")
}

#[derive(Default)]
struct MemoryStore {
    values: std::sync::Mutex<HashMap<&'static str, String>>,
    broken: bool,
}

impl SecretStore for MemoryStore {
    fn load(&self) -> Result<Option<String>, ()> {
        if self.broken {
            return Err(());
        }
        Ok(self.values.lock().unwrap().get(SECRET_NAME).cloned())
    }
    fn save(&self, token: &str) -> Result<(), ()> {
        if self.broken {
            return Err(());
        }
        self.values
            .lock()
            .unwrap()
            .insert(SECRET_NAME, token.to_owned());
        Ok(())
    }
    fn delete(&self) -> Result<(), ()> {
        self.values.lock().unwrap().remove(SECRET_NAME);
        Ok(())
    }
}

fn fresh() -> (Mutex<Database>, Store) {
    set_saved(None);
    pty_token::set(None);
    (
        Mutex::new(Database::open_in_memory().expect("database")),
        Arc::new(MemoryStore::default()),
    )
}

fn assert_no_token(value: &Value, token: &str) {
    let text = serde_json::to_string(value).unwrap();
    assert!(!text.contains(token), "token leaked into a response");
}

async fn raw_pref(db: &Mutex<Database>) -> String {
    db.lock()
        .await
        .conn_query_pref(PREF_KEY)
        .unwrap()
        .unwrap_or_default()
}

#[tokio::test]
async fn saving_keeps_the_token_out_of_responses_and_the_database() {
    let _guard = LOCK.lock().await;
    let (db, store) = fresh();
    let token = fake_token();
    let saved = save(
        &db,
        &store,
        SaveRequest {
            token: Some(format!("  {token}\n")),
            enabled: None,
        },
    )
    .await
    .expect("save");
    assert_no_token(&saved, &token);
    assert_eq!(saved["configured"], true);
    assert_eq!(saved["hint"], "wxyz");
    assert_eq!(saved["enabled"], !cfg!(target_os = "macos"));
    // Trimmed and kept only in the secret store.
    assert_eq!(store.load().unwrap().as_deref(), Some(token.as_str()));
    let pref = raw_pref(&db).await;
    assert!(
        !pref.contains(&token) && !pref.contains("wxyz"),
        "the database holds only flags"
    );
    let got = get_view(&db, &store).await.expect("get");
    assert_no_token(&got, &token);
    assert_eq!(got["hint"], "wxyz");
    // Debug output of the saved state carries no token either.
    let prefs = load_prefs(&*db.lock().await).unwrap();
    assert!(!format!("{prefs:?}").contains(&token));
    remove(&db, &store).await.unwrap();
}

#[tokio::test]
async fn enabled_and_failing_decide_whether_launches_get_it() {
    let _guard = LOCK.lock().await;
    let (db, store) = fresh();
    let token = fake_token();
    save(
        &db,
        &store,
        SaveRequest {
            token: Some(token.clone()),
            enabled: Some(true),
        },
    )
    .await
    .unwrap();
    assert!(pty_token::active());
    if std::env::var(pty_token::ENV).is_err() {
        assert_eq!(
            pty_token::for_headless("claude").as_deref(),
            Some(token.as_str())
        );
        assert_eq!(pty_token::for_headless("codex"), None);
    }
    let off = save(
        &db,
        &store,
        SaveRequest {
            token: None,
            enabled: Some(false),
        },
    )
    .await
    .unwrap();
    assert_eq!(off["in_use"], false);
    assert!(!pty_token::active());
    assert_eq!(pty_token::for_headless("claude"), None);

    save(
        &db,
        &store,
        SaveRequest {
            token: None,
            enabled: Some(true),
        },
    )
    .await
    .unwrap();
    assert!(pty_token::active());
    mark_failing(&db).await;
    assert!(!pty_token::active(), "a failing token is not handed out");
    let view = get_view(&db, &store).await.unwrap();
    assert_eq!(view["failing"]["reason"], FAILING_REASON);
    assert!(view["failing"]["at"].is_string());
    // Saving a new token clears the failure.
    save(
        &db,
        &store,
        SaveRequest {
            token: Some(token.clone()),
            enabled: None,
        },
    )
    .await
    .unwrap();
    assert!(pty_token::active());
    let removed = remove(&db, &store).await.unwrap();
    assert_eq!(removed["configured"], false);
    assert!(!pty_token::active());
    assert_eq!(store.load().unwrap(), None);
}

#[tokio::test]
async fn bad_input_and_a_broken_store_explain_how_to_recover() {
    let _guard = LOCK.lock().await;
    let (db, _) = fresh();
    let broken: Store = Arc::new(MemoryStore {
        broken: true,
        ..MemoryStore::default()
    });
    let (status, Json(body)) = save(
        &db,
        &broken,
        SaveRequest {
            token: Some(fake_token()),
            enabled: None,
        },
    )
    .await
    .unwrap_err();
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(body["message"].as_str().unwrap().contains("try again"));
    assert_no_token(&body, &fake_token());

    let (status, _) = save(
        &db,
        &broken,
        SaveRequest {
            token: None,
            enabled: Some(true),
        },
    )
    .await
    .unwrap_err();
    assert_eq!(status, StatusCode::BAD_REQUEST, "nothing saved to turn on");

    assert!(validate("").unwrap_err().contains("claude setup-token"));
    assert!(
        validate("abc def ghi jkl mno pqr")
            .unwrap_err()
            .contains("one line")
    );
    assert!(validate("short").unwrap_err().contains("too short"));
    let api_key = format!("{}-{}", ["sk", "ant", "api03"].join("-"), "x".repeat(40));
    assert!(validate(&api_key).unwrap_err().contains("API key"));
    assert_eq!(validate(&fake_token()).unwrap(), fake_token());
}

#[test]
fn the_fallback_retries_exactly_once() {
    // First refusal of a token run: one retry.
    assert!(retry_due("claude-code", true, false, true));
    // Already started again: never a second time.
    assert!(!retry_due("claude-code", true, true, true));
    // Runs without the token, other agents and runs Claude did not refuse are left alone.
    assert!(!retry_due("claude-code", false, false, true));
    assert!(!retry_due("codex", true, false, true));
    assert!(!retry_due("claude-code", true, false, false));
}

#[test]
fn a_failed_run_after_the_fallback_says_what_happened() {
    use crate::automation_runs::{AutomationRun, RunStatus, with_token_note};
    let mut run: AutomationRun = serde_json::from_value(json!({
        "id": "r1", "source": "job", "source_id": "j", "event_key": "e", "name": "n",
        "repo": "/tmp", "agent": "claude-code", "prompt": "p", "budget_usd": null,
        "session_id": "s1", "approval_id": null, "status": "failed",
        "created_at": "2026-12-05T00:00:00Z", "updated_at": "2026-12-05T00:00:00Z",
        "error": "Agent process stopped.", "saw_busy": false
    }))
    .unwrap();
    // Without the fallback the error is left as it is.
    assert_eq!(
        with_token_note(run.clone()).error.as_deref(),
        Some("Agent process stopped.")
    );
    run.token_fallback = true;
    assert_eq!(run.status, RunStatus::Failed);
    let error = with_token_note(run.clone()).error.unwrap();
    assert!(error.starts_with(RUN_FALLBACK) && error.ends_with("Agent process stopped."));
    // Noted once only.
    let again = with_token_note(with_token_note(run));
    assert_eq!(again.error.unwrap().matches(RUN_FALLBACK).count(), 1);
}

#[cfg(unix)]
mod fake_cli {
    use super::*;
    use std::os::unix::fs::PermissionsExt as _;

    /// A stand-in `claude` in a fresh scratch folder; it never touches a real install.
    fn script(dir: &std::path::Path, body: &str) -> std::path::PathBuf {
        let path = dir.join("claude");
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    async fn run(body: &str, limit: Duration) -> TestResult {
        let dir = tempfile::tempdir().unwrap();
        let path = script(dir.path(), body);
        run_test(std::process::Command::new(path), &fake_token(), limit).await
    }

    #[tokio::test]
    async fn works_with_only_the_token_in_a_scratch_home() {
        let real_home = std::env::var("HOME").unwrap_or_default();
        // The script answers OK only if it got the token, a scratch HOME and Claude folder,
        // and none of the credentials that would win over the token.
        let body = format!(
            r#"[ "$CLAUDE_CODE_OAUTH_TOKEN" = "{token}" ] || exit 3
[ "$HOME" != "{real_home}" ] || exit 4
case "$CLAUDE_CONFIG_DIR" in "$HOME"/*) ;; *) exit 5;; esac
[ -z "$ANTHROPIC_API_KEY$ANTHROPIC_AUTH_TOKEN" ] || exit 6
echo '{{"type":"result","is_error":false,"result":"OK"}}'"#,
            token = fake_token()
        );
        let result = run(&body, Duration::from_secs(20)).await;
        assert_eq!(result.outcome, Outcome::Works, "{}", result.message);
        assert!(result.ok);
    }

    #[tokio::test]
    async fn a_401_reads_as_rejected() {
        let result = run(
            r#"echo '{"type":"result","is_error":true,"result":"API Error: 401 {\"type\":\"error\",\"error\":{\"type\":\"authentication_error\",\"message\":\"Invalid bearer token\"}}"}'
exit 1"#,
            Duration::from_secs(20),
        )
        .await;
        assert_eq!(result.outcome, Outcome::Rejected);
        assert_eq!(result.message, REJECTED);
    }

    #[tokio::test]
    async fn other_errors_keep_their_message_without_the_token() {
        let result = run(
            r#"echo "network unreachable while using $CLAUDE_CODE_OAUTH_TOKEN" >&2
exit 1"#,
            Duration::from_secs(20),
        )
        .await;
        assert_eq!(result.outcome, Outcome::Error);
        assert!(result.message.contains("network unreachable"));
        assert!(
            !result.message.contains(&fake_token()),
            "the token is redacted"
        );
        assert!(result.message.contains("try again"));
    }

    #[tokio::test]
    async fn a_hung_cli_times_out() {
        let result = run("sleep 30", Duration::from_millis(500)).await;
        assert_eq!(result.outcome, Outcome::Error);
        assert!(result.message.contains("did not answer"));
    }

    #[tokio::test]
    async fn a_missing_cli_reads_as_not_installed() {
        let dir = tempfile::tempdir().unwrap();
        let result = run_test(
            std::process::Command::new(dir.path().join("no-such-claude")),
            &fake_token(),
            Duration::from_secs(5),
        )
        .await;
        assert_eq!(result.outcome, Outcome::NotInstalled);
        assert!(result.message.contains("not installed"));
    }

    #[tokio::test]
    async fn testing_the_saved_token_records_the_result_and_clears_a_failure() {
        let _guard = LOCK.lock().await;
        let (db, store) = fresh();
        save(
            &db,
            &store,
            SaveRequest {
                token: Some(fake_token()),
                enabled: Some(true),
            },
        )
        .await
        .unwrap();
        mark_failing(&db).await;
        let dir = tempfile::tempdir().unwrap();
        let path = script(
            dir.path(),
            r#"echo '{"type":"result","is_error":false,"result":"OK"}'"#,
        );
        let out = test(&db, &store, TestRequest::default(), || {
            std::process::Command::new(&path)
        })
        .await
        .unwrap();
        assert_no_token(&out, &fake_token());
        assert_eq!(out["result"]["outcome"], "works");
        assert_eq!(out["last_test"]["ok"], true);
        assert!(out["failing"].is_null());
        assert!(pty_token::active());
        remove(&db, &store).await.unwrap();
    }
}

#[tokio::test]
async fn each_wsl_distro_keeps_its_own_token_apart_from_this_computers() {
    let _lock = LOCK.lock().await;
    let (db, host_store) = fresh();
    let ubuntu = Scope::wsl("Ubuntu-22.04").expect("valid distro");
    let debian = Scope::wsl("Debian").expect("valid distro");
    assert_eq!(Scope::wsl("-bad name"), None);
    assert_ne!(ubuntu.secret_name(), Scope::Host.secret_name());
    assert_ne!(ubuntu.secret_name(), debian.secret_name());
    let ubuntu_store: Store = Arc::new(MemoryStore::default());
    let host_token = fake_token();
    let distro_token = ["fake", "ubuntu", "token", "for", "tests", "only", "uuuu"].join("_");
    save(
        &db,
        &host_store,
        SaveRequest {
            token: Some(host_token.clone()),
            enabled: Some(true),
        },
    )
    .await
    .expect("host save");
    let view = save_in(
        &db,
        &ubuntu_store,
        &ubuntu,
        SaveRequest {
            token: Some(distro_token.clone()),
            enabled: Some(true),
        },
    )
    .await
    .expect("distro save");
    assert_no_token(&view, &distro_token);
    assert_eq!(view["hint"], "uuuu");
    // Separate settings rows, separate in-memory tokens, separate launch slots.
    assert_eq!(saved_in(&Scope::Host).as_deref(), Some(host_token.as_str()));
    assert_eq!(saved_in(&ubuntu).as_deref(), Some(distro_token.as_str()));
    assert_eq!(saved_in(&debian), None);
    assert_eq!(
        pty_token::distro_token("Ubuntu-22.04").as_deref(),
        Some(distro_token.as_str())
    );
    assert_eq!(
        pty_token::distro_token("Debian"),
        None,
        "the host token never reaches a distro"
    );
    let empty: Store = Arc::new(MemoryStore::default());
    let debian_view = get_view_in(&db, &empty, &debian).await.expect("debian");
    assert_eq!(debian_view["configured"], false);
    // Removing the distro token leaves this computer's alone.
    remove_in(&db, &ubuntu_store, &ubuntu)
        .await
        .expect("remove");
    assert_eq!(pty_token::distro_token("Ubuntu-22.04"), None);
    assert_eq!(saved_in(&Scope::Host).as_deref(), Some(host_token.as_str()));
    remove(&db, &host_store).await.expect("remove host");
}

#[tokio::test]
async fn distro_token_failure_marks_only_that_distro_failing() {
    let _lock = LOCK.lock().await;
    let (db, host_store) = fresh();
    let ubuntu_store: Store = Arc::new(MemoryStore::default());
    let ubuntu = Scope::wsl("Ubuntu-22.04").expect("valid distro");
    let host_token = fake_token();
    let distro_token = ["fake", "ubuntu", "token", "for", "tests", "only", "uuuu"].join("_");
    save(
        &db,
        &host_store,
        SaveRequest {
            token: Some(host_token),
            enabled: Some(true),
        },
    )
    .await
    .expect("host save");
    save_in(
        &db,
        &ubuntu_store,
        &ubuntu,
        SaveRequest {
            token: Some(distro_token),
            enabled: Some(true),
        },
    )
    .await
    .expect("distro save");
    mark_failing_in(&db, &ubuntu).await;
    assert_eq!(pty_token::distro_token("Ubuntu-22.04"), None);
    assert!(pty_token::active(), "host token stays active");
    let ubuntu_view = get_view_in(&db, &ubuntu_store, &ubuntu)
        .await
        .expect("ubuntu view");
    assert!(ubuntu_view["failing"].is_object());
    let host_view = get_view(&db, &host_store).await.expect("host view");
    assert!(host_view["failing"].is_null());
    remove_in(&db, &ubuntu_store, &ubuntu)
        .await
        .expect("remove ubuntu");
    remove(&db, &host_store).await.expect("remove host");
}

#[test]
fn a_launch_scope_never_falls_back_to_the_host_for_a_distro_launch() {
    let repo = std::path::Path::new("/tmp");
    assert_eq!(
        launch_scope(None, Some("Ubuntu-22.04"), repo),
        Some(Scope::wsl("Ubuntu-22.04").unwrap())
    );
    // A launch that recorded a distro or profile the scope rejects has no scope: never the host's.
    assert_eq!(launch_scope(None, Some("bad name; rm -rf"), repo), None);
    assert_eq!(launch_scope(None, Some(""), repo), None);
    assert_eq!(launch_scope(Some("INVALID!!"), None, repo), None);
    // A host launch is scoped by where its folder lives.
    assert_eq!(launch_scope(None, None, repo), Some(Scope::Host));
    assert_eq!(
        launch_scope(Some("work"), Some("Ubuntu-22.04"), repo),
        Scope::for_profile("work", Some("Ubuntu-22.04"))
    );
}

#[test]
fn secret_names_stay_within_keystore_character_and_length_rules() {
    let valid_secret_name = |s: &str| {
        !s.is_empty()
            && s.len() <= 64
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    };
    let max_profile = "abcdefghijklmnopqrstuvwxyz12";
    assert_eq!(max_profile.len(), 28);
    for scope in [
        Scope::Host,
        Scope::wsl("Debian").unwrap(),
        Scope::wsl("Ubuntu-22.04").unwrap(),
        Scope::for_profile(max_profile, None).unwrap(),
        Scope::for_profile(max_profile, Some("Ubuntu-22.04")).unwrap(),
        Scope::for_profile(max_profile, Some("VeryLongCustomDistroName.v1.2.3.4")).unwrap(),
    ] {
        let name = scope.secret_name();
        assert!(valid_secret_name(&name), "invalid secret name {name:?}");
    }
    assert_ne!(
        Scope::wsl("Ubuntu-22.04").unwrap().secret_name(),
        Scope::for_profile("work", Some("Ubuntu-22.04"))
            .unwrap()
            .secret_name()
    );
}

#[tokio::test]
async fn a_refused_distro_launch_with_a_rejected_name_leaves_the_host_prefs_untouched() {
    let _lock = LOCK.lock().await;
    let (db, host_store) = fresh();
    save(
        &db,
        &host_store,
        SaveRequest {
            token: Some(fake_token()),
            enabled: Some(true),
        },
    )
    .await
    .expect("host save");
    mark_failing_for_launch(
        &db,
        None,
        Some("bad name; rm -rf"),
        std::path::Path::new("/tmp"),
    )
    .await;
    assert!(pty_token::active(), "host token stays active");
    let view = get_view(&db, &host_store).await.expect("host view");
    assert!(view["failing"].is_null());
    // The same call for a valid distro marks that distro only.
    mark_failing_for_launch(
        &db,
        None,
        Some("Ubuntu-22.04"),
        std::path::Path::new("/tmp"),
    )
    .await;
    let host_view = get_view(&db, &host_store).await.expect("host view");
    assert!(host_view["failing"].is_null());
    assert!(pty_token::active());
    remove(&db, &host_store).await.expect("remove host");
}

#[tokio::test]
async fn profile_tokens_are_isolated_from_default_and_between_environments() {
    let _lock = LOCK.lock().await;
    let (db, host_store) = fresh();
    pty_token::clear_profile("work");
    let work_host = Scope::for_profile("work", None).expect("work host");
    let work_wsl = Scope::for_profile("work", Some("Ubuntu-22.04")).expect("work wsl");
    let work_host_store: Store = Arc::new(MemoryStore::default());
    let work_wsl_store: Store = Arc::new(MemoryStore::default());

    let host_tok = fake_token();
    let work_host_tok = ["fake", "work", "host", "token", "1234"].join("_");
    let work_wsl_tok = ["fake", "work", "wsl", "token", "5678"].join("_");

    save(
        &db,
        &host_store,
        SaveRequest {
            token: Some(host_tok),
            enabled: Some(true),
        },
    )
    .await
    .expect("default save");
    let wh_view = save_in(
        &db,
        &work_host_store,
        &work_host,
        SaveRequest {
            token: Some(work_host_tok.clone()),
            enabled: Some(true),
        },
    )
    .await
    .expect("work host save");
    assert_eq!(wh_view["profile_id"], "work");
    assert_no_token(&wh_view, &work_host_tok);
    save_in(
        &db,
        &work_wsl_store,
        &work_wsl,
        SaveRequest {
            token: Some(work_wsl_tok.clone()),
            enabled: Some(true),
        },
    )
    .await
    .expect("work wsl save");

    assert_eq!(
        pty_token::profile_token("work", None).as_deref(),
        Some(work_host_tok.as_str())
    );
    assert_eq!(
        pty_token::profile_token("work", Some("Ubuntu-22.04")).as_deref(),
        Some(work_wsl_tok.as_str())
    );
    assert_eq!(pty_token::profile_token("work", Some("Debian")), None);
    assert_eq!(pty_token::profile_token("personal", None), None);

    // Refused WSL token in "work" marks only (work, Ubuntu-22.04) failing, leaving (work, Host)
    // and default host active, and skip_next_launch allows normal-sign-in fallback.
    mark_failing_for_launch(
        &db,
        Some("work"),
        Some("Ubuntu-22.04"),
        std::path::Path::new("/tmp"),
    )
    .await;
    assert_eq!(pty_token::profile_token("work", Some("Ubuntu-22.04")), None);
    assert_eq!(
        pty_token::profile_token("work", None).as_deref(),
        Some(work_host_tok.as_str())
    );
    assert!(pty_token::active());
    let wsl_view = get_view_in(&db, &work_wsl_store, &work_wsl)
        .await
        .expect("work wsl view");
    assert_eq!(wsl_view["failing"]["reason"], FAILING_REASON);
    let host_view = get_view(&db, &host_store).await.expect("default host view");
    assert!(host_view["failing"].is_null());

    // Simulate one fallback retry without token when (work, Host) token is refused.
    let work_env = vec![(
        noyce_core::profiles::PROFILE_ENV_VAR.to_owned(),
        "work".to_owned(),
    )];
    if std::env::var(pty_token::ENV).is_err() {
        assert_eq!(
            pty_token::for_launch("s-work-1", "claude-code", &work_env, None).as_deref(),
            Some(work_host_tok.as_str())
        );
        assert!(retry_due(
            "claude-code",
            pty_token::launched_with("s-work-1"),
            false,
            true
        ));
        pty_token::skip_next_launch("s-work-1");
        assert_eq!(
            pty_token::for_launch("s-work-1", "claude-code", &work_env, None),
            None
        );
    }

    remove_in(&db, &work_wsl_store, &work_wsl)
        .await
        .expect("remove work wsl");
    remove_in(&db, &work_host_store, &work_host)
        .await
        .expect("remove work host");
    remove(&db, &host_store).await.expect("remove default");
}

#[tokio::test]
async fn a_headless_failure_marks_the_scope_it_ran_in() {
    let _lock = LOCK.lock().await;
    let (db, host_store) = fresh();
    save(
        &db,
        &host_store,
        SaveRequest {
            token: Some(fake_token()),
            enabled: Some(true),
        },
    )
    .await
    .expect("host save");
    let ubuntu = Scope::wsl("Ubuntu-22.04").expect("valid distro");
    report_failure_in(&db, ubuntu).await;
    assert!(
        pty_token::active(),
        "a distro failure leaves the host token"
    );
    let view = get_view(&db, &host_store).await.expect("host view");
    assert!(view["failing"].is_null());
    report_failure_in(&db, Scope::Host).await;
    assert!(!pty_token::active());
    let view = get_view(&db, &host_store).await.expect("host view");
    assert!(view["failing"].is_object());
    remove(&db, &host_store).await.expect("remove host");
}

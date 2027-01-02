use super::*;
use axum::{
    Router,
    extract::Json as AxJson,
    routing::{get, post},
};
use std::sync::atomic::{AtomicUsize, Ordering};

/// Each sign-in gets its own state, as from the real service: tests run in parallel and share
/// the pending sign-ins, so a fixed state let one test finish another's sign-in.
static NEXT_STATE: AtomicUsize = AtomicUsize::new(0);

/// The state the fake service put in an authorize URL.
fn state_of(url: &str) -> String {
    url.split("state=").nth(1).unwrap_or_default().to_owned()
}

/// Each test uses its own profile id: the in-memory secret store is shared between tests.
fn profile(name: &str) -> String {
    format!("conn-{name}")
}

struct Fake {
    endpoints: Endpoints,
    refreshes: Arc<AtomicUsize>,
    revokes: Arc<AtomicUsize>,
}

/// A fake sign-in service and provider APIs on one local port.
/// `refresh` answers: "ok" (rotates), "keep" (no new refresh token), "grant" (invalid_grant),
/// "down" (500).
async fn fake(refresh: &'static str) -> Fake {
    let refreshes = Arc::new(AtomicUsize::new(0));
    let revokes = Arc::new(AtomicUsize::new(0));
    let (r, v) = (Arc::clone(&refreshes), Arc::clone(&revokes));
    let app = Router::new()
        .route(
            "/api/oauth/{p}/begin",
            post(|AxJson(body): AxJson<Value>| async move {
                assert_eq!(body["challenge"].as_str().map(str::len), Some(43));
                let state = format!("signed-state-{}", NEXT_STATE.fetch_add(1, Ordering::SeqCst));
                AxJson(json!({"v":1,"authorize_url":format!("https://provider.example/authorize?state={state}"),"state":state,"expires_at":0}))
            }),
        )
        .route(
            "/api/oauth/{p}/token",
            post(|AxJson(body): AxJson<Value>| async move {
                assert!(body["state"].as_str().is_some_and(|s| s.starts_with("signed-state-")));
                assert_eq!(body["code"], "the-code");
                assert!(body["verifier"].as_str().is_some_and(|v| v.len() == 43));
                AxJson(json!({"v":1,"access_token":"access-1","refresh_token":"refresh-1","expires_in":3600,"scope":"read write","token_type":"bearer",
                    "accessible_resources":[{"id":"cloud-1","url":"https://acme.atlassian.net","name":"acme"}]}))
            }),
        )
        .route(
            "/api/oauth/{p}/refresh",
            post(move |AxJson(body): AxJson<Value>| {
                let r = Arc::clone(&r);
                async move {
                    r.fetch_add(1, Ordering::SeqCst);
                    assert_eq!(body["refresh_token"], "refresh-1");
                    match refresh {
                        "ok" => (StatusCode::OK, AxJson(json!({"v":1,"access_token":"access-2","refresh_token":"refresh-2","expires_in":3600}))),
                        "keep" => (StatusCode::OK, AxJson(json!({"v":1,"access_token":"access-2","expires_in":3600}))),
                        "grant" => (StatusCode::BAD_REQUEST, AxJson(json!({"v":1,"error":"invalid_grant","error_description":"Refresh token revoked"}))),
                        _ => (StatusCode::INTERNAL_SERVER_ERROR, AxJson(json!({"v":1,"error":"upstream_error"}))),
                    }
                }
            }),
        )
        .route(
            "/api/oauth/{p}/revoke",
            post(move |Path(p): Path<String>| {
                let v = Arc::clone(&v);
                async move {
                    v.fetch_add(1, Ordering::SeqCst);
                    if p == "jira" {
                        (StatusCode::NOT_IMPLEMENTED, AxJson(json!({"v":1,"error":"revoke_not_supported"})))
                    } else {
                        (StatusCode::OK, AxJson(json!({"v":1,"revoked":true})))
                    }
                }
            }),
        )
        .route(
            "/github/user",
            get(|headers: HeaderMap| async move {
                assert_eq!(headers.get("authorization").and_then(|h| h.to_str().ok()), Some("Bearer access-1"));
                AxJson(json!({"id": 42, "login": "octo", "name": "Octo Cat"}))
            }),
        )
        .route(
            "/atlassian/ex/jira/{cloud}/rest/api/3/myself",
            get(|Path(cloud): Path<String>| async move {
                assert_eq!(cloud, "cloud-1");
                AxJson(json!({"accountId": "acc-1", "displayName": "Ada", "emailAddress": "ada@example.com"}))
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let base = format!("http://{}", listener.local_addr().expect("addr"));
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    Fake {
        endpoints: Endpoints {
            broker: base.clone(),
            github_api: format!("{base}/github"),
            gitlab_api: format!("{base}/gitlab"),
            linear_api: format!("{base}/linear"),
            atlassian_api: format!("{base}/atlassian"),
            bitbucket_api: format!("{base}/bitbucket"),
        },
        refreshes,
        revokes,
    }
}

fn test_profile(id: &str) -> noyce_core::profiles::Profile {
    let mut profile = noyce_core::profiles::Profile::default_personal("2026-12-16T00:00:00Z");
    profile.id = id.to_owned();
    profile.name = id.to_owned();
    profile.is_default = false;
    profile
}

async fn db_with_profile(id: &str) -> Arc<Mutex<Database>> {
    let db = Database::open_in_memory().expect("db");
    db.save_profile(&test_profile(id)).expect("profile");
    db.set_active_profile_id(id).expect("activate");
    Arc::new(Mutex::new(db))
}

async fn sign_in(
    db: &Arc<Mutex<Database>>,
    provider: Provider,
    fake: &Fake,
) -> (StatusCode, String) {
    sign_in_with_state(db, provider, fake).await.0
}

/// Signs in and also returns the state the sign-in used, for tests that replay it.
async fn sign_in_with_state(
    db: &Arc<Mutex<Database>>,
    provider: Provider,
    fake: &Fake,
) -> ((StatusCode, String), String) {
    let (_, url) = start(db, provider, 41738, &fake.endpoints)
        .await
        .expect("start");
    assert!(url.starts_with("https://provider.example/"));
    let state = state_of(&url);
    let params = HashMap::from([
        ("code".to_owned(), "the-code".to_owned()),
        ("state".to_owned(), state.clone()),
    ]);
    (finish(db, provider, &params, &fake.endpoints).await, state)
}

#[test]
fn pkce_and_base64url_match_the_rfc_examples() {
    // RFC 7636 appendix B.
    assert_eq!(
        pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
        "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
    );
    assert_eq!(b64url(b""), "");
    assert_eq!(b64url(b"f"), "Zg");
    assert_eq!(b64url(b"fo"), "Zm8");
    assert_eq!(b64url(b"foo"), "Zm9v");
    assert_eq!(b64url(&[0xfb, 0xff]), "-_8");
    assert_eq!(random_b64(32).expect("random").len(), 43);
}

#[tokio::test]
async fn signing_in_saves_tokens_in_the_keychain_and_a_record_without_secrets() {
    let id = profile("github-sign-in");
    let db = db_with_profile(&id).await;
    let fake = fake("ok").await;
    let ((status, html), state) = sign_in_with_state(&db, Provider::Github, &fake).await;
    assert_eq!(status, StatusCode::OK, "{html}");
    assert!(html.contains("Connected as octo"));
    let record = connection(&*db.lock().await, &id, Provider::Github).expect("record");
    assert_eq!(record.account.login, "octo");
    assert_eq!(record.account.id, "42");
    assert_eq!(record.scopes, ["read", "write"]);
    assert_eq!(record.status, "ok");
    let raw = db
        .lock()
        .await
        .get_profile_pref(&id, PREF_SCOPE)
        .expect("pref")
        .expect("saved");
    assert!(
        !raw.contains("access-1") && !raw.contains("refresh-1"),
        "{raw}"
    );
    let tokens = load_tokens(&id, Provider::Github)
        .expect("load")
        .expect("tokens");
    assert_eq!(tokens.access, "access-1");
    assert_eq!(tokens.refresh.as_deref(), Some("refresh-1"));
    // The link is single use.
    let params = HashMap::from([
        ("code".to_owned(), "the-code".to_owned()),
        ("state".to_owned(), state),
    ]);
    let (again, page) = finish(&db, Provider::Github, &params, &fake.endpoints).await;
    assert_eq!(again, StatusCode::BAD_REQUEST);
    assert!(page.contains("no longer valid"));
}

#[tokio::test]
async fn a_wrong_state_or_a_cancelled_sign_in_saves_nothing() {
    let id = profile("bad-state");
    let db = db_with_profile(&id).await;
    let fake = fake("ok").await;
    let (flow, url) = start(&db, Provider::Github, 41738, &fake.endpoints)
        .await
        .expect("start");
    let state = state_of(&url);
    let forged = HashMap::from([
        ("code".to_owned(), "the-code".to_owned()),
        ("state".to_owned(), "someone-elses-state".to_owned()),
    ]);
    let (status, _) = finish(&db, Provider::Github, &forged, &fake.endpoints).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // The same state for another provider is refused too.
    let other = HashMap::from([
        ("code".to_owned(), "the-code".to_owned()),
        ("state".to_owned(), state.clone()),
    ]);
    let (status, _) = finish(&db, Provider::Gitlab, &other, &fake.endpoints).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(flow_status(&flow), Some(FlowStatus::Pending));
    let cancelled = HashMap::from([
        ("error".to_owned(), "access_denied".to_owned()),
        ("state".to_owned(), state),
    ]);
    let (_, page) = finish(&db, Provider::Github, &cancelled, &fake.endpoints).await;
    assert!(page.contains("You cancelled the GitHub sign-in"));
    assert!(matches!(flow_status(&flow), Some(FlowStatus::Failed(m)) if m.contains("cancelled")));
    assert!(connection(&*db.lock().await, &id, Provider::Github).is_none());
    assert!(load_tokens(&id, Provider::Github).expect("load").is_none());
}

#[tokio::test]
async fn jira_keeps_its_cloud_site_and_reads_the_account_there() {
    let id = profile("jira");
    let db = db_with_profile(&id).await;
    let fake = fake("ok").await;
    let (status, html) = sign_in(&db, Provider::Jira, &fake).await;
    assert_eq!(status, StatusCode::OK, "{html}");
    let record = connection(&*db.lock().await, &id, Provider::Jira).expect("record");
    let site = record.site.expect("site");
    assert_eq!(site.cloud_id, "cloud-1");
    assert_eq!(site.url, "https://acme.atlassian.net");
    assert_eq!(record.account.login, "ada@example.com");
    // Jira cannot revoke: signing out still removes everything here and says what to do.
    let note = disconnect(&db, &id, Provider::Jira, &fake.endpoints)
        .await
        .expect("sign out");
    assert!(note.is_some_and(|n| n.contains("connected apps")));
    assert!(connection(&*db.lock().await, &id, Provider::Jira).is_none());
    assert!(load_tokens(&id, Provider::Jira).expect("load").is_none());
}

async fn expiring(db: &Arc<Mutex<Database>>, id: &str, seconds: i64) {
    let mut tokens = load_tokens(id, Provider::Github)
        .expect("load")
        .expect("tokens");
    tokens.expires_at = Some(chrono::Utc::now().timestamp() + seconds);
    save_tokens(id, Provider::Github, &tokens).expect("save");
    let _ = db;
}

#[tokio::test]
async fn a_token_about_to_expire_is_renewed_once_and_rotated() {
    let id = profile("refresh-ok");
    let db = db_with_profile(&id).await;
    let fake = fake("ok").await;
    sign_in(&db, Provider::Github, &fake).await;
    // Fresh token: no renewal.
    let bearer = access_token_with(&db, &id, Provider::Github, &fake.endpoints)
        .await
        .expect("token")
        .expect("connected");
    assert_eq!(bearer.token, "access-1");
    assert_eq!(fake.refreshes.load(Ordering::SeqCst), 0);
    expiring(&db, &id, 30).await;
    // Two callers at once renew once (the rotated refresh token would fail a second time).
    let (a, b) = tokio::join!(
        access_token_with(&db, &id, Provider::Github, &fake.endpoints),
        access_token_with(&db, &id, Provider::Github, &fake.endpoints)
    );
    assert_eq!(a.expect("a").expect("a").token, "access-2");
    assert_eq!(b.expect("b").expect("b").token, "access-2");
    assert_eq!(fake.refreshes.load(Ordering::SeqCst), 1);
    let tokens = load_tokens(&id, Provider::Github)
        .expect("load")
        .expect("tokens");
    assert_eq!(tokens.refresh.as_deref(), Some("refresh-2"));
}

#[tokio::test]
async fn a_renewal_without_a_new_refresh_token_keeps_the_old_one() {
    let id = profile("refresh-keep");
    let db = db_with_profile(&id).await;
    let fake = fake("keep").await;
    sign_in(&db, Provider::Github, &fake).await;
    expiring(&db, &id, 30).await;
    let bearer = access_token_with(&db, &id, Provider::Github, &fake.endpoints)
        .await
        .expect("token")
        .expect("connected");
    assert_eq!(bearer.token, "access-2");
    let tokens = load_tokens(&id, Provider::Github)
        .expect("load")
        .expect("tokens");
    assert_eq!(tokens.refresh.as_deref(), Some("refresh-1"));
}

#[tokio::test]
async fn a_revoked_sign_in_asks_the_person_to_sign_in_again() {
    let id = profile("refresh-grant");
    let db = db_with_profile(&id).await;
    let fake = fake("grant").await;
    sign_in(&db, Provider::Github, &fake).await;
    expiring(&db, &id, 30).await;
    let error = access_token_with(&db, &id, Provider::Github, &fake.endpoints)
        .await
        .expect_err("needs sign in");
    assert!(
        matches!(&error, ConnError::NeedsSignIn(m) if m.contains("Sign in to GitHub again")),
        "{error}"
    );
    let record = connection(&*db.lock().await, &id, Provider::Github).expect("record");
    assert_eq!(record.status, "needs_sign_in");
    // It does not keep asking the provider.
    let _ = access_token_with(&db, &id, Provider::Github, &fake.endpoints).await;
    assert_eq!(fake.refreshes.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_service_outage_keeps_a_still_valid_token_and_reports_an_expired_one() {
    let id = profile("refresh-down");
    let db = db_with_profile(&id).await;
    let fake = fake("down").await;
    sign_in(&db, Provider::Github, &fake).await;
    expiring(&db, &id, 60).await;
    let bearer = access_token_with(&db, &id, Provider::Github, &fake.endpoints)
        .await
        .expect("still valid")
        .expect("connected");
    assert_eq!(bearer.token, "access-1");
    expiring(&db, &id, -10).await;
    let error = access_token_with(&db, &id, Provider::Github, &fake.endpoints)
        .await
        .expect_err("expired");
    assert!(matches!(error, ConnError::Unavailable(_)));
}

#[tokio::test]
async fn signing_out_revokes_and_removes_the_connection() {
    let id = profile("sign-out");
    let db = db_with_profile(&id).await;
    let fake = fake("ok").await;
    sign_in(&db, Provider::Github, &fake).await;
    let note = disconnect(&db, &id, Provider::Github, &fake.endpoints)
        .await
        .expect("sign out");
    assert_eq!(note, None);
    assert_eq!(fake.revokes.load(Ordering::SeqCst), 1);
    assert!(connection(&*db.lock().await, &id, Provider::Github).is_none());
    assert!(
        access_token_with(&db, &id, Provider::Github, &fake.endpoints)
            .await
            .expect("no error")
            .is_none()
    );
}

#[tokio::test]
async fn connections_belong_to_their_profile() {
    let work = profile("work");
    let db = db_with_profile(&work).await;
    let fake = fake("ok").await;
    sign_in(&db, Provider::Github, &fake).await;
    let other = profile("personal");
    {
        let guard = db.lock().await;
        guard.save_profile(&test_profile(&other)).expect("profile");
    }
    assert!(
        access_token_with(&db, &other, Provider::Github, &fake.endpoints)
            .await
            .expect("no error")
            .is_none()
    );
    assert!(
        access_token_with(&db, &work, Provider::Github, &fake.endpoints)
            .await
            .expect("token")
            .is_some()
    );
}

#[tokio::test]
async fn the_background_renewal_renews_tokens_that_expire_soon() {
    let id = profile("background");
    let db = db_with_profile(&id).await;
    let fake = fake("ok").await;
    sign_in(&db, Provider::Github, &fake).await;
    // An hour left: nothing to do.
    refresh_due(&db, &fake.endpoints, 600).await;
    assert_eq!(fake.refreshes.load(Ordering::SeqCst), 0);
    // Record and token both say five minutes left.
    expiring(&db, &id, 300).await;
    {
        let guard = db.lock().await;
        update_record(&guard, &id, Provider::Github, |r| {
            r.expires_at = Some(chrono::Utc::now().timestamp() + 300);
        })
        .expect("record");
    }
    refresh_due(&db, &fake.endpoints, 600).await;
    assert_eq!(fake.refreshes.load(Ordering::SeqCst), 1);
    assert_eq!(
        current_token(&id, Provider::Github).as_deref(),
        Some("access-2")
    );
}

#[tokio::test]
async fn a_renewal_the_service_keeps_refusing_is_not_asked_for_at_every_look() {
    let id = profile("refresh-refused");
    let db = db_with_profile(&id).await;
    let fake = fake("down").await;
    sign_in(&db, Provider::Github, &fake).await;
    // Record and token both say five minutes left.
    expiring(&db, &id, 300).await;
    {
        let guard = db.lock().await;
        update_record(&guard, &id, Provider::Github, |r| {
            r.expires_at = Some(chrono::Utc::now().timestamp() + 300);
        })
        .expect("record");
    }
    // The background renewal looks every minute, and the sign-in is used meanwhile.
    for _ in 0..5 {
        refresh_due(&db, &fake.endpoints, 600).await;
        let bearer = access_token_with(&db, &id, Provider::Github, &fake.endpoints)
            .await
            .expect("still valid")
            .expect("connected");
        assert_eq!(bearer.token, "access-1");
    }
    assert_eq!(fake.refreshes.load(Ordering::SeqCst), 1);
    // Once it has run out every use is told why, and still nobody asks the service.
    expiring(&db, &id, -10).await;
    for _ in 0..3 {
        let error = access_token_with(&db, &id, Provider::Github, &fake.endpoints)
            .await
            .expect_err("expired");
        assert!(
            matches!(&error, ConnError::Unavailable(m) if m.contains("waits 1 minute before it asks again")),
            "{error}"
        );
    }
    refresh_due(&db, &fake.endpoints, 600).await;
    assert_eq!(fake.refreshes.load(Ordering::SeqCst), 1);
    let record = connection(&*db.lock().await, &id, Provider::Github).expect("record");
    assert_eq!(record.status, "error");
    // Settings shows what the service said, not a wait that is soon out of date.
    assert_eq!(
        record.last_error.as_deref(),
        Some("GitHub sign-in failed (upstream_error, HTTP 500). Try again.")
    );
}

#[test]
fn a_refused_renewal_waits_longer_each_time_until_it_works() {
    const MINUTE: Duration = Duration::from_secs(60);
    let refused = || {
        Err(BrokerError::Rejected {
            code: "upstream_rate_limited".to_owned(),
            message: "GitHub is limiting sign-ins right now.".to_owned(),
        })
    };
    let key = renewal_key("p", Provider::Github, "refresh-1");
    let mut failed = FailedRenewals::default();
    let start = Instant::now();
    let mut at = start;
    let mut waits = Vec::new();
    for _ in 0..9 {
        assert!(failed.waits(key, at).is_none(), "due after the wait");
        failed.ended(key, Provider::Github, &refused(), at);
        let wait = failed.waits(key, at).expect("waits").left;
        assert!(
            failed
                .waits(key, at + wait - Duration::from_secs(1))
                .is_some()
        );
        waits.push(wait.as_secs() / 60);
        at += wait;
    }
    assert_eq!(waits, [1, 2, 4, 8, 16, 32, 60, 60, 60]);
    let told = failed.waits(key, at - 4 * MINUTE).expect("waits");
    assert_eq!(
        told.message(Provider::Github),
        "Renewing the GitHub sign-in failed, so Noyce waits 4 minutes before it asks again. The answer was: GitHub is limiting sign-ins right now."
    );
    // Another sign-in, and this one signed in again, are asked for at once.
    for other in [
        renewal_key("p", Provider::Gitlab, "refresh-1"),
        renewal_key("q", Provider::Github, "refresh-1"),
        renewal_key("p", Provider::Github, "refresh-2"),
    ] {
        assert!(failed.waits(other, start).is_none());
    }
    // A renewal that works starts over, and so does a sign-in the provider no longer accepts.
    failed.ended(key, Provider::Github, &Ok(json!({})), at);
    assert!(failed.waits(key, at).is_none());
    failed.ended(key, Provider::Github, &refused(), at);
    assert_eq!(failed.waits(key, at).expect("waits").left, MINUTE);
    let gone = Err(BrokerError::Rejected {
        code: "invalid_grant".to_owned(),
        message: String::new(),
    });
    failed.ended(key, Provider::Github, &gone, at);
    assert!(failed.waits(key, at).is_none());

    // The look every minute on a day the service refuses: a few requests, not 1,440.
    let mut day = FailedRenewals::default();
    let mut posts = 0;
    for minute in 0..24 * 60 {
        let now = start + minute * MINUTE;
        if day.waits(key, now).is_none() {
            day.ended(key, Provider::Github, &refused(), now);
            posts += 1;
        }
    }
    assert_eq!(posts, 29);
}

#[test]
fn a_renewal_that_did_not_reach_the_service_waits_a_minute_and_no_longer() {
    const MINUTE: Duration = Duration::from_secs(60);
    let offline = || Err(BrokerError::Unreachable("no route".to_owned()));
    let key = renewal_key("p", Provider::Github, "refresh-1");
    let mut failed = FailedRenewals::default();
    let mut at = Instant::now();
    // A laptop that was offline for hours is asked for again a minute after it is back.
    for _ in 0..200 {
        assert!(failed.waits(key, at).is_none());
        failed.ended(key, Provider::Github, &offline(), at);
        assert_eq!(failed.waits(key, at).expect("waits").left, MINUTE);
        at += MINUTE;
    }
    // It does not shorten the wait the service itself asked for by refusing.
    let refused = Err(BrokerError::Rejected {
        code: "upstream_error".to_owned(),
        message: String::new(),
    });
    let limited = renewal_key("p", Provider::Github, "refresh-2");
    for _ in 0..3 {
        failed.ended(limited, Provider::Github, &refused, at);
    }
    failed.ended(limited, Provider::Github, &offline(), at);
    assert_eq!(failed.waits(limited, at).expect("waits").left, 4 * MINUTE);
    // What was not asked for again in hours was replaced, and is forgotten.
    let other = renewal_key("p", Provider::Gitlab, "refresh-9");
    failed.ended(other, Provider::Gitlab, &offline(), at + 3 * 60 * MINUTE);
    assert_eq!(failed.0.len(), 1);
}

#[test]
fn oauth_credentials_are_told_apart_from_pasted_tokens() {
    assert_eq!(split_oauth("oauth:abc"), Some("abc"));
    assert_eq!(split_oauth("oauth:"), None);
    assert_eq!(split_oauth("glpat-123"), None);
}

#[test]
fn the_finish_page_escapes_what_the_provider_sent() {
    let html = page("Not signed in", "<script>alert(1)</script>");
    assert!(!html.contains("<script>"));
    assert!(html.contains("&lt;script&gt;"));
}

/// Opening Settings lists connections from what is saved here and contacts no service (only the
/// update check is automatic). Sign in is offered until the sign-in service, asked when the person
/// presses it, says a provider is not set up there.
#[tokio::test]
async fn settings_lists_connections_without_asking_the_sign_in_service() {
    let hits = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&hits);
    let set_up = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let now_set_up = Arc::clone(&set_up);
    let app = Router::new().route(
        "/api/oauth/{p}/begin",
        post(move || {
            let (counted, set_up) = (Arc::clone(&counted), Arc::clone(&now_set_up));
            async move {
                counted.fetch_add(1, Ordering::SeqCst);
                if set_up.load(Ordering::SeqCst) {
                    (StatusCode::OK, AxJson(json!({"v":1,"authorize_url":"https://bitbucket.example/authorize?state=s-1","state":"s-1","expires_at":0})))
                } else {
                    (StatusCode::NOT_IMPLEMENTED, AxJson(json!({"v":1,"error":"not_configured"})))
                }
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let broker = format!("http://{}", listener.local_addr().expect("addr"));
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let endpoints = Endpoints {
        broker,
        ..fake("ok").await.endpoints
    };
    let offered = |provider: &str| {
        listing(&BTreeMap::new())
            .into_iter()
            .find(|item| item["provider"] == provider)
            .map(|item| item["sign_in_available"].clone())
    };
    assert_eq!(offered("bitbucket"), Some(json!(true)));
    assert_eq!(hits.load(Ordering::SeqCst), 0, "listing asks no service");
    let db = db_with_profile(&profile("not-set-up")).await;
    let refused = start(&db, Provider::Bitbucket, 41738, &endpoints)
        .await
        .expect_err("not set up");
    assert!(refused.contains("not set up"), "{refused}");
    assert_eq!(offered("bitbucket"), Some(json!(false)));
    assert_eq!(offered("github"), Some(json!(true)));
    // Set up later: the next press works and Settings offers it again.
    set_up.store(true, Ordering::SeqCst);
    start(&db, Provider::Bitbucket, 41738, &endpoints)
        .await
        .expect("start");
    assert_eq!(offered("bitbucket"), Some(json!(true)));
    assert_eq!(hits.load(Ordering::SeqCst), 2, "one call per press");
}

use super::*;

#[tokio::test]
async fn native_consent_grants_all_account_devices_across_desktops_and_survives_restart() {
    // Run in a child so no test can redirect another test's real NOYCE_HOME.
    if std::env::var_os("NOYCE_ACCOUNT_DEVICE_TEST").is_none() {
        let home = tempfile::tempdir().expect("home");
        let result=std::process::Command::new(std::env::current_exe().expect("test executable"))
            .args(["account_devices::tests::native_consent_grants_all_account_devices_across_desktops_and_survives_restart","--exact","--nocapture"])
            .env("NOYCE_HOME",home.path()).env("NOYCE_ACCOUNT_DEVICE_TEST","1").output().expect("child");
        assert!(
            result.status.success(),
            "{}{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        return;
    }
    let owner = "10000000-0000-0000-0000-000000000001";
    let devices = AccountDevices::default();
    let request = Request {
        id: "a".repeat(32),
        public_key: "b".repeat(64),
        name: "Phone browser".into(),
        revoked: false,
        offer: None,
        state: String::new(),
        last_connected_at: None,
        vouch: None,
        vouched: None,
    };
    let mut first = load_state(owner).await.expect("first desktop");
    first.remote_enabled = true;
    assert!(
        !first.admit(&request),
        "existing links must not silently gain account-wide access"
    );
    devices
        .enable_account_access(owner)
        .await
        .expect("confirm native account access once");
    devices
        .snapshot_desktop_id("20000000-0000-0000-0000-000000000002")
        .await
        .expect("metadata for another account");
    assert_eq!(
        devices.state.lock().await.owner,
        owner,
        "snapshot publication must not replace the Remote owner or skip room revocation"
    );
    first = load_state(owner).await.expect("consent survives restart");
    first.remote_enabled = true;
    assert!(
        first.admit(&request),
        "signed-in phone connects without per-desktop approval"
    );
    save_state(&first).await.expect("save connection");
    let mut second = State {
        owner: owner.into(),
        desktop: "2".repeat(32),
        account_access: true,
        remote_enabled: true,
        ..State::default()
    };
    assert!(
        second.admit(&request),
        "the same signed-in phone also connects to another consented native app"
    );
    let second_phone = Request {
        id: "c".repeat(32),
        public_key: "d".repeat(64),
        ..request.clone()
    };
    assert!(
        first.admit(&second_phone),
        "another signed-in device needs no separate approval either"
    );
    first.remote_enabled = false;
    assert!(
        !first.admit(&second_phone),
        "account-side revocation blocks all clients"
    );
    let other = load_state("20000000-0000-0000-0000-000000000002")
        .await
        .expect("other account");
    assert!(!other.account_access);
    assert!(other.approved.is_empty());
    // Execute the real publication path after a restart against a revoked directory row.
    let writes = Arc::new(Mutex::new(Vec::<(String, String, Value)>::new()));
    let capture = writes.clone();
    let app = axum::Router::new().fallback(axum::routing::any(
        move |request: axum::extract::Request| {
            let capture = capture.clone();
            async move {
                let method = request.method().to_string();
                let prefer = request
                    .headers()
                    .get("prefer")
                    .and_then(|value| value.to_str().ok())
                    .unwrap_or_default()
                    .to_owned();
                let bytes = axum::body::to_bytes(request.into_body(), 4096)
                    .await
                    .expect("body");
                let value = serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null);
                capture.lock().await.push((method.clone(), prefer, value));
                axum::Json(if method == "GET" {
                    json!([{"remote_enabled":false}])
                } else {
                    json!({})
                })
            }
        },
    ));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("cloud fixture");
    let address = listener.local_addr().expect("address");
    let server = tokio::spawn(async move {
        axum::serve(listener, app).await.expect("serve");
    });
    let restored = Arc::new(AccountDevices::default());
    let auth = CloudAuth {
        user_id: owner.into(),
        access_token: "synthetic".into(),
        public_key: "synthetic".into(),
        base_url: format!("http://{address}"),
    };
    let db = Arc::new(Mutex::new(Database::open_in_memory().expect("database")));
    for _ in 0..2 {
        restored
            .poll(&reqwest::Client::new(), &auth, db.clone())
            .await
            .expect("poll revoked host");
    }
    assert_eq!(restored.view().await["remote_enabled"], false);
    for (method, prefer, payload) in writes.lock().await.iter() {
        if method == "POST" {
            assert!(
                prefer.contains("ignore-duplicates"),
                "registration must not overwrite a revoked native app"
            );
        }
        if method == "PATCH" {
            assert!(
                payload.get("remote_enabled").is_none(),
                "heartbeat must not re-enable account access after restart"
            );
        }
    }
    restored
        .set_account_access(&reqwest::Client::new(), &auth, true)
        .await
        .expect("explicit native confirmation may enable again");
    assert_eq!(restored.view().await["remote_enabled"], true);
    assert!(
        writes
            .lock()
            .await
            .iter()
            .any(|(method, _, payload)| method == "PATCH" && payload["remote_enabled"] == true),
        "only the explicit consent operation writes an enable"
    );
    server.abort();
    let cold = AccountDevices::default();
    cold.disconnect_owner(owner)
        .await
        .expect("sign out before the first directory poll");
    assert!(
        !load_state(owner)
            .await
            .expect("restart after sign-out")
            .account_access
    );
}

#[test]
fn device_request_rejects_paths_and_unbounded_labels() {
    let mut request = Request {
        id: "a".repeat(32),
        public_key: "b".repeat(64),
        name: "Phone browser".into(),
        revoked: false,
        offer: None,
        state: String::new(),
        last_connected_at: None,
        vouch: None,
        vouched: None,
    };
    assert!(request.valid());
    request.id = "../outside".into();
    assert!(!request.valid());
    request.id = "a".repeat(32);
    request.name = "x".repeat(81);
    assert!(!request.valid());
    assert!(!uuid_owner("../../not-an-account"));
}

/// Reruns `test` in a child process with a temporary `NOYCE_HOME`; true inside the child.
fn in_temp_home(test: &str) -> bool {
    if std::env::var_os("NOYCE_ACCOUNT_DEVICE_TEST").is_some() {
        return true;
    }
    let home = tempfile::tempdir().expect("home");
    let result = std::process::Command::new(std::env::current_exe().expect("test executable"))
        .args([
            &format!("account_devices::tests::{test}"),
            "--exact",
            "--nocapture",
        ])
        .env("NOYCE_HOME", home.path())
        .env("NOYCE_ACCOUNT_DEVICE_TEST", "1")
        .output()
        .expect("child");
    assert!(
        result.status.success(),
        "{}{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    false
}

/// A stub account directory holding one device row. Each DELETE of a device row waits for
/// `release`, then answers `delete_status`; a successful one removes the row.
struct Directory {
    auth: Arc<CloudAuth>,
    delete_seen: Arc<tokio::sync::Notify>,
    release: Arc<tokio::sync::Notify>,
    server: tokio::task::JoinHandle<()>,
}

async fn directory(owner: &str, device: &Request, delete_status: u16) -> Directory {
    let rows = Arc::new(Mutex::new(vec![
        json!({"id": device.id, "public_key": device.public_key, "name": device.name, "revoked": false, "state": "approved"}),
    ]));
    let delete_seen = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    let (seen, gate) = (delete_seen.clone(), release.clone());
    let app = axum::Router::new().fallback(axum::routing::any(
        move |request: axum::extract::Request| {
            let (rows, seen, gate) = (rows.clone(), seen.clone(), gate.clone());
            async move {
                let rows_uri = request.uri().to_string().contains("spawnt_device_requests");
                let method = request.method().clone();
                let mut status = 200;
                if method == axum::http::Method::DELETE && rows_uri {
                    seen.notify_one();
                    gate.notified().await;
                    status = delete_status;
                    if delete_status < 300 {
                        rows.lock().await.clear();
                    }
                }
                let body = if method != axum::http::Method::GET {
                    json!({})
                } else if rows_uri {
                    Value::Array(rows.lock().await.clone())
                } else {
                    json!([{"remote_enabled": true}])
                };
                (
                    axum::http::StatusCode::from_u16(status).expect("status"),
                    axum::Json(body),
                )
            }
        },
    ));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("cloud fixture");
    let address = listener.local_addr().expect("address");
    let server = tokio::spawn(async move {
        axum::serve(listener, app).await.expect("serve");
    });
    Directory {
        auth: Arc::new(CloudAuth {
            user_id: owner.into(),
            access_token: "synthetic".into(),
            public_key: "synthetic".into(),
            base_url: format!("http://{address}"),
        }),
        delete_seen,
        release,
        server,
    }
}

/// Devices with `device` approved and Remote on, as after a directory poll admitted it.
async fn devices_with(owner: &str, device: &Request) -> Arc<AccountDevices> {
    let mut state = load_state(owner).await.expect("load");
    state.account_access = true;
    state.remote_enabled = true;
    state.approved.insert(device.id.clone(), device.clone());
    save_state(&state).await.expect("save");
    let devices = Arc::new(AccountDevices::default());
    *devices.state.lock().await = state;
    devices
}

fn listed(view: &Value, id: &str) -> bool {
    view["devices"]
        .as_array()
        .is_some_and(|devices| devices.iter().any(|device| device["id"] == id))
}

#[tokio::test]
async fn remove_device_deletes_approved_connection_and_persists() {
    if !in_temp_home("remove_device_deletes_approved_connection_and_persists") {
        return;
    }
    let owner = "30000000-0000-0000-0000-000000000003";
    let device = phone('e', Some(chrono::Utc::now().timestamp()));
    let devices = devices_with(owner, &device).await;
    let cloud = directory(owner, &device, 204).await;
    cloud.release.notify_one();
    devices
        .remove_device(&reqwest::Client::new(), &cloud.auth, &device.id)
        .await
        .expect("remove device");
    cloud.server.abort();

    assert!(!listed(&devices.view().await, &device.id));
    let updated = load_state(owner).await.expect("reload");
    assert!(!updated.approved.contains_key(&device.id));
}

#[tokio::test]
async fn a_poll_during_the_directory_delete_does_not_bring_the_removed_device_back() {
    if !in_temp_home("a_poll_during_the_directory_delete_does_not_bring_the_removed_device_back") {
        return;
    }
    let owner = "70000000-0000-0000-0000-000000000007";
    let device = phone('a', Some(chrono::Utc::now().timestamp()));
    let devices = devices_with(owner, &device).await;
    let cloud = directory(owner, &device, 204).await;
    let remove = tokio::spawn({
        let (devices, auth, id) = (devices.clone(), cloud.auth.clone(), device.id.clone());
        async move {
            devices
                .remove_device(&reqwest::Client::new(), &auth, &id)
                .await
        }
    });
    // The background directory poll runs every 5 s; here it lands while the delete is in flight.
    cloud.delete_seen.notified().await;
    let poll = tokio::spawn({
        let (devices, auth) = (devices.clone(), cloud.auth.clone());
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("database")));
        async move { devices.poll(&reqwest::Client::new(), &auth, db).await }
    });
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    cloud.release.notify_one();
    remove.await.expect("remove task").expect("remove device");
    poll.await.expect("poll task").expect("poll");
    cloud.server.abort();

    assert!(
        !listed(&devices.view().await, &device.id),
        "Settings reloads the list right after Remove: the device must already be gone"
    );
    assert!(
        !load_state(owner)
            .await
            .expect("reload")
            .approved
            .contains_key(&device.id)
    );
}

#[tokio::test]
async fn a_failed_directory_delete_reports_the_error_and_keeps_the_device_listed() {
    if !in_temp_home("a_failed_directory_delete_reports_the_error_and_keeps_the_device_listed") {
        return;
    }
    let owner = "80000000-0000-0000-0000-000000000008";
    let device = phone('c', Some(chrono::Utc::now().timestamp()));
    let devices = devices_with(owner, &device).await;
    let cloud = directory(owner, &device, 500).await;
    cloud.release.notify_one();
    assert!(
        devices
            .remove_device(&reqwest::Client::new(), &cloud.auth, &device.id)
            .await
            .is_err(),
        "a row left in the directory admits the device again: the removal must fail loudly"
    );
    cloud.server.abort();
    assert!(
        listed(&devices.view().await, &device.id),
        "the list shows what is still true: the device can still connect"
    );
    assert!(
        load_state(owner)
            .await
            .expect("reload")
            .approved
            .contains_key(&device.id)
    );
}

#[tokio::test]
async fn turning_phone_access_on_while_the_account_is_unreachable_leaves_it_off() {
    if !in_temp_home("turning_phone_access_on_while_the_account_is_unreachable_leaves_it_off") {
        return;
    }
    let owner = "90000000-0000-0000-0000-000000000009";
    let devices = AccountDevices::default();
    let auth = CloudAuth {
        user_id: owner.into(),
        access_token: "synthetic".into(),
        public_key: "synthetic".into(),
        base_url: "http://127.0.0.1:9".into(),
    };
    assert!(
        devices
            .set_account_access(&reqwest::Client::new(), &auth, true)
            .await
            .is_err()
    );
    assert_eq!(
        devices.view().await["account_access"],
        false,
        "phones cannot connect, so the switch must not read on"
    );
    assert!(!load_state(owner).await.expect("reload").account_access);
}

fn phone(id: char, last_connected_at: Option<i64>) -> Request {
    Request {
        id: id.to_string().repeat(32),
        public_key: "b".repeat(64),
        name: "Phone browser".into(),
        revoked: false,
        offer: None,
        state: String::new(),
        last_connected_at,
        vouch: None,
        vouched: None,
    }
}

#[test]
fn devices_idle_past_ninety_days_are_listed_and_admission_keeps_the_saved_time() {
    let now = 1_000_000_000;
    let mut state = State {
        owner: "40000000-0000-0000-0000-000000000004".into(),
        desktop: "4".repeat(32),
        account_access: true,
        remote_enabled: true,
        ..State::default()
    };
    let idle = phone('a', Some(now - TRUST_IDLE_SECONDS - 1));
    let recent = phone('c', Some(now - TRUST_IDLE_SECONDS));
    let unknown = phone('d', None);
    for request in [&idle, &recent, &unknown] {
        state.approved.insert(request.id.clone(), request.clone());
    }
    assert_eq!(state.idle_devices(now), vec![idle.id.clone()]);

    // A directory row has no connection time; admitting it again must not reset the clock.
    assert!(state.admit(&phone('a', None)));
    assert_eq!(
        state.approved[&idle.id].last_connected_at,
        idle.last_connected_at
    );
    assert!(state.admit(&phone('e', None)));
    assert!(
        state.approved[&"e".repeat(32)]
            .last_connected_at
            .is_some_and(|at| at > now),
        "a newly approved device counts from now"
    );
}

#[tokio::test]
async fn saved_devices_without_a_connection_time_count_from_now() {
    if !in_temp_home("saved_devices_without_a_connection_time_count_from_now") {
        return;
    }
    let owner = "50000000-0000-0000-0000-000000000005";
    let id = "a".repeat(32);
    let old = json!({
        "desktop": "5".repeat(32),
        "account_access": true,
        "approved": {(id.clone()): {"id": id, "public_key": "b".repeat(64), "name": "Phone browser", "revoked": false}},
    });
    write_json(root(owner).join("devices.json"), old)
        .await
        .expect("old record");
    let before = chrono::Utc::now().timestamp();
    let state = load_state(owner).await.expect("load old record");
    let saved = state.approved[&id].last_connected_at.expect("backfilled");
    assert!(saved >= before);
    assert!(
        state
            .idle_devices(chrono::Utc::now().timestamp())
            .is_empty()
    );
    let reloaded = load_state(owner).await.expect("reload");
    assert_eq!(
        reloaded.approved[&id].last_connected_at,
        Some(saved),
        "the backfilled time is saved, not moved forward on every start"
    );
}

#[tokio::test]
async fn poll_drops_a_device_idle_for_ninety_days_and_deletes_its_directory_row() {
    if !in_temp_home("poll_drops_a_device_idle_for_ninety_days_and_deletes_its_directory_row") {
        return;
    }
    let owner = "60000000-0000-0000-0000-000000000006";
    let idle = phone(
        'a',
        Some(chrono::Utc::now().timestamp() - TRUST_IDLE_SECONDS - 60),
    );
    let mut state = load_state(owner).await.expect("load");
    state.account_access = true;
    state.approved.insert(idle.id.clone(), idle.clone());
    save_state(&state).await.expect("save");
    let trust_file = root(owner).join(format!("{}.json", idle.id));
    write_json(trust_file.clone(), json!({}))
        .await
        .expect("saved device key");

    let calls = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
    let capture = calls.clone();
    let row = json!([{"id": idle.id, "public_key": idle.public_key, "name": idle.name, "revoked": false, "state": "approved"}]);
    let app = axum::Router::new().fallback(axum::routing::any(
        move |request: axum::extract::Request| {
            let (capture, row) = (capture.clone(), row.clone());
            async move {
                let method = request.method().to_string();
                let uri = request.uri().to_string();
                capture.lock().await.push((method.clone(), uri.clone()));
                axum::Json(if method != "GET" {
                    json!({})
                } else if uri.contains("spawnt_device_requests") {
                    row
                } else {
                    json!([{"remote_enabled": true}])
                })
            }
        },
    ));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("cloud fixture");
    let address = listener.local_addr().expect("address");
    let server = tokio::spawn(async move {
        axum::serve(listener, app).await.expect("serve");
    });
    let auth = CloudAuth {
        user_id: owner.into(),
        access_token: "synthetic".into(),
        public_key: "synthetic".into(),
        base_url: format!("http://{address}"),
    };
    let devices = Arc::new(AccountDevices::default());
    let db = Arc::new(Mutex::new(Database::open_in_memory().expect("database")));
    devices
        .poll(&reqwest::Client::new(), &auth, db)
        .await
        .expect("poll");
    server.abort();

    assert!(
        calls
            .lock()
            .await
            .iter()
            .any(|(method, uri)| method == "DELETE"
                && uri.contains("spawnt_device_requests")
                && uri.contains(&format!("id=eq.{}", idle.id))),
        "the idle device's directory row is deleted"
    );
    assert!(
        !calls
            .lock()
            .await
            .iter()
            .any(|(method, uri)| method == "PATCH" && uri.contains("spawnt_device_requests")),
        "the idle device is not offered a room again"
    );
    assert!(
        devices.view().await["devices"]
            .as_array()
            .is_some_and(Vec::is_empty)
    );
    assert!(
        !load_state(owner)
            .await
            .expect("reload")
            .approved
            .contains_key(&idle.id)
    );
    assert!(!trust_file.exists(), "the device's saved key is deleted");
}

/// A stub directory that records every heartbeat body; `legacy` refuses the `accepting` field the
/// way an account schema without that column does. Every other one lists this computer and answers
/// a heartbeat with its row, so a second request about it is a mistake.
async fn heartbeat_directory(
    owner: &str,
    legacy: bool,
) -> (
    CloudAuth,
    Arc<Mutex<Vec<Value>>>,
    tokio::task::JoinHandle<()>,
) {
    let bodies = Arc::new(Mutex::new(Vec::<Value>::new()));
    let capture = bodies.clone();
    let app = axum::Router::new().fallback(axum::routing::any(
        move |request: axum::extract::Request| {
            let capture = capture.clone();
            async move {
                let method = request.method().clone();
                let uri = request.uri().to_string();
                let bytes = axum::body::to_bytes(request.into_body(), 1 << 16)
                    .await
                    .unwrap_or_default();
                let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
                let about_it = uri.contains("spawnt_desktops");
                if about_it && (method == axum::http::Method::PATCH || !legacy) {
                    capture.lock().await.push(body.clone());
                    if legacy && body.get("accepting").is_some() {
                        return (
                            axum::http::StatusCode::BAD_REQUEST,
                            axum::Json(json!({"code":"PGRST204"})),
                        );
                    }
                }
                let reply = if about_it && uri.contains("select=remote_enabled") {
                    json!([{"remote_enabled": true}])
                } else if method != axum::http::Method::GET {
                    json!({})
                } else {
                    json!([])
                };
                (axum::http::StatusCode::OK, axum::Json(reply))
            }
        },
    ));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("cloud fixture");
    let address = listener.local_addr().expect("address");
    let server = tokio::spawn(async move {
        axum::serve(listener, app).await.expect("serve");
    });
    let auth = CloudAuth {
        user_id: owner.into(),
        access_token: "synthetic".into(),
        public_key: "synthetic".into(),
        base_url: format!("http://{address}"),
    };
    (auth, bodies, server)
}

#[tokio::test]
async fn heartbeat_publishes_whether_this_computer_accepts_remote() {
    if !in_temp_home("heartbeat_publishes_whether_this_computer_accepts_remote") {
        return;
    }
    let owner = "70000000-0000-0000-0000-000000000007";
    let mut state = load_state(owner).await.expect("load");
    state.account_access = true;
    save_state(&state).await.expect("save");
    let db = Arc::new(Mutex::new(Database::open_in_memory().expect("database")));
    let devices = Arc::new(AccountDevices::default());
    let client = reqwest::Client::new();

    for enabled in [false, true] {
        crate::remote_scope::save_settings(
            &*db.lock().await,
            &crate::remote_scope::DesktopRemoteSettings {
                enabled,
                auto_on_lock: false,
            },
        )
        .expect("toggle");
        let (auth, bodies, server) = heartbeat_directory(owner, false).await;
        devices
            .poll(&client, &auth, db.clone())
            .await
            .expect("poll");
        server.abort();
        let sent = bodies.lock().await.clone();
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert_eq!(sent[0]["accepting"], enabled, "{sent:?}");
        assert!(sent[0]["last_seen_at"].is_string());
        // One name for this computer: the host name its own Remote card shows.
        let host = noyce_platform::hostname();
        if host != "local" {
            assert_eq!(sent[0]["name"], host.as_str(), "{sent:?}");
        }
    }

    // An account directory that predates the column still gets its heartbeat.
    let (auth, bodies, server) = heartbeat_directory(owner, true).await;
    devices
        .poll(&client, &auth, db.clone())
        .await
        .expect("legacy poll");
    server.abort();
    let sent = bodies.lock().await.clone();
    let last = sent.last().expect("a heartbeat");
    assert!(last.get("accepting").is_none(), "{sent:?}");
    assert!(last["last_seen_at"].is_string());
}

#[tokio::test]
async fn without_phone_access_the_heartbeat_never_says_it_accepts() {
    if !in_temp_home("without_phone_access_the_heartbeat_never_says_it_accepts") {
        return;
    }
    // An older version saved the title-bar switch on without phone access through the account.
    let owner = "70000000-0000-0000-0000-000000000008";
    let db = Arc::new(Mutex::new(Database::open_in_memory().expect("database")));
    crate::remote_scope::save_settings(
        &*db.lock().await,
        &crate::remote_scope::DesktopRemoteSettings {
            enabled: true,
            auto_on_lock: true,
        },
    )
    .expect("toggle");
    let devices = Arc::new(AccountDevices::default());
    let (auth, bodies, server) = heartbeat_directory(owner, false).await;
    devices
        .poll(&reqwest::Client::new(), &auth, db.clone())
        .await
        .expect("poll");
    server.abort();
    let sent = bodies.lock().await.clone();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0]["accepting"], false, "{sent:?}");
    assert_eq!(sent[0]["remote_enabled"], false, "{sent:?}");
    // Without phone access the account gets only the generic name, never the host name.
    assert!(
        sent[0]["name"]
            .as_str()
            .is_some_and(|name| name.starts_with("Desktop ")),
        "{sent:?}"
    );
}

#[test]
fn heartbeat_name_turns_generic_when_phone_access_is_off() {
    let desktop = "0123456789abcdef0123456789abcdef";
    assert_eq!(heartbeat_name(false, desktop), "Desktop cdef");
    assert_eq!(heartbeat_name(true, desktop), desktop_name(desktop));
}

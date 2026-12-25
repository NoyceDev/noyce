use super::*;
use noyce_core::jake::keyring::Keyring;
use noyce_core::jake::vault::{Device, JakeKey, device_id};
use noyce_core::remote_crypto::{RemoteKeyPair, encode_hex};

const OWNER: &str = "10000000-0000-4000-8000-00000000000a";

/// Runs a test in a child process with a home of its own; true in the child.
fn in_temp_home(test: &str) -> bool {
    if std::env::var_os("NOYCE_LOST_DEVICE_TEST").is_some() {
        return true;
    }
    let home = tempfile::tempdir().expect("home");
    let result = std::process::Command::new(std::env::current_exe().expect("test executable"))
        .args([
            &format!("account_devices::lost::tests::{test}"),
            "--exact",
            "--nocapture",
        ])
        .env("NOYCE_HOME", home.path())
        // Nobody listens there: a room that would open fails at once and reaches nobody.
        .env("NOYCE_REMOTE_RELAY_URL", "ws://127.0.0.1:9/relay")
        .env("NOYCE_LOST_DEVICE_TEST", "1")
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

/// The account's directory and its one function, as the migration behaves
/// (`supabase/tests/lost_device.test.mjs` has the real ones).
#[derive(Default)]
struct Directory {
    /// `None`: the owner has not applied the migration.
    marker: Option<Value>,
    signed_out: bool,
    down: bool,
    requests: Vec<Value>,
    presses: Vec<String>,
}

struct Account {
    data: Arc<Mutex<Directory>>,
    auth: CloudAuth,
    client: reqwest::Client,
    db: Arc<Mutex<Database>>,
}

fn marker(step: i64) -> Value {
    json!({"step": step, "at": "2026-12-26T00:00:00Z", "press": "f".repeat(32), "name": "Laptop", "desktops": [], "jake_devices": [], "sessions": []})
}

async fn answer(data: Arc<Mutex<Directory>>, request: axum::extract::Request) -> (u16, Value) {
    let method = request.method().to_string();
    let uri = request.uri().to_string();
    let body = axum::body::to_bytes(request.into_body(), 65_536)
        .await
        .expect("body");
    let body: Value = serde_json::from_slice(&body).unwrap_or_default();
    let mut data = data.lock().await;
    if data.down {
        return (503, json!({}));
    }
    if uri.contains("/rpc/") {
        if data.signed_out {
            return (401, json!({"code": "PT401", "message": "signed_out"}));
        }
        let Some(mut now) = data.marker.clone() else {
            return (404, json!({"code": "PGRST202"}));
        };
        let press = body["p_press"].as_str().unwrap_or_default().to_owned();
        if uri.contains("noyce_lost_device") && now["press"] != press.as_str() {
            now["step"] = json!(now["step"].as_i64().unwrap_or(0) + 1);
            now["press"] = json!(press);
            now["name"] = body["p_name"].clone();
            data.requests.clear();
            data.presses.push(press);
            data.marker = Some(now.clone());
        }
        return (200, now);
    }
    if uri.contains("spawnt_desktops") {
        return (
            200,
            json!([{"id": "9".repeat(32), "name": "Desk", "remote_enabled": true}]),
        );
    }
    let one = |row: &Value| uri.contains(&format!("&id=eq.{}", row["id"].as_str().unwrap_or("?")));
    match method.as_str() {
        "PATCH" => {
            for row in data.requests.iter_mut().filter(|row| one(row)) {
                for (key, value) in body.as_object().into_iter().flatten() {
                    row[key] = value.clone();
                }
            }
        }
        "DELETE" => data.requests.retain(|row| !one(row)),
        "GET" => return (200, json!(data.requests)),
        _ => {}
    }
    (200, json!({}))
}

async fn account(marker: Option<Value>) -> Account {
    let data = Arc::new(Mutex::new(Directory {
        marker,
        ..Directory::default()
    }));
    let served = data.clone();
    let app = axum::Router::new().fallback(axum::routing::any(
        move |request: axum::extract::Request| {
            let data = served.clone();
            async move {
                let (status, body) = answer(data, request).await;
                let status = axum::http::StatusCode::from_u16(status).expect("status");
                (status, axum::Json(body))
            }
        },
    ));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("account");
    let address = listener.local_addr().expect("address");
    tokio::spawn(async move { axum::serve(listener, app).await });
    let db = Database::open_in_memory().expect("database");
    crate::remote_scope::apply_update(&db, &json!({"enabled": true})).expect("Remote on");
    Account {
        data,
        auth: CloudAuth {
            user_id: OWNER.into(),
            access_token: "synthetic".into(),
            public_key: "synthetic".into(),
            base_url: format!("http://{address}"),
        },
        client: reqwest::Client::new(),
        db: Arc::new(Mutex::new(db)),
    }
}

impl Account {
    /// One contact, as the sync loop makes it.
    async fn contact(&self, devices: &Arc<AccountDevices>) -> Result<bool, RemoteError> {
        if !devices.learn(&self.client, &self.auth, &self.db).await? {
            return Ok(false);
        }
        devices.settle(&self.client, &self.auth, &self.db).await?;
        devices
            .poll(&self.client, &self.auth, self.db.clone())
            .await?;
        Ok(true)
    }

    async fn set(&self, change: impl FnOnce(&mut Directory)) {
        change(&mut *self.data.lock().await);
    }

    /// A device asks, as an app that is signed in to the account does.
    async fn asks(&self, id: char, private: u8, name: &str) -> String {
        let key = RemoteKeyPair::from_private([private; 32]).public_key_hex();
        let row = json!({"id": id.to_string().repeat(32), "public_key": key, "name": name, "revoked": false, "state": "pending", "offer": null, "vouch": null});
        self.set(|it| it.requests.push(row)).await;
        key
    }

    async fn notices(&self) -> Vec<(String, String)> {
        let notices = self.db.lock().await.automation_notices().expect("notices");
        notices.into_iter().map(|it| (it.id, it.message)).collect()
    }
}

async fn computer() -> Arc<AccountDevices> {
    let devices = Arc::new(AccountDevices::default());
    devices.enable_account_access(OWNER).await.expect("access");
    devices
}

fn ids(view: &Value, list: &str) -> Vec<char> {
    let mut ids: Vec<char> = view[list]
        .as_array()
        .expect("a list")
        .iter()
        .filter_map(|it| it["id"].as_str()?.chars().next())
        .collect();
    ids.sort_unstable();
    ids
}

/// A room of that device, so a test can see that it was closed.
async fn open_room(devices: &AccountDevices, id: char) {
    let id = id.to_string().repeat(32);
    let room = crate::remote::RemoteManager::for_device(
        super::super::root(OWNER).join(format!("{id}.json")),
        "0".repeat(64),
        std::sync::Weak::new(),
    );
    devices.state.lock().await.rooms.insert(id, Arc::new(room));
}

#[tokio::test]
async fn before_anybody_lost_a_device_remote_lets_a_signed_in_device_in() {
    if !in_temp_home("before_anybody_lost_a_device_remote_lets_a_signed_in_device_in") {
        return;
    }
    // An account without the step, and one that has it and never used it.
    for known in [None, Some(marker(0))] {
        let (account, devices) = (account(known.clone()).await, computer().await);
        account.asks('a', 1, "Phone").await;
        assert!(account.contact(&devices).await.expect("contact"));
        let view = devices.view().await;
        assert_eq!(ids(&view, "devices"), ['a']);
        assert_eq!(
            (&view["asks"], &view["waiting"]),
            (&json!(false), &json!([]))
        );
        assert!(account.notices().await.is_empty(), "nothing alarming");
        // An account that does not know the step has no say about how long rooms stay open.
        if known.is_none() {
            account.set(|it| it.down = true).await;
            devices.unanswered().await;
            assert_eq!(devices.view().await["unchecked"], false);
        }
    }
}

#[tokio::test]
async fn after_a_lost_device_nobody_comes_in_without_a_yes_here() {
    if !in_temp_home("after_a_lost_device_nobody_comes_in_without_a_yes_here") {
        return;
    }
    let (account, devices) = (account(Some(marker(0))).await, computer().await);
    account.asks('a', 1, "Phone").await;
    account.asks('b', 2, "Laptop").await;
    account.contact(&devices).await.expect("contact");
    open_room(&devices, 'b').await;
    assert_eq!(ids(&devices.view().await, "devices"), ['a', 'b']);

    // The step empties the lists in the account. This computer closes everything at once.
    account
        .set(|it| {
            it.marker = Some(marker(1));
            it.requests.clear();
        })
        .await;
    account.contact(&devices).await.expect("contact");
    assert!(devices.state.lock().await.rooms.is_empty());
    let view = devices.view().await;
    assert_eq!(
        (&view["asks"], ids(&view, "devices")),
        (&json!(true), vec![])
    );

    // The thief signed in again. It asks with its old key, with a new one, and says in the
    // account that it was let in already. The person's phone asks with a new key.
    account.asks('b', 2, "Laptop").await;
    account.asks('c', 3, "Phone").await;
    let phone = account.asks('d', 4, "Phone").await;
    account
        .set(|it| {
            it.requests[0]["state"] = json!("approved");
            it.requests[0]["offer"] = json!({"room": "x"});
            it.requests[1]["vouch"] = json!({"by": "0".repeat(32), "marks": {}});
        })
        .await;
    for _ in 0..2 {
        account.contact(&devices).await.expect("contact");
        let view = devices.view().await;
        assert_eq!(ids(&view, "devices"), Vec::<char>::new(), "nobody is in");
        assert_eq!(ids(&view, "waiting"), ['b', 'c', 'd']);
    }
    assert!(devices.state.lock().await.rooms.is_empty());
    assert_eq!(account.data.lock().await.requests[0]["state"], "pending");
    assert_eq!(account.data.lock().await.requests[0]["offer"], Value::Null);

    // Two devices call themselves "Phone". The code says which one is in the person's hand.
    let code = device_code(&phone);
    let (thief, mine) = ("c".repeat(32), "d".repeat(32));
    assert!(!devices.let_in(Some(&thief), &code).await.expect("saved"));
    assert!(
        !devices
            .let_in(Some(&mine), "AAAAA-AAAAA")
            .await
            .expect("saved")
    );
    assert!(!devices.let_in(None, "").await.expect("saved"));
    assert!(devices.let_in(Some(&mine), &code).await.expect("saved"));
    account.contact(&devices).await.expect("contact");
    let view = devices.view().await;
    assert_eq!(
        (ids(&view, "devices"), ids(&view, "waiting")),
        (vec!['d'], vec!['b', 'c'])
    );

    // It stays that way after a restart, and a device that takes the place of the phone waits.
    let again = Arc::new(AccountDevices::default());
    account
        .set(|it| it.requests[2]["public_key"] = it.requests[1]["public_key"].clone())
        .await;
    account.contact(&again).await.expect("contact");
    let view = again.view().await;
    assert_eq!(
        (ids(&view, "devices"), ids(&view, "waiting")),
        (vec![], vec!['b', 'c', 'd'])
    );

    let notices = account.notices().await;
    let told = |part: &str| notices.iter().filter(|(id, _)| id.contains(part)).count();
    assert_eq!((told(":step:"), told(":asks:")), (1, 1), "{notices:?}");
}

/// One of Jake's devices.
fn jakes(private: u8) -> Device {
    let key = RemoteKeyPair::from_private([private; 32]).public_key();
    Device::new(OWNER, &device_id(key), [private; 32]).expect("device")
}

/// This computer as one of Jake's devices, `jakes(21)`, which acted on the lost-device `step` and
/// is sure of `sure`. `of` are all the others on his list.
fn jake(step: i64, of: &[&Device], sure: &[&Device]) {
    let me = jakes(21);
    let named = |it: &Device| {
        let it = it.as_trusted();
        json!({"id": it.id(), "kind": "computer", "name": "One of his", "key": it.key()})
    };
    let mut known = json!({});
    for it in of {
        let id = it.as_trusted().id().to_owned();
        let sure = sure.iter().any(|sure| sure.as_trusted().id() == id);
        known[&id] = json!({"key": it.as_trusted().key(), "kind": "computer", "name": "One of his", "first_seen": 1, "sure": sure});
    }
    let mut devices = vec![named(&me)];
    devices.extend(of.iter().map(|it| named(it)));
    let ring = Keyring::new(JakeKey::first([7; 32], [8; 32]));
    let state = json!({
        "owner": OWNER, "id": me.as_trusted().id(), "private": encode_hex(&[21; 32]),
        "keys": *ring.stored(), "known": known,
        "members": {"devices": devices, "floor": 1, "recovery": []},
        "lost": {"step": step, "jake_devices": []},
        "asks": of.last().map(|it| named(it)),
    });
    let path = noyce_platform::noyce_home().join("jake-devices.json");
    noyce_platform::write_private_file(&path, state.to_string().as_bytes()).expect("Jake's state");
}

#[tokio::test]
async fn a_device_this_computer_is_sure_of_says_yes_from_afar_and_the_lost_one_cannot() {
    if !in_temp_home("a_device_this_computer_is_sure_of_says_yes_from_afar_and_the_lost_one_cannot")
    {
        return;
    }
    // All of them read Jake. The laptop was lost, and it let another one in since.
    let (desk, mine, laptop, planted) = (jakes(21), jakes(22), jakes(31), jakes(32));
    let of = [&mine, &laptop, &planted];
    jake(3, &of, &[&mine]);
    let (account, devices) = (account(Some(marker(3))).await, computer().await);
    let desktop = devices.snapshot_desktop_id(OWNER).await.expect("id");
    let phone = account.asks('a', 1, "Phone").await;
    let thief = account.asks('b', 2, "Laptop").await;
    let yes = |id: char, key: &str, by: &Device| {
        let request = id.to_string().repeat(32);
        let asking = Asking {
            account: OWNER,
            step: 3,
            computer: &desktop,
            request: &request,
            key,
        };
        let said = asking.vouch(by, &[desk.as_trusted()]).expect("vouch");
        serde_json::to_value(said).expect("json")
    };
    let put = async |at: usize, vouch: Value| {
        account.set(|it| it.requests[at]["vouch"] = vouch).await;
        account.contact(&devices).await.expect("contact");
        ids(&devices.view().await, "devices")
    };
    // What the lost one can write: its own yes, one of the device it let in, its own under the
    // phone's name, and a copy of what the phone said for itself.
    let mut dressed = yes('b', &thief, &laptop);
    dressed["by"] = json!(mine.as_trusted().id());
    for vouch in [
        yes('b', &thief, &laptop),
        yes('b', &thief, &planted),
        dressed,
        yes('a', &phone, &mine),
        json!("yes"),
    ] {
        assert_eq!(put(1, vouch.clone()).await, Vec::<char>::new(), "{vouch}");
    }
    assert_eq!(put(0, yes('a', &phone, &mine)).await, ['a']);
    // The computer did not take a key, and says so.
    let notices = account.notices().await;
    let about = format!("lost-device:key:{}", planted.as_trusted().id());
    assert!(notices.iter().any(|(id, _)| *id == about), "{notices:?}");

    // Jake's devices here did not hear of the newest step yet: until then nobody says yes for
    // another one, and who came in that way asks again.
    jake(2, &of, &[&mine]);
    account
        .set(|it| it.requests[0]["state"] = json!("approved"))
        .await;
    account.contact(&devices).await.expect("contact");
    assert_eq!(ids(&devices.view().await, "devices"), Vec::<char>::new());
    assert_eq!(account.data.lock().await.requests[0]["state"], "pending");
    jake(3, &of, &[&mine]);
    assert_eq!(put(0, yes('a', &phone, &mine)).await, ['a']);
    // The same once the one that said yes does not count here any more.
    jake(3, &of, &[]);
    account.contact(&devices).await.expect("contact");
    assert_eq!(ids(&devices.view().await, "devices"), Vec::<char>::new());

    // A yes at the computer does not end with a key, and counts without Jake's key too.
    assert!(
        devices
            .let_in(None, &device_code(&thief))
            .await
            .expect("saved")
    );
    std::fs::remove_file(noyce_platform::noyce_home().join("jake-devices.json")).expect("no Jake");
    account.contact(&devices).await.expect("contact");
    assert_eq!(ids(&devices.view().await, "devices"), ['b']);
}

#[tokio::test]
async fn a_computer_that_cannot_ask_for_too_long_closes_its_rooms_and_says_so() {
    if !in_temp_home("a_computer_that_cannot_ask_for_too_long_closes_its_rooms_and_says_so") {
        return;
    }
    let ago = |seconds: i64| Some(chrono::Utc::now().timestamp() - seconds);
    // An hour while no device was ever lost, 15 minutes once one was.
    for (step, minutes) in [(0, 60), (1, 15)] {
        let (account, devices) = (account(Some(marker(step))).await, computer().await);
        account.contact(&devices).await.expect("contact");
        open_room(&devices, 'a').await;
        account.set(|it| it.down = true).await;
        assert!(account.contact(&devices).await.is_err());
        devices.state.lock().await.lost.checked_at = ago(minutes * 60 - 30);
        assert!(account.contact(&devices).await.is_err());
        assert_eq!(
            devices.state.lock().await.rooms.len(),
            1,
            "a short outage closes nothing"
        );
        assert_eq!(devices.view().await["unchecked"], false);

        devices.state.lock().await.lost.checked_at = ago(minutes * 60 + 30);
        assert!(account.contact(&devices).await.is_err());
        assert!(devices.state.lock().await.rooms.is_empty());
        assert_eq!(devices.view().await["unchecked"], true);

        account.set(|it| it.down = false).await;
        account.contact(&devices).await.expect("contact");
        assert_eq!(devices.view().await["unchecked"], false);
    }
}

#[tokio::test]
async fn an_ended_sign_in_is_heard_before_anybody_is_let_in() {
    if !in_temp_home("an_ended_sign_in_is_heard_before_anybody_is_let_in") {
        return;
    }
    let (account, devices) = (account(Some(marker(0))).await, computer().await);
    account.asks('a', 1, "Phone").await;
    account.set(|it| it.signed_out = true).await;
    assert!(!account.contact(&devices).await.expect("an answer"));
    assert_eq!(ids(&devices.view().await, "devices"), Vec::<char>::new());
}

#[tokio::test]
async fn a_step_that_did_not_reach_the_account_is_done_at_the_next_contact_and_counts_once() {
    if !in_temp_home(
        "a_step_that_did_not_reach_the_account_is_done_at_the_next_contact_and_counts_once",
    ) {
        return;
    }
    let (account, devices) = (account(Some(marker(0))).await, computer().await);
    let press = async |body: Value| {
        devices
            .lost_command(&account.client, &account.auth, &account.db, &body)
            .await
    };
    account.contact(&devices).await.expect("contact");
    let me = devices.snapshot_desktop_id(OWNER).await.expect("id");
    assert_eq!(
        press(json!({"name": "Desk", "desktop": me})).await,
        Err(NOT_HERE)
    );
    assert_eq!(press(json!({"name": " \u{7} "})).await, Err(NO_NAME));
    assert!(account.data.lock().await.presses.is_empty());

    open_room(&devices, 'a').await;
    account.set(|it| it.down = true).await;
    for _ in 0..2 {
        let said = press(json!({"name": "Laptop", "desktop": "b".repeat(32)})).await;
        let said = said.expect("a reply");
        assert_eq!(
            (&said["done"], &said["owed"]["name"]),
            (&json!(false), &json!("Laptop"))
        );
    }
    assert!(
        devices.state.lock().await.rooms.is_empty(),
        "Remote ends without the account"
    );
    assert!(account.contact(&devices).await.is_err());
    account.set(|it| it.down = false).await;
    for _ in 0..2 {
        account.contact(&devices).await.expect("contact");
    }
    assert_eq!(
        account.data.lock().await.presses.len(),
        1,
        "both presses were one step"
    );
    assert_eq!(devices.view().await["asks"], true);

    // Another device used the step while this one was offline: its own is not sent any more.
    account.set(|it| it.down = true).await;
    press(json!({"name": "Old phone"})).await.expect("a reply");
    account
        .set(|it| {
            it.down = false;
            it.marker = Some(marker(2));
        })
        .await;
    account.contact(&devices).await.expect("contact");
    assert_eq!(account.data.lock().await.presses.len(), 1);
    assert!(Owed::load().is_none());
    // And pressed while the account answers, it is done at once.
    let said = press(json!({"name": "Tablet"})).await.expect("a reply");
    assert_eq!((&said["done"], &said["owed"]), (&json!(true), &Value::Null));
    assert_eq!(account.data.lock().await.presses.len(), 2);
}

#[tokio::test]
async fn new_sign_ins_are_told_together_and_only_after_a_device_was_lost() {
    if !in_temp_home("new_sign_ins_are_told_together_and_only_after_a_device_was_lost") {
        return;
    }
    let at = |minutes: i64| 1_798_243_200 + 60 * minutes; // 2026-12-26 00:00 UTC, the step
    let chrome = "Mozilla/5.0 (Windows NT 10.0) Chrome/140";
    let sign_ins = |step: i64, since: &[i64]| {
        let mut it = marker(step);
        let mut all = vec![json!({"since": at(9), "agent": null, "mine": true})];
        all.extend(
            since
                .iter()
                .map(|it| json!({"since": it, "agent": chrome, "mine": false})),
        );
        it["sessions"] = json!(all);
        it
    };
    let (account, devices) = (account(Some(sign_ins(0, &[at(1)]))).await, computer().await);
    account.contact(&devices).await.expect("contact");
    assert!(account.notices().await.is_empty());

    let told = async || {
        let all = account.notices().await;
        let mut all: Vec<_> = all
            .into_iter()
            .filter(|it| it.0.contains(":sign-in:"))
            .collect();
        all.sort();
        all.into_iter().map(|it| it.1).collect::<Vec<_>>()
    };
    // One from before the step is the phone it was asked from. One after it is new.
    account
        .set(|it| it.marker = Some(sign_ins(1, &[at(-60), at(1)])))
        .await;
    account.contact(&devices).await.expect("contact");
    let first = told().await;
    assert_eq!(first.len(), 1);
    assert!(
        first[0].starts_with("There is a new sign-in to your Noyce account: Chrome on Windows.")
    );
    // Three more in a row are one notice, later.
    account
        .set(|it| it.marker = Some(sign_ins(1, &[at(1), at(2), at(3), at(4)])))
        .await;
    account.contact(&devices).await.expect("contact");
    assert_eq!(told().await.len(), 1);
    devices.state.lock().await.lost.sign_ins_told_at -= TELL_AGAIN_SECONDS + 1;
    account.contact(&devices).await.expect("contact");
    account.contact(&devices).await.expect("contact");
    let all = told().await;
    assert_eq!(all.len(), 2);
    assert!(all[1].starts_with("There are 3 new sign-ins"), "{all:?}");
}

#[test]
fn the_account_s_word_that_a_sign_in_ended_is_kept_until_the_next_sign_in() {
    let folder = tempfile::tempdir().expect("folder");
    let session = folder.path().join("session.json");
    assert_eq!(ended_at(&session), None);
    note_ended(&session);
    assert!(ended_at(&session).is_some_and(|at| at > 1_700_000_000));
    clear_ended(&session);
    assert_eq!(ended_at(&session), None);
}

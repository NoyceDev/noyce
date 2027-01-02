//! Several computers, one account and a service that takes a renewal token once.

use super::sign_ins::{Account, Standing, asked, left, look, register, settle_quietly};
use crate::connections::{
    ConnError, Connection, Endpoints, Provider, access_token_with, connection, disconnect, finish,
    load_tokens, start,
};
use axum::extract::{Json, Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use futures_util::future::BoxFuture;
use noyce_store::Database;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex as StdMutex};
use tokio::sync::{Mutex, Notify};

mod with_house;

const GITHUB: &str = "connection/github";
/// A new sign-in holds an hour and a renewed one eight, so this is due once.
const SOON: i64 = 7200;

/// The account: it takes items only from the computer that has Jake.
#[derive(Default)]
struct Shared {
    items: StdMutex<HashMap<String, Value>>,
    left: StdMutex<Vec<Value>>,
    holder: StdMutex<String>,
}

struct Side {
    account: Arc<Shared>,
    name: String,
    /// What this computer believes, which can be wrong for a moment.
    standing: StdMutex<Standing>,
    offline: AtomicBool,
    /// Stays when Noyce is started again.
    safe: StdMutex<HashMap<String, Value>>,
    /// What is kept there cannot be opened.
    locked: AtomicBool,
    /// Writes that still arrive before this computer stops in the middle of one.
    stops_after: AtomicI64,
    writes: AtomicUsize,
    stuck: Arc<Notify>,
}

impl Account for Side {
    fn standing(&self) -> Standing {
        *self.standing.lock().unwrap()
    }
    fn read(&self, name: &str) -> Option<Value> {
        self.account.items.lock().unwrap().get(name).cloned()
    }
    fn write<'a>(&'a self, name: &'a str, value: Value) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            if self.stops_after.fetch_sub(1, Ordering::SeqCst) == 0 {
                stop(&self.stuck).await;
            }
            if self.offline.load(Ordering::SeqCst) {
                return Err("offline".to_owned());
            }
            if *self.account.holder.lock().unwrap() != self.name {
                return Err("old_epoch".to_owned());
            }
            self.writes.fetch_add(1, Ordering::SeqCst);
            let mut items = self.account.items.lock().unwrap();
            items.insert(name.to_owned(), value);
            Ok(())
        })
    }
    fn me(&self) -> String {
        self.name.clone()
    }
    fn safe<'a>(&'a self, name: &'a str) -> BoxFuture<'a, Option<Value>> {
        Box::pin(async move {
            let kept = self.safe.lock().unwrap().get(name).cloned();
            kept.filter(|_| !self.locked.load(Ordering::SeqCst))
        })
    }
    fn keep_safe<'a>(
        &'a self,
        name: &'a str,
        value: Option<Value>,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let mut safe = self.safe.lock().unwrap();
            match value {
                Some(value) => safe.insert(name.to_owned(), value),
                None => safe.remove(name),
            };
            Ok(())
        })
    }
    fn leave(&self, request: Value) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async move {
            if self.offline.load(Ordering::SeqCst) {
                return Err("offline".to_owned());
            }
            self.account.left.lock().unwrap().push(request);
            Ok(())
        })
    }
    fn changed(&self) -> BoxFuture<'_, ()> {
        Box::pin(std::future::pending())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mood {
    Fine,
    /// Never answers, and has not renewed.
    Silent,
    /// Renews, and the answer is lost.
    Lost,
    /// Answers when the test says so.
    Waits,
    /// Refuses, and has not renewed.
    Down,
}

#[derive(Clone)]
struct Service {
    good: Arc<StdMutex<HashSet<String>>>,
    asked: Arc<AtomicUsize>,
    /// Rung when something goes no further, so a test can switch the computer off right there.
    stuck: Arc<Notify>,
    goes_on: Arc<Notify>,
    mood: Arc<StdMutex<Mood>>,
    endpoints: Arc<StdMutex<Option<Endpoints>>>,
}

static NEXT: LazyLock<AtomicUsize> = LazyLock::new(AtomicUsize::default);

fn next() -> usize {
    NEXT.fetch_add(1, Ordering::SeqCst)
}

async fn stop(stuck: &Notify) {
    stuck.notify_one();
    std::future::pending::<()>().await;
}

impl Service {
    /// The `login` is the start of every token, so the service can tell who it is.
    fn tokens(&self, login: &str, holds: i64) -> Value {
        let renewal = format!("{login}/renewal-{}", next());
        self.good.lock().unwrap().insert(renewal.clone());
        json!({"access_token": format!("{login}/access-{}", next()), "refresh_token": renewal,
            "expires_in": holds, "scope": "read"})
    }

    async fn new() -> Self {
        let it = Self {
            good: Arc::default(),
            asked: Arc::default(),
            stuck: Arc::default(),
            goes_on: Arc::default(),
            mood: Arc::new(StdMutex::new(Mood::Fine)),
            endpoints: Arc::default(),
        };
        let app = axum::Router::new()
            .route(
                "/api/oauth/{p}/begin",
                post(|| async {
                    let state = format!("shared-state-{}", next());
                    Json(json!({"authorize_url": format!("https://x.example/?state={state}"), "state": state}))
                }),
            )
            .route(
                "/api/oauth/{p}/token",
                post(|State(it): State<Self>, Json(body): Json<Value>| async move {
                    Json(it.tokens(body["code"].as_str().unwrap(), 3600))
                }),
            )
            .route(
                "/api/oauth/{p}/refresh",
                post(|State(it): State<Self>, Json(body): Json<Value>| async move {
                    it.asked.fetch_add(1, Ordering::SeqCst);
                    let mood = *it.mood.lock().unwrap();
                    if mood == Mood::Silent {
                        stop(&it.stuck).await;
                    }
                    if mood == Mood::Waits {
                        it.stuck.notify_one();
                        it.goes_on.notified().await;
                    }
                    if mood == Mood::Down {
                        let no = json!({"error": "upstream_error"});
                        return (StatusCode::SERVICE_UNAVAILABLE, Json(no));
                    }
                    let old = body["refresh_token"].as_str().unwrap().to_owned();
                    if !it.good.lock().unwrap().remove(&old) {
                        let no = json!({"error": "invalid_grant", "error_description": "used"});
                        return (StatusCode::BAD_REQUEST, Json(no));
                    }
                    let new = it.tokens(old.split('/').next().unwrap(), 28800);
                    if mood == Mood::Lost {
                        stop(&it.stuck).await;
                    }
                    (StatusCode::OK, Json(new))
                }),
            )
            .route(
                "/api/oauth/{p}/revoke",
                post(|Path(_): Path<String>| async { Json(json!({"revoked": true})) }),
            )
            .route(
                "/user",
                get(|headers: HeaderMap| async move {
                    let token = headers["authorization"].to_str().unwrap();
                    let login = token.trim_start_matches("Bearer ").split('/').next().unwrap();
                    Json(json!({"id": format!("id-{login}"), "login": login}))
                }),
            )
            .with_state(it.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });
        *it.endpoints.lock().unwrap() = Some(Endpoints {
            broker: base.clone(),
            github_api: base,
            ..Endpoints::live()
        });
        it
    }

    fn endpoints(&self) -> Endpoints {
        self.endpoints.lock().unwrap().clone().unwrap()
    }

    fn is(&self, mood: Mood) {
        *self.mood.lock().unwrap() = mood;
    }

    fn asked(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
    }
}

/// A computer's sign-ins, whatever account it has.
struct Noyce {
    name: String,
    db: Arc<Mutex<Database>>,
    service: Service,
}

struct Computer {
    noyce: Noyce,
    side: Arc<Side>,
}

impl std::ops::Deref for Computer {
    type Target = Noyce;
    fn deref(&self) -> &Noyce {
        &self.noyce
    }
}

fn save_profile(db: &Database, name: &str) {
    let mut profile = noyce_core::profiles::Profile::default_personal("2026-12-26T00:00:00Z");
    name.clone_into(&mut profile.id);
    name.clone_into(&mut profile.name);
    profile.is_default = false;
    db.save_profile(&profile).unwrap();
    db.set_active_profile_id(name).unwrap();
}

impl Computer {
    fn new(test: &str, name: &str, account: &Arc<Shared>, service: &Service) -> Self {
        let name = format!("signins-{test}-{name}");
        let db = Database::open_in_memory().unwrap();
        save_profile(&db, &name);
        let side = Arc::new(Side {
            account: account.clone(),
            name: name.clone(),
            standing: StdMutex::new(Standing::Standby),
            offline: AtomicBool::new(false),
            safe: StdMutex::default(),
            locked: AtomicBool::new(false),
            stops_after: AtomicI64::new(-1),
            writes: AtomicUsize::new(0),
            stuck: service.stuck.clone(),
        });
        register(&name, side.clone());
        let noyce = Noyce {
            name,
            db: Arc::new(Mutex::new(db)),
            service: service.clone(),
        };
        Self { noyce, side }
    }

    fn believes(&self, standing: Standing) {
        *self.side.standing.lock().unwrap() = standing;
    }

    /// Jake is on this computer now, and both sides know it.
    fn takes_jake(&self, from: Option<&Self>) {
        if let Some(from) = from {
            from.believes(Standing::Standby);
        }
        self.believes(Standing::Holder);
        self.side
            .account
            .holder
            .lock()
            .unwrap()
            .clone_from(&self.name);
    }

    /// Reads what others left, as the computer that has him does.
    async fn reads_inbox(&self) {
        let left = std::mem::take(&mut *self.side.account.left.lock().unwrap());
        for request in left {
            asked(&self.db, &self.name, &request).await.unwrap();
        }
    }
}

impl Noyce {
    async fn sign_in(&self, login: &str) {
        let endpoints = self.service.endpoints();
        let (_, url) = start(&self.db, Provider::Github, 41738, &endpoints)
            .await
            .unwrap();
        let params = HashMap::from([
            ("code".to_owned(), login.to_owned()),
            (
                "state".to_owned(),
                url.split("state=").nth(1).unwrap().to_owned(),
            ),
        ]);
        let (status, page) = finish(&self.db, Provider::Github, &params, &endpoints).await;
        assert_eq!(status, StatusCode::OK);
        assert!(page.contains(&format!("Connected as {login}")), "{page}");
    }

    async fn sign_out(&self) -> Option<String> {
        let endpoints = self.service.endpoints();
        disconnect(&self.db, &self.name, Provider::Github, &endpoints)
            .await
            .unwrap()
    }

    async fn look(&self, within: i64) {
        look(&self.db, &self.name, &self.service.endpoints(), within).await;
    }

    /// Looks, and is switched off in the middle of it.
    async fn dies_looking(&self, within: i64) {
        tokio::select! {
            () = self.look(within) => panic!("it was not stopped in the middle"),
            () = self.service.stuck.notified() => {}
        }
    }

    async fn record(&self) -> Option<Connection> {
        connection(&*self.db.lock().await, &self.name, Provider::Github)
    }

    async fn login(&self) -> Option<String> {
        self.record().await.map(|it| it.account.login)
    }

    fn access(&self) -> String {
        load_tokens(&self.name, Provider::Github)
            .unwrap()
            .unwrap()
            .access
    }

    async fn token(&self) -> Result<String, ConnError> {
        let endpoints = self.service.endpoints();
        let token = access_token_with(&self.db, &self.name, Provider::Github, &endpoints).await?;
        Ok(token.expect("signed in").token)
    }
}

/// Two computers; Jake is on the first, which is signed in as `octo`.
async fn two(test: &str) -> (Service, Arc<Shared>, Computer, Computer) {
    let (service, account) = (Service::new().await, Arc::<Shared>::default());
    let laptop = Computer::new(test, "laptop", &account, &service);
    let vm = Computer::new(test, "vm", &account, &service);
    laptop.takes_jake(None);
    laptop.sign_in("octo").await;
    vm.look(0).await;
    (service, account, laptop, vm)
}

fn in_account(account: &Shared) -> Value {
    account.items.lock().unwrap()[GITHUB].clone()
}

#[tokio::test]
async fn a_computer_without_a_sign_in_gets_the_shared_one_and_one_with_its_own_keeps_it() {
    let (service, account, laptop, vm) = two("shared").await;
    assert_eq!(vm.login().await.as_deref(), Some("octo"));
    assert_eq!(vm.token().await.unwrap(), laptop.token().await.unwrap());

    let mac = Computer::new("shared", "mac", &account, &service);
    mac.believes(Standing::Off);
    mac.sign_in("work").await;
    mac.believes(Standing::Standby);
    mac.look(SOON).await;
    assert_eq!(mac.login().await.as_deref(), Some("work"));
    assert!(account.left.lock().unwrap().is_empty());
    // Signing in to its own again is not for the others either.
    mac.sign_in("work").await;
    assert!(account.left.lock().unwrap().is_empty());
    assert_eq!(in_account(&account)["record"]["account"]["login"], "octo");
    // The same account as the shared one: that one is used.
    let pc = Computer::new("shared", "pc", &account, &service);
    pc.believes(Standing::Off);
    pc.sign_in("octo").await;
    pc.believes(Standing::Standby);
    pc.look(0).await;
    laptop.reads_inbox().await;
    laptop.look(0).await;
    vm.look(0).await;
    assert_eq!(pc.access(), laptop.access());
    assert_eq!(vm.access(), laptop.access());
}

#[tokio::test]
async fn only_the_computer_that_has_jake_renews_and_the_others_read_it() {
    let (service, account, laptop, vm) = two("renews").await;
    let old = vm.access();
    vm.look(SOON).await;
    assert_eq!(service.asked(), 0);
    assert_eq!(vm.token().await.unwrap(), old);
    laptop.look(SOON).await;
    laptop.look(SOON).await;
    assert_eq!(service.asked(), 1);
    assert!(in_account(&account)["renewing"].is_null());
    assert_ne!(laptop.access(), old);
    assert_eq!(vm.token().await.unwrap(), laptop.access());

    // Run out before the new one is there: it says so and asks nobody.
    let mut late = in_account(&account);
    late["tokens"]["expires_at"] = json!(1);
    late["record"]["renewals"] = json!(9);
    account
        .items
        .lock()
        .unwrap()
        .insert(GITHUB.to_owned(), late);
    let why = vm.token().await.unwrap_err();
    assert!(
        matches!(&why, ConnError::Unavailable(it) if it.contains("Jake is on")),
        "{why}"
    );
    assert_eq!(service.asked(), 1);
}

#[tokio::test]
async fn the_shared_one_is_renewed_also_by_a_computer_that_uses_its_own() {
    let (service, _, laptop, vm) = two("own").await;
    let mac = Computer::new("own", "mac", &laptop.side.account, &service);
    mac.believes(Standing::Off);
    mac.sign_in("work").await;
    let own = mac.access();
    mac.takes_jake(Some(&laptop));
    mac.look(SOON).await;
    assert_eq!(service.asked(), 1);
    assert_eq!(mac.access(), own);
    let old = vm.access();
    vm.look(0).await;
    assert_ne!(vm.access(), old);
    assert_eq!(vm.login().await.as_deref(), Some("octo"));
}

#[tokio::test]
async fn two_that_both_believe_they_have_him_renew_once() {
    let (service, account, laptop, vm) = two("both").await;
    vm.takes_jake(None);
    // The laptop has not heard of it.
    assert_eq!(laptop.side.standing(), Standing::Holder);
    let old = laptop.access();
    laptop.look(SOON).await;
    assert_eq!(
        service.asked(),
        0,
        "a token was used up by a computer that lost him"
    );
    assert_eq!(laptop.token().await.unwrap(), old);
    vm.look(SOON).await;
    assert_eq!(service.asked(), 1);
    laptop.look(0).await;
    assert_eq!(laptop.access(), vm.access());
    assert_eq!(in_account(&account)["record"]["status"], "ok");
}

/// The other computers have waited long enough for the one that was cut off.
fn waited(account: &Shared) {
    let mut items = account.items.lock().unwrap();
    let at = json!(chrono::Utc::now() - chrono::Duration::minutes(11));
    items.get_mut(GITHUB).unwrap()["renewing"]["at"] = at;
}

#[tokio::test]
async fn cut_off_before_the_service_heard_of_it_only_that_computer_tries_again() {
    let (service, account, laptop, vm) = two("cut-early").await;
    service.is(Mood::Silent);
    laptop.dies_looking(SOON).await;
    assert_eq!(in_account(&account)["renewing"]["by"], laptop.name.as_str());
    service.is(Mood::Fine);
    let asked = service.asked();
    vm.takes_jake(Some(&laptop));
    vm.look(SOON).await;
    assert_eq!(service.asked(), asked, "the token may be used up");
    assert_eq!(vm.record().await.unwrap().status, "ok");
    assert!(vm.token().await.is_ok(), "the old one still holds");
    // Also when it was given up meanwhile.
    waited(&account);
    vm.look(0).await;
    assert_eq!(vm.record().await.unwrap().status, "needs_sign_in");
    assert_eq!(service.asked(), asked);
    laptop.takes_jake(Some(&vm));
    laptop.look(0).await;
    assert_eq!(in_account(&account)["record"]["status"], "ok");
    assert!(in_account(&account)["renewing"].is_null());
    vm.look(0).await;
    assert_eq!(laptop.token().await.unwrap(), vm.token().await.unwrap());
}

/// Its own mark makes the renewal due at every look, and the service may have renewed all the
/// same, so the mark stays: the wait is what keeps the look every minute from asking each time.
#[tokio::test]
async fn a_renewal_the_service_refuses_is_not_asked_for_again_at_every_look() {
    let (service, account, laptop, _vm) = two("refused").await;
    service.is(Mood::Down);
    laptop.look(SOON).await;
    assert_eq!(service.asked(), 1);
    assert_eq!(in_account(&account)["renewing"]["by"], laptop.name.as_str());
    let writes = laptop.side.writes.load(Ordering::SeqCst);
    for _ in 0..5 {
        laptop.look(SOON).await;
        assert!(laptop.token().await.is_ok(), "the old one still holds");
    }
    assert_eq!(service.asked(), 1, "asked again within the wait");
    assert_eq!(laptop.side.writes.load(Ordering::SeqCst), writes);
    assert_eq!(laptop.record().await.unwrap().status, "ok");
    assert_eq!(in_account(&account)["renewing"]["by"], laptop.name.as_str());
}

#[tokio::test]
async fn cut_off_with_the_answer_lost_every_computer_says_connect_again_and_that_repairs_it() {
    let (service, account, laptop, vm) = two("cut-lost").await;
    service.is(Mood::Lost);
    laptop.dies_looking(SOON).await;
    service.is(Mood::Fine);
    let asked = service.asked();
    vm.takes_jake(Some(&laptop));
    vm.look(0).await;
    laptop.look(0).await;
    assert_eq!(vm.record().await.unwrap().status, "ok", "it waits");
    waited(&account);
    vm.look(0).await;
    laptop.look(0).await;
    for it in [&vm, &laptop] {
        let record = it.record().await.unwrap();
        assert_eq!(record.status, "needs_sign_in");
        assert!(record.last_error.unwrap().contains("was cut off"));
        let why = it.token().await.unwrap_err();
        assert!(
            matches!(&why, ConnError::NeedsSignIn(it) if it.contains("Sign in to GitHub again"))
        );
    }
    vm.look(SOON).await;
    assert_eq!(service.asked(), asked, "the token was used a second time");

    // On the computer that does not have him.
    laptop.sign_in("octo").await;
    vm.reads_inbox().await;
    laptop.look(0).await;
    assert_eq!(vm.record().await.unwrap().status, "ok");
    assert_eq!(vm.token().await.unwrap(), laptop.token().await.unwrap());
    assert_eq!(in_account(&account)["record"]["status"], "ok");

    // The computer that was cut off finds out by itself, and asks once.
    let (service, account, laptop, _) = two("cut-lost-same").await;
    service.is(Mood::Lost);
    laptop.dies_looking(SOON).await;
    service.is(Mood::Fine);
    laptop.look(0).await;
    laptop.look(0).await;
    assert_eq!(service.asked(), 2);
    assert_eq!(in_account(&account)["record"]["status"], "needs_sign_in");
}

#[tokio::test]
async fn cut_off_before_the_account_had_it_the_computer_that_has_it_hands_it_over() {
    let (service, account, laptop, vm) = two("cut-late").await;
    // The mark arrives, the new version does not.
    laptop.side.stops_after.store(1, Ordering::SeqCst);
    laptop.dies_looking(SOON).await;
    assert_eq!(service.asked(), 1);
    vm.takes_jake(Some(&laptop));
    waited(&account);
    vm.look(0).await;
    assert_eq!(vm.record().await.unwrap().status, "needs_sign_in");
    // The laptop is back.
    laptop.look(0).await;
    laptop.look(0).await;
    assert_eq!(account.left.lock().unwrap().len(), 1, "it is left once");
    vm.reads_inbox().await;
    assert_eq!(vm.record().await.unwrap().status, "ok");
    assert_eq!(vm.access(), laptop.access());
    laptop.look(0).await;
    assert!(laptop.side.safe.lock().unwrap().is_empty());
    assert_eq!(service.asked(), 1);

    // One that cannot be opened is not taken for an old one: it may be all there is.
    let (_, _, laptop, _) = two("cut-locked").await;
    laptop.side.stops_after.store(1, Ordering::SeqCst);
    laptop.dies_looking(SOON).await;
    let settles = async || {
        settle_quietly(&laptop.db, &*laptop.side, &laptop.name, Provider::Github).await;
        laptop.side.safe.lock().unwrap().len()
    };
    laptop.side.locked.store(true, Ordering::SeqCst);
    assert_eq!(settles().await, 1);
    laptop.side.locked.store(false, Ordering::SeqCst);
    assert_eq!(settles().await, 0, "the account has it");

    // And when he is still there after Noyce was started again.
    let (service, account, laptop, _) = two("cut-late-same").await;
    laptop.side.stops_after.store(1, Ordering::SeqCst);
    laptop.dies_looking(SOON).await;
    laptop.look(0).await;
    assert_eq!(service.asked(), 1);
    assert_eq!(
        in_account(&account)["tokens"]["access"],
        laptop.access().as_str()
    );
    assert!(in_account(&account)["renewing"].is_null());
    assert!(laptop.side.safe.lock().unwrap().is_empty());
}

#[tokio::test]
async fn signing_out_anywhere_signs_out_everywhere_and_says_so() {
    let (_, account, laptop, vm) = two("out").await;
    let said = vm.sign_out().await.unwrap();
    assert!(said.contains("on all your computers"), "{said}");
    // Until the other one has read it, it does not come back here.
    vm.look(0).await;
    vm.look(0).await;
    assert!(vm.record().await.is_none());
    assert_eq!(account.left.lock().unwrap().len(), 1);
    laptop.reads_inbox().await;
    assert!(laptop.record().await.is_none());
    assert!(
        load_tokens(&laptop.name, Provider::Github)
            .unwrap()
            .is_none()
    );
    assert!(
        !in_account(&account).to_string().contains("octo/"),
        "a token stays in the account"
    );
    vm.look(0).await;
    // Signing in later is a new one.
    vm.sign_in("octo").await;
    laptop.reads_inbox().await;
    assert_eq!(laptop.login().await.as_deref(), Some("octo"));
}

#[tokio::test]
async fn what_the_other_computer_did_not_do_is_left_again() {
    let (_, account, laptop, vm) = two("again").await;
    vm.sign_out().await.unwrap();
    // The other one stopped right after it took the message.
    account.left.lock().unwrap().clear();
    vm.look(0).await;
    assert!(account.left.lock().unwrap().is_empty());
    {
        let db = vm.db.lock().await;
        let out = db.get_profile_pref(&vm.name, "connections_out");
        let mut out: Value = serde_json::from_str(&out.unwrap().unwrap()).unwrap();
        out["github"]["told"] = json!(chrono::Utc::now() - chrono::Duration::hours(2));
        db.set_profile_pref(&vm.name, "connections_out", &out.to_string())
            .unwrap();
    }
    vm.look(0).await;
    laptop.reads_inbox().await;
    assert!(laptop.record().await.is_none());
}

#[tokio::test]
async fn signed_out_without_a_connection_is_told_later() {
    let (_, account, laptop, vm) = two("out-offline").await;
    laptop.side.offline.store(true, Ordering::SeqCst);
    let said = laptop.sign_out().await.unwrap();
    assert!(said.contains("have not heard of it yet"), "{said}");
    laptop.look(0).await;
    assert!(laptop.record().await.is_none());
    laptop.side.offline.store(false, Ordering::SeqCst);
    laptop.look(0).await;
    vm.look(0).await;
    assert!(vm.record().await.is_none());
    assert!(in_account(&account)["signed_out"].is_object());
}

#[tokio::test]
async fn what_is_only_missing_in_the_account_signs_nobody_out() {
    let (_, account, laptop, vm) = two("missing").await;
    account.items.lock().unwrap().clear();
    vm.look(0).await;
    assert_eq!(vm.login().await.as_deref(), Some("octo"));
    laptop.look(0).await;
    assert_eq!(in_account(&account)["record"]["account"]["login"], "octo");
}

#[tokio::test]
async fn an_old_message_changes_nothing() {
    let (_, account, laptop, vm) = two("old").await;
    vm.sign_in("octo").await;
    let first = account.left.lock().unwrap()[0].clone();
    laptop.reads_inbox().await;
    laptop.look(SOON).await;
    let now = in_account(&account);
    asked(&laptop.db, &laptop.name, &first).await.unwrap();
    assert_eq!(in_account(&account), now);
    // Signed out of an account that is not the shared one any more.
    let out = json!({"type": "jake_sign_in", "provider": "github",
        "value": {"signed_out": {"account": "id-other", "at": "2099-01-01T00:00:00Z"}}});
    asked(&laptop.db, &laptop.name, &out).await.unwrap();
    assert_eq!(in_account(&account), now);
    // And only the computer that has him takes any.
    assert!(asked(&vm.db, &vm.name, &out).await.is_err());
}

#[tokio::test]
async fn a_sign_in_of_a_newer_noyce_is_left_alone() {
    let (service, account, laptop, _) = two("newer").await;
    let theirs = json!({"sealed_differently": true});
    account
        .items
        .lock()
        .unwrap()
        .insert(GITHUB.to_owned(), theirs.clone());
    laptop.look(SOON).await;
    assert_eq!(in_account(&account), theirs);
    assert_eq!(laptop.login().await.as_deref(), Some("octo"));
    assert_eq!(service.asked(), 0);
}

#[tokio::test]
async fn without_the_account_all_is_as_before() {
    let (service, account) = (Service::new().await, Arc::<Shared>::default());
    let only = Computer::new("off", "only", &account, &service);
    only.believes(Standing::Off);
    only.sign_in("octo").await;
    only.look(SOON).await;
    assert!(!only.record().await.unwrap().shared);
    assert_eq!(only.sign_out().await, None);
    assert!(account.items.lock().unwrap().is_empty());
    assert!(account.left.lock().unwrap().is_empty());
}

#[tokio::test]
async fn the_only_computer_goes_on_when_the_account_cannot_be_reached() {
    let (service, account) = (Service::new().await, Arc::<Shared>::default());
    let only = Computer::new("alone", "only", &account, &service);
    only.takes_jake(None);
    only.believes(Standing::Alone);
    only.sign_in("octo").await;
    only.side.offline.store(true, Ordering::SeqCst);
    let old = only.access();
    only.look(SOON).await;
    assert_eq!(service.asked(), 1);
    assert_ne!(only.access(), old);
    only.side.offline.store(false, Ordering::SeqCst);
    only.look(0).await;
    assert_eq!(
        in_account(&account)["tokens"]["access"],
        only.access().as_str()
    );
    // Nothing to do is nothing sent.
    let writes = only.side.writes.load(Ordering::SeqCst);
    only.look(0).await;
    only.look(0).await;
    assert_eq!(only.side.writes.load(Ordering::SeqCst), writes);
}

#[tokio::test]
async fn a_computer_that_left_gives_them_up_and_the_last_one_keeps_them() {
    let (_, _, laptop, vm) = two("left").await;
    vm.believes(Standing::Off);
    left(&vm.db, &vm.name, false).await.unwrap();
    assert!(vm.record().await.is_none());
    assert!(load_tokens(&vm.name, Provider::Github).unwrap().is_none());
    laptop.believes(Standing::Off);
    left(&laptop.db, &laptop.name, true).await.unwrap();
    assert!(!laptop.record().await.unwrap().shared);
    assert!(laptop.token().await.is_ok());
}

#[tokio::test]
async fn until_the_account_has_answered_nothing_is_renewed_and_nothing_is_forgotten() {
    let (service, account, laptop, vm) = two("unknown").await;
    laptop.believes(Standing::Unknown);
    let mut late = in_account(&account);
    late["tokens"]["expires_at"] = json!(1);
    late["record"]["renewals"] = json!(1);
    account
        .items
        .lock()
        .unwrap()
        .insert(GITHUB.to_owned(), late);
    // A computer that just started and has a token that ran out.
    vm.look(0).await;
    vm.believes(Standing::Unknown);
    vm.look(SOON).await;
    assert!(matches!(vm.token().await, Err(ConnError::Unavailable(_))));
    assert_eq!(service.asked(), 0);
    // Signed out meanwhile: told as soon as it is known whom to tell.
    let said = vm.sign_out().await.unwrap();
    assert!(said.contains("have not heard of it yet"), "{said}");
    assert!(account.left.lock().unwrap().is_empty());
    vm.believes(Standing::Standby);
    vm.look(0).await;
    laptop.believes(Standing::Holder);
    laptop.reads_inbox().await;
    assert!(vm.record().await.is_none() && laptop.record().await.is_none());
}

/// He was started over while a renewed sign-in was only on this computer. What was kept for the
/// account from before is gone with it, and the new one is in this computer's own keychain.
#[tokio::test]
async fn a_renewed_sign_in_reaches_the_account_that_was_started_over() {
    let (service, account, laptop, vm) = two("started-over").await;
    laptop.side.stops_after.store(1, Ordering::SeqCst);
    laptop.dies_looking(SOON).await;
    let renewed = laptop.access();
    assert_ne!(vm.access(), renewed);
    laptop.side.safe.lock().unwrap().clear();
    account.items.lock().unwrap().clear();
    laptop.look(0).await;
    vm.look(0).await;
    assert_eq!(in_account(&account)["record"]["status"], "ok");
    assert_eq!((vm.access(), laptop.access()), (renewed.clone(), renewed));
    assert_eq!(service.asked(), 1, "the used one is not used again");
}

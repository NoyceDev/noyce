//! For the tests of Jake in the account: an account that follows the rules of
//! `supabase/migrations/20261226010000_jake_home.sql` (`supabase/tests/jake_home.test.mjs` shows
//! them on the real database), computers that reach it, and a time that moves only when a test
//! says so.

use super::account::{Seated, Storage, WAITING};
use super::devices_cloud::{CloudError, bytea, hex, unhex};
use super::house::{House, Moment, Seat, World};
use super::sign_ins;
use crate::automation::store;
use chrono::{DateTime, Duration as Span, Utc};
use futures_util::future::BoxFuture;
use noyce_core::jake::keyring::Keyring;
use noyce_core::jake::roster::Member;
use noyce_core::jake::vault::{Item, JakeKey, Message, Read};
use noyce_store::Database;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex, MutexGuard};
use std::time::Duration;
use tokio::sync::{Mutex, Notify};

pub(super) const OWNER: &str = "0f0e0d0c-0b0a-4908-8706-050403020100";

/// Runs a test in a process of its own with a folder of its own: Jake's memory, his files and his
/// passwords are one per process. True in that process, where the test goes on.
pub(super) fn on_its_own(name: &str) -> bool {
    const CHILD: &str = "NOYCE_JAKE_TEST_ALONE";
    if std::env::var_os(CHILD).is_some() {
        return true;
    }
    let home = tempfile::tempdir().unwrap();
    let done = noyce_platform::executables::background_command(std::env::current_exe().unwrap())
        .args(["--exact", name, "--nocapture"])
        .env(CHILD, "1")
        .env("NOYCE_HOME", home.path())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&done.stdout);
    assert!(
        said.contains("1 passed"),
        "{name}: {said}{}",
        String::from_utf8_lossy(&done.stderr)
    );
    false
}

/// The id of a device in these tests.
pub(super) fn id(number: u8) -> String {
    format!("{number:032x}")
}

/// Jake's keys up to a generation.
pub(super) fn ring(generation: u8) -> Keyring {
    let mut ring = Keyring::new(JakeKey::first([1; 32], [9; 32]));
    for next in 2..=generation {
        let key = ring.newest().next([next; 32]).unwrap();
        ring.add(key).unwrap();
    }
    ring
}

/// What a device has that is in. `phones` are the last ones of `devices`.
pub(super) fn seat(me: u8, devices: u8, phones: u8, generation: u8) -> Seated {
    let ring = ring(generation);
    let member = |number: u8| Member {
        id: id(number),
        kind: if number > devices - phones {
            "phone"
        } else {
            "computer"
        }
        .to_owned(),
        name: format!("Device {number}"),
        key: hex(&[number; 32]),
    };
    Seated {
        owner: OWNER.to_owned(),
        me: id(me),
        proof: hex(ring.newest().proof(OWNER).unwrap().as_slice()),
        between: hex(ring.newest().between(OWNER).unwrap().as_slice()),
        ring,
        devices: (1..=devices).map(member).collect(),
        roster_version: i64::from(devices),
        alone_since: None,
    }
}

/// What the account holds.
#[derive(Clone)]
pub(super) struct Kept {
    pub now: DateTime<Utc>,
    pub up: Duration,
    /// The migration is not there.
    pub missing: bool,
    pub computers: Vec<String>,
    pub holder: Option<String>,
    pub epoch: i64,
    pub renewed: Option<DateTime<Utc>>,
    pub released: bool,
    pub position: i64,
    pub swept: i64,
    pub generation: u8,
    pub roster: i64,
    pub items: Vec<(i64, Item)>,
    /// With whether it was taken.
    pub inbox: Vec<(Message, bool)>,
    /// Every request: who, what, and which items it writes.
    pub asked: Vec<(String, String, Vec<String>)>,
}

pub(super) struct Cloud(StdMutex<Kept>);

fn no(word: &str) -> CloudError {
    CloudError::Refused(word.to_owned())
}

impl Cloud {
    /// An account with a key, a number of devices, and nothing of Jake's yet.
    pub(super) fn new(devices: u8, phones: u8) -> Arc<Self> {
        Arc::new(Self(StdMutex::new(Kept {
            now: Utc::now(),
            up: Duration::from_secs(1_000),
            missing: false,
            computers: (1..=devices - phones).map(id).collect(),
            holder: None,
            epoch: 0,
            renewed: None,
            released: true,
            position: 0,
            swept: 0,
            generation: 1,
            roster: i64::from(devices),
            items: Vec::new(),
            inbox: Vec::new(),
            asked: Vec::new(),
        })))
    }

    pub(super) fn kept(&self) -> MutexGuard<'_, Kept> {
        self.0.lock().unwrap()
    }

    pub(super) fn pass(&self, time: Duration) {
        let mut kept = self.kept();
        kept.now += Span::from_std(time).unwrap();
        kept.up += time;
    }

    /// What was asked since this was called last, by one device.
    pub(super) fn asked(&self, who: &str) -> Vec<String> {
        let mut kept = self.kept();
        let all = std::mem::take(&mut kept.asked);
        let (his, others) = all.into_iter().partition(|it| it.0 == who);
        kept.asked = others;
        let his: Vec<(String, String, Vec<String>)> = his;
        his.into_iter().map(|it| it.1).collect()
    }

    /// The items as a device with the newest key reads them, by name. Deleted ones are not in it.
    pub(super) fn read(&self) -> std::collections::BTreeMap<String, Value> {
        let kept = self.kept();
        let ring = ring(kept.generation);
        let read = |item: &Item| match ring.read_item(OWNER, item, None, 9) {
            Ok(Read::New {
                content: Some(content),
                ..
            }) => {
                let mut content: Value = serde_json::from_slice(&content).unwrap();
                Some((
                    content["name"].as_str().unwrap().to_owned(),
                    content["value"].take(),
                ))
            }
            _ => None,
        };
        kept.items.iter().filter_map(|it| read(&it.1)).collect()
    }

    /// Writes an item as another device of the person would, with content of any kind.
    pub(super) fn write(&self, name: &str, value: Option<&Value>, format: u32) {
        let mut kept = self.kept();
        let ring = ring(kept.generation);
        let hashed = ring.newest().item_name(name).unwrap();
        let old = kept.items.iter().find(|it| it.1.name == hashed).cloned();
        let seen = old.map(|it| match ring.read_item(OWNER, &it.1, None, 9).unwrap() {
            Read::New { seen, .. } | Read::Newer { seen } => seen,
            Read::Same => unreachable!(),
        });
        let content = value.map(|it| json!({"name": name, "value": it, "by": id(9)}).to_string());
        let content = content.as_ref().map(String::as_bytes);
        let salt = [kept.position.to_le_bytes()[0]; 16];
        let written = ring.write_item(OWNER, name, seen.as_ref(), format, salt, content);
        kept.put(written.unwrap().0);
    }

    /// Leaves a message as a phone does.
    pub(super) fn leave(&self, from: u8, number: u8, content: &Value) -> String {
        self.leave_as(from, number, 1, content)
    }

    /// The same from a Noyce that writes `format`.
    pub(super) fn leave_as(&self, from: u8, number: u8, format: u32, content: &Value) -> String {
        let mut kept = self.kept();
        let ring = ring(kept.generation);
        let content = content.to_string();
        let message = ring.newest().seal_message(
            OWNER,
            &id(number),
            &id(from),
            format,
            [number; 16],
            content.as_bytes(),
        );
        kept.inbox.push((message.unwrap(), false));
        id(number)
    }

    /// `noyce_jake_start_over`, and the first key of the computer that did it.
    pub(super) fn starts_over(&self, who: &str) {
        let mut kept = self.kept();
        kept.holder = None;
        kept.epoch += 1;
        kept.generation += 1;
        kept.items.clear();
        kept.inbox.clear();
        kept.swept = kept.position;
        kept.computers = vec![who.to_owned()];
        kept.roster = 1;
    }

    pub(super) fn waiting(&self) -> usize {
        self.kept().inbox.iter().filter(|it| !it.1).count()
    }
}

impl Kept {
    fn put(&mut self, item: Item) {
        self.position += 1;
        self.items.retain(|it| it.1.name != item.name);
        self.items.push((self.position, item));
    }

    fn lately(&self) -> bool {
        self.renewed
            .is_some_and(|it| self.now - it < Span::seconds(30))
    }

    fn told(&self) -> Value {
        json!({
            "holder": self.holder, "epoch": self.epoch, "released": self.released,
            "age_ms": self.renewed.map(|it| (self.now - it).num_milliseconds()),
            "position": self.position, "swept": self.swept, "generation": self.generation,
            "roster_version": self.roster,
            "waiting": self.inbox.iter().filter(|it| !it.1).count(),
        })
    }

    fn holds(&self, epoch: &Value) -> Result<(), CloudError> {
        let his = self.holder.is_some() && *epoch == self.epoch;
        his.then_some(()).ok_or_else(|| no("old_epoch"))
    }

    fn take_in(&mut self, id: &Value) -> bool {
        let waits = self.inbox.iter_mut().find(|it| !it.1 && it.0.id == *id);
        waits.map(|it| it.1 = true).is_some()
    }

    fn put_all(&mut self, items: &[Value]) -> Result<(), CloudError> {
        if items.is_empty() || items.len() > 200 {
            return Err(no("incomplete"));
        }
        for it in items {
            let item = Item {
                name: it["name"].as_str().unwrap().to_owned(),
                version: it["previous"].as_i64().unwrap() + 1,
                generation: it["generation"].as_i64().unwrap(),
                format: u32::try_from(it["format"].as_u64().unwrap()).unwrap(),
                deleted: it["deleted"].as_bool().unwrap(),
                sealed: unhex(it["sealed"].as_str().unwrap()).unwrap(),
            };
            if item.generation != i64::from(self.generation) {
                return Err(no("old_generation"));
            }
            if !it["inbox"].is_null() && !self.take_in(&it["inbox"]) {
                return Err(no("already_taken"));
            }
            let old = self.items.iter().find(|it| it.1.name == item.name);
            if old.map_or(0, |it| it.1.version) + 1 != item.version {
                return Err(no("wrong_version"));
            }
            if old.is_some_and(|it| it.1.format > item.format) {
                return Err(no("newer_format"));
            }
            self.put(item);
        }
        self.renewed = Some(self.now);
        Ok(())
    }

    fn run(&mut self, name: &str, with: &Value) -> Result<Value, CloudError> {
        if self.missing {
            return Err(CloudError::NotSetUp);
        }
        let proof = ring(self.generation).newest().proof(OWNER).unwrap();
        if with["p_proof"] != bytea(&hex(proof.as_slice())) {
            return Err(CloudError::Unproven);
        }
        let epoch = &with["p_epoch"];
        match name {
            "noyce_jake_home" => {}
            "noyce_jake_beat" => {
                self.holds(epoch)?;
                self.renewed = Some(self.now);
            }
            "noyce_jake_take" => {
                let device = with["p_device"].as_str().unwrap().to_owned();
                if *epoch != self.epoch {
                    return Err(no("old_epoch"));
                }
                if self.holder.as_ref() != Some(&device) && !self.released && self.lately() {
                    return Err(no("held"));
                }
                if !self.computers.contains(&device) {
                    return Err(no("not_a_computer"));
                }
                self.epoch += 1;
                self.holder = Some(device);
                self.released = false;
                self.renewed = Some(self.now);
                return Ok(json!(self.epoch));
            }
            "noyce_jake_release" => {
                if self.holds(epoch).is_ok() {
                    self.holder = None;
                    self.released = true;
                    self.renewed = Some(self.now);
                }
                return Ok(Value::Null);
            }
            "noyce_jake_put_all" => {
                self.holds(epoch)?;
                self.put_all(with["p_items"].as_array().unwrap())?;
                return Ok(json!(self.position));
            }
            "noyce_jake_taken" => {
                self.holds(epoch)?;
                return Ok(json!(self.take_in(&with["p_id"])));
            }
            "noyce_jake_send" => {
                let id = with["p_id"].as_str().unwrap().to_owned();
                if with["p_generation"] != self.generation {
                    return Err(no("old_generation"));
                }
                let new = self.inbox.iter().all(|it| it.0.id != id);
                if new {
                    let message = Message {
                        id,
                        from: with["p_device"].as_str().unwrap().to_owned(),
                        generation: i64::from(self.generation),
                        format: 1,
                        sealed: unhex(with["p_sealed"].as_str().unwrap()).unwrap(),
                    };
                    self.inbox.push((message, false));
                }
                return Ok(json!(new));
            }
            other => unreachable!("the account has no {other}"),
        }
        Ok(self.told())
    }
}

/// The way of one computer to the account.
pub(super) struct Line {
    pub cloud: Arc<Cloud>,
    pub who: String,
    /// Nothing gets through.
    pub cut: AtomicBool,
    /// The answer to the next call of this name does not come back.
    pub loses: StdMutex<Option<&'static str>>,
    /// Noyce is killed with the request after so many, before or after the account did it.
    pub dies: StdMutex<Option<(usize, bool)>>,
    pub dead: Notify,
    /// What the account goes through right after the next items were read.
    pub then: StdMutex<Option<Then>>,
}

type Then = Box<dyn FnOnce(&mut Kept) + Send>;

impl Line {
    pub(super) fn new(cloud: &Arc<Cloud>, who: u8) -> Arc<Self> {
        Arc::new(Self {
            cloud: Arc::clone(cloud),
            who: id(who),
            cut: AtomicBool::new(false),
            loses: StdMutex::default(),
            dies: StdMutex::default(),
            dead: Notify::new(),
            then: StdMutex::default(),
        })
    }

    async fn die(&self) -> ! {
        self.dead.notify_one();
        std::future::pending().await
    }

    async fn ask<T>(
        &self,
        name: &str,
        items: Vec<String>,
        work: impl FnOnce(&mut Kept) -> Result<T, CloudError>,
    ) -> Result<T, CloudError> {
        let dies = {
            let mut dies = self.dies.lock().unwrap();
            let now = dies.take_if(|it| it.0 == 0).map(|it| it.1);
            if let Some(left) = dies.as_mut() {
                left.0 -= 1;
            }
            now
        };
        if dies == Some(false) {
            self.die().await;
        }
        if self.cut.load(Ordering::Relaxed) {
            return Err(CloudError::Failed);
        }
        let done = {
            let mut kept = self.cloud.kept();
            kept.asked.push((self.who.clone(), name.to_owned(), items));
            let before = kept.clone();
            let done = work(&mut kept);
            if done.is_err() {
                *kept = before;
            }
            let then = self.then.lock().unwrap().take_if(|_| name == "items");
            if let Some(then) = then {
                then(&mut kept);
            }
            done
        };
        if dies == Some(true) {
            self.die().await;
        }
        if self
            .loses
            .lock()
            .unwrap()
            .take_if(|it| *it == name)
            .is_some()
        {
            return Err(CloudError::Failed);
        }
        done
    }
}

impl Storage for Line {
    fn call<'a>(
        &'a self,
        name: &'a str,
        with: Value,
        _: Duration,
    ) -> BoxFuture<'a, Result<Value, CloudError>> {
        let items = with["p_items"].as_array().into_iter().flatten();
        let items = items
            .map(|it| it["name"].as_str().unwrap().to_owned())
            .collect();
        Box::pin(self.ask(name, items, move |kept| kept.run(name, &with)))
    }

    fn items(
        &self,
        after: i64,
        most: usize,
    ) -> BoxFuture<'_, Result<Vec<(i64, Item)>, CloudError>> {
        Box::pin(self.ask("items", Vec::new(), move |kept| {
            let mut all = kept.items.clone();
            all.retain(|it| it.0 > after);
            all.sort_by_key(|it| it.0);
            all.truncate(most);
            Ok(all)
        }))
    }

    fn waiting(&self, skip: usize) -> BoxFuture<'_, Result<Vec<Message>, CloudError>> {
        Box::pin(self.ask("waiting", Vec::new(), move |kept| {
            let waits = kept.inbox.iter().filter(|it| !it.1);
            let waits = waits.skip(skip).take(WAITING);
            Ok(waits.map(|it| it.0.clone()).collect())
        }))
    }
}

/// The rest of Noyce on one computer.
pub(super) struct Here {
    cloud: Arc<Cloud>,
    db: Arc<Mutex<Database>>,
    pub seat: StdMutex<Seat>,
    /// How far its clock is off, and how long it slept in all.
    pub clock: StdMutex<Span>,
    pub slept: StdMutex<Duration>,
    pub copy: AtomicBool,
    pub busy: AtomicBool,
    pub owner: StdMutex<String>,
    /// Nothing new can be kept here.
    pub full: AtomicBool,
    /// The profile whose sign-ins it shares, in the tests of those.
    pub profile: StdMutex<Option<String>>,
    /// What it was told to do.
    pub did: StdMutex<Vec<String>>,
}

impl Here {
    fn note(&self, what: impl Into<String>) {
        self.did.lock().unwrap().push(what.into());
    }

    /// How often it was told to do this.
    pub(super) fn count(&self, what: &str) -> usize {
        self.did
            .lock()
            .unwrap()
            .iter()
            .filter(|it| *it == what)
            .count()
    }
}

impl World for Here {
    fn now(&self) -> Moment {
        let kept = self.cloud.kept();
        Moment {
            at: kept.now + *self.clock.lock().unwrap(),
            up: kept.up.saturating_sub(*self.slept.lock().unwrap()),
        }
    }

    fn seat(&self) -> Seat {
        self.seat.lock().unwrap().clone()
    }

    fn owner(&self) -> Option<String> {
        Some(self.owner.lock().unwrap().clone())
    }

    fn follow_key(&self) {
        self.note("follow");
    }

    fn is_copy(&self) -> bool {
        self.copy.load(Ordering::Relaxed)
    }

    fn no_copy(&self) {
        self.copy.store(false, Ordering::Relaxed);
    }

    fn set_up(&self) -> BoxFuture<'_, ()> {
        self.note("set_up");
        Box::pin(async {})
    }

    fn idle(&self) -> BoxFuture<'_, bool> {
        let idle = !self.busy.load(Ordering::Relaxed);
        Box::pin(async move { idle })
    }

    fn arrive(&self, first: bool) -> BoxFuture<'_, ()> {
        self.note(if first { "arrive first" } else { "arrive" });
        Box::pin(async {})
    }

    fn begin(&self) {
        self.note("begin");
    }

    fn end(&self) -> BoxFuture<'_, ()> {
        self.note("end");
        Box::pin(async {})
    }

    fn pack<'a>(&'a self, to: Option<&'a str>) -> BoxFuture<'a, Result<(), String>> {
        self.note(format!("pack {}", to.unwrap_or_default()));
        Box::pin(async { Ok(()) })
    }

    fn free(&self) -> BoxFuture<'_, ()> {
        self.note("free");
        Box::pin(async {})
    }

    fn say<'a>(&'a self, message: &'a Value, _: bool) -> BoxFuture<'a, Result<String, String>> {
        Box::pin(async move {
            let word = |key: &str| message[key].as_str().unwrap_or_default().to_owned();
            let (id, text) = (word("id"), word("text"));
            if self.full.load(Ordering::Relaxed) {
                return Err("The disk is full.".to_owned());
            }
            self.note(format!("say {id}"));
            let name = id.clone();
            store(&self.db, move |db| {
                db.jake_add_message(&id, &text, Utc::now())
            })
            .await?;
            Ok(name)
        })
    }

    fn left(&self, last: bool) -> BoxFuture<'_, Result<(), String>> {
        self.note(format!("left {last}"));
        let profile = self.profile.lock().unwrap().clone();
        Box::pin(async move {
            match profile {
                Some(profile) => sign_ins::left(&self.db, &profile, last).await,
                None => Ok(()),
            }
        })
    }

    fn ask(&self, from: String, request: Value, far: bool) -> BoxFuture<'_, ()> {
        let profile = self.profile.lock().unwrap().clone();
        if let Some(profile) = profile.filter(|_| request["type"] == "jake_sign_in") {
            return Box::pin(async move {
                let taken = sign_ins::asked(&self.db, &profile, &request).await;
                self.note(format!("sign-in {}", taken.is_ok()));
            });
        }
        self.note(format!(
            "ask {} {from} {far}",
            request["op"].as_str().unwrap_or_default()
        ));
        Box::pin(async {})
    }
}

/// One of the person's computers with Noyce on it.
pub(super) struct Computer {
    pub house: Arc<House>,
    pub db: Arc<Mutex<Database>>,
    pub line: Arc<Line>,
    pub world: Arc<Here>,
}

impl Computer {
    /// Computer `me` of so many devices, with nothing of Jake's yet.
    pub(super) async fn new(cloud: &Arc<Cloud>, me: u8, devices: u8, phones: u8) -> Self {
        let db = Arc::new(Mutex::new(Database::open_in_memory().unwrap()));
        let line = Line::new(cloud, me);
        let world = Arc::new(Here {
            cloud: Arc::clone(cloud),
            db: Arc::clone(&db),
            seat: StdMutex::new(Seat::In(Arc::new(seat(me, devices, phones, 1)))),
            clock: StdMutex::new(Span::zero()),
            slept: StdMutex::default(),
            copy: AtomicBool::new(false),
            busy: AtomicBool::new(false),
            owner: StdMutex::new(OWNER.to_owned()),
            full: AtomicBool::new(false),
            profile: StdMutex::default(),
            did: StdMutex::default(),
        });
        let it = Self::start(db, line, world).await;
        it.change(|db| {
            let mut settings = db.jake_settings().unwrap();
            (settings.met, settings.enabled) = (true, true);
            db.jake_set_settings(&settings).unwrap();
        })
        .await;
        it
    }

    async fn start(db: Arc<Mutex<Database>>, line: Arc<Line>, world: Arc<Here>) -> Self {
        let house = House::new(db.clone(), line.clone(), world.clone()).await;
        Self {
            house: Arc::new(house.unwrap()),
            db,
            line,
            world,
        }
    }

    /// Noyce is started again: only what is on the disk is left.
    pub(super) async fn again(self) -> Self {
        *self.line.dies.lock().unwrap() = None;
        Self::start(self.db, self.line, self.world).await
    }

    /// Changes something of his, as the rest of Noyce does.
    pub(super) async fn change<T>(&self, work: impl FnOnce(&Database) -> T) -> T {
        let done = work(&*self.db.lock().await);
        self.house.touched();
        done
    }

    pub(super) async fn hears(&self, text: &str) {
        self.change(|db| db.jake_add_message(text, text, Utc::now()).unwrap())
            .await;
    }

    pub(super) async fn knows(&self, text: &str) -> bool {
        self.db.lock().await.jake_message_exists(text).unwrap()
    }

    pub(super) async fn rows(&self) -> std::collections::BTreeMap<String, Value> {
        self.db.lock().await.jake_rows().unwrap()
    }

    /// What Noyce does every second. False when it was killed in it.
    pub(super) async fn second(&self) -> bool {
        tokio::select! {
            biased;
            () = self.line.dead.notified() => false,
            () = async {
                self.house.tick().await;
                self.house.carry().await;
            } => true,
        }
    }

    pub(super) fn sit(&self, seat: Seat) {
        *self.world.seat.lock().unwrap() = seat;
    }

    pub(super) fn cut(&self, cut: bool) {
        self.line.cut.store(cut, Ordering::Relaxed);
    }
}

/// Lets time pass on these computers. They never both have him.
pub(super) async fn run(cloud: &Arc<Cloud>, on: &[&Computer], secs: u64) {
    for _ in 0..secs {
        cloud.pass(Duration::from_secs(1));
        for it in on {
            assert!(it.second().await, "nobody killed it");
        }
        let here = on.iter().filter(|it| it.house.here()).count();
        assert!(here < 2, "two computers have him");
    }
}

/// How many seconds pass until `ready`. Fails after ten minutes.
pub(super) async fn until(
    cloud: &Arc<Cloud>,
    on: &[&Computer],
    ready: impl AsyncFn() -> bool,
) -> u64 {
    let mut secs = 0;
    while !ready().await {
        assert!(secs < 600, "it did not come to that in ten minutes");
        run(cloud, on, 1).await;
        secs += 1;
    }
    secs
}

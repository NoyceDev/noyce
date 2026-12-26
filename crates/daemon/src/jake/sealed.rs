//! Jake over Remote, once he is set up in the account.
//!
//! Remote lets a phone or browser in because it is signed in to the account, and the keys of that
//! connection pass through the account. So whoever runs the account, or signs in to it, may be the
//! one that asks. Being let in by Remote therefore shows nothing about Jake: what is his goes only
//! to a device that has his key of the current generation, and it goes sealed with that key.
//!
//! A device asks for a session (`open`), which belongs to the device Remote knows it as, and seals
//! every request of that session with Jake's newest key for the session and a number it counts up
//! ([`Keyring::seal_exchange`]). This computer opens it, answers as it answers any request, and
//! seals the answer for the same number. Whoever sits in the middle reads neither, cannot ask in
//! the device's place, cannot use a request twice and cannot use it on another link. A request
//! under an older key is refused: a removed device has only those, so it loses Jake when this
//! computer learns of the removal, also on a link that is open.
//!
//! The rest of the daemon asks one question, [`closed`]: may what is Jake's go to whoever asks
//! right now? Without a set-up in the account that is the switch "On my phone", as before.
//!
//! What this does not cover: a device that Remote lets drive a chat or a terminal of this computer
//! acts there as the person. See `docs/remote-threat-model.md`.

use super::account::Seated;
use super::control::NOT_ON_PHONE;
use super::devices::{self, Asked};
use super::house::Seat;
use crate::remote::{CommandOrigin, dispatch_with_origin};
use chrono::Utc;
use noyce_core::jake::keyring::{Exchange, Keyring, Side};
use noyce_store::{Database, PushKey};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use tokio::sync::Mutex;

/// Said to a device that Remote let in and that did not show Jake's key. A Noyce from before this
/// shows it as it is, so it also says where the code is and what to do when it is not there.
pub(crate) const NEEDS_KEY: &str = "Only your devices that have Jake's key can read him. On this device, open Jake's settings, show a code under Computers and phones, and type it on a computer that has him. If you do not see that there, update Noyce on this device first.";
/// Said when this computer had Jake's key and was removed, or could not follow to the newest one.
pub(crate) const NOT_HERE: &str = "This computer cannot read Jake at the moment. On it, open Settings, Jake, Computers and phones.";
pub(super) const OLD_KEY: &str =
    "Jake's key has changed. This device has to get the new one first.";
pub(super) const NO_SESSION: &str =
    "This computer does not know that request of Jake's. Ask again.";
pub(super) const NOT_HIS: &str = "That is not asked under Jake's key.";
const NO_PUSH_KEY: &str = "That is no notification key.";

/// The first bytes of everything sealed here. A question about Jake's devices is sealed with the
/// same key for numbers of the same shape (`devices.rs`); with this in front, neither opens as the
/// other.
pub(super) const DOMAIN: &[u8] = b"noyce-jake-remote-v1\n";

/// How many sessions one device has at most, and all devices together.
pub(super) const OF_ONE: usize = 8;
const SESSIONS: usize = 64;
/// How long a session lives without a request, in seconds.
pub(super) const IDLE: i64 = 12 * 3600;
/// How many numbers of a session are remembered. Requests may arrive in another order than they
/// were counted in, so an older number is good as long as it is among these and was not used.
pub(super) const WINDOW: usize = 512;
/// How often at most this computer asks the account because a device names a newer key, in
/// seconds.
const LOOKS: i64 = 10;
const READERS_FILE: &str = "jake-push-readers.json";

tokio::task_local! {
    /// Whether the request that is being answered came sealed with Jake's newest key.
    static SEALED: bool;
}

#[cfg(test)]
tokio::task_local! {
    /// In a test: what this computer is to Jake's key, as `(account, Keyring::stored)`. `None`: he
    /// is not in the account here. No keys: it was removed.
    pub(crate) static HELD: Option<(String, Option<String>)>;
}

/// Jake's key on this computer, when he is set up in the account.
pub(super) enum Held {
    /// He is not in the account here: nobody is signed in, or this computer never took his key.
    No,
    /// It had his key and was removed, cannot follow to the newest one, or is signed in to
    /// another account than the one it has his key of.
    Stopped,
    /// The account and the keys.
    Keys(Arc<Seated>),
}

fn held() -> Held {
    #[cfg(test)]
    if let Ok(here) = HELD.try_with(Clone::clone) {
        let Some((owner, stored)) = here else {
            return Held::No;
        };
        let ring = stored.and_then(|keys| Keyring::from_stored(&keys).ok());
        return ring.map_or(Held::Stopped, |ring| {
            Held::Keys(Arc::new(Seated {
                owner,
                me: String::new(),
                ring,
                proof: String::new(),
                between: String::new(),
                devices: Vec::new(),
                roster_version: 0,
                alone_since: None,
            }))
        });
    }
    // Read from its files only when they changed.
    held_by(devices::seat())
}

pub(super) fn held_by(seat: Seat) -> Held {
    match seat {
        Seat::SignedOut | Seat::Without => Held::No,
        Seat::Other | Seat::Left | Seat::Removed | Seat::Cannot => Held::Stopped,
        Seat::In(seated) => Held::Keys(seated),
    }
}

/// Whether Jake is set up in the account on this computer, so that over Remote only a device with
/// his key reads him. His settings say which of the two holds next to the switch "On my phone".
pub(super) fn in_account() -> bool {
    !matches!(held(), Held::No)
}

/// Whether the request that is being answered in this task came sealed with Jake's newest key.
pub(crate) fn came_sealed() -> bool {
    SEALED.try_with(|it| *it).unwrap_or(false)
}

/// `work` for a task of its own, which answers for whoever asked: sealed stays sealed.
pub(crate) fn carried<F: Future>(work: F) -> impl Future<Output = F::Output> {
    let sealed = came_sealed();
    #[cfg(test)]
    let held = HELD.try_with(Clone::clone).ok();
    async move {
        #[cfg(test)]
        let work = async move {
            match held {
                Some(held) => HELD.scope(held, work).await,
                None => work.await,
            }
        };
        if sealed {
            SEALED.scope(true, work).await
        } else {
            work.await
        }
    }
}

/// Why nothing of Jake's goes to the device that asks over Remote, or `None` when it may.
/// `sealed`: its request came sealed with his newest key ([`came_sealed`]). `on_phone`: the switch
/// in his settings, which stays on top of everything else.
pub(crate) fn closed(sealed: bool, on_phone: bool) -> Option<&'static str> {
    // A VM has no screen to choose the switch at.
    if !on_phone && !crate::byovm::is_headless_mode() {
        return Some(NOT_ON_PHONE);
    }
    match held() {
        Held::No => None,
        Held::Stopped => Some(NOT_HERE),
        Held::Keys(..) if sealed => None,
        Held::Keys(..) => Some(NEEDS_KEY),
    }
}

/// [`closed`] with the switch read from the database.
pub(crate) fn closed_for(db: &Database, sealed: bool) -> Option<&'static str> {
    closed(sealed, db.jake_settings().is_ok_and(|jake| jake.on_phone))
}

/// What a device can tell a refusal by, whatever words come with it.
pub(crate) fn code_of(message: &str) -> Option<&'static str> {
    match message {
        NEEDS_KEY => Some("jake_key_needed"),
        OLD_KEY => Some("jake_key_behind"),
        NO_SESSION => Some("jake_session"),
        NOT_HERE => Some("jake_closed"),
        _ => None,
    }
}

fn refusal(message: &str, generation: i64) -> Value {
    json!({
        "type": "error", "request_type": "jake", "message": message,
        "code": code_of(message), "generation": generation,
    })
}

/// One session of one device.
#[derive(Debug)]
struct Session {
    /// The device Remote knows the link by. No other link can use the session.
    device: String,
    /// The first half of every number of this session, once a request opened with it.
    prefix: Option<String>,
    /// Numbers up to here are too old to tell whether they were used.
    floor: u64,
    seen: BTreeSet<u64>,
    used: i64,
}

/// The sessions this computer gave out, by their number.
#[derive(Debug, Default)]
pub(super) struct Sessions(BTreeMap<String, Session>);

impl Sessions {
    pub(super) fn open(&mut self, id: String, device: &str, now: i64) {
        self.0.retain(|_, it| it.used + IDLE > now);
        let oldest = |all: &BTreeMap<String, Session>, of: Option<&str>| {
            let mine = all
                .iter()
                .filter(|(_, it)| of.is_none_or(|of| it.device == of));
            mine.min_by_key(|(_, it)| it.used).map(|(id, _)| id.clone())
        };
        // The oldest go: of this device first, so one that asks in a loop takes nobody's room.
        while self.0.values().filter(|it| it.device == device).count() >= OF_ONE {
            let Some(gone) = oldest(&self.0, Some(device)) else {
                break;
            };
            self.0.remove(&gone);
        }
        while self.0.len() >= SESSIONS {
            let Some(gone) = oldest(&self.0, None) else {
                break;
            };
            self.0.remove(&gone);
        }
        let session = Session {
            device: device.to_owned(),
            prefix: None,
            floor: 0,
            seen: BTreeSet::new(),
            used: now,
        };
        self.0.insert(id, session);
    }

    /// Whether this device has that session, so that it is worth opening what came for it.
    pub(super) fn has(&mut self, id: &str, device: &str, now: i64) -> bool {
        self.0.retain(|_, it| it.used + IDLE > now);
        self.0.get(id).is_some_and(|it| it.device == device)
    }

    /// Whether `number` is new in this session of this device. Asking uses it up: a request is
    /// answered once. The first number fixes the half that every later one begins with.
    pub(super) fn take(&mut self, id: &str, device: &str, number: &str, now: i64) -> bool {
        let Some(session) = self.0.get_mut(id).filter(|it| it.device == device) else {
            return false;
        };
        let Some((prefix, count)) = parts(number) else {
            return false;
        };
        let fits = session.prefix.as_deref().is_none_or(|it| it == prefix)
            && count > session.floor
            && session.seen.insert(count);
        if !fits {
            return false;
        }
        session.prefix.get_or_insert_with(|| prefix.to_owned());
        while session.seen.len() > WINDOW {
            session.floor = session.seen.pop_first().unwrap_or(session.floor);
        }
        session.used = now;
        true
    }

    /// Ends every session of a device, for when it showed a key that is not the newest.
    pub(super) fn end(&mut self, device: &str) {
        self.0.retain(|_, it| it.device != device);
    }
}

/// The two halves of a device's number: what it chose for the session, and its count. 32 hex
/// digits together, as every number of an exchange.
fn parts(number: &str) -> Option<(&str, u64)> {
    let hex = crate::account_devices::is_hex(number, 32);
    let (prefix, count) = hex.then(|| number.split_at(16))?;
    Some((prefix, u64::from_str_radix(count, 16).ok()?))
}

static GIVEN: StdMutex<Sessions> = StdMutex::new(Sessions(BTreeMap::new()));
static LOOKED: AtomicI64 = AtomicI64::new(0);

/// The key a phone opens Jake's words in a notification with. It is a key of the phone's own for
/// this, made for one generation of his key, and it comes only inside a request sealed with that
/// key: the key a phone gives for every chat's notifications goes to whatever answers as a
/// computer, so his words are never sealed for that one. It is kept as it came, inside that
/// request: a computer that has his key no more, however that came, opens none of what it kept,
/// and nobody who reads its disk does. It cannot be printed.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Vouched {
    /// Jake's generation it was handed over under.
    generation: i64,
    /// The number this computer gave out for the request.
    computer: String,
    /// The number the phone made for it.
    phone: String,
    /// The request, as the phone sealed it with his key.
    sealed: String,
}

impl Vouched {
    /// What is kept of a sealed request that handed a key over under `generation`.
    pub(super) fn of(request: &Value, generation: i64) -> Self {
        let word = |key: &str| request[key].as_str().unwrap_or_default().to_owned();
        Self {
            generation,
            computer: word("computer"),
            phone: word("phone"),
            sealed: word("sealed"),
        }
    }

    /// The key inside, for a computer whose newest key of his is the one it came under.
    fn key(&self, owner: &str, ring: &Keyring) -> Option<String> {
        let with = Exchange {
            computer: self.computer.clone(),
            phone: self.phone.clone(),
        };
        let inner = unsealed(owner, ring, self.generation, &with, &self.sealed)?;
        handed(&inner, self.generation).map(str::to_owned)
    }
}

/// What is inside a request that a phone sealed with Jake's newest key, of `generation`, for the
/// numbers of `with`. Nothing for anything else.
fn unsealed(
    owner: &str,
    ring: &Keyring,
    generation: i64,
    with: &Exchange,
    sealed: &str,
) -> Option<Value> {
    let sealed = crate::plugins::decode_base64(sealed)?;
    let inside = ring
        .open_exchange(owner, generation, Side::Phone, with, &sealed)
        .ok()?;
    let his = inside.strip_prefix(DOMAIN)?;
    serde_json::from_slice(his).ok()
}

/// The key for his words that an opened request hands over: one the phone made for the key of
/// his of `generation`. One made for a key of before went to every device that had that key.
fn handed(inner: &Value, generation: i64) -> Option<&str> {
    let key = inner["key"].as_str()?;
    let his = inner["type"] == "jake"
        && inner["op"] == "push_key"
        && inner["generation"].as_i64() == Some(generation);
    (his && crate::account_devices::is_hex(key, 64)).then_some(key)
}

/// By the device Remote knows the phone as.
pub(super) type Readers = BTreeMap<String, Vouched>;

fn readers_path() -> PathBuf {
    noyce_platform::noyce_home().join(READERS_FILE)
}

pub(super) fn load_readers(path: &Path) -> Readers {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Keeps what `device` handed over under his key, in a file only its owner reads.
pub(super) fn vouch(path: &Path, device: &str, came: Vouched) {
    let mut all = load_readers(path);
    // What came under a key of before seals nothing any more.
    all.retain(|_, it| it.generation >= came.generation);
    all.insert(device.to_owned(), came);
    // Not saved means his words wait for the phone's next connection.
    let saved = serde_json::to_vec(&all)
        .ok()
        .is_some_and(|bytes| noyce_platform::write_private_file(path, &bytes).is_ok());
    if !saved {
        tracing::warn!("could not save which phones get Jake's notifications");
    }
}

/// What Jake's words are sealed with, for each phone of `keys` that handed a key over sealed with
/// the newest key of his in `ring`: that key, under the name the account's server knows the
/// phone's notifications by. The key of `keys` itself came in the open and may be anybody's, so a
/// phone that handed over that very one gets no words.
pub(super) fn vouched_of(
    all: &Readers,
    owner: &str,
    ring: &Keyring,
    keys: &[PushKey],
) -> Vec<PushKey> {
    let his = |open: &PushKey| {
        let own = all.get(&open.device)?.key(owner, ring)?;
        (own != open.key).then(|| PushKey {
            device: open.device.clone(),
            kid: open.kid.clone(),
            key: own,
        })
    };
    keys.iter().filter_map(his).collect()
}

/// The push keys the words of a notice of Jake's are sealed for: all of them while he is not in
/// the account, and otherwise only the keys that phones handed over sealed with his key of the
/// current generation.
pub(crate) fn push_keys(keys: &[PushKey]) -> Vec<PushKey> {
    match held() {
        Held::No => keys.to_vec(),
        Held::Stopped => Vec::new(),
        Held::Keys(seated) => {
            let readers = load_readers(&readers_path());
            vouched_of(&readers, &seated.owner, &seated.ring, keys)
        }
    }
}

/// What a sealed request may ask for: Jake himself (the key his words in a notification are
/// sealed for is handed over as one of his, [`answer`]), the files of his conversation, and the
/// lists his cards and notices are in. Everything else is asked as before.
pub(super) fn covers(inner: &Value) -> bool {
    match inner["type"].as_str().unwrap_or_default() {
        "jake" => !matches!(inner["op"].as_str(), Some("open" | "sealed")),
        "approvals" | "approval" | "activity_feed" | "notices" => true,
        "upload_attachment" | "repo_file" | "read_document" | "read_media" => {
            inner["session_id"] == super::chat::HERE
        }
        _ => false,
    }
}

/// Answers `{"type":"jake",...}` from the device Remote knows as `device`.
pub(crate) async fn command(db: &Arc<Mutex<Database>>, request: Value, device: &str) -> Value {
    let op = request["op"].as_str().unwrap_or_default().to_owned();
    let seated = match held() {
        Held::Keys(seated) => seated,
        Held::Stopped if op == "open" => return refusal(NOT_HERE, 0),
        // He is not in the account here, so there is nothing to seal with: as before.
        Held::No if op == "open" => return json!({"type": "jake", "session": null}),
        // [`closed`] answers.
        _ => return Box::pin(dispatch_with_origin(db, request, CommandOrigin::Remote)).await,
    };
    let generation = seated.ring.generation();
    match op.as_str() {
        "open" => open(device, generation),
        "sealed" => sealed(db, seated, &request, device).await,
        _ => {
            // Without the key only the switch is said, when that is what is in the way.
            let on_phone = db.lock().await.jake_settings().is_ok_and(|it| it.on_phone);
            let why = closed(false, on_phone).unwrap_or(NEEDS_KEY);
            refusal(why, generation)
        }
    }
}

/// A new session for this device. Its number is no secret: only a request sealed with Jake's key
/// counts in it.
fn open(device: &str, generation: i64) -> Value {
    let mut id = [0; 16];
    if getrandom::fill(&mut id).is_err() {
        return refusal(NO_SESSION, generation);
    }
    let id = super::devices_cloud::hex(&id);
    if let Ok(mut all) = GIVEN.lock() {
        all.open(id.clone(), device, Utc::now().timestamp());
    }
    json!({"type": "jake", "session": id, "generation": generation})
}

/// The newest keys after this computer asked the account, for a device that names a newer key
/// than it has. At most every [`LOOKS`] seconds, however often it is asked.
async fn looked(db: &Arc<Mutex<Database>>, seated: Arc<Seated>) -> Option<Arc<Seated>> {
    let now = Utc::now().timestamp();
    let last = LOOKED.load(Ordering::Relaxed);
    let turn = now >= last + LOOKS
        && LOOKED
            .compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok();
    if !turn {
        return Some(seated);
    }
    let look = json!({"type": "jake_devices", "op": "look"});
    devices::command(db, &look, Asked::Here).await;
    match held() {
        Held::Keys(newer) => Some(newer),
        _ => None,
    }
}

/// Opens one sealed request, answers it and seals the answer.
async fn sealed(
    db: &Arc<Mutex<Database>>,
    mut seated: Arc<Seated>,
    request: &Value,
    device: &str,
) -> Value {
    let word = |key: &str| request[key].as_str().unwrap_or_default();
    let with = Exchange {
        computer: word("computer").to_owned(),
        phone: word("phone").to_owned(),
    };
    let asked = request["generation"].as_i64().unwrap_or_default();
    if asked > seated.ring.generation() {
        // This computer may be the one that is behind.
        match looked(db, seated).await {
            Some(newer) => seated = newer,
            None => return refusal(NOT_HERE, 0),
        }
    }
    let (owner, ring) = (seated.owner.as_str(), &seated.ring);
    let generation = ring.generation();
    if asked > generation {
        return refusal(NOT_HERE, generation);
    }
    if asked < generation {
        // A removed device has only older keys: its sessions end here.
        if let Ok(mut all) = GIVEN.lock() {
            all.end(device);
        }
        return refusal(OLD_KEY, generation);
    }
    let now = Utc::now().timestamp();
    let known = GIVEN
        .lock()
        .is_ok_and(|mut all| all.has(&with.computer, device, now));
    if !known {
        return refusal(NO_SESSION, generation);
    }
    let Some(inner) = unsealed(owner, ring, asked, &with, word("sealed")) else {
        return refusal(NEEDS_KEY, generation);
    };
    // Only now: what did not open uses up no number, and what opened is answered once.
    let fresh = GIVEN
        .lock()
        .is_ok_and(|mut all| all.take(&with.computer, device, &with.phone, now));
    if !fresh {
        return refusal(NO_SESSION, generation);
    }
    let reply = answer(db, inner, device, generation, request).await;
    let mut salt = [0; 16];
    let sealed = getrandom::fill(&mut salt).ok().and_then(|()| {
        let content = [DOMAIN, reply.to_string().as_bytes()].concat();
        ring.seal_exchange(owner, Side::Computer, &with, salt, &content)
            .ok()
    });
    match sealed {
        Some(sealed) => {
            json!({"type": "jake", "sealed": noyce_core::file_preview::encode_base64(&sealed)})
        }
        None => refusal(NO_SESSION, generation),
    }
}

/// Answers what was inside the sealed request `came`.
async fn answer(
    db: &Arc<Mutex<Database>>,
    inner: Value,
    device: &str,
    generation: i64,
    came: &Value,
) -> Value {
    if !covers(&inner) {
        return json!({"type": "error", "request_type": inner["type"], "message": NOT_HIS});
    }
    if inner["type"] == "jake" && inner["op"] == "push_key" {
        // This phone's key for his words in a notification. It is taken only here, and only
        // when the phone made it for the key of his this request was sealed with.
        if handed(&inner, generation).is_none() {
            return json!({"type": "error", "request_type": "jake", "message": NO_PUSH_KEY});
        }
        vouch(&readers_path(), device, Vouched::of(came, generation));
        return json!({"type": "jake"});
    }
    let work = Box::pin(dispatch_with_origin(db, inner, CommandOrigin::Remote));
    SEALED.scope(true, work).await
}

/// In a test: an account, and Jake's keys of its first `generations` generations.
#[cfg(test)]
pub(crate) fn test_keys(generations: u8) -> (String, Keyring) {
    use noyce_core::jake::vault::JakeKey;
    // Each key is made again from the same bytes: a key cannot be copied.
    let key = |generation: u8| {
        let mut key = JakeKey::first([7; 32], [8; 32]);
        for next in 2..=generation {
            key = key.next([next; 32]).expect("next key");
        }
        key
    };
    let mut ring = Keyring::new(key(1));
    for generation in 2..=generations {
        ring.add(key(generation)).expect("added");
    }
    ("0f0e0d0c-0b0a-4908-8706-050403020100".to_owned(), ring)
}

/// In a test: what [`HELD`] takes for a computer with these keys, or one that was removed.
#[cfg(test)]
pub(crate) fn held_as(owner: &str, ring: Option<&Keyring>) -> Option<(String, Option<String>)> {
    Some((owner.to_owned(), ring.map(|it| it.stored().to_string())))
}

/// What a device would send: `request` sealed for a session with Jake's newest key.
#[cfg(test)]
pub(super) fn seal_as_phone(
    (owner, ring): (&str, &Keyring),
    with: &Exchange,
    request: &Value,
) -> Value {
    let content = [DOMAIN, request.to_string().as_bytes()].concat();
    let sealed = ring
        .seal_exchange(owner, Side::Phone, with, [3; 16], &content)
        .expect("sealed");
    json!({
        "type": "jake", "op": "sealed", "computer": with.computer, "phone": with.phone,
        "generation": ring.generation(),
        "sealed": noyce_core::file_preview::encode_base64(&sealed),
    })
}

/// What a device makes of a sealed answer, or `None` when it does not open under this key.
#[cfg(test)]
pub(super) fn open_as_phone(
    (owner, ring): (&str, &Keyring),
    with: &Exchange,
    reply: &Value,
) -> Option<Value> {
    let sealed = crate::plugins::decode_base64(reply["sealed"].as_str()?)?;
    let inside = ring
        .open_exchange(owner, ring.generation(), Side::Computer, with, &sealed)
        .ok()?;
    serde_json::from_slice(inside.strip_prefix(DOMAIN)?).ok()
}

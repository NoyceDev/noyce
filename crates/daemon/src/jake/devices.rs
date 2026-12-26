//! Jake's devices: which of the person's devices have his key, how a new one gets it, and how one
//! is removed. The rules and the sealing are in `noyce_core::jake` (`join`, `keyring`, `roster`,
//! `vault`, `recovery`); this keeps what a device has to remember and talks to the account.
//!
//! Being signed in is not enough to read Jake, and neither is Remote: a device has his key only
//! after the person typed or scanned its code on a device that has it, after it was set up from
//! such a device over SSH, or with the recovery code. Being signed in is not enough to change
//! anything of his either: the account asks for a proof made with his current key.
//!
//! A device goes from one key to the next only through the closing list of the key it has
//! ([`link`]): the removal that started the next key wrote it once, sealed with the key that
//! ended. The device has to be on it, and the next key has to come from a device on it. Where
//! that list is missing or names no sender, this device stops and says so; it never falls back
//! on a list it remembers.
//!
//! After a device was reported lost ([`hear`]) that is not enough: the lost one has the key too,
//! so it can write such a list and make the next key. From then on this computer takes a key only
//! from a device it knew before the first step, or that the person let in or confirmed here. A key
//! of any other device waits for the person's answer ([`State::asks`]), and until then this
//! computer keeps the key it has. The same holds for its own removal: it gives up its keys only when
//! such a device says that it took it off. What it keeps of him in words is not decided here
//! ([`super::house`]).
//!
//! A phone or browser reaches this computer through Remote, and the keys of that connection pass
//! through the account. So whoever runs the account may sit in the middle of it. What changes who
//! reads Jake is therefore asked and answered sealed with Jake's newest key ([`unsealed`]): the
//! middle reads no code, cannot ask in the phone's place, and cannot use a question twice.
//!
//! One press is one call to the account, so nothing is left half done there. When the answer to
//! such a call is lost, this device keeps the call as it was sent ([`Owed`]) and sends it again at
//! its next contact; until the account has answered, nothing is shown as saved, removed or let in.
//!
//! What this device remembers is one owner-only file in Noyce's folder: its own private key,
//! Jake's keys, the last list of devices it could open, and each device as it first saw it. None
//! of the keys goes to the account, a log or a reply, and the code of a new device is shown at
//! that device only.

use super::account::Seated;
use super::devices_cloud::{
    ClosedRow, Cloud, CloudError, DeviceRow, First, KeyRow, Listing, LostDevices, RECOVERY,
    Removal, Rest, RosterRow, Sealing, UNNAMED, hex, unhex,
};
use super::house::Seat;
use super::link;
use chrono::{DateTime, Utc};
use noyce_core::credential_sync::{parse_key, public_key_hex};
use noyce_core::jake::join::{self, JoinCode};
use noyce_core::jake::keyring::{Exchange, Keyring, Offered, Side};
use noyce_core::jake::recovery::{RecoveryCode, RecoveryCopy};
use noyce_core::jake::roster::{self, Member, Memory, Roster};
use noyce_core::jake::vault::{
    Device, Item, JakeKey, Read, SealedKey, Seen, TrustedDevice, VaultError, device_id,
};
use noyce_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex, PoisonError};
use std::time::Duration;
use tokio::sync::{Mutex, Notify};

const STATE_FILE: &str = "jake-devices.json";
/// How often a device looks for its answer or for what is not finished.
const ROUND: Duration = Duration::from_secs(30);
/// The same while a code is on the screen: the person has just said yes and waits for it.
const SHOWN: Duration = Duration::from_secs(3);
/// How often it looks on its own when nothing waits. [`super::house`] hears of a new key or a new
/// list with every answer it gets, and wakes this then.
const SELDOM: Duration = Duration::from_secs(3_600);
const HOUR: i64 = 3_600;
/// How long a key before the newest one is read at most, in seconds: 30 days.
const OLDER_HOLDS: i64 = 30 * 24 * HOUR;
/// How long a number given out for one sealed question holds, in seconds.
const NONCE_HOLDS: i64 = 120;

const SIGN_IN: &str = "Sign in to your Noyce account on this device first.";
const NO_KEY: &str = "This device does not have Jake's key. Add it from a device that has it, or type your recovery code.";
const HAS_KEY: &str = "This device already has Jake's key.";
pub(super) const MISTYPED: &str = "That code has a typing mistake. Check it and type it again.";
pub(super) const NO_WAITING: &str = "This code does not belong to a device that is waiting.";
pub(super) const RAN_OUT: &str = "That code has run out. Make a new one on the new device.";
pub(super) const RAN_OUT_HERE: &str = "The code ran out before it was typed in. Make a new one.";
pub(super) const WRONG_ANSWER: &str =
    "Something answered that does not know your code. This device did not accept it.";
pub(super) const OLDER: &str = "Your account answered with an older state of Jake's devices than this device has seen. Nothing was changed here.";
pub(super) const NOT_OURS: &str = "The list of devices in your account was not written by one of your devices. This device keeps the list it had.";
pub(super) const OTHER_KEY: &str = "The list of devices in your account names a device under a key that is not its own. This device did not take that list. You can still remove a device from here.";
const UPDATE: &str =
    "A newer Noyce wrote the list of devices. Update Noyce on this device to change it.";
pub(super) const ALREADY: &str = "Jake's key is already in your account. Add this device from one that has it, or type your recovery code.";
pub(super) const ALREADY_IN: &str = "Another of your devices let that device in already.";
pub(super) const SAME_MOMENT: &str =
    "Another of your devices changed Jake's devices at the same moment. Look at the list again.";
pub(super) const PENDING: &str = "Not finished yet. Noyce tries again when it is online.";
pub(super) const LEFT: &str = "This device deleted Jake's keys, but your account did not take the removal, because another device changed Jake's devices at the same moment. Remove this device from one that reads Jake.";
pub(super) const NOT_SHOWN: &str =
    "That is not the list of devices this device showed you. Look at it again.";
pub(super) const NOT_JAKES: &str = "That device is not one of Jake's.";
const NOT_ASKED: &str = "This is not the question any more. Look again.";
pub(super) const RECOVERY_WRONG: &str = "That recovery code does not open Jake. A code from before a device was removed stopped working then.";
pub(super) const RECOVERY_BEHIND: &str = "Your account did not give this device the newest list of Jake's devices, so it did not take one. Try again, or add this device from one that has Jake.";
pub(super) const RECOVERY_OLD: &str =
    "That recovery code is from before a device was removed. Type the newest one you saved.";
const NOT_SAVED: &str = "Noyce could not save Jake's keys on this device.";
const BROKEN: &str = "Noyce could not make a key. Nothing was changed.";
pub(super) const ONLY_HERE: &str =
    "This is done at the computer itself, or from a phone or browser that has Jake's newest key.";
pub(super) const CONFIRM: &str = "start over";
/// Another device wrote first. Never shown: this device follows it and tries once more.
const BEHIND: &str = "behind";

/// Why this device stopped using Jake's key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Stopped {
    /// A device with Jake's key wrote a list without this one. Its keys are deleted.
    Removed,
    /// The account moved on to a key this device cannot follow to: the closing list of the key
    /// it has is missing, or no device on it sent the next key here. That is what a removal looks
    /// like when this device was off for more than one, what starting over looks like, and also
    /// what a dishonest server can make up, so the keys stay until the person decides.
    Cannot,
}

/// A code this device shows and the answer it waits for.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Join {
    pub code: String,
    pub until: DateTime<Utc>,
    /// Something answered without knowing the code.
    #[serde(default)]
    pub wrong: bool,
}

impl std::fmt::Debug for Join {
    /// Without the code.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Join")
            .field("until", &self.until)
            .field("wrong", &self.wrong)
            .finish_non_exhaustive()
    }
}

/// How long this device has had Jake's newest key, counted from look to look: a clock that is set
/// back takes nothing of it away.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Had {
    generation: i64,
    seconds: i64,
    /// When it was counted last, in seconds since 1970.
    at: i64,
}

/// The device that lets this one in. Its key reached this device with an answer made with the
/// code, or over a connection the person opened by hand (SSH). Jake's key is taken from it once,
/// and only complete up to `generation`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Via {
    pub id: String,
    pub key: String,
    pub generation: i64,
}

/// A call to the account as it was sent, so it can be sent again unchanged.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Call {
    First(First),
    Seal(Sealing),
    Remove(Removal),
    /// The last device leaves: the list without it, and its row gone with it.
    Leave(Listing),
}

/// What this device has once the account took a call.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Then {
    keys: String,
    roster: Option<Seen>,
    members: Roster,
}

/// One step this device began and the account has not answered. It is sent again, exactly as it
/// was, at the next contact. A step the account already took is found by what it left there.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Owed {
    /// The request it belongs to: `set_up`, `remove` or `recovery_new`.
    op: String,
    /// The device a removal takes out.
    device: String,
    /// What showed the account that this device had Jake's key when it began. Empty for the first
    /// key of an account. A device that removed itself keeps this and none of the keys.
    proof: String,
    call: Call,
    /// `None` when this device removed itself: it has nothing afterwards.
    then: Option<Then>,
    /// The recovery code that comes with it. Shown only once the account took the step.
    code: String,
}

/// What this device remembers. It holds its private key and Jake's keys: owner-only storage.
#[derive(Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct State {
    /// Account the rest belongs to; another account starts from nothing.
    pub owner: String,
    /// This device's id in the account. It is made from its key, so a new key is a new device.
    pub id: String,
    /// Its X25519 private key, hex.
    private: String,
    /// `Keyring::stored`, or empty while it has no key of Jake's.
    keys: String,
    had: Had,
    /// What it remembers of the sealed list of devices, within the key generation it has.
    pub roster: Option<Seen>,
    /// The list as it last opened it, with the names this device knows the devices by.
    pub members: Roster,
    /// Every device as this one first saw it. It stays when Jake's keys go.
    pub known: Memory,
    /// Nobody handed this device what they knew of the others: it came back with the recovery
    /// code. It knows them only since then, in seconds since 1970.
    pub alone_since: Option<i64>,
    pub join: Option<Join>,
    pub via: Option<Via>,
    pub stopped: Option<Stopped>,
    /// The recovery copy in the account is not the one a device of the person's made.
    pub recovery_lost: bool,
    /// What the last round could not do, in plain words.
    pub trouble: String,
    /// The newest lost-device step this device acted on.
    pub lost: LostDevices,
    /// The device that made a key this one did not take. The person says whether that was theirs.
    pub asks: Option<Member>,
    /// The same device, only while it is taken off here: its key is followed to make the next one.
    #[serde(skip)]
    anyway: Option<Member>,
    /// The newest recovery code made here, until the person says that they saved it.
    code: String,
    /// It has Jake's keys from the recovery code and has not written itself onto the list yet.
    pub unlisted: bool,
    owed: Option<Owed>,
    /// The last step of this device's own that the account took: the request and its device. The
    /// same button pressed again is then a success, not a mistake.
    pub finished: Option<(String, String)>,
    /// The person took this device out at this device itself. Not so when a phone asked for it,
    /// or a list says it: whoever has a stolen device can do both.
    pub left_here: bool,
    /// It had Jake's key, and what he had here may still be here. Until the person deletes that or
    /// starts over it is no computer he was never on, whatever codes it showed since.
    pub was_in: bool,
}

impl std::fmt::Debug for State {
    /// Everything but the keys, the codes and what is still owed.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("State")
            .field("owner", &self.owner)
            .field("id", &self.id)
            .field("has_keys", &!self.keys.is_empty())
            .field("roster", &self.roster)
            .field("members", &self.members)
            .field("joining", &self.join.is_some())
            .field("via", &self.via.as_ref().map(|it| &it.id))
            .field("stopped", &self.stopped)
            .field("asks", &self.asks.as_ref().map(|it| &it.id))
            .field("owes", &self.owed.as_ref().map(|it| &it.op))
            .field("unlisted", &self.unlisted)
            .finish_non_exhaustive()
    }
}

/// How this device lists itself.
#[derive(Debug, Clone)]
pub(crate) struct Me {
    pub name: String,
    pub kind: &'static str,
}

/// This device with its private key, as it seals and opens.
struct Own {
    device: Device,
    me: TrustedDevice,
}

fn random<const N: usize>() -> Result<[u8; N], String> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|_| BROKEN.to_owned())?;
    Ok(bytes)
}

fn broken(_: VaultError) -> String {
    BROKEN.to_owned()
}

fn words(error: CloudError) -> String {
    match error {
        CloudError::NotSetUp => {
            "Your account is not ready for Jake's devices yet. Update Noyce, or try again later."
        }
        CloudError::Full => "Your account has no room for more devices. Remove one first.",
        CloudError::Refused(_) | CloudError::Unproven => SAME_MOMENT,
        CloudError::Failed => "Noyce could not reach your account. Try again.",
    }
    .to_owned()
}

/// As [`words`], and [`BEHIND`] when another device wrote first: the list has another version, or
/// the account has the next key.
fn said(error: CloudError) -> String {
    match error {
        CloudError::Unproven => BEHIND.to_owned(),
        CloudError::Refused(word) if word == "wrong_version" => BEHIND.to_owned(),
        other => words(other),
    }
}

/// What the person reads when this device stayed behind after its second try.
fn shown(message: String) -> String {
    if message == BEHIND {
        SAME_MOMENT.to_owned()
    } else {
        message
    }
}

fn own(state: &State) -> Result<Own, String> {
    let private = parse_key(&state.private).map_err(|_| NO_KEY.to_owned())?;
    let device = Device::new(&state.owner, &state.id, private).map_err(|_| SIGN_IN.to_owned())?;
    let me = device.as_trusted();
    Ok(Own { device, me })
}

fn ring(state: &State) -> Option<Keyring> {
    Keyring::from_stored(&state.keys).ok()
}

fn keep(state: &mut State, ring: &Keyring) {
    state.keys = ring.stored().to_string();
}

/// A keyring from keys this device opened, the oldest first.
fn ring_of(mut keys: Vec<JakeKey>) -> Option<Keyring> {
    keys.sort_by_key(JakeKey::generation);
    let mut keys = keys.into_iter();
    let mut ring = Keyring::new(keys.next()?);
    for key in keys {
        ring.add(key).ok()?;
    }
    Some(ring)
}

/// Whether this device has Jake's key and may use it.
fn ready(state: &State) -> Result<(Own, Keyring), String> {
    if state.stopped.is_some() {
        return Err(NO_KEY.to_owned());
    }
    Ok((own(state)?, ring(state).ok_or(NO_KEY)?))
}

/// What this device shows the account for the key it calls current. It goes into the body of a
/// call and nowhere else.
fn proof(state: &State, ring: &Keyring) -> Result<String, String> {
    let proof = ring.newest().proof(&state.owner).map_err(broken)?;
    Ok(hex(proof.as_slice()))
}

/// Whether the list names this device with the key it has now.
fn names(list: &Roster, state: &State, own: &Own) -> bool {
    list.member(&state.id)
        .is_some_and(|it| it.key == own.me.key())
}

/// A device by its id and key. An id belongs to one key only.
fn device_of(id: &str, key: &str) -> Option<TrustedDevice> {
    let key = parse_key(key).ok()?;
    if device_id(key) != id {
        return None;
    }
    TrustedDevice::approved(id, key).ok()
}

fn member(state: &State, own: &Own, me: &Me) -> Member {
    Member {
        id: state.id.clone(),
        kind: me.kind.to_owned(),
        name: me.name.clone(),
        key: own.me.key(),
    }
}

fn row(state: &State, own: &Own, me: &Me, tag: Option<String>) -> DeviceRow {
    DeviceRow {
        id: state.id.clone(),
        kind: me.kind.to_owned(),
        name: me.name.clone(),
        public_key: own.me.key(),
        tag,
        ..DeviceRow::default()
    }
}

fn sealed_key(row: &KeyRow) -> SealedKey {
    SealedKey {
        generation: row.generation,
        sender: row.sender.clone().unwrap_or_default(),
        recipient: row.recipient.clone(),
        sealed: row.sealed.clone(),
    }
}

fn listing(item: &Item) -> Listing {
    Listing {
        version: item.version,
        format: item.format,
        sealed: hex(&item.sealed),
    }
}

/// Makes this device's own key when it has none, and starts from nothing for another account.
///
/// # Errors
/// In plain words when no key could be made.
pub(crate) fn identify(state: &mut State, owner: &str) -> Result<(), String> {
    if state.owner != owner {
        *state = State {
            owner: owner.to_owned(),
            ..State::default()
        };
    }
    // An id that is not made from the key is from before ids were: that device was never in.
    let mine = parse_key(&state.private)
        .ok()
        .and_then(|private| parse_key(&public_key_hex(private)).ok())
        .map(device_id);
    if mine.as_deref() != Some(state.id.as_str()) {
        renew(state)?;
    }
    Ok(())
}

/// Deletes Jake's keys and everything that came with them here. This device's own key stays, and
/// so does what it knows of the other devices and of lost ones: a list from the account never
/// replaces that.
pub(crate) fn forget(state: &mut State) {
    *state = State {
        owner: std::mem::take(&mut state.owner),
        id: std::mem::take(&mut state.id),
        private: std::mem::take(&mut state.private),
        known: std::mem::take(&mut state.known),
        was_in: state.was_in || !state.keys.is_empty() || state.stopped.is_some(),
        lost: std::mem::take(&mut state.lost),
        ..State::default()
    };
}

/// Deletes Jake's keys and this device's own key, and makes a new one. With it this is a new
/// device with a new id: nothing that names the old one, from before a removal or from a list
/// somebody kept, can pass for now.
fn renew(state: &mut State) -> Result<(), String> {
    let private = random::<32>()?;
    let public = parse_key(&public_key_hex(private)).map_err(|_| BROKEN.to_owned())?;
    forget(state);
    state.private = hex(&private);
    state.id = device_id(public);
    Ok(())
}

/// Begins again on this device as a new device.
fn fresh(state: &mut State) -> Result<Own, String> {
    renew(state)?;
    own(state)
}

/// Whether this device has Jake's key in use, so it does not ask for it again.
fn holds(state: &State) -> bool {
    ring(state).is_some() && state.stopped.is_none()
}

/// Whether the last step of this device's own that the account took was this one.
fn did(state: &State, op: &str, device: &str) -> bool {
    state
        .finished
        .as_ref()
        .is_some_and(|(was, it)| was == op && it == device)
}

/// Takes a list this device opened or wrote. A device it sees for the first time is remembered as
/// the list names it; the others keep the names this device knows them by.
fn learn(state: &mut State, list: &Roster, now: DateTime<Utc>) {
    state.members = state.known.take(list, now.timestamp()).0;
}

/// Lists this device as one that waits. A row that is there already is this device's: an id
/// belongs to one key.
async fn list<C: Cloud>(cloud: &C, row: &DeviceRow) -> Result<(), String> {
    match cloud.list(row).await {
        Ok(()) => Ok(()),
        Err(CloudError::Refused(code)) if code == "23505" => Ok(()),
        Err(error) => Err(words(error)),
    }
}

/// Seals `next` as the version after the one this device has seen, with its newest key.
fn seal_roster(state: &State, ring: &Keyring, next: &Roster) -> Result<(Listing, Seen), String> {
    let (item, seen) = ring
        .write_item(
            &state.owner,
            roster::NAME,
            state.roster.as_ref(),
            roster::FORMAT,
            random()?,
            Some(&next.written()),
        )
        .map_err(|error| match error {
            VaultError::NewerFormat => UPDATE.to_owned(),
            _ => BROKEN.to_owned(),
        })?;
    Ok((listing(&item), seen))
}

/// Writes `next` as the list after the one this device has seen.
async fn write_roster<C: Cloud>(
    cloud: &C,
    state: &mut State,
    ring: &Keyring,
    next: &Roster,
    now: DateTime<Utc>,
) -> Result<(), String> {
    let (list, seen) = seal_roster(state, ring, next)?;
    cloud
        .put_roster(&proof(state, ring)?, &list, None)
        .await
        .map_err(said)?;
    state.roster = Some(seen);
    learn(state, next, now);
    Ok(())
}

/// Reads a sealed list with the keys this device has, against the last one it has seen.
fn read_list(state: &State, ring: &Keyring, listed: &RosterRow) -> Result<Read, VaultError> {
    let item = Item {
        name: ring.newest().item_name(roster::NAME)?,
        version: listed.version,
        generation: listed.generation,
        format: listed.format,
        deleted: false,
        sealed: listed.sealed.clone(),
    };
    ring.read_item(&state.owner, &item, state.roster.as_ref(), roster::FORMAT)
}

/// Where following the account's keys ended.
enum Linked {
    /// This device has the key the account calls current.
    Here,
    /// The closing list of a key it has does not name it.
    Removed,
    /// This device made the next key, and it is not one whose key counts here by itself.
    Asks(Member),
    /// A link is missing: no closing list, or no next key from a device on it.
    Cannot,
    Trouble(&'static str),
}

impl State {
    /// Whether a key of this device counts here without a question.
    fn counts(&self, id: &str) -> bool {
        self.lost.step == 0 || self.anyway.is_some() || id == self.id || self.known.trusts(id)
    }

    /// The devices on `list` that count here.
    fn sure(&self, list: &Roster) -> Vec<TrustedDevice> {
        let sure = list.devices.iter().filter(|it| self.counts(&it.id));
        sure.filter_map(|it| it.trusted().ok()).collect()
    }

    /// One of Jake's devices, or the one whose key this one did not take: that one may have left
    /// itself off its own list, and is taken off all the same.
    fn one_of(&self, id: &str) -> Option<&Member> {
        let asked = self.anyway.as_ref().filter(|it| it.id == id);
        self.members.member(id).or(asked)
    }
}

/// Asks the account whether a device was lost, before anything else of it is read. At the first
/// step the devices this one knows are the ones from before: whatever the lost one wrote since,
/// this device has not read yet. A later step adds nobody. The lost device can sign in again and
/// take the step itself, and what it let in meanwhile would count then.
async fn hear<C: Cloud>(cloud: &C, state: &mut State) -> Result<(), String> {
    let lost = cloud.lost().await.map_err(words)?;
    if lost.step <= state.lost.step {
        return Ok(());
    }
    if state.lost.step == 0 {
        for it in &state.members.devices {
            state.known.trust(&it.id);
        }
    }
    state.lost = lost;
    doubt_lost(state);
    Ok(())
}

/// The key of a device that was lost does not count here until the person says so.
fn doubt_lost(state: &mut State) {
    for id in &state.lost.jake_devices {
        state.known.doubt((id != UNNAMED).then_some(id.as_str()));
    }
}

/// One link: opens the closing list of the key this device has, and the next key from a device
/// that list names. Who sent a key is what its row says and what opening it proves, never what
/// the account lists as a device. Answers the key, who made it, and that list.
fn step(
    state: &State,
    own: &Own,
    key: &JakeKey,
    closed: &ClosedRow,
    rows: &[KeyRow],
) -> Result<(JakeKey, Member, Roster), Linked> {
    let item = Item {
        name: key.item_name(roster::CLOSED).map_err(|_| Linked::Cannot)?,
        version: 1,
        generation: key.generation(),
        format: closed.format,
        deleted: false,
        sealed: closed.sealed.clone(),
    };
    let list = match key.read_item(&state.owner, &item, None, roster::FORMAT) {
        Ok(Read::New {
            content: Some(content),
            ..
        }) => Roster::read(&content).map_err(|_| Linked::Cannot)?,
        Ok(Read::Newer { .. }) => return Err(Linked::Trouble(UPDATE)),
        _ => return Err(Linked::Cannot),
    };
    if !names(&list, state, own) {
        // Every device with the key can write a list without this one. After a lost device this
        // one gives up its keys only when a device it is sure of took it off.
        let said = list.took_off(&own.device, &state.sure(&list), key.generation());
        let removed = state.lost.step == 0 || said;
        return Err(if removed {
            Linked::Removed
        } else {
            Linked::Cannot
        });
    }
    let from = list.trusted().map_err(|_| Linked::Cannot)?;
    // The generation after this one and no other: none is ever skipped.
    let after = key.generation().saturating_add(1);
    let next = rows
        .iter()
        .filter(|row| row.generation == after)
        .find_map(|row| {
            let key = own.device.open_key(&from, &sealed_key(row)).ok()?;
            Some((key, list.member(row.sender.as_deref()?)?.clone()))
        });
    let (key, by) = next.ok_or(Linked::Cannot)?;
    Ok((key, by, list))
}

/// Follows the account to the key it calls current, one generation at a time. Each step starts
/// from the closing list of the generation it leaves, so who may send the key after the next is
/// read from the next generation's own closing list, never from what this device remembers.
///
/// A key of a device that does not count here is taken only together with a later one of a device
/// that does: that one took the other off, and the key between them only opens what was written
/// with it. Without such a key this device stays where it is, and the person is asked.
async fn link<C: Cloud>(
    cloud: &C,
    state: &mut State,
    own: &Own,
    ring: &mut Keyring,
    generation: i64,
) -> Result<Linked, String> {
    let mut asks = None;
    let mut ahead = Keyring::from_stored(&ring.stored()).map_err(broken)?;
    while ahead.generation() < generation {
        let Some(closed) = cloud.closed(ahead.generation()).await.map_err(words)? else {
            return Ok(Linked::Cannot);
        };
        let rows = cloud.keys(&state.id).await.map_err(words)?;
        let (next, by, list) = match step(state, own, ahead.newest(), &closed, &rows) {
            Ok(next) => next,
            Err(stopped) => return Ok(stopped),
        };
        if ahead.add(next).is_err() {
            return Ok(Linked::Trouble(OLDER));
        }
        if !state.counts(&by.id) {
            asks = Some(by);
            continue;
        }
        asks = None;
        // Whoever that one took off does not count from here on: this device may have been off, and
        // a later list may have it again.
        state.known.only(&list);
        keep(state, &ahead);
        *ring = Keyring::from_stored(&ahead.stored()).map_err(broken)?;
        // The list of the new generation starts at its first version.
        state.roster = None;
    }
    Ok(asks.map_or(Linked::Here, Linked::Asks))
}

/// Whether the account has what an owed call writes: then it took the call, and the answer was
/// lost. Sealed bytes are made with a new salt each time, so the same bytes are the same call.
async fn applied<C: Cloud>(cloud: &C, owed: &Owed) -> Result<bool, CloudError> {
    let same = |rows: &[KeyRow], generation: i64, sealed: Option<&String>| {
        let sealed = sealed.and_then(|it| unhex(it.as_str()));
        sealed.is_some_and(|sealed| {
            rows.iter()
                .any(|row| row.generation == generation && row.sealed == sealed)
        })
    };
    Ok(match &owed.call {
        Call::First(call) => {
            let rows = cloud.keys(&call.sender).await?;
            same(&rows, call.generation, call.sealed.get(&call.sender))
        }
        Call::Remove(call) => {
            let rows = cloud.keys(RECOVERY).await?;
            same(&rows, call.generation, call.sealed.get(RECOVERY))
        }
        Call::Seal(call) => {
            let rows = cloud.keys(RECOVERY).await?;
            !call.keys.is_empty()
                && call
                    .keys
                    .iter()
                    .all(|(generation, sealed)| same(&rows, *generation, sealed.get(RECOVERY)))
        }
        Call::Leave(_) => {
            let rows = cloud.devices().await?;
            rows.iter().all(|row| row.id != owed.device)
        }
    })
}

/// Sends what this device still owes the account, exactly as it was first sent. Answers whether
/// something was owed and is done now.
///
/// # Errors
/// [`PENDING`] when the account could not be reached: it stays owed. Otherwise in plain words
/// why the account did not take it; it is not owed any more then.
async fn settle<C: Cloud>(
    cloud: &C,
    state: &mut State,
    me: &Me,
    now: DateTime<Utc>,
) -> Result<bool, String> {
    let Some(owed) = state.owed.clone() else {
        return Ok(false);
    };
    let mut sent = match &owed.call {
        Call::First(call) => cloud.first(call).await,
        Call::Seal(call) => cloud.seal(&owed.proof, call).await,
        Call::Remove(call) => cloud.remove(&owed.proof, call).await,
        Call::Leave(list) => {
            cloud
                .put_roster(&owed.proof, list, Some(&owed.device))
                .await
        }
    };
    // A row that waited too long was cleared away. The first key is sealed for a row.
    let cleared = matches!(&sent, Err(CloudError::Refused(word)) if word == "unknown_device");
    if cleared && let Call::First(call) = &owed.call {
        let own = own(state)?;
        sent = match cloud.list(&row(state, &own, me, None)).await {
            Ok(()) => cloud.first(call).await,
            Err(error) => Err(error),
        };
    }
    // Refused: its own step from before, whose answer was lost, or somebody else's meanwhile.
    let taken = match sent {
        Ok(()) => Ok(true),
        Err(CloudError::Refused(_) | CloudError::Unproven) => applied(cloud, &owed).await,
        Err(other) => Err(other),
    };
    let taken = match taken {
        Ok(taken) => taken,
        Err(CloudError::Failed) => return Err(PENDING.to_owned()),
        Err(other) => {
            state.owed = None;
            return Err(words(other));
        }
    };
    state.owed = None;
    if !taken {
        return Err(match (&owed.call, &owed.then) {
            (Call::First(_), _) => ALREADY,
            (_, None) => LEFT,
            _ => SAME_MOMENT,
        }
        .to_owned());
    }
    if let Some(then) = owed.then {
        state.keys = then.keys;
        state.roster = then.roster;
        state.stopped = None;
        state.recovery_lost = false;
        learn(state, &then.members, now);
    }
    if !owed.code.is_empty() {
        state.code = owed.code;
    }
    state.finished = Some((owed.op, owed.device));
    Ok(true)
}

/// The first device: makes Jake's key and the recovery code, which is kept to show until the
/// person saved it. One call to the account: the key, the code's copy and the first list.
///
/// # Errors
/// In plain words, also when the account has his key already.
pub(crate) async fn set_up<C: Cloud>(
    cloud: &C,
    state: &mut State,
    me: &Me,
    now: DateTime<Utc>,
) -> Result<(), String> {
    if holds(state) {
        // Pressed again after this device set him up.
        let ours = did(state, "set_up", "");
        return ours.then_some(()).ok_or_else(|| HAS_KEY.to_owned());
    }
    let before = cloud.account().await.map_err(words)?;
    if before.is_some_and(|it| it.roster.is_some()) || cloud.has_keys().await.map_err(words)? {
        return Err(ALREADY.to_owned());
    }
    // What this device had stays until the new key is made.
    let mut next = state.clone();
    let own = fresh(&mut next)?;
    // Listing a device makes the account's row.
    list(cloud, &row(&next, &own, me, None)).await?;
    let account = cloud.account().await.map_err(words)?;
    let account = account.ok_or_else(|| words(CloudError::NotSetUp))?;
    let key = JakeKey::after(account.generation, random()?, random()?).map_err(broken)?;
    let code = RecoveryCode::new(random()?);
    let mine = own
        .device
        .seal_key(&key, &own.me, random()?)
        .map_err(broken)?;
    let copy = code
        .seal_key(&next.owner, &key, random()?)
        .map_err(broken)?;
    let members = Roster {
        devices: vec![member(&next, &own, me)],
        floor: key.generation(),
        recovery: vec![RecoveryCopy::of(key.generation(), &copy)],
        ..Roster::default()
    };
    let content = members.written();
    let (item, seen) = key
        .write_item(
            &next.owner,
            roster::NAME,
            None,
            roster::FORMAT,
            random()?,
            Some(&content),
        )
        .map_err(broken)?;
    let call = First {
        sender: next.id.clone(),
        generation: key.generation(),
        sealed: BTreeMap::from([
            (next.id.clone(), hex(&mine.sealed)),
            (RECOVERY.to_owned(), hex(&copy)),
        ]),
        next: hex(&key.proof_kept(&next.owner).map_err(broken)?),
        roster: listing(&item),
    };
    *state = next;
    state.owed = Some(Owed {
        op: "set_up".to_owned(),
        device: String::new(),
        proof: String::new(),
        call: Call::First(call),
        then: Some(Then {
            keys: Keyring::new(key).stored().to_string(),
            roster: Some(seen),
            members,
        }),
        code: code.shown().to_string(),
    });
    settle(cloud, state, me, now).await.map(drop)
}

/// A new device: makes a code, lists itself with the tag that belongs to it, and waits. Answers the
/// code, to show at this device only, and only once the account has the row.
///
/// # Errors
/// In plain words.
pub(crate) async fn begin<C: Cloud>(
    cloud: &C,
    state: &mut State,
    me: &Me,
    now: DateTime<Utc>,
) -> Result<String, String> {
    if holds(state) {
        return Err(HAS_KEY.to_owned());
    }
    let mut next = state.clone();
    let own = fresh(&mut next)?;
    let code = JoinCode::new(random()?);
    let tag = code.tag(&next.owner, &own.me).map_err(broken)?;
    list(cloud, &row(&next, &own, me, Some(tag))).await?;
    *state = next;
    let shown = code.shown().to_string();
    state.join = Some(Join {
        code: shown.clone(),
        until: now + chrono::Duration::seconds(join::HOLDS),
        wrong: false,
    });
    Ok(shown)
}

/// The new device looks for its answer. It trusts whoever answered only when the answer was made
/// with its own code, for its own key, within the ten minutes.
async fn answer_round<C: Cloud>(
    cloud: &C,
    state: &mut State,
    me: &Me,
    now: DateTime<Utc>,
) -> Result<(), String> {
    let Some(join) = state.join.clone() else {
        return Ok(());
    };
    let own = own(state)?;
    let code = JoinCode::parse(&join.code)
        .ok()
        .filter(|_| now <= join.until);
    let Some(code) = code else {
        // The row says nothing without the code, and the account clears it away.
        state.join = None;
        state.trouble = RAN_OUT_HERE.to_owned();
        return Ok(());
    };
    let rows = cloud.devices().await.map_err(words)?;
    let Some(mine) = rows.iter().find(|row| row.id == state.id) else {
        // A removal clears away every row that only waits. The code this device shows still
        // holds, so it lists itself again with the same key and tag.
        let tag = code.tag(&state.owner, &own.me).map_err(broken)?;
        return list(cloud, &row(state, &own, me, Some(tag))).await;
    };
    let (Some(answer), Some(by), Some(generation)) =
        (&mine.answer, &mine.answered_by, mine.answered_generation)
    else {
        return Ok(());
    };
    // The approver's key as the account lists it. Only the answer says whether it is real.
    let approver = rows
        .iter()
        .find(|row| &row.id == by && row.id != state.id)
        .and_then(|row| device_of(&row.id, &row.public_key))
        .filter(|approver| code.answered(&state.owner, &own.me, approver, generation, answer));
    match approver {
        Some(approver) => {
            // One code, one approval: from here on the code is gone.
            state.join = None;
            state.via = Some(Via {
                id: approver.id().to_owned(),
                key: approver.key(),
                generation,
            });
        }
        None => {
            if let Some(join) = &mut state.join {
                join.wrong = true;
            }
        }
    }
    Ok(())
}

/// Opens Jake's keys from the device that lets this one in, once all of them up to the
/// generation it named are there, and takes what that device knows of the others.
async fn via_round<C: Cloud>(
    cloud: &C,
    state: &mut State,
    me: &Me,
    now: DateTime<Utc>,
) -> Result<(), String> {
    let Some(via) = state.via.clone() else {
        return Ok(());
    };
    if ring(state).is_some() {
        return Ok(());
    }
    let own = own(state)?;
    let Some(sender) = device_of(&via.id, &via.key) else {
        state.via = None;
        return Ok(());
    };
    let rows = cloud.keys(&state.id).await.map_err(words)?;
    let keys = rows
        .iter()
        .filter_map(|row| {
            own.device
                .open_key(std::slice::from_ref(&sender), &sealed_key(row))
                .ok()
        })
        .collect();
    let Some(ring) = ring_of(keys).filter(|ring| ring.generation() >= via.generation) else {
        // Still waiting. A row that waited too long was cleared away; a key is sealed for a row.
        let listed = cloud.devices().await.map_err(words)?;
        if !listed.iter().any(|row| row.id == state.id) {
            list(cloud, &row(state, &own, me, None)).await?;
        }
        return Ok(());
    };
    // Sealed from that device to this one, so the account could neither read nor change it.
    let handed = cloud.memory(&state.id).await.map_err(words)?;
    let inherited = handed
        .and_then(|sealed| own.device.open_note(&sender, &sealed).ok())
        .is_some_and(|content| state.known.inherit(&content).is_ok());
    if !inherited {
        state.alone_since = Some(now.timestamp());
    }
    // That device may have written it before it heard of the loss.
    doubt_lost(state);
    // The person carried the code from one to the other, or set this one up from there.
    state.known.trust(sender.id());
    keep(state, &ring);
    state.stopped = None;
    state.roster = None;
    state.members = Roster::default();
    Ok(())
}

/// Writes this device onto the list after it took Jake's keys with the recovery code, with the
/// keys sealed for itself: a device has keys in the account, a row that only waits is cleared away.
async fn enlist<C: Cloud>(
    cloud: &C,
    state: &mut State,
    own: &Own,
    ring: &Keyring,
    me: &Me,
    now: DateTime<Utc>,
) -> Result<(), String> {
    list(cloud, &row(state, own, me, None)).await?;
    let there = cloud.keys(&state.id).await.map_err(words)?;
    let mut keys = BTreeMap::new();
    for key in ring.in_use() {
        if there.iter().any(|row| row.generation == key.generation()) {
            continue;
        }
        let sealed = own
            .device
            .seal_key(key, &own.me, random()?)
            .map_err(broken)?;
        let one = BTreeMap::from([(state.id.clone(), hex(&sealed.sealed))]);
        keys.insert(key.generation(), one);
    }
    let mut next = state
        .members
        .with(member(state, own, me))
        .map_err(|error| match error {
            VaultError::TooLarge => words(CloudError::Full),
            _ => BROKEN.to_owned(),
        })?;
    next.floor = next.floor.max(ring.floor());
    let (roster, seen) = seal_roster(state, ring, &next)?;
    let call = Sealing {
        sender: state.id.clone(),
        keys,
        roster,
        device: Some(state.id.clone()),
        answer: None,
        memory: None,
    };
    cloud
        .seal(&proof(state, ring)?, &call)
        .await
        .map_err(said)?;
    state.roster = Some(seen);
    state.unlisted = false;
    learn(state, &next, now);
    Ok(())
}

/// Ends the keys before the newest one 30 days after this device took that, whatever the account
/// says is still sealed with them: it and a device that was removed could keep them in use for
/// ever. Nothing is deleted, and nobody is asked.
fn end_older(state: &mut State, now: DateTime<Utc>) {
    let Some(mut ring) = ring(state).filter(|it| it.floor() < it.generation()) else {
        return;
    };
    let (newest, now) = (ring.generation(), now.timestamp());
    let had = &mut state.had;
    let passed = now.saturating_sub(had.at);
    if had.generation != newest {
        *had = Had {
            generation: newest,
            seconds: 0,
            at: now,
        };
    } else if !(0..HOUR).contains(&passed) {
        // After a long time off, the computer that has him still gets a day to seal what is left.
        let last_day = OLDER_HOLDS - 24 * HOUR;
        let counted = had.seconds.saturating_add(passed.max(0));
        had.seconds = if had.seconds < last_day {
            counted.min(last_day)
        } else {
            counted
        };
        had.at = now;
    }
    if had.seconds >= OLDER_HOLDS {
        ring.raise_floor(newest);
        keep(state, &ring);
    }
}

/// One round: what is still owed is sent, a waiting device looks for its answer and its keys, and
/// a device that has them follows the account: a newer key, a newer list, its own removal, the
/// recovery copy.
///
/// # Errors
/// In plain words when the account could not be reached. What the account answered wrongly is
/// not an error: it is said in `trouble`, and this device keeps what it has.
pub(crate) async fn round<C: Cloud>(
    cloud: &C,
    state: &mut State,
    me: &Me,
    now: DateTime<Utc>,
) -> Result<(), String> {
    state.trouble.clear();
    end_older(state, now);
    settle(cloud, state, me, now).await?;
    hear(cloud, state).await?;
    answer_round(cloud, state, me, now).await?;
    via_round(cloud, state, me, now).await?;
    // A device that could not follow looks again: the keys it kept may lead on now.
    let waits = state.stopped == Some(Stopped::Cannot);
    let (Ok(own), Some(mut ring)) = (own(state), ring(state)) else {
        return Ok(());
    };
    if state.stopped.is_some() && !waits {
        return Ok(());
    }
    let Some(account) = cloud.account().await.map_err(words)? else {
        state.stopped = Some(Stopped::Cannot);
        return Ok(());
    };
    state.asks = None;
    match ring.offered(account.generation) {
        Err(_) => {
            state.trouble = OLDER.to_owned();
            return Ok(());
        }
        Ok(Offered::Current) => {}
        Ok(Offered::Newer) => {
            match link(cloud, state, &own, &mut ring, account.generation).await? {
                Linked::Here => {}
                Linked::Removed => {
                    forget(state);
                    state.stopped = Some(Stopped::Removed);
                    return Ok(());
                }
                Linked::Cannot => {
                    state.stopped = Some(Stopped::Cannot);
                    return Ok(());
                }
                Linked::Asks(by) => {
                    state.stopped = Some(Stopped::Cannot);
                    state.asks = Some(by);
                    return Ok(());
                }
                Linked::Trouble(message) => {
                    state.trouble = message.to_owned();
                    return Ok(());
                }
            }
        }
    }
    state.stopped = None;
    // The list is always sealed with the current key: a removal starts the next key and its first
    // list in one step. No list, or one under another key, is from before that.
    let listed = account.roster.as_ref();
    let Some(listed) = listed.filter(|it| it.generation == ring.generation()) else {
        state.trouble = OLDER.to_owned();
        return Ok(());
    };
    match read_list(state, &ring, listed) {
        Ok(Read::Same) => {}
        Ok(Read::New {
            content: Some(content),
            seen,
        }) => match Roster::read(&content) {
            // It took the keys with the recovery code and writes itself onto this list below.
            Ok(list) if state.unlisted => {
                let named = names(&list, state, &own);
                state.roster = Some(seen);
                learn(state, &list, now);
                state.unlisted = !named;
            }
            // This device is new, and the list it was let in with has not reached it yet.
            Ok(list) if state.via.is_some() && !names(&list, state, &own) => return Ok(()),
            // A removal always starts a new key, so after a lost device a list of this key without
            // this device proves nothing.
            Ok(list) if state.lost.step > 0 && !names(&list, state, &own) => {
                state.stopped = Some(Stopped::Cannot);
                return Ok(());
            }
            // A device with Jake's key took this one off the list.
            Ok(list) if !names(&list, state, &own) => {
                forget(state);
                state.stopped = Some(Stopped::Removed);
                return Ok(());
            }
            Ok(list) => {
                ring.raise_floor(list.floor);
                keep(state, &ring);
                state.roster = Some(seen);
                learn(state, &list, now);
                state.via = None;
            }
            Err(_) => {
                let other = Roster::other_key(&content);
                state.trouble = if other { OTHER_KEY } else { NOT_OURS }.to_owned();
                return Ok(());
            }
        },
        Ok(Read::Newer { seen }) => {
            state.roster = Some(seen);
            state.trouble = UPDATE.to_owned();
            return Ok(());
        }
        Err(VaultError::Rollback) => {
            state.trouble = OLDER.to_owned();
            return Ok(());
        }
        Ok(Read::New { content: None, .. }) | Err(_) => {
            state.trouble = NOT_OURS.to_owned();
            return Ok(());
        }
    }
    if state.roster.as_ref().is_some_and(|seen| !seen.understood) {
        state.trouble = UPDATE.to_owned();
        return Ok(());
    }
    if state.unlisted {
        match enlist(cloud, state, &own, &ring, me, now).await {
            Ok(()) => {}
            // Another device was faster. The next round reads what it wrote.
            Err(error) if error == BEHIND => return Ok(()),
            Err(error) => {
                state.trouble = error;
                return Ok(());
            }
        }
    }
    // The recovery copies, as a device of the person's wrote them down in the list.
    let copies = cloud.keys(RECOVERY).await.map_err(words)?;
    state.recovery_lost =
        !ring.in_use().all(|key| {
            let there = copies.iter().find(|row| row.generation == key.generation());
            state.members.recovery.iter().any(|copy| {
                copy.still_there(key.generation(), there.map(|row| row.sealed.as_slice()))
            })
        });
    // A code kept here to show is dead once another device made the next one. Shown on, it would
    // be written down and marked as saved in place of the one that opens him.
    let kept = RecoveryCode::parse(&state.code).ok();
    let current = kept.is_some_and(|code| {
        copies.iter().any(|row| {
            let copy = RecoveryCopy::of(row.generation, &row.sealed);
            row.generation == ring.generation()
                && state.members.recovery.contains(&copy)
                && code
                    .open_key(&state.owner, row.generation, &row.sealed)
                    .is_ok()
        })
    });
    if !state.code.is_empty() && !current {
        state.code.clear();
    }
    // Sealed again with the newest key, and nothing older read once nothing older is left, or once
    // this device had the newest one for long enough.
    let mut next = state.members.clone();
    if next.floor < ring.generation()
        && (ring.floor() == ring.generation()
            || !cloud.stale_items(ring.generation()).await.map_err(words)?)
    {
        next.floor = ring.generation();
        next.recovery.retain(|copy| copy.generation >= next.floor);
    }
    if next != state.members {
        match write_roster(cloud, state, &ring, &next, now).await {
            Ok(()) => {
                ring.raise_floor(state.members.floor);
                keep(state, &ring);
            }
            // Another device was faster. The next round reads what it wrote.
            Err(error) if error == BEHIND => {}
            Err(error) => state.trouble = error,
        }
    }
    // Others seal the next key for the row this device is listed with.
    let rows = cloud.devices().await.map_err(words)?;
    if !rows.iter().any(|row| row.id == state.id) {
        list(cloud, &row(state, &own, me, None)).await?;
    }
    Ok(())
}

/// A waiting device that a typed or scanned code belongs to.
pub(crate) struct Found {
    code: JoinCode,
    pub row: DeviceRow,
    device: TrustedDevice,
    /// This device let it in before, and the list names it.
    pub ours: bool,
}

/// The waiting device a typed or scanned code belongs to. Nobody picks one from a list.
///
/// # Errors
/// In plain words: a typing mistake, no such device, a code that ran out, or a device that
/// another of the person's devices let in.
pub(crate) async fn find<C: Cloud>(
    cloud: &C,
    state: &State,
    typed: &str,
    now: DateTime<Utc>,
) -> Result<Found, String> {
    ready(state)?;
    let code = JoinCode::parse(typed).map_err(|_| MISTYPED.to_owned())?;
    let rows = cloud.devices().await.map_err(words)?;
    let found = rows.into_iter().find_map(|row| {
        let device = device_of(&row.id, &row.public_key)?;
        let fits = row.id != state.id
            && row
                .tag
                .as_deref()
                .is_some_and(|tag| code.finds(&state.owner, &device, tag));
        fits.then_some((row, device))
    });
    let (row, device) = found.ok_or(NO_WAITING)?;
    // The sealed list says whether it is in. Who the account says answered it only decides
    // between "done here before" and "done by another device".
    let listed = state.members.member(&row.id).is_some();
    let ours = row.answered_by.as_deref() == Some(state.id.as_str());
    if (listed || row.answered_by.is_some()) && !ours {
        return Err(ALREADY_IN.to_owned());
    }
    // The account's own clock, so this is a courtesy. The new device counts its ten minutes itself.
    let late = DateTime::parse_from_rfc3339(&row.created_at)
        .is_ok_and(|listed| (now - listed.to_utc()).num_seconds() > join::HOLDS);
    if late && !listed {
        return Err(RAN_OUT.to_owned());
    }
    Ok(Found {
        code,
        row,
        device,
        ours: listed && ours,
    })
}

/// The person said yes: one call seals every key still in use for the device the code belongs
/// to, writes it into the list, leaves the answer it checks and hands it what this device knows
/// of the others. Answers its name.
///
/// # Errors
/// In plain words.
pub(crate) async fn approve<C: Cloud>(
    cloud: &C,
    state: &mut State,
    typed: &str,
    now: DateTime<Utc>,
) -> Result<String, String> {
    // Looked up again, so what is sealed is for the key the code was made for.
    let found = find(cloud, state, typed, now).await?;
    // Pressed again after the answer to the first yes was lost.
    if found.ours {
        return Ok(found.row.name);
    }
    let (own, ring) = ready(state)?;
    let new = Member {
        id: found.row.id.clone(),
        kind: found.row.kind.clone(),
        name: found.row.name.clone(),
        key: found.row.public_key.clone(),
    };
    let answer = found
        .code
        .answer(&state.owner, &found.device, &own.me, ring.generation())
        .map_err(broken)?;
    admit(cloud, state, (&own, &ring), new, Some(answer), now).await?;
    Ok(found.row.name)
}

/// Lets in a device whose key the person vouched for, in one call.
async fn admit<C: Cloud>(
    cloud: &C,
    state: &mut State,
    (own, ring): (&Own, &Keyring),
    new: Member,
    answer: Option<String>,
    now: DateTime<Utc>,
) -> Result<(), String> {
    let to = new.trusted().map_err(|_| NO_WAITING.to_owned())?;
    if state.roster.as_ref().is_some_and(|seen| !seen.understood) {
        return Err(UPDATE.to_owned());
    }
    let next = state
        .members
        .with(new.clone())
        .map_err(|error| match error {
            VaultError::TooLarge => words(CloudError::Full),
            _ => NO_WAITING.to_owned(),
        })?;
    let mut keys = BTreeMap::new();
    for key in ring.in_use() {
        let sealed = own.device.seal_key(key, &to, random()?).map_err(broken)?;
        let one = BTreeMap::from([(new.id.clone(), hex(&sealed.sealed))]);
        keys.insert(key.generation(), one);
    }
    // What this device knows of the others, for the new one alone: from device to device, so no
    // list and no account can put another name or date in it.
    let mut known = state.known.clone();
    known.meet(&new, now.timestamp());
    known.trust(&new.id);
    let memory = own
        .device
        .seal_note(&to, random()?, &known.handed(&next))
        .map_err(broken)?;
    let (roster, seen) = seal_roster(state, ring, &next)?;
    let call = Sealing {
        sender: state.id.clone(),
        keys,
        roster,
        device: Some(new.id.clone()),
        answer,
        memory: Some(hex(&memory)),
    };
    cloud
        .seal(&proof(state, ring)?, &call)
        .await
        .map_err(said)?;
    state.roster = Some(seen);
    state.known = known;
    learn(state, &next, now);
    Ok(())
}

/// Lets in a device whose key reached this one over a connection the person opened by hand: SSH.
/// No code is needed there.
///
/// # Errors
/// In plain words.
pub(crate) async fn admit_by_hand<C: Cloud>(
    cloud: &C,
    state: &mut State,
    new: Member,
    now: DateTime<Utc>,
) -> Result<i64, String> {
    let (own, ring) = ready(state)?;
    if new.id == state.id {
        return Err(HAS_KEY.to_owned());
    }
    // It is in already: nothing to seal again.
    if state.members.member(&new.id).is_none() {
        admit(cloud, state, (&own, &ring), new, None, now).await?;
    }
    Ok(ring.generation())
}

/// A device that is being set up from another one over SSH: lists itself and waits for Jake's key
/// from exactly that device. Answers how it is listed.
///
/// # Errors
/// In plain words.
pub(crate) async fn expect<C: Cloud>(
    cloud: &C,
    state: &mut State,
    me: &Me,
    from: Via,
) -> Result<Member, String> {
    // Asked again by the same device: as it is listed, not as a new one.
    if holds(state) || state.via.as_ref() == Some(&from) {
        return Ok(member(state, &own(state)?, me));
    }
    if from.generation < 1 || from.id == state.id || device_of(&from.id, &from.key).is_none() {
        return Err("That is no device of yours.".to_owned());
    }
    let mut next = state.clone();
    let own = fresh(&mut next)?;
    list(cloud, &row(&next, &own, me, None)).await?;
    next.via = Some(from);
    *state = next;
    Ok(member(state, &own, me))
}

/// A new recovery code, kept to show until the person saved it. One call: its copies of every
/// key still in use and the list that names them. Until the account took it the old code opens
/// Jake and the new one is not shown.
///
/// # Errors
/// In plain words.
pub(crate) async fn new_recovery<C: Cloud>(
    cloud: &C,
    state: &mut State,
    me: &Me,
    now: DateTime<Utc>,
) -> Result<(), String> {
    let (_, ring) = ready(state)?;
    let code = RecoveryCode::new(random()?);
    let mut next = state.members.clone();
    next.recovery.clear();
    next.saved = false;
    let mut keys = BTreeMap::new();
    for key in ring.in_use() {
        let copy = code
            .seal_key(&state.owner, key, random()?)
            .map_err(broken)?;
        next.recovery
            .push(RecoveryCopy::of(key.generation(), &copy));
        let one = BTreeMap::from([(RECOVERY.to_owned(), hex(&copy))]);
        keys.insert(key.generation(), one);
    }
    // The list names the copies: a device that comes back with the code takes no list from
    // before it was made.
    let (roster, seen) = seal_roster(state, &ring, &next)?;
    let call = Sealing {
        sender: state.id.clone(),
        keys,
        roster,
        ..Sealing::default()
    };
    state.owed = Some(Owed {
        op: "recovery_new".to_owned(),
        device: String::new(),
        proof: proof(state, &ring)?,
        call: Call::Seal(call),
        then: Some(Then {
            keys: state.keys.clone(),
            roster: Some(seen),
            members: next,
        }),
        code: code.shown().to_string(),
    });
    settle(cloud, state, me, now).await.map(drop)
}

/// The person saved the recovery code. Written into the list, so every device shows the same.
///
/// # Errors
/// In plain words.
pub(crate) async fn saved<C: Cloud>(
    cloud: &C,
    state: &mut State,
    now: DateTime<Utc>,
) -> Result<(), String> {
    // A device that left has only the code to forget.
    if let Ok((_, ring)) = ready(state)
        && !state.members.saved
    {
        let mut next = state.members.clone();
        next.saved = true;
        write_roster(cloud, state, &ring, &next, now).await?;
    }
    state.code.clear();
    Ok(())
}

/// What the person is asked before a device is removed: every device that stays, as this device
/// first saw it, the ones the removed device could have added first.
///
/// # Errors
/// In plain words when this device has no key or does not know that device.
pub(crate) fn question(state: &State, id: &str) -> Result<Value, String> {
    ready(state)?;
    let device = state.one_of(id).ok_or(NOT_JAKES)?;
    let staying = state.known.staying(&state.members, id, &state.id);
    // Reported lost, and nobody said here that it is back.
    let lost = |id: &String| {
        *id != state.id && state.lost.jake_devices.contains(id) && !state.known.trusts(id)
    };
    let lost: Vec<&String> = staying
        .iter()
        .map(|it| &it.id)
        .filter(|id| lost(id))
        .collect();
    Ok(json!({
        "device": {"id": device.id, "name": device.name, "kind": device.kind, "me": id == state.id},
        "me": state.id,
        "staying": staying,
        "lost": lost,
        "alone_since": state.alone_since,
    }))
}

/// Removes a device, and with it every device the person did not confirm: a new key for exactly
/// the ones in `keep` (id and key, as they were shown), every other row gone, the closing list of
/// the key that ends and a new recovery code. One call, built from what this device knows: it
/// needs no version of the account's list, so it works also when this device refuses that list.
/// The last device only leaves; the recovery code still opens him.
///
/// # Errors
/// [`PENDING`] when the account could not be reached: the call is kept and sent again. Otherwise
/// in plain words.
pub(crate) async fn remove<C: Cloud>(
    cloud: &C,
    state: &mut State,
    me: &Me,
    (id, keep): (&str, &[(String, String)]),
    now: DateTime<Utc>,
) -> Result<(), String> {
    // Pressed again after this device removed it.
    if state.one_of(id).is_none() && did(state, "remove", id) {
        return Ok(());
    }
    let (own, mut ring) = ready(state)?;
    if state.one_of(id).is_none() {
        return Err(NOT_JAKES.to_owned());
    }
    if state.roster.as_ref().is_some_and(|seen| !seen.understood) {
        return Err(UPDATE.to_owned());
    }
    let itself = id == state.id;
    // Exactly the devices that were shown, each with the key that was shown.
    let mut stay = state.members.clone();
    stay.devices.retain(|it| {
        keep.iter()
            .any(|(kept, key)| *kept == it.id && *key == it.key)
    });
    let fits = stay.devices.len() == keep.len()
        && stay.member(id).is_none()
        && (itself || stay.member(&state.id).is_some());
    if !fits {
        return Err(NOT_SHOWN.to_owned());
    }
    let proof = proof(state, &ring)?;
    let owed = |call, then, code| Owed {
        op: "remove".to_owned(),
        device: id.to_owned(),
        proof,
        call,
        then,
        code,
    };
    if itself && state.members.devices.len() == 1 {
        let (last, _) = seal_roster(state, &ring, &stay)?;
        let owed = owed(Call::Leave(last), None, String::new());
        // Every key goes at once, this device's own too: whatever the account answers.
        renew(state)?;
        state.owed = Some(owed);
        return settle(cloud, state, me, now).await.map(drop);
    }
    let key = ring.newest().next(random()?).map_err(broken)?;
    // The closing list of the key that ends: who the next key may come from. A device that
    // leaves is still on it, because it is the one that seals the next key.
    let mut last = state.members.clone();
    last.devices
        .retain(|it| stay.member(&it.id).is_some() || (itself && it.id == id));
    let ends = ring.generation();
    for it in &state.members.devices {
        if last.member(&it.id).is_none() {
            last.take_off(it, &own.device, ends).map_err(broken)?;
        }
    }
    let (closed, _) = ring
        .newest()
        .write_item(
            &state.owner,
            roster::CLOSED,
            None,
            roster::FORMAT,
            random()?,
            Some(&last.written()),
        )
        .map_err(broken)?;
    // A new recovery code for the new key and for every older one that is still read.
    let code = RecoveryCode::new(random()?);
    let mut older = BTreeMap::new();
    stay.recovery.clear();
    stay.saved = false;
    for old in ring.in_use() {
        let copy = code
            .seal_key(&state.owner, old, random()?)
            .map_err(broken)?;
        stay.recovery
            .push(RecoveryCopy::of(old.generation(), &copy));
        older.insert(old.generation(), hex(&copy));
    }
    let copy = code
        .seal_key(&state.owner, &key, random()?)
        .map_err(broken)?;
    stay.recovery
        .push(RecoveryCopy::of(key.generation(), &copy));
    let mut sealed = BTreeMap::from([(RECOVERY.to_owned(), hex(&copy))]);
    for member in &stay.devices {
        let to = member.trusted().map_err(broken)?;
        let one = own.device.seal_key(&key, &to, random()?).map_err(broken)?;
        sealed.insert(member.id.clone(), hex(&one.sealed));
    }
    let (first, seen) = key
        .write_item(
            &state.owner,
            roster::NAME,
            None,
            roster::FORMAT,
            random()?,
            Some(&stay.written()),
        )
        .map_err(broken)?;
    let call = Removal {
        sender: state.id.clone(),
        generation: key.generation(),
        sealed,
        older,
        next: hex(&key.proof_kept(&state.owner).map_err(broken)?),
        closed: listing(&closed),
        roster: listing(&first),
    };
    let shown = code.shown().to_string();
    let owed = if itself {
        let owed = owed(Call::Remove(call), None, shown);
        // Every key goes at once, this device's own too: whatever the account answers.
        renew(state)?;
        owed
    } else {
        ring.add(key).map_err(broken)?;
        // To stay makes no device count here: the lost one stays too when nobody looks closely.
        state.known.only(&stay);
        let then = Then {
            keys: ring.stored().to_string(),
            roster: Some(seen),
            members: stay,
        };
        owed(Call::Remove(call), Some(then), shown)
    };
    // Kept before it is sent: if the answer is lost, nobody has seen the new recovery code and
    // the old one is dead. This device then still has the code, and shows it once the account
    // took the removal.
    state.owed = Some(owed);
    settle(cloud, state, me, now).await.map(drop)
}

/// Every device is gone: the recovery code gives Jake's keys back to this one. It reads him from
/// then on, and writes itself onto the list in one call, now or at its next contact.
///
/// # Errors
/// In plain words: a typing mistake, a code that opens nothing, or one from before a removal.
pub(crate) async fn recover<C: Cloud>(
    cloud: &C,
    state: &mut State,
    me: &Me,
    typed: &str,
    now: DateTime<Utc>,
) -> Result<(), String> {
    let code = RecoveryCode::parse(typed).map_err(|_| MISTYPED.to_owned())?;
    if holds(state) {
        // Typed again after it gave the keys back here.
        let ours = did(state, "recover", "");
        return ours.then_some(()).ok_or_else(|| HAS_KEY.to_owned());
    }
    let account = cloud.account().await.map_err(words)?;
    let account = account.ok_or(RECOVERY_WRONG)?;
    let rows = cloud.keys(RECOVERY).await.map_err(words)?;
    let mut newest = None;
    let mut keys = Vec::new();
    for row in &rows {
        if let Ok(key) = code.open_key(&state.owner, row.generation, &row.sealed) {
            if newest.is_none_or(|it: &KeyRow| it.generation < row.generation) {
                newest = Some(row);
            }
            keys.push(key);
        }
    }
    let (Some(newest), Some(mut ring)) = (newest, ring_of(keys)) else {
        return Err(RECOVERY_WRONG.to_owned());
    };
    if ring.offered(account.generation) != Ok(Offered::Current) {
        return Err(RECOVERY_OLD.to_owned());
    }
    let listed = account.roster.as_ref().ok_or(RECOVERY_BEHIND)?;
    let item = Item {
        name: ring.newest().item_name(roster::NAME).map_err(broken)?,
        version: listed.version,
        generation: listed.generation,
        format: listed.format,
        deleted: false,
        sealed: listed.sealed.clone(),
    };
    let read = ring.read_item(&state.owner, &item, None, roster::FORMAT);
    let (members, seen) = match read {
        Ok(Read::New {
            content: Some(content),
            seen,
        }) => (
            Roster::read(&content).map_err(|_| NOT_OURS.to_owned())?,
            seen,
        ),
        Ok(Read::Newer { .. }) => return Err(UPDATE.to_owned()),
        _ => return Err(RECOVERY_BEHIND.to_owned()),
    };
    // This device remembers nothing, so the code has to say how new the list is: the list is
    // sealed with the newest key the code opens and names the copy the code opened. Such a list
    // was written after the code was made, and so after every removal before.
    let copy = RecoveryCopy::of(newest.generation, &newest.sealed);
    if listed.generation != ring.generation() || !members.recovery.contains(&copy) {
        return Err(RECOVERY_BEHIND.to_owned());
    }
    let mut next = state.clone();
    let own = fresh(&mut next)?;
    list(cloud, &row(&next, &own, me, None)).await?;
    *state = next;
    ring.raise_floor(members.floor);
    keep(state, &ring);
    state.roster = Some(seen);
    state.unlisted = true;
    // Nobody hands a device that comes back this way what they know of the others.
    state.alone_since = Some(now.timestamp());
    state.finished = Some(("recover".to_owned(), String::new()));
    learn(state, &members, now);
    if let Err(error) = enlist(cloud, state, &own, &ring, me, now).await
        && error != BEHIND
    {
        state.trouble = error;
    }
    Ok(())
}

/// Every device and the recovery code are gone: deletes Jake's keys, lists, closing lists, items
/// and waiting messages from the account and begins again here, with a new key and a new recovery
/// code. The account itself stays, and so does what each computer keeps of Jake on its own disk.
///
/// # Errors
/// In plain words.
pub(crate) async fn start_over<C: Cloud>(
    cloud: &C,
    state: &mut State,
    me: &Me,
    now: DateTime<Utc>,
) -> Result<(), String> {
    match cloud.start_over().await {
        // Nothing of his was there.
        Ok(()) | Err(CloudError::NotSetUp) => {}
        Err(error) => return Err(words(error)),
    }
    // What is still here stays closed until the new key is there.
    forget(state);
    set_up(cloud, state, me, now).await
}

// What follows touches this computer: its saved state, its account and its clock.

/// The device whose key this one did not take, by the name this device knows it by, or else the
/// one the list gives it.
fn asked_about(state: &State) -> Option<Member> {
    let by = state.asks.clone()?;
    Some(match state.known.get(&by.id) {
        Some(known) => Member {
            name: known.name.clone(),
            kind: known.kind.clone(),
            ..by
        },
        None => by,
    })
}

/// This computer among Jake's devices: for saying a yes and for checking one
/// (`account_devices::lost`). It says nothing about his key. A computer that waits for the
/// person's answer still knows whom it is sure of.
pub(crate) struct Standing {
    pub me: Device,
    /// Its id among Jake's.
    pub id: String,
    /// The newest lost-device step that is in what follows.
    pub step: i64,
    /// The devices that read him, as this computer knows them.
    pub members: Vec<Member>,
    /// The others among them whose yes counts here.
    pub sure: Vec<TrustedDevice>,
    /// The device that made a key this computer did not take.
    pub asks: Option<Member>,
}

/// `None` when this computer is not one of Jake's devices of `account`.
pub(crate) fn standing(account: &str) -> Option<Standing> {
    let state = load(&state_path());
    if state.owner != account || ring(&state).is_none() {
        return None;
    }
    let mut sure = state.sure(&state.members);
    sure.retain(|it| it.id() != state.id);
    Some(Standing {
        me: own(&state).ok()?.device,
        step: state.lost.step,
        members: state.members.devices.clone(),
        sure,
        asks: asked_about(&state),
        id: state.id,
    })
}

/// Whether Jake's devices reach the account from `home` (for `noyce doctor --network`).
pub(crate) fn used_in(home: &Path) -> bool {
    follows(&load(&home.join(STATE_FILE)))
}

/// Whether this device has something to look for in the account: an answer to its code, the key
/// from the device that lets it in, news for the keys it has, or a step it still owes.
fn follows(state: &State) -> bool {
    state.join.is_some() || state.via.is_some() || state.owed.is_some() || ring(state).is_some()
}

/// How long until this device looks again.
fn next_look(state: &State, now: DateTime<Utc>) -> Duration {
    if state.join.as_ref().is_some_and(|it| it.until > now) {
        SHOWN
    } else if waits(state) {
        ROUND
    } else {
        SELDOM
    }
}

/// Whether something is not finished, so this device looks again soon.
fn waits(state: &State) -> bool {
    state.join.is_some()
        || state.via.is_some()
        || state.owed.is_some()
        || state.unlisted
        || state.asks.is_some()
        || !state.trouble.is_empty()
        || ring(state).is_some_and(|it| state.members.floor < it.generation())
}

/// Whether the person typed what starts over.
fn confirmed(typed: &str) -> bool {
    typed.trim().eq_ignore_ascii_case(CONFIRM)
}

/// Whether a request may be made from there.
fn allowed(asked: Asked, op: &str) -> bool {
    match (asked, op) {
        (Asked::Here, _) | (_, "state" | "look") => true,
        // What changes who reads Jake from a distance: only sealed with his newest key.
        (Asked::Key(_), "find" | "approve" | "remove" | "recovery_new" | "recovery_saved") => true,
        // Being signed in shows nothing. A new device's code is made and shown at that device,
        // SSH starts at this one, and Jake is started, recovered and deleted here.
        _ => false,
    }
}

/// Whether pressing `op` is the button that began what is owed as `owed`.
fn same(owed: &str, op: &str) -> bool {
    owed == op || (owed == "set_up" && op == "start_over")
}

/// Where a request came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Asked {
    /// This computer: its own window, or `noyce jake` in its terminal.
    Here,
    /// A device that Remote let in. Being signed in to the account is all it has shown, and
    /// whoever runs the account may be the one that asks.
    Far,
    /// Such a device that sealed its request with Jake's key of this generation, which was the
    /// newest when it was opened.
    Key(i64),
}

/// How many numbers for sealed questions are kept. A device that asks for them in a loop gets
/// no more room than this.
const NUMBERS: usize = 64;

/// Numbers this computer gave out for sealed questions, the oldest first, with the time each
/// runs out. Each is good for one question.
#[derive(Debug)]
struct Numbers(VecDeque<(String, i64)>);

impl Numbers {
    const fn new() -> Self {
        Self(VecDeque::new())
    }

    fn give(&mut self, number: String, now: i64) {
        self.0.retain(|(_, until)| *until > now);
        while self.0.len() >= NUMBERS {
            self.0.pop_front();
        }
        self.0.push_back((number, now + NONCE_HOLDS));
    }

    /// Whether this number was given out and still holds. Asking uses it up.
    fn take(&mut self, number: &str, now: i64) -> bool {
        let found = self.0.iter().position(|(it, _)| it == number);
        found
            .and_then(|at| self.0.remove(at))
            .is_some_and(|(_, until)| until > now)
    }
}

/// Where and when a request is answered.
struct At<'a> {
    me: &'a Me,
    now: DateTime<Utc>,
    numbers: &'a StdMutex<Numbers>,
}

/// Serializes every read-modify-write of the state file.
static LOCK: Mutex<()> = Mutex::const_new(());
static WAKE: Notify = Notify::const_new();
static GIVEN: StdMutex<Numbers> = StdMutex::new(Numbers::new());

fn state_path() -> PathBuf {
    noyce_platform::noyce_home().join(STATE_FILE)
}

fn load(path: &Path) -> State {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn save(path: &Path, state: &State) -> Result<(), String> {
    let saved = serde_json::to_vec(state)
        .ok()
        .and_then(|bytes| noyce_platform::write_private_file(path, &bytes).ok());
    saved.ok_or_else(|| NOT_SAVED.to_owned())
}

pub(super) fn session_owner() -> Option<String> {
    std::fs::read(noyce_platform::noyce_home().join("session.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .and_then(|session| session.pointer("/user/id")?.as_str().map(str::to_owned))
}

fn this_computer() -> Me {
    let name: String = noyce_platform::hostname()
        .chars()
        .filter(|it| !it.is_control())
        .take(80)
        .collect();
    let name = match name.trim() {
        "" | "local" => "This computer".to_owned(),
        name => name.to_owned(),
    };
    Me {
        name,
        kind: "computer",
    }
}

/// This computer's account and saved state, with its own key made when it had none. Its id for
/// Jake is made from that key and has nothing to do with the one Remote knows it by.
async fn open(client: &reqwest::Client) -> Result<(crate::sync::CloudAuth, State), String> {
    let owner = session_owner().ok_or(SIGN_IN)?;
    let auth = link::auth(client).await.map_err(|_| SIGN_IN.to_owned())?;
    if auth.user_id != owner {
        return Err(SIGN_IN.to_owned());
    }
    let mut state = load(&state_path());
    identify(&mut state, &owner)?;
    Ok((auth, state))
}

/// Looks for news now and then, soon again while something waits, and at once after a change here.
pub(crate) async fn serve() {
    loop {
        let _ = tokio::time::timeout(once().await, WAKE.notified()).await;
    }
}

/// Looks at once: the account has a newer key or list than this device, or a device was lost.
pub(crate) fn look() {
    WAKE.notify_one();
}

/// Whether this computer can have Jake, as [`super::house`] needs it. Asked every second, so the
/// files are read only when they changed, and the same seat is the same `Arc`.
pub(super) fn seat() -> Seat {
    type Stamp = Option<(std::time::SystemTime, u64)>;
    #[derive(Default)]
    struct Last {
        read: Option<(PathBuf, Stamp, Stamp)>,
        state: State,
        seat: Option<Seat>,
    }
    static LAST: StdMutex<Option<Last>> = StdMutex::new(None);
    let stamp = |path: &Path| {
        let about = std::fs::metadata(path).ok()?;
        Some((about.modified().ok()?, about.len()))
    };
    let path = state_path();
    let session = noyce_platform::noyce_home().join("session.json");
    let read = (path.clone(), stamp(&path), stamp(&session));
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    let last = last.get_or_insert_default();
    if last.read.as_ref() == Some(&read)
        && let Some(seat) = &last.seat
    {
        return seat.clone();
    }
    let owner = session_owner();
    let there = std::fs::read(&path);
    let state = match &there {
        Ok(bytes) => serde_json::from_slice::<State>(bytes).ok(),
        Err(_) => Some(State::default()),
    };
    let seat = match (owner, &state) {
        (None, _) => Seat::SignedOut,
        // What is broken says nothing about who has him.
        (Some(_), None) => Seat::Cannot,
        (Some(owner), Some(state)) => {
            // A renewed sign-in changes nothing here.
            let same = last.state.owner == owner && last.state.has_same_seat(state);
            match &last.seat {
                Some(Seat::In(seat)) if same => Seat::In(Arc::clone(seat)),
                _ => seated(state, &owner),
            }
        }
    };
    last.read = Some(read);
    last.state = state.unwrap_or_default();
    last.seat = Some(seat.clone());
    seat
}

impl State {
    /// Whether what [`seated`] is made from is the same.
    fn has_same_seat(&self, other: &Self) -> bool {
        self.owner == other.owner
            && self.id == other.id
            && self.keys == other.keys
            && self.stopped == other.stopped
            && self.members == other.members
            && self.roster == other.roster
    }

    /// Whether the person took this device out of Jake's devices, here or from another one.
    fn left(&self) -> bool {
        let itself = |op: &str| matches!(op, "remove" | "forget");
        let own = self.finished.as_ref().is_some_and(|it| itself(&it.0));
        let owes = self.owed.as_ref();
        let own = own || owes.is_some_and(|it| it.then.is_none() && itself(&it.op));
        self.stopped == Some(Stopped::Removed) || own && self.join.is_none() && self.via.is_none()
    }
}

/// What this device is to Jake of the account `owner`.
fn seated(state: &State, owner: &str) -> Seat {
    if state.owner != owner {
        return if state.owner.is_empty() {
            Seat::Without
        } else {
            Seat::Other
        };
    }
    let ring = ring(state).filter(|_| state.stopped.is_none());
    let Some(ring) = ring else {
        return match state.stopped {
            _ if state.left() && state.left_here => Seat::Left,
            _ if state.left() => Seat::Removed,
            None if state.join.is_none() && state.via.is_none() && !state.was_in => Seat::Without,
            _ => Seat::Cannot,
        };
    };
    // One that came back with the recovery code writes itself onto the list first.
    let known = state.members.member(&state.id).is_some();
    let between = ring.newest().between(owner);
    let (Ok(proof), Ok(between), true) = (proof(state, &ring), between, known) else {
        return Seat::Cannot;
    };
    Seat::In(Arc::new(Seated {
        owner: owner.to_owned(),
        me: state.id.clone(),
        ring,
        proof,
        between: hex(between.as_slice()),
        devices: state.members.devices.clone(),
        roster_version: state.roster.as_ref().map_or(0, |it| it.version),
        alone_since: state.alone_since,
    }))
}

/// Answers when to look again.
async fn once() -> Duration {
    let _guard = LOCK.lock().await;
    let before = load(&state_path());
    // A device that has nothing to do with Jake's key asks the account nothing.
    if !follows(&before) {
        return SELDOM;
    }
    let Ok(client) = link::client() else {
        return ROUND;
    };
    let Ok((auth, mut state)) = open(&client).await else {
        // Signed out, or without a connection.
        return if session_owner().is_some() {
            ROUND
        } else {
            SELDOM
        };
    };
    let cloud = Rest {
        client: &client,
        auth: &auth,
    };
    if let Err(error) = round(&cloud, &mut state, &this_computer(), Utc::now()).await {
        state.trouble = error;
    }
    if state != before {
        if save(&state_path(), &state).is_err() {
            tracing::warn!("could not save the state of Jake's devices");
        }
        crate::changes::notify(&["jake"], Vec::new());
    }
    next_look(&state, Utc::now())
}

fn refusal(message: &str) -> Value {
    json!({"type": "error", "request_type": "jake_devices", "message": message})
}

/// A new number for one sealed question.
fn challenge(numbers: &StdMutex<Numbers>, now: i64) -> Result<String, String> {
    let number = hex(&random::<16>()?);
    if let Ok(mut all) = numbers.lock() {
        all.give(number.clone(), now);
    }
    Ok(number)
}

/// Opens what a phone or browser sealed with Jake's newest key: the keyring it opened with, the
/// numbers of the exchange, and the request inside. `None` for everything else: a number this
/// computer did not give out or that was used, another key or an older one, a changed byte, or a
/// computer that stopped using the key.
fn unsealed(state: &State, at: &At<'_>, request: &Value) -> Option<(Keyring, Exchange, Value)> {
    let word = |key: &str| request[key].as_str().unwrap_or_default();
    let with = Exchange {
        computer: word("computer").to_owned(),
        phone: word("phone").to_owned(),
    };
    // Used up before anything is opened: a number is good once, whatever came with it.
    let fresh = at
        .numbers
        .lock()
        .is_ok_and(|mut all| all.take(&with.computer, at.now.timestamp()));
    if !fresh || state.stopped.is_some() {
        return None;
    }
    let ring = ring(state)?;
    let generation = request["generation"].as_i64()?;
    let sealed = unhex(word("sealed"))?;
    let inside = ring
        .open_exchange(&state.owner, generation, Side::Phone, &with, &sealed)
        .ok()?;
    Some((ring, with, serde_json::from_slice(&inside).ok()?))
}

/// Answers `{"type":"jake_devices","op":...}` from the app, a phone or `noyce jake`.
///
/// Without `op` it is the view. `look` runs a round first. `set_up`, `join`, `cancel`, `find` and
/// `approve` (`code`), `remove` (`device`, and `keep` once the person confirmed who stays), `trust`
/// (`device`, whose key this computer did not take: that was the person),
/// `recovery_new`, `recovery_saved`, `recover` (`code`), `start_over` (`confirm`), `forget`,
/// `expect` (`id`, `key`, `generation`) and `add_ssh` (`target_id`) change or answer something.
/// `challenge` gives a number for one `sealed` request (`computer`, `phone`, `generation`,
/// `sealed`), which holds one of the others.
pub(crate) async fn command(db: &Arc<Mutex<Database>>, request: &Value, asked: Asked) -> Value {
    let op = request["op"].as_str().unwrap_or("state");
    if op == "challenge" {
        return match challenge(&GIVEN, Utc::now().timestamp()) {
            Ok(number) => json!({"type": "jake_devices", "nonce": number}),
            Err(message) => refusal(&message),
        };
    }
    let _guard = LOCK.lock().await;
    let Ok(client) = link::client() else {
        return refusal("Noyce could not reach your account. Try again.");
    };
    let (auth, mut state) = match open(&client).await {
        Ok(opened) => opened,
        Err(message) if op == "state" || op == "look" => {
            return json!({"type": "jake_devices", "on": true, "state": "signed_out", "note": message});
        }
        Err(message) => return refusal(&message),
    };
    let before = load(&state_path());
    let cloud = Rest {
        client: &client,
        auth: &auth,
    };
    let me = this_computer();
    let at = At {
        me: &me,
        now: Utc::now(),
        numbers: &GIVEN,
    };
    let reply = handle(db, &cloud, &mut state, request, asked, &at).await;
    // Saved also after a refusal: a key that was started, and a call that is still owed, are
    // kept whatever came after them.
    if state != before {
        if let Err(message) = save(&state_path(), &state) {
            return refusal(&message);
        }
        WAKE.notify_one();
        crate::changes::notify(&["jake"], Vec::new());
    }
    reply
}

/// One request on the state as it was opened. A sealed one is opened, answered as what a device
/// with Jake's key may ask, and its answer sealed for the same exchange: whoever passes it on
/// reads neither.
async fn handle<C: Cloud>(
    db: &Arc<Mutex<Database>>,
    cloud: &C,
    state: &mut State,
    request: &Value,
    asked: Asked,
    at: &At<'_>,
) -> Value {
    if request["op"] != "sealed" {
        return answer(db, cloud, state, request, asked, at).await;
    }
    let Some((ring, with, inside)) = unsealed(state, at, request) else {
        return refusal(ONLY_HERE);
    };
    let owner = state.owner.clone();
    let asked = Asked::Key(ring.generation());
    let reply = answer(db, cloud, state, &inside, asked, at).await;
    // With the key the question came with. After a removal that is the older one, which the
    // removed device has too: `answer` puts nothing in it that this device must not read.
    let sealed = random().and_then(|salt| {
        let content = reply.to_string();
        ring.seal_exchange(&owner, Side::Computer, &with, salt, content.as_bytes())
            .map_err(broken)
    });
    match sealed {
        Ok(sealed) => json!({"type": "jake_devices", "sealed": hex(&sealed)}),
        Err(message) => refusal(&message),
    }
}

/// Brings this device up to the account before a request: what it owes is sent, and whatever
/// changes the list starts from the newest one.
async fn catch_up<C: Cloud>(
    cloud: &C,
    state: &mut State,
    op: &str,
    asked: Asked,
    at: &At<'_>,
) -> Result<(), String> {
    let changes = matches!(
        op,
        "look" | "find" | "approve" | "remove" | "recovery_new" | "recovery_saved" | "add_ssh"
    );
    if changes {
        round(cloud, state, at.me, at.now).await?;
        // What the account answered wrongly stops every change but one: a device can always be
        // removed, from what this device itself knows.
        if !(state.trouble.is_empty() || op == "look" || op == "remove") {
            return Err(state.trouble.clone());
        }
    } else if !matches!(op, "state" | "forget" | "cancel") {
        settle(cloud, state, at.me, at.now).await?;
        hear(cloud, state).await?;
    }
    // This computer may have been behind when it opened the question. A device that was removed
    // meanwhile still has the key it was sealed with, so that key has to be the newest now too.
    let behind = match asked {
        Asked::Key(sealed_with) => ring(state).map(|it| it.generation()) != Some(sealed_with),
        Asked::Here | Asked::Far => false,
    };
    (!behind).then_some(()).ok_or_else(|| ONLY_HERE.to_owned())
}

/// The devices the person confirmed, each with the key it was shown with. `None` when the
/// request has no such list: then nothing is removed, and the question is the answer.
fn kept(keep: &Value) -> Option<Vec<(String, String)>> {
    keep.as_array()?
        .iter()
        .map(|it| {
            Some((
                it["id"].as_str()?.to_owned(),
                it["key"].as_str()?.to_owned(),
            ))
        })
        .collect()
}

/// Asks who stays when a device is taken off, or takes it off once the person said so.
async fn take_off<C: Cloud>(
    cloud: &C,
    state: &mut State,
    me: &Me,
    (asked, request): (Asked, &Value),
    now: DateTime<Utc>,
    more: &mut Value,
) -> Result<(), String> {
    // By its id, never by a name: a name is what a list says.
    let id = request["device"].as_str().unwrap_or_default();
    let Some(keep) = kept(&request["keep"]) else {
        // Nothing is removed before the person has seen who stays.
        more["confirm"] = question(state, id)?;
        return Ok(());
    };
    let itself = id == state.id;
    let done = remove(cloud, state, me, (id, &keep), now).await;
    // Its keys are gone, also when the account has not answered yet.
    if itself && id != state.id && asked == Asked::Here {
        state.left_here = true;
    }
    match done {
        // Somebody started the next key meanwhile, so what was shown is not what is there any
        // more. The person is asked again.
        Err(message) if message == SAME_MOMENT => {
            round(cloud, state, me, now).await?;
            more["confirm"] = question(state, id)?;
            more["again"] = json!(SAME_MOMENT);
            Ok(())
        }
        Ok(()) => {
            more["removed"] = json!(id);
            Ok(())
        }
        Err(message) => Err(message),
    }
}

/// Does what one request asks, on a device that is up to the account.
async fn act<C: Cloud>(
    db: &Arc<Mutex<Database>>,
    cloud: &C,
    state: &mut State,
    request: &Value,
    (asked, at): (Asked, &At<'_>),
    more: &mut Value,
) -> Result<(), String> {
    let op = request["op"].as_str().unwrap_or("state");
    let (me, now) = (at.me, at.now);
    let word = |key: &str| request[key].as_str().unwrap_or_default();
    match op {
        "state" | "look" => Ok(()),
        "set_up" => set_up(cloud, state, me, now).await,
        "join" => begin(cloud, state, me, now).await.map(drop),
        "cancel" => {
            // Only here. The row says nothing without the code, and the account clears it away.
            state.join = None;
            Ok(())
        }
        "find" => {
            let found = find(cloud, state, word("code"), now).await?;
            more["device"] = json!({
                "id": found.row.id, "name": found.row.name, "kind": found.row.kind, "in": found.ours,
            });
            Ok(())
        }
        "approve" => {
            more["approved"] = json!(approve(cloud, state, word("code"), now).await?);
            Ok(())
        }
        // The key this computer did not take is the person's after all.
        "trust" => {
            let by = state.asks.clone().filter(|it| it.id == word("device"));
            let by = by.ok_or(NOT_ASKED)?;
            state.known.meet(&by, now.timestamp());
            state.known.trust(&by.id);
            round(cloud, state, me, now).await
        }
        // It is not. The account goes by that key now, so this computer follows it once, to make
        // the next one without that device. Nothing of it stays unless the person goes on.
        "remove" if state.asks.is_some() => {
            if asked != Asked::Here {
                return Err(ONLY_HERE.to_owned());
            }
            let mut ahead = State {
                anyway: asked_about(state),
                ..state.clone()
            };
            round(cloud, &mut ahead, me, now).await?;
            let done = take_off(cloud, &mut ahead, me, (asked, request), now, more).await;
            ahead.anyway = None;
            if ahead.owed.is_some() || (done.is_ok() && more["confirm"].is_null()) {
                *state = ahead;
            }
            done
        }
        "remove" => take_off(cloud, state, me, (asked, request), now, more).await,
        "recovery_new" => {
            new_recovery(cloud, state, me, now).await?;
            // To a phone it goes sealed with the newest key. At this computer the view has it.
            if matches!(asked, Asked::Key(_)) {
                more["recovery_code"] = json!(state.code);
            }
            Ok(())
        }
        "recovery_saved" => saved(cloud, state, now).await,
        "recover" => recover(cloud, state, me, word("code"), now).await,
        "start_over" if confirmed(word("confirm")) => start_over(cloud, state, me, now).await,
        "start_over" => Err(format!(
            "Type \"{CONFIRM}\" to delete Jake from your account and begin again."
        )),
        "forget" if holds(state) => {
            Err("This computer reads Jake. Take it off his devices first.".to_owned())
        }
        "forget" => {
            forget(state);
            state.left_here = true;
            state.was_in = false;
            // The person wants nothing of him here any more.
            state.finished = Some((op.to_owned(), state.id.clone()));
            Ok(())
        }
        "expect" => {
            let from = Via {
                id: word("id").to_owned(),
                key: word("key").to_owned(),
                generation: request["generation"].as_i64().unwrap_or_default(),
            };
            more["listed"] = json!(expect(cloud, state, me, from).await?);
            Ok(())
        }
        "add_ssh" => {
            more["approved"] = json!(over_ssh(db, cloud, state, word("target_id"), now).await?);
            Ok(())
        }
        _ => Err("Jake's devices do not know that request.".to_owned()),
    }
}

/// Answers one request that is not sealed, or the inside of one that was.
async fn answer<C: Cloud>(
    db: &Arc<Mutex<Database>>,
    cloud: &C,
    state: &mut State,
    request: &Value,
    asked: Asked,
    at: &At<'_>,
) -> Value {
    let op = request["op"].as_str().unwrap_or("state");
    if !allowed(asked, op) {
        return refusal(ONLY_HERE);
    }
    let mut more = json!({});
    let owed = state.owed.as_ref().map(|it| it.op.clone());
    let mut done = catch_up(cloud, state, op, asked, at).await;
    // The same button again finishes what it began: once the account took that, it is done, and
    // is not done a second time.
    let again = done.is_ok() && state.owed.is_none() && owed.is_some_and(|owed| same(&owed, op));
    if again && op == "remove" {
        more["removed"] = json!(request["device"]);
    }
    if again && op == "recovery_new" && matches!(asked, Asked::Key(_)) {
        // The phone that asked has not seen the code yet: the first answer said not finished.
        more["recovery_code"] = json!(state.code);
    }
    if done.is_ok() && !again {
        done = act(db, cloud, state, request, (asked, at), &mut more).await;
        if done.as_ref().is_err_and(|error| error == BEHIND) {
            // Another device wrote first. This one follows it and tries once more by itself.
            done = match catch_up(cloud, state, op, asked, at).await {
                Ok(()) => act(db, cloud, state, request, (asked, at), &mut more).await,
                Err(message) => Err(message),
            };
        }
    }
    // A step that is begun and kept is no failure: the view says that it is not finished.
    let begun = state
        .owed
        .as_ref()
        .is_some_and(|it| op == "look" || same(&it.op, op));
    match done {
        Ok(()) => {}
        Err(message) if message == PENDING && begun => {}
        Err(message) => return refusal(&shown(message)),
    }
    let mut reply = view(state, asked == Asked::Here);
    reply["asked"] = json!(match asked {
        Asked::Here => "here",
        Asked::Far => "far",
        Asked::Key(_) => "key",
    });
    if ring(state).is_none() && state.join.is_none() {
        // Whether to offer the first setup, or adding this device to what is there.
        reply["account_has_jake"] = json!(cloud.has_keys().await.unwrap_or(false));
    }
    if let (Some(reply), Some(more)) = (reply.as_object_mut(), more.as_object()) {
        reply.extend(more.clone());
    }
    reply
}

const SSH_TIMEOUT: Duration = Duration::from_secs(45);
const NO_ANSWER: &str = "Noyce on that machine did not answer. Check that it is set up there, signed in to your account and up to date, then try again.";

/// Lets in a computer that Noyce was set up on over SSH. Both keys travel over that connection,
/// which the person opened, so no code is typed: setting it up was the yes.
async fn over_ssh<C: Cloud>(
    db: &Arc<Mutex<Database>>,
    cloud: &C,
    state: &mut State,
    target_id: &str,
    now: DateTime<Utc>,
) -> Result<String, String> {
    let (own, ring) = ready(state)?;
    let (target, platform) = {
        let guard = db.lock().await;
        let target = crate::ssh::load_targets(&guard)
            .into_iter()
            .find(|it| it.id == target_id);
        let record = crate::ssh_always_on::load_records(&guard).remove(target_id);
        (target, record.and_then(|it| it.platform))
    };
    let target = target.ok_or("That SSH machine is not saved.")?;
    let platform = platform.ok_or("Set up Noyce on that machine first.")?;
    let windows = platform == noyce_core::always_on::RemotePlatform::Windows;
    // On standard input: a command line can be read by others on that machine.
    let said = format!("{}\n{}\n{}\n", state.id, own.me.key(), ring.generation());
    let ran = crate::ssh_always_on::run_for_platform(
        &target,
        platform,
        join::expect_script(windows),
        Some(said.into_bytes()),
        SSH_TIMEOUT,
    )
    .await
    .map_err(|reply| reply["message"].as_str().unwrap_or(NO_ANSWER).to_owned())?;
    let printed = String::from_utf8_lossy(&ran.stdout);
    let reply: Value = join::expect_reply(&printed)
        .and_then(|it| serde_json::from_str(it).ok())
        .ok_or(NO_ANSWER)?;
    if reply["on"] == false {
        return Err("Noyce on that machine does not keep Jake in your account yet.".to_owned());
    }
    let new: Member = serde_json::from_value(reply["listed"].clone())
        .map_err(|_| reply["message"].as_str().unwrap_or(NO_ANSWER).to_owned())?;
    let name = new.name.clone();
    admit_by_hand(cloud, state, new, now).await?;
    Ok(name)
}

/// Noyce was just set up and signed in on a machine over SSH. When this computer has Jake's key,
/// that machine gets it too. Nothing happens otherwise, and a failure is not said: the person
/// can still add it by hand.
pub(crate) fn after_ssh_setup(db: &Arc<Mutex<Database>>, target_id: &str) {
    let (db, request) = (
        db.clone(),
        json!({"type": "jake_devices", "op": "add_ssh", "target_id": target_id}),
    );
    tokio::spawn(async move {
        if command(&db, &request, Asked::Here).await["type"] == "error" {
            tracing::debug!("a machine set up over SSH did not get Jake's key");
        }
    });
}

/// What the app shows. The code of a new device, its picture and the recovery code are only for
/// the device itself. Names and "first seen" are what this device knows, not what a list says.
fn view(state: &State, here: bool) -> Value {
    let has = ring(state).is_some();
    let kind = match (&state.stopped, &state.join, &state.via) {
        (Some(Stopped::Removed), ..) => "removed",
        (Some(Stopped::Cannot), ..) => "cannot",
        (None, Some(_), _) => "joining",
        (None, None, _) if has => "ready",
        (None, None, Some(_)) => "arriving",
        (None, None, None) => "none",
    };
    // A removal the account has not answered: who goes stays on the list, marked.
    let staying = match &state.owed {
        Some(Owed {
            call: Call::Remove(call),
            then: Some(_),
            ..
        }) => Some(&call.sealed),
        _ => None,
    };
    let devices: Vec<Value> = state
        .members
        .devices
        .iter()
        .filter(|_| has)
        .map(|it| {
            let known = state.known.get(&it.id);
            json!({
                "id": it.id, "name": it.name, "kind": it.kind, "me": it.id == state.id,
                "first_seen": known.map(|known| known.first_seen),
                "listed_as": known.and_then(|known| known.renamed.clone()),
                "removing": staying.is_some_and(|staying| !staying.contains_key(&it.id)),
            })
        })
        .collect();
    // A removal makes a new recovery code. While the account has not answered, nobody knows
    // whether the old one still opens Jake, so it is not called saved.
    let replacing = staying.is_some();
    let recovery = if !has {
        "none"
    } else if state.recovery_lost {
        "lost"
    } else if state.members.saved && !replacing {
        "saved"
    } else {
        "unsaved"
    };
    let mut reply = json!({
        "type": "jake_devices",
        "on": true,
        "state": kind,
        "me": state.id,
        "devices": devices,
        "note": (!state.trouble.is_empty()).then_some(&state.trouble),
        "recovery": recovery,
        "pending": (state.owed.is_some() || state.unlisted).then_some(PENDING),
        "alone_since": state.alone_since,
        "asks": asked_about(state).map(|it| json!({
            "id": it.id, "name": it.name, "kind": it.kind,
            "lost": state.lost.jake_devices.contains(&it.id),
            "first_seen": state.known.get(&it.id).map(|known| known.first_seen),
        })),
    });
    if let Some(ring) = ring(state) {
        // A counter, not a secret: a phone sees from it whether the key it holds is the newest.
        reply["generation"] = json!(ring.generation());
    }
    if here && !state.code.is_empty() {
        reply["recovery_code"] = json!(state.code);
    }
    if let Some(join) = &state.join {
        reply["until"] = json!(join.until);
        reply["wrong"] = json!(join.wrong.then_some(WRONG_ANSWER));
        if here {
            reply["code"] = json!(join.code);
            // A picture of the code itself: whatever scans it reads the same characters.
            reply["qr"] = json!(noyce_core::device::render_qr_svg(&join.code).ok());
        }
    }
    reply
}

#[cfg(test)]
#[path = "devices_tests.rs"]
mod tests;

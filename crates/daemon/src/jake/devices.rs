//! Jake's devices: which of the person's devices have his key, how a new one gets it, and how one
//! is removed. The rules and the sealing are in `noyce_core::jake` (`join`, `keyring`, `roster`,
//! `vault`, `recovery`); this keeps what a device has to remember and talks to the account.
//!
//! Being signed in is not enough to read Jake, and neither is Remote: a device has his key only
//! after the person typed or scanned its code on a device that has it, after it was set up from
//! such a device over SSH, or with the recovery code.
//!
//! A phone or browser reaches this computer through Remote, and the keys of that connection pass
//! through the account. So whoever runs the account may sit in the middle of it. What changes who
//! reads Jake is therefore asked and answered sealed with Jake's newest key ([`unsealed`]): the
//! middle reads no code, cannot ask in the phone's place, and cannot use a question twice.
//!
//! What this device remembers is one owner-only file in Noyce's folder: its own private key,
//! Jake's keys, and the last list of devices it could open. Nothing of it goes to the account, a
//! log or a reply, and the code of a new device is shown at that device only.
//!
//! Off unless `NOYCE_JAKE_ACCOUNT=1` is set: nothing else in Noyce uses the account for Jake yet.

use super::devices_cloud::{
    AccountRow, Cloud, CloudError, DeviceRow, KeyRow, RECOVERY, Rest, RosterRow, unhex,
};
use super::link;
use chrono::{DateTime, Utc};
use noyce_core::credential_sync::{parse_key, valid_host_id};
use noyce_core::jake::join::{self, JoinCode};
use noyce_core::jake::keyring::{Exchange, Keyring, Offered, Side};
use noyce_core::jake::recovery::{RecoveryCode, RecoveryCopy};
use noyce_core::jake::roster::{self, Member, Roster};
use noyce_core::jake::vault::{
    Device, Item, JakeKey, Read, SealedKey, Seen, TrustedDevice, VaultError,
};
use noyce_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;
use tokio::sync::{Mutex, Notify};

const STATE_FILE: &str = "jake-devices.json";
/// How often a device looks for a new list, a new key or its answer.
const ROUND: Duration = Duration::from_secs(30);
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
const UPDATE: &str =
    "A newer Noyce wrote the list of devices. Update Noyce on this device to change it.";
pub(super) const STALLED: &str = "Your account says there is a newer key, and none of your devices sent it to this one. This device keeps the key it has. Removing a device starts a new key for all the others.";
pub(super) const ALREADY: &str = "Jake's key is already in your account. Add this device from one that has it, or type your recovery code.";
pub(super) const ALREADY_IN: &str = "That device was let in already.";
const SAME_MOMENT: &str =
    "Another of your devices changed Jake's devices at the same moment. Try again.";
pub(super) const RECOVERY_WRONG: &str = "That recovery code does not open Jake. A code from before a device was removed stopped working then.";
pub(super) const RECOVERY_BEHIND: &str = "Your account did not give this device the newest list of Jake's devices, so it did not take one. Try again, or add this device from one that has Jake.";
pub(super) const RECOVERY_OLD: &str =
    "That recovery code is from before a device was removed. Type the newest one you saved.";
const NOT_SAVED: &str = "Noyce could not save Jake's keys on this device.";
const BROKEN: &str = "Noyce could not make a key. Nothing was changed.";
pub(super) const ONLY_HERE: &str =
    "This is done at the computer itself, or from a phone or browser that has Jake's newest key.";
pub(super) const CONFIRM: &str = "start over";

/// Why this device stopped using Jake's key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Stopped {
    /// A device with Jake's key wrote a list without this one. Its keys are deleted.
    Removed,
    /// The account moved on to a key nobody sent here. That is what a removal looks like when
    /// this device was off, and also what a dishonest server can make up, so the keys stay until
    /// the person decides.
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

/// The device that lets this one in. Its key reached this device with an answer made with the
/// code, or over a connection the person opened by hand (SSH). Jake's key is taken from it once,
/// and only complete up to `generation`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Via {
    pub id: String,
    pub key: String,
    pub generation: i64,
}

/// What this device remembers. It holds its private key and Jake's keys: owner-only storage.
#[derive(Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct State {
    /// Account the rest belongs to; another account starts from nothing.
    pub owner: String,
    /// This device's id in the account.
    pub id: String,
    /// Its X25519 private key, hex.
    private: String,
    /// `Keyring::stored`, or empty while it has no key of Jake's.
    keys: String,
    /// What it remembers of the sealed list of devices.
    pub roster: Option<Seen>,
    /// The list as it last opened it.
    pub members: Roster,
    pub join: Option<Join>,
    pub via: Option<Via>,
    pub stopped: Option<Stopped>,
    /// A new recovery code was shown and the person has not said that they saved it.
    pub unsaved: bool,
    /// The recovery copy in the account is not the one a device of the person's made.
    pub recovery_lost: bool,
    /// What the last round could not do, in plain words.
    pub trouble: String,
}

impl std::fmt::Debug for State {
    /// Everything but the keys and the code.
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

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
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
        CloudError::Refused(_) => SAME_MOMENT,
        CloudError::Failed => "Noyce could not reach your account. Try again.",
    }
    .to_owned()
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

/// The devices a key may come from: the approved ones, the one that is letting this device in,
/// and this device itself, which seals a key it started for itself too.
fn trusted(state: &State, own: &Own) -> Vec<TrustedDevice> {
    let mut all = state.members.trusted().unwrap_or_default();
    if let Some(via) = &state.via
        && let Some(it) = device_of(&via.id, &via.key)
    {
        all.push(it);
    }
    all.push(own.me.clone());
    all
}

/// Whether the list names this device with the key it has now.
fn names(list: &Roster, state: &State, own: &Own) -> bool {
    list.member(&state.id)
        .is_some_and(|it| it.key == own.me.key())
}

fn device_of(id: &str, key: &str) -> Option<TrustedDevice> {
    TrustedDevice::approved(id, parse_key(key).ok()?).ok()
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

/// Makes this device's own key when it has none, and starts from nothing for another account.
///
/// # Errors
/// In plain words when no key could be made.
pub(crate) fn identify(state: &mut State, owner: &str, id: &str) -> Result<(), String> {
    if state.owner != owner || state.id != id {
        *state = State {
            owner: owner.to_owned(),
            id: id.to_owned(),
            ..State::default()
        };
    }
    if parse_key(&state.private).is_err() {
        forget(state);
        state.private = hex(&random::<32>()?);
    }
    Ok(())
}

/// Deletes Jake's keys and everything that came with them here. This device's own key stays.
pub(crate) fn forget(state: &mut State) {
    *state = State {
        owner: std::mem::take(&mut state.owner),
        id: std::mem::take(&mut state.id),
        private: std::mem::take(&mut state.private),
        ..State::default()
    };
}

/// Begins again on this device with a new key of its own. A list from before this device was
/// removed names its old key, so nothing from then can pass for now.
fn fresh(state: &mut State) -> Result<Own, String> {
    forget(state);
    state.private = hex(&random::<32>()?);
    own(state)
}

/// Whether this device has Jake's key in use, so it does not ask for it again.
fn holds(state: &State) -> bool {
    ring(state).is_some() && state.stopped.is_none()
}

/// Lists this device again from nothing, with the key it has now. An older row goes first, and
/// the keys sealed for it with it.
async fn relist<C: Cloud>(
    cloud: &C,
    state: &State,
    own: &Own,
    me: &Me,
    tag: Option<String>,
) -> Result<(), String> {
    cloud.unlist(&state.id).await.map_err(words)?;
    cloud.list(&row(state, own, me, tag)).await.map_err(words)
}

/// Seals `next` as the version after the one this device has seen, with its newest key.
fn seal_roster(state: &State, ring: &Keyring, next: &Roster) -> Result<(RosterRow, Seen), String> {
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
    let row = RosterRow {
        version: item.version,
        generation: item.generation,
        format: item.format,
        sealed: item.sealed,
    };
    Ok((row, seen))
}

/// Writes `next` as the list after the one this device has seen.
async fn write_roster<C: Cloud>(
    cloud: &C,
    state: &mut State,
    ring: &Keyring,
    next: Roster,
) -> Result<(), String> {
    let (row, seen) = seal_roster(state, ring, &next)?;
    cloud
        .put_roster(row.version - 1, &row)
        .await
        .map_err(words)?;
    state.roster = Some(seen);
    state.members = next;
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

/// Opens the keys of generations this device does not have yet, from the devices it trusts.
/// Answers whether the account is still ahead of it.
async fn follow<C: Cloud>(
    cloud: &C,
    state: &mut State,
    own: &Own,
    ring: &mut Keyring,
    generation: i64,
) -> Result<bool, String> {
    let from = trusted(state, own);
    let mut rows = cloud.keys(&state.id).await.map_err(words)?;
    rows.sort_by_key(|row| row.generation);
    for row in &rows {
        if row.generation <= ring.generation() {
            continue;
        }
        // What cannot be opened was not sealed by one of the person's devices for this one.
        if let Ok(key) = own.device.open_key(&from, &sealed_key(row))
            && ring.add(key).is_err()
        {
            return Err(OLDER.to_owned());
        }
    }
    keep(state, ring);
    Ok(ring.generation() < generation)
}

/// The first device: makes Jake's key and the recovery code. Answers the code, to show once.
///
/// # Errors
/// In plain words, also when the account has his key already.
pub(crate) async fn set_up<C: Cloud>(
    cloud: &C,
    state: &mut State,
    me: &Me,
) -> Result<String, String> {
    if holds(state) {
        return Err(HAS_KEY.to_owned());
    }
    let taken =
        |account: &Option<AccountRow>| account.as_ref().is_some_and(|it| it.roster.is_some());
    let before = cloud.account().await.map_err(words)?;
    if taken(&before) || cloud.has_keys().await.map_err(words)? {
        return Err(ALREADY.to_owned());
    }
    // What this device had stays until the new key is in the account.
    let mut next = state.clone();
    let own = fresh(&mut next)?;
    // Listing a device makes the account's row.
    relist(cloud, &next, &own, me, None).await?;
    let account = cloud.account().await.map_err(words)?;
    let account = account.ok_or_else(|| words(CloudError::NotSetUp))?;
    let key = JakeKey::after(account.generation, random()?, random()?).map_err(broken)?;
    let code = RecoveryCode::new(random()?);
    let mine = own
        .device
        .seal_key(&key, &own.me, random()?)
        .map_err(broken)?;
    let copy = code
        .seal_key(&state.owner, &key, random()?)
        .map_err(broken)?;
    let sealed = BTreeMap::from([
        (state.id.clone(), mine.sealed),
        (RECOVERY.to_owned(), copy.clone()),
    ]);
    cloud
        .put_keys(&state.id, key.generation(), true, &sealed)
        .await
        .map_err(|error| match error {
            CloudError::Refused(_) => ALREADY.to_owned(),
            other => words(other),
        })?;
    *state = next;
    let list = Roster {
        devices: vec![member(state, &own, me)],
        floor: key.generation(),
        recovery: vec![RecoveryCopy::of(key.generation(), &copy)],
    };
    let ring = Keyring::new(key);
    keep(state, &ring);
    state.unsaved = true;
    // Kept here first: if the account cannot be reached now, the next round writes it.
    state.members = list.clone();
    if let Err(error) = write_roster(cloud, state, &ring, list).await {
        state.trouble = error;
    }
    Ok(code.shown().to_string())
}

/// A new device: makes a code, lists itself with the tag that belongs to it, and waits. Answers the
/// code, to show at this device only.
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
    relist(cloud, &next, &own, me, Some(tag)).await?;
    *state = next;
    let shown = code.shown().to_string();
    state.join = Some(Join {
        code: shown.clone(),
        until: now + chrono::Duration::seconds(join::HOLDS),
        wrong: false,
    });
    Ok(shown)
}

/// Stops waiting with a code.
pub(crate) async fn cancel<C: Cloud>(cloud: &C, state: &mut State) {
    if state.join.take().is_some() {
        // Best effort: the row says nothing without the code.
        let _ = cloud.unlist(&state.id).await;
    }
}

/// The new device looks for its answer. It trusts whoever answered only when the answer was made
/// with its own code, for its own key, within the ten minutes.
async fn answer_round<C: Cloud>(
    cloud: &C,
    state: &mut State,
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
        state.join = None;
        state.trouble = RAN_OUT_HERE.to_owned();
        let _ = cloud.unlist(&state.id).await;
        return Ok(());
    };
    let rows = cloud.devices().await.map_err(words)?;
    let Some(mine) = rows.iter().find(|row| row.id == state.id) else {
        return Ok(());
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
/// generation it named are there.
async fn via_round<C: Cloud>(cloud: &C, state: &mut State) -> Result<(), String> {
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
        return Ok(());
    };
    keep(state, &ring);
    state.stopped = None;
    state.roster = None;
    state.members = Roster::default();
    Ok(())
}

/// One round: a waiting device looks for its answer and its keys, and a device that has them
/// follows the account: a newer key, a newer list, its own removal, the recovery copy.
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
    answer_round(cloud, state, now).await?;
    via_round(cloud, state).await?;
    let Ok((own, mut ring)) = ready(state) else {
        return Ok(());
    };
    let Some(account) = cloud.account().await.map_err(words)? else {
        state.stopped = Some(Stopped::Cannot);
        return Ok(());
    };
    let mut behind = match ring.offered(account.generation) {
        Err(_) => {
            state.trouble = OLDER.to_owned();
            return Ok(());
        }
        Ok(Offered::Current) => false,
        Ok(Offered::Newer) => follow(cloud, state, &own, &mut ring, account.generation).await?,
    };
    // This device was off while another one was removed. The last list under the key it still
    // has says whether it was the one, or which devices the next key may come from. Only a device
    // that has taken a list before reads it: what it remembers of that one keeps older ones out.
    if behind
        && state.roster.is_some()
        && let Some(last) = &account.farewell
        && last.generation == ring.generation()
        && let Ok(Read::New {
            content: Some(content),
            seen,
        }) = read_list(state, &ring, last)
        && let Ok(list) = Roster::read(&content)
    {
        if !names(&list, state, &own) {
            forget(state);
            state.stopped = Some(Stopped::Removed);
            return Ok(());
        }
        state.members = list;
        state.roster = Some(seen);
        behind = follow(cloud, state, &own, &mut ring, account.generation).await?;
    }
    let Some(listed) = &account.roster else {
        // Starting over empties the list and gives up the generation.
        if behind {
            state.stopped = Some(Stopped::Cannot);
        } else if state.roster.is_some() {
            state.trouble = OLDER.to_owned();
        } else if state.via.is_some() {
            // The device that lets this one in has not written its list yet.
        } else {
            // This device made the key and could not write the list then.
            let mut list = state.members.clone();
            if list.member(&state.id).is_none() {
                list = list.with(member(state, &own, me)).map_err(broken)?;
            }
            list.floor = list.floor.max(ring.floor());
            write_roster(cloud, state, &ring, list).await?;
        }
        return Ok(());
    };
    // The list is always sealed with the newest key: a removal starts the next key and its first
    // list in one step. One under an older key than this device has is from before that.
    if listed.generation < ring.generation() {
        state.trouble = OLDER.to_owned();
        return Ok(());
    }
    match read_list(state, &ring, listed) {
        Ok(Read::Same) => {}
        Ok(Read::New {
            content: Some(content),
            seen,
        }) => match Roster::read(&content) {
            // This device is new, and the one that lets it in has not written it down yet.
            Ok(list) if state.via.is_some() && !names(&list, state, &own) => return Ok(()),
            // A device with Jake's key took this one off the list.
            Ok(list) if !names(&list, state, &own) => {
                forget(state);
                state.stopped = Some(Stopped::Removed);
                return Ok(());
            }
            Ok(list) => {
                ring.raise_floor(list.floor);
                keep(state, &ring);
                state.members = list;
                state.roster = Some(seen);
                state.via = None;
            }
            Err(_) => {
                state.trouble = NOT_OURS.to_owned();
                return Ok(());
            }
        },
        Ok(Read::Newer { seen }) => {
            state.roster = Some(seen);
            state.trouble = UPDATE.to_owned();
            return Ok(());
        }
        Err(VaultError::OtherGeneration(_)) if behind => {
            state.stopped = Some(Stopped::Cannot);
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
    if behind {
        state.trouble = STALLED.to_owned();
        return Ok(());
    }
    if state.roster.as_ref().is_some_and(|seen| !seen.understood) {
        state.trouble = UPDATE.to_owned();
        return Ok(());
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
    // Sealed again with the newest key, and nothing older read once nothing older is left.
    let mut next = state.members.clone();
    if next.floor < ring.generation()
        && !cloud.stale_items(ring.generation()).await.map_err(words)?
    {
        next.floor = ring.generation();
        next.recovery.retain(|copy| copy.generation >= next.floor);
    }
    if next != state.members {
        match write_roster(cloud, state, &ring, next).await {
            Ok(()) => {
                ring.raise_floor(state.members.floor);
                keep(state, &ring);
            }
            // Another device was faster. The next round reads what it wrote.
            Err(error) => state.trouble = error,
        }
    }
    // Others seal the next key for the row this device is listed with.
    let rows = cloud.devices().await.map_err(words)?;
    match rows.iter().find(|row| row.id == state.id) {
        Some(row) if row.public_key == own.me.key() => {}
        Some(_) => relist(cloud, state, &own, me, None).await?,
        None => cloud
            .list(&row(state, &own, me, None))
            .await
            .map_err(words)?,
    }
    Ok(())
}

/// The waiting device a typed or scanned code belongs to. Nobody picks one from a list.
///
/// # Errors
/// In plain words: a typing mistake, no such device, a code that ran out, a device that is in.
pub(crate) async fn find<C: Cloud>(
    cloud: &C,
    state: &State,
    typed: &str,
    now: DateTime<Utc>,
) -> Result<(JoinCode, DeviceRow, TrustedDevice), String> {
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
    if state
        .members
        .member(&row.id)
        .is_some_and(|it| it.key == row.public_key)
    {
        return Err(ALREADY_IN.to_owned());
    }
    // The account's own clock, so this is a courtesy. The new device counts its ten minutes itself.
    let late = DateTime::parse_from_rfc3339(&row.created_at)
        .is_ok_and(|listed| (now - listed.to_utc()).num_seconds() > join::HOLDS);
    if late {
        return Err(RAN_OUT.to_owned());
    }
    Ok((code, row, device))
}

/// The person said yes: seals every key still in use for the device the code belongs to, writes it
/// into the list, and leaves the answer it checks. Answers its name.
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
    let (code, row, device) = find(cloud, state, typed, now).await?;
    let (own, ring) = ready(state)?;
    let new = Member {
        id: row.id.clone(),
        kind: row.kind.clone(),
        name: row.name.clone(),
        key: row.public_key.clone(),
    };
    admit(cloud, state, &own, &ring, new).await?;
    let answer = code
        .answer(&state.owner, &device, &own.me, ring.generation())
        .map_err(broken)?;
    cloud
        .answer(&row.id, &answer, &state.id, ring.generation())
        .await
        .map_err(words)?;
    Ok(row.name)
}

/// Seals every key still in use for a device whose key the person vouched for, and writes it into
/// the list.
async fn admit<C: Cloud>(
    cloud: &C,
    state: &mut State,
    own: &Own,
    ring: &Keyring,
    new: Member,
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
    for key in ring.in_use() {
        let sealed = own.device.seal_key(key, &to, random()?).map_err(broken)?;
        let one = BTreeMap::from([(new.id.clone(), sealed.sealed)]);
        match cloud
            .put_keys(&state.id, key.generation(), false, &one)
            .await
        {
            Ok(()) => {}
            // Sealed before: by this device when it tried a moment ago, or by another one.
            Err(CloudError::Refused(_)) => {
                let there = cloud.keys(&new.id).await.map_err(words)?;
                let ours = there.iter().any(|row| {
                    row.generation == key.generation()
                        && row.sender.as_deref() == Some(state.id.as_str())
                });
                if !ours {
                    return Err(SAME_MOMENT.to_owned());
                }
            }
            Err(error) => return Err(words(error)),
        }
    }
    write_roster(cloud, state, ring, next).await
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
) -> Result<i64, String> {
    let (own, ring) = ready(state)?;
    if new.id == state.id {
        return Err(HAS_KEY.to_owned());
    }
    // It is in already, with this key: nothing to seal again.
    if state.members.member(&new.id) != Some(&new) {
        admit(cloud, state, &own, &ring, new).await?;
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
    if holds(state) {
        return Ok(member(state, &own(state)?, me));
    }
    if from.generation < 1 || from.id == state.id || device_of(&from.id, &from.key).is_none() {
        return Err("That is no device of yours.".to_owned());
    }
    let mut next = state.clone();
    let own = fresh(&mut next)?;
    relist(cloud, &next, &own, me, None).await?;
    next.via = Some(from);
    *state = next;
    Ok(member(state, &own, me))
}

/// Seals every key still in use with a recovery code. Copies made with an older code are
/// replaced, so that one stops opening them.
async fn seal_recovery<C: Cloud>(
    cloud: &C,
    state: &State,
    ring: &Keyring,
    code: &RecoveryCode,
) -> Result<Vec<RecoveryCopy>, String> {
    let mut copies = Vec::new();
    for key in ring.in_use() {
        let copy = code
            .seal_key(&state.owner, key, random()?)
            .map_err(broken)?;
        let one = BTreeMap::from([(RECOVERY.to_owned(), copy.clone())]);
        cloud
            .put_keys(&state.id, key.generation(), false, &one)
            .await
            .map_err(words)?;
        copies.push(RecoveryCopy::of(key.generation(), &copy));
    }
    Ok(copies)
}

/// A new recovery code, to show once.
///
/// # Errors
/// In plain words.
pub(crate) async fn new_recovery<C: Cloud>(cloud: &C, state: &mut State) -> Result<String, String> {
    let (_, ring) = ready(state)?;
    let code = RecoveryCode::new(random()?);
    let mut next = state.members.clone();
    next.recovery = seal_recovery(cloud, state, &ring, &code).await?;
    // The code is shown only once the list names its copies: a device that comes back with it
    // takes no list from before it was made.
    write_roster(cloud, state, &ring, next).await?;
    state.unsaved = true;
    state.recovery_lost = false;
    Ok(code.shown().to_string())
}

/// Removes a device: a new key for those who stay, its row gone and a new recovery code, which is
/// answered to show once. The last device only leaves; the recovery code still opens him.
///
/// # Errors
/// In plain words.
pub(crate) async fn remove<C: Cloud>(
    cloud: &C,
    state: &mut State,
    id: &str,
) -> Result<Option<String>, String> {
    let (own, mut ring) = ready(state)?;
    if state.members.member(id).is_none() {
        return Err("That device is not one of Jake's.".to_owned());
    }
    if state.roster.as_ref().is_some_and(|seen| !seen.understood) {
        return Err(UPDATE.to_owned());
    }
    let itself = id == state.id;
    let mut stay = state.members.without(id);
    if stay.devices.is_empty() {
        write_roster(cloud, state, &ring, stay).await?;
        cloud.unlist(id).await.map_err(words)?;
        forget(state);
        return Ok(None);
    }
    let account = cloud.account().await.map_err(words)?;
    let last = account.map_or(0, |it| it.generation).max(ring.generation());
    // The account's own number is in `last`: one with nothing after it is no generation.
    let next = last.checked_add(1).ok_or(BROKEN)?;
    let key = ring.newest().later(next, random()?).map_err(broken)?;
    // Under the old key first. It stays in the account as the last list of that key: the device
    // that goes reads there that it was removed, by a device it trusts. Not when the account
    // counts a key nobody has: no list can be written under this one then.
    if !itself && last == ring.generation() {
        write_roster(cloud, state, &ring, stay.clone()).await?;
    }
    // A new recovery code for the new key and for every older one that is still read.
    let code = RecoveryCode::new(random()?);
    let mut older = BTreeMap::new();
    stay.recovery.clear();
    for old in ring.in_use() {
        let copy = code
            .seal_key(&state.owner, old, random()?)
            .map_err(broken)?;
        stay.recovery
            .push(RecoveryCopy::of(old.generation(), &copy));
        older.insert(old.generation(), copy);
    }
    let copy = code
        .seal_key(&state.owner, &key, random()?)
        .map_err(broken)?;
    stay.recovery
        .push(RecoveryCopy::of(key.generation(), &copy));
    let mut sealed = BTreeMap::from([(RECOVERY.to_owned(), copy)]);
    for member in &stay.devices {
        let to = member.trusted().map_err(broken)?;
        let one = own.device.seal_key(&key, &to, random()?).map_err(broken)?;
        sealed.insert(member.id.clone(), one.sealed);
    }
    ring.add(key).map_err(broken)?;
    let (row, seen) = seal_roster(state, &ring, &stay)?;
    // One step in the account: the new key for those who stay, the device gone, the old recovery
    // code of no use, and the first list under the new key. Refused, nothing of it happened.
    cloud
        .remove(&state.id, id, ring.generation(), &sealed, &older, &row)
        .await
        .map_err(words)?;
    if itself {
        forget(state);
    } else {
        keep(state, &ring);
        state.roster = Some(seen);
        state.members = stay;
        state.unsaved = true;
        state.recovery_lost = false;
    }
    Ok(Some(code.shown().to_string()))
}

/// Every device is gone: the recovery code gives Jake's keys back to this one.
///
/// # Errors
/// In plain words: a typing mistake, a code that opens nothing, or one from before a removal.
pub(crate) async fn recover<C: Cloud>(
    cloud: &C,
    state: &mut State,
    me: &Me,
    typed: &str,
) -> Result<(), String> {
    let code = RecoveryCode::parse(typed).map_err(|_| MISTYPED.to_owned())?;
    if holds(state) {
        return Err(HAS_KEY.to_owned());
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
    let (list, seen) = match &account.roster {
        // The first device never wrote its list.
        None => (Roster::default(), None),
        Some(listed) => {
            let item = Item {
                name: ring.newest().item_name(roster::NAME).map_err(broken)?,
                version: listed.version,
                generation: listed.generation,
                format: listed.format,
                deleted: false,
                sealed: listed.sealed.clone(),
            };
            let read = ring.read_item(&state.owner, &item, None, roster::FORMAT);
            let (list, seen) = match read {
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
            // This device remembers nothing, so the code has to say how new the list is: the list
            // is sealed with the newest key the code opens and names the copy the code opened.
            // Such a list was written after the code was made, and so after every removal before.
            let copy = RecoveryCopy::of(newest.generation, &newest.sealed);
            if listed.generation != ring.generation() || !list.recovery.contains(&copy) {
                return Err(RECOVERY_BEHIND.to_owned());
            }
            (list, Some(seen))
        }
    };
    let mut next = state.clone();
    let own = fresh(&mut next)?;
    relist(cloud, &next, &own, me, None).await?;
    *state = next;
    let mut wider = list.with(member(state, &own, me)).map_err(broken)?;
    wider.floor = wider.floor.max(ring.floor());
    ring.raise_floor(wider.floor);
    keep(state, &ring);
    state.roster = seen;
    state.members = list;
    write_roster(cloud, state, &ring, wider).await
}

/// Every device and the recovery code are gone: deletes Jake's keys, items and waiting messages
/// from the account and begins again here, with a new key and a new recovery code. The account
/// itself stays.
///
/// # Errors
/// In plain words.
pub(crate) async fn start_over<C: Cloud>(
    cloud: &C,
    state: &mut State,
    me: &Me,
) -> Result<String, String> {
    match cloud.start_over().await {
        // Nothing of his was there.
        Ok(()) | Err(CloudError::NotSetUp) => {}
        Err(error) => return Err(words(error)),
    }
    forget(state);
    set_up(cloud, state, me).await
}

// What follows touches this computer: its saved state, its account and its clock.

/// Whether Jake's devices are in use at all. Off until the whole of "Jake lives in the account"
/// is built; the switch goes away then.
pub(crate) fn on() -> bool {
    noyce_core::env::var_os("JAKE_ACCOUNT").is_some_and(|value| value == "1")
}

/// Whether Jake's devices reach the account from `home` (for `noyce doctor --network`).
pub(crate) fn used_in(home: &Path) -> bool {
    on() && follows(&load(&home.join(STATE_FILE)))
}

/// Whether this device has something to look for in the account: an answer to its code, the key
/// from the device that lets it in, or news for the key it uses.
fn follows(state: &State) -> bool {
    state.join.is_some() || state.via.is_some() || holds(state)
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

fn session_owner() -> Option<String> {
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

/// This computer's account, id and saved state, with its own key made when it had none.
async fn open(client: &reqwest::Client) -> Result<(crate::sync::CloudAuth, State), String> {
    let owner = session_owner().ok_or(SIGN_IN)?;
    let auth = link::auth(client).await.map_err(|_| SIGN_IN.to_owned())?;
    if auth.user_id != owner {
        return Err(SIGN_IN.to_owned());
    }
    let id = crate::account_devices::AccountDevices::default()
        .snapshot_desktop_id(&owner)
        .await
        .ok()
        .filter(|id| valid_host_id(id))
        .ok_or("This computer is not registered in your account yet. Try again in a moment.")?;
    let mut state = load(&state_path());
    identify(&mut state, &owner, &id)?;
    Ok((auth, state))
}

/// Looks for news every [`ROUND`], and at once after a change here.
pub(crate) async fn serve() {
    loop {
        if on() {
            once().await;
        }
        let _ = tokio::time::timeout(ROUND, WAKE.notified()).await;
    }
}

async fn once() {
    let _guard = LOCK.lock().await;
    let before = load(&state_path());
    // A device that has nothing to do with Jake's key asks the account nothing.
    if !follows(&before) {
        return;
    }
    let Ok(client) = link::client() else {
        return;
    };
    let Ok((auth, mut state)) = open(&client).await else {
        return;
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
/// `approve` (`code`), `remove` (`device`), `recovery_new`, `recovery_saved`, `recover` (`code`),
/// `start_over` (`confirm`), `forget`, `expect` (`id`, `key`, `generation`) and `add_ssh`
/// (`target_id`) change or answer something. `challenge` gives a number for one `sealed` request
/// (`computer`, `phone`, `generation`, `sealed`), which holds one of the others.
pub(crate) async fn command(db: &Arc<Mutex<Database>>, request: &Value, asked: Asked) -> Value {
    if !on() {
        return json!({"type": "jake_devices", "on": false});
    }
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
    // Saved also after a refusal: a key that was started is kept whatever came after it.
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
    let (me, now) = (at.me, at.now);
    let word = |key: &str| request[key].as_str().unwrap_or_default();
    let mut more = json!({});
    // Whatever changes the list starts from the newest one.
    let changes = matches!(
        op,
        "look" | "find" | "approve" | "remove" | "recovery_new" | "add_ssh"
    );
    let caught_up = if changes {
        round(cloud, state, me, now).await.and_then(|()| {
            // What the account answered wrongly stops every change but the one that mends it.
            let fine = state.trouble.is_empty()
                || op == "look"
                || (op == "remove" && state.trouble == STALLED);
            fine.then_some(()).ok_or_else(|| state.trouble.clone())
        })
    } else {
        Ok(())
    };
    // This computer may have been behind when it opened the question. A device that was removed
    // meanwhile still has the key it was sealed with, so that key has to be the newest now too.
    let behind = match asked {
        Asked::Key(sealed_with) => ring(state).map(|it| it.generation()) != Some(sealed_with),
        Asked::Here | Asked::Far => false,
    };
    let caught_up =
        caught_up.and_then(|()| (!behind).then_some(()).ok_or_else(|| ONLY_HERE.to_owned()));
    let done: Result<(), String> = match (caught_up, op) {
        (Err(message), _) => Err(message),
        (Ok(()), "state" | "look") => Ok(()),
        (Ok(()), "set_up") => set_up(cloud, state, me).await.map(|code| {
            more["recovery_code"] = json!(code);
        }),
        (Ok(()), "join") => begin(cloud, state, me, now).await.map(drop),
        (Ok(()), "cancel") => {
            cancel(cloud, state).await;
            Ok(())
        }
        (Ok(()), "find") => find(cloud, state, word("code"), now)
            .await
            .map(|(_, row, _)| {
                more["device"] = json!({"id": row.id, "name": row.name, "kind": row.kind});
            }),
        (Ok(()), "approve") => approve(cloud, state, word("code"), now).await.map(|name| {
            more["approved"] = json!(name);
        }),
        (Ok(()), "remove") => {
            // By id, or by its name where that names one device.
            let named = |it: &&Member| it.id == word("device") || it.name == word("device");
            let mut found = state.members.devices.iter().filter(named);
            let id = match (found.next(), found.next()) {
                (Some(one), None) => one.id.clone(),
                _ => word("device").to_owned(),
            };
            remove(cloud, state, &id).await.map(|code| {
                // Shown at this computer only. An answer that goes to a phone is sealed with
                // the key the removed device still has: the phone asks for a new code once it
                // has the new key.
                if asked == Asked::Here {
                    more["recovery_code"] = json!(code);
                }
            })
        }
        (Ok(()), "recovery_new") => new_recovery(cloud, state).await.map(|code| {
            more["recovery_code"] = json!(code);
        }),
        (Ok(()), "recovery_saved") => {
            state.unsaved = false;
            Ok(())
        }
        (Ok(()), "recover") => recover(cloud, state, me, word("code")).await,
        (Ok(()), "start_over") if confirmed(word("confirm")) => {
            start_over(cloud, state, me).await.map(|code| {
                more["recovery_code"] = json!(code);
            })
        }
        (Ok(()), "start_over") => Err(format!(
            "Type \"{CONFIRM}\" to delete Jake from your account and begin again."
        )),
        (Ok(()), "forget") => {
            forget(state);
            Ok(())
        }
        (Ok(()), "expect") => {
            let from = Via {
                id: word("id").to_owned(),
                key: word("key").to_owned(),
                generation: request["generation"].as_i64().unwrap_or_default(),
            };
            expect(cloud, state, me, from).await.map(|mine| {
                more["listed"] = json!(mine);
            })
        }
        (Ok(()), "add_ssh") => over_ssh(db, cloud, state, word("target_id"))
            .await
            .map(|name| {
                more["approved"] = json!(name);
            }),
        (Ok(()), _) => Err("Jake's devices do not know that request.".to_owned()),
    };
    if let Err(message) = done {
        return refusal(&message);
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
    admit_by_hand(cloud, state, new).await?;
    Ok(name)
}

/// Noyce was just set up and signed in on a machine over SSH. When this computer has Jake's key,
/// that machine gets it too. Nothing happens otherwise, and a failure is not said: the person
/// can still add it by hand.
pub(crate) fn after_ssh_setup(db: &Arc<Mutex<Database>>, target_id: &str) {
    if !on() {
        return;
    }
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

/// What the app shows. The code of a new device and its picture are only for the device itself.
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
    let devices: Vec<Value> = state
        .members
        .devices
        .iter()
        .filter(|_| has)
        .map(|it| json!({"id": it.id, "name": it.name, "kind": it.kind, "me": it.id == state.id}))
        .collect();
    let mut reply = json!({
        "type": "jake_devices",
        "on": true,
        "state": kind,
        "me": state.id,
        "devices": devices,
        "note": (!state.trouble.is_empty()).then_some(&state.trouble),
        "recovery": if !has { "none" } else if state.recovery_lost { "lost" } else if state.unsaved { "unsaved" } else { "saved" },
    });
    if let Some(ring) = ring(state) {
        // A counter, not a secret: a phone sees from it whether the key it holds is the newest.
        reply["generation"] = json!(ring.generation());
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

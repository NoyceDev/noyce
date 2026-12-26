//! Jake's devices against an account that follows the rules of the migrations, and one that does
//! not: every test that tampers reaches into the account and changes what it answers.

use super::super::devices_cloud::AccountRow;
use super::*;
use sha2::{Digest as _, Sha256};
use std::cell::Cell;
use std::sync::MutexGuard;

const OWNER: &str = "0f0e0d0c-0b0a-4908-8706-050403020100";
const UNREACHED: &str = "Noyce could not reach your account. Try again.";

/// What the account holds.
#[derive(Debug, Clone, Default)]
struct World {
    account: Option<AccountRow>,
    /// SHA-256 of the proof a device with the current key makes.
    proof: Option<Vec<u8>>,
    devices: Vec<DeviceRow>,
    keys: Vec<KeyRow>,
    /// The closing list of each key generation that ended.
    closed: BTreeMap<i64, ClosedRow>,
    /// What the device that let one in handed it, by the new device's id.
    memory: BTreeMap<String, Vec<u8>>,
    /// The key generations items are sealed with.
    items: Vec<i64>,
    /// The same of the messages that wait.
    inbox: Vec<i64>,
    /// The time the account writes on a row, and counts a quarter of an hour from.
    now: String,
    /// What it says about lost devices.
    lost: LostDevices,
}

#[derive(Default)]
struct Fake(StdMutex<World>);

impl Fake {
    fn world(&self) -> MutexGuard<'_, World> {
        self.0.lock().expect("world")
    }

    /// One function of the account: on a refusal the account is as it was.
    fn whole(
        &self,
        step: impl FnOnce(&mut World) -> Result<(), CloudError>,
    ) -> Result<(), CloudError> {
        let mut world = self.world();
        let before = world.clone();
        let done = step(&mut world);
        if done.is_err() {
            *world = before;
        }
        done
    }
}

fn no(word: &str) -> CloudError {
    CloudError::Refused(word.to_owned())
}

fn bytes(hex: &str) -> Result<Vec<u8>, CloudError> {
    unhex(hex).ok_or(CloudError::Failed)
}

impl World {
    fn account(&mut self) -> Result<&mut AccountRow, CloudError> {
        self.account.as_mut().ok_or(CloudError::NotSetUp)
    }

    fn listed(&self, id: &str) -> bool {
        self.devices.iter().any(|it| it.id == id)
    }

    /// `noyce_jake_proven`: the current generation, for a caller that has its key.
    fn proven(&mut self, proof: &str) -> Result<i64, CloudError> {
        let generation = self.account()?.generation;
        let shown = unhex(proof).map(|it| Sha256::digest(it).to_vec());
        if self.proof.is_none() || shown != self.proof {
            return Err(CloudError::Unproven);
        }
        Ok(generation)
    }

    /// `noyce_jake_put_keys`.
    fn put_keys(
        &mut self,
        sender: &str,
        generation: i64,
        start: bool,
        sealed: &BTreeMap<String, String>,
    ) -> Result<(), CloudError> {
        let current = self.account()?.generation;
        if !self.listed(sender) {
            return Err(no("unknown_device"));
        }
        let fits = if start {
            current.checked_add(1) == Some(generation)
        } else {
            (1..=current).contains(&generation)
        };
        if !fits {
            return Err(no("old_generation"));
        }
        if sealed.is_empty() {
            return Err(no("already_sealed"));
        }
        for to in sealed.keys() {
            if to != RECOVERY && !self.listed(to) {
                return Err(no("23503"));
            }
            let there = |it: &KeyRow| it.generation == generation && &it.recipient == to;
            if to != RECOVERY && self.keys.iter().any(there) {
                return Err(no("already_sealed"));
            }
        }
        for (to, sealed) in sealed {
            let sealed = bytes(sealed)?;
            self.keys
                .retain(|it| it.generation != generation || &it.recipient != to);
            self.keys.push(KeyRow {
                generation,
                recipient: to.clone(),
                sender: (to != RECOVERY).then(|| sender.to_owned()),
                sealed,
            });
        }
        if start {
            self.account()?.generation = generation;
        }
        Ok(())
    }

    /// A device's row goes, and with it the keys sealed for it and what it was handed.
    fn unlist(&mut self, id: &str) {
        self.devices.retain(|it| it.id != id);
        self.keys.retain(|it| it.recipient != id);
        self.memory.remove(id);
    }

    /// `noyce_jake_first`.
    fn first(&mut self, call: &First) -> Result<(), CloudError> {
        self.account()?;
        if self.proof.is_some() || !self.keys.is_empty() {
            return Err(no("already_set_up"));
        }
        self.put_keys(&call.sender, call.generation, true, &call.sealed)?;
        self.proof = Some(bytes(&call.next)?);
        self.account()?.roster = Some(RosterRow {
            version: 1,
            generation: call.generation,
            format: call.roster.format,
            sealed: bytes(&call.roster.sealed)?,
        });
        Ok(())
    }

    /// `noyce_jake_put_roster`.
    fn put_roster(
        &mut self,
        proof: &str,
        list: &Listing,
        leave: Option<&str>,
    ) -> Result<(), CloudError> {
        let generation = self.proven(proof)?;
        let sealed = bytes(&list.sealed)?;
        let account = self.account()?;
        let (version, format) = account
            .roster
            .as_ref()
            .map_or((0, 0), |it| (it.version, it.format));
        if version != list.version - 1 {
            return Err(no("wrong_version"));
        }
        if list.format < 1 || format > list.format {
            return Err(no("newer_format"));
        }
        account.roster = Some(RosterRow {
            version: list.version,
            generation,
            format: list.format,
            sealed,
        });
        if let Some(id) = leave {
            self.unlist(id);
        }
        Ok(())
    }

    /// `noyce_jake_seal`.
    fn seal(&mut self, proof: &str, call: &Sealing) -> Result<(), CloudError> {
        let generation = self.proven(proof)?;
        for (generation, sealed) in &call.keys {
            self.put_keys(&call.sender, *generation, false, sealed)?;
        }
        self.put_roster(proof, &call.roster, None)?;
        let Some(id) = &call.device else {
            return Ok(());
        };
        let memory = call.memory.as_deref().map(bytes).transpose()?;
        let row = self.devices.iter_mut().find(|it| &it.id == id);
        let row = row.ok_or_else(|| no("unknown_device"))?;
        row.answer.clone_from(&call.answer);
        row.answered_by = call.answer.as_ref().map(|_| call.sender.clone());
        row.answered_generation = call.answer.as_ref().map(|_| generation);
        match memory {
            Some(memory) => self.memory.insert(id.clone(), memory),
            None => self.memory.remove(id),
        };
        Ok(())
    }

    /// `noyce_jake_remove`.
    fn remove(&mut self, proof: &str, call: &Removal) -> Result<(), CloudError> {
        let current = self.proven(proof)?;
        if call.older.keys().any(|it| !(1..=current).contains(it)) {
            return Err(no("old_generation"));
        }
        for (generation, sealed) in &call.older {
            let sealed = bytes(sealed)?;
            self.keys
                .retain(|it| it.generation != *generation || it.recipient != RECOVERY);
            self.keys.push(KeyRow {
                generation: *generation,
                recipient: RECOVERY.to_owned(),
                sender: None,
                sealed,
            });
        }
        self.put_keys(&call.sender, call.generation, true, &call.sealed)?;
        // Every device the new key is not sealed for goes, a waiting one included.
        let rows = self.devices.iter();
        let gone: Vec<String> = rows
            .filter(|it| !call.sealed.contains_key(&it.id))
            .map(|it| it.id.clone())
            .collect();
        for id in gone {
            self.unlist(&id);
        }
        // Written once: a second closing list for a generation is refused.
        if self.closed.contains_key(&current) {
            return Err(no("23505"));
        }
        let closed = ClosedRow {
            format: call.closed.format,
            sealed: bytes(&call.closed.sealed)?,
        };
        self.closed.insert(current, closed);
        self.proof = Some(bytes(&call.next)?);
        self.account()?.roster = Some(RosterRow {
            version: 1,
            generation: call.generation,
            format: call.roster.format,
            sealed: bytes(&call.roster.sealed)?,
        });
        Ok(())
    }
}

impl Cloud for Fake {
    async fn lost(&self) -> Result<LostDevices, CloudError> {
        Ok(self.world().lost.clone())
    }

    async fn account(&self) -> Result<Option<AccountRow>, CloudError> {
        Ok(self.world().account.clone())
    }

    async fn devices(&self) -> Result<Vec<DeviceRow>, CloudError> {
        Ok(self.world().devices.clone())
    }

    async fn closed(&self, generation: i64) -> Result<Option<ClosedRow>, CloudError> {
        Ok(self.world().closed.get(&generation).cloned())
    }

    async fn memory(&self, id: &str) -> Result<Option<Vec<u8>>, CloudError> {
        Ok(self.world().memory.get(id).cloned())
    }

    /// `noyce_jake_list`.
    async fn list(&self, row: &DeviceRow) -> Result<(), CloudError> {
        let mut world = self.world();
        if !parse_key(&row.public_key).is_ok_and(|key| device_id(key) == row.id) {
            return Err(no("not_its_key"));
        }
        // Rows that waited longer than a quarter of an hour and never got a key go first.
        let now = DateTime::parse_from_rfc3339(&world.now).ok();
        let waited = |it: &DeviceRow| {
            let listed = DateTime::parse_from_rfc3339(&it.created_at).ok();
            now.zip(listed)
                .is_some_and(|(now, listed)| (now - listed).num_seconds() > 15 * 60)
        };
        let old: Vec<String> = world
            .devices
            .iter()
            .filter(|it| waited(it) && !world.keys.iter().any(|key| key.recipient == it.id))
            .map(|it| it.id.clone())
            .collect();
        for id in old {
            world.unlist(&id);
        }
        if world.listed(&row.id) {
            return Err(no("23505"));
        }
        if world.devices.len() >= roster::MOST {
            return Err(CloudError::Full);
        }
        let created_at = world.now.clone();
        world.devices.push(DeviceRow {
            created_at,
            answer: None,
            answered_by: None,
            answered_generation: None,
            ..row.clone()
        });
        world.account.get_or_insert(AccountRow {
            generation: 0,
            roster: None,
        });
        Ok(())
    }

    async fn keys(&self, recipient: &str) -> Result<Vec<KeyRow>, CloudError> {
        let world = self.world();
        let rows = world.keys.iter().filter(|it| it.recipient == recipient);
        Ok(rows.cloned().collect())
    }

    async fn has_keys(&self) -> Result<bool, CloudError> {
        Ok(!self.world().keys.is_empty())
    }

    async fn first(&self, call: &First) -> Result<(), CloudError> {
        self.whole(|world| world.first(call))
    }

    async fn seal(&self, proof: &str, call: &Sealing) -> Result<(), CloudError> {
        self.whole(|world| world.seal(proof, call))
    }

    async fn put_roster(
        &self,
        proof: &str,
        list: &Listing,
        leave: Option<&str>,
    ) -> Result<(), CloudError> {
        self.whole(|world| world.put_roster(proof, list, leave))
    }

    async fn remove(&self, proof: &str, call: &Removal) -> Result<(), CloudError> {
        self.whole(|world| world.remove(proof, call))
    }

    /// `noyce_jake_start_over`.
    async fn start_over(&self) -> Result<(), CloudError> {
        let mut world = self.world();
        let generation = world.account()?.generation.saturating_add(1);
        *world = World {
            account: Some(AccountRow {
                generation,
                roster: None,
            }),
            now: world.now.clone(),
            ..World::default()
        };
        Ok(())
    }

    async fn stale_items(&self, generation: i64) -> Result<bool, CloudError> {
        let world = self.world();
        let mut all = world.items.iter().chain(&world.inbox);
        Ok(all.any(|it| *it < generation))
    }
}

/// What happens to one call on its way to the account.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Lost {
    /// It never reaches the account.
    Request,
    /// The account does it, and its answer never comes back.
    Answer,
    /// The account says that the caller does not have the current key.
    Unproven,
    /// The account says that the list has another version: another device wrote it first.
    Version,
    /// Another device removes one first. Then it arrives.
    Late,
}

/// The account behind a connection on which something happens to the next call named `call`.
/// Everything else, and every call after that one, is passed on.
struct Between<'a> {
    real: &'a Fake,
    call: &'static str,
    lost: Lost,
    left: Cell<u32>,
    /// For [`Lost::Late`]: the other device, and the device it removes.
    other: Cell<Option<(State, String)>>,
}

impl<'a> Between<'a> {
    fn once(real: &'a Fake, call: &'static str, lost: Lost) -> Self {
        Self {
            real,
            call,
            lost,
            left: Cell::new(1),
            other: Cell::new(None),
        }
    }

    /// Another device removes `id` just before the next `call` of this one arrives.
    fn late(real: &'a Fake, call: &'static str, other: &State, id: &str) -> Self {
        let between = Self::once(real, call, Lost::Late);
        between.other.set(Some((other.clone(), id.to_owned())));
        between
    }

    async fn through(
        &self,
        call: &str,
        send: impl Future<Output = Result<(), CloudError>>,
    ) -> Result<(), CloudError> {
        if self.call != call || self.left.get() == 0 {
            return send.await;
        }
        self.left.set(self.left.get() - 1);
        match self.lost {
            Lost::Request => Err(CloudError::Failed),
            Lost::Answer => {
                let _done = send.await;
                Err(CloudError::Failed)
            }
            Lost::Unproven => Err(CloudError::Unproven),
            Lost::Version => Err(no("wrong_version")),
            Lost::Late => {
                if let Some((mut other, id)) = self.other.take() {
                    removes(self.real, &mut other, &id)
                        .await
                        .expect("the other removal");
                }
                send.await
            }
        }
    }
}

impl Cloud for Between<'_> {
    async fn lost(&self) -> Result<LostDevices, CloudError> {
        self.real.lost().await
    }

    async fn account(&self) -> Result<Option<AccountRow>, CloudError> {
        self.real.account().await
    }

    async fn devices(&self) -> Result<Vec<DeviceRow>, CloudError> {
        self.real.devices().await
    }

    async fn closed(&self, generation: i64) -> Result<Option<ClosedRow>, CloudError> {
        self.real.closed(generation).await
    }

    async fn memory(&self, id: &str) -> Result<Option<Vec<u8>>, CloudError> {
        self.real.memory(id).await
    }

    async fn list(&self, row: &DeviceRow) -> Result<(), CloudError> {
        self.through("list", self.real.list(row)).await
    }

    async fn keys(&self, recipient: &str) -> Result<Vec<KeyRow>, CloudError> {
        self.real.keys(recipient).await
    }

    async fn has_keys(&self) -> Result<bool, CloudError> {
        self.real.has_keys().await
    }

    async fn first(&self, call: &First) -> Result<(), CloudError> {
        self.through("first", self.real.first(call)).await
    }

    async fn seal(&self, proof: &str, call: &Sealing) -> Result<(), CloudError> {
        self.through("seal", self.real.seal(proof, call)).await
    }

    async fn put_roster(
        &self,
        proof: &str,
        list: &Listing,
        leave: Option<&str>,
    ) -> Result<(), CloudError> {
        let send = self.real.put_roster(proof, list, leave);
        self.through("put_roster", send).await
    }

    async fn remove(&self, proof: &str, call: &Removal) -> Result<(), CloudError> {
        self.through("remove", self.real.remove(proof, call)).await
    }

    async fn start_over(&self) -> Result<(), CloudError> {
        self.through("start_over", self.real.start_over()).await
    }

    async fn stale_items(&self, generation: i64) -> Result<bool, CloudError> {
        self.real.stale_items(generation).await
    }
}

fn me(name: &str) -> Me {
    Me {
        name: name.to_owned(),
        kind: "computer",
    }
}

/// A time, in seconds after the test began.
fn at(seconds: i64) -> DateTime<Utc> {
    DateTime::from_timestamp(1_800_000_000 + seconds, 0).expect("time")
}

/// Sets the account's own clock.
fn clock(cloud: &Fake, seconds: i64) {
    cloud.world().now = at(seconds).to_rfc3339();
}

/// A device that is signed in and has nothing of Jake's.
fn device() -> State {
    let mut state = State::default();
    identify(&mut state, OWNER).expect("device");
    state
}

fn refused<T>(result: Result<T, String>) -> String {
    result.map(drop).expect_err("refused")
}

fn generation(state: &State) -> i64 {
    ring(state).expect("keys").generation()
}

fn names_of(state: &State) -> Vec<&str> {
    let devices = state.members.devices.iter();
    devices.map(|it| it.name.as_str()).collect()
}

fn key_of(state: &State) -> String {
    own(state).expect("own key").me.key()
}

/// Ids in the order the account's rows are compared in.
fn ids<const N: usize>(of: [&str; N]) -> Vec<String> {
    let mut all: Vec<String> = of.iter().map(|it| (*it).to_owned()).collect();
    all.sort();
    all
}

/// Who a generation's key is sealed for in the account.
fn sealed_for(cloud: &Fake, generation: i64) -> Vec<String> {
    let world = cloud.world();
    let rows = world.keys.iter().filter(|it| it.generation == generation);
    let mut all: Vec<String> = rows.map(|it| it.recipient.clone()).collect();
    all.sort();
    all
}

/// A list as the account keeps it.
fn as_row(list: &Listing, generation: i64) -> RosterRow {
    RosterRow {
        version: list.version,
        generation,
        format: list.format,
        sealed: unhex(&list.sealed).expect("sealed"),
    }
}

/// Whether a recovery code opens the newest copy of Jake's key in the account.
fn opens(cloud: &Fake, code: &str) -> bool {
    let world = cloud.world();
    let copies = world.keys.iter().filter(|it| it.recipient == RECOVERY);
    let newest = copies.max_by_key(|it| it.generation);
    let code = RecoveryCode::parse(code).ok();
    newest
        .zip(code)
        .is_some_and(|(row, code)| code.open_key(OWNER, row.generation, &row.sealed).is_ok())
}

/// An account with a first device, and its recovery code.
async fn first() -> (Fake, State, String) {
    let cloud = Fake::default();
    clock(&cloud, 0);
    let mut a = device();
    set_up(&cloud, &mut a, &me("desk"), at(0))
        .await
        .expect("set up");
    let code = a.code.clone();
    (cloud, a, code)
}

/// A new device that `approver` lets in with its code, `seconds` after the test began.
async fn joined_at(cloud: &Fake, approver: &mut State, name: &str, seconds: i64) -> State {
    clock(cloud, seconds);
    let mut new = device();
    let code = begin(cloud, &mut new, &me(name), at(seconds))
        .await
        .expect("code");
    round(cloud, approver, &me("approver"), at(seconds + 1))
        .await
        .expect("round");
    approve(cloud, approver, &code, at(seconds + 1))
        .await
        .expect("approve");
    round(cloud, &mut new, &me(name), at(seconds + 2))
        .await
        .expect("round");
    assert!(holds(&new), "{name} did not get the key");
    new
}

async fn joined(cloud: &Fake, approver: &mut State, name: &str) -> State {
    joined_at(cloud, approver, name, 0).await
}

async fn look_at(cloud: &impl Cloud, state: &mut State, seconds: i64) {
    round(cloud, state, &me("again"), at(seconds))
        .await
        .expect("round");
}

async fn look(cloud: &impl Cloud, state: &mut State) {
    look_at(cloud, state, 30).await;
}

/// Every device on the list of `state` but `gone`, with its key: what the person confirms.
fn rest(state: &State, gone: &[&str]) -> Vec<(String, String)> {
    let devices = state.members.devices.iter();
    devices
        .filter(|it| !gone.contains(&it.id.as_str()))
        .map(|it| (it.id.clone(), it.key.clone()))
        .collect()
}

/// [`rest`] as a request carries it.
fn keep_json(state: &State, gone: &[&str]) -> Value {
    let all = rest(state, gone);
    all.iter()
        .map(|(id, key)| json!({"id": id, "key": key}))
        .collect()
}

/// Removes `id`, with every other device confirmed.
async fn removes(cloud: &impl Cloud, state: &mut State, id: &str) -> Result<(), String> {
    let keep = rest(state, &[id]);
    remove(cloud, state, &me("again"), (id, &keep), at(50)).await
}

#[tokio::test]
async fn a_new_device_is_let_in_with_its_code_and_learns_the_others() {
    let (cloud, mut a, _) = first().await;
    assert!(holds(&a));
    assert_eq!((generation(&a), names_of(&a)), (1, vec!["desk"]));
    assert_eq!(sealed_for(&cloud, 1), ids([&a.id, RECOVERY]));

    let mut b = device();
    let code = begin(&cloud, &mut b, &me("flex-pilot-vcn"), at(0))
        .await
        .unwrap();
    assert_eq!(code.len(), 23);
    // The code stays on the new device: the account has what was made with it.
    let account = format!("{:?}", cloud.world());
    assert!(!account.contains(&code) && !account.contains(&code.replace('-', "")));
    // Signed in and listed, it has nothing.
    round(&cloud, &mut b, &me("flex-pilot-vcn"), at(1))
        .await
        .unwrap();
    assert!(!holds(&b) && b.join.is_some());

    // The device that has Jake finds it by the code alone, typed the way people type.
    let typed = code.to_lowercase().replace('-', " ");
    let found = find(&cloud, &a, &typed, at(5)).await.unwrap();
    assert_eq!(
        (found.row.name.as_str(), &found.row.id, found.ours),
        ("flex-pilot-vcn", &b.id, false)
    );
    // Looking seals nothing. The yes does.
    assert_eq!(sealed_for(&cloud, 1), ids([&a.id, RECOVERY]));
    let name = approve(&cloud, &mut a, &typed, at(6)).await.unwrap();
    assert_eq!(name, "flex-pilot-vcn");

    round(&cloud, &mut b, &me("flex-pilot-vcn"), at(7))
        .await
        .unwrap();
    assert!(holds(&b));
    assert_eq!((b.join.clone(), b.via.clone()), (None, None));
    assert_eq!(generation(&b), 1);
    assert_eq!(names_of(&b), ["desk", "flex-pilot-vcn"]);
    // What one writes with Jake's key the other reads.
    let (ring_a, ring_b) = (ring(&a).unwrap(), ring(&b).unwrap());
    let (item, _) = ring_a
        .write_item(OWNER, "memory", None, 1, [3; 16], Some(b"likes tea"))
        .unwrap();
    assert!(matches!(
        ring_b.read_item(OWNER, &item, None, 1),
        Ok(Read::New { content: Some(content), .. }) if content == b"likes tea"
    ));

    // A third one learns of both from the second, which never met the first's code.
    let c = joined(&cloud, &mut b, "phone").await;
    assert_eq!(names_of(&c), ["desk", "flex-pilot-vcn", "phone"]);
    look(&cloud, &mut a).await;
    assert_eq!(names_of(&a), ["desk", "flex-pilot-vcn", "phone"]);
    assert_eq!(a.trouble, "");
    // An id is made from a device's key, here and in the account.
    for state in [&a, &b, &c] {
        let key = parse_key(&key_of(state)).unwrap();
        assert_eq!(state.id, device_id(key));
        assert!(cloud.world().listed(&state.id));
    }
}

#[tokio::test]
async fn a_wrong_code_finds_no_device_and_seals_nothing() {
    let (cloud, mut a, _) = first().await;
    let mut b = device();
    let code = begin(&cloud, &mut b, &me("laptop"), at(0)).await.unwrap();
    // A code of the right shape that no device shows.
    let other = JoinCode::new([9; 16]).shown().to_string();
    assert_eq!(refused(find(&cloud, &a, &other, at(1)).await), NO_WAITING);
    assert_eq!(
        refused(approve(&cloud, &mut a, &other, at(1)).await),
        NO_WAITING
    );
    // One character off is a typing mistake, and is said as one.
    let wrong = if code.starts_with('A') { "B" } else { "A" };
    let typo = format!("{wrong}{}", &code[1..]);
    assert_eq!(refused(find(&cloud, &a, &typo, at(1)).await), MISTYPED);
    assert_eq!(refused(find(&cloud, &a, "", at(1)).await), MISTYPED);
    // A device that has no key of Jake's lets nobody in, whatever it types.
    let mut c = device();
    assert_eq!(refused(approve(&cloud, &mut c, &code, at(1)).await), NO_KEY);

    assert_eq!(sealed_for(&cloud, 1), ids([&a.id, RECOVERY]));
    assert_eq!(names_of(&a), ["desk"]);
    round(&cloud, &mut b, &me("laptop"), at(2)).await.unwrap();
    assert!(!holds(&b));
}

#[tokio::test]
async fn a_code_lets_one_device_in_once() {
    let (cloud, mut a, _) = first().await;
    let mut b = device();
    let code = begin(&cloud, &mut b, &me("laptop"), at(0)).await.unwrap();
    let waiting = cloud.world().devices[1].clone();
    approve(&cloud, &mut a, &code, at(1)).await.unwrap();
    round(&cloud, &mut b, &me("laptop"), at(2)).await.unwrap();
    // The new device has used its code up.
    assert!(holds(&b) && b.join.is_none());
    let mut c = joined(&cloud, &mut a, "third").await;
    let sealed = cloud.world().keys.len();

    // The same yes again at the same device is the same yes: nothing is sealed twice.
    assert_eq!(
        approve(&cloud, &mut a, &code, at(3)).await.as_deref(),
        Ok("laptop")
    );
    assert!(find(&cloud, &a, &code, at(3)).await.unwrap().ours);
    assert_eq!(cloud.world().keys.len(), sealed);
    // Typed at another device that has Jake, it lets nobody else in.
    assert_eq!(
        refused(approve(&cloud, &mut c, &code, at(3)).await),
        ALREADY_IN
    );
    // Somebody who is signed in copies the tag onto a device of their own, and hides the real one.
    let thief = device();
    {
        let mut world = cloud.world();
        world.devices.retain(|it| it.id != b.id);
        world.devices.push(DeviceRow {
            id: thief.id.clone(),
            public_key: key_of(&thief),
            name: "laptop".to_owned(),
            ..waiting.clone()
        });
    }
    assert_eq!(
        refused(approve(&cloud, &mut a, &code, at(3)).await),
        NO_WAITING
    );
    // The same row put back with the thief's key in it: no device has that id.
    {
        let mut world = cloud.world();
        world.devices.retain(|it| it.id != thief.id);
        world.devices.push(DeviceRow {
            public_key: key_of(&thief),
            ..waiting
        });
    }
    assert_eq!(
        refused(approve(&cloud, &mut a, &code, at(3)).await),
        NO_WAITING
    );
    assert!(sealed_for(&cloud, 1).iter().all(|it| *it != thief.id));
    assert_eq!(names_of(&a), ["desk", "laptop", "third"]);
}

#[tokio::test]
async fn a_code_holds_ten_minutes_and_not_a_second_longer() {
    let (cloud, mut a, _) = first().await;
    let mut b = device();
    let code = begin(&cloud, &mut b, &me("laptop"), at(0)).await.unwrap();
    assert_eq!(b.join.as_ref().unwrap().until, at(600));
    // In time it is found. Late, the device that has Jake says so.
    assert!(find(&cloud, &a, &code, at(600)).await.is_ok());
    assert_eq!(refused(find(&cloud, &a, &code, at(601)).await), RAN_OUT);
    assert_eq!(
        refused(approve(&cloud, &mut a, &code, at(601)).await),
        RAN_OUT
    );

    // An account that lies about the time gets the approval out of that device. The new device
    // counts its ten minutes itself and takes nothing afterwards.
    cloud.world().devices[1].created_at = at(600).to_rfc3339();
    approve(&cloud, &mut a, &code, at(601)).await.unwrap();
    let (was, private) = (b.id.clone(), b.private.clone());
    round(&cloud, &mut b, &me("laptop"), at(601)).await.unwrap();
    assert!(!holds(&b));
    assert_eq!((b.join.clone(), b.via.clone()), (None, None));
    assert_eq!(b.trouble, RAN_OUT_HERE);
    round(&cloud, &mut b, &me("laptop"), at(700)).await.unwrap();
    assert!(!holds(&b));

    // A new code is a new key, and so a new device: the next try is let in like any other, and
    // what was sealed for the first try opens for nobody, because its key is gone.
    clock(&cloud, 800);
    let code = begin(&cloud, &mut b, &me("laptop"), at(800)).await.unwrap();
    assert!(b.id != was && b.private != private);
    approve(&cloud, &mut a, &code, at(801)).await.unwrap();
    round(&cloud, &mut b, &me("laptop"), at(802)).await.unwrap();
    assert!(holds(&b));
    // The one that never came in is still on the list, for the person to remove.
    assert_eq!(names_of(&a), ["desk", "laptop", "laptop"]);
    removes(&cloud, &mut a, &was).await.unwrap();
    assert_eq!(names_of(&a), ["desk", "laptop"]);
}

#[tokio::test]
async fn a_swapped_key_gets_nothing_on_either_side() {
    let (cloud, mut a, _) = first().await;
    let mut b = device();
    let code = begin(&cloud, &mut b, &me("laptop"), at(0)).await.unwrap();
    let evil = device();
    let real_a = cloud.world().devices[0].clone();
    let real_b = cloud.world().devices[1].clone();

    // The account gives the device that has Jake another key for the new one.
    cloud.world().devices[1].public_key = key_of(&evil);
    assert_eq!(
        refused(approve(&cloud, &mut a, &code, at(1)).await),
        NO_WAITING
    );
    // Or another device altogether under the new one's tag.
    cloud.world().devices[1].id.clone_from(&evil.id);
    assert_eq!(
        refused(approve(&cloud, &mut a, &code, at(1)).await),
        NO_WAITING
    );
    // Or it swaps between the look and the yes.
    cloud.world().devices[1] = real_b.clone();
    assert!(find(&cloud, &a, &code, at(1)).await.is_ok());
    cloud.world().devices[1].public_key = key_of(&evil);
    assert_eq!(
        refused(approve(&cloud, &mut a, &code, at(1)).await),
        NO_WAITING
    );
    assert_eq!(sealed_for(&cloud, 1), ids([&a.id, RECOVERY]));

    // Let in for real, and the account gives the new device another key for the one that let it in.
    cloud.world().devices[1] = real_b;
    approve(&cloud, &mut a, &code, at(2)).await.unwrap();
    cloud.world().devices[0].public_key = key_of(&evil);
    round(&cloud, &mut b, &me("laptop"), at(3)).await.unwrap();
    assert!(!holds(&b) && b.via.is_none());
    assert!(b.join.as_ref().unwrap().wrong);
    assert_eq!(view(&b, true)["wrong"], WRONG_ANSWER);
    // Or another device altogether as the one that let it in.
    {
        let mut world = cloud.world();
        world.devices[0].id.clone_from(&evil.id);
        world.devices[1].answered_by = Some(evil.id.clone());
    }
    round(&cloud, &mut b, &me("laptop"), at(3)).await.unwrap();
    assert!(!holds(&b) && b.via.is_none());
    // With the real one back it goes on: the code was not used up by a wrong answer.
    {
        let mut world = cloud.world();
        world.devices[0] = real_a;
        world.devices[1].answered_by = Some(a.id.clone());
    }
    round(&cloud, &mut b, &me("laptop"), at(4)).await.unwrap();
    assert!(holds(&b));
}

#[tokio::test]
async fn an_answer_from_before_is_worth_nothing() {
    let (cloud, mut a, _) = first().await;
    let mut b = device();
    let code = begin(&cloud, &mut b, &me("laptop"), at(0)).await.unwrap();
    approve(&cloud, &mut a, &code, at(1)).await.unwrap();
    let before = cloud.world().devices[1].clone();
    assert!(before.answer.is_some());

    // It asks again, with a new code: a new key, and a new row. The account plays the old answer
    // back onto it.
    let again = begin(&cloud, &mut b, &me("laptop"), at(10)).await.unwrap();
    assert_ne!(again, code);
    let mine = cloud.world().devices.len() - 1;
    assert_eq!(cloud.world().devices[mine].id, b.id);
    {
        let mut world = cloud.world();
        let row = &mut world.devices[mine];
        row.answer.clone_from(&before.answer);
        row.answered_by.clone_from(&before.answered_by);
        row.answered_generation = Some(1);
    }
    round(&cloud, &mut b, &me("laptop"), at(11)).await.unwrap();
    assert!(!holds(&b) && b.join.as_ref().unwrap().wrong);

    // The real answer, with another generation written beside it.
    {
        let mut world = cloud.world();
        let row = &mut world.devices[mine];
        (row.answer, row.answered_by, row.answered_generation) = (None, None, None);
    }
    approve(&cloud, &mut a, &again, at(13)).await.unwrap();
    cloud.world().devices[mine].answered_generation = Some(2);
    round(&cloud, &mut b, &me("laptop"), at(14)).await.unwrap();
    assert!(!holds(&b) && b.via.is_none());
    // Or said to come from another device.
    cloud.world().devices[mine].answered_generation = Some(1);
    cloud.world().devices[mine].answered_by = Some(b.id.clone());
    round(&cloud, &mut b, &me("laptop"), at(15)).await.unwrap();
    assert!(!holds(&b) && b.via.is_none());
    // As it was written, it is taken.
    cloud.world().devices[mine].answered_by = Some(a.id.clone());
    round(&cloud, &mut b, &me("laptop"), at(16)).await.unwrap();
    assert!(holds(&b));
}

#[tokio::test]
async fn a_device_the_account_makes_up_is_no_device_of_jakes() {
    let (cloud, mut a, _) = first().await;
    let mut b = joined(&cloud, &mut a, "laptop").await;
    // A device that is only signed in, listed under a name the person knows.
    let ghost = device();
    let ghost_own = own(&ghost).unwrap();
    cloud
        .list(&row(&ghost, &ghost_own, &me("desk"), None))
        .await
        .unwrap();
    look(&cloud, &mut a).await;
    look(&cloud, &mut b).await;
    assert_eq!(names_of(&a), ["desk", "laptop"]);
    assert_eq!(view(&a, true)["devices"].as_array().unwrap().len(), 2);

    // An account that helps it: a newer key began, it says, and here is one the ghost sealed.
    let honest = cloud.world().clone();
    let fake = ring(&a).unwrap().newest().later(2, [9; 32]).unwrap();
    let sealed = ghost_own
        .device
        .seal_key(&fake, &own(&a).unwrap().me, [1; 16])
        .unwrap();
    let one = BTreeMap::from([(a.id.clone(), hex(&sealed.sealed))]);
    cloud.world().put_keys(&ghost.id, 2, true, &one).unwrap();
    look(&cloud, &mut a).await;
    // No closing list leads there, so the computer stops and keeps what it has.
    assert_eq!((a.stopped, generation(&a)), (Some(Stopped::Cannot), 1));
    // A closing list of the ghost's own making is none: it has no key to seal one with.
    cloud.world().closed.insert(
        1,
        ClosedRow {
            format: 1,
            sealed: vec![7; 90],
        },
    );
    look(&cloud, &mut a).await;
    assert_eq!((a.stopped, generation(&a)), (Some(Stopped::Cannot), 1));
    // The account as it was: the computer goes on by itself.
    *cloud.world() = honest;
    look(&cloud, &mut a).await;
    assert!(holds(&a) && a.trouble.is_empty());

    // The next key is sealed for the devices the person confirmed, and for nobody the account adds.
    removes(&cloud, &mut a, &b.id).await.unwrap();
    assert_eq!(generation(&a), 2);
    assert_eq!(sealed_for(&cloud, 2), ids([&a.id, RECOVERY]));
    assert!(
        !cloud.world().listed(&ghost.id),
        "a row that only waited stayed"
    );

    // A list nobody with Jake's key wrote: the one this device has stays.
    {
        let mut world = cloud.world();
        let roster = world.account().unwrap().roster.as_mut().unwrap();
        roster.version += 1;
        roster.sealed = vec![7; 90];
    }
    look(&cloud, &mut a).await;
    assert_eq!((names_of(&a), a.trouble.as_str()), (vec!["desk"], NOT_OURS));
    assert!(holds(&a));
}

#[tokio::test]
async fn a_device_the_account_hides_lists_itself_again() {
    let (cloud, mut a, _) = first().await;
    let mut b = joined(&cloud, &mut a, "laptop").await;
    cloud.world().unlist(&b.id);
    look(&cloud, &mut b).await;
    assert!(holds(&b) && cloud.world().listed(&b.id));
    look(&cloud, &mut a).await;
    assert_eq!(names_of(&a), ["desk", "laptop"]);
}

#[tokio::test]
async fn an_older_list_is_refused_and_so_is_another_one_with_its_version() {
    let (cloud, mut a, _) = first().await;
    let first_list = cloud.world().account().unwrap().roster.clone();
    let alone = a.clone();
    let mut b = joined(&cloud, &mut a, "laptop").await;
    let real = cloud.world().account().unwrap().roster.clone();

    // The list from before the laptop was let in.
    cloud.world().account().unwrap().roster = first_list;
    for state in [&mut a, &mut b] {
        look(&cloud, state).await;
        assert_eq!(state.trouble, OLDER);
        assert_eq!(names_of(state), ["desk", "laptop"]);
        assert!(holds(state));
    }
    // Another list with the version they have, written with Jake's key: a second story.
    let somebody = device();
    let other = alone
        .members
        .with(Member {
            id: somebody.id.clone(),
            kind: "phone".to_owned(),
            name: "somebody".to_owned(),
            key: key_of(&somebody),
        })
        .unwrap();
    let (forked, _) = seal_roster(&alone, &ring(&alone).unwrap(), &other).unwrap();
    assert_eq!(Some(forked.version), real.as_ref().map(|it| it.version));
    cloud.world().account().unwrap().roster = Some(as_row(&forked, 1));
    for state in [&mut a, &mut b] {
        look(&cloud, state).await;
        assert_eq!(state.trouble, OLDER);
        assert_eq!(names_of(state), ["desk", "laptop"]);
    }
    // The real one again, and nothing is the matter.
    cloud.world().account().unwrap().roster = real;
    look(&cloud, &mut a).await;
    assert_eq!(a.trouble, "");
}

#[tokio::test]
async fn an_account_that_lies_about_the_generation_changes_nothing() {
    let (cloud, mut a, _) = first().await;
    let mut b = joined(&cloud, &mut a, "laptop").await;
    let c = joined(&cloud, &mut a, "old").await;
    look(&cloud, &mut b).await;
    let before = cloud.world().clone();
    removes(&cloud, &mut a, &c.id).await.unwrap();
    look(&cloud, &mut b).await;
    look(&cloud, &mut a).await;
    assert_eq!((generation(&a), generation(&b)), (2, 2));
    let after = cloud.world().clone();
    let kept = (a.clone(), b.clone());

    // Everything as it was before the device was removed.
    *cloud.world() = before;
    for state in [&mut a, &mut b] {
        look(&cloud, state).await;
        assert_eq!(state.trouble, OLDER);
        assert_eq!(
            (generation(state), names_of(state)),
            (2, vec!["desk", "laptop"])
        );
    }
    // Only the number is older.
    *cloud.world() = after.clone();
    cloud.world().account().unwrap().generation = 1;
    look(&cloud, &mut b).await;
    assert_eq!((b.trouble.as_str(), generation(&b)), (OLDER, 2));
    // A newer one that no closing list leads to: it keeps the keys it has and stops.
    cloud.world().account().unwrap().generation = 9;
    look(&cloud, &mut b).await;
    assert_eq!((b.stopped, generation(&b)), (Some(Stopped::Cannot), 2));
    assert!(!holds(&b));
    // When the account is as it was, it goes on by itself.
    *cloud.world() = after.clone();
    look(&cloud, &mut b).await;
    assert!(holds(&b) && b.trouble.is_empty());

    // The list under the key from before the removal, in a newer version: what the removed
    // device would write. The account asks for the proof of the current key, and it has the old.
    let mut old = c.clone();
    old.roster.clone_from(&a.roster);
    let old_ring = ring(&c).unwrap();
    let (stale, _) = seal_roster(&old, &old_ring, &c.members).unwrap();
    assert_eq!(stale.version, a.roster.as_ref().unwrap().version + 1);
    let shown = proof(&c, &old_ring).unwrap();
    assert_eq!(
        cloud.put_roster(&shown, &stale, None).await,
        Err(CloudError::Unproven)
    );
    // An account that takes it all the same: the others do not.
    cloud.world().account().unwrap().roster = Some(as_row(&stale, 1));
    for state in [&mut a, &mut b] {
        look(&cloud, state).await;
        assert_eq!(state.trouble, OLDER);
        assert_eq!(names_of(state), ["desk", "laptop"]);
    }
    // Nothing of all that changed what the two remember.
    *cloud.world() = after;
    look(&cloud, &mut a).await;
    look(&cloud, &mut b).await;
    assert_eq!(
        (a.roster.clone(), b.roster.clone()),
        (kept.0.roster, kept.1.roster)
    );
    assert_eq!((a.trouble.as_str(), b.trouble.as_str()), ("", ""));
}

#[tokio::test]
async fn a_removed_device_has_no_key_no_say_and_no_way_back() {
    let (cloud, mut a, first_code) = first().await;
    let mut b = joined(&cloud, &mut a, "laptop").await;
    let mut c = joined(&cloud, &mut a, "lost phone").await;
    look(&cloud, &mut a).await;
    look(&cloud, &mut b).await;
    // What the removed device has if it never listens again.
    let kept = c.clone();

    removes(&cloud, &mut a, &c.id).await.unwrap();
    let code = a.code.clone();
    // The next key is for those who stay, and the device is gone from the account.
    assert_eq!(generation(&a), 2);
    assert_eq!(sealed_for(&cloud, 2), ids([&a.id, &b.id, RECOVERY]));
    assert!(!cloud.world().listed(&c.id));
    assert_eq!(names_of(&a), ["desk", "laptop"]);
    // The recovery code changed, and the person has not saved the new one yet.
    assert_ne!(code, first_code);
    assert_eq!(view(&a, true)["recovery"], "unsaved");
    look(&cloud, &mut b).await;
    assert_eq!((generation(&b), names_of(&b)), (2, vec!["desk", "laptop"]));

    // The removed device reads in the closing list of its key that it is not on it, and deletes
    // Jake's keys.
    look(&cloud, &mut c).await;
    assert_eq!(c.stopped, Some(Stopped::Removed));
    assert!(ring(&c).is_none() && c.keys.is_empty() && !holds(&c));
    assert_eq!(view(&c, true)["state"], "removed");

    // One that keeps them cannot open the new key: there is none for it.
    assert!(cloud.world().keys.iter().all(|it| it.recipient != c.id));
    let (kept_ring, kept_own) = (ring(&kept).unwrap(), own(&kept).unwrap());
    let (item, _) = ring(&a)
        .unwrap()
        .write_item(OWNER, "memory", None, 1, [3; 16], Some(b"new"))
        .unwrap();
    assert_eq!(
        kept_ring.read_item(OWNER, &item, None, 1),
        Err(VaultError::OtherGeneration(2))
    );
    // It lists itself again, which anybody signed in may. That lets it in nowhere.
    cloud
        .list(&row(&kept, &kept_own, &me("lost phone"), None))
        .await
        .unwrap();
    look(&cloud, &mut a).await;
    assert_eq!(names_of(&a), ["desk", "laptop"]);
    // With an account that takes a key it starts, the others still take nothing from it: no
    // closing list leads there, and it has no key to write one with.
    let honest = cloud.world().clone();
    let next = kept_ring.newest().later(3, [9; 32]).unwrap();
    let mut sealed = BTreeMap::new();
    for to in [&a, &b] {
        let one = kept_own
            .device
            .seal_key(&next, &own(to).unwrap().me, [2; 16])
            .unwrap();
        sealed.insert(to.id.clone(), hex(&one.sealed));
    }
    cloud.world().put_keys(&kept.id, 3, true, &sealed).unwrap();
    for state in [&mut a, &mut b] {
        look(&cloud, state).await;
        assert_eq!(
            (generation(state), state.stopped),
            (2, Some(Stopped::Cannot))
        );
        assert_eq!(names_of(state), ["desk", "laptop"]);
    }
    *cloud.world() = honest;
    for state in [&mut a, &mut b] {
        look(&cloud, state).await;
        assert!(holds(state));
    }
    // And a second key for the generation they have is refused, whoever it is said to be from.
    let twin = kept_ring.newest().later(2, [8; 32]).unwrap();
    let mut ring_b = ring(&b).unwrap();
    assert_eq!(ring_b.add(twin), Err(VaultError::Rollback));

    // The key after that is again for those the person confirmed only.
    removes(&cloud, &mut a, &b.id).await.unwrap();
    assert_eq!(generation(&a), 3);
    assert_eq!(sealed_for(&cloud, 3), ids([&a.id, RECOVERY]));
    assert!(!cloud.world().listed(&kept.id));
}

#[tokio::test]
async fn a_device_that_was_off_follows_a_key_from_one_it_had_not_heard_of() {
    let (cloud, mut a, _) = first().await;
    let mut b = joined(&cloud, &mut a, "laptop").await;
    let mut c = joined(&cloud, &mut a, "old").await;
    look(&cloud, &mut b).await;
    // The laptop is off. A new computer is let in, and that one removes the old one.
    let mut d = joined(&cloud, &mut a, "new").await;
    removes(&cloud, &mut d, &c.id).await.unwrap();
    assert_eq!(names_of(&b), ["desk", "laptop", "old"]);

    // The closing list of the key the laptop has names the new computer, so it takes its key.
    look(&cloud, &mut b).await;
    assert_eq!((generation(&b), b.trouble.as_str()), (2, ""));
    assert_eq!(names_of(&b), ["desk", "laptop", "new"]);
    look(&cloud, &mut a).await;
    assert_eq!(
        (generation(&a), names_of(&a)),
        (2, vec!["desk", "laptop", "new"])
    );
    // The old one was off too, and reads there that it was removed.
    look(&cloud, &mut c).await;
    assert_eq!(c.stopped, Some(Stopped::Removed));
    assert!(ring(&c).is_none());
}

#[tokio::test]
async fn a_device_follows_one_key_at_a_time_and_only_through_the_closing_lists() {
    let (cloud, mut a, _) = first().await;
    let b = joined(&cloud, &mut a, "laptop").await;
    let c = joined(&cloud, &mut a, "one").await;
    let d = joined(&cloud, &mut a, "two").await;
    // The laptop is off for two removals.
    let mut off = b.clone();
    look(&cloud, &mut off).await;
    removes(&cloud, &mut a, &c.id).await.unwrap();
    removes(&cloud, &mut a, &d.id).await.unwrap();
    assert_eq!(generation(&a), 3);
    let whole = cloud.world().clone();
    /// Where the laptop ends when it comes back to an account that was changed like this.
    async fn looks(
        (cloud, whole, off): (&Fake, &World, &State),
        change: impl Fn(&mut World),
    ) -> (Option<Stopped>, i64, bool) {
        *cloud.world() = whole.clone();
        change(&mut cloud.world());
        let mut laptop = off.clone();
        look(cloud, &mut laptop).await;
        (laptop.stopped, generation(&laptop), holds(&laptop))
    }
    let from = (&cloud, &whole, &off);

    // An account that holds back the first closing list: the laptop stops where it is. It does
    // not go by the list it remembers, which names the desk too.
    let stopped = (Some(Stopped::Cannot), 1, false);
    let held = looks(from, |world| drop(world.closed.remove(&1))).await;
    assert_eq!(held, stopped);
    // Or the second: it goes one step and stops there.
    let held = looks(from, |world| drop(world.closed.remove(&2))).await;
    assert_eq!(held, (Some(Stopped::Cannot), 2, false));
    // An account that offers the third key without the second: no key is skipped, although the
    // desk sealed that one too.
    let skipped = looks(from, |world| {
        world
            .keys
            .retain(|it| it.recipient != b.id || it.generation != 2);
    });
    assert_eq!(skipped.await, stopped);
    // The closing lists the other way round: neither opens with the key of the other.
    let swapped = looks(from, |world| {
        let (one, two) = (world.closed[&1].clone(), world.closed[&2].clone());
        world.closed.insert(1, two);
        world.closed.insert(2, one);
    });
    assert_eq!(swapped.await, stopped);
    // As it is: both steps, each from the closing list of the key it leaves.
    assert_eq!(looks(from, |_| ()).await, (None, 3, true));
    // A device that was removed in the second step was on the closing list of the first. Its row
    // went with the removal, and the key that was sealed for it with it: it stops where it is,
    // and what it kept reads nothing written after.
    let mut gone = d.clone();
    look(&cloud, &mut gone).await;
    assert!(gone.stopped.is_some() && !holds(&gone));
    let (item, _) = ring(&a)
        .unwrap()
        .write_item(OWNER, "memory", None, 1, [3; 16], Some(b"new"))
        .unwrap();
    assert!(ring(&d).unwrap().read_item(OWNER, &item, None, 1).is_err());
}

#[tokio::test]
async fn the_next_key_is_taken_only_from_a_device_on_the_closing_list() {
    let (cloud, mut a, _) = first().await;
    let b = joined(&cloud, &mut a, "laptop").await;
    let c = joined(&cloud, &mut a, "old").await;
    let mut off = b.clone();
    look(&cloud, &mut off).await;
    removes(&cloud, &mut a, &c.id).await.unwrap();
    let real = cloud.world().clone();

    // The removed device, and somebody who is only signed in, each make a "next" key for the
    // laptop. The account puts it where the real one was, under the name of whoever it likes.
    let stranger = device();
    let to = own(&b).unwrap().me;
    for (from, named) in [(&c, &c.id), (&stranger, &stranger.id), (&c, &a.id)] {
        let theirs = JakeKey::after(1, [8; 32], [9; 32]).unwrap();
        let sealed = own(from).unwrap().device.seal_key(&theirs, &to, [1; 16]);
        let sealed = sealed.unwrap().sealed;
        *cloud.world() = real.clone();
        for row in cloud.world().keys.iter_mut() {
            if row.recipient == b.id && row.generation == 2 {
                row.sender = Some(named.clone());
                row.sealed.clone_from(&sealed);
            }
        }
        let mut laptop = off.clone();
        look(&cloud, &mut laptop).await;
        assert_eq!(
            (laptop.stopped, generation(&laptop)),
            (Some(Stopped::Cannot), 1)
        );
    }
    // The real one is taken.
    *cloud.world() = real;
    look(&cloud, &mut off).await;
    assert_eq!((off.stopped, generation(&off)), (None, 2));
}

#[tokio::test]
async fn a_device_that_cannot_follow_keeps_its_keys_and_says_so() {
    let (cloud, mut a, _) = first().await;
    let mut b = joined(&cloud, &mut a, "laptop").await;
    // The account says the laptop is gone and a key began, and shows nothing a device of the
    // person's wrote about it. That is no reason to delete anything.
    {
        let mut world = cloud.world();
        world.unlist(&b.id);
        let account = world.account().unwrap();
        account.generation = 2;
        account.roster.as_mut().unwrap().generation = 2;
    }
    look(&cloud, &mut b).await;
    assert_eq!(b.stopped, Some(Stopped::Cannot));
    assert!(ring(&b).is_some() && !holds(&b));
    assert_eq!(view(&b, true)["state"], "cannot");
    // It lets nobody in meanwhile.
    assert_eq!(
        refused(new_recovery(&cloud, &mut b, &me("laptop"), at(31)).await),
        NO_KEY
    );
    // The person decides: forget, or ask again with a new code.
    let mut asks = b.clone();
    let code = begin(&cloud, &mut asks, &me("laptop"), at(40)).await;
    assert!(code.is_ok() && ring(&asks).is_none());
    forget(&mut b);
    assert!(ring(&b).is_none() && b.stopped.is_none() && !b.private.is_empty());
}

#[tokio::test]
async fn a_device_removes_itself_and_the_last_one_only_leaves() {
    let (cloud, mut a, first_code) = first().await;
    let mut b = joined(&cloud, &mut a, "laptop").await;
    look(&cloud, &mut a).await;
    let (was, private) = (b.id.clone(), b.private.clone());
    removes(&cloud, &mut b, &was).await.unwrap();
    let code = b.code.clone();
    // Jake's keys and its own key are gone at once, so it is another device now.
    assert!(ring(&b).is_none() && b.keys.is_empty() && b.stopped.is_none());
    assert!(b.id != was && b.private != private);
    assert!(!cloud.world().listed(&was));
    assert_eq!(sealed_for(&cloud, 2), ids([&a.id, RECOVERY]));
    // The one that stays takes the next key from the one that left: the closing list names it.
    look(&cloud, &mut a).await;
    assert_eq!((generation(&a), names_of(&a)), (2, vec!["desk"]));
    assert_eq!((a.trouble.as_str(), a.recovery_lost), ("", false));

    // The last device starts no key: nobody is left to seal it for.
    let last = a.id.clone();
    removes(&cloud, &mut a, &last).await.unwrap();
    assert!(ring(&a).is_none() && cloud.world().devices.is_empty());
    assert_eq!(cloud.world().account().unwrap().generation, 2);
    // The recovery code that was shown last still opens him, the one before it does not.
    let mut new = device();
    assert_eq!(
        refused(recover(&cloud, &mut new, &me("new"), &first_code, at(60)).await),
        RECOVERY_WRONG
    );
    recover(&cloud, &mut new, &me("new"), &code, at(60))
        .await
        .unwrap();
    assert!(holds(&new));
    assert_eq!((generation(&new), names_of(&new)), (2, vec!["new"]));
    look(&cloud, &mut new).await;
    assert_eq!((new.trouble.as_str(), new.recovery_lost), ("", false));
}

#[tokio::test]
async fn the_recovery_code_gives_the_keys_back_and_takes_no_list_from_before() {
    let (cloud, mut a, first_code) = first().await;
    let mut b = joined(&cloud, &mut a, "laptop").await;
    let lost = joined(&cloud, &mut a, "lost").await;
    look(&cloud, &mut b).await;
    let before = cloud.world().clone();
    // An item is still sealed with the first key, so that key stays in use.
    cloud.world().items = vec![1];
    removes(&cloud, &mut a, &lost.id).await.unwrap();
    let code = a.code.clone();
    let after = cloud.world().clone();

    let mut new = device();
    let was = new.id.clone();
    assert_eq!(
        refused(recover(&cloud, &mut new, &me("new"), "not a code", at(60)).await),
        MISTYPED
    );
    // The code from before the removal opens nothing any more.
    assert_eq!(
        refused(recover(&cloud, &mut new, &me("new"), &first_code, at(60)).await),
        RECOVERY_WRONG
    );
    // The account from before the removal, with what the new code opens of the older key. The
    // list there still names the lost device, and this device has nothing to compare it with
    // but the code.
    {
        let mut world = cloud.world();
        *world = before.clone();
        world.keys.retain(|it| it.recipient != RECOVERY);
        let copies = after.keys.iter().filter(|it| it.recipient == RECOVERY);
        world
            .keys
            .extend(copies.filter(|it| it.generation == 1).cloned());
    }
    assert_eq!(
        refused(recover(&cloud, &mut new, &me("new"), &code, at(60)).await),
        RECOVERY_BEHIND
    );
    assert!(!holds(&new) && new.id == was && cloud.world().devices.len() == 3);
    // The same with the newest key there, and the list from before.
    *cloud.world() = after.clone();
    cloud.world().account().unwrap().roster = before.account.as_ref().unwrap().roster.clone();
    assert_eq!(
        refused(recover(&cloud, &mut new, &me("new"), &code, at(60)).await),
        RECOVERY_BEHIND
    );

    // As it is: the keys come back, the device is on the list and the others stay on it.
    *cloud.world() = after;
    recover(&cloud, &mut new, &me("new"), &code, at(60))
        .await
        .unwrap();
    assert!(holds(&new) && !new.unlisted);
    assert_eq!(
        (generation(&new), names_of(&new)),
        (2, vec!["desk", "laptop", "new"])
    );
    assert_eq!(ring(&new).unwrap().in_use().count(), 2);
    // Nobody handed it what they know of the others: it says since when it knows them.
    assert_eq!(new.alone_since, Some(at(60).timestamp()));
    let asked = question(&new, &b.id).unwrap();
    assert_eq!(asked["alone_since"], at(60).timestamp());
    assert!(
        asked["staying"]
            .as_array()
            .unwrap()
            .iter()
            .all(|it| it["since"] == (it["id"] != new.id.as_str()))
    );
    look(&cloud, &mut b).await;
    assert_eq!(names_of(&b), ["desk", "laptop", "new"]);
    // Typed again, it is the same step: done, and nothing more happens.
    let rows = cloud.world().keys.len();
    assert_eq!(
        recover(&cloud, &mut new, &me("new"), &code, at(61)).await,
        Ok(())
    );
    assert_eq!(cloud.world().keys.len(), rows);
    // A device that was let in with a code has no use for it.
    assert_eq!(
        refused(recover(&cloud, &mut b, &me("laptop"), &code, at(61)).await),
        HAS_KEY
    );
}

#[tokio::test]
async fn a_recovery_copy_somebody_replaced_is_said_until_a_new_code_is_saved() {
    let (cloud, mut a, old) = first().await;
    // The code is shown at the device that made it until the person says that it is saved.
    assert_eq!(view(&a, true)["recovery"], "unsaved");
    assert_eq!(view(&a, true)["recovery_code"], old.as_str());
    assert!(view(&a, false).get("recovery_code").is_none());
    saved(&cloud, &mut a, at(5)).await.unwrap();
    assert_eq!(view(&a, true)["recovery"], "saved");
    assert!(view(&a, true).get("recovery_code").is_none());
    // Saved is written in the list, so another device says the same.
    let mut b = joined(&cloud, &mut a, "laptop").await;
    assert_eq!(view(&b, true)["recovery"], "saved");
    // An account that puts another copy in its place.
    for row in cloud
        .world()
        .keys
        .iter_mut()
        .filter(|it| it.recipient == RECOVERY)
    {
        row.sealed = vec![1; 80];
    }
    look(&cloud, &mut a).await;
    assert!(a.recovery_lost);
    assert_eq!(view(&a, true)["recovery"], "lost");

    new_recovery(&cloud, &mut a, &me("desk"), at(31))
        .await
        .unwrap();
    let code = a.code.clone();
    assert_ne!(code, old);
    look(&cloud, &mut a).await;
    assert_eq!(view(&a, true)["recovery"], "unsaved");
    // A new code is not saved on any device, whichever one made it.
    look(&cloud, &mut b).await;
    assert_eq!(view(&b, true)["recovery"], "unsaved");
    assert!(view(&b, true).get("recovery_code").is_none());
    assert!(opens(&cloud, &code) && !opens(&cloud, &old));
    let mut new = device();
    assert_eq!(
        refused(recover(&cloud, &mut new, &me("new"), &old, at(60)).await),
        RECOVERY_WRONG
    );
    recover(&cloud, &mut new, &me("new"), &code, at(60))
        .await
        .unwrap();
    assert!(holds(&new));
}

#[tokio::test]
async fn starting_over_begins_a_new_key_that_nothing_from_before_follows() {
    let (cloud, mut a, old_code) = first().await;
    let mut b = joined(&cloud, &mut a, "laptop").await;
    removes(&cloud, &mut a, &b.id).await.unwrap();
    let mut b2 = joined(&cloud, &mut a, "laptop").await;
    cloud.world().items = vec![1];
    assert!(cloud.world().closed.contains_key(&1));
    // Only the exact words start it.
    assert!(confirmed(" Start Over ") && !confirmed("yes") && !confirmed(""));

    let mut new = device();
    start_over(&cloud, &mut new, &me("new"), at(60))
        .await
        .unwrap();
    let code = new.code.clone();
    assert!(holds(&new));
    // The key that was current is given up: no number is used twice.
    assert_eq!((generation(&new), names_of(&new)), (4, vec!["new"]));
    // Every key, list and closing list of before is gone from the account.
    assert!(cloud.world().items.is_empty());
    assert!(cloud.world().closed.is_empty());
    assert_eq!(cloud.world().devices.len(), 1);
    assert_eq!(sealed_for(&cloud, 4), ids([&new.id, RECOVERY]));
    assert!(sealed_for(&cloud, 1).is_empty() && sealed_for(&cloud, 2).is_empty());

    // The devices from before cannot go on. Nothing on them is lost: they keep the keys they
    // have until the person decides.
    for state in [&mut a, &mut b, &mut b2] {
        let had = state.keys.clone();
        look(&cloud, state).await;
        if had.is_empty() {
            continue;
        }
        assert_eq!(state.stopped, Some(Stopped::Cannot));
        assert!(state.keys == had && !holds(state));
    }
    // The old recovery code opens nothing, the new one does.
    let mut other = device();
    assert_eq!(
        refused(recover(&cloud, &mut other, &me("other"), &old_code, at(61)).await),
        RECOVERY_WRONG
    );
    recover(&cloud, &mut other, &me("other"), &code, at(61))
        .await
        .unwrap();
    assert_eq!(generation(&other), 4);
    // An account that never had Jake starts the same way.
    let empty = Fake::default();
    let mut alone = device();
    assert!(
        start_over(&empty, &mut alone, &me("desk"), at(0))
            .await
            .is_ok()
    );
    assert_eq!(generation(&alone), 1);
}

/// The account is empty and the new key is not there: what the computer kept stays closed.
#[tokio::test]
async fn a_start_over_that_is_half_done_opens_nothing() {
    for (call, lost) in [
        ("list", Lost::Request),
        ("list", Lost::Answer),
        ("first", Lost::Request),
        ("first", Lost::Answer),
    ] {
        let (cloud, mut a, _) = first().await;
        let mut b = joined(&cloud, &mut a, "laptop").await;
        removes(&cloud, &mut a, &b.id).await.unwrap();
        look(&cloud, &mut b).await;
        let between = Between::once(&cloud, call, lost);
        start_over(&between, &mut b, &me("laptop"), at(60))
            .await
            .unwrap_err();
        let b: State = serde_json::from_str(&serde_json::to_string(&b).unwrap()).unwrap();
        assert!(!holds(&b) && matches!(seated(&b, OWNER), Seat::Cannot));
        // Pressed again it gets through.
        let mut b = b;
        let again = json!({"op": "start_over", "confirm": CONFIRM});
        here(&cloud, &mut b, again).await;
        assert!(matches!(seated(&b, OWNER), Seat::In(_)), "{call}");
    }
}

#[tokio::test]
async fn jake_is_set_up_once() {
    let (cloud, mut a, code) = first().await;
    // Pressed again at the device that set him up: done already, with the same code.
    assert_eq!(set_up(&cloud, &mut a, &me("desk"), at(1)).await, Ok(()));
    assert_eq!(
        (a.code.as_str(), cloud.world().keys.len()),
        (code.as_str(), 2)
    );
    // A second device that is signed in does not make a second Jake.
    let mut b = device();
    let was = b.id.clone();
    assert_eq!(
        refused(set_up(&cloud, &mut b, &me("laptop"), at(1)).await),
        ALREADY
    );
    assert!(!holds(&b) && b.id == was && !cloud.world().listed(&b.id));
    // Not even by asking the account directly for a first key.
    let one = b.clone();
    let listed = own(&one).unwrap();
    cloud
        .list(&row(&one, &listed, &me("laptop"), None))
        .await
        .unwrap();
    let key = JakeKey::after(1, [1; 32], [2; 32]).unwrap();
    let sealed = listed.device.seal_key(&key, &listed.me, [3; 16]).unwrap();
    let call = First {
        sender: one.id.clone(),
        generation: 2,
        sealed: BTreeMap::from([(one.id.clone(), hex(&sealed.sealed))]),
        next: hex(&key.proof_kept(OWNER).unwrap()),
        roster: Listing {
            version: 1,
            format: 1,
            sealed: "07".repeat(60),
        },
    };
    assert_eq!(cloud.first(&call).await, Err(no("already_set_up")));
    // A device that has the key from another one did not set him up.
    let mut c = joined(&cloud, &mut a, "third").await;
    assert_eq!(
        refused(set_up(&cloud, &mut c, &me("third"), at(1)).await),
        HAS_KEY
    );
}

#[tokio::test]
async fn a_computer_set_up_over_ssh_takes_the_key_from_the_one_that_set_it_up() {
    fn from(state: &State) -> Via {
        Via {
            id: state.id.clone(),
            key: key_of(state),
            generation: 1,
        }
    }
    let (cloud, mut a, _) = first().await;
    let mut n = device();
    let listed = expect(&cloud, &mut n, &me("server"), from(&a))
        .await
        .unwrap();
    assert_eq!(
        (listed.id.as_str(), listed.name.as_str()),
        (n.id.as_str(), "server")
    );
    // Listed and signed in, it has nothing.
    round(&cloud, &mut n, &me("server"), at(1)).await.unwrap();
    assert!(!holds(&n));
    assert_eq!(view(&n, true)["state"], "arriving");
    assert_eq!(
        admit_by_hand(&cloud, &mut a, listed.clone(), at(1)).await,
        Ok(1)
    );
    round(&cloud, &mut n, &me("server"), at(2)).await.unwrap();
    assert!(holds(&n));
    assert_eq!(names_of(&n), ["desk", "server"]);
    // What the desk knows reached it from the desk, sealed, and not through a list.
    assert_eq!(
        n.known.get(&a.id).map(|it| it.first_seen),
        Some(at(0).timestamp())
    );
    assert_eq!(n.alone_since, None);
    // Asked again, nothing is sealed twice.
    let rows = cloud.world().keys.len();
    assert_eq!(admit_by_hand(&cloud, &mut a, listed, at(3)).await, Ok(1));
    assert_eq!(cloud.world().keys.len(), rows);
    let again = expect(&cloud, &mut n, &me("server"), from(&a)).await;
    assert_eq!(again.unwrap().id, n.id);
    // A machine that still waits and is asked a second time, because the answer got lost on the
    // way back, is the same device, not a second one.
    let mut m = device();
    let one = expect(&cloud, &mut m, &me("other"), from(&a))
        .await
        .unwrap();
    let two = expect(&cloud, &mut m, &me("other"), from(&a))
        .await
        .unwrap();
    assert_eq!(one, two);

    // The key that came over the connection decides, not what the account lists: a computer that
    // was told of another device opens nothing the desk seals for it.
    let stranger = device();
    let mut w = device();
    let listed = expect(&cloud, &mut w, &me("wrong"), from(&stranger))
        .await
        .unwrap();
    admit_by_hand(&cloud, &mut a, listed, at(4)).await.unwrap();
    round(&cloud, &mut w, &me("wrong"), at(5)).await.unwrap();
    assert!(!holds(&w));
    // A device does not let itself in, no key stands under another device's id, and no approver
    // is no approver.
    let mut alone = device();
    let itself = from(&alone);
    assert!(expect(&cloud, &mut alone, &me("x"), itself).await.is_err());
    let mixed = Via {
        key: key_of(&stranger),
        ..from(&a)
    };
    assert!(expect(&cloud, &mut alone, &me("x"), mixed).await.is_err());
    let none = Via {
        generation: 0,
        ..from(&a)
    };
    assert!(expect(&cloud, &mut alone, &me("x"), none).await.is_err());
}

#[tokio::test]
async fn a_new_device_takes_no_list_from_before_it_was_let_in() {
    let (cloud, mut a, _) = first().await;
    let mut b = joined(&cloud, &mut a, "laptop").await;
    let old = cloud.world().account().unwrap().roster.clone();
    // The laptop is removed and asks again later.
    removes(&cloud, &mut a, &b.id).await.unwrap();
    look(&cloud, &mut b).await;
    assert_eq!(b.stopped, Some(Stopped::Removed));
    clock(&cloud, 100);
    let code = begin(&cloud, &mut b, &me("laptop"), at(100)).await.unwrap();
    approve(&cloud, &mut a, &code, at(101)).await.unwrap();
    let real = cloud.world().account().unwrap().roster.clone();

    // The account shows it the list from its first time, which names the device it was then.
    cloud.world().account().unwrap().roster = old;
    round(&cloud, &mut b, &me("laptop"), at(102)).await.unwrap();
    assert!(b.roster.is_none() && b.members.devices.is_empty());
    assert_eq!(b.trouble, OLDER);
    // The real one is taken.
    cloud.world().account().unwrap().roster = real;
    round(&cloud, &mut b, &me("laptop"), at(103)).await.unwrap();
    assert_eq!((generation(&b), names_of(&b)), (2, vec!["desk", "laptop"]));
    assert!(b.via.is_none());
}

#[tokio::test]
async fn once_everything_is_sealed_again_the_older_key_opens_nothing() {
    let (cloud, mut a, _) = first().await;
    let mut b = joined(&cloud, &mut a, "laptop").await;
    let old = joined(&cloud, &mut a, "old").await;
    look(&cloud, &mut b).await;
    // An item is still sealed with the first key when the device is removed.
    cloud.world().items = vec![1, 1];
    removes(&cloud, &mut a, &old.id).await.unwrap();
    for state in [&mut a, &mut b] {
        look(&cloud, state).await;
        assert_eq!((generation(state), ring(state).unwrap().floor()), (2, 1));
    }
    // A device that is let in now gets both keys.
    let c = joined(&cloud, &mut b, "new").await;
    assert_eq!(ring(&c).unwrap().in_use().count(), 2);

    // The computer that has Jake sealed them again. A message from before the removal still waits
    // for him, and he could not open it any more.
    cloud.world().items = vec![2, 2];
    cloud.world().inbox = vec![1];
    for state in [&mut a, &mut b] {
        look(&cloud, state).await;
        assert_eq!(ring(state).unwrap().floor(), 1);
    }
    cloud.world().inbox.clear();
    look(&cloud, &mut a).await;
    look(&cloud, &mut b).await;
    for state in [&a, &b] {
        let ring = ring(state).unwrap();
        assert_eq!((ring.floor(), state.members.floor), (2, 2));
        assert_eq!(ring.key(1).err(), Some(VaultError::Rollback));
        assert_eq!(state.trouble, "");
    }
    // The next device gets the newest key only.
    let d = joined(&cloud, &mut a, "newest").await;
    assert_eq!(ring(&d).unwrap().in_use().count(), 1);
    assert_eq!(
        cloud
            .world()
            .keys
            .iter()
            .filter(|it| it.recipient == d.id)
            .count(),
        1
    );
}

#[tokio::test]
async fn an_older_key_ends_after_30_days_whatever_the_account_says_is_left() {
    const DAY: i64 = 86_400;
    let floor = |state: &State| ring(state).expect("keys").floor();
    // Another device was removed, and the account always says that something older is left.
    let after_a_removal = async || {
        let (cloud, mut a, _) = first().await;
        let old = joined(&cloud, &mut a, "old").await;
        cloud.world().items = vec![1];
        removes(&cloud, &mut a, &old.id).await.unwrap();
        look_at(&cloud, &mut a, 100).await;
        assert_eq!((generation(&a), floor(&a)), (2, 1));
        (cloud, a)
    };
    let (cloud, mut a) = after_a_removal().await;
    // Counted across restarts, and looking often counts nothing twice.
    for seconds in [130, 5 * DAY, 5 * DAY + 30, 29 * DAY, 30 * DAY] {
        look_at(&cloud, &mut a, seconds).await;
        assert_eq!(floor(&a), 1, "{seconds}");
        a = serde_json::from_str(&serde_json::to_string(&a).unwrap()).unwrap();
    }
    // The clock is set back by a year: the days that were counted stay, and it goes on.
    look_at(&cloud, &mut a, -365 * DAY).await;
    assert_eq!(floor(&a), 1);
    look_at(&cloud, &mut a, -364 * DAY).await;
    assert_eq!((floor(&a), a.members.floor), (2, 2));
    assert_eq!(ring(&a).unwrap().key(1).err(), Some(VaultError::Rollback));
    assert_eq!(cloud.world().items, [1], "nothing was deleted for it");

    // To the day, also when the account does not take the list that says so.
    let (cloud, mut a) = after_a_removal().await;
    look_at(&cloud, &mut a, 100 + 29 * DAY).await;
    assert_eq!(floor(&a), 1);
    let away = Between::once(&cloud, "put_roster", Lost::Request);
    look_at(&away, &mut a, 100 + 30 * DAY).await;
    assert_eq!((floor(&a), a.members.floor), (2, 1));
    look_at(&cloud, &mut a, 130 + 30 * DAY).await;
    assert_eq!(a.members.floor, 2);

    // A computer that was off all the time has a day more, to seal again what is left.
    let (cloud, mut a) = after_a_removal().await;
    look_at(&cloud, &mut a, 400 * DAY).await;
    assert_eq!(floor(&a), 1);
    look_at(&cloud, &mut a, 401 * DAY).await;
    assert_eq!(floor(&a), 2);
    // So has one that was on for two days before.
    let (cloud, mut a) = after_a_removal().await;
    for days in [2, 33] {
        look_at(&cloud, &mut a, 100 + days * DAY).await;
        assert_eq!(floor(&a), 1, "{days}");
    }
    look_at(&cloud, &mut a, 100 + 34 * DAY).await;
    assert_eq!(floor(&a), 2);
}

#[tokio::test]
async fn nothing_secret_is_shown_or_printed() {
    let (cloud, mut a, recovery) = first().await;
    let mut b = device();
    let code = begin(&cloud, &mut b, &me("laptop"), at(0)).await.unwrap();
    // A removal that waits for the account: what it keeps is as secret as the keys.
    let c = joined(&cloud, &mut a, "old").await;
    let lost = Between::once(&cloud, "remove", Lost::Request);
    assert_eq!(refused(removes(&lost, &mut a, &c.id).await), PENDING);
    let owed = a.owed.clone().unwrap();
    let after = owed.then.clone().unwrap();
    // What a log line of the state says.
    for (state, secrets) in [
        (
            &a,
            vec![
                &a.private,
                &a.keys,
                &recovery,
                &owed.proof,
                &owed.code,
                &after.keys,
            ],
        ),
        (&b, vec![&b.private, &code]),
    ] {
        let said = format!("{state:?}");
        assert!(
            secrets
                .iter()
                .all(|it| !it.is_empty() && !said.contains(it.as_str()))
        );
    }
    // The code and its picture are for the device itself, not for a phone that looks at it.
    let here = view(&b, true);
    assert_eq!(here["code"], code.as_str());
    assert!(here["qr"].as_str().unwrap().contains("<svg"));
    let far = view(&b, false).to_string();
    assert!(!far.contains(&code) && !far.contains("svg"));
    assert_eq!(view(&b, false)["state"], "joining");
    // No key and no proof in any view, and the recovery code only at the computer itself.
    let shown = view(&a, true).to_string();
    for secret in [&a.private, &key_of(&a), &owed.proof, &owed.code] {
        assert!(!shown.contains(secret.as_str()));
    }
    assert_eq!(view(&a, true)["recovery_code"], recovery.as_str());
    assert!(!view(&a, false).to_string().contains(&recovery));
    assert_eq!(view(&a, true)["devices"][0]["me"], true);
    // A device of another account starts from nothing. Forgetting keeps its own key and what it
    // knows of the others.
    let mut moved = a.clone();
    identify(&mut moved, "00000000-0000-4000-8000-000000000009").unwrap();
    assert!(ring(&moved).is_none() && moved.private != a.private && moved.known.is_empty());
    let mut same = a.clone();
    identify(&mut same, OWNER).unwrap();
    assert_eq!(same, a);
    let mut gone = a.clone();
    forget(&mut gone);
    assert!(gone.private == a.private && gone.known == a.known && gone.owed.is_none());
    // A state whose id is not made from its key is from before ids were: a new device.
    let mut older = a.clone();
    older.id = "01".repeat(16);
    identify(&mut older, OWNER).unwrap();
    assert!(ring(&older).is_none() && older.private != a.private);
    assert_eq!(older.id, device_id(parse_key(&key_of(&older)).unwrap()));
}

/// The numbers one computer has given out.
fn numbers() -> StdMutex<Numbers> {
    StdMutex::new(Numbers::new())
}

/// What `command` does with a request once this computer's state is opened.
async fn asks(
    cloud: &impl Cloud,
    computer: &mut State,
    given: &StdMutex<Numbers>,
    request: &Value,
    asked: Asked,
) -> Value {
    let db = Arc::new(Mutex::new(Database::open_in_memory().expect("database")));
    let me = me("desk");
    let at = At {
        me: &me,
        now: at(40),
        numbers: given,
    };
    handle(&db, cloud, computer, request, asked, &at).await
}

/// One request made at the computer itself.
async fn here(cloud: &impl Cloud, computer: &mut State, request: Value) -> Value {
    let mut request = request;
    request["type"] = json!("jake_devices");
    asks(cloud, computer, &numbers(), &request, Asked::Here).await
}

/// What a phone that has Jake's key sends for `inside`, with the computer's `number`.
fn sealed_question(phone: &State, number: &str, inside: &Value) -> (Exchange, Value) {
    let with = Exchange {
        computer: number.to_owned(),
        phone: hex(&random::<16>().expect("random")),
    };
    let ring = ring(phone).expect("keys");
    let salt = random().expect("random");
    let sealed = ring
        .seal_exchange(
            OWNER,
            Side::Phone,
            &with,
            salt,
            inside.to_string().as_bytes(),
        )
        .expect("sealed");
    let sent = json!({
        "type": "jake_devices", "op": "sealed", "computer": with.computer, "phone": with.phone,
        "generation": ring.generation(), "sealed": hex(&sealed),
    });
    (with, sent)
}

/// What the phone reads in an answer. Nothing, when it was not sealed for this question with the
/// newest key the phone has.
fn opened(phone: &State, with: &Exchange, reply: &Value) -> Option<Value> {
    let ring = ring(phone)?;
    let sealed = unhex(reply["sealed"].as_str()?)?;
    let content = ring
        .open_exchange(OWNER, ring.generation(), Side::Computer, with, &sealed)
        .ok()?;
    serde_json::from_slice(&content).ok()
}

/// One question from a phone that has the key to a computer, through whoever runs the account:
/// everything that passed on the way is added to `passed`. Answers what the phone reads.
async fn far(
    cloud: &impl Cloud,
    computer: &mut State,
    phone: &State,
    inside: Value,
    passed: &mut Vec<String>,
) -> Option<Value> {
    let given = numbers();
    let number = challenge(&given, at(40).timestamp()).expect("number");
    let (with, sent) = sealed_question(phone, &number, &inside);
    let reply = asks(cloud, computer, &given, &sent, Asked::Far).await;
    passed.extend([number, sent.to_string(), reply.to_string()]);
    opened(phone, &with, &reply)
}

/// Whether a code is in what passed, however it is grouped.
fn reads(passed: &[String], code: &str) -> bool {
    let plain = |text: &str| text.replace('-', "");
    passed.iter().any(|it| plain(it).contains(&plain(code)))
}

#[tokio::test]
async fn a_server_in_the_middle_reads_no_code_and_is_not_let_in() {
    let (cloud, mut a, _) = first().await;
    let phone = joined(&cloud, &mut a, "phone").await;
    let mut n = device();
    let code = begin(&cloud, &mut n, &me("laptop"), at(0)).await.unwrap();
    // The person types the new laptop's code on the phone, which asks the computer. The account's
    // server sits in the middle of that connection and reads all of it.
    let mut passed = Vec::new();
    let find = json!({"op": "find", "code": code});
    let found = far(&cloud, &mut a, &phone, find, &mut passed).await;
    assert_eq!(found.expect("found")["device"]["name"], "laptop");
    assert!(!reads(&passed, &code), "the code passed in clear");

    // What it would do with a code: list a device of its own with a tag that fits, and ask for it
    // in the phone's place. It has none, so it tries what it can.
    let theirs = device();
    let guess = JoinCode::new([9; 16]);
    let tag = guess.tag(OWNER, &own(&theirs).unwrap().me).unwrap();
    cloud
        .list(&row(
            &theirs,
            &own(&theirs).unwrap(),
            &me("laptop"),
            Some(tag),
        ))
        .await
        .unwrap();
    let given = numbers();
    let number = || challenge(&given, at(40).timestamp()).unwrap();
    let approve = json!({"type": "jake_devices", "op": "approve", "code": guess.shown().as_str()});
    // In clear, as a device that is only signed in.
    let reply = asks(&cloud, &mut a, &given, &approve, Asked::Far).await;
    assert_eq!(reply["message"], ONLY_HERE);
    // Sealed with a key it has: its own device has none of Jake's, a stranger's is another one.
    let (_, stranger, _) = first().await;
    let (_, sent) = sealed_question(&stranger, &number(), &approve);
    let reply = asks(&cloud, &mut a, &given, &sent, Asked::Far).await;
    assert_eq!(reply["message"], ONLY_HERE);
    // The phone's own question again, with the number it had and with a new one.
    let (with, sent) = sealed_question(&phone, &number(), &json!({"op": "look"}));
    let reply = asks(&cloud, &mut a, &given, &sent, Asked::Far).await;
    assert!(opened(&phone, &with, &reply).is_some());
    let again = asks(&cloud, &mut a, &given, &sent, Asked::Far).await;
    assert_eq!(again["message"], ONLY_HERE, "a question was taken twice");
    let mut moved = sent.clone();
    moved["computer"] = json!(number());
    let reply = asks(&cloud, &mut a, &given, &moved, Asked::Far).await;
    assert_eq!(reply["message"], ONLY_HERE);
    // One changed character, and another generation said next to it.
    let (_, sent) = sealed_question(&phone, &number(), &approve);
    let mut changed = sent.clone();
    let text = sent["sealed"].as_str().unwrap();
    let last = if text.ends_with('0') { "1" } else { "0" };
    changed["sealed"] = json!(format!("{}{last}", &text[..text.len() - 1]));
    let reply = asks(&cloud, &mut a, &given, &changed, Asked::Far).await;
    assert_eq!(reply["message"], ONLY_HERE);
    let (_, mut sent) = sealed_question(&phone, &number(), &approve);
    sent["generation"] = json!(2);
    let reply = asks(&cloud, &mut a, &given, &sent, Asked::Far).await;
    assert_eq!(reply["message"], ONLY_HERE);
    // An answer the phone sent as a question, and an answer of the middle's own making.
    let (with, sent) = sealed_question(&phone, &number(), &json!({"op": "look"}));
    let reply = asks(&cloud, &mut a, &given, &sent, Asked::Far).await;
    let mut back = sent.clone();
    back["computer"] = json!(number());
    back["sealed"] = reply["sealed"].clone();
    let refused = asks(&cloud, &mut a, &given, &back, Asked::Far).await;
    assert_eq!(refused["message"], ONLY_HERE);
    assert!(opened(&phone, &with, &sent).is_none());
    assert!(
        opened(
            &phone,
            &with,
            &json!({"type": "jake_devices", "sealed": "00"})
        )
        .is_none()
    );

    // Nothing of that let anything in: no key for the middle's device, and no place in the list.
    assert_eq!(sealed_for(&cloud, 1), ids([&a.id, &phone.id, RECOVERY]));
    assert_eq!(names_of(&a), ["desk", "phone"]);
    // The phone's yes still does, and the middle read no code in that either.
    let yes = json!({"op": "approve", "code": code});
    let done = far(&cloud, &mut a, &phone, yes, &mut passed).await;
    assert_eq!(done.expect("approved")["approved"], "laptop");
    assert!(!reads(&passed, &code));
    round(&cloud, &mut n, &me("laptop"), at(41)).await.unwrap();
    assert!(holds(&n));
    assert_eq!(names_of(&a), ["desk", "phone", "laptop"]);
}

#[tokio::test]
async fn a_recovery_code_reaches_a_phone_under_the_newest_key_only() {
    let (cloud, mut a, first_code) = first().await;
    let mut phone = joined(&cloud, &mut a, "phone").await;
    let old = joined(&cloud, &mut a, "old").await;
    look(&cloud, &mut phone).await;
    let mut passed = Vec::new();
    // Asked without the devices that stay, the answer is the question and nothing is removed.
    let ask = json!({"op": "remove", "device": old.id});
    let reply = far(&cloud, &mut a, &phone, ask, &mut passed)
        .await
        .expect("asked");
    assert_eq!(reply["confirm"]["device"]["id"], old.id.as_str());
    assert_eq!((generation(&a), names_of(&a).len()), (1, 3));
    // The phone asks for the removal, with the devices its person confirmed on its own screen.
    // The answer is sealed with the key the question came with, which the removed device has
    // too: it holds no code, and nothing in clear does.
    let keep = keep_json(&phone, &[&old.id]);
    let gone = json!({"op": "remove", "device": old.id, "keep": keep});
    let reply = far(&cloud, &mut a, &phone, gone.clone(), &mut passed)
        .await
        .expect("removed");
    assert_eq!(
        (reply["type"].as_str(), reply["generation"].as_i64()),
        (Some("jake_devices"), Some(2))
    );
    assert_eq!(reply["removed"], old.id.as_str());
    assert!(reply.get("recovery_code").is_none());
    assert_eq!(names_of(&a), ["desk", "phone"]);
    assert_eq!(view(&a, true)["recovery"], "unsaved");
    // The computer that made the new code keeps it for its own screen.
    assert!(view(&a, true)["recovery_code"].is_string());
    // The removed device reads along with the server's help, and still asks with the old key.
    let given = numbers();
    let number = challenge(&given, at(40).timestamp()).unwrap();
    let (with, sent) = sealed_question(&old, &number, &json!({"op": "recovery_new"}));
    let refused = asks(&cloud, &mut a, &given, &sent, Asked::Far).await;
    assert_eq!(refused["message"], ONLY_HERE);
    assert!(opened(&old, &with, &refused).is_none());
    // So does the phone until it has the new key.
    let early = json!({"op": "recovery_new"});
    assert!(
        far(&cloud, &mut a, &phone, early, &mut passed)
            .await
            .is_none()
    );
    look(&cloud, &mut phone).await;
    assert_eq!(generation(&phone), 2);
    let new = json!({"op": "recovery_new"});
    let reply = far(&cloud, &mut a, &phone, new, &mut passed)
        .await
        .expect("code");
    let code = reply["recovery_code"].as_str().expect("code").to_owned();
    assert_ne!(code, first_code);
    assert!(!reads(&passed, &code), "the recovery code passed in clear");
    // What passed is sealed with the newest key: the removed device opens none of it.
    let last: Value = serde_json::from_str(passed.last().unwrap()).unwrap();
    let with = Exchange {
        computer: passed[passed.len() - 3].clone(),
        phone: serde_json::from_str::<Value>(&passed[passed.len() - 2]).unwrap()["phone"]
            .as_str()
            .unwrap()
            .to_owned(),
    };
    assert!(opened(&phone, &with, &last).is_some());
    assert!(opened(&old, &with, &last).is_none());
    // The code is the real one: it gives the keys back to a device that has nothing.
    let mut lost = device();
    recover(&cloud, &mut lost, &me("found"), &code, at(60))
        .await
        .unwrap();
    assert_eq!(generation(&lost), 2);
    // Saving it is said the same way, and every device says it from then on.
    let saved = json!({"op": "recovery_saved"});
    let reply = far(&cloud, &mut a, &phone, saved, &mut passed)
        .await
        .expect("saved");
    assert_eq!(reply["recovery"], "saved");
    assert!(view(&a, true).get("recovery_code").is_none());
    look(&cloud, &mut phone).await;
    assert_eq!(view(&phone, true)["recovery"], "saved");
    // A phone whose new code was made while the account's answer was lost is told that it is not
    // finished, and gets the code when it asks again: sealed, and only then.
    for lost in [Lost::Request, Lost::Answer] {
        let between = Between::once(&cloud, "seal", lost);
        let new = json!({"op": "recovery_new"});
        let reply = far(&between, &mut a, &phone, new.clone(), &mut passed)
            .await
            .expect("answered");
        assert_eq!(reply["pending"], PENDING, "{lost:?}");
        assert!(reply.get("recovery_code").is_none());
        let reply = far(&between, &mut a, &phone, new, &mut passed)
            .await
            .expect("answered");
        let code = reply["recovery_code"].as_str().expect("code").to_owned();
        assert!(reply["pending"].is_null());
        assert!(opens(&cloud, &code), "{lost:?}");
        assert!(!reads(&passed, &code), "the recovery code passed in clear");
    }
}

#[tokio::test]
async fn a_device_removed_while_this_computer_was_behind_cannot_ask_it() {
    let (cloud, mut a, _) = first().await;
    let mut b = joined(&cloud, &mut a, "laptop").await;
    let old = joined(&cloud, &mut a, "old").await;
    look(&cloud, &mut b).await;
    // The laptop removes it. This computer has not heard of that yet, and still has the key the
    // removed device has.
    removes(&cloud, &mut b, &old.id).await.unwrap();
    assert_eq!((generation(&a), generation(&old)), (1, 1));
    let mut n = device();
    let code = begin(&cloud, &mut n, &me("theirs"), at(0)).await.unwrap();
    // The removed device asks this computer to let a device of its own in.
    let mut passed = Vec::new();
    let approve = json!({"op": "approve", "code": code});
    let reply = far(&cloud, &mut a, &old, approve, &mut passed)
        .await
        .expect("answered");
    assert_eq!(reply["message"], ONLY_HERE);
    // Catching up was all that happened.
    assert_eq!((generation(&a), names_of(&a)), (2, vec!["desk", "laptop"]));
    assert_eq!(sealed_for(&cloud, 2), ids([&a.id, &b.id, RECOVERY]));
    round(&cloud, &mut n, &me("theirs"), at(41)).await.unwrap();
    assert!(!holds(&n));
    // Nor does it get it removed, or a recovery code.
    for inside in [
        json!({"op": "remove", "device": b.id, "keep": keep_json(&a, &[&b.id])}),
        json!({"op": "recovery_new"}),
    ] {
        assert!(
            far(&cloud, &mut a, &old, inside, &mut passed)
                .await
                .is_none()
        );
    }
    assert_eq!(names_of(&a), ["desk", "laptop"]);
}

#[test]
fn a_number_is_good_once_for_two_minutes_and_only_64_are_kept() {
    let given = numbers();
    let now = at(0).timestamp();
    let take = |number: &str, now: i64| given.lock().unwrap().take(number, now);
    let one = challenge(&given, now).unwrap();
    assert_eq!(one.len(), 32);
    assert!(take(&one, now + NONCE_HOLDS - 1));
    assert!(
        !take(&one, now + NONCE_HOLDS - 1),
        "a number was taken twice"
    );
    let late = challenge(&given, now).unwrap();
    assert!(!take(&late, now + NONCE_HOLDS));
    assert!(!take("", now) && !take(&"ab".repeat(16), now));
    // A device that asks in a loop: the newest 64 are kept, whatever it does.
    let all: Vec<String> = (0..1000).map(|_| challenge(&given, now).unwrap()).collect();
    assert_eq!(given.lock().unwrap().0.len(), NUMBERS);
    assert!(!take(&all[0], now) && !take(&all[1000 - NUMBERS - 1], now));
    assert!(take(&all[1000 - NUMBERS], now) && take(&all[999], now));
    // Those that ran out make room.
    challenge(&given, now + NONCE_HOLDS).unwrap();
    assert_eq!(given.lock().unwrap().0.len(), 1);
}

#[tokio::test]
async fn an_account_that_counts_to_the_end_breaks_nothing() {
    let (cloud, mut a, _) = first().await;
    let b = joined(&cloud, &mut a, "laptop").await;
    let before = (a.clone(), cloud.world().clone());
    // The account says the newest generation is the largest number there is.
    cloud.world().account().unwrap().generation = i64::MAX;
    let was = cloud.world().keys.len();
    assert_eq!(refused(removes(&cloud, &mut a, &b.id).await), SAME_MOMENT);
    assert_eq!(a.members, before.0.members);
    assert!(a.owed.is_none());
    assert_eq!((generation(&a), cloud.world().keys.len()), (1, was));
    assert_eq!(cloud.world().devices.len(), before.1.devices.len());
    // Nothing leads to that number: it stops and keeps what it has.
    look(&cloud, &mut a).await;
    assert_eq!((a.stopped, generation(&a)), (Some(Stopped::Cannot), 1));
}

/// Only the person at the computer itself says that he leaves it with everything. A stolen phone
/// can take a computer off the list, and can ask the computer over Remote to do it.
#[tokio::test]
async fn who_took_a_computer_off_is_known_there() {
    // Another device wrote a list without it.
    let (cloud, mut a, _) = first().await;
    let mut b = joined(&cloud, &mut a, "laptop").await;
    removes(&cloud, &mut a, &b.id).await.unwrap();
    look(&cloud, &mut b).await;
    assert!(matches!(seated(&b, OWNER), Seat::Removed));
    // The button there, and it is remembered.
    here(&cloud, &mut b, json!({"op": "forget"})).await;
    let b: State = serde_json::from_str(&serde_json::to_string(&b).unwrap()).unwrap();
    assert!(matches!(seated(&b, OWNER), Seat::Left));

    // A phone asks the computer to take itself off.
    let phone = joined(&cloud, &mut a, "phone").await;
    let gone = json!({"op": "remove", "device": a.id, "keep": keep_json(&phone, &[&a.id])});
    let mut passed = Vec::new();
    far(&cloud, &mut a, &phone, gone, &mut passed).await;
    assert!(!holds(&a) && matches!(seated(&a, OWNER), Seat::Removed));

    // The person does it there. The button is not for one that reads him.
    let (cloud, mut a, _) = first().await;
    let _phone = joined(&cloud, &mut a, "phone").await;
    let reply = here(&cloud, &mut a, json!({"op": "forget"})).await;
    assert!(reply["type"] == "error" && holds(&a));
    let gone = json!({"op": "remove", "device": a.id, "keep": keep_json(&a, &[&a.id])});
    here(&cloud, &mut a, gone).await;
    assert!(!holds(&a) && matches!(seated(&a, OWNER), Seat::Left));

    // Let in again and then taken off by another one, the old yes does not count.
    let (cloud, mut a, _) = first().await;
    let mut b = joined(&cloud, &mut a, "laptop").await;
    let gone = json!({"op": "remove", "device": b.id, "keep": keep_json(&b, &[&b.id])});
    here(&cloud, &mut b, gone).await;
    look(&cloud, &mut a).await;
    let code = begin(&cloud, &mut b, &me("laptop"), at(60)).await.unwrap();
    approve(&cloud, &mut a, &code, at(61)).await.unwrap();
    look_at(&cloud, &mut b, 62).await;
    assert!(holds(&b));
    removes(&cloud, &mut a, &b.id).await.unwrap();
    look_at(&cloud, &mut b, 70).await;
    assert!(matches!(seated(&b, OWNER), Seat::Removed));
}

/// What he had there is still there, so it does not become a computer he was never on, which
/// answers every device that is signed in.
#[tokio::test]
async fn a_code_that_was_shown_does_not_open_what_a_removed_computer_kept() {
    for runs_out in [false, true] {
        let (cloud, mut a, _) = first().await;
        let mut b = joined(&cloud, &mut a, "laptop").await;
        removes(&cloud, &mut a, &b.id).await.unwrap();
        look(&cloud, &mut b).await;
        for at_second in [60, 5_000] {
            clock(&cloud, at_second);
            begin(&cloud, &mut b, &me("laptop"), at(at_second))
                .await
                .unwrap();
            assert!(matches!(seated(&b, OWNER), Seat::Cannot));
            if runs_out {
                look_at(&cloud, &mut b, at_second + 700).await;
            } else {
                here(&cloud, &mut b, json!({"op": "cancel"})).await;
            }
            assert!(b.join.is_none());
            // Also after a start of Noyce.
            b = serde_json::from_str(&serde_json::to_string(&b).unwrap()).unwrap();
            assert!(matches!(seated(&b, OWNER), Seat::Cannot));
        }
        // It ends when the person deletes what is there, or starts over from it.
        let mut over = b.clone();
        here(&cloud, &mut b, json!({"op": "forget"})).await;
        assert!(matches!(seated(&b, OWNER), Seat::Left));
        begin(&cloud, &mut b, &me("laptop"), at(9_000))
            .await
            .unwrap();
        here(&cloud, &mut b, json!({"op": "cancel"})).await;
        assert!(matches!(seated(&b, OWNER), Seat::Without));
        start_over(&cloud, &mut over, &me("laptop"), at(9_100))
            .await
            .unwrap();
        assert!(matches!(seated(&over, OWNER), Seat::In(_)));
    }
    // One that never had his key is as before.
    let (cloud, _, _) = first().await;
    let mut new = device();
    begin(&cloud, &mut new, &me("new"), at(0)).await.unwrap();
    here(&cloud, &mut new, json!({"op": "cancel"})).await;
    assert!(matches!(seated(&new, OWNER), Seat::Without));
}

#[tokio::test]
async fn who_may_ask_for_what() {
    use Asked::{Far, Here, Key};
    let all = [
        "state",
        "look",
        "find",
        "approve",
        "remove",
        "recovery_new",
        "recovery_saved",
        "set_up",
        "join",
        "cancel",
        "recover",
        "start_over",
        "forget",
        "expect",
        "add_ssh",
        "pair",
        "trust",
        "sealed",
        "challenge",
        "anything",
    ];
    // At the computer itself everything. From a distance everybody looks.
    assert!(all.iter().all(|op| allowed(Here, op)));
    let signed_in: Vec<&str> = all.into_iter().filter(|op| allowed(Far, op)).collect();
    assert_eq!(signed_in, ["state", "look"]);
    // With Jake's newest key also what changes who reads him. Never starting him, recovering him
    // or deleting him, and the code of a new device is made and shown at that device only.
    let key: Vec<&str> = all.into_iter().filter(|op| allowed(Key(1), op)).collect();
    assert_eq!(
        key,
        [
            "state",
            "look",
            "find",
            "approve",
            "remove",
            "recovery_new",
            "recovery_saved"
        ]
    );
    // The same through the door a phone comes in by.
    let (cloud, mut a, _) = first().await;
    let phone = joined(&cloud, &mut a, "phone").await;
    let given = numbers();
    for op in [
        "set_up",
        "join",
        "recover",
        "start_over",
        "forget",
        "pair",
        "trust",
    ] {
        let request = json!({"type": "jake_devices", "op": op, "confirm": CONFIRM, "id": a.id});
        let reply = asks(&cloud, &mut a, &given, &request, Far).await;
        assert_eq!(reply["message"], ONLY_HERE, "{op}");
        let mut passed = Vec::new();
        let reply = far(&cloud, &mut a, &phone, request, &mut passed).await;
        assert_eq!(reply.expect("answered")["message"], ONLY_HERE, "{op}");
    }
    assert!(holds(&a));
    // Looking from a distance shows no code, and says how it was asked.
    let see = json!({"type": "jake_devices", "op": "look"});
    let reply = asks(&cloud, &mut a, &given, &see, Far).await;
    assert_eq!(
        (reply["asked"].as_str(), reply["state"].as_str()),
        (Some("far"), Some("ready"))
    );
    assert!(reply.get("recovery_code").is_none());
    let mut passed = Vec::new();
    let reply = far(&cloud, &mut a, &phone, see, &mut passed)
        .await
        .expect("view");
    assert_eq!(reply["asked"], "key");
    assert_eq!(reply["devices"].as_array().map(Vec::len), Some(2));
    // A computer that stopped using the key opens nothing.
    a.stopped = Some(Stopped::Cannot);
    let stopped = json!({"op": "look"});
    assert!(
        far(&cloud, &mut a, &phone, stopped, &mut passed)
            .await
            .is_none()
    );
}

#[tokio::test]
async fn what_is_saved_comes_back_and_what_is_not_a_state_is_none() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(STATE_FILE);
    assert_eq!(load(&path), State::default());
    let mut state = device();
    state.join = Some(Join {
        code: "BGNTZ-49EKR-X27CH-P9XA1".to_owned(),
        until: at(600),
        wrong: false,
    });
    save(&path, &state).unwrap();
    assert_eq!(load(&path), state);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "others can read Jake's keys");
    }
    // A step the account has not answered is kept with everything it needs to be sent again.
    let (cloud, mut a, _) = first().await;
    let b = joined(&cloud, &mut a, "laptop").await;
    let lost = Between::once(&cloud, "remove", Lost::Request);
    assert_eq!(refused(removes(&lost, &mut a, &b.id).await), PENDING);
    save(&path, &a).unwrap();
    let mut back = load(&path);
    assert!(back == a && back.owed.is_some());
    look(&cloud, &mut back).await;
    assert_eq!((generation(&back), names_of(&back)), (2, vec!["desk"]));
    std::fs::write(&path, b"{ not json").unwrap();
    assert_eq!(load(&path), State::default());
}

#[tokio::test]
async fn being_signed_in_changes_nothing_of_jakes() {
    let (cloud, mut a, _) = first().await;
    let b = joined(&cloud, &mut a, "laptop").await;
    // Somebody with the password of the account, and no key of Jake's.
    let stranger = device();
    let theirs = own(&stranger).unwrap();
    cloud
        .list(&row(&stranger, &theirs, &me("mine"), None))
        .await
        .unwrap();
    let before = format!("{:?}", cloud.world());
    let key = JakeKey::after(1, [1; 32], [2; 32]).unwrap();
    let one = hex(&theirs
        .device
        .seal_key(&key, &theirs.me, [3; 16])
        .unwrap()
        .sealed);
    let list = Listing {
        version: 3,
        format: 1,
        sealed: "07".repeat(60),
    };
    let first_list = Listing {
        version: 1,
        ..list.clone()
    };
    // Every proof it can think of: none, a made-up one, and the one of a key of its own.
    let own_proof = hex(key.proof(OWNER).unwrap().as_slice());
    let zeros = "00".repeat(32);
    for shown in ["", zeros.as_str(), "zz", own_proof.as_str()] {
        let seal = Sealing {
            sender: stranger.id.clone(),
            keys: BTreeMap::from([(1, BTreeMap::from([(stranger.id.clone(), one.clone())]))]),
            roster: list.clone(),
            device: Some(stranger.id.clone()),
            ..Sealing::default()
        };
        assert_eq!(cloud.seal(shown, &seal).await, Err(CloudError::Unproven));
        assert_eq!(
            cloud.put_roster(shown, &list, None).await,
            Err(CloudError::Unproven)
        );
        assert_eq!(
            cloud.put_roster(shown, &list, Some(&b.id)).await,
            Err(CloudError::Unproven)
        );
        let removal = Removal {
            sender: stranger.id.clone(),
            generation: 2,
            sealed: BTreeMap::from([(stranger.id.clone(), one.clone())]),
            older: BTreeMap::new(),
            next: hex(&key.proof_kept(OWNER).unwrap()),
            closed: first_list.clone(),
            roster: first_list.clone(),
        };
        assert_eq!(
            cloud.remove(shown, &removal).await,
            Err(CloudError::Unproven)
        );
    }
    let first_key = First {
        sender: stranger.id.clone(),
        generation: 2,
        sealed: BTreeMap::from([(stranger.id.clone(), one)]),
        next: hex(&key.proof_kept(OWNER).unwrap()),
        roster: first_list,
    };
    assert_eq!(cloud.first(&first_key).await, Err(no("already_set_up")));
    // A row under an id that is not made from its key is not listed.
    let mut forged = row(&stranger, &theirs, &me("mine"), None);
    forged.id.clone_from(&b.id);
    assert_eq!(cloud.list(&forged).await, Err(no("not_its_key")));
    assert_eq!(
        format!("{:?}", cloud.world()),
        before,
        "the account changed"
    );

    // What it can do is start over. That takes Jake out of the account and off no computer: the
    // desk keeps its keys, stops, and says so.
    cloud.start_over().await.unwrap();
    let had = a.keys.clone();
    look(&cloud, &mut a).await;
    assert_eq!(a.stopped, Some(Stopped::Cannot));
    assert!(a.keys == had && !had.is_empty());
}

#[tokio::test]
async fn rows_that_only_wait_fill_the_account_for_a_quarter_of_an_hour_at_most() {
    let (cloud, mut a, _) = first().await;
    // Somebody who is only signed in lists devices until the account is full.
    for _ in 1..roster::MOST {
        let one = device();
        let listed = own(&one).unwrap();
        cloud
            .list(&row(&one, &listed, &me("x"), None))
            .await
            .unwrap();
    }
    let mut b = device();
    assert_eq!(
        refused(begin(&cloud, &mut b, &me("laptop"), at(10)).await),
        words(CloudError::Full)
    );
    assert!(b.join.is_none());
    // A quarter of an hour later the next listing clears them away. A device with keys stays.
    clock(&cloud, 15 * 60 + 1);
    let code = begin(&cloud, &mut b, &me("laptop"), at(901)).await.unwrap();
    assert_eq!(cloud.world().devices.len(), 2);
    assert!(cloud.world().listed(&a.id));
    approve(&cloud, &mut a, &code, at(902)).await.unwrap();
    round(&cloud, &mut b, &me("laptop"), at(903)).await.unwrap();
    assert!(holds(&b));

    // A machine that waits for its key over SSH and was cleared away lists itself again.
    let mut n = device();
    let from = Via {
        id: a.id.clone(),
        key: key_of(&a),
        generation: 1,
    };
    let listed = expect(&cloud, &mut n, &me("server"), from).await.unwrap();
    clock(&cloud, 2 * 15 * 60 + 5);
    let other = device();
    let theirs = own(&other).unwrap();
    cloud
        .list(&row(&other, &theirs, &me("x"), None))
        .await
        .unwrap();
    assert!(!cloud.world().listed(&n.id));
    round(&cloud, &mut n, &me("server"), at(1806))
        .await
        .unwrap();
    assert!(cloud.world().listed(&n.id));
    admit_by_hand(&cloud, &mut a, listed, at(1807))
        .await
        .unwrap();
    round(&cloud, &mut n, &me("server"), at(1808))
        .await
        .unwrap();
    assert!(holds(&n));
}

#[tokio::test]
async fn a_new_device_is_handed_what_the_one_that_lets_it_in_knows() {
    let (cloud, mut a, _) = first().await;
    let mut b = joined_at(&cloud, &mut a, "laptop", 100).await;
    let c = joined_at(&cloud, &mut b, "phone", 200).await;
    // The phone never saw the desk before today. It knows it from when the desk began, because
    // the desk told the laptop and the laptop told the phone.
    let seen = |state: &State, id: &str| {
        state
            .known
            .get(id)
            .map(|it| it.first_seen - at(0).timestamp())
    };
    assert_eq!(
        (seen(&c, &a.id), seen(&c, &b.id), seen(&c, &c.id)),
        (Some(0), Some(101), Some(201))
    );
    assert_eq!(c.alone_since, None);
    // What the account keeps of it is sealed from the laptop to the phone: no other device
    // opens it, and it does not open as coming from another one.
    let sealed = cloud.world().memory[&c.id].clone();
    let (desk, laptop, phone) = (own(&a).unwrap(), own(&b).unwrap(), own(&c).unwrap());
    assert!(phone.device.open_note(&laptop.me, &sealed).is_ok());
    assert!(desk.device.open_note(&laptop.me, &sealed).is_err());
    assert!(phone.device.open_note(&desk.me, &sealed).is_err());

    // An account that gives a new device somebody else's note, or none: nothing of it is taken,
    // and the device says since when it knows the others.
    for swapped in [Some(sealed), None] {
        let mut d = device();
        clock(&cloud, 300);
        let code = begin(&cloud, &mut d, &me("tablet"), at(300)).await.unwrap();
        look_at(&cloud, &mut a, 301).await;
        approve(&cloud, &mut a, &code, at(301)).await.unwrap();
        match swapped {
            Some(other) => cloud.world().memory.insert(d.id.clone(), other),
            None => cloud.world().memory.remove(&d.id),
        };
        round(&cloud, &mut d, &me("tablet"), at(302)).await.unwrap();
        assert!(holds(&d));
        assert_eq!(d.alone_since, Some(at(302).timestamp()));
        assert_eq!(seen(&d, &a.id), Some(302));
        let asked = question(&d, &b.id).unwrap();
        assert_eq!(asked["alone_since"], at(302).timestamp());
        removes(&cloud, &mut a, &d.id).await.unwrap();
    }
}

#[tokio::test]
async fn a_removal_asks_who_stays_and_seals_the_next_key_for_nobody_else() {
    let (cloud, mut a, _) = first().await;
    let mut b = joined_at(&cloud, &mut a, "laptop", 100).await;
    let mut lost = joined_at(&cloud, &mut a, "lost phone", 200).await;
    // The phone is in other hands and lets a device of its own in.
    let mut plant = joined_at(&cloud, &mut lost, "tablet", 300).await;
    look_at(&cloud, &mut a, 400).await;
    assert_eq!(names_of(&a), ["desk", "laptop", "lost phone", "tablet"]);

    // The person removes the phone. Before anything happens they are shown every device that
    // stays, as this computer first saw it: the one the phone could have added first, marked.
    let asked = here(&cloud, &mut a, json!({"op": "remove", "device": lost.id})).await;
    assert_eq!(generation(&a), 1, "asking removed something");
    assert_eq!(asked["confirm"]["device"]["name"], "lost phone");
    let stays = asked["confirm"]["staying"].as_array().unwrap().clone();
    let shown: Vec<(&str, bool, i64)> = stays
        .iter()
        .map(|it| {
            let seen = it["first_seen"].as_i64().unwrap() - at(0).timestamp();
            (it["name"].as_str().unwrap(), it["since"] == true, seen)
        })
        .collect();
    assert_eq!(
        shown,
        [
            ("tablet", true, 400),
            ("laptop", false, 101),
            ("desk", false, 0)
        ]
    );
    assert!(asked["confirm"]["alone_since"].is_null());

    // What is sent back has to be what was shown: each device with the key it was shown with.
    let all = rest(&a, &[&lost.id]);
    let without = |id: &str| -> Vec<(String, String)> {
        all.iter().filter(|it| it.0 != id).cloned().collect()
    };
    let mut other_key = without(&plant.id);
    other_key.push((b.id.clone(), key_of(&plant)));
    let mut unknown = all.clone();
    unknown.push((device().id, key_of(&plant)));
    let mut with_it = all.clone();
    with_it.push((lost.id.clone(), key_of(&lost)));
    for keep in [without(&a.id), other_key, unknown, with_it] {
        let said = remove(&cloud, &mut a, &me("desk"), (&lost.id, &keep), at(401)).await;
        assert_eq!(refused(said), NOT_SHOWN);
    }
    assert_eq!((generation(&a), cloud.world().devices.len()), (1, 4));

    // A device that is let in while the person decides is not among those they confirmed.
    let mut late = joined_at(&cloud, &mut b, "late", 500).await;
    // The person unticks the tablet: it is not theirs.
    let keep = without(&plant.id);
    remove(&cloud, &mut a, &me("desk"), (&lost.id, &keep), at(600))
        .await
        .unwrap();
    assert_eq!(generation(&a), 2);
    assert_eq!(names_of(&a), ["desk", "laptop"]);
    assert_eq!(sealed_for(&cloud, 2), ids([&a.id, &b.id, RECOVERY]));
    assert_eq!(cloud.world().devices.len(), 2);
    // Each of the three reads in the closing list that it is not on it.
    for state in [&mut lost, &mut plant, &mut late] {
        look_at(&cloud, state, 601).await;
        assert_eq!(state.stopped, Some(Stopped::Removed));
        assert!(ring(state).is_none());
    }
    look_at(&cloud, &mut b, 601).await;
    assert_eq!((generation(&b), names_of(&b)), (2, vec!["desk", "laptop"]));
    // The one that was only late can be let in again.
    clock(&cloud, 700);
    let code = begin(&cloud, &mut late, &me("late"), at(700))
        .await
        .unwrap();
    approve(&cloud, &mut b, &code, at(701)).await.unwrap();
    round(&cloud, &mut late, &me("late"), at(702))
        .await
        .unwrap();
    assert!(holds(&late));
}

#[tokio::test]
async fn setting_up_after_a_lost_answer_makes_one_jake_and_one_code() {
    for (call, lost) in [
        ("list", Lost::Request),
        ("list", Lost::Answer),
        ("first", Lost::Request),
        ("first", Lost::Answer),
    ] {
        let cloud = Fake::default();
        clock(&cloud, 0);
        let mut a = device();
        let between = Between::once(&cloud, call, lost);
        let reply = here(&between, &mut a, json!({"op": "set_up"})).await;
        // Never said as done before the account said so, and no code that may open nothing.
        assert!(!holds(&a) && a.code.is_empty(), "{call} {lost:?}");
        assert!(reply.get("recovery_code").is_none());
        if call == "first" {
            assert_eq!(reply["pending"], PENDING, "{lost:?}");
            assert_eq!(reply["state"], "none");
        } else {
            assert_eq!(reply["message"], UNREACHED, "{lost:?}");
        }
    }
    // Another button waits until that is through.
    let cloud = Fake::default();
    clock(&cloud, 0);
    let mut a = device();
    let between = Between::once(&cloud, "first", Lost::Request);
    between.left.set(2);
    here(&between, &mut a, json!({"op": "set_up"})).await;
    let other = here(&between, &mut a, json!({"op": "join"})).await;
    assert_eq!(other["message"], PENDING);
    assert!(a.join.is_none() && a.owed.is_some());
    // The same button again finishes it, whatever was lost.
    for (call, lost) in [
        ("list", Lost::Request),
        ("list", Lost::Answer),
        ("first", Lost::Request),
        ("first", Lost::Answer),
    ] {
        let cloud = Fake::default();
        clock(&cloud, 0);
        let mut a = device();
        let between = Between::once(&cloud, call, lost);
        here(&between, &mut a, json!({"op": "set_up"})).await;
        let reply = here(&between, &mut a, json!({"op": "set_up"})).await;
        assert_eq!(reply["state"], "ready", "{call} {lost:?}");
        assert!(reply["pending"].is_null());
        let code = reply["recovery_code"].as_str().unwrap();
        assert!(holds(&a) && generation(&a) == 1);
        assert_eq!(sealed_for(&cloud, 1), ids([&a.id, RECOVERY]));
        assert!(opens(&cloud, code), "the code that is shown opens nothing");
        assert_eq!(names_of(&a), ["desk"]);
    }
    // Without the button: the next contact finishes it.
    let cloud = Fake::default();
    clock(&cloud, 0);
    let mut a = device();
    let between = Between::once(&cloud, "first", Lost::Answer);
    assert_eq!(
        refused(set_up(&between, &mut a, &me("desk"), at(0)).await),
        PENDING
    );
    look(&cloud, &mut a).await;
    assert!(holds(&a) && opens(&cloud, &a.code));
    // Another device set him up while this one waited: it is told, and keeps nothing.
    let cloud = Fake::default();
    clock(&cloud, 0);
    let (mut a, mut b) = (device(), device());
    let between = Between::once(&cloud, "first", Lost::Request);
    assert_eq!(
        refused(set_up(&between, &mut a, &me("desk"), at(0)).await),
        PENDING
    );
    set_up(&cloud, &mut b, &me("laptop"), at(1)).await.unwrap();
    assert_eq!(
        round(&cloud, &mut a, &me("desk"), at(30)).await,
        Err(ALREADY.to_owned())
    );
    assert!(!holds(&a) && a.owed.is_none() && a.code.is_empty());
    assert_eq!(sealed_for(&cloud, 1), ids([&b.id, RECOVERY]));
}

#[tokio::test]
async fn a_yes_whose_answer_is_lost_is_finished_by_the_same_yes() {
    for lost in [Lost::Request, Lost::Answer] {
        let (cloud, mut a, _) = first().await;
        let mut c = joined(&cloud, &mut a, "third").await;
        let mut b = device();
        let code = begin(&cloud, &mut b, &me("laptop"), at(0)).await.unwrap();
        let between = Between::once(&cloud, "seal", lost);
        let yes = json!({"op": "approve", "code": code});
        let reply = here(&between, &mut a, yes.clone()).await;
        // Not said as let in.
        assert_eq!(reply["message"], UNREACHED, "{lost:?}");
        assert_eq!(names_of(&a), ["desk", "third"]);
        // The same yes again.
        let reply = here(&between, &mut a, yes.clone()).await;
        assert_eq!(reply["approved"], "laptop", "{lost:?}");
        assert_eq!(names_of(&a), ["desk", "third", "laptop"]);
        let sealed = |cloud: &Fake| {
            let world = cloud.world();
            world.keys.iter().filter(|it| it.recipient == b.id).count()
        };
        assert_eq!(sealed(&cloud), 1);
        // And once more: still one, and still a yes.
        let reply = here(&cloud, &mut a, yes.clone()).await;
        assert_eq!(
            (reply["approved"].as_str(), sealed(&cloud)),
            (Some("laptop"), 1)
        );
        // At another device the same code is somebody else's yes.
        let reply = here(&cloud, &mut c, yes).await;
        assert_eq!(reply["message"], ALREADY_IN);
        round(&cloud, &mut b, &me("laptop"), at(41)).await.unwrap();
        assert!(holds(&b));
    }
}

#[tokio::test]
async fn a_new_recovery_code_is_shown_only_once_the_account_has_it() {
    for lost in [Lost::Request, Lost::Answer] {
        let (cloud, mut a, old) = first().await;
        saved(&cloud, &mut a, at(1)).await.unwrap();
        let between = Between::once(&cloud, "seal", lost);
        let reply = here(&between, &mut a, json!({"op": "recovery_new"})).await;
        // Not finished: no new code is shown, and nothing says that the old one is replaced.
        assert_eq!(reply["pending"], PENDING, "{lost:?}");
        assert!(reply.get("recovery_code").is_none());
        assert_eq!(reply["recovery"], "saved");
        // The old code opens Jake until the account has the new one.
        assert_eq!(opens(&cloud, &old), lost == Lost::Request);
        // The same button again finishes it: one new code, shown now.
        let reply = here(&between, &mut a, json!({"op": "recovery_new"})).await;
        let code = reply["recovery_code"].as_str().unwrap().to_owned();
        assert!(reply["pending"].is_null());
        assert_eq!(reply["recovery"], "unsaved");
        assert!(opens(&cloud, &code) && !opens(&cloud, &old), "{lost:?}");
        // It stays on the screen until the person says that it is saved.
        assert_eq!(view(&a, true)["recovery_code"], code.as_str());
        let reply = here(&cloud, &mut a, json!({"op": "recovery_saved"})).await;
        assert_eq!(reply["recovery"], "saved");
        assert!(reply.get("recovery_code").is_none());
    }
    // Without the button: the next contact finishes it and shows the code.
    let (cloud, mut a, old) = first().await;
    let between = Between::once(&cloud, "seal", Lost::Answer);
    assert_eq!(
        refused(new_recovery(&between, &mut a, &me("desk"), at(1)).await),
        PENDING
    );
    assert_eq!(a.code, old);
    look(&cloud, &mut a).await;
    assert!(a.code != old && opens(&cloud, &a.code));
    // Another device made a code meanwhile: this one's is not the account's, and is not shown.
    let (cloud, mut a, _) = first().await;
    let mut b = joined(&cloud, &mut a, "laptop").await;
    let between = Between::once(&cloud, "seal", Lost::Request);
    assert_eq!(
        refused(new_recovery(&between, &mut a, &me("desk"), at(1)).await),
        PENDING
    );
    let dead = a.owed.as_ref().unwrap().code.clone();
    new_recovery(&cloud, &mut b, &me("laptop"), at(2))
        .await
        .unwrap();
    assert_eq!(
        round(&cloud, &mut a, &me("desk"), at(30)).await,
        Err(SAME_MOMENT.to_owned())
    );
    assert!(a.owed.is_none() && a.code != dead);
    assert!(opens(&cloud, &b.code) && !opens(&cloud, &dead));
    // Saying "saved" when its answer is lost is finished by saying it again.
    let (cloud, mut a, _) = first().await;
    let between = Between::once(&cloud, "put_roster", Lost::Answer);
    let reply = here(&between, &mut a, json!({"op": "recovery_saved"})).await;
    assert_eq!(reply["message"], UNREACHED);
    assert!(!a.code.is_empty());
    let reply = here(&between, &mut a, json!({"op": "recovery_saved"})).await;
    assert_eq!(reply["recovery"], "saved");
    assert!(a.code.is_empty());
}

#[tokio::test]
async fn a_recovery_code_that_another_device_replaced_is_no_longer_shown() {
    let (cloud, mut a, old) = first().await;
    let mut b = joined(&cloud, &mut a, "laptop").await;
    // The first computer still shows the code it made: nobody said yet that it is saved. Looking
    // at the account changes nothing of that.
    round(&cloud, &mut a, &me("desk"), at(20)).await.unwrap();
    assert_eq!(view(&a, true)["recovery_code"], old.as_str());
    // The laptop makes a new one. Only that opens Jake from now on.
    new_recovery(&cloud, &mut b, &me("laptop"), at(21))
        .await
        .unwrap();
    assert!(opens(&cloud, &b.code) && !opens(&cloud, &old));
    round(&cloud, &mut a, &me("desk"), at(30)).await.unwrap();
    // Shown on, the dead one would be written down, and "I saved it" would say so of the new one.
    assert!(view(&a, true).get("recovery_code").is_none());
    assert_eq!(view(&a, true)["recovery"], "unsaved");
    // The laptop keeps showing its own.
    round(&cloud, &mut b, &me("laptop"), at(40)).await.unwrap();
    assert_eq!(view(&b, true)["recovery_code"], b.code.as_str());
    assert!(!b.code.is_empty());
}

#[tokio::test]
async fn a_device_that_came_back_with_the_code_lists_itself_at_its_next_contact() {
    for lost in [Lost::Request, Lost::Answer] {
        let (cloud, mut a, code) = first().await;
        let mut new = device();
        let between = Between::once(&cloud, "seal", lost);
        recover(&between, &mut new, &me("new"), &code, at(60))
            .await
            .unwrap();
        // It reads Jake from here on, and says that one step is still open.
        assert!(holds(&new) && new.unlisted, "{lost:?}");
        assert_eq!(view(&new, true)["pending"], PENDING);
        assert_eq!(view(&new, true)["state"], "ready");
        if lost == Lost::Request {
            // Another device writes the list meanwhile. A list without this device is no removal
            // while it still owes its own line.
            joined(&cloud, &mut a, "third").await;
        }
        round(&cloud, &mut new, &me("new"), at(90))
            .await
            .expect("round");
        assert!(holds(&new) && !new.unlisted && new.stopped.is_none());
        assert!(view(&new, true)["pending"].is_null());
        look_at(&cloud, &mut a, 91).await;
        assert!(names_of(&a).contains(&"new"), "{lost:?}");
        let world = cloud.world();
        let mine = world.keys.iter().filter(|it| it.recipient == new.id);
        assert_eq!(mine.count(), 1, "sealed twice");
    }
    // The listing itself lost: nothing began, and typing the code again does all of it.
    for lost in [Lost::Request, Lost::Answer] {
        let (cloud, _a, code) = first().await;
        let mut new = device();
        let between = Between::once(&cloud, "list", lost);
        let said = recover(&between, &mut new, &me("new"), &code, at(60)).await;
        assert_eq!(refused(said), UNREACHED);
        assert!(!holds(&new));
        recover(&between, &mut new, &me("new"), &code, at(61))
            .await
            .unwrap();
        assert!(holds(&new) && !new.unlisted);
        assert_eq!(names_of(&new), ["desk", "new"]);
    }
}

#[tokio::test]
async fn a_device_that_removes_itself_forgets_every_key_at_once() {
    for lost in [Lost::Request, Lost::Answer] {
        let (cloud, mut a, _) = first().await;
        let mut b = joined(&cloud, &mut a, "laptop").await;
        look(&cloud, &mut a).await;
        let (was, private) = (b.id.clone(), b.private.clone());
        let between = Between::once(&cloud, "remove", lost);
        assert_eq!(refused(removes(&between, &mut b, &was).await), PENDING);
        // Whatever the account answered: no key of Jake's, and its own key is gone too.
        assert!(ring(&b).is_none() && b.keys.is_empty(), "{lost:?}");
        assert!(b.id != was && b.private != private);
        assert!(b.owed.as_ref().is_some_and(|it| it.then.is_none()));
        assert_eq!(view(&b, true)["pending"], PENDING);
        assert!(view(&b, true).get("recovery_code").is_none());
        // At its next contact it finishes what it owes, without any key.
        look_at(&cloud, &mut b, 60).await;
        assert!(b.owed.is_none() && !cloud.world().listed(&was));
        assert!(opens(&cloud, &b.code), "{lost:?}");
        look(&cloud, &mut a).await;
        assert_eq!((generation(&a), names_of(&a)), (2, vec!["desk"]));
    }
    // Another device removed one first. This one cannot finish, has no key to try again with,
    // and says who can.
    let (cloud, mut a, _) = first().await;
    let mut b = joined(&cloud, &mut a, "laptop").await;
    let c = joined(&cloud, &mut a, "old").await;
    look(&cloud, &mut b).await;
    let was = b.id.clone();
    let between = Between::once(&cloud, "remove", Lost::Request);
    assert_eq!(refused(removes(&between, &mut b, &was).await), PENDING);
    removes(&cloud, &mut a, &c.id).await.unwrap();
    assert_eq!(
        round(&cloud, &mut b, &me("laptop"), at(60)).await,
        Err(LEFT.to_owned())
    );
    assert!(b.owed.is_none() && ring(&b).is_none() && b.code.is_empty());
    // It is still on the list, under a key nobody has any more, until a device that reads Jake
    // removes it.
    assert_eq!(names_of(&a), ["desk", "laptop"]);
    removes(&cloud, &mut a, &was).await.unwrap();
    assert_eq!((generation(&a), names_of(&a)), (3, vec!["desk"]));

    // The last device, with its answer lost either way.
    for lost in [Lost::Request, Lost::Answer] {
        let (cloud, mut a, code) = first().await;
        let was = a.id.clone();
        let between = Between::once(&cloud, "put_roster", lost);
        assert_eq!(refused(removes(&between, &mut a, &was).await), PENDING);
        assert!(ring(&a).is_none() && a.id != was);
        look_at(&cloud, &mut a, 60).await;
        assert!(a.owed.is_none() && cloud.world().devices.is_empty());
        let mut new = device();
        recover(&cloud, &mut new, &me("new"), &code, at(61))
            .await
            .unwrap();
        assert_eq!(names_of(&new), ["new"]);
    }
}

#[tokio::test]
async fn a_code_is_shown_only_once_the_account_lists_the_device() {
    for lost in [Lost::Request, Lost::Answer] {
        let (cloud, _a, _) = first().await;
        let mut b = device();
        let between = Between::once(&cloud, "list", lost);
        let reply = here(&between, &mut b, json!({"op": "join"})).await;
        assert_eq!(reply["message"], UNREACHED, "{lost:?}");
        assert!(b.join.is_none() && view(&b, true).get("code").is_none());
        let reply = here(&between, &mut b, json!({"op": "join"})).await;
        assert!(reply["code"].is_string() && cloud.world().listed(&b.id));
    }
    // Stopping to wait forgets the code here. The row is the account's to clear away.
    let (cloud, _a, _) = first().await;
    let mut b = device();
    here(&cloud, &mut b, json!({"op": "join"})).await;
    let reply = here(&cloud, &mut b, json!({"op": "cancel"})).await;
    assert_eq!(reply["state"], "none");
    assert!(b.join.is_none() && cloud.world().listed(&b.id));
}

#[tokio::test]
async fn a_device_that_is_a_step_behind_follows_and_tries_again_by_itself() {
    // The account says once that this device is behind, because the key moved on or because
    // another device wrote the list first: the second try is its own, and the person sees one
    // yes.
    for behind in [Lost::Unproven, Lost::Version] {
        let (cloud, mut a, _) = first().await;
        let mut n = device();
        let code = begin(&cloud, &mut n, &me("laptop"), at(0)).await.unwrap();
        let between = Between::once(&cloud, "seal", behind);
        let reply = here(&between, &mut a, json!({"op": "approve", "code": code})).await;
        assert_eq!(reply["approved"], "laptop", "{behind:?}");
    }

    // For real: the desk removes a device while the laptop lets one in. The laptop's call
    // arrives with the proof of the key that just ended.
    let (cloud, mut a, _) = first().await;
    let mut b = joined(&cloud, &mut a, "laptop").await;
    let old = joined(&cloud, &mut a, "old").await;
    look(&cloud, &mut b).await;
    let mut n = device();
    let code = begin(&cloud, &mut n, &me("new"), at(0)).await.unwrap();
    let between = Between::late(&cloud, "seal", &a, &old.id);
    let yes = json!({"op": "approve", "code": code});
    let reply = here(&between, &mut b, yes.clone()).await;
    // It followed to the next key by itself. The removal cleared away every row that waited, so
    // the new device is not there to be let in right now.
    assert_eq!(generation(&b), 2);
    assert_eq!(reply["message"], NO_WAITING);
    assert!(sealed_for(&cloud, 1).iter().all(|it| *it != n.id));
    // The new device lists itself again with the code it shows, and the same code lets it in.
    round(&cloud, &mut n, &me("new"), at(41)).await.unwrap();
    assert!(cloud.world().listed(&n.id) && n.join.is_some());
    let reply = here(&cloud, &mut b, yes).await;
    assert_eq!(reply["approved"], "new");
    round(&cloud, &mut n, &me("new"), at(42)).await.unwrap();
    assert!(holds(&n) && generation(&n) == 2);

    // A removal is not tried again by itself: what the person confirmed is no longer what is
    // there, so they are asked again.
    let (cloud, mut a, _) = first().await;
    let mut b = joined(&cloud, &mut a, "laptop").await;
    let c = joined(&cloud, &mut a, "one").await;
    let d = joined(&cloud, &mut a, "two").await;
    look(&cloud, &mut b).await;
    let between = Between::late(&cloud, "remove", &a, &c.id);
    let gone = json!({"op": "remove", "device": d.id, "keep": keep_json(&b, &[&d.id])});
    let reply = here(&between, &mut b, gone).await;
    assert_eq!(reply["again"], SAME_MOMENT);
    assert!(reply.get("removed").is_none() && b.owed.is_none());
    let stays = reply["confirm"]["staying"].as_array().unwrap();
    assert_eq!(
        stays.len(),
        2,
        "the device the other one removed is still shown"
    );
    assert!(cloud.world().listed(&d.id));
    let gone = json!({"op": "remove", "device": d.id, "keep": keep_json(&b, &[&d.id])});
    let reply = here(&cloud, &mut b, gone).await;
    assert_eq!(reply["removed"], d.id.as_str());
    assert_eq!((generation(&b), names_of(&b)), (3, vec!["desk", "laptop"]));
}

/// The proofs of the review of 2026-12-25, turned around: each passes only with its fix.
#[path = "devices_review_tests.rs"]
mod review;

#[path = "devices_lost_tests.rs"]
mod lost;

#[test]
fn a_device_that_shows_a_code_looks_every_few_seconds_until_the_code_runs_out() {
    let now = Utc::now();
    let mut state = State {
        join: Some(Join {
            code: "code".into(),
            until: now + chrono::Duration::minutes(10),
            wrong: false,
        }),
        ..State::default()
    };
    assert_eq!(next_look(&state, now), SHOWN);
    let later = now + chrono::Duration::minutes(11);
    assert_eq!(next_look(&state, later), ROUND);
    state.join = None;
    assert_eq!(next_look(&state, now), SELDOM);
}

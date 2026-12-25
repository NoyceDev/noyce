//! Jake's devices against an account that follows the rules of the migrations, and one that does
//! not: every test that tampers reaches into the account and changes what it answers.

use super::*;
use std::sync::MutexGuard;

const OWNER: &str = "0f0e0d0c-0b0a-4908-8706-050403020100";

/// What the account holds.
#[derive(Debug, Clone, Default)]
struct World {
    account: Option<AccountRow>,
    devices: Vec<DeviceRow>,
    keys: Vec<KeyRow>,
    /// The key generations items are sealed with.
    items: Vec<i64>,
    /// The time the account writes on a row.
    now: String,
}

#[derive(Default)]
struct Fake(StdMutex<World>);

impl Fake {
    fn world(&self) -> MutexGuard<'_, World> {
        self.0.lock().expect("world")
    }
}

fn no(word: &str) -> CloudError {
    CloudError::Refused(word.to_owned())
}

impl World {
    fn account(&mut self) -> Result<&mut AccountRow, CloudError> {
        self.account.as_mut().ok_or(CloudError::NotSetUp)
    }

    fn listed(&self, id: &str) -> bool {
        self.devices.iter().any(|it| it.id == id)
    }

    /// `noyce_jake_put_keys`.
    fn put_keys(
        &mut self,
        sender: &str,
        generation: i64,
        start: bool,
        sealed: &BTreeMap<String, Vec<u8>>,
    ) -> Result<(), CloudError> {
        let current = self.account()?.generation;
        if !self.listed(sender) {
            return Err(no("unknown_device"));
        }
        let fits = if start {
            generation == current + 1
        } else {
            (1..=current).contains(&generation)
        };
        if !fits {
            return Err(no("old_generation"));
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
        for (to, bytes) in sealed {
            self.keys
                .retain(|it| it.generation != generation || &it.recipient != to);
            self.keys.push(KeyRow {
                generation,
                recipient: to.clone(),
                sender: (to != RECOVERY).then(|| sender.to_owned()),
                sealed: bytes.clone(),
            });
        }
        if start {
            self.account()?.generation = generation;
        }
        Ok(())
    }

    fn unlist(&mut self, id: &str) {
        self.devices.retain(|it| it.id != id);
        self.keys.retain(|it| it.recipient != id);
    }

    /// `noyce_jake_remove`, without taking back what it did before it refused.
    fn remove(
        &mut self,
        sender: &str,
        device: &str,
        generation: i64,
        sealed: &BTreeMap<String, Vec<u8>>,
        older: &BTreeMap<i64, Vec<u8>>,
        roster: &RosterRow,
    ) -> Result<(), CloudError> {
        let current = self.account()?.generation;
        if !self.listed(device) {
            return Err(no("unknown_device"));
        }
        if sealed.contains_key(device) {
            return Err(no("sealed_for_removed"));
        }
        self.check_roster(roster.version - 1, roster, generation)?;
        if older.keys().any(|it| !(1..=current).contains(it)) {
            return Err(no("old_generation"));
        }
        for (generation, bytes) in older {
            let copy = BTreeMap::from([(RECOVERY.to_owned(), bytes.clone())]);
            self.put_keys(sender, *generation, false, &copy)?;
        }
        self.put_keys(sender, generation, true, sealed)?;
        self.unlist(device);
        let account = self.account()?;
        account.farewell = account.roster.replace(roster.clone());
        Ok(())
    }

    fn check_roster(
        &mut self,
        previous: i64,
        row: &RosterRow,
        generation: i64,
    ) -> Result<(), CloudError> {
        let account = self.account()?;
        let (version, format) = account
            .roster
            .as_ref()
            .map_or((0, 0), |it| (it.version, it.format));
        if version != previous {
            return Err(no("wrong_version"));
        }
        if generation != row.generation {
            return Err(no("old_generation"));
        }
        if row.format < 1 || format > row.format {
            return Err(no("newer_format"));
        }
        Ok(())
    }
}

impl Cloud for Fake {
    async fn account(&self) -> Result<Option<AccountRow>, CloudError> {
        Ok(self.world().account.clone())
    }

    async fn devices(&self) -> Result<Vec<DeviceRow>, CloudError> {
        Ok(self.world().devices.clone())
    }

    async fn list(&self, row: &DeviceRow) -> Result<(), CloudError> {
        let mut world = self.world();
        if world.listed(&row.id) {
            return Err(no("23505"));
        }
        let created_at = world.now.clone();
        world.devices.push(DeviceRow {
            created_at,
            ..row.clone()
        });
        world.account.get_or_insert(AccountRow {
            generation: 0,
            roster: None,
            farewell: None,
        });
        Ok(())
    }

    async fn unlist(&self, id: &str) -> Result<(), CloudError> {
        self.world().unlist(id);
        Ok(())
    }

    async fn answer(
        &self,
        id: &str,
        answer: &str,
        by: &str,
        generation: i64,
    ) -> Result<(), CloudError> {
        for row in self.world().devices.iter_mut().filter(|it| it.id == id) {
            row.answer = Some(answer.to_owned());
            row.answered_by = Some(by.to_owned());
            row.answered_generation = Some(generation);
        }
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

    async fn put_keys(
        &self,
        sender: &str,
        generation: i64,
        start: bool,
        sealed: &BTreeMap<String, Vec<u8>>,
    ) -> Result<(), CloudError> {
        self.world().put_keys(sender, generation, start, sealed)
    }

    async fn put_roster(&self, previous: i64, row: &RosterRow) -> Result<(), CloudError> {
        let mut world = self.world();
        let generation = world.account()?.generation;
        world.check_roster(previous, row, generation)?;
        world.account()?.roster = Some(row.clone());
        Ok(())
    }

    async fn remove(
        &self,
        sender: &str,
        device: &str,
        generation: i64,
        sealed: &BTreeMap<String, Vec<u8>>,
        older: &BTreeMap<i64, Vec<u8>>,
        roster: &RosterRow,
    ) -> Result<(), CloudError> {
        let mut world = self.world();
        // One step: on a refusal the account is as it was.
        let before = world.clone();
        let done = world.remove(sender, device, generation, sealed, older, roster);
        if done.is_err() {
            *world = before;
        }
        done
    }

    async fn start_over(&self) -> Result<(), CloudError> {
        let mut world = self.world();
        let generation = world.account()?.generation + 1;
        *world = World {
            account: Some(AccountRow {
                generation,
                roster: None,
                farewell: None,
            }),
            now: world.now.clone(),
            ..World::default()
        };
        Ok(())
    }

    async fn stale_items(&self, generation: i64) -> Result<bool, CloudError> {
        Ok(self.world().items.iter().any(|it| *it < generation))
    }
}

fn id(number: u8) -> String {
    format!("{number:02x}").repeat(16)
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

/// A device that is signed in and has nothing of Jake's.
fn device(number: u8) -> State {
    let mut state = State::default();
    identify(&mut state, OWNER, &id(number)).expect("device");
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

/// Who a generation's key is sealed for in the account.
fn sealed_for(cloud: &Fake, generation: i64) -> Vec<String> {
    let world = cloud.world();
    let rows = world.keys.iter().filter(|it| it.generation == generation);
    let mut all: Vec<String> = rows.map(|it| it.recipient.clone()).collect();
    all.sort();
    all
}

/// An account with a first device, and its recovery code.
async fn first() -> (Fake, State, String) {
    let cloud = Fake::default();
    cloud.world().now = at(0).to_rfc3339();
    let mut a = device(1);
    let code = set_up(&cloud, &mut a, &me("desk")).await.expect("set up");
    (cloud, a, code)
}

/// A new device that `approver` lets in with its code.
async fn joined(cloud: &Fake, approver: &mut State, number: u8, name: &str) -> State {
    let mut new = device(number);
    let code = begin(cloud, &mut new, &me(name), at(0))
        .await
        .expect("code");
    round(cloud, approver, &me("approver"), at(1))
        .await
        .expect("round");
    approve(cloud, approver, &code, at(1))
        .await
        .expect("approve");
    round(cloud, &mut new, &me(name), at(2))
        .await
        .expect("round");
    assert!(holds(&new), "{name} did not get the key");
    new
}

async fn look(cloud: &Fake, state: &mut State) {
    round(cloud, state, &me("again"), at(30))
        .await
        .expect("round");
}

#[tokio::test]
async fn a_new_device_is_let_in_with_its_code_and_learns_the_others() {
    let (cloud, mut a, _) = first().await;
    assert!(holds(&a));
    assert_eq!((generation(&a), names_of(&a)), (1, vec!["desk"]));
    assert_eq!(sealed_for(&cloud, 1), [id(1), RECOVERY.to_owned()]);

    let mut b = device(2);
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
    let (_, found, _) = find(&cloud, &a, &typed, at(5)).await.unwrap();
    assert_eq!((found.name.as_str(), found.id), ("flex-pilot-vcn", id(2)));
    // Looking seals nothing. The yes does.
    assert_eq!(sealed_for(&cloud, 1), [id(1), RECOVERY.to_owned()]);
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
    let c = joined(&cloud, &mut b, 3, "phone").await;
    assert_eq!(names_of(&c), ["desk", "flex-pilot-vcn", "phone"]);
    look(&cloud, &mut a).await;
    assert_eq!(names_of(&a), ["desk", "flex-pilot-vcn", "phone"]);
    assert_eq!(a.trouble, "");
}

#[tokio::test]
async fn a_wrong_code_finds_no_device_and_seals_nothing() {
    let (cloud, mut a, _) = first().await;
    let mut b = device(2);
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
    let mut c = device(3);
    assert_eq!(refused(approve(&cloud, &mut c, &code, at(1)).await), NO_KEY);

    assert_eq!(sealed_for(&cloud, 1), [id(1), RECOVERY.to_owned()]);
    assert_eq!(names_of(&a), ["desk"]);
    round(&cloud, &mut b, &me("laptop"), at(2)).await.unwrap();
    assert!(!holds(&b));
}

#[tokio::test]
async fn a_code_lets_one_device_in_once() {
    let (cloud, mut a, _) = first().await;
    let mut b = device(2);
    let code = begin(&cloud, &mut b, &me("laptop"), at(0)).await.unwrap();
    let waiting = cloud.world().devices[1].clone();
    approve(&cloud, &mut a, &code, at(1)).await.unwrap();
    round(&cloud, &mut b, &me("laptop"), at(2)).await.unwrap();
    // The new device has used its code up.
    assert!(holds(&b) && b.join.is_none());

    // Typed again, it lets nobody else in.
    assert_eq!(
        refused(approve(&cloud, &mut a, &code, at(3)).await),
        ALREADY_IN
    );
    // Somebody who is signed in copies the tag onto a device of their own, and hides the real one.
    let thief = device(9);
    {
        let mut world = cloud.world();
        world.devices.retain(|it| it.id != id(2));
        world.devices.push(DeviceRow {
            id: id(9),
            public_key: key_of(&thief),
            name: "laptop".to_owned(),
            ..waiting.clone()
        });
    }
    assert_eq!(
        refused(approve(&cloud, &mut a, &code, at(3)).await),
        NO_WAITING
    );
    // The same row put back with the thief's key in it.
    cloud.world().devices[1] = DeviceRow {
        public_key: key_of(&thief),
        ..waiting
    };
    assert_eq!(
        refused(approve(&cloud, &mut a, &code, at(3)).await),
        NO_WAITING
    );
    assert!(sealed_for(&cloud, 1).iter().all(|it| *it != id(9)));
    assert_eq!(names_of(&a), ["desk", "laptop"]);
}

#[tokio::test]
async fn a_code_holds_ten_minutes_and_not_a_second_longer() {
    let (cloud, mut a, _) = first().await;
    let mut b = device(2);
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
    round(&cloud, &mut b, &me("laptop"), at(601)).await.unwrap();
    assert!(!holds(&b));
    assert_eq!((b.join.clone(), b.via.clone()), (None, None));
    assert_eq!(b.trouble, RAN_OUT_HERE);
    // Its row went, and the keys sealed for it with it.
    assert!(!cloud.world().listed(&id(2)));
    assert_eq!(sealed_for(&cloud, 1), [id(1), RECOVERY.to_owned()]);
    round(&cloud, &mut b, &me("laptop"), at(700)).await.unwrap();
    assert!(!holds(&b));

    // A new code is a new key of its own: the next try is let in like any other.
    let code = begin(&cloud, &mut b, &me("laptop"), at(800)).await.unwrap();
    cloud.world().devices[1].created_at = at(800).to_rfc3339();
    approve(&cloud, &mut a, &code, at(801)).await.unwrap();
    round(&cloud, &mut b, &me("laptop"), at(802)).await.unwrap();
    assert!(holds(&b));
    assert_eq!(names_of(&a), ["desk", "laptop"]);
}

#[tokio::test]
async fn a_swapped_key_gets_nothing_on_either_side() {
    let (cloud, mut a, _) = first().await;
    let mut b = device(2);
    let code = begin(&cloud, &mut b, &me("laptop"), at(0)).await.unwrap();
    let (real_a, real_b, evil) = (key_of(&a), key_of(&b), key_of(&device(9)));

    // The account gives the device that has Jake another key for the new one.
    cloud.world().devices[1].public_key = evil.clone();
    assert_eq!(
        refused(approve(&cloud, &mut a, &code, at(1)).await),
        NO_WAITING
    );
    // Or it swaps the key between the look and the yes.
    cloud.world().devices[1].public_key = real_b.clone();
    assert!(find(&cloud, &a, &code, at(1)).await.is_ok());
    cloud.world().devices[1].public_key = evil.clone();
    assert_eq!(
        refused(approve(&cloud, &mut a, &code, at(1)).await),
        NO_WAITING
    );
    assert_eq!(sealed_for(&cloud, 1), [id(1), RECOVERY.to_owned()]);

    // Let in for real, and the account gives the new device another key for the one that let it in.
    cloud.world().devices[1].public_key = real_b;
    approve(&cloud, &mut a, &code, at(2)).await.unwrap();
    cloud.world().devices[0].public_key = evil;
    round(&cloud, &mut b, &me("laptop"), at(3)).await.unwrap();
    assert!(!holds(&b) && b.via.is_none());
    assert!(b.join.as_ref().unwrap().wrong);
    assert_eq!(view(&b, true)["wrong"], WRONG_ANSWER);
    // With the real key back it goes on: the code was not used up by a wrong answer.
    cloud.world().devices[0].public_key = real_a;
    round(&cloud, &mut b, &me("laptop"), at(4)).await.unwrap();
    assert!(holds(&b));
}

#[tokio::test]
async fn an_answer_from_before_is_worth_nothing() {
    let (cloud, mut a, _) = first().await;
    let mut b = device(2);
    let code = begin(&cloud, &mut b, &me("laptop"), at(0)).await.unwrap();
    approve(&cloud, &mut a, &code, at(1)).await.unwrap();
    let before = cloud.world().devices[1].clone();
    let old = (before.answer.clone(), before.answered_by.clone());
    assert!(old.0.is_some());

    // It asks again, with a new code. The account plays the old answer back.
    let again = begin(&cloud, &mut b, &me("laptop"), at(10)).await.unwrap();
    assert_ne!(again, code);
    {
        let row = &mut cloud.world().devices[1];
        (row.answer, row.answered_by) = old;
        row.answered_generation = Some(1);
    }
    round(&cloud, &mut b, &me("laptop"), at(11)).await.unwrap();
    assert!(!holds(&b) && b.join.as_ref().unwrap().wrong);
    // The whole row from before, with the key it had then.
    let now = std::mem::replace(&mut cloud.world().devices[1], before);
    round(&cloud, &mut b, &me("laptop"), at(12)).await.unwrap();
    assert!(!holds(&b) && b.via.is_none());

    // The real answer, with another generation written beside it.
    cloud.world().devices[1] = now;
    cloud.world().devices[1].answer = None;
    approve(&cloud, &mut a, &again, at(13)).await.unwrap();
    cloud.world().devices[1].answered_generation = Some(2);
    round(&cloud, &mut b, &me("laptop"), at(14)).await.unwrap();
    assert!(!holds(&b) && b.via.is_none());
    // Or said to come from another device.
    cloud.world().devices[1].answered_generation = Some(1);
    cloud.world().devices[1].answered_by = Some(id(2));
    round(&cloud, &mut b, &me("laptop"), at(15)).await.unwrap();
    assert!(!holds(&b) && b.via.is_none());
    // As it was written, it is taken.
    cloud.world().devices[1].answered_by = Some(id(1));
    round(&cloud, &mut b, &me("laptop"), at(16)).await.unwrap();
    assert!(holds(&b));
}

#[tokio::test]
async fn a_device_the_account_makes_up_is_no_device_of_jakes() {
    let (cloud, mut a, _) = first().await;
    let mut b = joined(&cloud, &mut a, 2, "laptop").await;
    // A device that is only signed in, listed under a name the person knows.
    let ghost = device(9);
    cloud.world().devices.push(DeviceRow {
        id: id(9),
        kind: "computer".to_owned(),
        name: "desk".to_owned(),
        public_key: key_of(&ghost),
        ..DeviceRow::default()
    });
    look(&cloud, &mut a).await;
    look(&cloud, &mut b).await;
    assert_eq!(names_of(&a), ["desk", "laptop"]);
    assert_eq!(view(&a, true)["devices"].as_array().unwrap().len(), 2);

    // It says a newer key began and seals one of its own for the others.
    let fake = ring(&a).unwrap().newest().later(2, [9; 32]).unwrap();
    let ghost_own = own(&ghost).unwrap();
    let sealed = ghost_own
        .device
        .seal_key(&fake, &own(&a).unwrap().me, [1; 16])
        .unwrap();
    cloud
        .world()
        .put_keys(&id(9), 2, true, &BTreeMap::from([(id(1), sealed.sealed)]))
        .unwrap();
    look(&cloud, &mut a).await;
    assert!(holds(&a));
    assert_eq!((generation(&a), a.trouble.as_str()), (1, STALLED));

    // The next key is sealed for the devices on the list, and for nobody the account adds.
    let code = remove(&cloud, &mut a, &id(2)).await.unwrap();
    assert!(code.is_some());
    assert_eq!(generation(&a), 3);
    assert_eq!(sealed_for(&cloud, 3), [id(1), RECOVERY.to_owned()]);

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
    let mut b = joined(&cloud, &mut a, 2, "laptop").await;
    cloud.world().devices.retain(|it| it.id != id(2));
    look(&cloud, &mut b).await;
    assert!(holds(&b) && cloud.world().listed(&id(2)));
    // And with another key written on its row, it writes its own back.
    cloud.world().devices[1].public_key = key_of(&device(9));
    look(&cloud, &mut b).await;
    assert_eq!(cloud.world().devices[1].public_key, key_of(&b));
    assert_eq!(names_of(&a), ["desk", "laptop"]);
}

#[tokio::test]
async fn an_older_list_is_refused_and_so_is_another_one_with_its_version() {
    let (cloud, mut a, _) = first().await;
    let first_list = cloud.world().account().unwrap().roster.clone();
    let alone = a.clone();
    let mut b = joined(&cloud, &mut a, 2, "laptop").await;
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
    let mut other = alone.members.clone();
    other.floor = 1;
    let other = other
        .with(Member {
            id: id(7),
            kind: "phone".to_owned(),
            name: "somebody".to_owned(),
            key: key_of(&device(7)),
        })
        .unwrap();
    let (forked, _) = seal_roster(&alone, &ring(&alone).unwrap(), &other).unwrap();
    assert_eq!(Some(forked.version), real.as_ref().map(|it| it.version));
    cloud.world().account().unwrap().roster = Some(forked);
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
    let mut b = joined(&cloud, &mut a, 2, "laptop").await;
    let c = joined(&cloud, &mut a, 3, "old").await;
    look(&cloud, &mut b).await;
    let before = cloud.world().clone();
    remove(&cloud, &mut a, &id(3)).await.unwrap();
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
    // A newer one that nobody sent a key for: it keeps the key it has and says so.
    cloud.world().account().unwrap().generation = 9;
    look(&cloud, &mut b).await;
    assert_eq!((b.trouble.as_str(), generation(&b)), (STALLED, 2));
    assert!(holds(&b));

    // The list under the key from before the removal, in a newer version: what the removed
    // device can still write when the account lets it.
    *cloud.world() = after.clone();
    let mut old = c.clone();
    old.roster = a.roster.clone();
    let (stale, _) = seal_roster(&old, &ring(&c).unwrap(), &c.members).unwrap();
    assert_eq!(
        (stale.generation, stale.version),
        (1, a.roster.as_ref().unwrap().version + 1)
    );
    // The account refuses it by its rules.
    assert_eq!(
        cloud.put_roster(stale.version - 1, &stale).await,
        Err(no("old_generation"))
    );
    cloud.world().account().unwrap().roster = Some(stale);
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
    let mut b = joined(&cloud, &mut a, 2, "laptop").await;
    let mut c = joined(&cloud, &mut a, 3, "lost phone").await;
    look(&cloud, &mut a).await;
    look(&cloud, &mut b).await;
    // What the removed device has if it never listens again.
    let kept = c.clone();

    let code = remove(&cloud, &mut a, &id(3)).await.unwrap().unwrap();
    // The next key is for those who stay, and the device is gone from the account.
    assert_eq!(generation(&a), 2);
    assert_eq!(sealed_for(&cloud, 2), [id(1), id(2), RECOVERY.to_owned()]);
    assert!(!cloud.world().listed(&id(3)));
    assert_eq!(names_of(&a), ["desk", "laptop"]);
    // The recovery code changed, and the person has not saved the new one yet.
    assert_ne!(code, first_code);
    assert_eq!(view(&a, true)["recovery"], "unsaved");
    look(&cloud, &mut b).await;
    assert_eq!((generation(&b), names_of(&b)), (2, vec!["desk", "laptop"]));

    // The removed device hears of it from a device it trusts and deletes Jake's keys.
    look(&cloud, &mut c).await;
    assert_eq!(c.stopped, Some(Stopped::Removed));
    assert!(ring(&c).is_none() && c.keys.is_empty() && !holds(&c));
    assert_eq!(view(&c, true)["state"], "removed");

    // One that keeps them cannot open the new key: there is none for it.
    assert!(cloud.world().keys.iter().all(|it| it.recipient != id(3)));
    let (kept_ring, kept_own) = (ring(&kept).unwrap(), own(&kept).unwrap());
    let (item, _) = ring(&a)
        .unwrap()
        .write_item(OWNER, "memory", None, 1, [3; 16], Some(b"new"))
        .unwrap();
    assert_eq!(
        kept_ring.read_item(OWNER, &item, None, 1),
        Err(VaultError::OtherGeneration(2))
    );
    // It is not let back in by listing itself.
    cloud.world().devices.push(DeviceRow {
        id: id(3),
        kind: "computer".to_owned(),
        name: "lost phone".to_owned(),
        public_key: kept_own.me.key(),
        ..DeviceRow::default()
    });
    // It cannot let anybody in or start a key: the others take nothing from it.
    let next = kept_ring.newest().later(3, [9; 32]).unwrap();
    let mut sealed = BTreeMap::new();
    for to in [&a, &b] {
        let one = kept_own
            .device
            .seal_key(&next, &own(to).unwrap().me, [2; 16])
            .unwrap();
        sealed.insert(to.id.clone(), one.sealed);
    }
    cloud.world().put_keys(&id(3), 3, true, &sealed).unwrap();
    for state in [&mut a, &mut b] {
        look(&cloud, state).await;
        assert_eq!((generation(state), state.trouble.as_str()), (2, STALLED));
        assert_eq!(names_of(state), ["desk", "laptop"]);
    }
    // And a second key for the generation they have is refused, whoever it is said to be from.
    let twin = kept_ring.newest().later(2, [8; 32]).unwrap();
    let mut ring_b = ring(&b).unwrap();
    assert_eq!(ring_b.add(twin), Err(VaultError::Rollback));

    // The key after that is again for those on the list only.
    remove(&cloud, &mut a, &id(2)).await.unwrap();
    assert_eq!(generation(&a), 4);
    assert_eq!(sealed_for(&cloud, 4), [id(1), RECOVERY.to_owned()]);
}

#[tokio::test]
async fn a_device_that_was_off_follows_a_key_from_one_it_had_not_heard_of() {
    let (cloud, mut a, _) = first().await;
    let mut b = joined(&cloud, &mut a, 2, "laptop").await;
    let mut c = joined(&cloud, &mut a, 3, "old").await;
    look(&cloud, &mut b).await;
    // The laptop is off. A new computer is let in, and that one removes the old one.
    let mut d = joined(&cloud, &mut a, 4, "new").await;
    remove(&cloud, &mut d, &id(3)).await.unwrap();
    assert_eq!(names_of(&b), ["desk", "laptop", "old"]);

    // The last list under the key the laptop has names the new computer, so it takes its key.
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
async fn a_device_that_cannot_follow_keeps_its_keys_and_says_so() {
    let (cloud, mut a, _) = first().await;
    let mut b = joined(&cloud, &mut a, 2, "laptop").await;
    // The account says the laptop is gone and a key began, and shows nothing a device of the
    // person's wrote about it. That is no reason to delete anything.
    {
        let mut world = cloud.world();
        world.unlist(&id(2));
        let account = world.account().unwrap();
        account.generation = 2;
        account.roster.as_mut().unwrap().generation = 2;
    }
    look(&cloud, &mut b).await;
    assert_eq!(b.stopped, Some(Stopped::Cannot));
    assert!(ring(&b).is_some() && !holds(&b));
    assert_eq!(view(&b, true)["state"], "cannot");
    // It lets nobody in meanwhile.
    assert_eq!(refused(new_recovery(&cloud, &mut b).await), NO_KEY);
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
    let mut b = joined(&cloud, &mut a, 2, "laptop").await;
    look(&cloud, &mut a).await;
    let code = remove(&cloud, &mut b, &id(2)).await.unwrap().unwrap();
    assert!(ring(&b).is_none() && b.stopped.is_none());
    assert!(!cloud.world().listed(&id(2)));
    assert_eq!(sealed_for(&cloud, 2), [id(1), RECOVERY.to_owned()]);
    look(&cloud, &mut a).await;
    assert_eq!((generation(&a), names_of(&a)), (2, vec!["desk"]));
    assert_eq!((a.trouble.as_str(), a.recovery_lost), ("", false));

    // The last device starts no key: nobody is left to seal it for.
    assert_eq!(remove(&cloud, &mut a, &id(1)).await, Ok(None));
    assert!(ring(&a).is_none() && cloud.world().devices.is_empty());
    assert_eq!(cloud.world().account().unwrap().generation, 2);
    // The recovery code that was shown last still opens him, the one before it does not.
    let mut new = device(5);
    assert_eq!(
        refused(recover(&cloud, &mut new, &me("new"), &first_code).await),
        RECOVERY_WRONG
    );
    recover(&cloud, &mut new, &me("new"), &code).await.unwrap();
    assert!(holds(&new));
    assert_eq!((generation(&new), names_of(&new)), (2, vec!["new"]));
    look(&cloud, &mut new).await;
    assert_eq!((new.trouble.as_str(), new.recovery_lost), ("", false));
}

#[tokio::test]
async fn the_recovery_code_gives_the_keys_back_and_takes_no_list_from_before() {
    let (cloud, mut a, first_code) = first().await;
    let mut b = joined(&cloud, &mut a, 2, "laptop").await;
    joined(&cloud, &mut a, 3, "lost").await;
    look(&cloud, &mut b).await;
    let before = cloud.world().clone();
    // An item is still sealed with the first key, so that key stays in use.
    cloud.world().items = vec![1];
    let code = remove(&cloud, &mut a, &id(3)).await.unwrap().unwrap();
    let after = cloud.world().clone();

    let mut new = device(5);
    assert_eq!(
        refused(recover(&cloud, &mut new, &me("new"), "not a code").await),
        MISTYPED
    );
    // The code from before the removal opens nothing any more.
    assert_eq!(
        refused(recover(&cloud, &mut new, &me("new"), &first_code).await),
        RECOVERY_WRONG
    );
    // The account from before the removal, with what the new code opens of the older key. The
    // list there still names the lost device, and this device has nothing to compare it with
    // but the code.
    {
        let mut world = cloud.world();
        *world = before;
        world.keys.retain(|it| it.recipient != RECOVERY);
        let copies = after.keys.iter().filter(|it| it.recipient == RECOVERY);
        world
            .keys
            .extend(copies.filter(|it| it.generation == 1).cloned());
    }
    assert_eq!(
        refused(recover(&cloud, &mut new, &me("new"), &code).await),
        RECOVERY_BEHIND
    );
    assert!(!holds(&new) && !cloud.world().listed(&id(5)));
    // The same with the newest key there, and the list from before.
    *cloud.world() = after.clone();
    cloud.world().account().unwrap().roster = after.account.as_ref().unwrap().farewell.clone();
    assert_eq!(
        refused(recover(&cloud, &mut new, &me("new"), &code).await),
        RECOVERY_BEHIND
    );

    // As it is: the keys come back, the device is on the list and the others stay on it.
    *cloud.world() = after;
    recover(&cloud, &mut new, &me("new"), &code).await.unwrap();
    assert!(holds(&new));
    assert_eq!(
        (generation(&new), names_of(&new)),
        (2, vec!["desk", "laptop", "new"])
    );
    assert_eq!(ring(&new).unwrap().in_use().count(), 2);
    look(&cloud, &mut b).await;
    assert_eq!(names_of(&b), ["desk", "laptop", "new"]);
    // It has the key already: the code is not asked for twice.
    assert_eq!(
        refused(recover(&cloud, &mut new, &me("new"), &code).await),
        HAS_KEY
    );
}

#[tokio::test]
async fn a_recovery_copy_somebody_replaced_is_said_until_a_new_code_is_saved() {
    let (cloud, mut a, old) = first().await;
    assert_eq!(view(&a, true)["recovery"], "unsaved");
    a.unsaved = false;
    look(&cloud, &mut a).await;
    assert_eq!(view(&a, true)["recovery"], "saved");
    // Any device that is signed in can write another copy over it.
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

    let code = new_recovery(&cloud, &mut a).await.unwrap();
    assert_ne!(code, old);
    look(&cloud, &mut a).await;
    assert_eq!(view(&a, true)["recovery"], "unsaved");
    let mut new = device(5);
    assert_eq!(
        refused(recover(&cloud, &mut new, &me("new"), &old).await),
        RECOVERY_WRONG
    );
    recover(&cloud, &mut new, &me("new"), &code).await.unwrap();
    assert!(holds(&new));
}

#[tokio::test]
async fn starting_over_begins_a_new_key_that_nothing_from_before_follows() {
    let (cloud, mut a, old_code) = first().await;
    let mut b = joined(&cloud, &mut a, 2, "laptop").await;
    cloud.world().items = vec![1];
    // Only the exact words start it.
    assert!(confirmed(" Start Over ") && !confirmed("yes") && !confirmed(""));

    let mut new = device(5);
    let code = start_over(&cloud, &mut new, &me("new")).await.unwrap();
    assert!(holds(&new));
    // The key that was current is given up: no number is used twice.
    assert_eq!((generation(&new), names_of(&new)), (3, vec!["new"]));
    assert!(cloud.world().items.is_empty());
    assert_eq!(cloud.world().devices.len(), 1);
    assert_eq!(sealed_for(&cloud, 3), [id(5), RECOVERY.to_owned()]);
    assert!(sealed_for(&cloud, 1).is_empty());

    // The devices from before cannot go on. They keep what they have until the person decides.
    for state in [&mut a, &mut b] {
        look(&cloud, state).await;
        assert_eq!(state.stopped, Some(Stopped::Cannot));
        assert!(ring(state).is_some() && !holds(state));
    }
    // The old recovery code opens nothing, the new one does.
    let mut other = device(6);
    assert_eq!(
        refused(recover(&cloud, &mut other, &me("other"), &old_code).await),
        RECOVERY_WRONG
    );
    recover(&cloud, &mut other, &me("other"), &code)
        .await
        .unwrap();
    assert_eq!(generation(&other), 3);
    // An account that never had Jake starts the same way.
    let empty = Fake::default();
    let mut alone = device(1);
    assert!(start_over(&empty, &mut alone, &me("desk")).await.is_ok());
    assert_eq!(generation(&alone), 1);
}

#[tokio::test]
async fn jake_is_set_up_once() {
    let (cloud, mut a, _) = first().await;
    assert_eq!(refused(set_up(&cloud, &mut a, &me("desk")).await), HAS_KEY);
    // A second device that is signed in does not make a second Jake.
    let mut b = device(2);
    assert_eq!(
        refused(set_up(&cloud, &mut b, &me("laptop")).await),
        ALREADY
    );
    assert!(!holds(&b) && !cloud.world().listed(&id(2)));
    // Not either when the first one never got to write its list.
    cloud.world().account().unwrap().roster = None;
    assert_eq!(
        refused(set_up(&cloud, &mut b, &me("laptop")).await),
        ALREADY
    );
    // The first one writes it in its next round.
    a.roster = None;
    look(&cloud, &mut a).await;
    assert!(cloud.world().account().unwrap().roster.is_some());
    assert_eq!(names_of(&a), ["desk"]);
}

#[tokio::test]
async fn a_computer_set_up_over_ssh_takes_the_key_from_the_one_that_set_it_up() {
    fn from(state: &State) -> Via {
        Via {
            id: state.id.clone(),
            key: key_of(state),
            generation: generation(state),
        }
    }
    let (cloud, mut a, _) = first().await;
    let mut n = device(2);
    let listed = expect(&cloud, &mut n, &me("server"), from(&a))
        .await
        .unwrap();
    assert_eq!(
        (listed.id.as_str(), listed.name.as_str()),
        (id(2).as_str(), "server")
    );
    // Listed and signed in, it has nothing.
    round(&cloud, &mut n, &me("server"), at(1)).await.unwrap();
    assert!(!holds(&n));
    assert_eq!(view(&n, true)["state"], "arriving");
    assert_eq!(admit_by_hand(&cloud, &mut a, listed.clone()).await, Ok(1));
    round(&cloud, &mut n, &me("server"), at(2)).await.unwrap();
    assert!(holds(&n));
    assert_eq!(names_of(&n), ["desk", "server"]);
    // Asked again, nothing is sealed twice.
    assert_eq!(admit_by_hand(&cloud, &mut a, listed).await, Ok(1));
    assert_eq!(
        expect(&cloud, &mut n, &me("server"), from(&a))
            .await
            .unwrap()
            .id,
        id(2)
    );

    // The key that came over the connection decides, not the one the account lists: a computer
    // that was given another key for the first one opens nothing it seals.
    let mut m = device(3);
    let wrong = Via {
        key: key_of(&device(9)),
        ..from(&a)
    };
    let listed = expect(&cloud, &mut m, &me("other"), wrong).await.unwrap();
    admit_by_hand(&cloud, &mut a, listed).await.unwrap();
    round(&cloud, &mut m, &me("other"), at(3)).await.unwrap();
    assert!(!holds(&m));
    // A device does not let itself in, and no approver is no approver.
    let mut alone = device(4);
    let itself = Via {
        id: id(4),
        ..from(&a)
    };
    assert!(expect(&cloud, &mut alone, &me("x"), itself).await.is_err());
    let none = Via {
        generation: 0,
        ..from(&a)
    };
    assert!(expect(&cloud, &mut alone, &me("x"), none).await.is_err());
}

#[tokio::test]
async fn a_new_device_takes_no_list_from_before_it_was_let_in() {
    let (cloud, mut a, _) = first().await;
    let mut b = joined(&cloud, &mut a, 2, "laptop").await;
    let old = cloud.world().account().unwrap().roster.clone();
    // The laptop is removed and asks again later, with the same id.
    remove(&cloud, &mut a, &id(2)).await.unwrap();
    look(&cloud, &mut b).await;
    assert_eq!(b.stopped, Some(Stopped::Removed));
    let code = begin(&cloud, &mut b, &me("laptop"), at(100)).await.unwrap();
    cloud.world().devices[1].created_at = at(100).to_rfc3339();
    approve(&cloud, &mut a, &code, at(101)).await.unwrap();
    let real = cloud.world().account().unwrap().roster.clone();

    // The account shows it the list from its first time, which names it with the key it had then.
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
    let mut b = joined(&cloud, &mut a, 2, "laptop").await;
    joined(&cloud, &mut a, 3, "old").await;
    look(&cloud, &mut b).await;
    // An item is still sealed with the first key when the device is removed.
    cloud.world().items = vec![1, 1];
    remove(&cloud, &mut a, &id(3)).await.unwrap();
    for state in [&mut a, &mut b] {
        look(&cloud, state).await;
        assert_eq!((generation(state), ring(state).unwrap().floor()), (2, 1));
    }
    // A device that is let in now gets both keys.
    let c = joined(&cloud, &mut b, 4, "new").await;
    assert_eq!(ring(&c).unwrap().in_use().count(), 2);

    // The computer that has Jake sealed them again.
    cloud.world().items = vec![2, 2];
    look(&cloud, &mut a).await;
    look(&cloud, &mut b).await;
    for state in [&a, &b] {
        let ring = ring(state).unwrap();
        assert_eq!((ring.floor(), state.members.floor), (2, 2));
        assert_eq!(ring.key(1).err(), Some(VaultError::Rollback));
        assert_eq!(state.trouble, "");
    }
    // The next device gets the newest key only.
    let d = joined(&cloud, &mut a, 5, "newest").await;
    assert_eq!(ring(&d).unwrap().in_use().count(), 1);
    assert_eq!(
        cloud
            .world()
            .keys
            .iter()
            .filter(|it| it.recipient == id(5))
            .count(),
        1
    );
}

#[tokio::test]
async fn nothing_secret_is_shown_or_printed() {
    let (cloud, a, recovery) = first().await;
    let mut b = device(2);
    let code = begin(&cloud, &mut b, &me("laptop"), at(0)).await.unwrap();
    // What a log line of the state says.
    for (state, secrets) in [
        (&a, vec![&a.private, &a.keys, &recovery]),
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
    // No key in any view.
    let shown = view(&a, true).to_string();
    assert!(!shown.contains(&a.private) && !shown.contains(&key_of(&a)));
    assert_eq!(view(&a, true)["devices"][0]["me"], true);
    // A device of another account starts from nothing, and forgetting keeps its own key.
    let mut moved = a.clone();
    identify(&mut moved, "00000000-0000-4000-8000-000000000009", &id(1)).unwrap();
    assert!(ring(&moved).is_none() && moved.private != a.private);
    let mut same = a.clone();
    identify(&mut same, OWNER, &id(1)).unwrap();
    assert_eq!(same, a);
}

/// The numbers one computer has given out.
fn numbers() -> StdMutex<Numbers> {
    StdMutex::new(Numbers::new())
}

/// What `command` does with a request once this computer's state is opened.
async fn asks(
    cloud: &Fake,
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

/// What a phone that has Jake's key sends for `inside`, with the computer's `number`.
fn question(phone: &State, number: &str, inside: &Value) -> (Exchange, Value) {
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
    cloud: &Fake,
    computer: &mut State,
    phone: &State,
    inside: Value,
    passed: &mut Vec<String>,
) -> Option<Value> {
    let given = numbers();
    let number = challenge(&given, at(40).timestamp()).expect("number");
    let (with, sent) = question(phone, &number, &inside);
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
    let phone = joined(&cloud, &mut a, 2, "phone").await;
    let mut n = device(3);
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
    let key = key_of(&device(9));
    let guess = JoinCode::new([9; 16]);
    let tag = guess.tag(OWNER, &device_of(&id(9), &key).unwrap()).unwrap();
    cloud.world().devices.push(DeviceRow {
        id: id(9),
        kind: "computer".into(),
        name: "laptop".into(),
        public_key: key,
        tag: Some(tag),
        created_at: at(0).to_rfc3339(),
        ..DeviceRow::default()
    });
    let given = numbers();
    let number = || challenge(&given, at(40).timestamp()).unwrap();
    let approve = json!({"type": "jake_devices", "op": "approve", "code": guess.shown().as_str()});
    // In clear, as a device that is only signed in.
    let reply = asks(&cloud, &mut a, &given, &approve, Asked::Far).await;
    assert_eq!(reply["message"], ONLY_HERE);
    // Sealed with a key it has: its own device has none of Jake's, a stranger's is another one.
    let (_, stranger, _) = first().await;
    let (_, sent) = question(&stranger, &number(), &approve);
    let reply = asks(&cloud, &mut a, &given, &sent, Asked::Far).await;
    assert_eq!(reply["message"], ONLY_HERE);
    // The phone's own question again, with the number it had and with a new one.
    let (with, sent) = question(&phone, &number(), &json!({"op": "look"}));
    let reply = asks(&cloud, &mut a, &given, &sent, Asked::Far).await;
    assert!(opened(&phone, &with, &reply).is_some());
    let again = asks(&cloud, &mut a, &given, &sent, Asked::Far).await;
    assert_eq!(again["message"], ONLY_HERE, "a question was taken twice");
    let mut moved = sent.clone();
    moved["computer"] = json!(number());
    let reply = asks(&cloud, &mut a, &given, &moved, Asked::Far).await;
    assert_eq!(reply["message"], ONLY_HERE);
    // One changed character, and another generation said next to it.
    let (_, sent) = question(&phone, &number(), &approve);
    let mut changed = sent.clone();
    let text = sent["sealed"].as_str().unwrap();
    let last = if text.ends_with('0') { "1" } else { "0" };
    changed["sealed"] = json!(format!("{}{last}", &text[..text.len() - 1]));
    let reply = asks(&cloud, &mut a, &given, &changed, Asked::Far).await;
    assert_eq!(reply["message"], ONLY_HERE);
    let (_, mut sent) = question(&phone, &number(), &approve);
    sent["generation"] = json!(2);
    let reply = asks(&cloud, &mut a, &given, &sent, Asked::Far).await;
    assert_eq!(reply["message"], ONLY_HERE);
    // An answer the phone sent as a question, and an answer of the middle's own making.
    let (with, sent) = question(&phone, &number(), &json!({"op": "look"}));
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
    assert_eq!(sealed_for(&cloud, 1), [id(1), id(2), RECOVERY.to_owned()]);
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
    let mut phone = joined(&cloud, &mut a, 2, "phone").await;
    let old = joined(&cloud, &mut a, 3, "old").await;
    look(&cloud, &mut phone).await;
    // The phone asks for the removal. The answer is sealed with the key the question came with,
    // which the removed device has too: it holds no code, and nothing in clear does.
    let mut passed = Vec::new();
    let gone = json!({"op": "remove", "device": id(3)});
    let reply = far(&cloud, &mut a, &phone, gone, &mut passed)
        .await
        .expect("removed");
    assert_eq!(
        (reply["type"].as_str(), reply["generation"].as_i64()),
        (Some("jake_devices"), Some(2))
    );
    assert!(reply.get("recovery_code").is_none());
    assert_eq!(names_of(&a), ["desk", "phone"]);
    assert_eq!(view(&a, true)["recovery"], "unsaved");
    // The removed device reads along with the server's help, and still asks with the old key.
    let given = numbers();
    let number = challenge(&given, at(40).timestamp()).unwrap();
    let (with, sent) = question(&old, &number, &json!({"op": "recovery_new"}));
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
    let mut lost = device(7);
    recover(&cloud, &mut lost, &me("found"), &code)
        .await
        .unwrap();
    assert_eq!(generation(&lost), 2);
    // Saving it is said the same way.
    let saved = json!({"op": "recovery_saved"});
    let reply = far(&cloud, &mut a, &phone, saved, &mut passed)
        .await
        .expect("saved");
    assert_eq!(reply["recovery"], "saved");
}

#[tokio::test]
async fn a_device_removed_while_this_computer_was_behind_cannot_ask_it() {
    let (cloud, mut a, _) = first().await;
    let mut b = joined(&cloud, &mut a, 2, "laptop").await;
    let old = joined(&cloud, &mut a, 3, "old").await;
    look(&cloud, &mut b).await;
    // The laptop removes it. This computer has not heard of that yet, and still has the key the
    // removed device has.
    remove(&cloud, &mut b, &id(3)).await.unwrap();
    assert_eq!((generation(&a), generation(&old)), (1, 1));
    let mut n = device(4);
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
    assert_eq!(sealed_for(&cloud, 2), [id(1), id(2), RECOVERY.to_owned()]);
    round(&cloud, &mut n, &me("theirs"), at(41)).await.unwrap();
    assert!(!holds(&n));
    // Nor does it get it removed, or a recovery code.
    for inside in [
        json!({"op": "remove", "device": id(2)}),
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
    joined(&cloud, &mut a, 2, "laptop").await;
    let before = (a.clone(), cloud.world().clone());
    // The account says the newest generation is the largest number there is.
    cloud.world().account().unwrap().generation = i64::MAX;
    let was = cloud.world().keys.len();
    assert_eq!(refused(remove(&cloud, &mut a, &id(2)).await), BROKEN);
    assert_eq!(a.members, before.0.members);
    assert_eq!((generation(&a), cloud.world().keys.len()), (1, was));
    assert_eq!(cloud.world().devices.len(), before.1.devices.len());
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
    let phone = joined(&cloud, &mut a, 2, "phone").await;
    let given = numbers();
    for op in ["set_up", "join", "recover", "start_over", "forget", "pair"] {
        let request = json!({"type": "jake_devices", "op": op, "confirm": CONFIRM, "id": id(5)});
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

#[test]
fn what_is_saved_comes_back_and_what_is_not_a_state_is_none() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(STATE_FILE);
    assert_eq!(load(&path), State::default());
    let mut state = device(1);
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
    std::fs::write(&path, b"{ not json").unwrap();
    assert_eq!(load(&path), State::default());
}

/// Proofs of the review of 2026-12-25: tests that pass while a finding stands.
#[path = "devices_review_tests.rs"]
mod review;

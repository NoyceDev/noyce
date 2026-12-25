//! Proofs of the review of Jake's devices of 2026-12-25. Each test shows one finding and passes
//! while that finding stands. When the finding is fixed its test fails: turn the assertions around
//! then, so the test says what was promised, and keep it.
//!
//! Whoever attacks here does it through [`Cloud`] alone, which is what any signed-in device may
//! ask the real account. Nothing reaches into the stand-in and changes what it holds: the account
//! is honest in all of these.

use super::*;

/// Where a removal is lost on the way.
#[derive(Clone, Copy, PartialEq)]
enum Lost {
    /// It never reaches the account.
    Request,
    /// The account does it, and its answer never comes back.
    Answer,
}

/// The account behind a connection that loses one removal and passes everything else on.
struct Dropping<'a> {
    real: &'a Fake,
    lost: Lost,
}

impl Cloud for Dropping<'_> {
    async fn account(&self) -> Result<Option<AccountRow>, CloudError> {
        self.real.account().await
    }

    async fn devices(&self) -> Result<Vec<DeviceRow>, CloudError> {
        self.real.devices().await
    }

    async fn list(&self, row: &DeviceRow) -> Result<(), CloudError> {
        self.real.list(row).await
    }

    async fn unlist(&self, id: &str) -> Result<(), CloudError> {
        self.real.unlist(id).await
    }

    async fn answer(
        &self,
        id: &str,
        answer: &str,
        by: &str,
        generation: i64,
    ) -> Result<(), CloudError> {
        self.real.answer(id, answer, by, generation).await
    }

    async fn keys(&self, recipient: &str) -> Result<Vec<KeyRow>, CloudError> {
        self.real.keys(recipient).await
    }

    async fn has_keys(&self) -> Result<bool, CloudError> {
        self.real.has_keys().await
    }

    async fn put_keys(
        &self,
        sender: &str,
        generation: i64,
        start: bool,
        sealed: &BTreeMap<String, Vec<u8>>,
    ) -> Result<(), CloudError> {
        self.real.put_keys(sender, generation, start, sealed).await
    }

    async fn put_roster(&self, previous: i64, row: &RosterRow) -> Result<(), CloudError> {
        self.real.put_roster(previous, row).await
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
        if self.lost == Lost::Answer {
            self.real
                .remove(sender, device, generation, sealed, older, roster)
                .await?;
        }
        Err(CloudError::Failed)
    }

    async fn start_over(&self) -> Result<(), CloudError> {
        self.real.start_over().await
    }

    async fn stale_items(&self, generation: i64) -> Result<bool, CloudError> {
        self.real.stale_items(generation).await
    }
}

/// Whether `key` opens `item` and reads `text` there.
fn reads_with(key: &JakeKey, item: &Item, text: &[u8]) -> bool {
    matches!(
        key.read_item(OWNER, item, None, 1),
        Ok(Read::New { content: Some(content), .. }) if content == text
    )
}

/// What `state` writes into Jake's memory now, sealed with its newest key.
fn writes(state: &State, salt: u8, text: &[u8]) -> Item {
    let ring = ring(state).expect("keys");
    let written = ring.write_item(OWNER, "memory", None, 1, [salt; 16], Some(text));
    written.expect("item").0
}

/// Finding 1. A device that was removed keeps its own key, Jake's key of then and its sign-in.
/// With those, and an account that follows every rule, it gives a computer that has not looked at
/// the account since the removal a "next" key of its own making. That computer takes it, shows
/// nothing unusual, and from then on writes for the removed device and believes what it writes.
/// The computer that did the removal is told it cannot follow, its recovery code is refused, and
/// the way back that Noyce offers gives it the removed device's key too.
///
/// `round` opens every newer key in one go from the devices of the list it remembers, and reads
/// the list that says who was removed only when it is still behind after that.
#[tokio::test]
async fn a_removed_device_that_is_still_signed_in_gives_a_computer_a_key_of_its_own_making() {
    let (cloud, mut desk, _) = first().await;
    let mut laptop = joined(&cloud, &mut desk, 2, "laptop").await;
    let phone = joined(&cloud, &mut desk, 3, "lost phone").await;
    look(&cloud, &mut desk).await;
    look(&cloud, &mut laptop).await;
    assert_eq!(names_of(&laptop), ["desk", "laptop", "lost phone"]);
    // What the lost phone has, if it never listens again.
    let kept = phone.clone();

    // The person removes it at the desk. The laptop has not looked since: it is off, asleep, or
    // its half-minute round has not come yet.
    let code = remove(&cloud, &mut desk, &id(3)).await.unwrap().unwrap();
    assert_eq!(generation(&desk), 2);
    assert_eq!(sealed_for(&cloud, 2), [id(1), id(2), RECOVERY.to_owned()]);
    assert!(!cloud.world().listed(&id(3)));
    // The account holds the last list under the old key, the one that says the phone is gone.
    let last = cloud.account().await.unwrap().unwrap().farewell.unwrap();
    assert_eq!(last.generation, 1);

    // The phone. It lists itself again, starts the next key for the laptop with a recovery copy
    // of its own, and writes a list under that key which names the desk and the laptop.
    let (thief, old) = (own(&kept).unwrap(), ring(&kept).unwrap());
    let to = kept.members.member(&id(2)).unwrap().trusted().unwrap();
    let next = old.newest().later(3, [9; 32]).unwrap();
    let theirs = RecoveryCode::new(random().unwrap());
    let sealed = BTreeMap::from([
        (
            id(2),
            thief.device.seal_key(&next, &to, [2; 16]).unwrap().sealed,
        ),
        (
            RECOVERY.to_owned(),
            theirs.seal_key(OWNER, &next, [4; 16]).unwrap(),
        ),
    ]);
    cloud
        .list(&row(&kept, &thief, &me("lost phone"), None))
        .await
        .unwrap();
    cloud.put_keys(&id(3), 3, true, &sealed).await.unwrap();
    let current = cloud.account().await.unwrap().unwrap().roster.unwrap();
    let mut list = kept.members.without(&id(3));
    let copies = cloud.keys(RECOVERY).await.unwrap();
    list.recovery = copies
        .iter()
        .map(|it| RecoveryCopy::of(it.generation, &it.sealed))
        .collect();
    let seen = Seen {
        version: current.version,
        generation: current.generation,
        digest: String::new(),
        understood: true,
    };
    let (item, _) = next
        .write_item(
            OWNER,
            roster::NAME,
            Some(&seen),
            roster::FORMAT,
            [5; 16],
            Some(&list.written()),
        )
        .unwrap();
    let forged = RosterRow {
        version: item.version,
        generation: item.generation,
        format: item.format,
        sealed: item.sealed,
    };
    cloud.put_roster(current.version, &forged).await.unwrap();
    // It takes its row away again. The key it sealed for the laptop stays in the account.
    cloud.unlist(&id(3)).await.unwrap();
    assert_eq!(sealed_for(&cloud, 3), [id(2), RECOVERY.to_owned()]);
    assert_eq!(cloud.devices().await.unwrap().len(), 2);

    // The laptop looks. It has the phone's key as Jake's newest, and nothing to say about it.
    look(&cloud, &mut laptop).await;
    assert_eq!(generation(&laptop), 3);
    assert_eq!((laptop.trouble.as_str(), laptop.stopped), ("", None));
    assert_eq!(names_of(&laptop), ["desk", "laptop"]);
    let shown = view(&laptop, true);
    assert_eq!(
        (&shown["state"], &shown["note"], &shown["recovery"]),
        (&json!("ready"), &Value::Null, &json!("saved"))
    );
    // What it writes from now on the phone reads, and what the phone writes it takes for Jake's.
    assert!(reads_with(
        &next,
        &writes(&laptop, 3, b"after the removal"),
        b"after the removal"
    ));
    let (planted, _) = next
        .write_item(OWNER, "memory", None, 1, [6; 16], Some(b"planted"))
        .unwrap();
    assert!(matches!(
        ring(&laptop).unwrap().read_item(OWNER, &planted, None, 1),
        Ok(Read::New { content: Some(content), .. }) if content == b"planted"
    ));

    // The desk, where the person removed the phone, cannot follow: nothing was sealed for it.
    look(&cloud, &mut desk).await;
    assert_eq!(desk.stopped, Some(Stopped::Cannot));
    assert_eq!(view(&desk, true)["state"], "cannot");
    // The recovery code it showed after the removal is refused as an old one.
    let mut back = desk.clone();
    assert_eq!(
        refused(recover(&cloud, &mut back, &me("desk"), &code).await),
        RECOVERY_OLD
    );
    // What is left is to add the desk again with a code, from the laptop. It gets the phone's key.
    let again = begin(&cloud, &mut desk, &me("desk"), at(40)).await.unwrap();
    round(&cloud, &mut laptop, &me("laptop"), at(41))
        .await
        .unwrap();
    approve(&cloud, &mut laptop, &again, at(41)).await.unwrap();
    round(&cloud, &mut desk, &me("desk"), at(42)).await.unwrap();
    assert!(holds(&desk));
    assert_eq!((generation(&desk), desk.trouble.as_str()), (3, ""));
    assert!(reads_with(
        &next,
        &writes(&desk, 7, b"from the desk"),
        b"from the desk"
    ));
}

/// Finding 3. A removal writes twice: the list without the device under the old key, then the
/// next key with its first list. When the second does not arrive (the connection drops, Noyce
/// quits, the account says no), the first stays. The device is off the list on every computer,
/// nothing says the removal did not happen, Jake's key is still the one that device has, and
/// asking again is refused because the device is no longer on the list.
#[tokio::test]
async fn a_removal_that_stops_half_way_shows_the_device_gone_and_leaves_it_the_key() {
    let (cloud, mut desk, _) = first().await;
    let mut laptop = joined(&cloud, &mut desk, 2, "laptop").await;
    let phone = joined(&cloud, &mut desk, 3, "lost phone").await;
    look(&cloud, &mut desk).await;
    look(&cloud, &mut laptop).await;
    let kept = phone.clone();
    // The desk as it is on disk, for a Noyce that quits before it saves.
    let mut quit = desk.clone();

    let dropping = Dropping {
        real: &cloud,
        lost: Lost::Request,
    };
    assert_eq!(
        refused(remove(&dropping, &mut desk, &id(3)).await),
        "Noyce could not reach your account. Try again."
    );

    // The desk shows the phone as gone and has no note about it.
    look(&cloud, &mut desk).await;
    assert_eq!(names_of(&desk), ["desk", "laptop"]);
    let shown = view(&desk, true);
    assert_eq!(
        (&shown["state"], &shown["note"]),
        (&json!("ready"), &Value::Null)
    );
    // So does the laptop, and so does a desk that quit before it saved anything.
    look(&cloud, &mut laptop).await;
    look(&cloud, &mut quit).await;
    for state in [&laptop, &quit] {
        assert_eq!(
            (names_of(state), state.trouble.as_str()),
            (vec!["desk", "laptop"], "")
        );
    }
    // Jake's key is the one the phone has, here and in the account.
    assert_eq!((generation(&desk), generation(&laptop)), (1, 1));
    assert_eq!(cloud.account().await.unwrap().unwrap().generation, 1);
    assert!(cloud.world().listed(&id(3)));
    // Trying again is refused: the phone is not on the list any more.
    assert_eq!(
        refused(remove(&cloud, &mut desk, &id(3)).await),
        "That device is not one of Jake's."
    );
    assert_eq!(generation(&desk), 1);
    // What is written from now on the phone reads with the key it kept.
    assert!(reads_with(
        ring(&kept).unwrap().newest(),
        &writes(&desk, 3, b"after the removal"),
        b"after the removal"
    ));
}

/// Finding 4. The account does a removal and its answer is lost. The removal made a new recovery
/// code and replaced every copy the old one opened. Nobody was shown the new code, the computer
/// says the person's code is saved, and that code opens nothing any more.
#[tokio::test]
async fn a_removal_whose_answer_is_lost_leaves_a_recovery_code_that_nobody_has() {
    let (cloud, mut desk, first_code) = first().await;
    let mut laptop = joined(&cloud, &mut desk, 2, "laptop").await;
    joined(&cloud, &mut desk, 3, "lost phone").await;
    look(&cloud, &mut desk).await;
    // The person wrote the first code down and said so.
    desk.unsaved = false;
    assert_eq!(view(&desk, true)["recovery"], "saved");

    let dropping = Dropping {
        real: &cloud,
        lost: Lost::Answer,
    };
    assert_eq!(
        refused(remove(&dropping, &mut desk, &id(3)).await),
        "Noyce could not reach your account. Try again."
    );
    look(&cloud, &mut desk).await;
    look(&cloud, &mut laptop).await;

    // The removal happened.
    assert_eq!(
        (generation(&desk), names_of(&desk)),
        (2, vec!["desk", "laptop"])
    );
    assert!(!cloud.world().listed(&id(3)));
    // Both computers say the recovery code is the one the person saved.
    for state in [&desk, &laptop] {
        let shown = view(state, true);
        assert_eq!(
            (&shown["recovery"], &shown["note"]),
            (&json!("saved"), &Value::Null)
        );
    }
    assert!(!desk.unsaved && !desk.recovery_lost);
    // That code opens nothing now, and the one that would was shown to nobody.
    let mut new = device(4);
    assert_eq!(
        refused(recover(&cloud, &mut new, &me("new"), &first_code).await),
        RECOVERY_WRONG
    );
}

/// Finding 2. A device that is still approved writes the list again with a key of its own under
/// another device's id. Every computer shows the same devices as before: ids, names and kinds are
/// shown, keys are not. When the person then removes that device, the removal seals the next key
/// for the swapped key, and the removed device opens it. The device whose key was swapped reads
/// that it was removed and deletes Jake's keys.
#[tokio::test]
async fn a_device_swaps_a_key_in_the_list_before_it_is_removed_and_is_given_the_next_key() {
    let (cloud, mut desk, _) = first().await;
    let mut laptop = joined(&cloud, &mut desk, 2, "laptop").await;
    let mut phone = joined(&cloud, &mut desk, 3, "lost phone").await;
    look(&cloud, &mut desk).await;
    look(&cloud, &mut laptop).await;
    let before = view(&desk, true)["devices"].clone();

    // The phone is in other hands and not removed yet. It writes the list as any approved device
    // may, with the laptop's id and name and a key it made itself.
    let spare = Device::new(OWNER, &id(2), [7; 32]).unwrap();
    let mut list = phone.members.clone();
    for it in &mut list.devices {
        if it.id == id(2) {
            it.key = spare.as_trusted().key();
        }
    }
    let with = ring(&phone).unwrap();
    write_roster(&cloud, &mut phone, &with, list).await.unwrap();

    // The desk takes that list and shows what it showed before, with nothing to say.
    look(&cloud, &mut desk).await;
    assert_eq!(view(&desk, true)["devices"], before);
    assert_eq!((desk.trouble.as_str(), desk.stopped), ("", None));

    // The person removes the phone.
    remove(&cloud, &mut desk, &id(3)).await.unwrap().unwrap();
    assert_eq!(generation(&desk), 2);
    assert_eq!(names_of(&desk), ["desk", "laptop"]);
    assert!(!cloud.world().listed(&id(3)));

    // The next key is in the account under the laptop's id, sealed for the phone's spare key. The
    // phone is still signed in, reads that row and opens it.
    let rows = cloud.keys(&id(2)).await.unwrap();
    let next = rows.iter().find(|it| it.generation == 2).unwrap();
    let from = phone.members.member(&id(1)).unwrap().trusted().unwrap();
    let theirs = spare.open_key(&[from], &sealed_key(next)).unwrap();
    assert_eq!(theirs.generation(), 2);
    assert!(reads_with(
        &theirs,
        &writes(&desk, 3, b"after the removal"),
        b"after the removal"
    ));

    // The real laptop cannot open that row, reads the last list under the old key, finds another
    // key under its id and deletes Jake's keys.
    look(&cloud, &mut laptop).await;
    assert_eq!(laptop.stopped, Some(Stopped::Removed));
    assert!(ring(&laptop).is_none());
}

/// Finding 2, with names. The list also says what each device is called, and a removal is asked
/// for by name. A device that is still approved gives its own entry the laptop's name and place
/// and the laptop's entry its own. The person removes "lost phone" and removes the laptop. The
/// lost phone stays, is called "laptop" on every computer, and is given the next key.
#[tokio::test]
async fn a_device_swaps_two_names_in_the_list_and_the_person_removes_the_wrong_one() {
    let (cloud, mut desk, _) = first().await;
    let mut laptop = joined(&cloud, &mut desk, 2, "laptop").await;
    let mut phone = joined(&cloud, &mut desk, 3, "lost phone").await;
    look(&cloud, &mut desk).await;
    look(&cloud, &mut laptop).await;
    // What a person sees of each device: its name and its kind.
    let shown = |state: &State| -> Vec<String> {
        let all = view(state, true)["devices"].as_array().cloned();
        let all = all.unwrap_or_default();
        all.iter()
            .map(|it| format!("{} ({})", it["name"], it["kind"]))
            .collect()
    };
    let before = shown(&desk);
    assert_eq!(before.len(), 3);

    let mut list = phone.members.clone();
    list.devices.swap(1, 2);
    list.devices[1].name = "laptop".to_owned();
    list.devices[2].name = "lost phone".to_owned();
    let with = ring(&phone).unwrap();
    write_roster(&cloud, &mut phone, &with, list).await.unwrap();

    // The desk shows the same names and kinds in the same places, with nothing to say.
    look(&cloud, &mut desk).await;
    assert_eq!(shown(&desk), before);
    assert_eq!(desk.trouble, "");

    // The person removes "lost phone", by its name, as the request takes it.
    let named = |it: &&Member| it.name == "lost phone";
    let found: Vec<&Member> = desk.members.devices.iter().filter(named).collect();
    assert_eq!(found.len(), 1);
    let picked = found[0].id.clone();
    assert_eq!(picked, id(2), "that is the laptop's id");
    remove(&cloud, &mut desk, &picked).await.unwrap().unwrap();

    // The laptop is the one that is gone.
    look(&cloud, &mut laptop).await;
    assert_eq!(laptop.stopped, Some(Stopped::Removed));
    // The phone is approved, called "laptop", and has the next key.
    assert_eq!(names_of(&desk), ["desk", "laptop"]);
    assert_eq!(sealed_for(&cloud, 2), [id(1), id(3), RECOVERY.to_owned()]);
    look(&cloud, &mut phone).await;
    assert!(holds(&phone));
    assert_eq!(generation(&phone), 2);
    assert!(reads_with(
        ring(&phone).unwrap().newest(),
        &writes(&desk, 3, b"after the removal"),
        b"after the removal"
    ));
}

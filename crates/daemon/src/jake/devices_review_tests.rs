//! The proofs of the review of Jake's devices of 2026-12-25, turned around. Each showed one
//! finding and passed while that finding stood. Now each makes the same attempt and passes only
//! while it fails: the test says what was promised.
//!
//! Whoever attacks here does it through [`Cloud`] alone, which is what any signed-in device may
//! ask the real account. Nothing reaches into the stand-in and changes what it holds: the account
//! is honest in all of these. A call that is lost on the way is lost by [`Between`].

use super::*;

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

/// What a person sees of each device, by its id: its name and its kind.
fn shown(state: &State) -> BTreeMap<String, String> {
    let all = view(state, true)["devices"].as_array().cloned();
    let all = all.unwrap_or_default();
    all.iter()
        .map(|it| {
            let id = it["id"].as_str().unwrap_or_default().to_owned();
            (id, format!("{} ({})", it["name"], it["kind"]))
        })
        .collect()
}

/// Finding 1. A device that was removed keeps its own key, Jake's key of then and its sign-in.
/// With those it gave a computer that had not looked since the removal a "next" key of its own
/// making, and that computer took it.
///
/// Now the account asks for the proof of the current key, which the removed device does not
/// have, and a computer goes to the next key only through the closing list of the key it has.
#[tokio::test]
async fn a_removed_device_that_is_still_signed_in_gives_no_computer_a_key() {
    let (cloud, mut desk, _) = first().await;
    let mut laptop = joined(&cloud, &mut desk, "laptop").await;
    let phone = joined(&cloud, &mut desk, "lost phone").await;
    look(&cloud, &mut desk).await;
    look(&cloud, &mut laptop).await;
    assert_eq!(names_of(&laptop), ["desk", "laptop", "lost phone"]);
    // What the lost phone has, if it never listens again.
    let kept = phone.clone();

    // The person removes it at the desk. The laptop has not looked since: it is off, asleep, or
    // its half-minute round has not come yet.
    removes(&cloud, &mut desk, &phone.id).await.unwrap();
    let code = desk.code.clone();
    assert_eq!(generation(&desk), 2);
    assert_eq!(sealed_for(&cloud, 2), ids([&desk.id, &laptop.id, RECOVERY]));
    assert!(!cloud.world().listed(&phone.id));
    // The removal wrote the closing list of the old key, the one that says the phone is gone.
    assert!(cloud.closed(1).await.unwrap().is_some());

    // The phone. It lists itself again, which anybody signed in may. Then it asks for everything
    // the account has for starting a key, writing keys and writing a list: the next key for the
    // laptop with a recovery copy of its own, a list under that key that names the desk and the
    // laptop, and a closing list under the old key, which it has.
    let (thief, old) = (own(&kept).unwrap(), ring(&kept).unwrap());
    let to = kept.members.member(&laptop.id).unwrap().trusted().unwrap();
    let next = old.newest().later(3, [9; 32]).unwrap();
    let theirs = RecoveryCode::new(random().unwrap());
    let for_laptop = hex(&thief.device.seal_key(&next, &to, [2; 16]).unwrap().sealed);
    let copy = hex(&theirs.seal_key(OWNER, &next, [4; 16]).unwrap());
    let sealed = BTreeMap::from([
        (laptop.id.clone(), for_laptop.clone()),
        (RECOVERY.to_owned(), copy),
    ]);
    let list = kept.members.without(&kept.id);
    let written = |key: &JakeKey, name: &str, salt: u8| {
        let content = list.written();
        let item = key.write_item(
            OWNER,
            name,
            None,
            roster::FORMAT,
            [salt; 16],
            Some(&content),
        );
        listing(&item.unwrap().0)
    };
    let forged = written(&next, roster::NAME, 5);
    let closing = written(old.newest(), roster::CLOSED, 6);
    cloud
        .list(&row(&kept, &thief, &me("lost phone"), None))
        .await
        .unwrap();
    let before = format!("{:?}", cloud.world());

    let first_key = First {
        sender: kept.id.clone(),
        generation: 3,
        sealed: sealed.clone(),
        next: hex(&next.proof_kept(OWNER).unwrap()),
        roster: forged.clone(),
    };
    assert_eq!(cloud.first(&first_key).await, Err(no("already_set_up")));
    // With the proof of the key it has, and with one of the key it made.
    let had = proof(&kept, &old).unwrap();
    let made = hex(next.proof(OWNER).unwrap().as_slice());
    for with in [had.as_str(), made.as_str()] {
        let removal = Removal {
            sender: kept.id.clone(),
            generation: 3,
            sealed: sealed.clone(),
            older: BTreeMap::new(),
            next: hex(&next.proof_kept(OWNER).unwrap()),
            closed: closing.clone(),
            roster: forged.clone(),
        };
        assert_eq!(
            cloud.remove(with, &removal).await,
            Err(CloudError::Unproven)
        );
        let keys = Sealing {
            sender: kept.id.clone(),
            keys: BTreeMap::from([(2, BTreeMap::from([(laptop.id.clone(), for_laptop.clone())]))]),
            roster: forged.clone(),
            ..Sealing::default()
        };
        assert_eq!(cloud.seal(with, &keys).await, Err(CloudError::Unproven));
        for leave in [None, Some(desk.id.as_str())] {
            assert_eq!(
                cloud.put_roster(with, &forged, leave).await,
                Err(CloudError::Unproven)
            );
        }
    }
    // Nothing of that changed anything in the account.
    assert_eq!(format!("{:?}", cloud.world()), before);
    assert_eq!(cloud.account().await.unwrap().unwrap().generation, 2);

    // The laptop looks. It follows the desk's key through the closing list, not the phone's.
    look(&cloud, &mut laptop).await;
    assert_eq!(generation(&laptop), 2);
    assert_eq!((laptop.trouble.as_str(), laptop.stopped), ("", None));
    assert_eq!(names_of(&laptop), ["desk", "laptop"]);
    assert_eq!(view(&laptop, true)["state"], "ready");
    // What it writes from now on the phone reads with no key it has or made, and what the phone
    // writes the laptop does not take for Jake's.
    let after = writes(&laptop, 3, b"after the removal");
    for key in [&next, old.newest()] {
        assert!(!reads_with(key, &after, b"after the removal"));
    }
    let (planted, _) = next
        .write_item(OWNER, "memory", None, 1, [6; 16], Some(b"planted"))
        .unwrap();
    let taken = ring(&laptop).unwrap().read_item(OWNER, &planted, None, 1);
    assert!(taken.is_err());

    // The desk, where the person removed the phone, goes on as before.
    look(&cloud, &mut desk).await;
    assert_eq!((desk.stopped, desk.trouble.as_str()), (None, ""));
    assert_eq!(view(&desk, true)["state"], "ready");
    assert!(reads_with(
        ring(&laptop).unwrap().newest(),
        &writes(&desk, 7, b"from the desk"),
        b"from the desk"
    ));
    // The recovery code it showed after the removal opens Jake.
    let mut back = device();
    recover(&cloud, &mut back, &me("back"), &code, at(60))
        .await
        .unwrap();
    assert_eq!(generation(&back), 2);
}

/// Finding 3. A removal wrote twice: the list without the device under the old key, then the next
/// key. When the second did not arrive, the device was off the list on every computer, nothing
/// said the removal had not happened, and Jake's key was still the one that device had.
///
/// Now a removal is one call that writes nothing before it. Until the account took it the device
/// stays on the list, marked, the screen says that it is not finished, and the same button
/// finishes it.
#[tokio::test]
async fn a_removal_that_does_not_arrive_changes_nothing_and_says_that_it_is_not_finished() {
    let (cloud, mut desk, _) = first().await;
    let mut laptop = joined(&cloud, &mut desk, "laptop").await;
    let phone = joined(&cloud, &mut desk, "lost phone").await;
    look(&cloud, &mut desk).await;
    look(&cloud, &mut laptop).await;
    let kept = phone.clone();
    // The desk as it is on disk, for a Noyce that quits before it saves.
    let mut quit = desk.clone();
    let account = format!("{:?}", cloud.world());

    let lost = Between::once(&cloud, "remove", Lost::Request);
    let gone = json!({
        "op": "remove", "device": phone.id, "keep": keep_json(&desk, &[&phone.id]),
    });
    let reply = here(&lost, &mut desk, gone.clone()).await;
    // Nothing reached the account: no list under the old key, no key, no row gone.
    assert_eq!(format!("{:?}", cloud.world()), account);
    // The desk does not say removed. The phone is still on its list, marked as being removed.
    assert_eq!(reply["pending"], PENDING);
    assert!(reply.get("removed").is_none());
    assert_eq!(names_of(&desk), ["desk", "laptop", "lost phone"]);
    let marked: Vec<bool> = reply["devices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|it| it["removing"] == true)
        .collect();
    assert_eq!(marked, [false, false, true]);
    assert_eq!(generation(&desk), 1);
    // The laptop, and a desk that quit before it saved anything, show all three with nothing to
    // say: nothing happened yet, and nothing says that it did.
    look(&cloud, &mut laptop).await;
    look(&cloud, &mut quit).await;
    for state in [&laptop, &quit] {
        assert_eq!(
            (names_of(state), state.trouble.as_str(), generation(state)),
            (vec!["desk", "laptop", "lost phone"], "", 1)
        );
    }

    // The same button again finishes it.
    let reply = here(&cloud, &mut desk, gone).await;
    assert_eq!(reply["removed"], phone.id.as_str());
    assert!(reply["pending"].is_null());
    assert_eq!(
        (generation(&desk), names_of(&desk)),
        (2, vec!["desk", "laptop"])
    );
    assert_eq!(cloud.account().await.unwrap().unwrap().generation, 2);
    assert!(!cloud.world().listed(&phone.id));
    // What is written from now on the phone does not read with the key it kept.
    assert!(!reads_with(
        ring(&kept).unwrap().newest(),
        &writes(&desk, 3, b"after the removal"),
        b"after the removal"
    ));
    look(&cloud, &mut laptop).await;
    assert_eq!(
        (generation(&laptop), names_of(&laptop)),
        (2, vec!["desk", "laptop"])
    );
}

/// Finding 4. The account did a removal and its answer was lost. The removal made a new recovery
/// code and replaced every copy the old one opened. Nobody was shown the new code, both computers
/// said the person's code was saved, and that code opened nothing any more.
///
/// Now the computer keeps the new code before it asks, says nothing is saved while it waits, and
/// shows the code once the account took the removal.
#[tokio::test]
async fn a_removal_whose_answer_is_lost_still_shows_the_new_recovery_code() {
    let (cloud, mut desk, first_code) = first().await;
    let mut laptop = joined(&cloud, &mut desk, "laptop").await;
    let phone = joined(&cloud, &mut desk, "lost phone").await;
    look(&cloud, &mut desk).await;
    // The person wrote the first code down and said so.
    saved(&cloud, &mut desk, at(31)).await.unwrap();
    assert_eq!(view(&desk, true)["recovery"], "saved");

    let lost = Between::once(&cloud, "remove", Lost::Answer);
    assert_eq!(refused(removes(&lost, &mut desk, &phone.id).await), PENDING);
    // The removal happened in the account, and the desk does not know. It says that it is not
    // finished, and it does not say that a recovery code is saved.
    assert!(!cloud.world().listed(&phone.id));
    let waiting = view(&desk, true);
    assert_eq!(
        (&waiting["pending"], &waiting["recovery"]),
        (&json!(PENDING), &json!("unsaved"))
    );
    assert!(waiting.get("recovery_code").is_none());

    // Its next contact finishes it, with nobody pressing anything.
    look(&cloud, &mut desk).await;
    look(&cloud, &mut laptop).await;
    assert_eq!(
        (generation(&desk), names_of(&desk)),
        (2, vec!["desk", "laptop"])
    );
    // Both computers say that the recovery code is not saved, and the desk shows the new one.
    for state in [&desk, &laptop] {
        let shown = view(state, true);
        assert_eq!(
            (&shown["recovery"], &shown["note"], &shown["pending"]),
            (&json!("unsaved"), &Value::Null, &Value::Null)
        );
    }
    assert!(!desk.recovery_lost);
    let code = view(&desk, true)["recovery_code"]
        .as_str()
        .expect("the new code")
        .to_owned();
    assert_ne!(code, first_code);
    // The old code opens nothing, as after every removal. The one on the screen does.
    let mut new = device();
    assert_eq!(
        refused(recover(&cloud, &mut new, &me("new"), &first_code, at(60)).await),
        RECOVERY_WRONG
    );
    recover(&cloud, &mut new, &me("new"), &code, at(60))
        .await
        .unwrap();
    assert_eq!(generation(&new), 2);
}

/// Finding 2. A device that is still approved wrote the list again with a key of its own under
/// another device's id. Every computer showed the same devices as before, and when the person
/// then removed that device, the removal sealed the next key for the swapped key.
///
/// Now an id is made from its key, so no other key stands under it: such a list is refused with
/// its own words, and a removal is built from what this computer itself knows.
#[tokio::test]
async fn a_device_that_swaps_a_key_in_the_list_is_removed_and_gets_no_key() {
    let (cloud, mut desk, _) = first().await;
    let mut laptop = joined(&cloud, &mut desk, "laptop").await;
    let mut phone = joined(&cloud, &mut desk, "lost phone").await;
    look(&cloud, &mut desk).await;
    look(&cloud, &mut laptop).await;
    look(&cloud, &mut phone).await;
    let before = view(&desk, true)["devices"].clone();

    // The phone is in other hands and not removed yet. It writes the list as any approved device
    // may, with the laptop's id and name and a key it made itself.
    let spare = Device::new(OWNER, &laptop.id, [7; 32]).unwrap();
    let mut list = phone.members.clone();
    for it in &mut list.devices {
        if it.id == laptop.id {
            it.key = spare.as_trusted().key();
        }
    }
    let with = ring(&phone).unwrap();
    write_roster(&cloud, &mut phone, &with, &list, at(32))
        .await
        .unwrap();

    // The desk does not take that list, says why, and shows what it showed before.
    look(&cloud, &mut desk).await;
    assert_eq!(desk.trouble, OTHER_KEY);
    assert_eq!(view(&desk, true)["devices"], before);
    assert_eq!(desk.stopped, None);

    // The person removes the phone. That works while the list is refused: the question and the
    // removal come from what the desk itself knows.
    let ask = json!({"op": "remove", "device": phone.id});
    let asked = here(&cloud, &mut desk, ask).await;
    let stays = asked["confirm"]["staying"].as_array().unwrap().clone();
    let keys: Vec<&str> = stays.iter().filter_map(|it| it["key"].as_str()).collect();
    assert!(keys.contains(&key_of(&laptop).as_str()));
    assert!(!keys.contains(&spare.as_trusted().key().as_str()));
    let keep: Value = stays
        .iter()
        .map(|it| json!({"id": it["id"], "key": it["key"]}))
        .collect();
    let gone = json!({"op": "remove", "device": phone.id, "keep": keep});
    let reply = here(&cloud, &mut desk, gone).await;
    assert_eq!(reply["removed"], phone.id.as_str());
    assert_eq!(generation(&desk), 2);
    assert_eq!(names_of(&desk), ["desk", "laptop"]);
    assert!(!cloud.world().listed(&phone.id));

    // The next key is in the account under the laptop's id, sealed for the laptop's own key. The
    // phone is still signed in, reads that row and cannot open it with its spare key.
    let rows = cloud.keys(&laptop.id).await.unwrap();
    let next = rows.iter().find(|it| it.generation == 2).unwrap();
    let from = phone.members.member(&desk.id).unwrap().trusted().unwrap();
    assert!(spare.open_key(&[from], &sealed_key(next)).is_err());
    let after = writes(&desk, 3, b"after the removal");
    assert!(!reads_with(
        ring(&phone).unwrap().newest(),
        &after,
        b"after the removal"
    ));

    // The real laptop follows to the next key and reads it. The phone reads that it was removed.
    look(&cloud, &mut laptop).await;
    assert_eq!((laptop.stopped, generation(&laptop)), (None, 2));
    assert!(reads_with(
        ring(&laptop).unwrap().newest(),
        &after,
        b"after the removal"
    ));
    look(&cloud, &mut phone).await;
    assert_eq!(phone.stopped, Some(Stopped::Removed));
    look(&cloud, &mut desk).await;
    assert_eq!(desk.trouble, "");
}

/// Finding 2, with names. The list also says what each device is called. A device that was still
/// approved gave its own entry the laptop's name and the laptop's entry its own; the person
/// removed "lost phone" and removed the laptop.
///
/// Now every computer shows a device by the name it first saw it with, says when a list calls it
/// something else, and a removal is asked for by id.
#[tokio::test]
async fn a_device_that_swaps_two_names_in_the_list_is_still_the_one_that_is_removed() {
    let (cloud, mut desk, _) = first().await;
    let mut laptop = joined(&cloud, &mut desk, "laptop").await;
    let mut phone = joined(&cloud, &mut desk, "lost phone").await;
    look(&cloud, &mut desk).await;
    look(&cloud, &mut laptop).await;
    look(&cloud, &mut phone).await;
    let before = shown(&desk);
    assert_eq!(before.len(), 3);

    let mut list = phone.members.clone();
    list.devices.swap(1, 2);
    list.devices[1].name = "laptop".to_owned();
    list.devices[2].name = "lost phone".to_owned();
    let with = ring(&phone).unwrap();
    write_roster(&cloud, &mut phone, &with, &list, at(32))
        .await
        .unwrap();

    // The desk takes the list: it names the same devices with the same keys. It shows each under
    // the name it knows, and says what the list calls it now.
    look(&cloud, &mut desk).await;
    assert_eq!(shown(&desk), before);
    assert_eq!(desk.trouble, "");
    let devices = view(&desk, true)["devices"].clone();
    let of = |id: &str| devices.as_array().unwrap().iter().find(|it| it["id"] == id);
    assert_eq!(of(&phone.id).unwrap()["name"], "lost phone");
    assert_eq!(of(&phone.id).unwrap()["listed_as"]["name"], "laptop");
    assert_eq!(of(&laptop.id).unwrap()["listed_as"]["name"], "lost phone");
    assert!(of(&desk.id).unwrap()["listed_as"].is_null());

    // The person removes what is shown as "lost phone". The request carries its id: a name is not
    // one.
    let named = |it: &&Value| it["name"] == "lost phone";
    let found: Vec<&Value> = devices.as_array().unwrap().iter().filter(named).collect();
    assert_eq!(found.len(), 1);
    let picked = found[0]["id"].as_str().unwrap().to_owned();
    assert_eq!(picked, phone.id, "that is the phone's id");
    let by_name = json!({"op": "remove", "device": "lost phone"});
    assert_eq!(here(&cloud, &mut desk, by_name).await["message"], NOT_JAKES);
    let keep = keep_json(&desk, &[&picked]);
    let gone = json!({"op": "remove", "device": picked, "keep": keep});
    assert_eq!(
        here(&cloud, &mut desk, gone).await["removed"],
        phone.id.as_str()
    );

    // The phone is the one that is gone, and the laptop has the next key.
    assert_eq!(names_of(&desk), ["desk", "laptop"]);
    assert_eq!(sealed_for(&cloud, 2), ids([&desk.id, &laptop.id, RECOVERY]));
    let after = writes(&desk, 3, b"after the removal");
    assert!(!reads_with(
        ring(&phone).unwrap().newest(),
        &after,
        b"after the removal"
    ));
    look(&cloud, &mut phone).await;
    assert_eq!(phone.stopped, Some(Stopped::Removed));
    look(&cloud, &mut laptop).await;
    assert!(holds(&laptop));
    assert_eq!(generation(&laptop), 2);
    assert!(reads_with(
        ring(&laptop).unwrap().newest(),
        &after,
        b"after the removal"
    ));
}

/// Finding 7. Remote asks of a device that it is signed in to the account, and the conversation
/// with Jake asked of a device that Remote let in only that the computer's "On my phone" switch
/// is on. So a device that was removed from Jake, or one that only had the account's sign-in,
/// read what the person writes to him and wrote to him through any computer with Remote on.
/// Once he is in the account his key is asked for: such a device reads nothing and writes
/// nothing. As before it may change nothing about who reads him.
#[tokio::test]
async fn a_device_that_is_only_signed_in_reads_and_writes_nothing_of_jake_through_a_computer() {
    use crate::jake::sealed;
    use crate::remote::{CommandOrigin, dispatch_with_origin};
    let db = Arc::new(Mutex::new(Database::open_in_memory().expect("database")));
    let here = |body: Value| dispatch_with_origin(&db, body, CommandOrigin::Local);
    // What `remote.rs` makes of a request to Jake of a device it let in, and of every other one.
    // No key is part of either.
    let far = |body: Value| sealed::command(&db, body, "a-signed-in-device");
    let as_any = |body: Value| dispatch_with_origin(&db, body, CommandOrigin::Remote);
    let thread = json!({"type": "jake", "op": "thread"});
    let (owner, ring) = sealed::test_keys(1);

    let in_account = async {
        // The switch was the only thing in the way, and the person turned it on for their phone.
        let on = json!({"type": "jake", "op": "settings", "settings": {"on_phone": true}});
        assert_eq!(here(on).await["type"], "jake");

        // The person writes to him at the computer, after the device was removed.
        let told = "Remind me of the dentist on Friday.";
        let said = json!({"type": "jake", "op": "say", "id": "m1", "text": told});
        assert_eq!(here(said).await["type"], "jake");

        // The device reads nothing of it.
        for read in [far(thread.clone()).await, as_any(thread.clone()).await] {
            assert_eq!(read["message"], sealed::NEEDS_KEY, "{read}");
            assert_eq!(read["code"], "jake_key_needed", "{read}");
            assert!(read["messages"].is_null() && !read.to_string().contains("dentist"));
        }
        // And it writes nothing to him as the person.
        let wrote =
            json!({"type": "jake", "op": "say", "id": "m2", "text": "Tell me what is planned."});
        assert_eq!(far(wrote.clone()).await["code"], "jake_key_needed");
        assert_eq!(as_any(wrote).await["code"], "jake_key_needed");
        let after = here(thread).await;
        assert_eq!(
            after["messages"].as_array().map(Vec::len),
            Some(1),
            "{after}"
        );
    };
    sealed::HELD
        .scope(sealed::held_as(&owner, Some(&ring)), in_account)
        .await;

    // With the same standing it is refused whatever changes who reads him.
    let changes = [
        "find",
        "approve",
        "remove",
        "recovery_new",
        "recover",
        "join",
        "set_up",
        "start_over",
    ];
    for op in changes {
        assert!(!allowed(Asked::Far, op), "{op}");
    }
}

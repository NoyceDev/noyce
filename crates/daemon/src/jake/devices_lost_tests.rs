//! After "I lost a device": the lost one still has Jake's key and can sign in again. Here it does
//! everything the account lets a device with the key do, and a computer that was there before
//! takes none of it without the person.

use super::*;

/// The person says that these of Jake's devices were lost.
fn lose(cloud: &Fake, ids: &[&str]) {
    let mut world = cloud.world();
    world.lost.step += 1;
    let ids = ids.iter().map(|it| (*it).to_owned());
    world.lost.jake_devices.extend(ids);
}

/// The desk, the tower, a phone and the laptop that gets lost. All of them know each other.
struct House {
    cloud: Fake,
    desk: State,
    tower: State,
    phone: State,
    laptop: State,
}

async fn house() -> House {
    let (cloud, mut desk, _) = first().await;
    let mut tower = joined(&cloud, &mut desk, "tower").await;
    let mut phone = joined(&cloud, &mut desk, "phone").await;
    let laptop = joined(&cloud, &mut desk, "laptop").await;
    for it in [&mut desk, &mut tower, &mut phone] {
        look(&cloud, it).await;
        assert_eq!(names_of(it), ["desk", "tower", "phone", "laptop"]);
    }
    House {
        cloud,
        desk,
        tower,
        phone,
        laptop,
    }
}

/// The lost one, or a device it let in, follows a key without asking anybody.
fn follows_any(state: &mut State, by: &str) {
    state.lost.step = i64::MAX;
    state.known.trust(by);
}

/// Whose yes counts on a computer.
fn sure(state: &State) -> Vec<String> {
    let all = state.sure(&state.members);
    let others = all.iter().filter(|it| it.id() != state.id);
    others.map(|it| it.id().to_owned()).collect()
}

/// Whether a computer stayed with the key it had, and whom it asks the person about.
fn stays(state: &State) -> Option<&str> {
    assert_eq!(state.stopped, Some(Stopped::Cannot));
    assert_eq!(generation(state), 1, "it keeps its key and took no other");
    state.asks.as_ref().map(|it| it.id.as_str())
}

/// Presses "Take it off" at the computer, sees who stays, and says yes to `keep`.
async fn takes_off(cloud: &Fake, computer: &mut State, id: &str, keep: &[&str]) -> Value {
    let asked = here(cloud, computer, json!({"op": "remove", "device": id})).await;
    let shown = asked["confirm"]["staying"].as_array().expect("who stays");
    let keep: Value = shown
        .iter()
        .filter(|it| keep.contains(&it["id"].as_str().expect("id")))
        .map(|it| json!({"id": it["id"], "key": it["key"]}))
        .collect();
    here(
        cloud,
        computer,
        json!({"op": "remove", "device": id, "keep": keep}),
    )
    .await
}

#[tokio::test]
async fn a_key_the_lost_device_makes_waits_for_the_person() {
    // Whether the computer heard of the loss before that key was there, or finds both at once.
    for heard in [true, false] {
        let mut it = house().await;
        lose(&it.cloud, &[&it.laptop.id]);
        if heard {
            look(&it.cloud, &mut it.desk).await;
            assert!(holds(&it.desk));
        }
        removes(&it.cloud, &mut it.laptop, &it.phone.id)
            .await
            .expect("the account takes it");
        assert_eq!(generation(&it.laptop), 2);
        for computer in [&mut it.desk, &mut it.tower] {
            look(&it.cloud, computer).await;
            assert_eq!(stays(computer), Some(it.laptop.id.as_str()));
            assert!(!sure(computer).contains(&it.laptop.id));
            // Looking again changes nothing, and it looks again soon.
            look(&it.cloud, computer).await;
            assert_eq!(stays(computer), Some(it.laptop.id.as_str()));
            assert!(waits(computer));
        }
        assert!(sure(&it.desk).contains(&it.tower.id));
        let view = here(&it.cloud, &mut it.desk, json!({"op": "look"})).await;
        assert_eq!(view["state"], "cannot");
        assert_eq!(
            (
                view["asks"]["name"].as_str(),
                view["asks"]["lost"].as_bool()
            ),
            (Some("laptop"), Some(true))
        );
    }
}

#[tokio::test]
async fn a_device_the_lost_one_let_in_counts_no_more_than_the_lost_one() {
    for heard in [true, false] {
        let mut it = house().await;
        lose(&it.cloud, &[&it.laptop.id]);
        if heard {
            look(&it.cloud, &mut it.desk).await;
        }
        let mut planted = joined(&it.cloud, &mut it.laptop, "flex-pilot-vcn").await;
        if heard {
            // It is on the list now, so the computer sees it, and is not sure of it.
            look(&it.cloud, &mut it.desk).await;
            assert!(names_of(&it.desk).contains(&"flex-pilot-vcn"));
            assert!(!sure(&it.desk).contains(&planted.id));
        }
        // No list names a lost device after this.
        removes(&it.cloud, &mut planted, &it.laptop.id)
            .await
            .expect("the account takes it");
        for computer in [&mut it.desk, &mut it.tower] {
            look(&it.cloud, computer).await;
            assert_eq!(stays(computer), Some(planted.id.as_str()));
            assert!(!sure(computer).contains(&planted.id));
        }
        // It takes the step itself too, for whatever that may bring.
        lose(&it.cloud, &[&it.phone.id]);
        look(&it.cloud, &mut it.desk).await;
        assert_eq!(stays(&it.desk), Some(planted.id.as_str()));
        assert!(!sure(&it.desk).contains(&planted.id));
    }
}

#[tokio::test]
async fn the_person_s_own_devices_go_on_without_a_question() {
    let mut it = house().await;
    lose(&it.cloud, &[&it.laptop.id]);
    look(&it.cloud, &mut it.desk).await;
    removes(&it.cloud, &mut it.desk, &it.laptop.id)
        .await
        .expect("removed");
    // The tower was off all the time.
    for other in [&mut it.tower, &mut it.phone] {
        look(&it.cloud, other).await;
        assert!(holds(other) && other.asks.is_none());
        assert_eq!(generation(other), 2);
        assert_eq!(names_of(other), ["desk", "tower", "phone"]);
        assert!(sure(other).contains(&it.desk.id));
    }
    // The other way round as well.
    removes(&it.cloud, &mut it.tower, &it.phone.id)
        .await
        .expect("removed");
    look(&it.cloud, &mut it.desk).await;
    assert!(holds(&it.desk));
    assert_eq!(generation(&it.desk), 3);
}

#[tokio::test]
async fn when_it_is_not_known_which_one_was_lost_every_key_waits() {
    let mut it = house().await;
    lose(&it.cloud, &[UNNAMED]);
    removes(&it.cloud, &mut it.laptop, &it.phone.id)
        .await
        .expect("the account takes it");
    look(&it.cloud, &mut it.desk).await;
    assert_eq!(stays(&it.desk), Some(it.laptop.id.as_str()));
    assert_eq!(sure(&it.desk), Vec::<String>::new());
}

#[tokio::test]
async fn the_lost_device_cannot_take_a_computer_s_keys_away() {
    // By a next key without the computer.
    let mut it = house().await;
    lose(&it.cloud, &[&it.laptop.id]);
    removes(&it.cloud, &mut it.laptop, &it.desk.id)
        .await
        .expect("the account takes it");
    look(&it.cloud, &mut it.desk).await;
    assert_eq!(stays(&it.desk), None);

    // By a list of the same key without it.
    let mut it = house().await;
    lose(&it.cloud, &[&it.laptop.id]);
    look(&it.cloud, &mut it.laptop).await;
    let (_, keys) = ready(&it.laptop).expect("the lost one has the key");
    let without = it.laptop.members.without(&it.desk.id);
    let (list, _) = seal_roster(&it.laptop, &keys, &without).expect("list");
    let shown = proof(&it.laptop, &keys).expect("proof");
    it.cloud
        .put_roster(&shown, &list, None)
        .await
        .expect("the account takes it");
    look(&it.cloud, &mut it.desk).await;
    assert_eq!(stays(&it.desk), None);

    // One the person took off at another computer has no keys any more, as always.
    let mut it = house().await;
    lose(&it.cloud, &[&it.laptop.id]);
    look(&it.cloud, &mut it.desk).await;
    removes(&it.cloud, &mut it.desk, &it.tower.id)
        .await
        .expect("removed");
    look(&it.cloud, &mut it.tower).await;
    assert_eq!(it.tower.stopped, Some(Stopped::Removed));
    assert!(ring(&it.tower).is_none());
}

#[tokio::test]
async fn taking_it_off_at_the_computer_ends_it_everywhere() {
    let mut it = house().await;
    lose(&it.cloud, &[&it.laptop.id]);
    let planted = joined(&it.cloud, &mut it.laptop, "flex-pilot-vcn").await;
    removes(&it.cloud, &mut it.laptop, &it.phone.id)
        .await
        .expect("the account takes it");
    look(&it.cloud, &mut it.desk).await;
    look(&it.cloud, &mut it.tower).await;

    // The question shows what the lost one planted, and until the answer nothing changed here.
    let laptop = it.laptop.id.clone();
    let ask = json!({"op": "remove", "device": laptop});
    let asked = here(&it.cloud, &mut it.desk, ask).await;
    assert!(asked["confirm"].to_string().contains("flex-pilot-vcn"));
    assert_eq!(stays(&it.desk), Some(laptop.as_str()));

    let stay = [it.desk.id.clone(), it.tower.id.clone()];
    let reply = takes_off(&it.cloud, &mut it.desk, &laptop, &[&stay[0], &stay[1]]).await;
    assert_eq!(reply["removed"], laptop.as_str(), "{reply}");
    assert!(holds(&it.desk) && it.desk.asks.is_none());
    assert_eq!(
        (generation(&it.desk), names_of(&it.desk)),
        (3, vec!["desk", "tower"])
    );
    // The tower follows both keys: the newer one is from a device it is sure of.
    look(&it.cloud, &mut it.tower).await;
    assert!(holds(&it.tower) && it.tower.asks.is_none());
    assert_eq!(generation(&it.tower), 3);
    for out in [&laptop, &planted.id] {
        assert!(!sealed_for(&it.cloud, 3).contains(out));
        assert!(!sure(&it.tower).contains(out) && !sure(&it.desk).contains(out));
    }
}

#[tokio::test]
async fn a_key_the_person_did_make_is_taken_after_one_yes() {
    let mut it = house().await;
    // Whoever has the laptop says that the tower is the lost one.
    lose(&it.cloud, &[&it.laptop.id]);
    lose(&it.cloud, &[&it.tower.id]);
    look(&it.cloud, &mut it.desk).await;
    removes(&it.cloud, &mut it.tower, &it.laptop.id)
        .await
        .expect("removed");
    look(&it.cloud, &mut it.desk).await;
    assert_eq!(stays(&it.desk), Some(it.tower.id.as_str()));

    // An answer to another question is no answer to this one.
    let other = json!({"op": "trust", "device": it.laptop.id});
    let reply = here(&it.cloud, &mut it.desk, other).await;
    assert_eq!(reply["message"], NOT_ASKED);
    assert_eq!(stays(&it.desk), Some(it.tower.id.as_str()));

    let yes = json!({"op": "trust", "device": it.tower.id});
    let reply = here(&it.cloud, &mut it.desk, yes).await;
    assert_eq!(
        (reply["state"].as_str(), &reply["asks"]),
        (Some("ready"), &Value::Null)
    );
    assert_eq!(generation(&it.desk), 2);
    assert!(sure(&it.desk).contains(&it.tower.id));
}

#[tokio::test]
async fn a_key_of_a_device_that_left_itself_off_its_list_is_answered_as_any_other() {
    let mut it = house().await;
    let laptop = it.laptop.id.clone();
    lose(&it.cloud, &[&laptop]);
    // It makes the next key for the others and writes that it left. It may have kept that key.
    removes(&it.cloud, &mut it.laptop, &laptop)
        .await
        .expect("the account takes it");
    look(&it.cloud, &mut it.desk).await;
    assert_eq!(stays(&it.desk), Some(laptop.as_str()));
    // This computer took the same device off once before, and somebody let it in again.
    it.desk.finished = Some(("remove".to_owned(), laptop.clone()));

    let nobody = json!({"op": "remove", "device": "f".repeat(32)});
    let reply = here(&it.cloud, &mut it.desk, nobody).await;
    assert_eq!(reply["message"], NOT_JAKES);
    assert_eq!(stays(&it.desk), Some(laptop.as_str()));

    let stay = [it.desk.id.clone(), it.tower.id.clone(), it.phone.id.clone()];
    let keep: Vec<&str> = stay.iter().map(String::as_str).collect();
    let reply = takes_off(&it.cloud, &mut it.desk, &laptop, &keep).await;
    assert_eq!(reply["removed"], laptop.as_str(), "{reply}");
    assert!(holds(&it.desk) && it.desk.asks.is_none());
    assert_eq!(
        (generation(&it.desk), names_of(&it.desk)),
        (3, vec!["desk", "tower", "phone"])
    );
    assert!(!sealed_for(&it.cloud, 3).contains(&laptop));
    look(&it.cloud, &mut it.tower).await;
    assert!(holds(&it.tower) && it.tower.asks.is_none());
    assert_eq!(generation(&it.tower), 3);
}

#[tokio::test]
async fn staying_when_another_one_is_taken_off_makes_no_device_count() {
    // The account names the lost one, or had no room for its name.
    for named in [true, false] {
        let mut it = house().await;
        let laptop = it.laptop.id.clone();
        lose(&it.cloud, &[if named { laptop.as_str() } else { UNNAMED }]);
        let planted = joined(&it.cloud, &mut it.laptop, "flex-pilot-vcn").await;
        look(&it.cloud, &mut it.desk).await;

        // The question says which one was lost, and only until the person said that it is back.
        let ask = json!({"op": "remove", "device": it.phone.id});
        let asked = here(&it.cloud, &mut it.desk, ask).await;
        let lost = if named { json!([laptop]) } else { json!([]) };
        assert_eq!(asked["confirm"]["lost"], lost);

        // The person takes the phone off, and leaves everybody else as they are.
        removes(&it.cloud, &mut it.desk, &it.phone.id)
            .await
            .expect("removed");
        assert_eq!(generation(&it.desk), 2);
        for other in [&laptop, &planted.id] {
            assert!(it.desk.members.member(other).is_some());
            assert!(!sure(&it.desk).contains(other));
        }
        assert_eq!(sure(&it.desk).contains(&it.tower.id), named);
        follows_any(&mut it.laptop, &it.desk.id);
        look(&it.cloud, &mut it.laptop).await;
        removes(&it.cloud, &mut it.laptop, &it.tower.id)
            .await
            .expect("the account takes it");
        look(&it.cloud, &mut it.desk).await;
        assert_eq!(it.desk.stopped, Some(Stopped::Cannot));
        assert_eq!(generation(&it.desk), 2);
        assert_eq!(it.desk.asks.as_ref().map(|it| &it.id), Some(&laptop));
    }
}

#[tokio::test]
async fn a_device_that_was_taken_off_counts_nowhere_also_when_somebody_lets_it_in_again() {
    // Whether the desk sees the list without the phone, or is off until the phone is on it again.
    for saw in [true, false] {
        let mut it = house().await;
        lose(&it.cloud, &[&it.laptop.id]);
        for computer in [&mut it.desk, &mut it.tower] {
            look(&it.cloud, computer).await;
            assert!(sure(computer).contains(&it.phone.id));
        }
        // The planted one stays ticked by mistake. The phone goes with the laptop, unticked.
        let phone = it
            .phone
            .members
            .member(&it.phone.id)
            .expect("phone")
            .clone();
        let mut planted = joined(&it.cloud, &mut it.laptop, "flex-pilot-vcn").await;
        look(&it.cloud, &mut it.tower).await;
        let stay = [it.desk.id.clone(), it.tower.id.clone(), planted.id.clone()];
        let keep: Vec<&str> = stay.iter().map(String::as_str).collect();
        let laptop = it.laptop.id.clone();
        let reply = takes_off(&it.cloud, &mut it.tower, &laptop, &keep).await;
        assert_eq!(reply["removed"], laptop.as_str(), "{reply}");
        assert!(!it.tower.known.trusts(&phone.id));
        if saw {
            look(&it.cloud, &mut it.desk).await;
            assert!(!it.desk.known.trusts(&phone.id));
        }

        // The planted one writes the phone onto the list again.
        follows_any(&mut planted, &it.tower.id);
        look(&it.cloud, &mut planted).await;
        let (_, keys) = ready(&planted).expect("the planted one has the key");
        let again = planted.members.with(phone.clone()).expect("room");
        let (list, _) = seal_roster(&planted, &keys, &again).expect("list");
        let shown = proof(&planted, &keys).expect("proof");
        it.cloud
            .put_roster(&shown, &list, None)
            .await
            .expect("the account takes it");
        for computer in [&mut it.desk, &mut it.tower] {
            look(&it.cloud, computer).await;
            assert!(holds(computer));
            assert!(computer.members.member(&phone.id).is_some());
            assert!(!sure(computer).contains(&phone.id), "saw: {saw}");
        }
        assert!(sure(&it.desk).contains(&it.tower.id));
    }
}

#[tokio::test]
async fn a_device_that_is_being_taken_off_does_not_count_while_the_account_is_away() {
    let mut it = house().await;
    lose(&it.cloud, &[&it.laptop.id]);
    look(&it.cloud, &mut it.desk).await;
    assert!(sure(&it.desk).contains(&it.phone.id));
    let away = Between::once(&it.cloud, "remove", Lost::Request);
    let said = refused(removes(&away, &mut it.desk, &it.phone.id).await);
    assert_eq!(said, PENDING);
    assert_eq!(sure(&it.desk), [it.tower.id.as_str()]);
}

#[tokio::test]
async fn a_device_let_in_since_counts_only_where_the_person_let_it_in() {
    let mut it = house().await;
    lose(&it.cloud, &[&it.laptop.id]);
    let mut new = joined(&it.cloud, &mut it.desk, "new laptop").await;
    // It learned from the desk whom to be sure of, and the lost one is not among them.
    let known = sure(&new);
    assert!(known.contains(&it.desk.id) && known.contains(&it.tower.id));
    assert!(!known.contains(&it.laptop.id));

    removes(&it.cloud, &mut new, &it.laptop.id)
        .await
        .expect("removed");
    look(&it.cloud, &mut it.desk).await;
    assert!(holds(&it.desk));
    assert_eq!(generation(&it.desk), 2);
    look(&it.cloud, &mut it.tower).await;
    assert_eq!(stays(&it.tower), Some(new.id.as_str()));
    // The next key of a computer the tower knows takes the one before along.
    removes(&it.cloud, &mut it.desk, &it.phone.id)
        .await
        .expect("removed");
    look(&it.cloud, &mut it.tower).await;
    assert!(holds(&it.tower) && it.tower.asks.is_none());
    assert_eq!(generation(&it.tower), 3);
}

#[tokio::test]
async fn what_the_desk_wrote_before_the_loss_makes_nobody_sure_of_the_lost_one() {
    let mut it = house().await;
    clock(&it.cloud, 0);
    let mut new = device();
    let code = begin(&it.cloud, &mut new, &me("new laptop"), at(0))
        .await
        .expect("code");
    approve(&it.cloud, &mut it.desk, &code, at(1))
        .await
        .expect("approved");
    // The desk let the laptop in itself, so it is sure of it, and wrote that down for the new one.
    assert!(it.desk.known.trusts(&it.laptop.id));
    lose(&it.cloud, &[&it.laptop.id]);
    look(&it.cloud, &mut new).await;
    assert!(holds(&new));
    let known = sure(&new);
    assert!(known.contains(&it.desk.id) && !known.contains(&it.laptop.id));
}

#[tokio::test]
async fn an_account_where_nothing_was_lost_asks_nobody() {
    let mut it = house().await;
    let mut new = joined(&it.cloud, &mut it.desk, "new laptop").await;
    removes(&it.cloud, &mut new, &it.laptop.id)
        .await
        .expect("removed");
    look(&it.cloud, &mut it.tower).await;
    assert!(holds(&it.tower));
    assert_eq!(generation(&it.tower), 2);
    removes(&it.cloud, &mut new, &it.tower.id)
        .await
        .expect("removed");
    look(&it.cloud, &mut it.tower).await;
    assert_eq!(it.tower.stopped, Some(Stopped::Removed));
}

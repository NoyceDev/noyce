//! Who has Jake, played with whole computers against an account that is as the migrations make it.
//! Time moves only here, so ten minutes take no time and every second is looked at.

use super::super::accounts;
use super::super::stand_in::{Cloud, Computer, id, on_its_own, run, seat, until};
use super::*;
use noyce_core::jake::keyring::Keyring;
use noyce_core::jake::vault::JakeKey;
use noyce_core::jake::{EventSource, OutboxState, TaskStatus, Template, TrustedAction};
use noyce_store::{JakeTask, OutboxRow};
use std::sync::atomic::Ordering;

/// A name of a test, as cargo has it.
macro_rules! alone {
    ($name:literal) => {
        if !on_its_own(concat!("jake::house::tests::", $name)) {
            return;
        }
    };
}

/// Two computers and a phone, with Jake on the first one and everything in the account.
async fn two() -> (Arc<Cloud>, Computer, Computer) {
    let cloud = Cloud::new(3, 1);
    let one = Computer::new(&cloud, 1, 3, 1).await;
    let two = Computer::new(&cloud, 2, 3, 1).await;
    one.hears("first").await;
    run(&cloud, &[&one], 3).await;
    run(&cloud, &[&one, &two], 10).await;
    assert!(one.house.here() && !two.house.here());
    assert!(two.knows("first").await);
    (cloud, one, two)
}

fn standings(of: &[&Computer]) -> Vec<Standing> {
    of.iter().map(|it| it.house.standing()).collect()
}

#[tokio::test]
async fn without_an_account_he_is_here_and_nobody_is_asked_anything() {
    alone!("without_an_account_he_is_here_and_nobody_is_asked_anything");
    let cloud = Cloud::new(1, 0);
    let one = Computer::new(&cloud, 1, 1, 0).await;
    assert!(!one.house.here(), "nobody knows before the first look");
    one.sit(Seat::SignedOut);
    run(&cloud, &[&one], 1).await;
    assert!(one.house.here() && one.house.may_begin() && one.house.alone());
    one.hears("m1").await;
    run(&cloud, &[&one], 7_200).await;
    assert!(one.house.here() && !one.house.must_end());
    assert_eq!(cloud.asked(&id(1)), [""; 0]);
    assert_eq!(
        (one.world.count("begin"), one.world.count("set_up")),
        (1, 0)
    );
    assert_eq!(one.house.own_id(), "");
    assert!(
        one.house
            .about_to_send(&["row/jake_task/1".into()])
            .await
            .is_ok()
    );
    assert!(one.house.write("projects", json!([])).await.is_err());
}

#[tokio::test]
async fn the_only_computer_only_looks_and_more_often_with_a_phone() {
    alone!("the_only_computer_only_looks_and_more_often_with_a_phone");
    for phones in [0, 1] {
        let cloud = Cloud::new(1 + phones, phones);
        let one = Computer::new(&cloud, 1, 1 + phones, phones).await;
        one.hears("m1").await;
        run(&cloud, &[&one], 5).await;
        assert_eq!(standings(&[&one]), [Standing::Alone]);
        assert!(cloud.read().contains_key("row/jake_message/m1"));
        cloud.asked(&id(1));
        let position = cloud.kept().position;
        run(&cloud, &[&one], 600).await;
        let asked = cloud.asked(&id(1));
        let looks = if phones == 0 { 5 } else { 20 };
        assert_eq!(
            asked,
            vec!["noyce_jake_home"; looks],
            "ten minutes with {phones} phones"
        );
        assert_eq!(cloud.kept().position, position);
        // Without a connection he goes on, for as long as it takes.
        one.cut(true);
        run(&cloud, &[&one], 3_600).await;
        assert!(one.house.here() && one.house.may_begin() && !one.house.must_end());
        assert!(one.house.shown()["trouble"].is_null());
        one.hears("m2").await;
        one.cut(false);
        run(&cloud, &[&one], 120).await;
        assert!(cloud.read().contains_key("row/jake_message/m2"));
    }
}

#[tokio::test]
async fn a_computer_that_waits_asks_one_small_question_every_ten_seconds() {
    alone!("a_computer_that_waits_asks_one_small_question_every_ten_seconds");
    let (cloud, one, two) = two().await;
    run(&cloud, &[&one, &two], 3).await;
    let _ = (cloud.asked(&id(1)), cloud.asked(&id(2)));
    let position = cloud.kept().position;
    run(&cloud, &[&one, &two], 600).await;
    assert_eq!(cloud.asked(&id(2)), vec!["noyce_jake_home"; 60]);
    assert_eq!(cloud.asked(&id(1)), vec!["noyce_jake_beat"; 60]);
    assert_eq!(cloud.kept().position, position);
    assert_eq!(
        standings(&[&one, &two]),
        [Standing::Holder, Standing::Standby]
    );
    assert!(two.house.next_in_line() && !one.house.next_in_line());
    assert_eq!((one.house.own_id(), two.house.own_id()), (id(1), id(2)));
}

#[tokio::test]
async fn it_asks_every_three_seconds_only_while_something_may_change_soon() {
    alone!("it_asks_every_three_seconds_only_while_something_may_change_soon");
    let (cloud, one, two) = two().await;
    let asks = async |on: &[&Computer], secs| {
        cloud.asked(&id(2));
        run(&cloud, on, secs).await;
        cloud.asked(&id(2)).len()
    };
    assert_eq!(asks(&[&one, &two], 60).await, 6, "quiet");
    // The person opens his chat here.
    two.house.looked();
    let often = asks(&[&one, &two], 60).await;
    assert!((19..=21).contains(&often), "{often} while they look");
    run(&cloud, &[&one, &two], 10).await;
    assert_eq!(asks(&[&one, &two], 60).await, 6, "quiet again");
    // The one that has him missed a word.
    let often = asks(&[&two], 30).await;
    assert!((5..=11).contains(&often), "{often} while it is silent");
    until(&cloud, &[&two], async || two.house.here()).await;
    // A better one is back, and asks for him while he is busy: often at first, not for hours.
    two.world.busy.store(true, Ordering::Relaxed);
    let one = one.again().await;
    run(&cloud, &[&one, &two], 100).await;
    cloud.asked(&id(1));
    run(&cloud, &[&one, &two], 300).await;
    assert_eq!(cloud.asked(&id(1)).len(), 30);
}

/// The order holds although each looks at another moment, and nobody waits for the one that left.
#[tokio::test]
async fn given_back_he_goes_to_the_best_one_that_is_on() {
    alone!("given_back_he_goes_to_the_best_one_that_is_on");
    for at in 0..10 {
        for on in [true, false] {
            let cloud = Cloud::new(4, 1);
            let one = Computer::new(&cloud, 1, 4, 1).await;
            one.hears("first").await;
            run(&cloud, &[&one], 3).await;
            let two = Computer::new(&cloud, 2, 4, 1).await;
            run(&cloud, &[&one, &two], at).await;
            let three = Computer::new(&cloud, 3, 4, 1).await;
            run(&cloud, &[&one, &two, &three], 70).await;
            one.house.stop().await;
            if on {
                let secs = until(&cloud, &[&two, &three], async || two.house.here()).await;
                assert!(secs <= 12, "{secs} seconds");
                run(&cloud, &[&two, &three], 60).await;
                assert_eq!(standings(&[&three]), [Standing::Standby]);
                assert_eq!(cloud.kept().epoch, 2, "he moved once");
            } else {
                let secs = until(&cloud, &[&three], async || three.house.here()).await;
                assert!((15..=27).contains(&secs), "{secs} seconds");
            }
        }
    }
}

#[tokio::test]
async fn what_changes_is_in_the_account_within_two_seconds_and_soon_on_the_others() {
    alone!("what_changes_is_in_the_account_within_two_seconds_and_soon_on_the_others");
    let (cloud, one, two) = two().await;
    one.hears("m1").await;
    run(&cloud, &[&one, &two], 2).await;
    assert!(cloud.read().contains_key("row/jake_message/m1"));
    run(&cloud, &[&one, &two], 9).await;
    assert!(two.knows("m1").await);
    // Where the person looks it is there sooner.
    two.house.looked();
    run(&cloud, &[&one, &two], 3).await;
    one.hears("m3").await;
    run(&cloud, &[&one, &two], 5).await;
    assert!(two.knows("m3").await);
    // Also what nobody announced.
    one.db
        .lock()
        .await
        .jake_add_message("m2", "m2", Utc::now())
        .unwrap();
    run(&cloud, &[&one, &two], 75).await;
    assert!(two.knows("m2").await);
}

#[tokio::test]
async fn a_computer_that_dies_is_followed_within_45_seconds() {
    alone!("a_computer_that_dies_is_followed_within_45_seconds");
    for at in 0..10 {
        let (cloud, one, two) = two().await;
        run(&cloud, &[&one, &two], at).await;
        one.hears("last").await;
        run(&cloud, &[&one, &two], 2).await;
        drop(one);
        let secs = until(&cloud, &[&two], async || two.house.here()).await;
        assert!((20..=45).contains(&secs), "{secs} seconds");
        assert!(two.knows("last").await);
        assert_eq!(
            (two.world.count("arrive"), two.world.count("begin")),
            (1, 1)
        );
    }
}

/// `run` looks every second that never both have him.
#[tokio::test]
async fn a_computer_without_a_connection_stops_before_the_next_one_starts() {
    alone!("a_computer_without_a_connection_stops_before_the_next_one_starts");
    for at in 0..10 {
        let (cloud, one, two) = two().await;
        run(&cloud, &[&one, &two], at).await;
        one.cut(true);
        let quiet = until(&cloud, &[&one, &two], async || !one.house.may_begin()).await;
        let ends = quiet + until(&cloud, &[&one, &two], async || one.house.must_end()).await;
        assert!(quiet <= 20 && ends <= 25, "{quiet} and {ends} seconds");
        let begins = ends + until(&cloud, &[&one, &two], async || two.house.here()).await;
        // What he ran has five seconds to be gone.
        assert!(begins > ends + 5 && begins <= 45, "{begins} seconds");
        let (on, why) = one.house.elsewhere();
        assert!(on.is_none() && why.as_deref() == Some(UNREACHED), "{why:?}");
        // What it did not get out is not lost: he is read back first, then it is written.
        two.world.busy.store(true, Ordering::Relaxed);
        one.cut(false);
        run(&cloud, &[&one, &two], 10).await;
        assert_eq!(standings(&[&two]), [Standing::Holder]);
        assert!(one.house.shown()["trouble"].is_null());
    }
}

#[tokio::test]
async fn a_computer_that_slept_does_and_writes_nothing() {
    alone!("a_computer_that_slept_does_and_writes_nothing");
    // The time since Noyce was started stands still in sleep on some systems.
    for stands in [false, true] {
        let (cloud, one, two) = two().await;
        run(&cloud, &[&two], 1).await;
        let night = Duration::from_secs(8 * 3_600);
        if stands {
            *one.world.slept.lock().unwrap() = night;
        }
        cloud.pass(night);
        until(&cloud, &[&two], async || two.house.here()).await;
        two.hears("at night").await;
        run(&cloud, &[&two], 3).await;
        // Its first moment, before it looked at anything.
        assert!(!one.house.here() && !one.house.may_begin() && one.house.must_end());
        one.hears("too late").await;
        let names = ["row/jake_message/too late".to_owned()];
        assert!(one.house.about_to_send(&names).await.is_err());
        assert!(one.house.write("projects", json!([1])).await.is_err());
        one.house.carry().await;
        assert!(!cloud.read().contains_key(&names[0]));
        run(&cloud, &[&one, &two], 5).await;
        assert_eq!(
            standings(&[&one, &two]),
            [Standing::Standby, Standing::Holder]
        );
        assert!(one.knows("at night").await);
    }
}

#[tokio::test]
async fn a_changed_clock_gives_nobody_more_time() {
    alone!("a_changed_clock_gives_nobody_more_time");
    for hours in [-5, 5] {
        let (cloud, one, two) = two().await;
        one.cut(true);
        run(&cloud, &[&one, &two], 3).await;
        *one.world.clock.lock().unwrap() = chrono::Duration::hours(hours);
        *two.world.clock.lock().unwrap() = chrono::Duration::hours(-hours);
        let ends = until(&cloud, &[&one, &two], async || one.house.must_end()).await;
        assert!(ends <= 22, "{ends} seconds");
        until(&cloud, &[&one, &two], async || two.house.here()).await;
        run(&cloud, &[&one, &two], 60).await;
        assert!(two.house.here());

        // With a connection he stays where he is, and both go on asking.
        let (cloud, one, two) = self::two().await;
        *one.world.clock.lock().unwrap() = chrono::Duration::hours(hours);
        *two.world.clock.lock().unwrap() = chrono::Duration::hours(hours);
        run(&cloud, &[&one, &two], 60).await;
        let _ = (cloud.asked(&id(1)), cloud.asked(&id(2)));
        run(&cloud, &[&one, &two], 60).await;
        assert_eq!(
            standings(&[&one, &two]),
            [Standing::Holder, Standing::Standby]
        );
        assert_eq!(cloud.asked(&id(1)).len(), 6);
        assert_eq!(cloud.asked(&id(2)).len(), 6);
    }
}

/// Quit in the second after another computer was let in: it was not looked at since.
#[tokio::test]
async fn a_computer_that_quits_right_after_another_joined_still_gives_him_back() {
    alone!("a_computer_that_quits_right_after_another_joined_still_gives_him_back");
    let cloud = Cloud::new(3, 1);
    let one = Computer::new(&cloud, 1, 1, 0).await;
    one.hears("first").await;
    run(&cloud, &[&one], 3).await;
    assert_eq!(one.house.standing(), Standing::Alone);
    one.sit(Seat::In(Arc::new(seat(1, 3, 1, 1))));
    one.house.stop().await;
    assert!(cloud.kept().released);
}

#[tokio::test]
async fn given_back_he_is_on_the_next_one_within_seconds_with_the_last_word() {
    alone!("given_back_he_is_on_the_next_one_within_seconds_with_the_last_word");
    // The next one is told, or its next look comes.
    for told in [true, false] {
        for at in 0..10 {
            let (cloud, one, two) = two().await;
            run(&cloud, &[&one, &two], at).await;
            one.hears("the last word").await;
            one.house.stop().await;
            assert!(!one.house.here());
            assert_eq!(one.world.count("pack "), 1, "his work goes along");
            assert_eq!(one.world.count("free"), 1);
            if told {
                two.house.called();
            }
            let secs = until(&cloud, &[&two], async || two.house.here()).await;
            assert!(secs <= if told { 2 } else { 12 }, "{secs} seconds");
            assert!(two.knows("the last word").await);
        }
    }

    let (cloud, one, two) = two().await;
    one.house.stop().await;
    until(&cloud, &[&two], async || two.house.here()).await;

    // The first in the person's order gets him back once it is there again, but not in the
    // middle of something.
    two.world.busy.store(true, Ordering::Relaxed);
    run(&cloud, &[&one, &two], 60).await;
    assert_eq!(
        standings(&[&one, &two]),
        [Standing::Standby, Standing::Holder]
    );
    two.world.busy.store(false, Ordering::Relaxed);
    let secs = until(&cloud, &[&one, &two], async || one.house.here()).await;
    assert!(secs <= 12, "{secs} seconds");
    assert_eq!(two.world.count(&format!("pack {}", id(1))), 1);
    run(&cloud, &[&one, &two], 700).await;
    assert!(one.house.here(), "and he stays there");
}

/// A computer that goes to sleep stops, and may wake before it really slept.
#[tokio::test]
async fn a_computer_that_did_not_go_to_sleep_after_all_takes_him_back() {
    alone!("a_computer_that_did_not_go_to_sleep_after_all_takes_him_back");
    let cloud = Cloud::new(3, 1);
    let one = Computer::new(&cloud, 1, 3, 1).await;
    run(&cloud, &[&one], 5).await;
    one.house.stop().await;
    run(&cloud, &[&one], 10).await;
    assert!(!one.house.here(), "the others go first");
    let secs = until(&cloud, &[&one], async || one.house.here()).await;
    assert!(secs <= 20, "{secs} seconds");
    // The only computer never gives him away: without a connection it could not take him back.
    let cloud = Cloud::new(1, 0);
    let one = Computer::new(&cloud, 1, 1, 0).await;
    run(&cloud, &[&one], 5).await;
    one.hears("the last word").await;
    one.house.stop().await;
    assert!(one.house.here() && cloud.read().contains_key("row/jake_message/the last word"));
}

#[tokio::test]
async fn with_stay_on_he_waits_for_the_first_computer() {
    alone!("with_stay_on_he_waits_for_the_first_computer");
    let (cloud, one, two) = two().await;
    let order = |change: fn(&mut JakeSettings)| {
        move |db: &Database| {
            let mut settings = db.jake_settings().unwrap();
            change(&mut settings);
            db.jake_set_settings(&settings).unwrap();
            settings
        }
    };
    let settings = one.change(order(|it| it.stay = true)).await;
    one.house.reorder(&settings);
    run(&cloud, &[&one, &two], 12).await;
    assert!(!two.house.next_in_line());
    let one = {
        cloud.asked(&id(2));
        run(&cloud, &[&two], 3_600).await;
        let asked = cloud.asked(&id(2)).len();
        assert!(
            asked <= 361,
            "it never takes him, so it asks calmly: {asked}"
        );
        assert_eq!(standings(&[&two]), [Standing::Standby]);
        let (on, why) = two.house.elsewhere();
        assert!(on.is_none() && why.unwrap().contains("stays on Device 1"));
        one.again().await
    };
    until(&cloud, &[&one, &two], async || one.house.here()).await;

    // The person puts the other one first: he moves there, and stays.
    let settings = one.change(order(|it| it.machines.reverse())).await;
    one.house.reorder(&settings);
    let secs = until(&cloud, &[&one, &two], async || two.house.here()).await;
    assert!(secs <= 30, "{secs} seconds");
    run(&cloud, &[&one, &two], 700).await;
    assert_eq!(
        standings(&[&one, &two]),
        [Standing::Standby, Standing::Holder]
    );
}

fn draft(state: OutboxState) -> (JakeTask, OutboxRow) {
    let task = JakeTask {
        id: "t1".into(),
        source: EventSource::Github,
        external_id: "acme/shop#7".into(),
        project_id: "p1".into(),
        repo: None,
        ticket_key: "acme/shop#7".into(),
        title: "Fix it".into(),
        body: String::new(),
        url: None,
        template: Template::Fix,
        status: TaskStatus::Drafted,
        wait: None,
        branch: None,
        wanted: None,
        auto_started_at: None,
        started_at: None,
        created_at: Utc::now(),
        updated_at: Utc::now(),
    };
    let row = OutboxRow {
        id: "o1".into(),
        task_id: "t1".into(),
        seq: 0,
        kind: TrustedAction::IssueComment,
        target: "acme/shop#7".into(),
        body: "Done.".into(),
        state,
        commit: None,
        external_ref: None,
        error: None,
        created_at: Utc::now(),
        approved_at: None,
        published_at: None,
    };
    (task, row)
}

/// The steps of `outbox.rs`, killed with each request there is, before and after the account did
/// it, and once more after the service has it. Whoever takes over never finds something that is out
/// as if it still had to be sent.
#[tokio::test]
async fn killed_at_any_step_of_a_send_the_next_one_knows_of_it() {
    alone!("killed_at_any_step_of_a_send_the_next_one_knows_of_it");
    let mut sent_and_seen = 0;
    for request in 0..4 {
        for after in [false, true] {
            let (cloud, one, two) = two().await;
            one.change(|db| {
                let (task, row) = draft(OutboxState::Approved);
                db.jake_save_task(&task).unwrap();
                db.jake_add_outbox(&row).unwrap();
            })
            .await;
            run(&cloud, &[&one, &two], 6).await;
            *one.line.dies.lock().unwrap() = Some((request, after));
            let out = std::sync::atomic::AtomicBool::new(false);
            let sends = async {
                let step = async |from, to| {
                    let at = Utc::now();
                    one.change(|db| db.jake_transition_outbox("o1", from, to, at).unwrap())
                        .await;
                };
                step(OutboxState::Approved, OutboxState::Publishing).await;
                let names = [
                    "row/jake_task/t1".to_owned(),
                    "row/jake_outbox/o1".to_owned(),
                ];
                one.house.about_to_send(&names).await.unwrap();
                out.store(true, Ordering::Relaxed);
                // The machine goes off right here in the last round.
                if request == 3 {
                    return;
                }
                step(OutboxState::Publishing, OutboxState::Published).await;
                while one.second().await {
                    cloud.pass(Duration::from_secs(1));
                }
            };
            tokio::select! {
                () = one.line.dead.notified() => {}
                () = sends => {}
            }
            drop(one);
            until(&cloud, &[&two], async || two.house.here()).await;
            let state = two.db.lock().await.jake_outbox("t1").unwrap()[0].state;
            if out.load(Ordering::Relaxed) {
                assert_ne!(
                    state,
                    OutboxState::Approved,
                    "request {request}, after: {after}"
                );
                sent_and_seen += 1;
            }
        }
    }
    assert!(sent_and_seen >= 4, "it came that far {sent_and_seen} times");
}

#[tokio::test]
async fn who_does_not_have_him_sends_nothing() {
    alone!("who_does_not_have_him_sends_nothing");
    let (cloud, one, two) = two().await;
    let names = ["row/jake_message/first".to_owned()];
    assert!(two.house.about_to_send(&names).await.is_err());
    assert_eq!(
        two.house.write("projects", json!([1])).await.unwrap_err(),
        "Jake is on another computer."
    );
    // Not when the account cannot be asked either: another one may have him by now.
    one.hears("m1").await;
    one.cut(true);
    let names = ["row/jake_message/m1".to_owned()];
    assert!(one.house.here() && one.house.about_to_send(&names).await.is_err());
    one.cut(false);
    assert!(one.house.about_to_send(&names).await.is_ok());
    assert!(cloud.read().contains_key(&names[0]));
    one.house.write("projects", json!([1])).await.unwrap();
    run(&cloud, &[&one, &two], 12).await;
    assert_eq!(two.house.account.read("projects"), Some(json!([1])));
}

/// The account says that half of him was deleted long ago.
#[tokio::test]
async fn an_account_that_leaves_half_of_him_out_empties_no_computer() {
    alone!("an_account_that_leaves_half_of_him_out_empties_no_computer");
    let (cloud, one, two) = two().await;
    for text in ["a", "b", "c"] {
        one.hears(text).await;
    }
    run(&cloud, &[&one, &two], 12).await;
    {
        let mut kept = cloud.kept();
        let mut number = 0;
        kept.items.retain(|_| {
            number += 1;
            number % 2 == 0
        });
        kept.position += 1;
        kept.swept = kept.position;
    }
    let one = one.again().await;
    run(&cloud, &[&two], 12).await;
    assert_eq!(two.house.shown()["trouble"], MISSING);
    run(&cloud, &[&one, &two], 60).await;
    for text in ["a", "b", "c"] {
        assert!(one.knows(text).await && two.knows(text).await, "{text}");
        assert!(
            cloud
                .read()
                .contains_key(&format!("row/jake_message/{text}"))
        );
    }
}

/// Another device takes the phone away while messages wait: one here, one in the account.
#[tokio::test]
async fn nothing_that_waits_is_lost_when_a_device_is_removed() {
    alone!("nothing_that_waits_is_lost_when_a_device_is_removed");
    let sits = |it: &Computer, me, floor| {
        let mut seat = seat(me, 2, 0, 2);
        seat.ring.raise_floor(floor);
        it.sit(Seat::In(Arc::new(seat)));
    };
    let (cloud, one, two) = two().await;
    two.cut(true);
    let say = |text: &str| json!({"kind": "say", "id": text, "text": text});
    two.house.leave(&id(7), say("here")).await.unwrap();
    cloud.leave(2, 21, &say("there"));
    cloud.kept().generation = 2;
    cloud.kept().roster = 2;
    // Nothing older is given up while one waits under the older key.
    sits(&one, 1, 1);
    one.world.full.store(true, Ordering::Relaxed);
    run(&cloud, &[&one, &two], 12).await;
    // It cannot be kept here right now: it waits on, and the person hears of it.
    assert_eq!(cloud.waiting(), 1);
    assert_eq!(one.house.shown()["trouble"], UNREAD);
    one.world.full.store(false, Ordering::Relaxed);
    run(&cloud, &[&one, &two], 12).await;
    assert!(one.knows("there").await && cloud.waiting() == 0);
    assert!(one.house.shown()["trouble"].is_null());
    // The other computer was off for all of it.
    sits(&one, 1, 2);
    sits(&two, 2, 2);
    two.cut(false);
    run(&cloud, &[&one, &two], 40).await;
    for text in ["here", "there"] {
        assert_eq!(one.world.count(&format!("say {text}")), 1);
        assert!(one.knows(text).await && two.knows(text).await, "{text}");
    }
    assert!(cloud.waiting() == 0 && !two.house.account.is_leaving().await);
}

#[tokio::test]
async fn what_is_left_under_an_older_key_is_said_and_needs_no_update() {
    alone!("what_is_left_under_an_older_key_is_said_and_needs_no_update");
    let cloud = Cloud::new(3, 1);
    cloud.write("row/jake_mood/x", Some(&json!({"mood": "new"})), 9);
    let one = Computer::new(&cloud, 1, 3, 1).await;
    run(&cloud, &[&one], 5).await;
    assert_eq!(one.house.shown()["trouble"], NEWER);
    cloud.kept().generation = 2;
    let new = Computer::new(&cloud, 2, 3, 1).await;
    let mut seat = seat(2, 3, 1, 2);
    seat.ring.raise_floor(2);
    new.sit(Seat::In(Arc::new(seat)));
    run(&cloud, &[&new], 5).await;
    assert_eq!(new.house.shown()["trouble"], LATE);
}

/// As long as something waits under an older key that key is still read, and a device that was
/// removed has it.
#[tokio::test]
async fn what_cannot_be_read_holds_an_older_key_for_thirty_days_at_most() {
    alone!("what_cannot_be_read_holds_an_older_key_for_thirty_days_at_most");
    let (cloud, one, _two) = two().await;
    let say = |text: &str| json!({"kind": "say", "id": text, "text": text});
    // One that no Noyce reads, and one that cannot be kept here.
    cloud.leave_as(2, 21, 9, &say("a"));
    cloud.leave(2, 22, &say("b"));
    one.world.full.store(true, Ordering::Relaxed);
    cloud.kept().generation = 2;
    cloud.kept().roster = 2;
    // Under the newest key it holds nothing, and waits for an update for as long as it takes.
    cloud.leave_as(2, 23, 9, &say("c"));
    one.sit(Seat::In(Arc::new(seat(1, 2, 0, 2))));
    run(&cloud, &[&one], 40).await;
    assert!(one.house.here() && cloud.waiting() == 3);
    assert_eq!(one.house.shown()["trouble"], NEWER);
    cloud.pass(Duration::from_secs(29 * 86_400));
    // Noyce is started again, and still knows since when.
    let one = one.again().await;
    until(&cloud, &[&one], async || one.house.here()).await;
    run(&cloud, &[&one], 30).await;
    assert_eq!(cloud.waiting(), 3);
    cloud.pass(Duration::from_secs(86_400));
    run(&cloud, &[&one], 1).await;
    until(&cloud, &[&one], async || one.house.here()).await;
    run(&cloud, &[&one], 30).await;
    let waits: Vec<String> = {
        let kept = cloud.kept();
        let waits = kept.inbox.iter().filter(|it| !it.1);
        waits.map(|it| it.0.id.clone()).collect()
    };
    assert_eq!(waits, [id(23)]);
    // It is not said over by the one that stays.
    assert_eq!(one.house.shown()["trouble"], GIVEN_UP);
    run(&cloud, &[&one], 60).await;
    assert_eq!(one.house.shown()["trouble"], GIVEN_UP);
    assert_eq!(cloud.waiting(), 1);
}

#[tokio::test]
async fn what_waits_for_a_jake_that_was_started_over_is_not_dropped_in_silence() {
    alone!("what_waits_for_a_jake_that_was_started_over_is_not_dropped_in_silence");
    let (cloud, _one, two) = two().await;
    two.cut(true);
    let say = json!({"kind": "say", "id": "m1", "text": "Hi"});
    two.house.leave(&id(7), say).await.unwrap();
    let mut new = seat(2, 2, 0, 1);
    new.ring = Keyring::new(JakeKey::after(1, [5; 32], [5; 32]).unwrap());
    two.sit(Seat::In(Arc::new(new)));
    run(&cloud, &[&two], 1).await;
    assert_eq!(two.house.shown()["trouble"], UNSENT);
}

/// What a phone leaves while every computer is off counts once, however often he is killed over it.
#[tokio::test]
async fn a_message_from_the_phone_counts_once_wherever_it_is_cut_off() {
    alone!("a_message_from_the_phone_counts_once_wherever_it_is_cut_off");
    for request in 0..6 {
        for after in [false, true] {
            for moves in [false, true] {
                let (cloud, one, two) = two().await;
                run(&cloud, &[&one, &two], 6).await;
                cloud.leave(3, 21, &json!({"kind": "say", "id": "late", "text": "Hi"}));
                cloud.leave(3, 22, &json!({"kind": "do", "request": {"op": "tick"}}));
                *one.line.dies.lock().unwrap() = Some((request, after));
                let killed = async || {
                    for _ in 0..40 {
                        cloud.pass(Duration::from_secs(1));
                        if !one.second().await {
                            return true;
                        }
                    }
                    false
                };
                assert!(killed().await, "request {request} came");
                let asked = one.world.count(&format!("ask tick {} true", id(3)));
                let (on, was) = if moves {
                    (two, one)
                } else {
                    (one.again().await, two)
                };
                until(&cloud, &[&on], async || on.house.here()).await;
                run(&cloud, &[&on], 15).await;
                assert_eq!(
                    cloud.waiting(),
                    0,
                    "request {request}, after: {after}, moves: {moves}"
                );
                let there = cloud.read();
                let kept = there
                    .keys()
                    .filter(|it| it.contains("jake_message/late"))
                    .count();
                assert_eq!(kept, 1);
                // A request that was taken and not done is not done twice, never the other way.
                let again = on.world.count(&format!("ask tick {} true", id(3)));
                assert!(
                    asked + again <= if moves { 1 } else { 1 + asked },
                    "{asked} and {again}"
                );
                drop(was);
            }
        }
    }
}

#[tokio::test]
async fn killed_at_any_request_nothing_is_lost_and_nothing_written_twice() {
    alone!("killed_at_any_request_nothing_is_lost_and_nothing_written_twice");
    for request in 0..5 {
        for after in [false, true] {
            let (cloud, one, two) = two().await;
            for it in ["m1", "m2", "m3"] {
                one.hears(it).await;
            }
            *one.line.dies.lock().unwrap() = Some((request, after));
            for _ in 0..40 {
                cloud.pass(Duration::from_secs(1));
                if !one.second().await {
                    break;
                }
            }
            let one = one.again().await;
            until(&cloud, &[&one, &two], async || one.house.here()).await;
            run(&cloud, &[&one, &two], 15).await;
            assert_eq!(
                one.rows().await,
                two.rows().await,
                "request {request}, after: {after}"
            );
            for it in ["m1", "m2", "m3"] {
                assert!(two.knows(it).await);
            }
            let twice = cloud
                .kept()
                .items
                .iter()
                .filter(|it| it.1.version > 1)
                .count();
            // What says what all of it is goes along with every change.
            assert!(twice <= 1, "request {request}, after: {after}");
        }
    }
}

#[tokio::test]
async fn before_the_storage_is_there_he_goes_on_here_and_then_moves_in_by_himself() {
    alone!("before_the_storage_is_there_he_goes_on_here_and_then_moves_in_by_himself");
    let cloud = Cloud::new(1, 0);
    cloud.kept().missing = true;
    let one = Computer::new(&cloud, 1, 1, 0).await;
    one.hears("m1").await;
    run(&cloud, &[&one], 600).await;
    assert!(one.house.here() && one.house.may_begin());
    assert_eq!(standings(&[&one]), [Standing::Off]);
    assert!(
        one.house.shown()["trouble"].is_null(),
        "nothing alarming is said"
    );
    assert_eq!(cloud.asked(&id(1)).len(), 1);
    // Signed in and nobody made his key yet: the same.
    one.sit(Seat::Without);
    run(&cloud, &[&one], 7_300).await;
    assert!(one.house.here() && one.world.count("set_up") >= 2);
    // The owner's morning.
    cloud.kept().missing = false;
    one.sit(Seat::In(Arc::new(seat(1, 1, 0, 1))));
    run(&cloud, &[&one], 5).await;
    assert_eq!(standings(&[&one]), [Standing::Alone]);
    assert!(cloud.read().contains_key("row/jake_message/m1"));
    assert_eq!(one.world.count("arrive first"), 1);
    let one = one.again().await;
    run(&cloud, &[&one], 5).await;
    assert_eq!(one.world.count("arrive first"), 1, "it is said once");
}

/// A server that only runs agents was updated first, and its unused Jake took the place in the
/// account before the one the person talks to.
#[tokio::test]
async fn where_he_is_off_he_does_not_move_into_the_account_first() {
    alone!("where_he_is_off_he_does_not_move_into_the_account_first");
    let cloud = Cloud::new(1, 0);
    let one = Computer::new(&cloud, 1, 1, 0).await;
    one.hears("m1").await;
    one.sit(Seat::Without);
    let turned = async |on: bool| {
        let db = one.db.lock().await;
        let mut settings = db.jake_settings().unwrap();
        settings.enabled = on;
        db.jake_set_settings(&settings).unwrap();
        drop(db);
        one.house.reorder(&settings);
    };
    turned(false).await;
    run(&cloud, &[&one], 7_300).await;
    assert_eq!(one.world.count("set_up"), 0);
    assert!(one.house.here(), "he stays usable on this computer");
    turned(true).await;
    run(&cloud, &[&one], 5).await;
    assert_eq!(
        one.world.count("set_up"),
        1,
        "turned on, he moves in at once"
    );
}

#[tokio::test]
async fn where_two_of_him_meet_the_person_says_which_one_goes_on() {
    alone!("where_two_of_him_meet_the_person_says_which_one_goes_on");
    for keeps in [false, true] {
        let cloud = Cloud::new(2, 0);
        let (one, two) = (
            Computer::new(&cloud, 1, 2, 0).await,
            Computer::new(&cloud, 2, 2, 0).await,
        );
        one.hears("in the account").await;
        two.hears("on this computer").await;
        run(&cloud, &[&one], 5).await;
        for _ in 0..60 {
            cloud.pass(Duration::from_secs(1));
            assert!(one.second().await && two.second().await);
        }
        // Until then each goes on where it is, and neither knows of the other.
        assert_eq!(two.house.shown()["choose"], "which");
        assert!(two.house.here() && !two.knows("in the account").await);
        assert!(
            !cloud
                .read()
                .contains_key("row/jake_message/on this computer")
        );
        assert!(
            one.house.choose(true).await.is_err(),
            "there is nothing to say there"
        );

        two.house.choose(keeps).await.unwrap();
        assert!(!two.house.here());
        run(&cloud, &[&one, &two], 60).await;
        let (stays, goes) = if keeps {
            ("on this computer", "in the account")
        } else {
            ("in the account", "on this computer")
        };
        for it in [&one, &two] {
            assert!(
                it.knows(stays).await && !it.knows(goes).await,
                "keeps: {keeps}"
            );
            assert!(it.house.shown()["choose"].is_null());
        }
        // The other one is not lost.
        let home = std::fs::read_dir(noyce_platform::noyce_home())
            .unwrap()
            .flatten();
        let copies = home.filter(|it| it.file_name().to_string_lossy().starts_with("jake-before-"));
        let copies = copies.map(|it| std::fs::read_to_string(it.path()).unwrap());
        assert!(copies.into_iter().any(|it| it.contains(goes)));
    }
}

/// A computer that only had a copy of him from before he was in the account.
#[tokio::test]
async fn an_old_copy_waits_and_makes_room_without_a_question() {
    alone!("an_old_copy_waits_and_makes_room_without_a_question");
    let cloud = Cloud::new(2, 0);
    let (one, two) = (
        Computer::new(&cloud, 1, 2, 0).await,
        Computer::new(&cloud, 2, 2, 0).await,
    );
    one.hears("new").await;
    run(&cloud, &[&one], 5).await;
    two.hears("old").await;
    two.world.copy.store(true, Ordering::Relaxed);
    let Seat::In(joined) = std::mem::replace(&mut *two.world.seat.lock().unwrap(), Seat::Without)
    else {
        unreachable!()
    };
    run(&cloud, &[&one, &two], 5).await;
    assert!(!two.house.here(), "there would be two of him");
    assert_eq!(two.house.shown()["choose"], "copy");
    two.sit(Seat::In(joined));
    run(&cloud, &[&one, &two], 60).await;
    assert!(two.knows("new").await && !two.knows("old").await);
    assert!(two.house.shown()["choose"].is_null());
    assert_eq!(
        standings(&[&one, &two]),
        [Standing::Holder, Standing::Standby]
    );
}

#[tokio::test]
async fn a_computer_the_person_took_off_there_forgets_him_and_one_that_is_signed_out_does_not() {
    alone!("a_computer_the_person_took_off_there_forgets_him_and_one_that_is_signed_out_does_not");
    let (cloud, one, two) = two().await;
    for seat in [Seat::SignedOut, Seat::Cannot] {
        two.sit(seat);
        run(&cloud, &[&one, &two], 5).await;
        assert!(!two.house.here() && two.house.must_end() && two.knows("first").await);
        assert!(two.house.elsewhere().1.is_some(), "it says what to do");
        assert_eq!(standings(&[&two]), [Standing::Unknown]);
    }
    two.sit(Seat::Left);
    run(&cloud, &[&one], 1).await;
    assert!(two.second().await);
    assert!(two.rows().await.is_empty());
    assert_eq!(two.house.account.mark().owner, "");
    assert!(two.house.here(), "one of its own can begin there");
    assert!(cloud.read().contains_key("row/jake_message/first"));
}

/// The copies of him that were set aside in Noyce's folder.
fn set_aside() -> Vec<String> {
    let home = std::fs::read_dir(noyce_platform::noyce_home()).unwrap();
    let copies = home.flatten().filter(|it| {
        let name = it.file_name().to_string_lossy().into_owned();
        name.starts_with("jake-before-") && name.ends_with(".json")
    });
    let read = copies.map(|it| std::fs::read_to_string(it.path()).unwrap());
    read.collect()
}

/// Two computers that look after a mailbox, and what it is called.
async fn with_a_mailbox() -> (Arc<Cloud>, Computer, Computer, &'static str) {
    let (cloud, one, two) = two().await;
    let mailbox = json!({
        "accounts": [{"id": "mail-1", "user": "octo@example.org", "imap": "imap.example.org"}],
        "secrets": {"mail-1": "a-password"},
    });
    accounts::settle(&one.db, mailbox).await.unwrap();
    one.house.touched();
    run(&cloud, &[&one, &two], 15).await;
    assert_eq!(accounts::all(&*two.db.lock().await).unwrap().len(), 1);
    accounts::secret("mail-1").await.unwrap();
    (cloud, one, two, "mail-1")
}

/// Whoever has a device that still has his key can take every other one off, also with the step for
/// a lost device, which signs the others out first.
#[tokio::test]
async fn taken_off_by_another_device_every_word_stays_and_he_can_start_over_from_it() {
    alone!("taken_off_by_another_device_every_word_stays_and_he_can_start_over_from_it");
    for signed_out_first in [false, true] {
        let (cloud, one, two, mailbox) = with_a_mailbox().await;
        let file = super::super::chat::folder().join("notes.txt");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "a file of his").unwrap();
        let before = two.rows().await;
        assert!(!before.is_empty());
        if signed_out_first {
            two.sit(Seat::SignedOut);
            run(&cloud, &[&one, &two], 60).await;
        }
        two.sit(Seat::Removed);
        run(&cloud, &[&one, &two], 60).await;
        // Also after Noyce was started again.
        let two = two.again().await;
        run(&cloud, &[&one, &two], 60).await;
        assert_eq!(two.rows().await, before);
        assert!(two.knows("first").await && file.exists());
        assert!(set_aside().is_empty());
        assert!(!two.house.here() && two.house.must_end(), "he runs there");
        let shown = two.house.shown();
        assert_eq!(
            (&shown["trouble"], &shown["taken_off"]),
            (&json!(TAKEN_OFF), &json!(true))
        );
        assert_eq!(two.house.elsewhere().1.as_deref(), Some(TAKEN_OFF));
        // The same while it shows a code, and after that.
        two.sit(Seat::Cannot);
        run(&cloud, &[&one, &two], 60).await;
        assert_eq!(two.house.shown()["trouble"], TAKEN_OFF);
        assert_eq!(two.rows().await, before);
        // The mailbox is still named, and opens no more. Once: what is connected later stays.
        assert_eq!(accounts::all(&*two.db.lock().await).unwrap().len(), 1);
        accounts::secret(mailbox).await.unwrap_err();
        assert_eq!(two.world.count("left false"), 1);
        assert_eq!(standings(&[&two]), [Standing::Off]);

        // Start over: the account is empty, with a new key that only this computer has.
        drop(one);
        cloud.starts_over(&id(2));
        let mut new = seat(2, 2, 0, 2);
        new.devices.retain(|it| it.id == id(2));
        two.sit(Seat::In(Arc::new(new)));
        run(&cloud, &[&two], 60).await;
        assert!(two.house.here() && two.knows("first").await);
        assert_eq!(two.house.shown()["taken_off"], false);
        let there = cloud.read();
        assert!(
            before
                .keys()
                .all(|it| there.contains_key(&format!("row/{it}")))
        );
        // A mailbox without its password keeps nothing else from moving in.
        assert_eq!(there["accounts"]["accounts"][0]["id"], mailbox);
        assert_eq!(there["accounts"]["secrets"], json!({}));
        std::fs::remove_file(&file).unwrap();
    }
}

/// Lets time pass on both. Never do two of him run.
async fn both(cloud: &Arc<Cloud>, one: &Computer, two: &Computer) {
    run(cloud, &[one, two], 60).await;
    assert!(one.house.here() && !two.house.here());
}

#[tokio::test]
async fn let_in_again_it_asks_before_anything_takes_the_place_of_what_is_there() {
    alone!("let_in_again_it_asks_before_anything_takes_the_place_of_what_is_there");
    for keeps in [false, true] {
        let (cloud, one, two) = two().await;
        let Seat::In(place) = two.world.seat.lock().unwrap().clone() else {
            unreachable!()
        };
        two.sit(Seat::Removed);
        run(&cloud, &[&one, &two], 5).await;
        // Whoever took it off emptied the account meanwhile.
        one.change(|db| db.jake_drop_row("jake_message/first").unwrap())
            .await;
        one.hears("second").await;
        run(&cloud, &[&one], 15).await;
        two.sit(Seat::In(Arc::clone(&place)));
        both(&cloud, &one, &two).await;
        cloud.asked(&id(2));
        // The copy waits, also when Noyce is started again or the person signs out meanwhile.
        let two = two.again().await;
        both(&cloud, &one, &two).await;
        two.sit(Seat::SignedOut);
        both(&cloud, &one, &two).await;
        two.sit(Seat::In(place));
        both(&cloud, &one, &two).await;
        assert!(two.knows("first").await && !two.knows("second").await);
        assert_eq!(two.house.shown()["choose"], "which");
        assert_eq!(two.house.shown()["trouble"], CHOOSE);
        assert!(two.house.must_end() && two.house.account.mark().old_copy);
        let asked = cloud.asked(&id(2)).len();
        assert!(asked < 40, "it asks the account all the time: {asked}");

        two.house.choose(keeps).await.unwrap();
        run(&cloud, &[&one, &two], 60).await;
        for it in [&one, &two] {
            assert_eq!(it.knows("first").await, keeps);
            assert_eq!(it.knows("second").await, !keeps);
            assert!(it.house.shown()["choose"].is_null());
            assert!(it.house.shown()["trouble"].is_null());
        }
    }
}

/// What a computer knows of the account was sealed with keys that are gone.
async fn has_old_keys(it: Computer) -> Computer {
    it.change(|db| {
        for mut item in db.jake_items().unwrap() {
            item.hashed = format!("old-{}", item.hashed);
            db.jake_keep_item(&item).unwrap();
        }
    })
    .await;
    it.again().await
}

/// Everything he has here is what the account gets: it is empty, though it counts on.
#[tokio::test]
async fn started_over_on_a_computer_that_had_others_he_goes_on_there_without_a_question() {
    alone!("started_over_on_a_computer_that_had_others_he_goes_on_there_without_a_question");
    for had_him in [false, true] {
        let (cloud, one, two) = two().await;
        let (me, it) = if had_him { (1, one) } else { (2, two) };
        cloud.starts_over(&id(me));
        let it = has_old_keys(it).await;
        let mut new = seat(me, 2, 0, 2);
        new.devices.retain(|it| it.id == id(me));
        it.sit(Seat::In(Arc::new(new)));
        run(&cloud, &[&it], 60).await;
        assert!(it.house.here() && it.knows("first").await, "{had_him}");
        assert!(it.house.shown()["choose"].is_null() && it.house.shown()["trouble"].is_null());
        assert!(cloud.read().contains_key("row/jake_message/first"));
        assert!(!it.house.account.mark().old_copy);
    }
}

/// The computer that started over has written nothing yet, and let this one in already.
#[tokio::test]
async fn let_in_after_a_start_over_the_old_copy_waits_though_the_account_is_empty() {
    alone!("let_in_after_a_start_over_the_old_copy_waits_though_the_account_is_empty");
    let (cloud, _one, two) = two().await;
    cloud.starts_over(&id(1));
    cloud.kept().computers.push(id(2));
    let two = has_old_keys(two).await;
    two.sit(Seat::In(Arc::new(seat(2, 2, 0, 2))));
    run(&cloud, &[&two], 60).await;
    assert!(!two.house.here() && two.knows("first").await);
    assert_eq!(two.house.shown()["choose"], "which");
}

/// He was started over at another computer while this one was off.
#[tokio::test]
async fn left_behind_and_back_the_old_copy_does_not_run_beside_him() {
    alone!("left_behind_and_back_the_old_copy_does_not_run_beside_him");
    let (cloud, one, two) = two().await;
    let Seat::In(place) = two.world.seat.lock().unwrap().clone() else {
        unreachable!()
    };
    two.sit(Seat::Cannot);
    run(&cloud, &[&one, &two], 5).await;
    let two = has_old_keys(two).await;
    two.sit(Seat::In(place));
    both(&cloud, &one, &two).await;
    assert_eq!(two.house.shown()["choose"], "which");
}

#[tokio::test]
async fn the_button_deletes_what_he_left_there() {
    alone!("the_button_deletes_what_he_left_there");
    let (cloud, one, two, _) = with_a_mailbox().await;
    let file = super::super::chat::folder().join("notes.txt");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "a file of his").unwrap();
    two.sit(Seat::Removed);
    run(&cloud, &[&one, &two], 5).await;
    assert!(two.knows("first").await);
    two.sit(Seat::Left);
    run(&cloud, &[&one], 1).await;
    assert!(two.second().await);
    assert!(two.rows().await.is_empty() && !two.knows("first").await);
    assert!(!file.exists() && set_aside().is_empty());
    assert!(accounts::all(&*two.db.lock().await).unwrap().is_empty());
    assert_eq!(two.house.shown()["taken_off"], false);
    assert!(cloud.read().contains_key("row/jake_message/first"));
}

#[tokio::test]
async fn signed_in_to_another_account_he_is_set_aside_first() {
    alone!("signed_in_to_another_account_he_is_set_aside_first");
    let (cloud, one, two, _) = with_a_mailbox().await;
    two.sit(Seat::Other);
    run(&cloud, &[&one], 1).await;
    assert!(two.second().await);
    assert!(two.rows().await.is_empty());
    let kept = set_aside();
    assert_eq!(kept.len(), 1);
    assert!(kept[0].contains("first") && !kept[0].contains("a-password"));
}

/// What the devices keep is new for the account that is signed in now before the house looks.
#[tokio::test]
async fn another_account_he_is_set_aside_whatever_the_seat_says() {
    alone!("another_account_he_is_set_aside_whatever_the_seat_says");
    let other = "11111111-2222-4333-8444-555555555555";
    let mut place = seat(2, 3, 1, 1);
    place.owner = other.to_owned();
    let seats = [
        Seat::Without,
        Seat::Cannot,
        Seat::Removed,
        Seat::Left,
        Seat::In(Arc::new(place)),
    ];
    for (at, seat) in seats.into_iter().enumerate() {
        let (_cloud, _one, two) = two().await;
        *two.world.owner.lock().unwrap() = other.to_owned();
        two.sit(seat);
        assert!(two.second().await);
        assert!(two.rows().await.is_empty(), "{at}");
        assert_eq!(set_aside().len(), at + 1);
        assert!(set_aside().iter().all(|it| it.contains("first")));
    }
}

/// An account that is put back to an older state, by a mistake or on purpose.
#[tokio::test]
async fn an_older_state_of_the_account_is_not_followed() {
    alone!("an_older_state_of_the_account_is_not_followed");
    let (cloud, one, two) = two().await;
    let old = cloud.kept().clone();
    one.hears("m1").await;
    run(&cloud, &[&one, &two], 12).await;
    drop(one);
    {
        let mut kept = cloud.kept();
        let (now, up) = (kept.now, kept.up);
        *kept = old;
        (kept.now, kept.up) = (now, up);
    }
    run(&cloud, &[&two], 120).await;
    assert!(!two.house.here() && two.knows("m1").await);
    assert_eq!(two.house.shown()["trouble"], OLDER);
}

#[tokio::test]
async fn a_big_first_move_shows_how_far_it_is_and_goes_on_where_it_stopped() {
    alone!("a_big_first_move_shows_how_far_it_is_and_goes_on_where_it_stopped");
    let cloud = Cloud::new(1, 0);
    let one = Computer::new(&cloud, 1, 1, 0).await;
    one.change(|db| {
        for number in 0..3_000 {
            db.jake_add_message(&format!("m{number}"), "Hi", Utc::now())
                .unwrap();
        }
    })
    .await;
    // Killed with the fifteenth part under way.
    *one.line.dies.lock().unwrap() = Some((16, true));
    let mut seen = 0;
    for _ in 0..60 {
        cloud.pass(Duration::from_secs(1));
        let shows = async {
            loop {
                seen = seen.max(one.house.shown()["progress"]["done"].as_u64().unwrap_or(0));
                tokio::task::yield_now().await;
            }
        };
        let on = tokio::select! {
            on = one.second() => on,
            () = shows => unreachable!(),
        };
        if !on {
            break;
        }
    }
    let half = cloud.kept().items.len();
    assert!(half > 1_000 && half < 3_000, "{half}");
    assert!(seen >= 500, "it showed {seen}");
    let one = one.again().await;
    until(&cloud, &[&one], async || cloud.kept().items.len() > 3_000).await;
    run(&cloud, &[&one], 3).await;
    assert!(one.house.here() && one.house.shown()["progress"].is_null());
    let twice = cloud
        .kept()
        .items
        .iter()
        .filter(|it| it.1.version > 1)
        .count();
    assert_eq!(twice, 1, "only what says what all of it is");
}

/// The other one was alone until now and may not have heard yet that it is not any more.
#[tokio::test]
async fn a_computer_that_just_joined_does_not_take_him_from_one_that_worked_alone() {
    alone!("a_computer_that_just_joined_does_not_take_him_from_one_that_worked_alone");
    // However long ago the first one looked last.
    for since in [0, 8, 16, 24] {
        let cloud = Cloud::new(3, 1);
        // Two devices as far as the first one knows: itself and the phone, which lets the second in.
        let one = Computer::new(&cloud, 1, 3, 1).await;
        let mut before = seat(1, 3, 1, 1);
        before.devices.retain(|it| it.id != id(2));
        before.roster_version = 2;
        one.sit(Seat::In(Arc::new(before)));
        cloud.kept().roster = 2;
        one.hears("m1").await;
        run(&cloud, &[&one], 300 + since).await;
        assert_eq!(standings(&[&one]), [Standing::Alone]);
        cloud.kept().roster = 3;
        let two = Computer::new(&cloud, 2, 3, 1).await;
        for _ in 0..40 {
            run(&cloud, &[&one, &two], 1).await;
            if one.world.count("follow") > 0 {
                // It reads the new list as soon as the account says there is one.
                one.sit(Seat::In(Arc::new(seat(1, 3, 1, 1))));
            }
        }
        run(&cloud, &[&one, &two], 120).await;
        assert_eq!(
            standings(&[&one, &two]),
            [Standing::Holder, Standing::Standby]
        );
        assert!(two.knows("m1").await);
    }
}

/// The recovery code brings him to a second computer. The first one was the only device, and
/// nobody tells it.
#[tokio::test]
async fn with_the_recovery_code_he_is_never_on_both_and_comes_in_three_minutes() {
    alone!("with_the_recovery_code_he_is_never_on_both_and_comes_in_three_minutes");
    // When the first one looked last; and what it is doing meanwhile.
    for (at, first) in [
        (0, "on"),
        (60, "on"),
        (119, "on"),
        (30, "off"),
        (30, "asleep"),
        (30, "given back"),
    ] {
        let cloud = Cloud::new(2, 0);
        cloud.kept().roster = 1;
        let one = Computer::new(&cloud, 1, 1, 0).await;
        one.hears("m1").await;
        run(&cloud, &[&one], 300 + at).await;
        assert_eq!(standings(&[&one]), [Standing::Alone]);
        if first == "given back" {
            cloud.kept().released = true;
        }
        let two = Computer::new(&cloud, 2, 2, 0).await;
        let mut back = seat(2, 2, 0, 1);
        back.alone_since = Some(cloud.kept().now.timestamp());
        two.sit(Seat::In(Arc::new(back)));
        cloud.kept().roster = 2;
        if first == "on" {
            let mut told = false;
            for _ in 0..200 {
                run(&cloud, &[&one, &two], 1).await;
                if !told && one.world.count("follow") > 0 {
                    told = true;
                    one.sit(Seat::In(Arc::new(seat(1, 2, 0, 1))));
                }
            }
            assert_eq!(
                standings(&[&one, &two]),
                [Standing::Holder, Standing::Standby]
            );
            assert!(two.knows("m1").await);
            continue;
        }
        let two = if first == "off" {
            // Also when Noyce is started again meanwhile.
            run(&cloud, &[&two], 60).await;
            assert_eq!(two.house.elsewhere().1.as_deref(), Some(COMES_BACK));
            assert_eq!(two.house.shown()["trouble"], COMES_BACK);
            two.again().await
        } else {
            two
        };
        let secs = until(&cloud, &[&two], async || two.house.here()).await;
        if first == "given back" {
            assert!(secs <= 45, "{secs} seconds");
        } else {
            assert!((100..=200).contains(&secs), "{first}: {secs} seconds");
        }
        run(&cloud, &[&two], 12).await;
        assert!(two.house.shown()["trouble"].is_null() && two.knows("m1").await);
        if first == "asleep" {
            // It wakes up and asks before anything else.
            *one.world.slept.lock().unwrap() = Duration::from_secs(secs + 11);
            run(&cloud, &[&one, &two], 60).await;
            assert!(two.house.here());
        }
    }
}

/// Part C asks for this: `Off` by mistake would let a second computer use up a shared sign-in.
#[tokio::test]
async fn off_is_only_said_where_there_is_no_account() {
    alone!("off_is_only_said_where_there_is_no_account");
    let cloud = Cloud::new(3, 1);
    let one = Computer::new(&cloud, 1, 3, 1).await;
    assert_eq!(standings(&[&one]), [Standing::Unknown], "not started");
    one.cut(true);
    run(&cloud, &[&one], 120).await;
    assert_eq!(
        standings(&[&one]),
        [Standing::Unknown],
        "the account has not answered"
    );
    assert!(!one.house.here());
    one.cut(false);
    until(&cloud, &[&one], async || one.house.here()).await;
    run(&cloud, &[&one], 10).await;
    assert_eq!(standings(&[&one]), [Standing::Holder]);
    one.sit(Seat::SignedOut);
    run(&cloud, &[&one], 2).await;
    assert_eq!(
        standings(&[&one]),
        [Standing::Unknown],
        "he goes on on the others"
    );
}

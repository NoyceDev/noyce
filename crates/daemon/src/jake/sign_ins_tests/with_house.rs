//! The same with the real account code of whole computers, over an account that is as the
//! migrations make it. Time moves only when a test says so; what a token holds is by the real
//! clock, so a test says instead how early it is renewed.

use super::super::house::{Seat, Standing};
use super::super::sign_ins::{Live, look, register};
use super::super::stand_in::{self, Cloud, id, on_its_own, run, until};
use super::{GITHUB, Mood, Noyce, SOON, Service, save_profile};
use crate::connections::{Provider, connection, load_tokens, save_tokens, set_connection};
use noyce_core::jake::home::LEASE;
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;

/// Longer than a renewed one holds, so it is always due.
const ALWAYS: i64 = 40_000;

macro_rules! alone {
    ($name:literal) => {
        if !on_its_own(concat!("jake::sign_ins_tests::with_house::", $name)) {
            return;
        }
    };
}

struct Computer {
    pc: stand_in::Computer,
    noyce: Noyce,
}

impl std::ops::Deref for Computer {
    type Target = Noyce;
    fn deref(&self) -> &Noyce {
        &self.noyce
    }
}

impl Computer {
    async fn new(cloud: &Arc<Cloud>, me: u8, of: u8, service: &Service) -> Self {
        let pc = stand_in::Computer::new(cloud, me, of, 0).await;
        let name = format!("signins-house-{me}");
        save_profile(&*pc.db.lock().await, &name);
        *pc.world.profile.lock().unwrap() = Some(name.clone());
        let noyce = Noyce {
            name,
            db: pc.db.clone(),
            service: service.clone(),
        };
        Self::with(pc, noyce)
    }

    fn with(pc: stand_in::Computer, noyce: Noyce) -> Self {
        register(&noyce.name, Arc::new(Live(Some(pc.house.clone()))));
        Self { pc, noyce }
    }

    /// Noyce is started again.
    async fn again(self) -> Self {
        Self::with(self.pc.again().await, self.noyce)
    }

    fn standing(&self) -> Standing {
        self.pc.house.standing()
    }

    /// He never was here, not for a moment.
    fn never_had_him(&self) -> bool {
        self.pc.world.count("begin") + self.pc.world.count("arrive") == 0
    }

    async fn stay(&self) {
        let settings = self.pc.change(|db| {
            let mut settings = db.jake_settings().unwrap();
            settings.stay = true;
            db.jake_set_settings(&settings).unwrap();
            settings
        });
        self.pc.house.reorder(&settings.await);
    }

    /// It has a sign-in of its own for the service, and looks after the shared one all the same.
    async fn has_its_own(&self) {
        let db = self.db.lock().await;
        let mut record = connection(&db, &self.name, Provider::Github).unwrap();
        record.account.id = "id-work".to_owned();
        record.account.login = "work".to_owned();
        record.shared = false;
        set_connection(&db, &self.name, Provider::Github, Some(record)).unwrap();
        let mut tokens = load_tokens(&self.name, Provider::Github).unwrap().unwrap();
        tokens.access = "work/access".to_owned();
        tokens.expires_at = None;
        save_tokens(&self.name, Provider::Github, &tokens).unwrap();
    }

    /// What it keeps for the account, as it is on the disk.
    async fn safe(&self) -> String {
        let kept = self.db.lock().await.conn_query_pref("jake_safe");
        kept.unwrap().unwrap_or_default()
    }

    /// Looks, and is switched off at a request to the account. False when it was done before.
    async fn dies_looking(&self, within: i64) -> bool {
        let (db, name) = (self.db.clone(), self.name.clone());
        let (endpoints, line) = (self.service.endpoints(), self.pc.line.clone());
        // With a runtime of its own, so nothing it began goes on.
        let run = move || {
            let runtime = tokio::runtime::Runtime::new().unwrap();
            let died = runtime.block_on(async {
                tokio::select! {
                    biased;
                    () = line.dead.notified() => true,
                    () = look(&db, &name, &endpoints, within) => false,
                }
            });
            runtime.shutdown_timeout(Duration::from_secs(5));
            died
        };
        tokio::task::spawn_blocking(run).await.unwrap()
    }
}

/// So many computers, Jake on the first, which is signed in as `octo`, and all of them have it.
async fn some(count: u8) -> (Service, Arc<Cloud>, Vec<Computer>) {
    let (service, cloud) = (Service::new().await, Cloud::new(count, 0));
    let mut all = Vec::new();
    for me in 1..=count {
        all.push(Computer::new(&cloud, me, count, &service).await);
    }
    all[0].pc.hears("first").await;
    run(&cloud, &[&all[0].pc], 3).await;
    all[0].sign_in("octo").await;
    let pcs: Vec<_> = all.iter().map(|it| &it.pc).collect();
    run(&cloud, &pcs, 15).await;
    for it in &all {
        it.look(0).await;
        assert_eq!(it.login().await.as_deref(), Some("octo"));
    }
    (service, cloud, all)
}

/// Two of them; he stays on the first, which is off since a minute.
async fn home_off() -> (Service, Arc<Cloud>, Computer, Computer) {
    let (service, cloud, mut all) = some(2).await;
    let (vm, home) = (all.pop().unwrap(), all.pop().unwrap());
    home.stay().await;
    run(&cloud, &[&home.pc, &vm.pc], 15).await;
    run(&cloud, &[&vm.pc], 80).await;
    (service, cloud, home, vm)
}

fn record(cloud: &Cloud) -> serde_json::Value {
    cloud.read()[GITHUB]["record"].clone()
}

#[tokio::test]
async fn he_stays_home_and_home_is_off_for_a_day() {
    alone!("he_stays_home_and_home_is_off_for_a_day");
    let (service, cloud, mut all) = some(2).await;
    let (vm, home) = (all.pop().unwrap(), all.pop().unwrap());
    home.stay().await;
    run(&cloud, &[&home.pc, &vm.pc], 15).await;
    // Switched off. It may be back in a moment.
    run(&cloud, &[&vm.pc], 40).await;
    vm.look(ALWAYS).await;
    assert_eq!(service.asked(), 0);
    run(&cloud, &[&vm.pc], 40).await;
    let mut had = vec![vm.access()];
    for hour in 0..24 {
        if hour % 8 == 0 {
            vm.look(ALWAYS).await;
            had.push(vm.access());
            // Nothing is due any more.
            vm.look(0).await;
        }
        assert!(cloud.kept().holder.is_none(), "it kept him");
        run(&cloud, &[&vm.pc], 3_600).await;
        assert_eq!(vm.standing(), Standing::Standby);
        let (on, why) = vm.pc.house.elsewhere();
        assert!(on.is_none() && why.unwrap().contains("stays on Device 1"));
        assert_eq!(vm.pc.house.shown()["on"], id(1).as_str());
    }
    had.dedup();
    assert_eq!((service.asked(), had.len()), (3, 4));
    assert_eq!(record(&cloud)["status"], "ok");
    assert_eq!(record(&cloud)["renewals"], 3);
    assert!(vm.never_had_him());

    let home = home.again().await;
    let on = [&home.pc, &vm.pc];
    let secs = until(&cloud, &on, async || home.pc.house.here()).await;
    assert!(secs <= 5, "{secs} seconds");
    home.look(0).await;
    assert_eq!(home.token().await.unwrap(), vm.access());
    home.look(ALWAYS).await;
    assert_eq!(service.asked(), 4);
    run(&cloud, &on, 15).await;
    assert_eq!(vm.token().await.unwrap(), home.access());
}

#[tokio::test]
async fn two_that_wait_renew_it_once() {
    alone!("two_that_wait_renew_it_once");
    let (service, cloud, mut all) = some(3).await;
    all[0].stay().await;
    run(&cloud, &[&all[0].pc, &all[1].pc, &all[2].pc], 15).await;
    let (mac, vm) = (all.pop().unwrap(), all.pop().unwrap());
    let on = [&vm.pc, &mac.pc];
    run(&cloud, &on, 80).await;
    tokio::join!(vm.look(ALWAYS), mac.look(ALWAYS));
    assert_eq!(service.asked(), 1);
    // The slower one also when it asks again at once, and after it heard of it.
    tokio::join!(vm.look(SOON), mac.look(SOON));
    run(&cloud, &on, 90).await;
    tokio::join!(vm.look(SOON), mac.look(SOON));
    assert_eq!(service.asked(), 1);
    assert_eq!(vm.access(), mac.access());
    assert_eq!(record(&cloud)["status"], "ok");
    assert!(vm.never_had_him() && mac.never_had_him());
}

#[tokio::test]
async fn home_is_back_in_the_middle_of_it() {
    alone!("home_is_back_in_the_middle_of_it");
    // The service answers in time, or only when the database has let him go.
    for late in [false, true] {
        let (service, cloud, home, vm) = home_off().await;
        service.is(Mood::Waits);
        let home = home.again().await;
        let middle = async {
            service.stuck.notified().await;
            assert_eq!(cloud.kept().holder, Some(id(2)));
            // Its own look at the account finds itself there, and leaves that alone.
            for _ in 0..5 {
                cloud.pass(Duration::from_secs(1));
                vm.pc.house.tick().await;
            }
            assert_eq!(cloud.kept().holder, Some(id(2)));
            run(&cloud, &[&home.pc], 10).await;
            assert!(!home.pc.house.here(), "he was taken away in the middle");
            if late {
                run(&cloud, &[&home.pc], LEASE.unsigned_abs() + 10).await;
                assert!(home.pc.house.here());
            }
            service.is(Mood::Fine);
            service.goes_on.notify_one();
        };
        tokio::join!(vm.look(SOON), middle);
        assert_eq!(service.asked(), 1);
        let on = [&home.pc, &vm.pc];
        until(&cloud, &on, async || home.pc.house.here()).await;
        // When it was late the new one is only on the computer that got it, which hands it over.
        for _ in 0..3 {
            home.look(0).await;
            vm.look(0).await;
            run(&cloud, &on, 12).await;
        }
        assert_eq!(record(&cloud)["status"], "ok");
        assert!(cloud.read()[GITHUB]["renewing"].is_null());
        assert_eq!(home.token().await.unwrap(), vm.token().await.unwrap());
        assert!(home.pc.house.here() && vm.never_had_him());
    }
}

#[tokio::test]
async fn an_errand_cut_off_at_any_request_gives_him_back_and_loses_nothing() {
    alone!("an_errand_cut_off_at_any_request_gives_him_back_and_loses_nothing");
    let mut cuts = 0;
    for (at, after) in (0..20).flat_map(|at| [(at, false), (at, true)]) {
        let (_, cloud, home, vm) = home_off().await;
        *vm.pc.line.dies.lock().unwrap() = Some((at, after));
        if !vm.dies_looking(SOON).await {
            break;
        }
        cuts += 1;
        let vm = vm.again().await;
        run(&cloud, &[&vm.pc], 90).await;
        assert_eq!(vm.standing(), Standing::Standby, "request {at} {after}");
        assert_ne!(cloud.kept().holder, Some(id(2)), "request {at} {after}");
        // What it did not get done it does now.
        vm.look(SOON).await;
        assert_eq!(record(&cloud)["status"], "ok", "request {at} {after}");
        assert_eq!(record(&cloud)["renewals"], 1, "request {at} {after}");
        assert!(cloud.read()[GITHUB]["renewing"].is_null());
        assert!(vm.never_had_him(), "request {at} {after}");
        let home = home.again().await;
        until(&cloud, &[&home.pc, &vm.pc], async || home.pc.house.here()).await;
        home.look(0).await;
        assert_eq!(home.token().await.unwrap(), vm.token().await.unwrap());
    }
    assert!(cuts >= 10, "only {cuts} requests were cut off");
}

#[tokio::test]
async fn what_takes_long_begins_nothing_more() {
    alone!("what_takes_long_begins_nothing_more");
    let (service, cloud, _, vm) = home_off().await;
    let mut lab = cloud.read()[GITHUB].clone();
    lab["record"]["provider"] = json!("gitlab");
    let new = service.tokens("octo", 3_600);
    lab["tokens"]["refresh"] = new["refresh_token"].clone();
    cloud.write("connection/gitlab", Some(&lab), 1);
    run(&cloud, &[&vm.pc], 15).await;
    service.is(Mood::Waits);
    let middle = async {
        service.stuck.notified().await;
        cloud.pass(Duration::from_secs(6));
        service.is(Mood::Fine);
        service.goes_on.notify_one();
    };
    tokio::join!(vm.look(SOON), middle);
    assert_eq!(service.asked(), 1);
    assert!(cloud.kept().holder.is_none());
    // Nor soon after, but with the next errand.
    run(&cloud, &[&vm.pc], 200).await;
    vm.look(SOON).await;
    assert_eq!(service.asked(), 1);
    run(&cloud, &[&vm.pc], 120).await;
    vm.look(SOON).await;
    assert_eq!(service.asked(), 2);
    assert_eq!(cloud.read()["connection/gitlab"]["record"]["renewals"], 1);
}

#[tokio::test]
async fn he_is_taken_over_in_the_middle_of_a_renewal() {
    alone!("he_is_taken_over_in_the_middle_of_a_renewal");
    let (service, cloud, mut all) = some(2).await;
    let (vm, laptop) = (all.pop().unwrap(), all.pop().unwrap());
    service.is(Mood::Waits);
    let middle = async {
        service.stuck.notified().await;
        laptop.pc.cut(true);
        until(&cloud, &[&laptop.pc, &vm.pc], async || vm.pc.house.here()).await;
        service.is(Mood::Fine);
        service.goes_on.notify_one();
    };
    tokio::join!(laptop.look(SOON), middle);
    // The next one finds the mark, and does not use the token again.
    vm.look(ALWAYS).await;
    assert_eq!(record(&cloud)["status"], "ok");
    // The one that has the new version is back. He may move back to it meanwhile.
    laptop.pc.cut(false);
    for _ in 0..3 {
        run(&cloud, &[&laptop.pc, &vm.pc], 15).await;
        laptop.look(0).await;
        vm.look(0).await;
    }
    assert_eq!(record(&cloud)["status"], "ok");
    assert_eq!(service.asked(), 1);
    assert_eq!(laptop.token().await.unwrap(), vm.token().await.unwrap());
}

/// Lets both look until all is said.
async fn settled(cloud: &Arc<Cloud>, both: [&Computer; 2]) {
    for _ in 0..4 {
        run(cloud, &[&both[0].pc, &both[1].pc], 15).await;
        both[0].look(0).await;
        both[1].look(0).await;
    }
}

/// All is well with the one renewal, on every computer.
async fn renewed_once(cloud: &Cloud, service: &Service, laptop: &Computer, vm: &Computer) {
    assert_eq!(service.asked(), 1);
    assert_eq!(record(cloud)["status"], "ok");
    assert_eq!(record(cloud)["renewals"], 1);
    let there = cloud.read()[GITHUB].clone();
    assert!(there["renewing"].is_null());
    assert_eq!(vm.token().await.unwrap(), there["tokens"]["access"]);
    let own = laptop.login().await.as_deref() == Some("work");
    let has = laptop.token().await.unwrap();
    if own {
        assert_eq!(has, "work/access", "its own was replaced");
    } else {
        assert_eq!(has, there["tokens"]["access"]);
    }
    assert!(!laptop.safe().await.contains("sealed"));
}

#[tokio::test]
async fn the_account_is_away_for_longer_than_it_is_tried() {
    alone!("the_account_is_away_for_longer_than_it_is_tried");
    // For a moment, or until he has moved to the other computer.
    for (own, away) in [(false, 5), (false, 90), (true, 5), (true, 90)] {
        let (service, cloud, mut all) = some(2).await;
        let (vm, laptop) = (all.pop().unwrap(), all.pop().unwrap());
        if own {
            laptop.has_its_own().await;
        }
        service.is(Mood::Waits);
        let middle = async {
            service.stuck.notified().await;
            laptop.pc.cut(true);
            service.is(Mood::Fine);
            service.goes_on.notify_one();
        };
        tokio::join!(laptop.look(SOON), middle);
        let safe = laptop.safe().await;
        assert!(safe.contains("sealed") && !safe.contains("octo"), "{safe}");
        run(&cloud, &[&laptop.pc, &vm.pc], away).await;
        assert_eq!(vm.pc.house.here(), away == 90);
        laptop.look(ALWAYS).await;
        vm.look(ALWAYS).await;
        assert_eq!(record(&cloud)["status"], "ok");
        // Noyce is started again before the account is there.
        let laptop = laptop.again().await;
        laptop.pc.cut(false);
        settled(&cloud, [&laptop, &vm]).await;
        renewed_once(&cloud, &service, &laptop, &vm).await;
    }
}

#[tokio::test]
async fn killed_between_the_answer_and_the_account() {
    alone!("killed_between_the_answer_and_the_account");
    // The mark is the first request, the new version the second.
    for (own, after) in [(false, false), (false, true), (true, false), (true, true)] {
        let (service, cloud, mut all) = some(2).await;
        let (vm, laptop) = (all.pop().unwrap(), all.pop().unwrap());
        if own {
            laptop.has_its_own().await;
        }
        *laptop.pc.line.dies.lock().unwrap() = Some((1, after));
        assert!(laptop.dies_looking(SOON).await);
        assert_eq!(service.asked(), 1);
        let laptop = laptop.again().await;
        settled(&cloud, [&laptop, &vm]).await;
        renewed_once(&cloud, &service, &laptop, &vm).await;
    }
}

#[tokio::test]
async fn signed_out_on_a_computer_that_waits() {
    alone!("signed_out_on_a_computer_that_waits");
    for off in [false, true] {
        let (_, cloud, home, vm) = home_off().await;
        let home = if off {
            home
        } else {
            let home = home.again().await;
            run(&cloud, &[&home.pc, &vm.pc], 15).await;
            home
        };
        let said = vm.sign_out().await.unwrap();
        assert!(said.contains("on all your computers"), "{said}");
        let home = if off {
            // Nobody reads the message, so it writes that itself.
            vm.look(0).await;
            assert!(cloud.read()[GITHUB]["signed_out"].is_object());
            home.again().await
        } else {
            home
        };
        run(&cloud, &[&home.pc, &vm.pc], 15).await;
        home.look(0).await;
        vm.look(0).await;
        assert!(cloud.read()[GITHUB]["signed_out"].is_object());
        for it in [&home, &vm] {
            assert!(it.record().await.is_none());
            assert!(load_tokens(&it.name, Provider::Github).unwrap().is_none());
        }
    }
}

#[tokio::test]
async fn both_are_off_for_a_night_and_on_again() {
    alone!("both_are_off_for_a_night_and_on_again");
    let (service, cloud, mut all) = some(2).await;
    let (vm, laptop) = (all.pop().unwrap(), all.pop().unwrap());
    laptop.look(SOON).await;
    assert_eq!(service.asked(), 1);
    // The other one has not read it yet.
    assert_ne!(vm.access(), laptop.access());
    cloud.pass(Duration::from_secs(8 * 3_600));
    let (laptop, vm) = (laptop.again().await, vm.again().await);
    // Before the account was asked nothing is renewed.
    laptop.look(ALWAYS).await;
    vm.look(ALWAYS).await;
    assert_eq!(service.asked(), 1);
    let on = [&laptop.pc, &vm.pc];
    until(&cloud, &on, async || laptop.pc.house.here()).await;
    tokio::join!(laptop.look(ALWAYS), vm.look(ALWAYS));
    assert_eq!(service.asked(), 2);
    run(&cloud, &on, 15).await;
    assert_eq!(vm.token().await.unwrap(), laptop.token().await.unwrap());
    assert_eq!(record(&cloud)["status"], "ok");
}

#[tokio::test]
async fn a_computer_that_is_out_of_the_account() {
    alone!("a_computer_that_is_out_of_the_account");
    let (service, cloud, mut all) = some(2).await;
    let (vm, laptop) = (all.pop().unwrap(), all.pop().unwrap());
    // Signed out of Noyce it keeps them, as it keeps Jake, and renews nothing of the others.
    vm.pc.sit(Seat::SignedOut);
    run(&cloud, &[&laptop.pc, &vm.pc], 5).await;
    vm.look(ALWAYS).await;
    assert_eq!(vm.login().await.as_deref(), Some("octo"));
    assert_eq!(service.asked(), 0);
    // Taken off his devices it gives them up.
    vm.pc.sit(Seat::Removed);
    run(&cloud, &[&vm.pc], 5).await;
    run(&cloud, &[&laptop.pc], 5).await;
    assert!(vm.record().await.is_none());
    assert!(load_tokens(&vm.name, Provider::Github).unwrap().is_none());
    assert_eq!(laptop.login().await.as_deref(), Some("octo"));
    assert_eq!(record(&cloud)["status"], "ok");
    // What the person connects there from then on is its own, and stays.
    vm.sign_in("octo").await;
    assert!(!vm.record().await.unwrap().shared);
    let vm = vm.again().await;
    run(&cloud, &[&laptop.pc, &vm.pc], 15).await;
    assert_eq!(vm.login().await.as_deref(), Some("octo"));

    // The only one keeps them as its own, and renews them as before.
    let cloud = Cloud::new(1, 0);
    let only = Computer::new(&cloud, 3, 3, &service).await;
    only.pc.sit(Seat::In(Arc::new(stand_in::seat(1, 1, 0, 1))));
    run(&cloud, &[&only.pc], 5).await;
    only.sign_in("octo").await;
    assert!(only.record().await.unwrap().shared);
    only.pc.sit(Seat::SignedOut);
    run(&cloud, &[&only.pc], 5).await;
    assert!(!only.record().await.unwrap().shared);
    assert_eq!(only.standing(), Standing::Off);
}

#[tokio::test]
async fn the_only_computer_that_starts_without_the_account_renews() {
    alone!("the_only_computer_that_starts_without_the_account_renews");
    let (service, cloud) = (Service::new().await, Cloud::new(1, 0));
    let only = Computer::new(&cloud, 1, 1, &service).await;
    run(&cloud, &[&only.pc], 5).await;
    only.sign_in("octo").await;
    let only = only.again().await;
    only.pc.cut(true);
    only.look(SOON).await;
    assert_eq!(service.asked(), 0, "it has not asked the account yet");
    run(&cloud, &[&only.pc], 5).await;
    only.look(SOON).await;
    assert_eq!(service.asked(), 1);
    only.pc.cut(false);
    run(&cloud, &[&only.pc], 60).await;
    only.look(0).await;
    assert_eq!(record(&cloud)["renewals"], 1);
    assert_eq!(
        cloud.read()[GITHUB]["tokens"]["access"],
        only.access().as_str()
    );
}

//! What of Jake's goes into the account and comes back, against an account that is as the
//! migrations make it, and one that lies.

use super::super::stand_in::{Cloud, Line, OWNER, id, on_its_own, ring, seat};
use super::*;
use noyce_core::jake::vault::Item;
use std::path::Path;

fn hashed(name: &str) -> String {
    ring(1).newest().item_name(name).unwrap()
}

/// One computer's side of the account, without a house: number 1 has him.
struct Side {
    account: Account,
    db: Arc<Mutex<Database>>,
    line: Arc<Line>,
    seat: Seated,
}

impl Side {
    fn on(cloud: &Arc<Cloud>, me: u8, db: Database) -> Self {
        let mut kept = cloud.kept();
        if kept.epoch == 0 {
            (kept.holder, kept.epoch, kept.released) = (Some(id(1)), 1, false);
        }
        drop(kept);
        let db = Arc::new(Mutex::new(db));
        let line = Line::new(cloud, me);
        Self {
            account: Account::new(db.clone(), line.clone()),
            db,
            line,
            seat: seat(me, 3, 1, 1),
        }
    }

    fn new(cloud: &Arc<Cloud>, me: u8) -> Self {
        Self::on(cloud, me, Database::open_in_memory().unwrap())
    }

    /// Noyce is started again.
    async fn again(self) -> Self {
        let account = Account::new(self.db.clone(), self.line.clone());
        account.load().await.unwrap();
        account.unlock(&self.seat).await;
        Self { account, ..self }
    }

    async fn push(&self) -> Result<usize, Trouble> {
        let mut wrote = 0;
        loop {
            let done = self.account.push(&self.seat, 1, true, &[], None).await?;
            wrote += done.wrote;
            if done.left == 0 {
                return Ok(wrote);
            }
        }
    }

    async fn pull(&self) -> Pulled {
        let swept = self.line.cloud.kept().swept;
        self.account.pull(&self.seat, swept).await.unwrap()
    }

    async fn follow(&self) {
        self.account.set_mark(|it| it.follows = true).await.unwrap();
    }

    async fn with<T>(&self, work: impl FnOnce(&Database) -> T) -> T {
        work(&*self.db.lock().await)
    }

    async fn hears(&self, text: &str) {
        self.with(|db| db.jake_add_message(text, text, Utc::now()).unwrap())
            .await;
    }

    async fn rows(&self) -> BTreeMap<String, Value> {
        self.with(|db| db.jake_rows().unwrap()).await
    }
}

/// The bytes of a database and of what SQLite keeps next to it.
fn on_disk(file: &Path) -> Vec<u8> {
    let name = file.file_name().unwrap().to_str().unwrap();
    let all = std::fs::read_dir(file.parent().unwrap()).unwrap().flatten();
    let its = all.filter(|it| it.file_name().to_str().unwrap().starts_with(name));
    its.flat_map(|it| std::fs::read(it.path()).unwrap())
        .collect()
}

fn has(bytes: &[u8], text: &str) -> bool {
    bytes.windows(text.len()).any(|it| it == text.as_bytes())
}

#[tokio::test]
async fn all_of_him_is_on_the_next_computer_and_the_account_can_read_none_of_it() {
    if !on_its_own(
        "jake::account::tests::all_of_him_is_on_the_next_computer_and_the_account_can_read_none_of_it",
    ) {
        return;
    }
    let cloud = Cloud::new(3, 1);
    let (one, two) = (Side::new(&cloud, 1), Side::new(&cloud, 2));
    let now = Utc::now();
    one.with(|db| {
        db.jake_add_message("m1", "Buy blue milk", now).unwrap();
        db.jake_react("m1", false, Some("+"), now).unwrap();
        db.jake_list_add("shopping", "blue bread", now).unwrap();
        db.jake_add_own("s1", SAID, "Blue it is.", now).unwrap();
        let mut settings = db.jake_settings().unwrap();
        (settings.keep_days, settings.concurrency) = (Some(30), 3);
        db.jake_set_settings(&settings).unwrap();
    })
    .await;
    memory::change("me", |_| Ok((Some("Likes blue.".to_owned()), ()))).unwrap();
    assert!(one.push().await.unwrap() >= 6);
    for (_, item) in &cloud.kept().items {
        assert_eq!(item.name.len(), 64, "a name says nothing");
        assert!(!has(&item.sealed, "blue") && !has(&item.sealed, "Blue"));
    }
    let before = two.with(|db| db.jake_settings().unwrap().concurrency).await;
    let pulled = two.pull().await;
    assert!(!pulled.wrong && !pulled.newer);
    assert_eq!(two.rows().await, one.rows().await);
    let said = two.with(|db| db.jake_said_elsewhere().unwrap()).await;
    assert_eq!((said.len(), &*said[0].text), (1, "Blue it is."));
    let settings = two.with(|db| db.jake_settings().unwrap()).await;
    assert_eq!(settings.keep_days, Some(30));
    assert_eq!(
        settings.concurrency, before,
        "how much he may use is said to each computer"
    );
    assert_eq!(cloud.read()["memory/me"], "Likes blue.");

    // Nothing changed, so nothing is written, by either of them and also after a start.
    assert_eq!(one.push().await, Ok(0));
    assert_eq!(one.again().await.push().await, Ok(0));
    assert_eq!(two.push().await, Ok(0), "the copy is exact");

    // What is deleted on one is gone on the other.
    two.with(|db| db.jake_drop_row("jake_list_item/1").unwrap())
        .await;
    assert_eq!(two.push().await, Ok(1));
    assert!(!cloud.read().contains_key("row/jake_list_item/1"));
}

/// Copies of the database are made, and a sign-in in one opens a service.
#[tokio::test]
async fn a_sign_in_is_never_readable_on_the_disk() {
    if !on_its_own("jake::account::tests::a_sign_in_is_never_readable_on_the_disk") {
        return;
    }
    const TOKENS: [&str; 2] = ["ghr_test-refresh-0123456789", "gho_test-access-0123456789"];
    let folder = tempfile::tempdir().unwrap();
    let cloud = Cloud::new(3, 1);
    let file = |name: &str| folder.path().join(name);
    let side = |me, name| Side::on(&cloud, me, Database::open(&file(name)).unwrap());
    let (one, two) = (side(1, "one.db"), side(2, "two.db"));
    let value = json!({"refresh": TOKENS[0], "access": TOKENS[1]});
    one.hears("in the file, as a check of this test").await;
    one.push().await.unwrap();
    let name = "connection/github";
    one.account
        .write(&one.seat, 1, name, Some(value.clone()))
        .await
        .unwrap();
    two.pull().await;
    let request = json!({"kind": "do", "request": {"type": "jake_sign_in", "tokens": value}});
    two.account
        .leave(&two.seat, &id(7), &request)
        .await
        .unwrap();
    let new = two.account.keep_safe(&two.seat, name, Some(&value)).await;
    new.unwrap();
    let clean = || {
        for name in ["one.db", "two.db"] {
            let bytes = on_disk(&file(name));
            assert!(
                has(&bytes, "as a check of this test"),
                "it reads what is there"
            );
            assert!(TOKENS.iter().all(|it| !has(&bytes, it)), "{name}");
        }
    };
    clean();
    // It is there for whoever asks, also after a start, and what was left arrives.
    let (one, two) = (one.again().await, two.again().await);
    assert_eq!(one.account.read(name), Some(value.clone()));
    assert_eq!(two.account.read(name), Some(value.clone()));
    assert_eq!(two.account.safe(&two.seat, name).await, Some(value));
    two.account.keep_safe(&two.seat, name, None).await.unwrap();
    assert_eq!(two.account.safe(&two.seat, name).await, None);
    two.account.send(&two.seat).await.unwrap();
    assert!(!two.account.is_leaving().await);
    let (waits, _) = one.account.waiting(&one.seat, 1).await.unwrap();
    assert_eq!((&*waits[0].from, &waits[0].content), (&*id(2), &request));
    clean();
}

#[tokio::test]
async fn a_newer_and_an_older_noyce_together_lose_nothing() {
    if !on_its_own("jake::account::tests::a_newer_and_an_older_noyce_together_lose_nothing") {
        return;
    }
    let cloud = Cloud::new(3, 1);
    let one = Side::new(&cloud, 1);
    one.hears("m1").await;
    one.push().await.unwrap();
    // A newer Noyce adds a mood to a message, a word for the phone, a table, a setting, and
    // writes two things in a way this one cannot read.
    let name = "row/jake_message/m1";
    let mut row = cloud.read()[name].clone();
    (row["mood"], row["shown"]) = ("sunny".into(), "for the phone".into());
    cloud.write(name, Some(&row), 1);
    cloud.write("row/jake_garden/1", Some(&json!({"plant": "fern"})), 1);
    cloud.write("garden", Some(&json!("fern")), 2);
    cloud.write("settings", Some(&json!({"met": true, "garden": true})), 1);
    let pulled = one.pull().await;
    assert!(pulled.newer && !pulled.wrong);
    let newer = cloud
        .kept()
        .items
        .iter()
        .find(|it| it.1.format == 2)
        .unwrap()
        .1
        .clone();

    // This one changes the message and the settings, also after a start.
    let one = one.again().await;
    one.with(|db| {
        db.jake_message_failed("m1", "later").unwrap();
        let mut settings = db.jake_settings().unwrap();
        assert!(settings.met);
        settings.keep_days = Some(3);
        db.jake_set_settings(&settings).unwrap();
    })
    .await;
    assert_eq!(one.push().await, Ok(2));
    let now = cloud.read();
    assert_eq!(
        (&now[name]["mood"], &now[name]["error"]),
        (&json!("sunny"), &json!("later"))
    );
    assert!(
        now[name]["shown"].is_null(),
        "worked out anew by whoever writes the row"
    );
    assert_eq!(
        (&now["settings"]["garden"], &now["settings"]["keep_days"]),
        (&json!(true), &json!(3))
    );
    assert_eq!(now["row/jake_garden/1"], json!({"plant": "fern"}));
    assert!(
        cloud.kept().items.iter().any(|it| it.1 == newer),
        "it is as it was"
    );
}

#[tokio::test]
async fn what_none_of_the_persons_devices_wrote_changes_nothing_here() {
    if !on_its_own(
        "jake::account::tests::what_none_of_the_persons_devices_wrote_changes_nothing_here",
    ) {
        return;
    }
    let cloud = Cloud::new(3, 1);
    let (one, two) = (Side::new(&cloud, 1), Side::new(&cloud, 2));
    one.hears("m1").await;
    one.hears("m2").await;
    one.push().await.unwrap();
    let first = cloud.kept().items.clone();
    one.with(|db| db.jake_message_failed("m1", "changed").unwrap())
        .await;
    one.push().await.unwrap();
    two.pull().await;
    let before = two.rows().await;
    assert_eq!(before["jake_message/m1"]["error"], "changed");

    let names = [hashed("row/jake_message/m1"), hashed("row/jake_message/m2")];
    // As the account might answer: `change` gets the item of the first message.
    let lie = |change: &dyn Fn(&mut Item)| {
        let mut kept = cloud.kept();
        kept.position += 1;
        let at = kept.position;
        let of = kept
            .items
            .iter_mut()
            .find(|it| it.1.name == names[0])
            .unwrap();
        change(&mut of.1);
        of.0 = at;
    };
    let good = |name: &str| {
        let found = first.iter().find(|it| it.1.name == *name);
        found.unwrap().1.clone()
    };
    let now = cloud
        .kept()
        .items
        .iter()
        .find(|it| it.1.name == names[0])
        .unwrap()
        .1
        .clone();
    type Lie<'a> = Box<dyn Fn(&mut Item) + 'a>;
    let lies: [(&str, Lie<'_>); 5] = [
        (
            "an older version again",
            Box::new(|it| *it = good(&names[0])),
        ),
        (
            "an older one under a new number",
            Box::new(|it| {
                *it = Item {
                    version: 9,
                    ..good(&names[0])
                };
            }),
        ),
        (
            "another message in its place",
            Box::new(|it| {
                it.sealed = good(&names[1]).sealed;
                it.version = 9;
            }),
        ),
        (
            "something of its own",
            Box::new(|it| {
                it.sealed = vec![7; 80];
                it.version = 9;
            }),
        ),
        (
            "that it was deleted",
            Box::new(|it| {
                it.deleted = true;
                it.version = 9;
            }),
        ),
    ];
    for (what, change) in &lies {
        let two = Side {
            account: Account::new(two.db.clone(), two.line.clone()),
            db: two.db.clone(),
            line: two.line.clone(),
            seat: seat(2, 3, 1, 1),
        };
        two.account.load().await.unwrap();
        lie(change);
        assert!(two.pull().await.wrong, "{what} is noticed");
        assert_eq!(two.rows().await, before, "{what}");
        lie(&|it| *it = now.clone());
    }
}

#[tokio::test]
async fn an_answer_that_was_lost_makes_no_second_version() {
    if !on_its_own("jake::account::tests::an_answer_that_was_lost_makes_no_second_version") {
        return;
    }
    let cloud = Cloud::new(3, 1);
    let one = Side::new(&cloud, 1);
    one.follow().await;
    one.hears("m1").await;
    *one.line.loses.lock().unwrap() = Some("noyce_jake_put_all");
    assert_eq!(one.push().await, Err(Trouble::Away));
    one.with(|db| db.jake_message_failed("m1", "since").unwrap())
        .await;
    assert_eq!(one.push().await, Err(Trouble::Behind));
    let pulled = one.pull().await;
    assert!(!pulled.wrong);
    let row = &one.rows().await["jake_message/m1"];
    assert_eq!(
        row["error"], "since",
        "what is here is newer than its own write"
    );
    assert_eq!(one.push().await, Ok(1), "only what changed since");
    assert_eq!(cloud.read()["row/jake_message/m1"]["error"], "since");
    let kept = cloud.kept();
    let versions = |name: &str| {
        kept.items
            .iter()
            .find(|it| it.1.name == hashed(name))
            .unwrap()
            .1
            .version
    };
    assert_eq!(
        (versions("row/jake_message/m1"), versions("settings")),
        (2, 1)
    );
}

#[tokio::test]
async fn a_text_that_is_too_long_is_cut_and_says_so_and_the_rest_arrives() {
    if !on_its_own(
        "jake::account::tests::a_text_that_is_too_long_is_cut_and_says_so_and_the_rest_arrives",
    ) {
        return;
    }
    let cloud = Cloud::new(3, 1);
    let (one, two) = (Side::new(&cloud, 1), Side::new(&cloud, 2));
    let long = "\u{1F33F}\"\n".repeat(90_000);
    one.with(|db| {
        db.jake_add_message("long", &long, Utc::now()).unwrap();
        db.jake_add_message("short", "Hi", Utc::now()).unwrap();
        // A name that is too long for an item.
        db.jake_add_message(&"n".repeat(400), "Hi", Utc::now())
            .unwrap();
    })
    .await;
    one.push().await.unwrap();
    assert_eq!(one.push().await, Ok(0), "cut once, not again and again");
    assert!(
        cloud
            .kept()
            .items
            .iter()
            .all(|it| it.1.sealed.len() <= MAX_ITEM + 64)
    );
    two.pull().await;
    let rows = two.rows().await;
    let text = rows["jake_message/long"]["text"].as_str().unwrap();
    assert!(
        text.ends_with(CUT)
            // Six bytes of it are eight in the account.
            && text.len() > MAX_ITEM / 8 * 6 - 1_000
            && long.starts_with(&text[..text.len() - CUT.len()])
    );
    assert_eq!(rows["jake_message/short"]["text"], "Hi");
    assert!(rows.contains_key(&format!("jake_message/{}", "n".repeat(400))));
    // It is deleted by the name it has here.
    one.with(|db| {
        db.jake_drop_row(&format!("jake_message/{}", "n".repeat(400)))
            .unwrap()
    })
    .await;
    one.push().await.unwrap();
    two.pull().await;
    assert_eq!(two.rows().await.len(), 2);
}

#[tokio::test]
async fn a_computer_that_was_off_for_long_learns_of_deletions_that_were_cleared_away() {
    if !on_its_own(
        "jake::account::tests::a_computer_that_was_off_for_long_learns_of_deletions_that_were_cleared_away",
    ) {
        return;
    }
    let cloud = Cloud::new(3, 1);
    let (one, two) = (Side::new(&cloud, 1), Side::new(&cloud, 2));
    for it in ["m1", "m2", "m3"] {
        one.hears(it).await;
    }
    one.push().await.unwrap();
    two.pull().await;
    one.with(|db| db.jake_drop_row("jake_message/m2").unwrap())
        .await;
    one.hears("m4").await;
    one.push().await.unwrap();
    {
        let mut kept = cloud.kept();
        let gone = kept.items.iter().find(|it| it.1.deleted).unwrap().0;
        kept.items.retain(|it| !it.1.deleted);
        kept.swept = gone;
    }
    two.pull().await;
    let there: Vec<String> = two.rows().await.into_keys().collect();
    assert_eq!(
        there,
        ["jake_message/m1", "jake_message/m3", "jake_message/m4"]
    );
    // Nobody can prove such a deletion, so what it took is kept in a file.
    let home = std::fs::read_dir(noyce_platform::noyce_home())
        .unwrap()
        .flatten();
    let copy = home
        .map(|it| it.path())
        .find(|it| it.to_string_lossy().contains("jake-before-"));
    let copy: Value = serde_json::from_slice(&std::fs::read(copy.unwrap()).unwrap()).unwrap();
    assert_eq!(copy["row/jake_message/m2"]["text"], "m2");
    // The same message once more starts as a new one.
    one.hears("m2").await;
    assert_eq!(one.push().await, Err(Trouble::Behind));
    one.pull().await;
    one.push().await.unwrap();
    two.pull().await;
    assert!(two.rows().await.contains_key("jake_message/m2"));
}

/// Whoever was removed has the older keys and must not be able to read anything any more.
#[tokio::test]
async fn with_a_new_key_everything_is_sealed_again() {
    if !on_its_own("jake::account::tests::with_a_new_key_everything_is_sealed_again") {
        return;
    }
    let cloud = Cloud::new(3, 1);
    let (mut one, two) = (Side::new(&cloud, 1), Side::new(&cloud, 2));
    one.hears("m1").await;
    one.push().await.unwrap();
    let name = "connection/github";
    one.account
        .write(&one.seat, 1, name, Some(json!("token")))
        .await
        .unwrap();
    two.pull().await;
    two.account
        .leave(&two.seat, &id(7), &json!({"kind": "say"}))
        .await
        .unwrap();
    cloud.kept().generation = 2;
    assert_eq!(one.push().await, Ok(0), "it does not know yet");
    one.hears("m2").await;
    assert_eq!(one.push().await, Err(Trouble::Key));
    one.seat = seat(1, 3, 1, 2);
    one.push().await.unwrap();
    assert!(cloud.kept().items.iter().all(|it| it.1.generation == 2));
    assert_eq!(cloud.read()[name], "token");
    assert_eq!(one.push().await, Ok(0));
    // One with the old key alone stops, and changes nothing.
    let swept = cloud.kept().swept;
    let old = two.account.pull(&two.seat, swept).await;
    assert_eq!(old, Err(Trouble::Key));
    assert_eq!(two.rows().await.len(), 1);
    // With the new one it goes on, and what waited to be left is sealed with it.
    let two = Side {
        seat: seat(2, 3, 1, 2),
        ..two
    };
    two.pull().await;
    assert_eq!(two.rows().await.len(), 2);
    two.account.send(&two.seat).await.unwrap();
    assert_eq!(one.account.waiting(&one.seat, 1).await.unwrap().0.len(), 1);
}

#[tokio::test]
async fn only_what_an_approved_device_left_is_read() {
    if !on_its_own("jake::account::tests::only_what_an_approved_device_left_is_read") {
        return;
    }
    let cloud = Cloud::new(3, 1);
    let one = Side::new(&cloud, 1);
    let say = json!({"kind": "say", "id": "m1", "text": "Hi"});
    cloud.leave(3, 21, &say);
    // Signed in and not approved: it has no key, or is not on the list.
    cloud.leave(8, 22, &say);
    cloud.leave(3, 23, &say);
    cloud.kept().inbox[2].0.sealed[30] ^= 1;
    let (waits, newer) = one.account.waiting(&one.seat, 1).await.unwrap();
    assert_eq!((waits.len(), newer), (1, 0));
    assert_eq!((&*waits[0].id, &*waits[0].from), (&*id(21), &*id(3)));
    assert_eq!(cloud.waiting(), 1, "the others are thrown away");
    // One from a newer Noyce waits for an update.
    cloud.leave_as(3, 24, 2, &say);
    let (waits, newer) = one.account.waiting(&one.seat, 1).await.unwrap();
    assert_eq!((waits.len(), newer, cloud.waiting()), (1, 1, 2));
}

#[tokio::test]
async fn of_a_file_only_its_name_and_where_it_is_go_to_the_account() {
    if !on_its_own(
        "jake::account::tests::of_a_file_only_its_name_and_where_it_is_go_to_the_account",
    ) {
        return;
    }
    let cloud = Cloud::new(3, 1);
    let one = Side::new(&cloud, 1);
    std::fs::create_dir_all(chat::folder()).unwrap();
    let file = chat::folder().join("plan.png");
    std::fs::write(&file, "what is in the picture").unwrap();
    let text = format!("Look: {}", file.display());
    one.with(|db| db.jake_add_message("m1", &text, Utc::now()).unwrap())
        .await;
    one.push().await.unwrap();
    let there = cloud.read();
    let about = json!({"name": "plan.png", "type": "image/png", "size": 22, "device": id(1)});
    assert_eq!(there["file/plan.png"], about);
    let message = &there["row/jake_message/m1"];
    assert_eq!(message["text"], format!("Look: {HERE}plan.png"));
    let folder = chat::folder().to_string_lossy().into_owned();
    let all = json!(there).to_string();
    assert!(!all.contains("what is in the picture") && !all.contains(&folder));
    assert_eq!(at_home(message["text"].clone()), text);

    std::fs::remove_file(&file).unwrap();
    one.push().await.unwrap();
    assert!(!cloud.read().contains_key("file/plan.png"));
}

#[tokio::test]
async fn an_item_is_written_once_and_whoever_follows_it_is_told() {
    if !on_its_own("jake::account::tests::an_item_is_written_once_and_whoever_follows_it_is_told") {
        return;
    }
    let cloud = Cloud::new(3, 1);
    let (one, two) = (Side::new(&cloud, 1), Side::new(&cloud, 2));
    let (his, other) = (follow("connection/"), follow("projects"));
    let told = async |of: &Arc<Notify>| {
        let wait = tokio::time::timeout(Duration::from_millis(20), of.notified());
        wait.await.is_ok()
    };
    let name = "connection/github";
    let write = async |value: Option<Value>| one.account.write(&one.seat, 1, name, value).await;
    write(Some(json!({"a": 1}))).await.unwrap();
    assert!(told(&his).await && !told(&other).await);
    write(Some(json!({"a": 1}))).await.unwrap();
    assert_eq!(cloud.kept().position, 1, "the same again is no write");
    two.pull().await;
    assert!(told(&his).await);
    assert_eq!(two.account.read(name), Some(json!({"a": 1})));
    // The account did not take it: then it is not so here either.
    one.line
        .cut
        .store(true, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(write(Some(json!({"a": 2}))).await, Err(Trouble::Away));
    assert_eq!(one.account.read(name), Some(json!({"a": 1})));
    one.line
        .cut
        .store(false, std::sync::atomic::Ordering::Relaxed);
    write(None).await.unwrap();
    two.pull().await;
    assert_eq!(
        (one.account.read(name), two.account.read(name)),
        (None, None)
    );
    // Rows have a table, and are never written this way.
    let row = one
        .account
        .write(&one.seat, 1, "row/jake_message/1", Some(json!({})))
        .await;
    assert!(matches!(row, Err(Trouble::Here(_))));
    assert_eq!(OWNER, one.seat.owner);
}

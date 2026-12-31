//! What of Jake's goes into the account and comes back, against an account that is as the
//! migrations make it, and one that lies.

use super::super::engine_tests;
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
        self.account.pull(&self.seat, swept, false).await.unwrap()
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

/// He moved from the second computer to the first, and the chat is cleared there.
#[tokio::test]
async fn a_chat_cleared_on_one_computer_is_gone_on_the_one_where_he_said_it() {
    for keep in [false, true] {
        let cloud = Cloud::new(3, 1);
        let (one, two) = (Side::new(&cloud, 1), Side::new(&cloud, 2));
        let project = noyce_core::Project {
            id: "p".into(),
            canonical_key: "p".into(),
            repo_root: "/p".into(),
            git_branch: None,
            name: "p".into(),
        };
        {
            let mut db = two.db.lock().await;
            db.commit_batch(&[project], &[], &[], &[], &[], &engine_tests::log("p"))
                .unwrap();
            for (host, text) in [("h1", "Hello."), ("h2", "Star.")] {
                db.jake_add_session(host, None, "chat", "codex").unwrap();
                engine_tests::spoke(&mut db, text, host, text, noyce_core::SessionState::Idle);
                // What was asked next: two answers in a row would be one.
                db.insert_chat_event(&noyce_core::ChatEvent {
                    event_id: format!("asked after {text}"),
                    session_id: format!("codex:{text}"),
                    turn_index: Utc::now().timestamp_micros(),
                    role: noyce_core::ChatRole::User,
                    content: "And now?".into(),
                    tool_name: None,
                    status: None,
                    created_at: Utc::now(),
                })
                .unwrap();
            }
        }
        let shown = || async {
            two.with(|db| {
                let (thread, _) = super::super::chat::read_from(db, false, DateTime::UNIX_EPOCH)?;
                Ok::<_, Error>(thread.into_iter().map(|it| it.text).collect::<Vec<_>>())
            })
            .await
            .unwrap()
        };
        assert_eq!(shown().await, ["Hello.", "Star."]);
        let star = "codex:Star./Star.";
        two.with(|db| db.jake_star(star, true, Utc::now()).unwrap())
            .await;
        two.push().await.unwrap();
        one.pull().await;

        one.with(|db| {
            let now = Utc::now();
            db.jake_clear_chat(now, keep).unwrap();
            let mut settings = db.jake_settings().unwrap();
            settings.cleared_at = Some(now);
            db.jake_set_settings(&settings).unwrap();
        })
        .await;
        one.push().await.unwrap();
        two.pull().await;
        let left: &[&str] = if keep { &["Star."] } else { &[] };
        assert_eq!(shown().await, left, "keep: {keep}");
        assert_eq!(two.push().await, Ok(0), "nothing of it comes back");
    }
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
    let waits = one.account.waiting(&one.seat, 1).await.unwrap().all;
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
    // The newer one writes the message in a way this one cannot read. It stays here as it was.
    let before = one.rows().await;
    cloud.write(name, Some(&row), 2);
    let there = cloud.read();
    assert!(one.pull().await.newer);
    assert!(before.contains_key("jake_message/m1") && one.rows().await == before);
    one.push().await.unwrap();
    assert_eq!(cloud.read()[name], there[name]);
}

/// The same computer once the next key is there and nothing older is read any more.
fn later(it: Side, me: u8) -> Side {
    let mut seat = seat(me, 3, 1, 2);
    seat.ring.raise_floor(2);
    Side { seat, ..it }
}

/// Everything is read again at the next look.
fn clear_away(cloud: &Cloud) {
    let mut kept = cloud.kept();
    kept.items.retain(|it| !it.1.deleted);
    kept.position += 1;
    kept.swept = kept.position;
}

/// A newer Noyce wrote it, and did not come back in time to seal it with the next key.
#[tokio::test]
async fn what_is_left_under_an_older_key_stays_there_and_counts() {
    if !on_its_own("jake::account::tests::what_is_left_under_an_older_key_stays_there_and_counts") {
        return;
    }
    let cloud = Cloud::new(4, 1);
    let (one, two) = (Side::new(&cloud, 1), Side::new(&cloud, 2));
    std::fs::create_dir_all(chat::folder()).unwrap();
    let file = chat::folder().join("plan.png");
    std::fs::write(&file, "a picture").unwrap();
    one.hears("m1").await;
    one.hears("m2").await;
    one.push().await.unwrap();
    two.pull().await;
    let left = ["file/plan.png", "row/jake_mood/x"];
    for name in left {
        cloud.write(name, Some(&json!({"mood": "new"})), 9);
    }
    for it in [&one, &two] {
        let pulled = it.pull().await;
        assert!(pulled.newer && !pulled.wrong);
    }
    assert!(file.exists(), "it is only told in another way");
    cloud.kept().generation = 2;
    let (one, two) = (later(one, 1), later(two, 2));
    one.push().await.unwrap();
    let of = |name: &str| left.map(hashed).contains(&name.to_owned());
    let there = || -> Vec<(i64, Item)> {
        let kept = cloud.kept();
        kept.items
            .iter()
            .filter(|it| of(&it.1.name))
            .cloned()
            .collect()
    };
    let before = there();
    assert!(before.len() == 2 && before.iter().all(|it| it.1.generation == 1));
    // One that never read it knows that it is there.
    let new = later(Side::new(&cloud, 3), 3);
    let pulled = new.pull().await;
    assert!(pulled.late && !pulled.newer && !pulled.wrong && !pulled.missing);
    // What was deleted is still proven on all of them.
    one.with(|db| db.jake_drop_row("jake_message/m2").unwrap())
        .await;
    one.push().await.unwrap();
    clear_away(&cloud);
    for it in [&two, &new] {
        let pulled = it.pull().await;
        assert!(pulled.late && !pulled.missing && !pulled.wrong);
        let rows = it.rows().await;
        assert!(rows.contains_key("jake_message/m1") && !rows.contains_key("jake_message/m2"));
    }
    assert!(there() == before && file.exists());
    // That Noyce deletes it after all, and the account clears that away.
    cloud.kept().items.retain(|it| !of(&it.1.name));
    let is = {
        let kept = cloud.kept();
        let there = kept.items.iter().filter(|it| it.1.name != hashed(ALL));
        let there: Vec<String> = there.map(|it| Seen::of(&it.1, true).digest).collect();
        sum(there.iter().map(String::as_str))
    };
    cloud.write(ALL, Some(&json!(is)), 1);
    clear_away(&cloud);
    for it in [&one, &two, &new] {
        assert!(!it.pull().await.missing);
    }
    // Nobody counts it any more.
    one.hears("m3").await;
    one.push().await.unwrap();
    clear_away(&cloud);
    for it in [&two, &new] {
        let pulled = it.pull().await;
        assert!(!pulled.missing && !pulled.wrong && !pulled.late);
        assert!(it.rows().await.contains_key("jake_message/m3"));
    }
}

/// The account was full for so long that nothing could be sealed again in time.
#[tokio::test]
async fn he_goes_on_where_everything_is_under_an_older_key() {
    if !on_its_own("jake::account::tests::he_goes_on_where_everything_is_under_an_older_key") {
        return;
    }
    let cloud = Cloud::new(4, 1);
    let one = Side::new(&cloud, 1);
    let github = "connection/github";
    one.hears("m1").await;
    one.account
        .write(&one.seat, 1, github, Some(json!("token")))
        .await
        .unwrap();
    one.push().await.unwrap();
    cloud.kept().generation = 2;
    // A new computer reads none of it, and can still write what is new.
    let new = later(Side::new(&cloud, 3), 3);
    let pulled = new.pull().await;
    assert!(pulled.late && !pulled.wrong);
    new.hears("m2").await;
    new.push().await.unwrap();
    assert!(cloud.read().contains_key("row/jake_message/m1"));
    // The one that has all of it opens its own copy, and seals everything again.
    let one = later(one, 1).again().await;
    assert_eq!(one.account.read(github), Some(json!("token")));
    clear_away(&cloud);
    let pulled = one.pull().await;
    assert!(!pulled.wrong && !pulled.missing && !pulled.late);
    one.push().await.unwrap();
    assert!(cloud.kept().items.iter().all(|it| it.1.generation == 2));
    assert_eq!(cloud.read()[github], "token");
    new.pull().await;
    assert_eq!(new.rows().await, one.rows().await);
    // With the older key a removed device puts nothing in the place of that.
    let name = "row/jake_message/m1";
    let seen = Seen {
        version: 99,
        generation: 1,
        digest: String::new(),
        understood: true,
    };
    let content = json!({"name": name, "value": {"text": "forged"}}).to_string();
    let forged = ring(1).write_item(
        OWNER,
        name,
        Some(&seen),
        1,
        [7; 16],
        Some(content.as_bytes()),
    );
    {
        let mut kept = cloud.kept();
        kept.position += 1;
        let position = kept.position;
        kept.items.retain(|it| it.1.name != hashed(name));
        kept.items.push((position, forged.unwrap().0));
    }
    assert!(new.pull().await.wrong);
    assert_eq!(new.rows().await, one.rows().await);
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
    let seen = Seen::of(&now, true);
    let content = json!({"name": "row/jake_message/m2", "value": {"text": "x"}}).to_string();
    let named = ring(1).write_item(
        OWNER,
        "row/jake_message/m1",
        Some(&seen),
        1,
        [7; 16],
        Some(content.as_bytes()),
    );
    let named = named.unwrap().0;
    type Lie<'a> = Box<dyn Fn(&mut Item) + 'a>;
    let lies: [(&str, Lie<'_>); 6] = [
        (
            "one that says it is another message",
            Box::new(|it| *it = named.clone()),
        ),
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
    let on = Side::new(&cloud, 3);
    for it in ["m1", "m2", "m3"] {
        one.hears(it).await;
    }
    let github = "connection/github";
    let write = async |value| one.account.write(&one.seat, 1, github, value).await;
    write(Some(json!("token"))).await.unwrap();
    one.push().await.unwrap();
    two.pull().await;
    one.with(|db| db.jake_drop_row("jake_message/m2").unwrap())
        .await;
    write(None).await.unwrap();
    one.hears("m4").await;
    one.push().await.unwrap();
    // This one was on all the time.
    on.pull().await;
    {
        let mut kept = cloud.kept();
        let gone = kept.items.iter().filter(|it| it.1.deleted);
        let gone = gone.map(|it| it.0).max().unwrap();
        kept.items.retain(|it| !it.1.deleted);
        kept.swept = gone;
    }
    let pulled = two.pull().await;
    assert!(!pulled.missing && !pulled.wrong);
    let there: Vec<String> = two.rows().await.into_keys().collect();
    assert_eq!(
        there,
        ["jake_message/m1", "jake_message/m3", "jake_message/m4"]
    );
    assert_eq!(two.account.read(github), None);
    // The same message once more starts as a new one, for those who know it as deleted too.
    one.hears("m2").await;
    assert_eq!(one.push().await, Err(Trouble::Behind));
    one.pull().await;
    assert_eq!(one.push().await, Ok(1));
    assert!(one.rows().await.contains_key("jake_message/m2"));
    for it in [&two, &on] {
        let pulled = it.pull().await;
        assert!(!pulled.missing && !pulled.wrong);
        assert!(it.rows().await.contains_key("jake_message/m2"));
    }
}

/// Something is deleted, and the account clears that away, between two parts of a first reading.
#[tokio::test]
async fn what_is_cleared_away_while_it_is_read_does_not_stay_here() {
    if !on_its_own("jake::account::tests::what_is_cleared_away_while_it_is_read_does_not_stay_here")
    {
        return;
    }
    let cloud = Cloud::new(3, 1);
    let one = Side::new(&cloud, 1);
    one.hears("m1").await;
    one.hears("m2").await;
    one.push().await.unwrap();
    let before = cloud.kept().clone();
    one.with(|db| db.jake_drop_row("jake_message/m2").unwrap())
        .await;
    one.push().await.unwrap();
    let mut after = std::mem::replace(&mut *cloud.kept(), before);
    let gone = after.items.iter().filter(|it| it.1.deleted);
    after.swept = gone.map(|it| it.0).max().unwrap();
    after.items.retain(|it| !it.1.deleted);
    let new = Side::new(&cloud, 3);
    *new.line.then.lock().unwrap() = Some(Box::new(move |kept| *kept = after));
    for _ in 0..2 {
        let pulled = new.pull().await;
        assert!(!pulled.missing && !pulled.wrong);
    }
    assert_eq!(new.rows().await, one.rows().await);
    assert!(!new.rows().await.contains_key("jake_message/m2"));
}

/// Whoever has the newest key can write anything with it. That ends when it is removed.
#[tokio::test]
async fn what_a_removed_device_said_of_the_sum_ends_with_its_key() {
    if !on_its_own("jake::account::tests::what_a_removed_device_said_of_the_sum_ends_with_its_key")
    {
        return;
    }
    let cloud = Cloud::new(3, 1);
    let (one, two) = (Side::new(&cloud, 1), Side::new(&cloud, 2));
    one.hears("m1").await;
    one.hears("m2").await;
    one.push().await.unwrap();
    // It names a version of the sum that nobody reaches, and something that is no version.
    for (at, all) in [(1, json!(i64::MAX)), (2, json!("x"))] {
        let (key, name) = (ring(1), format!("connection/{at}"));
        let content = json!({"name": name, "value": "x", "by": id(3), "all": all}).to_string();
        let item = key.write_item(OWNER, &name, None, 1, [at; 16], Some(content.as_bytes()));
        let mut kept = cloud.kept();
        kept.position += 1;
        let position = kept.position;
        kept.items.push((position, item.unwrap().0));
    }
    for it in [&one, &two] {
        assert!(!it.pull().await.wrong);
    }
    // It is removed, and everything is sealed with the next key.
    cloud.kept().generation = 2;
    let one = Side {
        seat: seat(1, 3, 1, 2),
        ..one
    };
    let two = Side {
        seat: seat(2, 3, 1, 2),
        ..two
    };
    one.with(|db| db.jake_drop_row("jake_message/m2").unwrap())
        .await;
    one.push().await.unwrap();
    {
        let mut kept = cloud.kept();
        let gone = kept.items.iter().filter(|it| it.1.deleted);
        let gone = gone.map(|it| it.0).max().unwrap();
        kept.items.retain(|it| !it.1.deleted);
        kept.swept = gone;
    }
    // What was deleted goes, and a name may count from one again.
    let pulled = two.pull().await;
    assert!(!pulled.missing && !pulled.wrong);
    assert!(!two.rows().await.contains_key("jake_message/m2"));
    one.hears("m2").await;
    assert_eq!(one.push().await, Err(Trouble::Behind));
    one.pull().await;
    assert_eq!(one.push().await, Ok(1));
    let pulled = two.pull().await;
    assert!(!pulled.missing && !pulled.wrong);
    assert!(two.rows().await.contains_key("jake_message/m2"));
}

/// A phone makes the same one: the value is in `web/test/jake-vault.test.mjs` too.
#[test]
fn what_all_of_it_is_has_one_sum_in_whatever_order_it_comes() {
    let is = "fb8e20fc2e4c3f248c60c39bd652f3c1347298bb977b8b4d5903b85055620603";
    assert_eq!(sum(["b", "a"].into_iter()), is);
}

/// The server may say of anything that it was deleted long ago. It cannot prove that.
#[tokio::test]
async fn an_account_that_leaves_things_out_takes_nothing_from_anyone() {
    if !on_its_own(
        "jake::account::tests::an_account_that_leaves_things_out_takes_nothing_from_anyone",
    ) {
        return;
    }
    let cloud = Cloud::new(3, 1);
    let (one, two) = (Side::new(&cloud, 1), Side::new(&cloud, 2));
    for it in ["m1", "m2", "m3", "m4"] {
        one.hears(it).await;
    }
    let github = "connection/github";
    one.account
        .write(&one.seat, 1, github, Some(json!("token")))
        .await
        .unwrap();
    one.push().await.unwrap();
    two.pull().await;
    let before = two.rows().await;
    one.hears("m5").await;
    one.push().await.unwrap();
    let honest = cloud.kept().items.clone();
    let before_it = honest.clone();
    let out = |names: &[&str]| {
        let names: Vec<String> = names.iter().map(|it| hashed(it)).collect();
        let mut kept = cloud.kept();
        kept.items.retain(|it| !names.contains(&it.1.name));
        kept.position += 1;
        kept.swept = kept.position;
    };
    // Half of it, all of it, and only what would show it.
    let half = ["row/jake_message/m1", "row/jake_message/m2", github];
    let all: Vec<String> = cloud.read().into_keys().collect();
    let all: Vec<&str> = all.iter().map(String::as_str).collect();
    for left_out in [&half[..], &all, &[&half[..], &[ALL]].concat()] {
        cloud.kept().items = honest.clone();
        out(left_out);
        let pulled = two.pull().await;
        assert!(pulled.missing);
        let rows = two.rows().await;
        assert!(before.iter().all(|it| rows.get(it.0) == Some(it.1)));
        assert_eq!(two.account.read(github), Some(json!("token")));
    }
    // It shows a new message and holds back what goes with it, and then says that it was never
    // more than before.
    cloud.kept().items = honest.clone();
    out(&[]);
    two.pull().await;
    one.pull().await;
    one.hears("m6").await;
    one.push().await.unwrap();
    let honest = cloud.kept().items.clone();
    let shown = |held_back: &str| {
        let mut kept = cloud.kept();
        kept.items.retain(|it| it.1.name != hashed(held_back));
        let old = before_it.iter().find(|it| it.1.name == hashed(held_back));
        kept.items.extend(old.cloned());
    };
    shown(ALL);
    two.pull().await;
    assert!(two.rows().await.contains_key("jake_message/m6"));
    out(&["row/jake_message/m6"]);
    assert!(two.pull().await.missing);
    assert!(two.rows().await.contains_key("jake_message/m6"));
    // The computer that has him says so as well, keeps all, and writes it again.
    cloud.kept().items = honest;
    out(&half);
    let had = one.rows().await;
    let one = one.again().await;
    assert!(one.pull().await.missing);
    assert_eq!(one.rows().await, had);
    assert_eq!(one.account.read(github), Some(json!("token")));
    assert_eq!(one.push().await, Ok(3));
    let there = cloud.read();
    assert!(half.iter().all(|it| there.contains_key(*it)));
    // It counts from one there, and the other computer still goes along.
    let pulled = two.pull().await;
    assert!(!pulled.missing && !pulled.wrong);
    one.with(|db| db.jake_message_failed("m1", "later").unwrap())
        .await;
    one.push().await.unwrap();
    assert!(!two.pull().await.wrong);
    assert_eq!(two.rows().await, one.rows().await);
    assert_eq!(two.rows().await["jake_message/m1"]["error"], "later");
}

/// A computer that only follows finds something missing. When he comes to it, it is written again.
#[tokio::test]
async fn what_the_account_lost_is_written_again_by_the_next_one_that_has_him() {
    if !on_its_own(
        "jake::account::tests::what_the_account_lost_is_written_again_by_the_next_one_that_has_him",
    ) {
        return;
    }
    let cloud = Cloud::new(3, 1);
    let (one, two) = (Side::new(&cloud, 1), Side::new(&cloud, 2));
    one.hears("m1").await;
    one.hears("m2").await;
    one.push().await.unwrap();
    two.pull().await;
    {
        let mut kept = cloud.kept();
        kept.items
            .retain(|it| it.1.name != hashed("row/jake_message/m1"));
        kept.position += 1;
        kept.swept = kept.position;
    }
    assert!(two.pull().await.missing);
    let two = two.again().await;
    let swept = cloud.kept().swept;
    let pulled = two.account.pull(&two.seat, swept, true).await.unwrap();
    assert!(pulled.missing && two.account.mark().doubt);
    assert_eq!(two.push().await, Ok(1));
    assert!(cloud.read().contains_key("row/jake_message/m1"));
    let pulled = two.account.pull(&two.seat, swept, true).await.unwrap();
    assert!(!pulled.missing && !two.account.mark().doubt);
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
    let old = two.account.pull(&two.seat, swept, false).await;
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
    let waits = one.account.waiting(&one.seat, 1).await.unwrap();
    assert_eq!((waits.all.len(), waits.unread), (1, 0));
}

/// What a device knows after others were removed, everything was sealed again, and nothing older
/// than `floor` is read any more.
fn after_a_removal(me: u8, floor: i64) -> Seated {
    let mut it = seat(me, 2, 0, 2);
    it.ring.raise_floor(floor);
    it
}

/// Cut off right after it renewed a sign-in, and a device was removed meanwhile.
#[tokio::test]
async fn a_renewed_sign_in_kept_here_is_read_after_a_removal() {
    if !on_its_own("jake::account::tests::a_renewed_sign_in_kept_here_is_read_after_a_removal") {
        return;
    }
    let side = Side::new(&Cloud::new(3, 1), 2);
    let (name, value) = ("connection/github", json!({"it": "new"}));
    let kept = side.account.keep_safe(&side.seat, name, Some(&value)).await;
    kept.unwrap();
    let now = after_a_removal(2, 2);
    assert!(
        now.ring.key(1).is_err(),
        "nothing older is taken from outside"
    );
    assert_eq!(side.account.safe(&now, name).await, Some(value));
}

#[tokio::test]
async fn what_waited_here_through_a_removal_arrives_once() {
    if !on_its_own("jake::account::tests::what_waited_here_through_a_removal_arrives_once") {
        return;
    }
    let cloud = Cloud::new(3, 1);
    let (one, two) = (Side::new(&cloud, 1), Side::new(&cloud, 2));
    let say = json!({"kind": "say", "id": "m1", "text": "Hi"});
    two.account.leave(&two.seat, &id(7), &say).await.unwrap();
    // It was off while the phone was removed, and hears of all of it at once.
    cloud.kept().generation = 2;
    let one = Side {
        seat: after_a_removal(1, 2),
        ..one
    };
    let two = Side {
        seat: after_a_removal(2, 2),
        ..two
    };
    let two = two.again().await;
    for _ in 0..2 {
        assert_eq!(two.account.send(&two.seat).await, Ok(0));
    }
    assert!(!two.account.is_leaving().await);
    let waits = one.account.waiting(&one.seat, 1).await.unwrap();
    assert_eq!((waits.all.len(), waits.unread), (1, 0));
    let it = &waits.all[0];
    assert_eq!((&*it.id, &*it.from, &it.content), (&*id(7), &*id(2), &say));
    assert_eq!(one.account.taken(&one.seat, 1, &id(7)).await, Ok(true));
    assert_eq!(cloud.waiting(), 0);
}

#[tokio::test]
async fn what_waits_in_the_account_through_a_removal_is_read_or_stays() {
    if !on_its_own(
        "jake::account::tests::what_waits_in_the_account_through_a_removal_is_read_or_stays",
    ) {
        return;
    }
    let cloud = Cloud::new(3, 1);
    let one = Side::new(&cloud, 1);
    let say = json!({"kind": "say", "id": "m1", "text": "Hi"});
    let ids =
        |waits: &Waiting| -> Vec<String> { waits.all.iter().map(|it| it.id.clone()).collect() };
    cloud.leave(2, 21, &say);
    // The phone is removed. What it leaves is not listened to, with the key it had.
    cloud.leave(3, 22, &say);
    cloud.kept().generation = 2;
    let seat = after_a_removal(1, 1);
    let waits = one.account.waiting(&seat, 1).await.unwrap();
    assert_eq!((ids(&waits), waits.unread), (vec![id(21)], 0));
    assert_eq!(cloud.waiting(), 1);
    // Once nothing older is read, whoever has that key could have written it. It is not believed,
    // and it is not thrown away either: the person is told.
    let seat = after_a_removal(1, 2);
    let waits = one.account.waiting(&seat, 1).await.unwrap();
    assert_eq!((waits.all.len(), waits.unread, cloud.waiting()), (0, 1, 1));
    // The removed phone once more, in its own name.
    cloud.kept().generation = 1;
    cloud.leave(3, 23, &say);
    cloud.kept().generation = 2;
    let waits = one.account.waiting(&seat, 1).await.unwrap();
    assert_eq!((waits.all.len(), waits.unread, cloud.waiting()), (0, 1, 1));
}

/// Only so many are read at once, the oldest first.
#[tokio::test]
async fn what_nobody_can_read_hides_nothing_that_came_later() {
    if !on_its_own("jake::account::tests::what_nobody_can_read_hides_nothing_that_came_later") {
        return;
    }
    let cloud = Cloud::new(3, 1);
    let one = Side::new(&cloud, 1);
    let say = json!({"kind": "say", "id": "m1", "text": "Hi"});
    for number in 1..=250 {
        cloud.leave_as(2, number, 9, &say);
    }
    cloud.leave(2, 251, &say);
    let waits = one.account.waiting(&one.seat, 1).await.unwrap();
    assert_eq!((waits.all.len(), waits.newer), (1, 250));
    assert_eq!(waits.all[0].id, id(251));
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
    let waits = one.account.waiting(&one.seat, 1).await.unwrap();
    assert_eq!((waits.all.len(), waits.newer, waits.unread), (1, 0, 0));
    let it = &waits.all[0];
    assert_eq!((&*it.id, &*it.from), (&*id(21), &*id(3)));
    assert_eq!(cloud.waiting(), 1, "the others are thrown away");
    // One from a newer Noyce waits for an update.
    cloud.leave_as(3, 24, 2, &say);
    let waits = one.account.waiting(&one.seat, 1).await.unwrap();
    assert_eq!((waits.all.len(), waits.newer, cloud.waiting()), (1, 1, 2));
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
    assert_eq!(cloud.kept().position, 2, "the same again is no write");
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

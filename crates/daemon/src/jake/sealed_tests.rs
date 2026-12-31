//! Jake over Remote once he is in the account: what a device with his key gets, and what a device
//! that is only signed in does not.

use super::house::Seat;
use super::sealed::{
    self, DOMAIN, HELD, IDLE, NEEDS_KEY, NOT_HERE, NOT_HIS, OF_ONE, Readers, Sessions, Vouched,
    WINDOW, held_as, load_readers, open_as_phone, seal_as_phone, test_keys, vouch, vouched_of,
};
use crate::remote::{CommandOrigin, dispatch_with_origin};
use noyce_core::file_preview::encode_base64;
use noyce_core::jake::keyring::{Exchange, Keyring, Side};
use noyce_core::jake::vault::JakeKey;
use noyce_store::{Database, PushKey};
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::sync::Mutex;

/// What the person wrote to him at the computer. No device without his key may ever get it.
const TOLD: &str = "Remind me of the dentist on Friday.";

/// A computer with the switch "On my phone" on, and one message of the person's to Jake.
async fn computer() -> Arc<Mutex<Database>> {
    let db = Arc::new(Mutex::new(Database::open_in_memory().expect("database")));
    let on = json!({"type": "jake", "op": "settings", "settings": {"on_phone": true}});
    assert_eq!(here(&db, on).await["type"], "jake");
    let said = json!({"type": "jake", "op": "say", "id": "m1", "text": TOLD});
    assert_eq!(here(&db, said).await["type"], "jake");
    db
}

/// Asked at the computer itself.
async fn here(db: &Arc<Mutex<Database>>, request: Value) -> Value {
    dispatch_with_origin(db, request, CommandOrigin::Local).await
}

fn thread() -> Value {
    json!({"type": "jake", "op": "thread"})
}

/// The number of one request of a session: this device's half, and its count.
fn number(session: &str, count: u64) -> Exchange {
    Exchange {
        computer: session.to_owned(),
        phone: format!("00000000feedbeef{count:016x}"),
    }
}

/// A session of `device` at this computer.
async fn opened(db: &Arc<Mutex<Database>>, device: &str) -> String {
    let reply = sealed::command(db, json!({"type": "jake", "op": "open"}), device).await;
    reply["session"].as_str().expect("a session").to_owned()
}

/// Every word in the source of his commands that could be the name of one: more than there are,
/// and none left out, so a command that is added later is asked too.
fn every_op() -> Vec<&'static str> {
    let name = |it: &&str| {
        (2..=40).contains(&it.len())
            && it
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    };
    let source = include_str!("control.rs");
    let product = source.split("#[cfg(test)]").next().unwrap_or_default();
    let mut all: Vec<_> = product.split('"').filter(name).collect();
    all.sort_unstable();
    all.dedup();
    all
}

#[tokio::test]
async fn a_signed_in_device_without_the_key_gets_nothing_of_jake_by_any_command() {
    let db = computer().await;
    let (owner, ring) = test_keys(1);
    let ops = every_op();
    let known = [
        "state", "thread", "say", "say_late", "search", "memory", "start", "cancel", "approve",
        "settings", "clear", "react",
    ];
    assert!(ops.len() > 60 && known.iter().all(|it| ops.contains(it)));
    // A sealed request that names no key ends every session of its device, for the whole program:
    // this device is this test's own.
    const KEYLESS: &str = "phone without the key";
    let state = json!({"type": "jake", "op": "state"});
    let before = here(&db, state.clone()).await["settings"].clone();
    let asked = async {
        for op in ops
            .iter()
            .copied()
            .chain(["", "not_made_yet", "open", "sealed"])
        {
            let request = json!({
                "type": "jake", "op": op, "id": "m9", "text": "dentist", "task": "NOY-1",
                "written": "2026-12-26T00:00:00Z", "settings": {"on_phone": true, "enabled": true},
            });
            // As `remote.rs` hands it on, and as every other request is answered.
            let first = sealed::command(&db, request.clone(), KEYLESS).await;
            let second = dispatch_with_origin(&db, request, CommandOrigin::Remote).await;
            // These two are how a device asks sealed. Unsealed they hold nothing of him either.
            if matches!(op, "open" | "sealed") {
                assert!(first["messages"].is_null() && !first.to_string().contains("dentist"));
                assert_eq!(second["code"], "jake_key_needed", "{op}: {second}");
                continue;
            }
            for reply in [first, second] {
                assert_eq!(reply["type"], "error", "{op}: {reply}");
                assert_eq!(reply["code"], "jake_key_needed", "{op}: {reply}");
                assert_eq!(reply["message"], NEEDS_KEY, "{op}");
                assert!(!reply.to_string().contains("dentist"), "{op}: {reply}");
            }
        }
        // Nothing was written to him and nothing of his was changed.
        let after = here(&db, thread()).await;
        let written = after["messages"]
            .as_array()
            .map(|all| all.iter().filter(|it| it["text"] == "dentist").count());
        assert_eq!(written, Some(0), "{after}");
        assert_eq!(after["messages"][0]["text"], TOLD, "{after}");
        assert_eq!(here(&db, state).await["settings"], before);
    };
    HELD.scope(held_as(&owner, Some(&ring)), asked).await;
}

#[tokio::test]
async fn a_device_with_the_key_reads_and_writes_sealed_and_each_request_counts_once() {
    let db = computer().await;
    let (owner, ring) = test_keys(1);
    let mine = (owner.as_str(), &ring);
    let asked = async {
        let session = opened(&db, "phone").await;
        // It reads him, and what passes through the middle says nothing.
        let first = number(&session, 1);
        let ask = seal_as_phone(mine, &first, &thread());
        assert!(!ask.to_string().contains("thread"));
        let reply = sealed::command(&db, ask.clone(), "phone").await;
        assert!(!reply.to_string().contains("dentist"), "{reply}");
        let read = open_as_phone(mine, &first, &reply).expect("opens");
        assert_eq!(read["messages"][0]["text"], TOLD, "{read}");

        // The same request once more is not answered, on this link or on another one.
        for device in ["phone", "laptop"] {
            let again = sealed::command(&db, ask.clone(), device).await;
            assert_eq!(again["code"], "jake_session", "{again}");
            assert!(open_as_phone(mine, &first, &again).is_none());
        }
        // A session is of the device that asked for it: nobody else asks in it, with the key too.
        let second = number(&session, 2);
        let wrote = json!({"type": "jake", "op": "say", "id": "m2", "text": "What is planned?"});
        let stolen = sealed::command(&db, seal_as_phone(mine, &second, &wrote), "laptop").await;
        assert_eq!(stolen["code"], "jake_session");
        // That used up nothing: the device itself writes to him with that number.
        let reply = sealed::command(&db, seal_as_phone(mine, &second, &wrote), "phone").await;
        let after = open_as_phone(mine, &second, &reply).expect("opens");
        assert!(after.to_string().contains("What is planned?"), "{after}");
        // An answer belongs to its own number.
        assert!(open_as_phone(mine, &first, &reply).is_none());

        // Requests may arrive in another order than they were counted in.
        for count in [9, 5, 7] {
            let at = number(&session, count);
            let reply = sealed::command(&db, seal_as_phone(mine, &at, &thread()), "phone").await;
            assert!(open_as_phone(mine, &at, &reply).is_some(), "{count}");
        }
        // Another first half is another device's numbers: not in this session.
        let mut other = number(&session, 20);
        other.phone = format!("{:016x}{:016x}", 0xbad_u64, 20);
        let reply = sealed::command(&db, seal_as_phone(mine, &other, &thread()), "phone").await;
        assert_eq!(reply["code"], "jake_session");

        // What does not open uses up no number: one changed character, and another key.
        let third = number(&session, 30);
        let mut changed = seal_as_phone(mine, &third, &thread());
        let mut text: Vec<char> = changed["sealed"]
            .as_str()
            .expect("sealed")
            .chars()
            .collect();
        text[30] = if text[30] == 'A' { 'B' } else { 'A' };
        changed["sealed"] = json!(text.into_iter().collect::<String>());
        let stranger = Keyring::new(JakeKey::first([1; 32], [2; 32]));
        let theirs = seal_as_phone((owner.as_str(), &stranger), &third, &thread());
        for bad in [changed, theirs] {
            let reply = sealed::command(&db, bad, "phone").await;
            assert_eq!(reply["code"], "jake_key_needed", "{reply}");
        }
        // None of that used the number up.
        let reply = sealed::command(&db, seal_as_phone(mine, &third, &thread()), "phone").await;
        assert!(open_as_phone(mine, &third, &reply).is_some());

        // Only what is his is asked this way.
        let not_his = [
            json!({"type": "sessions"}),
            json!({"type": "prompt", "session_id": "c1", "text": "hello", "id": "p1"}),
            json!({"type": "repo_file", "session_id": "c1", "path": "note.txt"}),
            json!({"type": "jake", "op": "open"}),
            json!({"type": "jake_devices", "op": "remove"}),
        ];
        for (count, request) in (40..).zip(not_his) {
            let at = number(&session, count);
            let reply = sealed::command(&db, seal_as_phone(mine, &at, &request), "phone").await;
            let inside = open_as_phone(mine, &at, &reply).expect("opens");
            assert_eq!(inside["message"], NOT_HIS, "{request}");
        }
        // His lists are: his notices come with the others.
        let at = number(&session, 50);
        let notices = json!({"type": "notices"});
        let reply = sealed::command(&db, seal_as_phone(mine, &at, &notices), "phone").await;
        let inside = open_as_phone(mine, &at, &reply).expect("opens");
        assert_eq!(inside["type"], "notices", "{inside}");
    };
    HELD.scope(held_as(&owner, Some(&ring)), asked).await;
}

#[tokio::test]
async fn a_question_about_his_devices_is_no_request_to_him() {
    let db = computer().await;
    let (owner, ring) = test_keys(1);
    let mine = (owner.as_str(), &ring);
    let asked = async {
        let session = opened(&db, "phone").await;
        let at = number(&session, 1);
        // Sealed with the same key for numbers of the same shape, as `jake_devices` takes it.
        // Whoever sits in the connection has seen such a one and sends it here.
        let question = br#"{"type":"jake","op":"clear","keep_important":false}"#;
        let as_question = ring
            .seal_exchange(&owner, Side::Phone, &at, [5; 16], question)
            .expect("sealed");
        let mut envelope = seal_as_phone(mine, &at, &thread());
        envelope["sealed"] = json!(encode_base64(&as_question));
        let reply = sealed::command(&db, envelope, "phone").await;
        assert_eq!(reply["code"], "jake_key_needed", "{reply}");
        assert!(open_as_phone(mine, &at, &reply).is_none());
        // Nothing was done, and the number is still good for a request to him.
        let reply = sealed::command(&db, seal_as_phone(mine, &at, &thread()), "phone").await;
        let read = open_as_phone(mine, &at, &reply).expect("opens");
        assert_eq!(read["messages"][0]["text"], TOLD, "{read}");
    };
    HELD.scope(held_as(&owner, Some(&ring)), asked).await;
}

#[tokio::test]
async fn a_removed_device_loses_jake_at_once_also_on_an_open_link() {
    let db = computer().await;
    let (owner, before) = test_keys(1);
    let (_, after) = test_keys(2);
    let old = (owner.as_str(), &before);
    // An older key ends every session of its device, and sessions are kept for the whole
    // program: these two devices are this test's own, so it ends nobody else's beside it.
    const GONE: &str = "phone that was removed";
    const STAYS: &str = "tablet that stayed";
    // The phone has his key and an open session, and reads him.
    let session = HELD
        .scope(held_as(&owner, Some(&before)), async {
            let session = opened(&db, GONE).await;
            let at = number(&session, 1);
            let reply = sealed::command(&db, seal_as_phone(old, &at, &thread()), GONE).await;
            assert!(open_as_phone(old, &at, &reply).is_some());
            session
        })
        .await;
    // It is removed: this computer has the next key. The phone keeps the key of before, its
    // sign-in to the account and its open link.
    let removed = async {
        let at = number(&session, 2);
        let reply = sealed::command(&db, seal_as_phone(old, &at, &thread()), GONE).await;
        assert_eq!(reply["code"], "jake_key_behind", "{reply}");
        assert!(reply["messages"].is_null() && !reply.to_string().contains("dentist"));
        // Its session ended with that. Naming the new generation does not make its key the new
        // one, in a new session either.
        let mut lied = seal_as_phone(old, &number(&session, 3), &thread());
        lied["generation"] = json!(2);
        let reply = sealed::command(&db, lied, GONE).await;
        assert_eq!(reply["code"], "jake_session", "{reply}");
        let again = opened(&db, GONE).await;
        let mut lied = seal_as_phone(old, &number(&again, 1), &thread());
        lied["generation"] = json!(2);
        let reply = sealed::command(&db, lied, GONE).await;
        assert_eq!(reply["code"], "jake_key_needed", "{reply}");
        // And as a device that is only signed in it gets what every such device gets.
        let reply = sealed::command(&db, thread(), GONE).await;
        assert_eq!(reply["message"], NEEDS_KEY);

        // A device that stayed got the next key, and reads on.
        let new = (owner.as_str(), &after);
        let session = opened(&db, STAYS).await;
        let at = number(&session, 1);
        let reply = sealed::command(&db, seal_as_phone(new, &at, &thread()), STAYS).await;
        let read = open_as_phone(new, &at, &reply).expect("opens");
        assert_eq!(read["messages"][0]["text"], TOLD);
    };
    HELD.scope(held_as(&owner, Some(&after)), removed).await;

    // A device with a newer key than this computer has is told that the computer is the one
    // that cannot read him: it has to follow first.
    let behind = async {
        let session = opened(&db, STAYS).await;
        let new = (owner.as_str(), &after);
        let ask = seal_as_phone(new, &number(&session, 1), &thread());
        let reply = sealed::command(&db, ask, STAYS).await;
        assert_eq!(reply["code"], "jake_closed", "{reply}");
    };
    HELD.scope(held_as(&owner, Some(&before)), behind).await;
}

#[tokio::test]
async fn without_jake_in_the_account_a_phone_asks_as_before() {
    let db = computer().await;
    let keys = vec![push_key("phone", "a", "1"), push_key("tablet", "b", "2")];
    let asked = async {
        // Nothing to seal with: the device is told so and asks in the open.
        let open = sealed::command(&db, json!({"type": "jake", "op": "open"}), "phone").await;
        assert_eq!(open, json!({"type": "jake", "session": null}));
        let read = sealed::command(&db, thread(), "phone").await;
        assert_eq!(read["messages"][0]["text"], TOLD, "{read}");
        // His notifications go to every paired phone.
        assert_eq!(sealed::push_keys(&keys), keys);
        // The switch is what closes him.
        let off = json!({"type": "jake", "op": "settings", "settings": {"on_phone": false}});
        assert_eq!(here(&db, off).await["type"], "jake");
        let read = sealed::command(&db, thread(), "phone").await;
        assert_eq!(read["message"], crate::jake::NOT_ON_PHONE);
    };
    HELD.scope(None, asked).await;
}

#[tokio::test]
async fn a_computer_that_was_removed_from_jake_answers_nobody() {
    let db = computer().await;
    let (owner, ring) = test_keys(1);
    let keys = vec![push_key("phone", "a", "1")];
    let asked = async {
        let open = sealed::command(&db, json!({"type": "jake", "op": "open"}), "phone").await;
        assert_eq!(open["code"], "jake_closed", "{open}");
        let ops = [
            "state", "thread", "search", "copies", "memory", "seen", "wake", "say", "settings",
        ];
        let asks = ops.map(|op| json!({"type": "jake", "op": op, "text": "dentist"}));
        for request in asks.into_iter().chain([thread()]) {
            let reply = sealed::command(&db, request, "phone").await;
            assert_eq!(reply["message"], NOT_HERE, "{reply}");
            assert!(!reply.to_string().contains("dentist"));
        }
        // It cannot tell who has his key, so nobody is taken to have it.
        let session = number("00112233445566778899aabbccddeeff", 1);
        let ask = seal_as_phone((owner.as_str(), &ring), &session, &thread());
        let reply = sealed::command(&db, ask, "phone").await;
        assert_eq!(reply["message"], NOT_HERE, "{reply}");
        assert!(sealed::push_keys(&keys).is_empty());
    };
    HELD.scope(held_as(&owner, None), asked).await;
    // What a computer is that had his key and lost it, however that came
    // (`a_code_that_was_shown_does_not_open_what_a_removed_computer_kept`).
    for seat in [Seat::Removed, Seat::Left, Seat::Cannot, Seat::Other] {
        assert!(matches!(sealed::held_by(seat), sealed::Held::Stopped));
    }
}

#[test]
fn a_session_takes_each_number_once_and_only_from_its_device() {
    let mut all = Sessions::default();
    let phone = |count: u64| format!("00000000feedbeef{count:016x}");
    all.open("s1".to_owned(), "phone", 0);
    assert!(all.has("s1", "phone", 1) && !all.has("s1", "laptop", 1));
    assert!(!all.has("s2", "phone", 1));
    assert!(all.take("s1", "phone", &phone(1), 1));
    // Used once; not from another device; not in a session that is not there.
    assert!(!all.take("s1", "phone", &phone(1), 2));
    assert!(!all.take("s1", "laptop", &phone(2), 2));
    assert!(!all.take("s2", "phone", &phone(2), 2));
    // In any order, each once.
    for count in [4, 2, 3] {
        assert!(all.take("s1", "phone", &phone(count), 3), "{count}");
        assert!(!all.take("s1", "phone", &phone(count), 3), "{count}");
    }
    // The first number fixed this device's half. Nothing that is no number counts.
    let bad = [
        format!("{:016x}{:016x}", 7, 5),
        "5".to_owned(),
        phone(5).to_uppercase(),
        format!("{}g", &phone(5)[..31]),
        String::new(),
    ];
    for number in bad {
        assert!(!all.take("s1", "phone", &number, 3), "{number}");
    }
    assert!(!all.take("s1", "phone", &phone(0), 3));
    // What is older than the numbers it remembers is not taken: it cannot tell any more.
    let far = u64::try_from(WINDOW).expect("fits") + 100;
    for count in 10..far {
        assert!(all.take("s1", "phone", &phone(count), 4));
    }
    assert!(!all.take("s1", "phone", &phone(5), 4));
    assert!(!all.take("s1", "phone", &phone(far - 1), 4));
    assert!(all.take("s1", "phone", &phone(far), 4));

    // A session that nobody used for a long time is gone.
    assert!(all.has("s1", "phone", 4 + IDLE - 1));
    assert!(!all.has("s1", "phone", 4 + IDLE));
    // A device that asks for sessions in a loop loses its own oldest, and nobody else's.
    all.open("other".to_owned(), "laptop", 10);
    for at in 0..OF_ONE + 3 {
        all.open(
            format!("p{at}"),
            "phone",
            11 + i64::try_from(at).expect("fits"),
        );
    }
    assert!(all.has("other", "laptop", 30));
    assert!(!all.has("p0", "phone", 30) && !all.has("p2", "phone", 30));
    assert!(all.has("p3", "phone", 30) && all.has(&format!("p{}", OF_ONE + 2), "phone", 30));
    // A device that showed an older key loses all of its own.
    all.end("phone");
    assert!(!all.has("p3", "phone", 30) && all.has("other", "laptop", 30));
}

fn push_key(device: &str, kid: &str, key: &str) -> PushKey {
    PushKey {
        device: device.to_owned(),
        kid: kid.repeat(32),
        key: key.repeat(64),
    }
}

#[tokio::test]
async fn a_notification_of_jake_is_sealed_only_with_a_key_that_came_under_his_key() {
    let db = computer().await;
    let (owner, ring) = test_keys(1);
    let mine = (owner.as_str(), &ring);
    let folder = tempfile::tempdir().expect("folder");
    let path = folder.path().join("readers.json");
    let (phone, tablet) = (push_key("phone", "a", "1"), push_key("tablet", "b", "2"));
    let his = |open: &PushKey, key: &str| PushKey {
        key: key.to_owned(),
        ..open.clone()
    };
    // What a phone sends to hand a key over, as this computer keeps it: the sealed request.
    let came = |with: (&str, &Keyring), count: u64, key: &str| {
        let made_for = with.1.generation();
        let hand = json!({"type": "jake", "op": "push_key", "key": key, "generation": made_for});
        let at = number("00112233445566778899aabbccddeeff", count);
        Vouched::of(&seal_as_phone(with, &at, &hand), made_for)
    };
    // Both gave this computer a push key as every paired phone does, in the open. Whoever
    // answers in a computer's place gets that key too, so nothing of Jake is sealed with it.
    let keys = vec![phone.clone(), tablet.clone()];
    let sealed_with = |ring: &Keyring| vouched_of(&load_readers(&path), &owner, ring, &keys);
    assert!(vouched_of(&Readers::new(), &owner, &ring, &keys).is_empty());
    // The phone handed a key of its own over sealed with his key: his words are sealed with
    // that one, under the name the account's server knows the phone by.
    let own = "5".repeat(64);
    vouch(&path, "phone", came(mine, 1, &own));
    let sealed_for = sealed_with(&ring);
    assert_eq!(sealed_for, [his(&phone, &own)]);
    assert!(sealed_for.iter().all(|it| !keys.contains(it)));
    // It is kept as it came, sealed with his key. The file shows no key, and a computer that
    // has his key no more, or another one, opens nothing of what it kept.
    assert!(!std::fs::read_to_string(&path).expect("file").contains(&own));
    let stranger = Keyring::new(JakeKey::first([1; 32], [2; 32]));
    assert!(sealed_with(&stranger).is_empty());
    // A phone that handed over the very key every computer gets is given no words.
    vouch(&path, "tablet", came(mine, 2, &tablet.key));
    assert_eq!(sealed_with(&ring), sealed_for);
    // A phone this computer has no address for gets nothing.
    let only_tablet = std::slice::from_ref(&tablet);
    assert!(vouched_of(&load_readers(&path), &owner, &ring, only_tablet).is_empty());
    // A removal starts the next key: what came under the key of before seals nothing any
    // more, and is not kept either. Every device that had that key had this one too.
    let (_, after) = test_keys(2);
    assert!(sealed_with(&after).is_empty());
    let next = "6".repeat(64);
    vouch(&path, "tablet", came((owner.as_str(), &after), 3, &next));
    assert_eq!(sealed_with(&after), [his(&tablet, &next)]);
    assert_eq!(load_readers(&path).len(), 1);
    // And a computer that is still at the key of before reads nothing that came under the next.
    assert!(sealed_with(&ring).is_empty());

    let asked = async {
        let session = opened(&db, "phone").await;
        let ask = |count: u64, request: Value| {
            let (db, session) = (db.clone(), session.clone());
            async move {
                let at = number(&session, count);
                let reply = sealed::command(&db, seal_as_phone(mine, &at, &request), "phone").await;
                open_as_phone(mine, &at, &reply).expect("opens")
            }
        };
        // Sealed with his key and made for it, the phone's own key is taken. The keys every
        // chat's notifications are sealed with are another list, and stay as they were.
        let hand = json!({"type": "jake", "op": "push_key", "key": own, "generation": 1});
        assert_eq!(ask(1, hand.clone()).await, json!({"type": "jake"}));
        assert!(db.lock().await.push_keys().expect("keys").is_empty());
        assert_eq!(sealed::push_keys(&keys), [his(&phone, &own)]);
        // A key made for another key of his, or one that is no key, is not taken.
        let older = json!({"type": "jake", "op": "push_key", "key": next, "generation": 0});
        let short = json!({"type": "jake", "op": "push_key", "key": "abc", "generation": 1});
        for (count, request) in [(2, older), (3, short)] {
            let reply = ask(count, request).await;
            assert_eq!(reply["type"], "error", "{reply}");
        }
        assert_eq!(sealed::push_keys(&keys), [his(&phone, &own)]);
        // The key of every chat is none of his: it is not taken under his key at all.
        let chats = json!({"type": "push_key", "kid": phone.kid, "key": phone.key});
        assert_eq!(ask(4, chats).await["message"], NOT_HIS);
        // In the open nothing is taken: whoever is only signed in hands him no key.
        let reply = sealed::command(&db, hand, "tablet").await;
        assert_eq!(reply["code"], "jake_key_needed", "{reply}");
        assert_eq!(sealed::push_keys(&keys), [his(&phone, &own)]);
    };
    HELD.scope(held_as(&owner, Some(&ring)), asked).await;
}

/// The phone's code makes and opens the same bytes (`web/test/jake-sealed.test.mjs`).
#[test]
fn the_checked_in_request_and_answer_are_what_is_sealed_today() {
    let file: Value =
        serde_json::from_str(include_str!("../../../../fixtures/jake/remote-v1.json"))
            .expect("example");
    let word = |key: &str| file[key].as_str().expect("text").to_owned();
    let (owner, ring) = test_keys(1);
    assert_eq!(word("account"), owner);
    let with = Exchange {
        computer: word("computer"),
        phone: word("phone"),
    };
    let sealed = |side: Side, salt: u8, text: &str| {
        let content = [DOMAIN, text.as_bytes()].concat();
        let sealed = ring.seal_exchange(&owner, side, &with, [salt; 16], &content);
        encode_base64(&sealed.expect("sealed"))
    };
    assert_eq!(sealed(Side::Phone, 3, &word("request")), word("ask"));
    assert_eq!(sealed(Side::Computer, 4, &word("answer")), word("reply"));
    let reply = json!({"sealed": word("reply")});
    let opened = open_as_phone((owner.as_str(), &ring), &with, &reply).expect("opens");
    assert_eq!(opened, json!({"type": "jake", "messages": []}));
}

//! Tests of the computer use module against a window that lives in memory.

use super::exec::tests::{Fake, info};
use super::*;
use noyce_core::desktop::{Action, DesktopNode, Role};
use noyce_core::question::Answer;

/// These tests share the desk, the status and the approval cards.
static ONE: Mutex<()> = Mutex::const_new(());

const CHAT: &str = "desk-chat";

struct Bench {
    db: Arc<Mutex<Database>>,
    fake: Arc<Fake>,
    _one: tokio::sync::MutexGuard<'static, ()>,
}

async fn bench_with(fake: Fake) -> Bench {
    let one = ONE.lock().await;
    *desk() = Desk::default();
    status::clear();
    // Only this module's cards: other tests have theirs open at the same time.
    for card in crate::approvals::global().pending() {
        if card.tool == TOOL {
            crate::approvals::global().cancel(&card.id);
        }
    }
    let db = Database::open_in_memory().expect("db");
    let toggles = noyce_core::FeatureToggles {
        agent_desktop_control_enabled: true,
        ..Default::default()
    };
    db.set_feature_toggles(&toggles).expect("toggles");
    // The tests do not wait for a pointer nobody sees.
    db.conn_execute_pref(POINTER_PREF, "0").expect("pref");
    Bench {
        db: Arc::new(Mutex::new(db)),
        fake: Arc::new(fake),
        _one: one,
    }
}

async fn bench() -> Bench {
    bench_with(Fake::settings()).await
}

impl Bench {
    fn request(&self, chat: &str, mut body: Value) -> Value {
        body["session_id"] = json!(chat);
        body
    }

    /// Calls the tool as the agent of `chat`, with nobody to answer a card.
    async fn call_as(&self, chat: &str, body: Value) -> Value {
        let backend: Backend = self.fake.clone();
        handle(&self.db, &self.request(chat, body), Some(backend)).await
    }

    async fn call(&self, body: Value) -> Value {
        self.call_as(CHAT, body).await
    }

    /// Calls the tool while the person answers the card it raises: `answers` are question
    /// id and chosen option. Returns the reply and the questions that were asked.
    async fn call_answering(
        &self,
        body: Value,
        answers: &[(&str, &str)],
        by: Decider,
    ) -> (Value, Vec<Question>) {
        let backend: Backend = self.fake.clone();
        let (db, request) = (Arc::clone(&self.db), self.request(CHAT, body));
        let call = tokio::spawn(async move { handle(&db, &request, Some(backend)).await });
        let registry = crate::approvals::global();
        let mut asked = Vec::new();
        for _ in 0..400 {
            if call.is_finished() {
                break;
            }
            if let Some(card) = registry.pending().into_iter().find(|c| c.tool == TOOL) {
                asked = card.questions.clone();
                let answers: Vec<Answer> = answers
                    .iter()
                    .map(|(id, value)| Answer {
                        question_id: (*id).to_owned(),
                        values: vec![(*value).to_owned()],
                    })
                    .collect();
                registry.answer(&card.id, &answers, by).expect("answer");
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        (call.await.expect("call"), asked)
    }

    fn no_card(&self) -> bool {
        !crate::approvals::global()
            .pending()
            .iter()
            .any(|c| c.tool == TOOL)
    }
}

fn snapshot_of(window: &str) -> Value {
    json!({ "action": "snapshot", "window": window })
}

fn act(steps: Value) -> Value {
    json!({ "action": "act", "window": "w7", "steps": steps })
}

fn tick() -> Value {
    json!([{ "op": "invoke", "target": { "role": "checkbox", "name": "Use a proxy" },
        "expect": { "kind": "checked", "target": { "role": "checkbox", "name": "Use a proxy" }, "on": true } }])
}

#[tokio::test]
async fn off_until_the_person_turns_it_on() {
    let bench = bench().await;
    bench
        .db
        .lock()
        .await
        .set_feature_toggles(&noyce_core::FeatureToggles::default())
        .expect("toggles");
    let reply = bench.call(json!({ "action": "windows" })).await;
    assert_eq!(reply["type"], "error");
    assert!(
        reply["message"]
            .as_str()
            .expect("message")
            .contains("is off")
    );
    assert!(bench.fake.acted().is_empty());
    assert!(!noyce_core::FeatureToggles::default().agent_desktop_control_enabled);
}

#[tokio::test]
async fn clearing_the_status_keeps_its_count_going() {
    let _bench = bench().await;
    status::update(|status| {
        status.active = true;
        status.agent = "Claude".to_owned();
    });
    let before = status::now();
    assert!(before.active);
    status::clear();
    let after = status::now();
    assert!(!after.active && after.agent.is_empty());
    assert!(after.seq > before.seq);
}

#[tokio::test]
async fn a_run_nobody_watches_does_not_get_the_screen() {
    let bench = bench().await;
    let reply = bench
        .call(json!({ "action": "windows", "unattended": true }))
        .await;
    assert_eq!(reply["message"], UNATTENDED);
    assert!(bench.no_card());
}

#[tokio::test]
async fn only_jakes_own_chat_is_jake() {
    let bench = bench().await;
    bench
        .db
        .lock()
        .await
        .jake_add_session("his-chat", None, "chat", "claude-code")
        .expect("jake");
    // Jake himself may work unattended; an agent that only names his chat is nobody.
    let mut named = bench.request(
        "his-chat",
        json!({ "action": "routines", "unattended": true }),
    );
    let backend: Backend = bench.fake.clone();
    let own = handle(&bench.db, &named, Some(Arc::clone(&backend))).await;
    assert_eq!(own["type"], "desktop_ack", "{own}");
    named["named"] = json!(true);
    let reply = handle(&bench.db, &named, Some(backend)).await;
    assert_eq!(reply["message"], NO_CHAT, "{reply}");
}

#[tokio::test]
async fn a_chat_is_needed() {
    let bench = bench().await;
    let backend: Backend = bench.fake.clone();
    let reply = handle(&bench.db, &json!({ "action": "windows" }), Some(backend)).await;
    assert_eq!(reply["message"], NO_CHAT);
}

#[tokio::test]
async fn looking_asks_once_then_for_ten_minutes() {
    let bench = bench().await;
    let (reply, asked) = bench
        .call_answering(
            snapshot_of("w7"),
            &[("app", "Just this once")],
            Decider::Console,
        )
        .await;
    assert_eq!(reply["type"], "desktop_ack", "{reply}");
    assert_eq!(asked.len(), 1);
    assert!(
        asked[0].text.contains("look at Settings"),
        "{}",
        asked[0].text
    );
    let text = reply["desktop_content"]["text"].as_str().expect("text");
    assert!(text.contains("button \"Save\""), "{text}");
    assert!(text.contains("checkbox \"Use a proxy\""), "{text}");
    assert_eq!(reply["notice"], NOTICE);
    assert_eq!(reply["window"], "w7");

    // Once was once: the next look asks again.
    let (reply, asked) = bench
        .call_answering(
            json!({ "action": "snapshot" }),
            &[("app", "For 10 minutes")],
            Decider::Console,
        )
        .await;
    assert_eq!(asked.len(), 1);
    assert_eq!(
        reply["desktop_content"]["text"],
        "Nothing changed since your last look."
    );
    // Now it holds, and nothing is saved for later.
    let reply = bench
        .call(json!({ "action": "snapshot", "full": true }))
        .await;
    assert_eq!(reply["type"], "desktop_ack", "{reply}");
    assert!(bench.no_card());
    let kept: Vec<AppGrant> = pref(&*bench.db.lock().await, GRANTS_PREF);
    assert!(kept.is_empty());
    assert!(status::now().active);
    assert_eq!(status::now().app, "Settings");
}

#[tokio::test]
async fn an_id_is_taken_bare_or_in_an_object() {
    let bench = bench().await;
    let mut look = snapshot_of("w7");
    look["access"] = json!("click");
    let (reply, _) = bench
        .call_answering(look, &[("app", "For 10 minutes")], Decider::Console)
        .await;
    let text = reply["desktop_content"]["text"].as_str().expect("text");
    let id = text
        .lines()
        .find(|line| line.contains("checkbox \"Use a proxy\""))
        .and_then(|line| line.split_whitespace().next())
        .expect("id")
        .to_owned();
    let steps = json!([
        { "op": "invoke", "target": { "id": id },
          "expect": { "kind": "checked", "target": { "id": id }, "on": true } },
        { "op": "invoke", "target": id }
    ]);
    let reply = bench.call(act(steps)).await;
    assert_eq!(reply["ended"], "done", "{reply}");
    assert_eq!(bench.fake.acted().len(), 2);
}

#[tokio::test]
async fn saying_no_does_nothing() {
    let bench = bench().await;
    let (reply, _) = bench
        .call_answering(snapshot_of("w7"), &[("app", "No")], Decider::Console)
        .await;
    assert_eq!(reply["message"], "The person said no.");
    let (reply, _) = bench
        .call_answering(act(tick()), &[("app", "No")], Decider::Console)
        .await;
    assert_eq!(reply["type"], "error");
    assert!(bench.fake.acted().is_empty());
}

#[tokio::test]
async fn acting_runs_checks_and_says_what_changed() {
    let bench = bench().await;
    let (reply, asked) = bench
        .call_answering(act(tick()), &[("app", "Always")], Decider::Console)
        .await;
    assert_eq!(reply["ended"], "done", "{reply}");
    assert!(
        asked[0].text.contains("look at and click in Settings"),
        "{}",
        asked[0].text
    );
    assert_eq!(bench.fake.acted(), vec![(1, Action::Toggle)]);
    assert_eq!(reply["desktop_content"]["steps"][0]["result"], "done");
    let changes = reply["desktop_content"]["changes"]
        .as_str()
        .expect("changes");
    assert!(changes.contains("Use a proxy"), "{changes}");
    // A lasting yes is saved, at the level that was asked for.
    let kept: Vec<AppGrant> = pref(&*bench.db.lock().await, GRANTS_PREF);
    assert_eq!(kept.len(), 1);
    assert_eq!(
        (kept[0].level, kept[0].scope),
        (Level::Click, GrantScope::Always)
    );
    // The person's input was held back while it ran and is theirs again.
    let watches = bench.fake.watches.lock().expect("watches").clone();
    assert!(matches!(
        watches[0],
        noyce_platform::desktop::InputWatch::Lock { .. }
    ));
    assert_eq!(
        watches.last(),
        Some(&noyce_platform::desktop::InputWatch::Off)
    );
    assert!(!status::now().locked);

    // Clicking was allowed; typing is more and is asked for.
    let fill = json!([{ "op": "set_text", "target": { "role": "edit", "name": "Address" }, "value": "10.0.0.1" }]);
    let (reply, asked) = bench
        .call_answering(act(fill), &[("app", "Always")], Decider::Console)
        .await;
    assert_eq!(reply["ended"], "done", "{reply}");
    assert!(
        asked[0].text.contains("click and type in"),
        "{}",
        asked[0].text
    );
    let kept: Vec<AppGrant> = pref(&*bench.db.lock().await, GRANTS_PREF);
    assert_eq!(kept.len(), 1, "one permission per app");
    assert_eq!(kept[0].level, Level::Full);
}

#[tokio::test]
async fn saying_the_most_needed_asks_once() {
    let bench = bench().await;
    let mut look = snapshot_of("w7");
    look["access"] = json!("type");
    let (_, asked) = bench
        .call_answering(look, &[("app", "For 10 minutes")], Decider::Console)
        .await;
    assert!(
        asked[0].text.contains("click and type in"),
        "{}",
        asked[0].text
    );
    let fill = json!([{ "op": "set_text", "target": { "role": "edit", "name": "Address" }, "value": "x" }]);
    let reply = bench.call(act(fill)).await;
    assert_eq!(reply["ended"], "done", "{reply}");
    assert!(bench.no_card());
    let mut bad = snapshot_of("w7");
    bad["access"] = json!("everything");
    assert_eq!(bench.call(bad).await["type"], "error");
}

#[tokio::test]
async fn a_phone_gives_ten_minutes_at_most() {
    let bench = bench().await;
    let (reply, _) = bench
        .call_answering(act(tick()), &[("app", "Always")], Decider::Phone)
        .await;
    assert_eq!(reply["ended"], "done", "{reply}");
    let kept: Vec<AppGrant> = pref(&*bench.db.lock().await, GRANTS_PREF);
    assert!(kept.is_empty(), "nothing lasting from a phone");
    let timed = desk().timed.clone();
    assert_eq!(timed.len(), 1);
    assert!(matches!(timed[0].scope, GrantScope::Minutes { .. }));
}

#[tokio::test]
async fn what_cannot_be_taken_back_is_asked_each_time() {
    let bench = bench().await;
    let delete =
        json!([{ "op": "invoke", "target": { "role": "button", "name": "Delete account" } }]);
    let (reply, asked) = bench
        .call_answering(
            act(delete.clone()),
            &[("app", "Always"), ("steps", "No")],
            Decider::Console,
        )
        .await;
    assert_eq!(asked.len(), 2, "one card for the app and the step");
    assert!(
        asked[1].text.contains("Delete account"),
        "{}",
        asked[1].text
    );
    assert_eq!(reply["type"], "error");
    assert!(bench.fake.acted().is_empty());

    // Even with a lasting yes for the app.
    let (_, _) = bench
        .call_answering(act(tick()), &[("app", "Always")], Decider::Console)
        .await;
    let (reply, asked) = bench
        .call_answering(act(delete.clone()), &[("steps", "Allow")], Decider::Console)
        .await;
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].id, "steps");
    assert_eq!(reply["ended"], "done", "{reply}");
    assert_eq!(bench.fake.acted().last(), Some(&(5, Action::Invoke)));
    let (_, asked) = bench
        .call_answering(act(delete), &[("steps", "Allow")], Decider::Console)
        .await;
    assert_eq!(asked.len(), 1, "asked again the next time");
}

#[tokio::test]
async fn the_agents_own_mark_is_asked_too() {
    let bench = bench().await;
    let marked = json!([{ "op": "invoke", "target": { "role": "button", "name": "Save" }, "consequential": true }]);
    let (reply, asked) = bench
        .call_answering(
            act(marked),
            &[("app", "Just this once"), ("steps", "Allow")],
            Decider::Console,
        )
        .await;
    assert_eq!(asked.len(), 2);
    assert_eq!(reply["ended"], "done", "{reply}");
}

#[tokio::test]
async fn passwords_stay_out_of_what_the_agent_reads_and_types() {
    let bench = bench().await;
    bench.fake.root.lock().expect("root").children[2].value = Some("hunter2".to_owned());
    let mut look = snapshot_of("w7");
    look["access"] = json!("type");
    let (reply, _) = bench
        .call_answering(look, &[("app", "For 10 minutes")], Decider::Console)
        .await;
    assert!(!reply.to_string().contains("hunter2"), "{reply}");
    assert!(reply.to_string().contains("[hidden]"), "{reply}");
    let fill = json!([{ "op": "set_text", "target": { "role": "edit", "name": "Password" }, "value": "letmein" }]);
    let reply = bench.call(act(fill)).await;
    assert_eq!(reply["ended"], "failed", "{reply}");
    assert!(
        reply["desktop_content"]["steps"][0]["result"]
            .as_str()
            .expect("result")
            .contains("password field")
    );
    assert!(bench.fake.acted().is_empty());
    assert!(!reply.to_string().contains("letmein"));
}

#[tokio::test]
async fn a_password_manager_is_looked_at_only() {
    let mut root = DesktopNode::new(Role::Window, "Vault");
    root.children = Fake::settings().root.lock().expect("root").children.clone();
    let bench = bench_with(Fake::new(info("keepassxc.exe", "Vault"), root)).await;
    let (reply, _) = bench
        .call_answering(
            snapshot_of("w7"),
            &[("app", "For 10 minutes")],
            Decider::Console,
        )
        .await;
    assert_eq!(reply["type"], "desktop_ack", "{reply}");
    let reply = bench.call(act(tick())).await;
    assert_eq!(reply["type"], "error");
    assert!(
        reply["message"]
            .as_str()
            .expect("message")
            .contains("stays at View"),
        "{reply}"
    );
    assert!(bench.no_card(), "asking would not change it");
    assert!(bench.fake.acted().is_empty());
    let list = bench.call(json!({ "action": "windows" })).await;
    let note = list["desktop_content"]["windows"][0]["note"]
        .as_str()
        .expect("note");
    assert!(note.starts_with("look only"), "{note}");
}

#[tokio::test]
async fn an_app_the_person_marked_is_looked_at_only() {
    let bench = bench().await;
    let marked = bench
        .remote_sets(json!({ "type": "desktop_sensitive_set", "app": "Settings.exe" }))
        .await;
    assert_eq!(marked["type"], "desktop_ack");
    let (reply, _) = bench
        .call_answering(act(tick()), &[("app", "Always")], Decider::Console)
        .await;
    assert_eq!(reply["type"], "error", "{reply}");
    assert!(bench.fake.acted().is_empty());
}

impl Bench {
    async fn remote_sets(&self, request: Value) -> Value {
        remote_command(&self.db, &request, false).await
    }
}

#[tokio::test]
async fn noyce_and_elevated_windows_are_not_used() {
    let mut own = info("app.exe", "Some window");
    own.pid = std::process::id();
    let bench = bench_with(Fake::new(
        own,
        DesktopNode::new(Role::Window, "Some window"),
    ))
    .await;
    let list = bench.call(json!({ "action": "windows" })).await;
    assert_eq!(list["desktop_content"]["windows"], json!([]));
    let reply = bench.call(snapshot_of("w7")).await;
    assert_eq!(reply["type"], "error");
    assert!(bench.no_card());
    drop(bench);

    let mut admin = info("regedit.exe", "Registry Editor");
    admin.elevated = true;
    let bench = bench_with(Fake::new(
        admin,
        DesktopNode::new(Role::Window, "Registry Editor"),
    ))
    .await;
    let reply = bench.call(snapshot_of("w7")).await;
    assert!(
        reply["message"]
            .as_str()
            .expect("message")
            .contains("administrator")
    );
    assert!(bench.no_card());
}

#[tokio::test]
async fn stop_ends_the_run_and_takes_the_timed_yes_away() {
    let bench = bench().await;
    let (reply, _) = bench
        .call_answering(act(tick()), &[("app", "For 10 minutes")], Decider::Console)
        .await;
    assert_eq!(reply["ended"], "done", "{reply}");
    assert_eq!(desk().timed.len(), 1);
    // Ten minutes for another app, given earlier, go too.
    {
        let mut desk = desk();
        let mut other = desk.timed[0].clone();
        other.app = noyce_core::desktop::AppId("excel.exe".to_owned());
        desk.timed.push(other);
    }

    let backend: Backend = bench.fake.clone();
    stop_by_person(Some(backend)).await;
    assert!(desk().timed.is_empty());
    assert!(desk().session.is_none());
    assert!(!status::now().active);
    assert_eq!(
        bench.fake.watches.lock().expect("watches").last(),
        Some(&noyce_platform::desktop::InputWatch::Off)
    );
    // The agent hears it once, and the person is asked anew after that.
    let reply = bench.call(act(tick())).await;
    assert_eq!(reply["message"], STOPPED);
    let acted = bench.fake.acted().len();
    let (reply, asked) = bench
        .call_answering(
            act(json!([{ "op": "invoke", "target": { "role": "button", "name": "Save" } }])),
            &[("app", "No")],
            Decider::Console,
        )
        .await;
    assert_eq!(asked.len(), 1);
    assert_eq!(reply["type"], "error");
    assert_eq!(bench.fake.acted().len(), acted);
}

#[tokio::test]
async fn esc_during_a_run_stops_and_revokes() {
    let bench = bench().await;
    let mut look = snapshot_of("w7");
    look["access"] = json!("click");
    bench
        .call_answering(look, &[("app", "For 10 minutes")], Decider::Console)
        .await;
    // The person pressed Esc before the steps began.
    bench.fake.input.lock().expect("input").stop += 0;
    let fake = Arc::clone(&bench.fake);
    let press = tokio::spawn(async move {
        // Esc arrives as soon as the input is being watched.
        for _ in 0..2_000 {
            if !fake.watches.lock().expect("watches").is_empty() {
                fake.input.lock().expect("input").stop += 1;
                return;
            }
            tokio::time::sleep(Duration::from_micros(200)).await;
        }
    });
    let slow = json!([
        { "op": "wait_for", "expect": { "kind": "title_contains", "text": "never" } },
        { "op": "invoke", "target": { "role": "button", "name": "Save" } }
    ]);
    let reply = bench.call(act(slow)).await;
    press.await.expect("press");
    assert_eq!(reply["ended"], "stopped", "{reply}");
    assert_eq!(reply["message"], STOPPED);
    assert!(bench.fake.acted().is_empty());
    assert!(desk().timed.is_empty(), "the timed yes is gone");
    assert!(!status::now().active);
}

#[tokio::test]
async fn one_chat_at_a_time() {
    let bench = bench().await;
    bench
        .call_answering(act(tick()), &[("app", "Always")], Decider::Console)
        .await;
    let reply = bench.call_as("other-chat", snapshot_of("w7")).await;
    assert!(
        reply["message"]
            .as_str()
            .expect("message")
            .contains("Another chat"),
        "{reply}"
    );
    // The first chat says it is done; the other may go.
    assert_eq!(
        bench.call(json!({ "action": "stop" })).await["type"],
        "desktop_ack"
    );
    let reply = bench.call_as("other-chat", snapshot_of("w7")).await;
    assert_eq!(reply["type"], "desktop_ack", "{reply}");
}

#[tokio::test]
async fn a_screenshot_comes_with_how_to_point() {
    let bench = bench().await;
    let shot = json!({ "action": "screenshot", "window": "w7", "ocr": true });
    let (reply, _) = bench
        .call_answering(shot, &[("app", "Just this once")], Decider::Console)
        .await;
    assert_eq!(reply["action"], "screenshot", "{reply}");
    let content = &reply["desktop_content"];
    assert!(
        content["png_base64"]
            .as_str()
            .is_some_and(|png| png.starts_with("iVBOR"))
    );
    assert!(content["points"].as_str().is_some());
    assert_eq!(content["text"], json!([]));
    let bad = json!({ "action": "screenshot", "region": { "x": 1 } });
    let reply = bench.call(bad).await;
    assert_eq!(reply["type"], "error");
}

#[tokio::test]
async fn a_picture_comes_with_the_result_only_when_asked_for() {
    use std::sync::atomic::Ordering::SeqCst;
    let bench = bench().await;
    let save = json!([{ "op": "invoke", "target": { "role": "button", "name": "Save" } }]);
    // Not asked for: none is taken. The reply says where the time went, in numbers only.
    let (reply, _) = bench
        .call_answering(act(save), &[("app", "Always")], Decider::Console)
        .await;
    assert_eq!(reply["ended"], "done", "{reply}");
    assert!(reply["desktop_content"].get("png_base64").is_none());
    assert_eq!(bench.fake.pictures.load(SeqCst), 0);
    let timing = reply["timing"].as_object().expect("timing");
    for part in [
        "total_ms",
        "tree_read_ms",
        "tree_reads",
        "wait_ms",
        "act_ms",
        "person_ms",
    ] {
        assert!(timing[part].is_u64(), "{part}: {reply}");
    }
    assert!(timing.get("picture_ms").is_none());
    // Every read of the controls is counted: the first look, before the step, and the end.
    assert_eq!(timing["tree_reads"], 3);
    assert_eq!(bench.fake.read_count(), 3);

    // The timing is no part of what a routine keeps.
    let saved = bench
        .call(json!({ "action": "routine_save", "name": "save-it" }))
        .await;
    assert_eq!(saved["steps"], 1, "{saved}");
    let kept = bench
        .db
        .lock()
        .await
        .conn_query_pref(ROUTINES_PREF)
        .expect("pref")
        .expect("saved");
    assert!(!kept.contains("_ms") && !kept.contains("picture"), "{kept}");

    // Asked for: what a screenshot would answer comes with the result of the steps.
    let mut hover = act(json!([{ "op": "hover", "target": { "x": 300, "y": 250 } }]));
    hover["picture"] = json!(true);
    let reply = bench.call(hover.clone()).await;
    assert_eq!(reply["ended"], "done", "{reply}");
    let content = &reply["desktop_content"];
    assert!(
        content["png_base64"]
            .as_str()
            .is_some_and(|png| png.starts_with("iVBOR")),
        "{reply}"
    );
    assert!(content["points"].as_str().is_some());
    assert!(content["changes"].as_str().is_some());
    assert_eq!(content["steps"].as_array().map(Vec::len), Some(1));
    assert_eq!(bench.fake.pictures.load(SeqCst), 1);
    assert!(reply["timing"]["picture_ms"].is_u64());
    // A step that no control decides: the first look and the end, and none around the step.
    assert_eq!(reply["timing"]["tree_reads"], 2);

    // A replayed routine takes a picture too.
    let run = json!({ "action": "routine_run", "name": "save-it", "picture": true });
    let reply = bench.call(run.clone()).await;
    assert_eq!(reply["ended"], "done", "{reply}");
    assert!(reply["desktop_content"]["png_base64"].is_string());
    assert_eq!(bench.fake.pictures.load(SeqCst), 2);

    // Where screenshots are left out, the word is no way around that.
    let backend: Backend = bench.fake.clone();
    let refused = call(
        &bench.db,
        &bench.request(CHAT, run),
        Some(backend),
        Some(Arm::Replay),
    )
    .await
    .expect_err("no pictures in the replay arm");
    assert!(refused.contains("Pictures"), "{refused}");
    // A word that is not yes or no is refused before anything is done.
    let acted = bench.fake.acted().len();
    let mut bad = hover.clone();
    bad["picture"] = json!("yes");
    let reply = bench.call(bad).await;
    assert_eq!(reply["message"], "picture must be true or false.");
    assert_eq!(bench.fake.acted().len(), acted);
    assert_eq!(bench.fake.pictures.load(SeqCst), 2);

    // The step turned the window into one Noyce does not use: it is not shown either way.
    let mut console = bench.fake.info.clone();
    console.title = "Noyce - Settings".to_owned();
    *bench.fake.turns_into.lock().expect("turns") = Some(console);
    let reply = bench.call(hover.clone()).await;
    assert_eq!(reply["ended"], "done", "{reply}");
    let content = &reply["desktop_content"];
    assert!(content.get("png_base64").is_none(), "{reply}");
    assert!(
        content["picture_missing"]
            .as_str()
            .is_some_and(|why| why.contains("does not use")),
        "{reply}"
    );
    assert_eq!(bench.fake.pictures.load(SeqCst), 2);
}

#[tokio::test]
async fn no_picture_is_taken_after_stop() {
    use std::sync::atomic::Ordering::SeqCst;
    let bench = bench().await;
    let mut look = snapshot_of("w7");
    look["access"] = json!("click");
    bench
        .call_answering(look, &[("app", "For 10 minutes")], Decider::Console)
        .await;
    let fake = Arc::clone(&bench.fake);
    let press = tokio::spawn(async move {
        // Esc arrives as soon as the input is being watched.
        for _ in 0..2_000 {
            if !fake.watches.lock().expect("watches").is_empty() {
                fake.input.lock().expect("input").stop += 1;
                return;
            }
            tokio::time::sleep(Duration::from_micros(200)).await;
        }
    });
    let mut slow = act(json!([
        { "op": "wait_for", "expect": { "kind": "title_contains", "text": "never" } },
        { "op": "hover", "target": { "x": 300, "y": 250 } }
    ]));
    slow["picture"] = json!(true);
    let reply = bench.call(slow).await;
    press.await.expect("press");
    assert_eq!(reply["ended"], "stopped", "{reply}");
    assert!(bench.fake.acted().is_empty());
    assert!(reply["desktop_content"].get("png_base64").is_none());
    assert_eq!(bench.fake.pictures.load(SeqCst), 0);
}

#[tokio::test]
async fn steps_that_worked_become_a_routine_without_the_value() {
    let bench = bench().await;
    let steps = json!([
        { "op": "invoke", "target": { "role": "checkbox", "name": "Use a proxy" } },
        { "op": "set_text", "target": { "role": "edit", "name": "Address" }, "value": "10.0.0.1" }
    ]);
    let (reply, _) = bench
        .call_answering(act(steps), &[("app", "Always")], Decider::Console)
        .await;
    assert_eq!(reply["ended"], "done", "{reply}");
    let saved = bench
        .call(json!({ "action": "routine_save", "name": "proxy-on", "params": { "address": "10.0.0.1" } }))
        .await;
    assert_eq!(saved["steps"], 2, "{saved}");
    let raw = bench
        .db
        .lock()
        .await
        .conn_query_pref(ROUTINES_PREF)
        .expect("pref")
        .expect("saved");
    assert!(
        !raw.contains("10.0.0.1"),
        "the value of a run is not kept: {raw}"
    );
    let list = bench.call(json!({ "action": "routines" })).await;
    assert_eq!(list["routines"][0]["name"], "proxy-on");
    assert_eq!(list["routines"][0]["params"], json!(["address"]));

    // Replayed in a later chat session, with another value and no snapshot.
    bench.call(json!({ "action": "stop" })).await;
    let before = bench.fake.acted().len();
    let run = bench
        .call(json!({ "action": "routine_run", "name": "proxy-on", "params": { "address": "10.9.9.9" } }))
        .await;
    assert_eq!(run["ended"], "done", "{run}");
    assert_eq!(
        bench.fake.acted()[before..],
        [
            (1, Action::Toggle),
            (2, Action::SetValue("10.9.9.9".into()))
        ]
    );
    let missing = bench
        .call(json!({ "action": "routine_run", "name": "proxy-on" }))
        .await;
    assert!(
        missing["message"]
            .as_str()
            .expect("message")
            .contains("address"),
        "{missing}"
    );
    assert_eq!(
        bench
            .call(json!({ "action": "routine_run", "name": "nope" }))
            .await["type"],
        "error"
    );
    assert_eq!(
        bench
            .call(json!({ "action": "routine_save", "name": "Bad Name" }))
            .await["type"],
        "error"
    );
    let gone = bench
        .remote_sets(json!({ "type": "desktop_routine_delete", "name": "proxy-on" }))
        .await;
    assert_eq!(gone["type"], "desktop_ack");
    assert_eq!(
        bench.call(json!({ "action": "routines" })).await["routines"],
        json!([])
    );
}

#[tokio::test]
async fn a_phone_may_stop_and_take_away_but_not_give() {
    let bench = bench().await;
    bench
        .call_answering(act(tick()), &[("app", "Always")], Decider::Console)
        .await;
    for kind in [
        "desktop_sensitive_set",
        "desktop_pointer_set",
        "desktop_overlay",
        "desktop_bench_stats",
        "desktop_routine_delete",
    ] {
        let reply = remote_command(&bench.db, &json!({ "type": kind, "app": "x" }), true).await;
        assert_eq!(reply["type"], "error", "{kind}");
    }
    let access = remote_command(&bench.db, &json!({ "type": "desktop_access" }), true).await;
    assert_eq!(access["grants"][0]["app"], "settings.exe", "{access}");
    assert_eq!(access["show_pointer"], false);
    let removed = remote_command(
        &bench.db,
        &json!({ "type": "desktop_grant_remove", "app": "settings.exe" }),
        true,
    )
    .await;
    assert_eq!(removed["type"], "desktop_ack");
    let access = remote_command(&bench.db, &json!({ "type": "desktop_access" }), false).await;
    assert_eq!(access["grants"], json!([]));
}

#[tokio::test]
async fn the_overlay_says_where_stop_is() {
    let bench = bench().await;
    let area = json!({ "x": 900, "y": 10, "w": 80, "h": 30 });
    bench
        .remote_sets(json!({ "type": "desktop_overlay", "stop_area": area }))
        .await;
    bench
        .call_answering(act(tick()), &[("app", "Just this once")], Decider::Console)
        .await;
    let watches = bench.fake.watches.lock().expect("watches").clone();
    assert_eq!(
        watches[0],
        noyce_platform::desktop::InputWatch::Lock {
            stop_area: Some(Rect {
                x: 900,
                y: 10,
                w: 80,
                h: 30
            })
        }
    );
    // The overlay's own windows are Noyce's: never listed, never used.
    bench
        .remote_sets(json!({ "type": "desktop_overlay", "stop_area": null, "pid": 42 }))
        .await;
    let list = bench.call(json!({ "action": "windows" })).await;
    assert_eq!(list["desktop_content"]["windows"], json!([]), "{list}");
}

#[tokio::test]
async fn bad_calls_say_what_is_wrong() {
    let bench = bench().await;
    for (body, needle) in [
        (json!({ "action": "dance" }), "Unknown action"),
        (json!({ "action": "snapshot" }), "Say which window"),
        (
            json!({ "action": "snapshot", "window": "seven" }),
            "window must be an id",
        ),
        (json!({ "action": "snapshot", "window": "w99" }), "not open"),
        (
            json!({ "action": "act", "window": "w7", "steps": "go" }),
            "steps could not be read",
        ),
        (
            json!({ "action": "act", "window": "w7", "steps": [] }),
            "no steps",
        ),
        (
            json!({ "action": "routine_save", "name": "x" }),
            "no steps to save",
        ),
    ] {
        let reply = bench.call(body.clone()).await;
        assert_eq!(reply["type"], "error", "{body}");
        let message = reply["message"].as_str().expect("message");
        assert!(message.contains(needle), "{body}: {message}");
    }
}

#[tokio::test]
async fn arm_restrictions() {
    let bench = bench().await;
    // The app is allowed once, so that no call below waits for a card.
    bench
        .call_answering(act(tick()), &[("app", "Always")], Decider::Console)
        .await;
    bench.call(json!({ "action": "stop" })).await;
    let ask = async |arm: Arm, body: Value| {
        let backend: Backend = bench.fake.clone();
        let request = bench.request(CHAT, body);
        call(&bench.db, &request, Some(backend), Some(arm)).await
    };
    let point = json!({ "x": 5, "y": 5 });
    let box_ = json!({ "role": "checkbox", "name": "Use a proxy" });
    let one = act(json!([{ "op": "invoke", "target": box_ }]));
    let two = act(json!([{ "op": "key", "value": "tab" }, { "op": "key", "value": "tab" }]));
    let snapshot = snapshot_of("w7");

    for (body, needle) in [
        (&snapshot, "Only screenshots"),
        (&two, "one step per call"),
        (&one, "a point {x, y}"),
        (
            &act(json!([{ "op": "type", "target": box_, "value": "a" }])),
            "a point {x, y}",
        ),
        (&act(json!([{ "op": "wait_for" }])), "a point {x, y}"),
    ] {
        let refused = ask(Arm::ScreenshotOnly, body.clone()).await;
        let words = refused.expect_err("refused");
        assert!(words.contains(needle), "{body}: {words}");
    }
    for step in [
        json!({ "op": "key", "value": "tab" }),
        json!({ "op": "type", "value": "a" }),
        json!({ "op": "type", "target": point, "value": "a" }),
        json!({ "op": "invoke", "target": point }),
    ] {
        let allowed = bench::allows(Arm::ScreenshotOnly, "act", &json!([step]));
        assert_eq!(allowed, Ok(()), "{step}");
    }
    // Steps are counted as they were sent, also when their targets are written as {id}.
    let by_id = json!([
        { "op": "invoke", "target": { "id": "d3" } },
        { "op": "invoke", "target": { "id": "d4" } },
    ]);
    for arm in [Arm::TreeSingle, Arm::ScreenshotOnly] {
        let refused = bench::allows(arm, "act", &by_id).expect_err("two steps");
        assert!(
            refused.starts_with("act takes one step per call"),
            "{refused}"
        );
    }
    let clicked = ask(
        Arm::ScreenshotOnly,
        act(json!([{ "op": "invoke", "target": point }])),
    )
    .await
    .expect("a click on a point runs");
    let said = clicked.to_string();
    assert!(
        !said.contains("checkbox"),
        "no controls with pictures: {said}"
    );

    assert!(ask(Arm::TreeSingle, snapshot.clone()).await.is_ok());
    assert!(ask(Arm::TreeSingle, one.clone()).await.is_ok());
    let words = ask(Arm::TreeSingle, two.clone()).await.expect_err("two");
    assert!(words.contains("one step per call"), "{words}");

    assert!(ask(Arm::TreeBatch, snapshot.clone()).await.is_ok());
    assert!(ask(Arm::TreeBatch, two).await.is_ok());

    for action in ["act", "screenshot", "routine_save"] {
        let mut body = one.clone();
        body["action"] = json!(action);
        let words = ask(Arm::Replay, body).await.expect_err(action);
        assert!(words.contains("routine_run"), "{words}");
    }
    for body in [
        snapshot,
        json!({ "action": "windows" }),
        json!({ "action": "routines" }),
        json!({ "action": "stop" }),
    ] {
        assert!(ask(Arm::Replay, body.clone()).await.is_ok(), "{body}");
    }
}

#[tokio::test]
async fn a_batch_run_leaves_a_routine_and_a_count() {
    let bench = bench().await;
    let count = async || {
        let asked = json!({ "type": "desktop_bench_stats" });
        bench.remote_sets(asked).await["steps"]
            .as_u64()
            .expect("steps")
    };
    let before = count().await;
    bench
        .call_answering(act(tick()), &[("app", "Always")], Decider::Console)
        .await;
    assert_eq!(count().await, before + 1);
    let stop = bench.request(CHAT, json!({ "action": "stop" }));
    let backend: Backend = bench.fake.clone();
    call(&bench.db, &stop, Some(backend), Some(Arm::TreeBatch))
        .await
        .expect("stop");
    let list = bench.call(json!({ "action": "routines" })).await;
    assert_eq!(list["routines"][0]["name"], "saved-run", "{list}");
}

#[test]
fn a_session_outlives_a_closed_dialog_and_a_thinking_agent() {
    let secs = Duration::from_secs;
    // The agent thinks between two lists of steps: the person keeps seeing who has the screen.
    assert_eq!(held(secs(200), true, true), Held::Keep);
    assert_eq!(held(secs(SESSION_IDLE_SECS), true, true), Held::Keep);
    assert_eq!(held(secs(SESSION_IDLE_SECS + 1), true, true), Held::End);
    // A dialog the agent used closes, the app is still there.
    assert_eq!(held(secs(3), false, true), Held::KeepWithoutFrame);
    // The app itself is closed.
    assert_eq!(held(secs(3), false, false), Held::End);
}

#[tokio::test]
async fn the_idle_time_counts_from_the_end_of_a_call() {
    let bench = bench().await;
    let _ = bench
        .call_answering(
            snapshot_of("w7"),
            &[("app", "Just this once")],
            Decider::Console,
        )
        .await;
    {
        let mut desk = desk();
        let session = desk.session.as_mut().expect("a session");
        session.used = Instant::now() - Duration::from_secs(SESSION_IDLE_SECS - 1);
    }
    // A call that ends now leaves a fresh session, however long it has been open.
    let _ = bench.call(json!({ "action": "windows" })).await;
    let unused = desk().session.as_ref().expect("a session").used.elapsed();
    assert!(unused < Duration::from_secs(5), "{unused:?}");
}

#[tokio::test]
async fn every_app_is_the_persons_to_turn_on_and_opens_terminals_too() {
    let mut root = DesktopNode::new(Role::Window, "Terminal");
    root.children = Fake::settings().root.lock().expect("root").children.clone();
    let bench = bench_with(Fake::new(info("windowsterminal.exe", "Terminal"), root)).await;
    // Off until the person says so: a terminal is looked at only.
    let (reply, _) = bench
        .call_answering(act(tick()), &[("app", "Always")], Decider::Console)
        .await;
    assert_eq!(reply["type"], "error", "{reply}");
    assert!(bench.fake.acted().is_empty());

    // A phone cannot give it, and a request that does not say "on" gives nothing.
    let on = json!({ "type": "desktop_allow_all_set", "on": true });
    assert_eq!(remote_command(&bench.db, &on, true).await["type"], "error");
    let _ = bench
        .remote_sets(json!({ "type": "desktop_allow_all_set" }))
        .await;
    let access = bench.remote_sets(json!({ "type": "desktop_access" })).await;
    assert_eq!(access["allow_all"], false, "{access}");

    assert_eq!(bench.remote_sets(on).await["type"], "desktop_ack");
    *desk() = Desk::default();
    let reply = bench.call(act(tick())).await;
    assert_eq!(reply["ended"], "done", "{reply}");
    assert!(bench.no_card(), "nothing was asked");
    let list = bench.call(json!({ "action": "windows" })).await;
    assert!(
        list["desktop_content"]["windows"][0]["note"].is_null(),
        "{list}"
    );

    // A step that cannot be taken back is still asked about.
    let delete =
        json!([{ "op": "invoke", "target": { "role": "button", "name": "Delete account" } }]);
    let (reply, asked) = bench
        .call_answering(act(delete.clone()), &[("steps", "No")], Decider::Console)
        .await;
    assert_eq!(asked.len(), 1, "only the step");
    assert_eq!(reply["type"], "error", "{reply}");

    // Until the person gives that question up as well, which a phone cannot do either.
    let unasked = json!({ "type": "desktop_step_questions_set", "on": true });
    assert_eq!(
        remote_command(&bench.db, &unasked, true).await["type"],
        "error"
    );
    assert_eq!(bench.remote_sets(unasked).await["type"], "desktop_ack");
    let reply = bench.call(act(delete)).await;
    assert_eq!(reply["ended"], "done", "{reply}");
    assert!(bench.no_card());

    // A phone may take both back.
    for kind in ["desktop_allow_all_set", "desktop_step_questions_set"] {
        let off = remote_command(&bench.db, &json!({ "type": kind, "on": false }), true).await;
        assert_eq!(off["type"], "desktop_ack", "{kind}");
    }
    let access = bench.remote_sets(json!({ "type": "desktop_access" })).await;
    assert_eq!(access["allow_all"], false);
    assert_eq!(access["skip_step_questions"], false);
}

#[tokio::test]
async fn every_app_leaves_passwords_marked_apps_and_jake_alone() {
    let mut root = DesktopNode::new(Role::Window, "Vault");
    root.children = Fake::settings().root.lock().expect("root").children.clone();
    let bench = bench_with(Fake::new(info("keepassxc.exe", "Vault"), root)).await;
    let on = json!({ "type": "desktop_allow_all_set", "on": true });
    assert_eq!(bench.remote_sets(on).await["type"], "desktop_ack");
    // A password manager stays look-only.
    let reply = bench.call(act(tick())).await;
    assert_eq!(reply["type"], "error", "{reply}");
    assert!(bench.fake.acted().is_empty());
    // "Every app" is for agents in a chat the person watches: never for Jake.
    let db = bench.db.lock().await;
    assert!(every_app(&db, Grantee::Agents));
    assert!(!every_app(&db, Grantee::Jake));
    assert!(!no_step_questions(&db, Grantee::Jake));
    // A terminal the person marked themselves stays look-only.
    let marked = [AppId("windowsterminal.exe".to_owned())];
    let terminal = info("WindowsTerminal.exe", "Terminal");
    assert_eq!(class_with(&terminal, &[], None, true), AppClass::Normal);
    assert!(matches!(
        class_with(&terminal, &marked, None, true),
        AppClass::CappedView(_)
    ));
    assert!(matches!(
        class_with(&terminal, &[], None, false),
        AppClass::CappedView(CapReason::Terminal)
    ));
}

#[tokio::test]
async fn a_waiting_card_is_in_the_status_until_it_is_answered() {
    let bench = bench().await;
    let backend: Backend = bench.fake.clone();
    let (db, request) = (
        Arc::clone(&bench.db),
        bench.request(CHAT, snapshot_of("w7")),
    );
    let call = tokio::spawn(async move { handle(&db, &request, Some(backend)).await });
    let mut ask = None;
    for _ in 0..400 {
        ask = status::now().ask;
        if ask.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let ask = ask.expect("the card is shown on screen");
    assert_eq!(ask.questions[0].id, "app");
    assert_eq!(ask.questions[0].options[0].label, "Just this once");
    // Ending the session does not take a waiting card off the screen.
    status::clear();
    assert!(status::now().ask.is_some());
    let answer = [Answer {
        question_id: "app".to_owned(),
        values: vec!["Just this once".to_owned()],
    }];
    crate::approvals::global()
        .answer(&ask.id, &answer, Decider::Console)
        .expect("answer");
    let reply = call.await.expect("call");
    assert_eq!(reply["type"], "desktop_ack", "{reply}");
    assert!(status::now().ask.is_none(), "gone once it is answered");
}

/// Every call goes into the daemon's own record, and the agent graph shows it under the agent's
/// session from any id the chat goes by. What was typed is in neither.
#[tokio::test]
async fn calls_are_recorded_for_the_agent_graph_without_what_was_typed() {
    let bench = bench().await;
    // A hosted chat: the agent's own session id differs from the chat's.
    let native = "claude-code:desk-native";
    bench
        .db
        .lock()
        .await
        .bind_conversation_host(CHAT, native)
        .expect("bind");
    let (reply, _) = bench
        .call_answering(snapshot_of("w7"), &[("app", "Always")], Decider::Console)
        .await;
    assert_eq!(reply["type"], "desktop_ack", "{reply}");
    let fill = json!([
        { "op": "invoke", "target": { "role": "checkbox", "name": "Use a proxy" } },
        { "op": "set_text", "target": { "role": "edit", "name": "Address" }, "value": "10.9.8.7 typed" },
        { "op": "key", "value": "ctrl+s" }
    ]);
    let (reply, _) = bench
        .call_answering(act(fill), &[("app", "Always")], Decider::Console)
        .await;
    assert_eq!(reply["ended"], "done", "{reply}");
    // The agent may name the chat by its own session id: it is the same chat.
    let reply = bench
        .call_as(native, json!({ "action": "snapshot", "window": "w99" }))
        .await;
    assert_eq!(reply["type"], "error", "{reply}");
    let (reply, _) = bench
        .call_answering(
            act(json!([{ "op": "invoke", "target": { "role": "button", "name": "Delete all" }, "consequential": true }])),
            &[("steps", "No")],
            Decider::Console,
        )
        .await;
    assert_eq!(reply["message"], STEPS_NOT_ALLOWED, "{reply}");

    let recorded = uses::load(&*bench.db.lock().await);
    assert_eq!(recorded.len(), 1, "{recorded:?}");
    let used = &recorded[0];
    assert_eq!(
        (used.chat.as_str(), used.apps.as_slice()),
        (CHAT, &["Settings".to_owned()][..])
    );
    assert_eq!(
        (used.calls, used.looked, used.acted, used.steps, used.failed),
        (4, 1, 1, 3, 1)
    );
    assert_eq!(
        used.rows
            .iter()
            .map(|row| (row.action.as_str(), row.outcome))
            .collect::<Vec<_>>(),
        vec![
            ("snapshot", uses::Outcome::Done),
            ("act", uses::Outcome::Done),
            ("snapshot", uses::Outcome::Failed),
            ("act", uses::Outcome::Refused),
        ]
    );
    assert_eq!(
        used.rows[1].steps,
        vec![
            "Clicking Use a proxy",
            "Typing into Address",
            "Pressing a key"
        ]
    );
    let saved = bench
        .db
        .lock()
        .await
        .conn_query_pref(uses::USES_PREF)
        .expect("pref")
        .expect("saved");
    // Nor a name that was only read from the window, or of a step that never ran.
    for private in ["10.9.8.7", "typed", "ctrl+s", "Save", "Delete all"] {
        assert!(
            !saved.contains(private),
            "{private} is in the record: {saved}"
        );
    }

    // The graph of the chat, asked for by the agent's own session id.
    let graph = {
        let db = bench.db.lock().await;
        let mut ctx = crate::agent_graph::Context::load(&db, Vec::new(), Vec::new(), Utc::now())
            .expect("context");
        ctx.screen = chat_with_screen();
        crate::agent_graph::respond(
            &db,
            &json!({ "type": "agent_graph", "session_id": native }),
            &ctx,
        )
    };
    let text = graph.to_string();
    for private in ["10.9.8.7", "typed", "ctrl+s"] {
        assert!(!text.contains(private), "{private} is in the graph: {text}");
    }
    let nodes = graph["nodes"].as_array().expect("nodes");
    let node = nodes
        .iter()
        .find(|node| node["kind"] == "computer_use")
        .expect("a computer use node");
    assert_eq!(node["title"], "Computer use: Settings");
    assert_eq!(node["parent"], format!("session:{native}"));
    assert_eq!(node["status"], "working", "the agent still has the screen");
    assert_eq!(node["subtitle"], "4 calls");
    assert_eq!(
        node["computer_use"]["actions"],
        json!({ "looked": 1, "acted": 1, "pictures": 0, "opened": 0, "steps": 3 })
    );
    let list = node["computer_use"]["list"].as_array().expect("list");
    assert_eq!(list[1]["title"], "Run 3 steps");
    assert_eq!(
        list[1]["detail"],
        "Clicking Use a proxy, Typing into Address, Pressing a key"
    );
    assert_eq!(list[2]["outcome"], "failed");
    assert_eq!(list[3]["title"], "Run 1 step");
    assert_eq!(list[3]["outcome"], "refused");

    // The person presses Stop in the app: the use is marked, with no call from the agent.
    let reply = remote_command(&bench.db, &json!({ "type": "desktop_stop" }), true).await;
    assert_eq!(reply["status"]["active"], false);
    let recorded = uses::load(&*bench.db.lock().await);
    assert!(recorded[0].stopped);
    assert_eq!(recorded[0].calls, 4);
    // A call where computer use is off is not a use.
    bench
        .db
        .lock()
        .await
        .set_feature_toggles(&noyce_core::FeatureToggles::default())
        .expect("toggles");
    assert_eq!(bench.call(snapshot_of("w7")).await["message"], OFF);
    assert_eq!(uses::load(&*bench.db.lock().await)[0].calls, 4);
}

#[test]
fn a_window_without_controls_says_when_the_desktop_keeps_apps_silent() {
    let plain = sparse_hint(false);
    assert!(!plain.contains("gsettings"));
    let told = sparse_hint(true);
    assert!(told.starts_with(&plain));
    assert!(told.contains("toolkit-accessibility true"));
    assert!(told.contains("Noyce does not change it"));
}

#[test]
fn a_missing_permission_does_not_make_the_computer_unusable() {
    const ALLOW: &str = "Allow Noyce in System Settings.";
    let unavailable = DesktopSession::Unavailable;
    // Only the permission is missing: the switch can be used, and turning it on asks.
    assert_eq!(usable_here(unavailable(ALLOW), Some(ALLOW)), Ok(()));
    // No screen at all, whatever is said about permissions.
    assert_eq!(
        usable_here(unavailable("No desktop."), None),
        Err("No desktop.")
    );
    assert_eq!(
        usable_here(unavailable("No desktop."), Some(ALLOW)),
        Err("No desktop.")
    );
    // A screen that can be used, or is locked for now.
    assert_eq!(usable_here(DesktopSession::Available, None), Ok(()));
    assert_eq!(usable_here(DesktopSession::Available, Some(ALLOW)), Ok(()));
    assert_eq!(usable_here(DesktopSession::Locked, Some(ALLOW)), Ok(()));
}

#[tokio::test]
async fn settings_are_told_what_the_system_still_wants() {
    let bench = bench().await;
    let access = remote_command(&bench.db, &json!({ "type": "desktop_access" }), false).await;
    let permission = desktop_permission_missing();
    assert_eq!(access["permission_needed"], json!(permission), "{access}");
    assert_eq!(
        access["hold_limit"],
        json!(noyce_platform::desktop::input_hold_limit())
    );
    let usable = usable_here(desktop_session(), permission);
    assert_eq!(access["available"], usable.is_ok(), "{access}");
    assert_eq!(
        access["unavailable_reason"],
        json!(usable.err()),
        "{access}"
    );
}

//! What the person can do with Jake. The app, the phone and `noyce jake` all come here.

use super::engine::{cancel_task, start_task};
use super::intake::today;
use super::memory;
use super::outbox::Outbox;
use crate::remote::CommandOrigin;
use chrono::Utc;
use noyce_core::jake::{
    Around, Doing, EventSource, JakeSettings, Mood, Outfit, TalkPlace, TaskStatus, TrustedAction,
    WaitReason, mood, outfit,
};
use noyce_store::{Database, JakeTask, OutboxRow};
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::sync::Mutex;

/// How long an ended task is still listed.
const LISTED: chrono::Duration = chrono::Duration::days(7);

pub(crate) const NOT_ON_PHONE: &str = "Jake is not on your phone yet. In Noyce on your computer, open Settings > Jake and turn on On my phone.";
const ONLY_THERE: &str = "This is chosen in Noyce on that computer.";
const IN_ACCOUNT: &str = "Jake lives in your Noyce account now. Add a computer or take one off in Settings > Jake, or with noyce jake device.";
const ONLY_AT_COMPUTER: &str =
    "What Jake may do without asking is chosen in Noyce on your computer.";

/// Answers `{"type":"jake","op":...}`.
pub(crate) async fn command(
    db: &Arc<Mutex<Database>>,
    request: &Value,
    origin: CommandOrigin,
) -> Value {
    said(answer(db, request, origin, false).await)
}

/// The same for what one of his devices left in the account. The person let that device in with
/// its code, so it needs no switch.
pub(super) async fn left(
    db: &Arc<Mutex<Database>>,
    request: &Value,
    origin: CommandOrigin,
) -> Value {
    said(answer(db, request, origin, true).await)
}

fn said(reply: Result<Value, String>) -> Value {
    reply.unwrap_or_else(|message| {
        let mut reply = json!({"type": "error", "request_type": "jake", "message": message});
        // A device tells by this that it needs his key, whatever the words are.
        if let Some(code) = super::sealed::code_of(&message) {
            reply["code"] = json!(code);
        }
        reply
    })
}

async fn answer(
    db: &Arc<Mutex<Database>>,
    request: &Value,
    origin: CommandOrigin,
    known: bool,
) -> Result<Value, String> {
    let word = |key: &str| request.get(key).and_then(Value::as_str);
    let flag = |key: &str| request.get(key).and_then(Value::as_bool);
    let op = word("op").unwrap_or("state").to_owned();
    let since = word("since").and_then(|it| it.parse().ok());
    let phone = origin == CommandOrigin::Remote && !crate::byovm::is_headless_mode();
    // What a device left in the account was sealed with his key there, by a device the person let in.
    if origin == CommandOrigin::Remote && !known {
        // The switch, and his key once he is in the account. `remote_scope` asks the same first.
        let settings = crate::automation::store(db, Database::jake_settings).await?;
        if let Some(why) = super::sealed::closed(super::sealed::came_sealed(), settings.on_phone) {
            return Err(why.to_owned());
        }
    }
    if op == "seen" {
        let at: chrono::DateTime<Utc> = word("at")
            .and_then(|it| it.parse().ok())
            .ok_or("Say up to when.")?;
        // Here too when he works elsewhere: this computer also tells what he writes.
        crate::automation::store(db, move |db| db.jake_read(at.min(Utc::now()))).await?;
    }
    if op == "step_chat" {
        // Before it goes from one computer to the next.
        super::chats::may_ask(&request["request"])?;
    }
    if op == "thread" || flag("looks") == Some(true) {
        super::hop::looked();
    }
    let mut looks = None;
    // The person sits at the computer it is about.
    match op.as_str() {
        "projects" | "projects_set" => return super::projects_ready::command(db, request).await,
        // Two of him met: the one of this computer and the one in the account.
        "keep" if phone => return Err(ONLY_THERE.to_owned()),
        "keep" => {
            let this = flag("this").ok_or("Say which Jake to keep.")?;
            super::hop::keep(this).await?;
            return crate::automation::store(db, state).await;
        }
        // The computer stops or goes to sleep.
        "rest" if origin == CommandOrigin::Remote => return Err(ONLY_THERE.to_owned()),
        "rest" => {
            super::hop::rest().await;
            return Ok(json!({"type": "jake"}));
        }
        // How a Noyce from before he was in the account asks.
        "computers" | "add_computer" | "allow_computer" | "remove_computer" => {
            return Err(IN_ACCOUNT.to_owned());
        }
        // The code is for the bot that runs here.
        "link" => {}
        _ => {
            use super::hop::Elsewhere;
            match super::hop::elsewhere(db, request, phone).await {
                None => {}
                Some(Elsewhere::Reply(mut reply)) => {
                    // Which computer this is, is said here.
                    if reply.get("machines").is_some() {
                        let settings =
                            crate::automation::store(db, Database::jake_settings).await?;
                        reply["machines"] = super::hop::shown(&settings);
                    }
                    return Ok(reply);
                }
                Some(Elsewhere::Look(why)) => looks = Some(why),
                Some(Elsewhere::Left) => looks = Some(None),
                Some(Elsewhere::No(why)) => return Err(why),
            }
        }
    }
    if let Some(why) = looks {
        // This computer has a copy, which is read here. What was left for him shows once he did it.
        let reads = matches!(
            op.as_str(),
            "seen" | "wake" | "search" | "copies" | "memory"
        );
        if op == "say_late" {
            return Ok(json!({"type": "jake", "status": "sent"}));
        }
        if matches!(op.as_str(), "thread" | "say") {
            let mut thread = super::chat::show(db, since).await?;
            thread["typing"] = json!(why.is_none() && waits_for_him(&thread["messages"]));
            thread["away"] = json!(why);
            return Ok(thread);
        }
        if !reads {
            let mut state = crate::automation::store(db, state).await?;
            state["away"] = json!(why);
            return Ok(state);
        }
        if op == "wake" {
            return Ok(json!({"type": "jake"}));
        }
    }
    // He is here. Everything he does by the clock is by the person's.
    if let Some(zone) = word("zone").filter(|_| super::hop::here()) {
        let (zone, talks) = (zone.to_owned(), op != "state");
        crate::automation::store(db, move |db| db.jake_told_zone(&zone, talks)).await?;
    }
    match op.as_str() {
        "state" => return crate::automation::store(db, state).await,
        "thread" => return super::chat::show(db, since).await,
        "seen" => return Ok(json!({"type": "jake"})),
        "projects_used" => return super::projects_ready::used_elsewhere(db, request).await,
        "wake" => {
            super::chat::wake(db);
            return Ok(json!({"type": "jake"}));
        }
        "shared_chats" => return Ok(super::across::shared_chats(request).await),
        "step_chat" => {
            // A chat of the person's on one of his computers, or the one of a step.
            if let Some((on, chat)) = word("machine").zip(word("chat")) {
                let asked = request["request"].clone();
                return super::across::screen(db, on, chat, asked, phone).await;
            }
            let step = word("step").ok_or("Say which step.")?;
            let reach = super::hop::reach(db);
            let asked = request["request"].clone();
            return super::steps::chat(db, &reach, step, asked, phone).await;
        }
        "say" => {
            let (id, text) = (word("id"), word("text"));
            let (id, text) = id.zip(text).ok_or("Say something.")?;
            super::chat::say(db, id, text, word("reply_to"), word("from"), phone).await?;
            return super::chat::show(db, since).await;
        }
        // An operation of its own: a computer that does not know it must not take it for "say".
        "say_late" => {
            let (id, text) = word("id").zip(word("text")).ok_or("Say something.")?;
            let written = word("written").and_then(|it| it.parse().ok());
            let written = written.ok_or("Say when it was written.")?;
            super::chat::say_late(db, id, text, word("reply_to"), written).await?;
            return Ok(json!({"type": "jake", "status": "sent"}));
        }
        "react" => {
            let id = word("id").ok_or("Say which message.")?;
            super::chat::react(&*db.lock().await, id, word("emoji"))?;
            crate::changes::notify(&["jake"], Vec::new());
            return super::chat::show(db, since).await;
        }
        "star" => {
            let id = word("id").ok_or("Say which message.")?;
            super::chat::star(&*db.lock().await, id, flag("on") == Some(true))?;
            crate::changes::notify(&["jake"], Vec::new());
            return super::chat::show(db, since).await;
        }
        "clear" => {
            let keep = flag("keep_important") != Some(false);
            return super::chat::clear(db, keep, since).await;
        }
        "copies" => {
            let copies = crate::reads::read(db, noyce_store::Database::copies_holding_jake).await;
            let copies = copies.and_then(Result::ok).unwrap_or(0);
            return Ok(json!({"type": "jake", "copies": copies}));
        }
        "search" => {
            let text = word("text").unwrap_or_default();
            return super::chat::search(db, text, flag("starred") == Some(true)).await;
        }
        "start" | "again" | "anyway" | "cancel" | "approve" | "discard" => {
            let name = word("task").ok_or("Say which task.")?.to_owned();
            let id = find(&*db.lock().await, &name)?.id;
            match op.as_str() {
                "start" => {
                    let db = db.lock().await;
                    if word("words") == Some("mine") {
                        super::tools::own_words(&db, &id)?;
                    }
                    start_task(&db, &id, Utc::now())?;
                }
                "again" | "anyway" => {
                    super::engine::go_on(&*db.lock().await, &id, op == "again", Utc::now())?;
                }
                "cancel" => cancel_task(&*db.lock().await, &id, Utc::now())?,
                _ => {
                    let outbox = Outbox::shared(db);
                    let send = op == "approve";
                    let seen = seen(db, &id, request).await?;
                    // Goes on when the person closes the app halfway.
                    tokio::spawn(async move {
                        if send {
                            outbox.publish(&id, None, seen.as_deref()).await
                        } else {
                            outbox.discard(&id).await
                        }
                    })
                    .await
                    .map_err(|_| "Jake stopped halfway. Look at the task again.")??;
                }
            }
        }
        "unremind" => {
            let id = request.get("id").and_then(Value::as_i64);
            let id = id.ok_or("Say which reminder.")?;
            db.lock()
                .await
                .jake_remove_reminder(id)
                .map_err(|error| error.to_string())?;
        }
        // From the agent of a chat, not from the person.
        "chat_note" => super::tools::keep_note(&*db.lock().await, request)?,
        "tick" => {
            let id = request.get("id").and_then(Value::as_i64);
            let id = id.ok_or("Say which one.")?;
            let db = db.lock().await;
            match flag("done") {
                Some(done) => db.jake_list_done(id, done.then(Utc::now)),
                None => db.jake_list_remove(id),
            }
            .map_err(|error| error.to_string())?;
        }
        "memory" => {
            let name = word("about").unwrap_or(memory::ME).to_owned();
            let new = word("text").map(str::to_owned);
            let text = tokio::task::spawn_blocking(move || match new {
                // The person's own words, as they are.
                Some(new) => memory::change(&name, |_| Ok((Some(new.clone()), new))),
                None => memory::read(&name),
            })
            .await
            .map_err(|_| "Noyce could not read that memory.")??;
            return Ok(json!({"type": "jake", "text": text}));
        }
        "dismiss" => {
            let item = request.get("item").and_then(Value::as_i64);
            let item = item.ok_or("Say which message.")?;
            db.lock()
                .await
                .jake_dismiss_brief_item(item, Utc::now())
                .map_err(|error| error.to_string())?;
        }
        "meet" => {
            let on = flag("on").ok_or("Say on or off.")?;
            let db = db.lock().await;
            update(&db, |settings| {
                settings.met = true;
                settings.enabled |= on;
                Ok(())
            })?;
            let settings = db.jake_settings().map_err(|error| error.to_string())?;
            // Met again, he does not say it twice.
            db.jake_add_own(
                noyce_core::jake::HELLO,
                noyce_core::jake::HELLO,
                &noyce_core::jake::hello(&settings),
                Utc::now(),
            )
            .map_err(|error| error.to_string())?;
        }
        "settings" => {
            let change = request.get("settings").and_then(Value::as_object);
            let change = change.ok_or("Say what to change.")?;
            if change.contains_key("trusted") {
                return Err("Trusting Jake with something is confirmed on its own.".to_owned());
            }
            if change.contains_key("machines") {
                return Err("Jake's computers are added one by one.".to_owned());
            }
            if change.contains_key("talks_in") {
                return Err("Jake is linked to Slack and Discord with a code.".to_owned());
            }
            if phone && change.contains_key("on_phone") {
                return Err(ONLY_AT_COMPUTER.to_owned());
            }
            let db_of = db;
            let db = db.lock().await;
            update(&db, |settings| {
                let mut all = serde_json::to_value(&*settings).map_err(|e| e.to_string())?;
                // A model is one of the agent it was chosen for.
                if change
                    .get("chat_agent")
                    .is_some_and(|it| *it != all["chat_agent"])
                {
                    all["chat_model"] = Value::Null;
                }
                for (key, value) in change {
                    let slot = all.get_mut(key);
                    *slot.ok_or_else(|| format!("Jake has no setting called {key}."))? =
                        value.clone();
                }
                let new: JakeSettings = serde_json::from_value(all).map_err(|e| e.to_string())?;
                // Taken back here, given only on the card he shows for that chat.
                if !new
                    .writes_in
                    .iter()
                    .all(|it| settings.writes_in.contains(it))
                {
                    return Err("Jake asks for that when he wants to write there.".to_owned());
                }
                *settings = new;
                Ok(())
            })?;
            if change.contains_key("mappings") {
                super::intake::placed(&db, Utc::now()).map_err(|error| error.to_string())?;
            }
            drop(db);
            if change.contains_key("stay") || change.contains_key("enabled") {
                super::hop::reordered(db_of).await;
            }
        }
        "link" => {
            if phone {
                return Err(
                    "Jake is linked to Slack and Discord in Noyce on your computer.".to_owned(),
                );
            }
            let place = word("place").ok_or("Say where.")?;
            let code = super::places::link(db, place).await?;
            return Ok(json!({"type": "jake", "code": code}));
        }
        // The code came back from there.
        "linked" if !phone => {
            let to: TalkPlace =
                serde_json::from_value(request["to"].clone()).map_err(|error| error.to_string())?;
            update(&*db.lock().await, |settings| {
                settings.talks_in.retain(|it| it.place != to.place);
                settings.talks_in.push(to);
                Ok(())
            })?;
        }
        "connect" => {
            if phone {
                return Err(
                    "Calendars and mail are connected in Noyce on your computer.".to_owned(),
                );
            }
            super::accounts::add(db, request).await?;
        }
        "disconnect" => {
            let id = word("id").ok_or("Say which account.")?;
            super::accounts::remove(db, id).await?;
        }
        // Where he is when it can be chosen.
        "first_computer" => {
            let id = word("computer").ok_or("Say which computer.")?;
            update(&*db.lock().await, |settings| {
                let at = settings.machines.iter().position(|it| it.is(id));
                let at = at.ok_or("That computer is not on the list.")?;
                settings.machines[..=at].rotate_right(1);
                Ok(())
            })?;
            super::hop::reordered(db).await;
        }
        "unlink" => {
            let place = word("place").ok_or("Say where.")?;
            update(&*db.lock().await, |settings| {
                settings.talks_in.retain(|it| it.place != place);
                Ok(())
            })?;
        }
        "trust" => {
            let on = flag("on").ok_or("Say on or off.")?;
            let kinds = match word("action") {
                Some("everything") => {
                    if on {
                        TrustedAction::TRUSTABLE.to_vec()
                    } else {
                        TrustedAction::ALL.to_vec()
                    }
                }
                Some(kind) => vec![TrustedAction::parse(kind).ok_or("Jake cannot do that.")?],
                None => return Err("Say what to trust Jake with.".to_owned()),
            };
            if on && phone {
                return Err(ONLY_AT_COMPUTER.to_owned());
            }
            if on && kinds[..] == [TrustedAction::Mail] {
                return Err("A mail always waits for your yes.".to_owned());
            }
            if on && !kinds.iter().all(|it| TrustedAction::TRUSTABLE.contains(it)) {
                return Err("Jake cannot do that yet.".to_owned());
            }
            if on && flag("confirmed") != Some(true) {
                return Err("Trusting Jake with this has to be confirmed first.".to_owned());
            }
            update(&*db.lock().await, |settings| {
                for kind in kinds {
                    if on {
                        settings.trusted.entry(kind).or_insert_with(Utc::now);
                    } else {
                        settings.trusted.remove(&kind);
                    }
                }
                Ok(())
            })?;
        }
        _ => return Err("Jake does not know that request.".to_owned()),
    }
    // The other windows, and the phone.
    crate::changes::notify(&["jake"], Vec::new());
    crate::automation::store(db, state).await
}

/// Whether the last word is the person's and he can be expected to answer it. He writes on another
/// computer, so nobody here sees him type.
fn waits_for_him(messages: &Value) -> bool {
    let last = messages.as_array().and_then(|it| it.last());
    let at = |it: &Value| it["at"].as_str()?.parse::<chrono::DateTime<Utc>>().ok();
    last.is_some_and(|it| {
        let lately = at(it).is_some_and(|it| Utc::now() - it < chrono::Duration::minutes(10));
        it["mine"] == true && it["error"].is_null() && lately
    })
}

/// The drafts of a task as the person had them on the screen: `seen` is each one's text by its id.
/// Without it (the command line) the yes is for whatever waits.
async fn seen(
    db: &Arc<Mutex<Database>>,
    task: &str,
    request: &Value,
) -> Result<Option<Vec<OutboxRow>>, String> {
    let Some(seen) = request.get("seen").and_then(Value::as_object) else {
        return Ok(None);
    };
    let mut rows = db
        .lock()
        .await
        .jake_outbox(task)
        .map_err(|error| error.to_string())?;
    rows.retain_mut(|row| {
        let text = seen.get(&row.id).and_then(Value::as_str);
        text.map(|text| text.clone_into(&mut row.body)).is_some()
    });
    Ok(Some(rows))
}

pub(super) fn update(
    db: &Database,
    change: impl FnOnce(&mut JakeSettings) -> Result<(), String>,
) -> Result<(), String> {
    let mut settings = db.jake_settings().map_err(|error| error.to_string())?;
    change(&mut settings)?;
    db.jake_set_settings(&settings.clamped())
        .map_err(|error| error.to_string())
}

/// A task by its id or, as a person says it, by its ticket ("NOY-42"): the newest one.
pub(super) fn find(db: &Database, name: &str) -> Result<JakeTask, String> {
    find_named(db, name)?.ok_or_else(|| format!("Jake has no task called {name}."))
}

pub(super) fn find_named(db: &Database, name: &str) -> Result<Option<JakeTask>, String> {
    let tasks = db.jake_tasks(false).map_err(|error| error.to_string())?;
    let named = |it: &&JakeTask| it.id == name || it.ticket_key.eq_ignore_ascii_case(name);
    let found = tasks.iter().filter(named);
    Ok(found
        .max_by_key(|it| (it.status.is_active(), it.updated_at))
        .cloned())
}

/// Whether a task is still shown.
pub(super) fn listed(task: &JakeTask, now: chrono::DateTime<Utc>) -> bool {
    task.status.is_active() || now - task.updated_at <= LISTED
}

/// How he is now: his mood, what he says about it and what he wears.
pub(super) fn look(db: &Database) -> Result<(Mood, String, Outfit), noyce_store::Error> {
    let now = Utc::now();
    let mut doing = Vec::new();
    for task in db.jake_tasks(false)? {
        if !listed(&task, now) {
            continue;
        }
        let runs = task.status == TaskStatus::Running;
        let steps = if runs {
            db.jake_steps(&task.id)?
        } else {
            Vec::new()
        };
        let step = steps.iter().rfind(|it| it.finished_at.is_none());
        doing.push(Doing {
            step: step.map(|it| it.kind),
            by_rule: task.auto_started_at.is_some() && task.started_at == task.auto_started_at,
            name: match task.source {
                EventSource::Local => format!("\u{201c}{}\u{201d}", task.title),
                _ => task.ticket_key,
            },
            status: task.status,
            needs_them: task.status == TaskStatus::Drafted
                || task.wait == Some(WaitReason::Approval),
            at: task.updated_at,
        });
    }
    let settings = db.jake_settings()?;
    let local = now.with_timezone(&db.zone()?);
    let around = Around {
        watches: settings.enabled && !settings.sources.is_empty(),
        paused: settings.enabled && settings.paused,
        desk: super::desk::is_busy(),
        morning: super::remind::greeted(db, &local)?,
        quiet: db.get_notification_settings()?.is_quiet(local.time()),
    };
    let (mood, line) = mood(&doing, around, now);
    Ok((mood, line, outfit(&doing, around)))
}

/// Everything Jake's screen shows.
pub(super) fn state(db: &Database) -> Result<Value, noyce_store::Error> {
    let now = Utc::now();
    let mut tasks = Vec::new();
    for task in db.jake_tasks(false)? {
        if !listed(&task, now) {
            continue;
        }
        let from = task.started_at.unwrap_or(task.created_at);
        let steps = db.jake_steps(&task.id)?;
        tasks.push(json!({
            "rows": super::steps::shown(db, &task, &steps),
            "steps": steps,
            "outbox": db.jake_outbox(&task.id)?,
            "usage": db.jake_usage(Some(&task.id), from)?,
            "task": task,
        }));
    }
    let settings = db.jake_settings()?;
    let (mood, line, outfit) = look(db)?;
    Ok(json!({
        "type": "jake",
        "mood": mood,
        "line": line,
        "outfit": outfit,
        "reminders": db.jake_reminders()?,
        "lists": db.jake_lists(None)?,
        "chats": db.jake_chats()?,
        "accounts": super::accounts::shown(db)?,
        "machines": super::hop::shown(&settings),
        // Over Remote only a device with his key reads him; without that, the switch decides.
        "keyed": super::sealed::in_account(),
        "settings": settings,
        "tasks": tasks,
        "brief": db.jake_brief_items(false)?,
        "usage_today": db.jake_usage(None, today(now, db.zone()?))?,
    }))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::remote::dispatch_with_origin;
    use noyce_core::jake::Template;

    pub(crate) async fn jake() -> Arc<Mutex<Database>> {
        let db = Database::open_in_memory().unwrap();
        let now = Utc::now();
        db.jake_save_task(&JakeTask {
            id: "linear:NOY-42".into(),
            source: EventSource::Linear,
            external_id: "42".into(),
            project_id: "p".into(),
            repo: None,
            ticket_key: "NOY-42".into(),
            title: "The login button does nothing".into(),
            body: String::new(),
            url: None,
            template: Template::Fix,
            status: TaskStatus::Proposed,
            wait: None,
            branch: None,
            auto_started_at: None,
            started_at: None,
            wanted: None,
            created_at: now,
            updated_at: now,
        })
        .unwrap();
        Arc::new(Mutex::new(db))
    }

    async fn ask(db: &Arc<Mutex<Database>>, origin: CommandOrigin, body: Value) -> Value {
        let mut request = body;
        request["type"] = json!("jake");
        dispatch_with_origin(db, request, origin).await
    }

    #[tokio::test]
    async fn a_task_is_started_and_cancelled_by_its_ticket() {
        let db = jake().await;
        let here = CommandOrigin::Local;
        let state = ask(&db, here, json!({"op": "start", "task": "noy-42"})).await;
        assert_eq!(state["tasks"][0]["task"]["status"], "queued", "{state}");
        let again = ask(&db, here, json!({"op": "start", "task": "NOY-42"})).await;
        assert_eq!(again["type"], "error");
        let state = ask(&db, here, json!({"op": "cancel", "task": "NOY-42"})).await;
        assert_eq!(state["tasks"][0]["task"]["status"], "cancelled");
        let none = ask(&db, here, json!({"op": "approve", "task": "NOY-9"})).await;
        assert_eq!(none["message"], "Jake has no task called NOY-9.");
        let ended = ask(&db, here, json!({"op": "approve", "task": "NOY-42"})).await;
        assert_eq!(ended["type"], "error", "nothing waits: {ended}");
    }

    #[tokio::test]
    async fn he_wears_what_his_task_is_at() {
        let db = jake().await;
        let wears = async || {
            let state = ask(&db, CommandOrigin::Local, json!({"op": "state"})).await;
            (state["outfit"].clone(), state["line"].clone())
        };
        let set = async |status, kind, done: bool| {
            let db = db.lock().await;
            let mut task = db.jake_task("linear:NOY-42").unwrap().unwrap();
            task.status = status;
            db.jake_save_task(&task).unwrap();
            let now = Utc::now();
            db.jake_save_step(&noyce_store::JakeStepRow {
                id: "s".into(),
                task_id: task.id,
                kind,
                started_at: now,
                finished_at: done.then_some(now),
                ..Default::default()
            })
            .unwrap();
        };
        use noyce_core::jake::StepKind;
        set(TaskStatus::Running, StepKind::Implement, false).await;
        assert_eq!(
            wears().await,
            (json!("builder"), json!("Working on NOY-42"))
        );
        set(TaskStatus::Running, StepKind::Investigate, false).await;
        assert_eq!(
            wears().await,
            (json!("detective"), json!("Looking into NOY-42"))
        );
        set(TaskStatus::Running, StepKind::Implement, true).await;
        assert_ne!(wears().await.0, "builder", "that step is over");
        set(TaskStatus::Drafted, StepKind::Implement, true).await;
        assert_eq!(
            wears().await,
            (json!("bouncer"), json!("Needs you for NOY-42"))
        );
    }

    #[tokio::test]
    async fn settings_change_one_by_one_and_a_wrong_one_changes_nothing() {
        let db = jake().await;
        let here = CommandOrigin::Local;
        let set = |change: Value| json!({"op": "settings", "settings": change});
        let state = ask(&db, here, set(json!({"enabled": true, "concurrency": 9}))).await;
        assert_eq!(state["settings"]["enabled"], true);
        assert_eq!(state["settings"]["concurrency"], 3, "kept in range");
        let state = ask(&db, here, set(json!({"paused": true}))).await;
        assert_eq!(state["settings"]["enabled"], true);
        assert_eq!(state["settings"]["paused"], true);
        for wrong in [
            json!({"pauzed": false}),
            json!({"paused": "no"}),
            json!({"talks_in": [{"place": "slack", "user": "U2", "channel": "D2"}]}),
            json!({"trusted": {"merge": "2026-12-23T00:00:00Z"}}),
        ] {
            let reply = ask(&db, here, set(wrong.clone())).await;
            assert_eq!(reply["type"], "error", "{wrong}");
        }
        let settings = db.lock().await.jake_settings().unwrap();
        assert!(settings.paused && settings.trusted.is_empty());

        let both = json!({"chat_agent": "codex", "chat_model": "gpt"});
        for (change, model) in [
            (both, json!("gpt")),
            (json!({"chat_agent": "codex"}), json!("gpt")),
            (json!({"chat_agent": "antigravity"}), Value::Null),
        ] {
            let state = ask(&db, here, set(change)).await;
            assert_eq!(state["settings"]["chat_model"], model);
        }
    }

    #[tokio::test]
    async fn he_introduces_himself_once_and_starts_nothing_by_that() {
        let db = jake().await;
        let here = CommandOrigin::Local;
        let state = ask(&db, here, json!({"op": "state"})).await;
        assert_eq!(state["settings"]["met"], false);
        let state = ask(&db, here, json!({"op": "meet", "on": false})).await;
        assert_eq!(state["settings"]["met"], true);
        assert_eq!(
            state["settings"]["enabled"], false,
            "skipping leaves him off"
        );
        let watch =
            json!({"op": "settings", "settings": {"sources": ["linear", "ci"], "met": false}});
        ask(&db, here, watch).await;
        let state = ask(&db, here, json!({"op": "meet", "on": true})).await;
        assert_eq!(state["settings"]["enabled"], true);
        let settings = db.lock().await.jake_settings().unwrap();
        assert!(noyce_core::jake::hello(&settings).contains("Linear and your checks"));
        let said = db.lock().await.jake_messages(Utc::now() - LISTED).unwrap();
        assert_eq!(said.len(), 1, "one hello: {said:?}");
    }

    #[tokio::test]
    async fn trust_has_to_be_confirmed_and_can_be_taken_back() {
        let db = jake().await;
        let here = CommandOrigin::Local;
        let trust = |action: &str, on: bool, confirmed: bool| json!({"op": "trust", "action": action, "on": on, "confirmed": confirmed});
        let reply = ask(&db, here, trust("pr_ready", true, false)).await;
        assert_eq!(reply["type"], "error");
        let state = ask(&db, here, trust("pr_ready", true, true)).await;
        assert!(state["settings"]["trusted"]["pr_ready"].is_string());
        let early = ask(&db, here, trust("merge", true, true)).await;
        assert_eq!(early["message"], "Jake cannot do that yet.");
        let state = ask(&db, here, trust("everything", true, true)).await;
        let all = state["settings"]["trusted"].as_object().unwrap().len();
        assert_eq!(all, TrustedAction::TRUSTABLE.len());
        let state = ask(&db, here, trust("everything", false, false)).await;
        assert_eq!(state["settings"]["trusted"], json!({}));
    }

    #[tokio::test]
    async fn a_phone_reaches_him_only_when_the_computer_allows_it_and_never_grants_trust() {
        let db = jake().await;
        let phone = CommandOrigin::Remote;
        let refused = ask(&db, phone, json!({"op": "state"})).await;
        assert_eq!(refused["message"], NOT_ON_PHONE);
        assert!(!refused.to_string().contains("login button"));
        let on = json!({"op": "settings", "settings": {"on_phone": true}});
        assert_eq!(ask(&db, phone, on.clone()).await["type"], "error");
        assert_eq!(
            ask(&db, CommandOrigin::Local, on.clone()).await["type"],
            "jake"
        );
        let state = ask(&db, phone, json!({"op": "start", "task": "NOY-42"})).await;
        assert_eq!(state["tasks"][0]["task"]["status"], "queued");
        assert_eq!(ask(&db, phone, on).await["message"], ONLY_AT_COMPUTER);
        let mut trust = json!({"op": "trust", "action": "merge", "on": true, "confirmed": true});
        assert_eq!(
            ask(&db, phone, trust.clone()).await["message"],
            ONLY_AT_COMPUTER
        );
        trust["on"] = json!(false);
        assert_eq!(
            ask(&db, phone, trust).await["type"],
            "jake",
            "taking it back is fine"
        );
    }
}

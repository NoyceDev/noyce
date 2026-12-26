//! Jake's computers among themselves. Which one has him is decided in [`super::house`], and what he
//! knows goes through the account ([`super::account`]). What does not belong there goes from one
//! computer to the other, over Remote and end-to-end encrypted: files, unfinished code, steps that
//! run elsewhere, and what the person asks of him on a computer he is not on. Where Remote is off,
//! that last one waits in the account for him.

use super::guest::Said;
use super::house::{self, House, Moment, Seat, Standing, World, house};
use super::link::{Link, proof};
use super::{account, chat, devices, sign_ins, work};
use crate::automation::store;
use crate::bot_lease::machine_name;
use crate::remote::CommandOrigin;
use chrono::{DateTime, Utc};
use futures_util::future::BoxFuture;
use noyce_core::jake::{JakeMachine, JakeSettings, Quote, StepKind, TaskStatus};
use noyce_core::profiles::DEFAULT_PROFILE_ID;
use noyce_store::{Database, Error};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex as StdMutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

/// How often what does not go through the account is looked after. The work of a running step is
/// saved and sent every fourth time.
const TICK: Duration = Duration::from_secs(15);
/// A computer that did not answer is left alone this long.
const LEFT_ALONE: Duration = Duration::from_secs(60);
/// How long a request may take directly before it waits in the account instead.
const DIRECT: Duration = Duration::from_secs(12);
/// What is sent at once, unless one thing alone is larger.
const AT_ONCE: usize = 4 * 1024 * 1024;
/// The largest file that goes to another computer.
const MOST: u64 = 15 * 1024 * 1024;
/// A message that waited longer than this answers nothing: they may not have seen what he asks now.
const LATE: chrono::Duration = chrono::Duration::minutes(2);
/// The list of computers from before he was in the account.
const OLD_LIST: &str = "jake-machines.json";

/// What can wait in the account until he reads it. The rest is asked of him directly or not at
/// all: its answer is what the person wants, or it changes too much to happen later.
const LATER: [&str; 16] = [
    "chat_note",
    "start",
    "again",
    "anyway",
    "cancel",
    "approve",
    "discard",
    "react",
    "star",
    "tick",
    "unremind",
    "dismiss",
    "settings",
    "first_computer",
    "trust",
    "unlink",
];

/// Another computer of the person, as far as it can be reached directly.
struct Peer {
    link: Link,
    /// The files and the work it has. `None` until it was asked.
    has: Mutex<Option<BTreeMap<String, String>>>,
    /// Since it did not answer: until when it is left alone, and what was wrong.
    away: StdMutex<Option<(Instant, String)>>,
}

impl Peer {
    fn away(&self) -> MutexGuard<'_, Option<(Instant, String)>> {
        self.away.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn ask(&self, request: Value) -> Result<Value, String> {
        if let Some((until, why)) = self.away().clone()
            && until > Instant::now()
        {
            return Err(why);
        }
        self.link.ask(&secret()?, request).await
    }

    fn leave_alone(&self, why: &str) {
        *self.away() = Some((Instant::now() + LEFT_ALONE, why.to_owned()));
    }
}

static PEERS: LazyLock<StdMutex<HashMap<String, Arc<Peer>>>> = LazyLock::new(StdMutex::default);

/// The way to another computer of his. Remote calls it by another id than he does.
fn peer(machine: &JakeMachine) -> Result<Arc<Peer>, String> {
    let desktop = account::read(&format!("reach/{}", machine.id));
    let desktop = desktop.as_ref().and_then(Value::as_str).ok_or_else(|| {
        format!(
            "This computer cannot reach {} directly. Turn on Remote on both.",
            machine.name
        )
    })?;
    let mut peers = PEERS.lock().unwrap_or_else(PoisonError::into_inner);
    let new = || {
        Arc::new(Peer {
            link: Link::new(desktop, &machine.name),
            has: Mutex::default(),
            away: StdMutex::default(),
        })
    };
    Ok(peers.entry(desktop.to_owned()).or_insert_with(new).clone())
}

/// This computer and the person's other ones, as far as Jake knows them.
pub(crate) fn computers() -> Option<(JakeMachine, Vec<JakeMachine>)> {
    let seat = house().and_then(|it| it.seat())?;
    let (mut me, others): (Vec<_>, Vec<_>) = seat.computers().partition(|it| it.id == seat.me);
    Some((me.pop()?, others))
}

/// Whether there is a way to ask `machine`. A new one says so a little after it is linked.
pub(crate) fn reachable(machine: &JakeMachine) -> bool {
    peer(machine).is_ok()
}

/// Asks another computer what a phone could ask it.
pub(crate) async fn ask_computer(machine: &JakeMachine, request: Value) -> Result<Value, String> {
    peer(machine)?.ask(request).await
}

/// What only his computers know, for each other. The account never gets it.
fn secret() -> Result<String, String> {
    let seat = house().and_then(|it| it.seat());
    let seat = seat.ok_or("This computer is not one of Jake's.")?;
    Ok(seat.between.clone())
}

/// Whether Jake runs on this computer now.
pub(crate) fn here() -> bool {
    // Before Noyce has looked nobody knows.
    house().map_or(cfg!(test), |it| it.here())
}

/// Whether no other computer can have him.
pub(super) fn alone() -> bool {
    house().is_none_or(|it| it.alone())
}

/// The person looks at him on this computer.
pub(super) fn looked() {
    if let Some(house) = house() {
        house.looked();
    }
}

/// Whether he may begin something that takes long here.
pub(super) fn may_begin() -> bool {
    house().map_or(cfg!(test), |it| it.may_begin())
}

/// Whether what he runs here has to end, because he is or soon will be somewhere else.
pub(super) fn must_end() -> bool {
    house().is_some_and(|it| it.must_end())
}

/// This computer's id in his list. Empty when there is no other one.
pub(super) fn own_id() -> String {
    house().map(|it| it.own_id()).unwrap_or_default()
}

/// What the settings show of his computers.
pub(super) fn shown(_: &JakeSettings) -> Value {
    let mut shown = house().map_or_else(|| json!({}), |it| it.shown());
    for it in shown["list"].as_array_mut().into_iter().flatten() {
        // What a phone knows the computer by.
        let name = format!("reach/{}", it["id"].as_str().unwrap_or_default());
        it["remote"] = account::read(&name).unwrap_or_default();
    }
    if here() {
        for it in shown["list"].as_array_mut().into_iter().flatten() {
            let machine = JakeMachine::deserialize(&*it).unwrap_or_default();
            let peer = peer(&machine).ok();
            let away = peer.and_then(|it| it.away().as_ref().map(|it| it.1.clone()));
            it["away"] = json!(away);
        }
    }
    shown
}

/// The person keeps the Jake of this computer, or the one in the account.
pub(super) async fn keep(this: bool) -> Result<(), String> {
    let house = house().ok_or("There is only one Jake to keep.")?;
    house.choose(this).await
}

/// This computer stops or goes to sleep: another one can have him at once.
pub(crate) async fn rest() {
    if let Some(house) = house() {
        house.stop().await;
    }
}

/// Notes in the account that something waiting in the outbox is about to go out.
pub(super) async fn about_to_send(task: &str, id: &str) -> Result<(), String> {
    let Some(house) = house() else { return Ok(()) };
    // Also that the task is being sent: this is what whoever takes over looks for.
    let names = [
        format!("row/jake_task/{task}"),
        format!("row/jake_outbox/{id}"),
    ];
    house.about_to_send(&names).await
}

/// The person changed the order of his computers, or whether he stays on the first.
pub(super) async fn reordered(db: &Arc<Mutex<Database>>) {
    if let Some(house) = house()
        && let Ok(settings) = store(db, Database::jake_settings).await
    {
        house.reorder(&settings);
    }
}

/// Files and work go to the other computers for as long as Noyce runs, and steps they gave to
/// this one are put away.
pub(super) async fn serve(db: Arc<Mutex<Database>>) {
    let mut ticker = tokio::time::interval(TICK);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut count = 0_u8;
    loop {
        ticker.tick().await;
        // Also after this computer was taken off the list.
        super::guest::tidy(&db).await;
        let others = house().filter(|it| !it.alone());
        let Some((house, seat)) = others.and_then(|it| Some((it, it.seat()?))) else {
            continue;
        };
        if let Err(error) = tell_reach(&db, house, &seat.owner, &seat.me).await {
            tracing::debug!("this computer's place in Remote is not told yet: {error}");
        }
        count = (count + 1) % 4;
        if count != 0 {
            continue;
        }
        if !here() {
            drop_old_work(&db).await;
            continue;
        }
        // What could not be saved is said in the log, and tried again.
        let _ = save_work(&db).await;
        // A project can have come to this computer since.
        bring(&db, false).await;
        for machine in seat.computers().filter(|it| it.id != seat.me) {
            tokio::spawn(async move {
                if let Err(error) = send_to(&machine).await {
                    tracing::debug!("files for Jake did not go to another computer: {error}");
                }
            });
        }
    }
}

/// Tells his other computers how this one is reached, or that it is not.
async fn tell_reach(
    db: &Arc<Mutex<Database>>,
    house: &House,
    owner: &str,
    me: &str,
) -> Result<(), String> {
    static TOLD: StdMutex<Option<(Value, Instant)>> = StdMutex::new(None);
    let on = crate::remote_scope::effective_enabled(&*db.lock().await);
    let mine = if on {
        let devices = crate::account_devices::AccountDevices::default();
        let desktop = devices.snapshot_desktop_id(owner).await;
        json!(desktop.map_err(|_| "Noyce could not read this computer's id.")?)
    } else {
        Value::Null
    };
    let name = format!("reach/{me}");
    if account::read(&name).unwrap_or_default() == mine {
        return Ok(());
    }
    if matches!(house.standing(), Standing::Holder) {
        return account::write(&name, mine).await;
    }
    let told = || TOLD.lock().unwrap_or_else(PoisonError::into_inner);
    // He may be off for days: once is enough.
    let again = |it: &(Value, Instant)| it.0 != mine || it.1.elapsed() > LEFT_ALONE * 60;
    if matches!(house.standing(), Standing::Standby) && told().as_ref().is_none_or(again) {
        account::leave(json!({"type": "jake_reach", "desktop": mine})).await?;
        *told() = Some((mine, Instant::now()));
    }
    Ok(())
}

/// Brings the work of his tasks over from where he was before. `all`: also of a task that has a
/// folder here, from before he left.
async fn bring(db: &Arc<Mutex<Database>>, all: bool) {
    let me = own_id();
    let known = store(db, |db| {
        let mut tasks = Vec::new();
        for task in db.jake_tasks(true)? {
            tasks.push((db.jake_steps(&task.id)?, task));
        }
        let runs = crate::automation_runs::load(db).unwrap_or_default();
        let runs: Vec<_> = runs.into_iter().map(|it| it.id).collect();
        Ok((tasks, crate::folders::projects(db)?, runs))
    });
    let Ok((tasks, projects, runs)) = known.await else {
        return;
    };
    let packs: HashMap<String, String> = work::packs().into_iter().collect();
    for (steps, task) in tasks {
        let mine = super::engine::worktree(&steps);
        let worked = steps.iter().any(|it| it.kind == StepKind::Implement);
        if mine.is_some() && !all || mine.is_none() && !worked {
            continue;
        }
        // Until the project is here too, the task waits.
        let Some(repo) = projects.iter().find(|it| it.id == task.project_id) else {
            continue;
        };
        let name = work::slug(&task.id);
        let pack = match packs.get(&name).cloned() {
            Some(print) => tokio::task::spawn_blocking(move || work::read(&name, &print))
                .await
                .ok()
                .flatten(),
            None => None,
        };
        let done = match pack {
            // His own folder is at least as new.
            Some(pack) if pack.is_by(&me) && mine.is_some() => continue,
            Some(pack) => {
                let repo = PathBuf::from(&repo.repo_root);
                let repo = noyce_pty::mcp_servers::main_checkout(&repo).unwrap_or(repo);
                work::unpack(&pack, &repo, mine).await.map(|_| ())
            }
            None if mine.is_some() || !lost(&steps, &runs) => continue,
            None => Err("it was not saved in time".to_owned()),
        };
        if let Err(error) = done
            && let Err(error) = start_over(db, &task, &error).await
        {
            tracing::warn!("a task could not start over: {error}");
        }
    }
}

/// Whether work was finished on another machine. A step that ran here (`runs`) and has no folder
/// could not make one, or is still making it: there is nothing to bring, and starting over would
/// never end.
fn lost(steps: &[noyce_store::JakeStepRow], runs: &[String]) -> bool {
    steps.iter().any(|it| {
        it.kind == StepKind::Implement
            && it.verdict.as_deref() == Some(super::engine::DONE)
            && it.run_id.as_ref().is_none_or(|run| !runs.contains(run))
    })
}

async fn start_over(
    db: &Arc<Mutex<Database>>,
    task: &noyce_store::JakeTask,
    error: &str,
) -> Result<(), String> {
    let why = format!(
        "I could not bring my work on this over from the other computer ({error}), so I start over."
    );
    let id = task.id.clone();
    store(db, move |db| db.jake_clear_steps(&id)).await?;
    super::engine::set(db, task, TaskStatus::Queued, None).await?;
    let kind = noyce_core::jake::BriefKind::ApprovalWaiting;
    super::engine::tell(db, task, kind, &why).await
}

/// Packs the work of every task for the others, and drops what no task needs.
async fn save_work(db: &Arc<Mutex<Database>>) -> Result<(), String> {
    let me = own_id();
    let tasks = store(db, |db| {
        let tasks = db.jake_tasks(true)?.into_iter();
        let with = |it: noyce_store::JakeTask| Ok((db.jake_steps(&it.id)?, it));
        tasks.map(with).collect::<Result<Vec<_>, Error>>()
    });
    let tasks = tasks.await?;
    let mut failed = Ok(());
    for (steps, task) in &tasks {
        match work::pack(task, steps, &me).await {
            Ok(Some(pack)) => {
                let kept = tokio::task::spawn_blocking(move || work::keep(&pack)).await;
                if let Err(error) = kept.unwrap_or_else(|error| Err(error.to_string())) {
                    failed = Err(error);
                }
            }
            Ok(None) => {}
            Err(error) => {
                tracing::warn!("the work of a task could not be saved: {error}");
                failed = Err(format!("{}: {error}", task.ticket_key));
            }
        }
    }
    work::drop_all_but(tasks.iter().map(|it| it.1.id.as_str()));
    failed
}

/// Drops the work of tasks that have ended.
async fn drop_old_work(db: &Arc<Mutex<Database>>) {
    if let Ok(tasks) = store(db, |db| db.jake_tasks(true)).await {
        work::drop_all_but(tasks.iter().map(|it| it.id.as_str()));
    }
}

/// Whether he is between two things.
async fn idle(db: &Arc<Mutex<Database>>) -> bool {
    let busy = store(db, |db| {
        let working = |it: &noyce_store::JakeTask| {
            matches!(it.status, TaskStatus::Running | TaskStatus::Publishing)
        };
        let tasks = db.jake_tasks(true)?.iter().any(working);
        Ok((tasks || !db.jake_unanswered()?.is_empty(), db.jake_chat()?))
    });
    match busy.await {
        Ok((false, chat)) => !chat::is_busy(db, chat.as_ref()).await,
        _ => false,
    }
}

/// The files and the work that are here, each with what tells two versions apart.
fn things() -> BTreeMap<String, String> {
    let packs = work::packs().into_iter();
    let mut all: BTreeMap<String, String> = packs
        .map(|(task, print)| (format!("work/{task}"), print))
        .collect();
    let files = account::files().into_iter().filter(|it| it.1 < MOST);
    // Files get a name of their own and never change.
    all.extend(files.map(|(name, size)| (format!("file/{name}"), size.to_string())));
    all
}

/// Sends another computer the files and the work it does not have, and gets the files that only
/// it has. Asks it nothing when there is nothing.
async fn send_to(machine: &JakeMachine) -> Result<(), String> {
    let mine = tokio::task::spawn_blocking(things).await;
    let mine = mine.map_err(|error| error.to_string())?;
    let theirs: Vec<String> = account::names("file/")
        .into_iter()
        .filter(|(name, about)| !mine.contains_key(name) && about["device"] == *machine.id)
        .filter(|(_, about)| about["size"].as_u64().is_some_and(|it| it < MOST))
        .map(|(name, _)| name)
        .collect();
    if mine.is_empty() && theirs.is_empty() {
        return Ok(());
    }
    let peer = peer(machine)?;
    let Ok(mut has) = peer.has.try_lock() else {
        return Ok(());
    };
    let done = exchange(&peer, &mut has, mine, theirs).await;
    match &done {
        Ok(()) => *peer.away() = None,
        Err(why) => {
            *has = None;
            let left = peer.away().as_ref().is_some_and(|it| it.0 > Instant::now());
            if !left {
                peer.leave_alone(why);
            }
        }
    }
    done
}

async fn exchange(
    peer: &Peer,
    has: &mut Option<BTreeMap<String, String>>,
    mut mine: BTreeMap<String, String>,
    theirs: Vec<String>,
) -> Result<(), String> {
    let there = match has {
        Some(there) => there,
        None => {
            let reply = peer.ask(json!({"type": "jake_peer", "op": "has"})).await?;
            has.insert(serde_json::from_value(reply["has"].clone()).unwrap_or_default())
        }
    };
    mine.retain(|name, print| there.get(name) != Some(print));
    let house = house().ok_or("Jake is not here.")?;
    let (mut some, mut size, mut sent) = (serde_json::Map::new(), 0, Vec::new());
    let mut left = mine.into_iter().peekable();
    while let Some((name, print)) = left.next() {
        // Gone since it was looked at: the next time says so.
        if let Some(value) = load(&name, &print).await {
            size += value.to_string().len();
            some.insert(name.clone(), value);
            sent.push((name, print));
        }
        if size >= AT_ONCE || left.peek().is_none() && !some.is_empty() {
            size = 0;
            let push = json!({
                "type": "jake_peer", "op": "push", "epoch": house.epoch(),
                "items": std::mem::take(&mut some),
            });
            peer.ask(push).await?;
            there.extend(sent.drain(..));
        }
    }
    for name in theirs.iter().filter(|it| there.contains_key(*it)) {
        let file = name.trim_start_matches("file/");
        let give = json!({"type": "jake_peer", "op": "give", "name": file});
        let reply = peer.ask(give).await?;
        keep_file(file, &reply["data"]).await?;
        crate::changes::notify(&["jake"], Vec::new());
    }
    Ok(())
}

async fn load(name: &str, print: &str) -> Option<Value> {
    match name.split_once('/')? {
        ("work", task) => {
            let (task, print) = (task.to_owned(), print.to_owned());
            let read = tokio::task::spawn_blocking(move || work::read(&task, &print));
            Some(json!(read.await.ok()??))
        }
        (_, file) => {
            let bytes = tokio::fs::read(own_file(file)?).await.ok()?;
            Some(json!(noyce_core::file_preview::encode_base64(&bytes)))
        }
    }
}

/// Takes files and work the computer he is on sent.
async fn take(request: &Value) -> Result<(), String> {
    let house = house().ok_or("Jake is not here.")?;
    if request["epoch"].as_i64().unwrap_or(0) < house.epoch() {
        return Err("Jake is on another computer by now.".to_owned());
    }
    for (name, value) in request["items"].as_object().into_iter().flatten() {
        match name.split_once('/') {
            Some(("work", _)) => {
                let pack = work::Pack::deserialize(value).map_err(|it| it.to_string())?;
                let kept = tokio::task::spawn_blocking(move || work::keep(&pack)).await;
                kept.map_err(|error| error.to_string())??;
            }
            Some(("file", name)) => drop(keep_file(name, value).await?),
            // From a later version.
            _ => {}
        }
    }
    crate::changes::notify(&["jake"], Vec::new());
    Ok(())
}

/// A file someone sent to Jake, by its plain name.
pub(super) fn own_file(name: &str) -> Option<PathBuf> {
    let plain = !name.is_empty() && !name.starts_with('.') && !name.contains(['/', '\\', ':']);
    plain.then(|| chat::folder().join(name))
}

async fn keep_file(name: &str, value: &Value) -> Result<PathBuf, String> {
    let file = own_file(name).ok_or("That is no file for Jake.")?;
    let bytes = crate::attachments::decode(value.as_str().unwrap_or_default())?;
    let to = file.clone();
    let kept = tokio::task::spawn_blocking(move || {
        std::fs::create_dir_all(chat::folder())?;
        std::fs::write(to, bytes)
    });
    let failed = "Noyce could not keep a file for Jake.";
    kept.await.map_err(|_| failed)?.map_err(|_| failed)?;
    Ok(file)
}

/// Answers another machine. `key` is this side's key of the room it asked in.
pub(crate) async fn answer(db: &Arc<Mutex<Database>>, request: &Value, key: &str) -> Value {
    match answered(db, request, key).await {
        Ok(reply) => reply,
        Err(message) => json!({"type": "error", "request_type": "jake_peer", "message": message}),
    }
}

async fn answered(db: &Arc<Mutex<Database>>, request: &Value, key: &str) -> Result<Value, String> {
    let op = request["op"].as_str().unwrap_or_default();
    if op == "join" {
        // How a Noyce from before he was in the account asks.
        return Err("Jake lives in your Noyce account now. Update Noyce on both computers and add this one in Settings > Jake.".to_owned());
    }
    let secret = secret().unwrap_or_default();
    if secret.is_empty() || request["member"] != proof(&secret, &format!("member:{key}")) {
        return Err(format!(
            "{} does not know this computer as one of Jake's. When it was just added, try again in a moment.",
            machine_name()
        ));
    }
    let name = request["name"].as_str().unwrap_or_default();
    match op {
        "hello" => {
            let nonce = request["nonce"].as_str().unwrap_or_default();
            let proof = proof(&secret, &format!("{nonce}:{key}"));
            Ok(json!({"type": "jake_peer", "proof": proof}))
        }
        "has" => {
            let has = tokio::task::spawn_blocking(things).await;
            let has = has.map_err(|error| error.to_string())?;
            Ok(json!({"type": "jake_peer", "has": has}))
        }
        "free" => {
            house().ok_or("Jake is not here.")?.called();
            Ok(json!({"type": "jake_peer"}))
        }
        "push" => {
            take(request).await?;
            Ok(json!({"type": "jake_peer"}))
        }
        "give" => {
            let data = load(&format!("file/{name}"), "").await;
            let data = data.ok_or("That file is not there any more.")?;
            Ok(json!({"type": "jake_peer", "data": data}))
        }
        "file" => {
            let file = keep_file(name, &request["data"]).await?;
            Ok(json!({"type": "jake_peer", "path": file}))
        }
        "ask" if here() => {
            let request = account::at_home(request["request"].clone());
            let origin = origin(&request, false);
            let reply = Box::pin(super::control::command(db, &request, origin)).await;
            Ok(json!({"type": "jake_peer", "reply": account::portable(reply)}))
        }
        "step" => {
            let said = super::guest::asked(db, &super::engine::host(), request).await;
            Ok(json!({"type": "jake_peer", "said": said}))
        }
        "across" => {
            let mut reply = super::across::asked(db, request).await?;
            reply["type"] = json!("jake_peer");
            Ok(reply)
        }
        "ask" => Err("Jake is on his way to another computer. Try again in a moment.".to_owned()),
        _ => Err(NEW.to_owned()),
    }
}

/// What a Noyce says to something it has not learned yet.
pub(super) const NEW: &str = "Jake does not know that request.";

/// Asks his other machines about steps.
pub(super) fn reach(db: &Arc<Mutex<Database>>) -> super::far::Reach {
    let db = Arc::clone(db);
    Arc::new(move |machine, ask| {
        let db = Arc::clone(&db);
        Box::pin(async move {
            if let Some(target) = super::shell::target(&db, &machine.id).await {
                return super::shell::answer(&db, &target, ask).await;
            }
            let settings = db.lock().await.jake_settings();
            let settings = settings.map_err(|error| error.to_string())?;
            if !settings.machines.iter().any(|it| it.id == machine.id) {
                // Taken off the list, or an SSH machine that only his last computer knows.
                let why = format!(
                    "{} is not on a list of this computer. Add it in Settings, or name another computer.",
                    machine.name
                );
                return Ok(Said::No { why });
            }
            let request = json!({
                "type": "jake_peer", "op": "step", "version": env!("CARGO_PKG_VERSION"),
                "step": ask,
            });
            if machine.id == own_id() {
                // He moved to where the step is.
                return Ok(super::guest::asked(&db, &super::engine::host(), &request).await);
            }
            said(&machine.name, peer(&machine)?.ask(request).await)
        })
    })
}

/// The answer about a step. An older Noyce is there, but cannot do it.
fn said(name: &str, reply: Result<Value, String>) -> Result<Said, String> {
    match reply {
        Err(why) if why == NEW => Ok(Said::No {
            why: format!(
                "{name} has an older Noyce that cannot do steps. Update it, or name another computer."
            ),
        }),
        reply => serde_json::from_value(reply?["said"].take())
            .map_err(|_| format!("{name} gave an answer Jake does not know.")),
    }
}

/// What comes of a request on a computer he is not on.
pub(super) enum Elsewhere {
    /// His answer.
    Reply(Value),
    /// What is here answers it. With what the person should know, when something is not right.
    Look(Option<String>),
    /// Waits in the account until he reads it.
    Left,
    No(String),
}

/// Sees to a request on a computer he is not on. `None` when he is here.
pub(super) async fn elsewhere(
    db: &Arc<Mutex<Database>>,
    request: &Value,
    phone: bool,
) -> Option<Elsewhere> {
    let house = house()?;
    if !here() {
        // Just started: it is known in a moment.
        house.known().await;
    }
    if here() {
        return None;
    }
    let (on, why) = house.elsewhere();
    let op = request["op"].as_str().unwrap_or("state");
    let reads = matches!(
        op,
        "state" | "thread" | "search" | "copies" | "seen" | "wake"
    ) || op == "memory" && request["text"].is_null();
    if reads {
        return Some(Elsewhere::Look(why));
    }
    let only = |its: &dyn Fn(&str) -> bool| {
        let settings = request["settings"].as_object();
        op == "settings" && settings.is_some_and(|it| it.keys().all(|key| its(key)))
    };
    // How much he may use of a computer is said to that computer.
    let own = only(&account::is_own);
    let places = op == "first_computer" || only(&|key| key == "stay");
    if own || places && house.may_be_told() {
        // Nobody has him, so nobody else can be told where he should be.
        return None;
    }
    let mut request = request.clone();
    request["phone"] = json!(phone);
    if matches!(op, "say" | "say_late") {
        return Some(match leave_message(db, house, &request).await {
            Ok(()) => {
                if let Some(on) = on {
                    // Faster than the account, when that computer can be reached. It counts once.
                    tokio::spawn(async move { pass_on(&on, request).await });
                }
                Elsewhere::Left
            }
            Err(error) => Elsewhere::No(error),
        });
    }
    let failed = match &on {
        Some(on) => match pass_on(on, request.clone()).await {
            Ok(reply) => return Some(Elsewhere::Reply(reply)),
            Err(error) => error,
        },
        None => why.unwrap_or_else(|| "Jake is on his way to another computer.".to_owned()),
    };
    if !LATER.contains(&op) {
        return Some(Elsewhere::No(failed));
    }
    let content = json!({"kind": "do", "request": account::portable(request)});
    let left = match account::new_id() {
        Ok(id) => house.leave(&id, content).await,
        Err(error) => Err(error),
    };
    Some(left.map_or_else(Elsewhere::No, |()| Elsewhere::Left))
}

/// Puts a message into the conversation here, where it is seen at once, and leaves it for him.
async fn leave_message(
    db: &Arc<Mutex<Database>>,
    house: &House,
    request: &Value,
) -> Result<(), String> {
    let word = |key: &str| request[key].as_str();
    let (id, text) = word("id").zip(word("text")).ok_or("Say something.")?;
    let text = crate::api::validate_prompt_text(text)?;
    let id = crate::api::valid_message_id(id).ok_or("That message has no id.")?;
    let text = noyce_core::redact::redact_chat_content(text);
    let written = word("written").and_then(|it| it.parse::<DateTime<Utc>>().ok());
    let at = written.unwrap_or_else(Utc::now).min(Utc::now());
    let files: Vec<Value> = attached(&text)
        .into_iter()
        .filter_map(|(name, path)| {
            let size = std::fs::metadata(path).ok()?.len();
            Some(json!({"name": name, "size": size, "device": house.own_id()}))
        })
        .collect();
    let message = json!({
        "kind": "say", "id": id, "text": account::portable(json!(text)), "at": at,
        "files": files, "reply_to": word("reply_to"), "from": word("from"),
        "phone": request["phone"], "zone": word("zone"),
    });
    // First where it cannot get lost.
    house.leave(&account::inbox_id(id), message).await?;
    let (id, answers) = (id.to_owned(), word("reply_to").map(str::to_owned));
    store(db, move |db| {
        if db.jake_add_message(&id, &text, Utc::now())?
            && let Some(answers) = answers
        {
            let (thread, _) = chat::read_from(db, false, DateTime::UNIX_EPOCH)?;
            if let Some(to) = thread.iter().find(|it| it.id == answers) {
                db.jake_replies_to(&id, &Quote::of(to))?;
            }
        }
        Ok(())
    })
    .await?;
    crate::changes::notify(&["jake"], Vec::new());
    Ok(())
}

/// The files of his that `text` names, by their name and where they are.
fn attached(text: &str) -> Vec<(String, PathBuf)> {
    let paths = noyce_core::file_preview::attached_files(text).into_iter();
    let his = |path: PathBuf| {
        let name = path.file_name()?.to_str()?.to_owned();
        (path.parent() == Some(&*chat::folder())).then_some((name, path))
    };
    paths.filter_map(|it| his(PathBuf::from(it))).collect()
}

/// Asks another computer of his something that has to come at once.
#[cfg_attr(test, allow(dead_code))]
pub(super) async fn ask(on: &JakeMachine, request: Value, wait: Duration) -> Result<Value, String> {
    let peer = peer(on)?;
    let away = || format!("{} does not answer.", on.name);
    match tokio::time::timeout(wait, peer.ask(request)).await {
        Ok(reply) => reply,
        Err(_) => {
            peer.leave_alone(&away());
            Err(away())
        }
    }
}

/// Asks him on the computer he is on, and nowhere else.
async fn pass_on(on: &JakeMachine, request: Value) -> Result<Value, String> {
    let peer = peer(on)?;
    let asked = async {
        // What was attached here goes first.
        for (name, path) in attached(request["text"].as_str().unwrap_or_default()) {
            let bytes = tokio::fs::read(&path).await;
            let bytes = bytes.map_err(|_| "That file is not there any more.".to_owned())?;
            let data = noyce_core::file_preview::encode_base64(&bytes);
            let file = json!({"type": "jake_peer", "op": "file", "name": name, "data": data});
            peer.ask(file).await?;
        }
        let ask = json!({"type": "jake_peer", "op": "ask", "request": account::portable(request)});
        peer.ask(ask).await
    };
    let away = || format!("{} does not answer.", on.name);
    match tokio::time::timeout(DIRECT, asked).await {
        Ok(Ok(mut reply)) => {
            let reply = account::at_home(reply["reply"].take());
            match reply["type"].as_str() {
                // His own no is an answer.
                Some("error") => Err(reply["message"].as_str().unwrap_or(NEW).to_owned()),
                _ => Ok(reply),
            }
        }
        Ok(Err(why)) => Err(why),
        Err(_) => {
            peer.leave_alone(&away());
            Err(away())
        }
    }
}

/// Who asks: a phone, or a person at one of his computers. `far` when the device is a phone.
fn origin(request: &Value, far: bool) -> CommandOrigin {
    if far || request["phone"] != false {
        CommandOrigin::Remote
    } else {
        CommandOrigin::Local
    }
}

/// Whether a request still means the same after it waited. A yes is only for the texts it names:
/// the task may show others by now.
fn may_wait(request: &Value) -> bool {
    request["op"] != "approve" || request["seen"].is_object()
}

/// The rest of Noyce, as [`house`] needs it.
pub(super) struct Noyce {
    db: Arc<Mutex<Database>>,
    copy: AtomicBool,
}

impl Noyce {
    /// Also reads the list of computers from before he was in the account. Where he was only a
    /// copy of the one on another computer he waits, so there are not two of him.
    pub(super) async fn new(db: Arc<Mutex<Database>>) -> Result<Self, String> {
        #[derive(Default, Deserialize)]
        #[serde(default)]
        struct Old {
            me: String,
            joined: bool,
        }
        let old = std::fs::read(noyce_platform::noyce_home().join(OLD_LIST)).ok();
        let old: Option<Old> = old.and_then(|it| serde_json::from_slice(&it).ok());
        let settings = store(&db, Database::jake_settings).await?;
        let first = settings.machines.first();
        let copy =
            old.is_some_and(|old| old.joined && first.is_some_and(|first| first.id != old.me));
        let it = Self {
            db,
            copy: AtomicBool::new(copy),
        };
        if !copy {
            it.no_copy();
        }
        Ok(it)
    }
}

impl World for Noyce {
    fn now(&self) -> Moment {
        static BEGAN: LazyLock<Instant> = LazyLock::new(Instant::now);
        let up = BEGAN.elapsed();
        Moment { at: Utc::now(), up }
    }

    fn seat(&self) -> Seat {
        devices::seat()
    }

    fn owner(&self) -> Option<String> {
        devices::session_owner()
    }

    fn follow_key(&self) {
        devices::look();
    }

    fn is_copy(&self) -> bool {
        self.copy.load(Ordering::Relaxed)
    }

    fn no_copy(&self) {
        self.copy.store(false, Ordering::Relaxed);
        let home = noyce_platform::noyce_home();
        let _ = std::fs::remove_file(home.join(OLD_LIST));
    }

    fn set_up(&self) -> BoxFuture<'_, ()> {
        Box::pin(async {
            let request = json!({"type": "jake_devices", "op": "set_up"});
            let done = devices::command(&self.db, &request, devices::Asked::Here).await;
            if done["type"] == "error" {
                // He is in the account already, or it has no storage for him yet.
                tracing::debug!("Jake stays on this computer for now");
            }
        })
    }

    fn idle(&self) -> BoxFuture<'_, bool> {
        Box::pin(idle(&self.db))
    }

    fn arrive(&self, first: bool) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            if !alone() {
                bring(&self.db, true).await;
                if let Err(error) = left_open(&self.db).await {
                    tracing::warn!("Jake could not look at what was asked last: {error}");
                }
            }
            if first {
                use noyce_core::jake::{IN_ACCOUNT, in_account};
                let told = store(&self.db, |db| {
                    db.jake_add_own(IN_ACCOUNT, IN_ACCOUNT, in_account(), Utc::now())
                });
                if let Err(error) = told.await {
                    tracing::warn!("Jake could not say where he lives now: {error}");
                }
            }
        })
    }

    fn begin(&self) {
        chat::spawn(&self.db);
    }

    fn pack<'a>(&'a self, to: Option<&'a str>) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            save_work(&self.db).await?;
            let seat = house()
                .and_then(|it| it.seat())
                .ok_or("Jake is not here.")?;
            let work = !work::packs().is_empty();
            let mut done = Ok(());
            for machine in seat.computers().filter(|it| it.id != seat.me) {
                if to.is_none_or(|to| to == machine.id) {
                    done = done.and(send_to(&machine).await);
                }
            }
            // Files are still here and follow later. Work that is missing there starts over.
            if work { done } else { Ok(()) }
        })
    }

    fn free(&self) -> BoxFuture<'_, ()> {
        Box::pin(async {
            let Some(seat) = house().and_then(|it| it.seat()) else {
                return;
            };
            let others = seat.computers().filter(|it| it.id != seat.me);
            let tell = others.map(|machine| async move {
                if let Ok(peer) = peer(&machine) {
                    // One that is not told looks by itself.
                    let _ = peer.ask(json!({"type": "jake_peer", "op": "free"})).await;
                }
            });
            futures_util::future::join_all(tell).await;
        })
    }

    fn say<'a>(&'a self, message: &'a Value, far: bool) -> BoxFuture<'a, Result<String, String>> {
        Box::pin(async move {
            let word = |key: &str| message[key].as_str();
            let (id, text) = word("id").zip(word("text")).ok_or("It says nothing.")?;
            let answers = word("reply_to");
            for file in message["files"].as_array().into_iter().flatten() {
                fetch(file).await;
            }
            if let Some(zone) = word("zone").map(str::to_owned) {
                store(&self.db, move |db| db.jake_told_zone(&zone, true)).await?;
            }
            let at = word("at").and_then(|it| it.parse::<DateTime<Utc>>().ok());
            // A phone may have written it over an old picture of him, so a yes in it is none. The
            // person's computers are never behind by more than a moment.
            let Some(at) = at.filter(|it| far || Utc::now() - *it > LATE) else {
                let phone = origin(message, far) == CommandOrigin::Remote;
                chat::say(&self.db, id, text, answers, word("from"), phone).await?;
                return Ok(id.to_owned());
            };
            chat::say_late(&self.db, id, text, answers, at).await?;
            let name = id.to_owned();
            let kept = store(&self.db, move |db| db.jake_message_at(&name)).await?;
            Ok(match kept {
                Some(_) => id.to_owned(),
                None => noyce_core::jake::late_id(at, id),
            })
        })
    }

    fn ask(&self, from: String, request: Value, far: bool) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            if request["type"] == "jake_sign_in" {
                // A phone or a browser has no sign-in of its own that it could leave.
                let taken = if far {
                    Err("It is not from a computer.".to_owned())
                } else {
                    sign_ins::asked(&self.db, DEFAULT_PROFILE_ID, &request).await
                };
                if let Err(why) = taken {
                    tracing::info!("a sign-in was not taken over, from {from}: {why}");
                }
                return;
            }
            let request = account::at_home(request);
            if !may_wait(&request) {
                tracing::info!("a yes that names no text was not taken, from {from}");
                return;
            }
            let origin = origin(&request, far);
            let reply = super::control::left(&self.db, &request, origin).await;
            if reply["type"] == "error" {
                tracing::info!("something a device left for Jake was not done, from {from}");
            }
        })
    }

    fn end(&self) -> BoxFuture<'_, ()> {
        Box::pin(chat::leave(&self.db))
    }

    fn left(&self, last: bool) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(sign_ins::left(&self.db, DEFAULT_PROFILE_ID, last))
    }
}

/// Gets a file of a message from the computer it was attached on. Without it the message counts
/// all the same.
async fn fetch(file: &Value) {
    let (name, device) = (file["name"].as_str(), file["device"].as_str());
    let Some((name, device)) = name.zip(device) else {
        return;
    };
    if own_file(name).is_none_or(|it| it.exists()) {
        return;
    }
    let machine = JakeMachine {
        id: device.to_owned(),
        name: "The computer it is on".to_owned(),
    };
    let got = async {
        let give = json!({"type": "jake_peer", "op": "give", "name": name});
        let reply = tokio::time::timeout(DIRECT, peer(&machine)?.ask(give)).await;
        let reply = reply.map_err(|_| "it took too long")??;
        keep_file(name, &reply["data"]).await
    };
    if let Err(error) = got.await {
        tracing::info!("a file for Jake did not come over: {error}");
    }
}

/// What was given to his agent on another computer is not answered any more: says so.
async fn left_open(db: &Arc<Mutex<Database>>) -> Result<(), String> {
    let chat = store(db, Database::jake_chat).await?;
    if chat.is_some_and(|it| !matches!(noyce_pty::host_is_running(&it.host_id), Ok(false))) {
        return Ok(());
    }
    store(db, |db| {
        let (thread, _) = chat::read_from(db, false, Utc::now() - chrono::Duration::days(1))?;
        if let Some(last) = thread.last()
            && last.mine
            && last.error.is_none()
            && db.jake_unanswered()?.is_empty()
        {
            let why = "I was interrupted before I could answer. Send it again.";
            db.jake_message_failed(&last.id, why)?;
        }
        Ok(())
    })
    .await
}

/// Begins to look where he belongs. From then on [`here`] knows.
pub(super) async fn start(db: &Arc<Mutex<Database>>) {
    loop {
        let begun = async {
            let client = super::link::client()?;
            let world = Arc::new(Noyce::new(db.clone()).await?);
            house::start(db, Arc::new(account::Live(client)), world).await
        };
        match begun.await {
            Ok(()) => return,
            Err(error) => {
                tracing::error!("Jake's place in the account could not be read: {error}");
                tokio::time::sleep(TICK).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_older_noyce_is_named_and_one_that_is_off_is_not_an_answer() {
        let old = said("Mac mini", Err(NEW.to_owned()));
        assert!(
            matches!(old, Ok(Said::No { why }) if why.contains("Mac mini") && why.contains("older"))
        );
        assert!(said("Mac mini", Err("Mac mini does not answer.".into())).is_err());
        let known = json!({"type": "jake_peer", "said": {"is": "unknown"}});
        assert!(matches!(said("Mac mini", Ok(known)), Ok(Said::Unknown)));
        assert!(said("Mac mini", Ok(json!({}))).is_err());
    }

    #[test]
    fn a_yes_that_waited_names_what_it_is_for() {
        let yes = json!({"type": "jake", "op": "approve", "task": "NOY-1"});
        assert!(!may_wait(&yes));
        assert!(!may_wait(
            &json!({"op": "approve", "task": "NOY-1", "seen": true})
        ));
        assert!(may_wait(
            &json!({"op": "approve", "task": "NOY-1", "seen": {"title": "Fix it"}})
        ));
        assert!(may_wait(&json!({"op": "cancel", "task": "NOY-1"})));
    }

    /// A step that could not make its folder, or has not made it yet, started over every time the
    /// work was saved.
    #[test]
    fn only_work_finished_elsewhere_can_be_lost() {
        let step = |verdict: Option<&str>| noyce_store::JakeStepRow {
            kind: StepKind::Implement,
            run_id: Some("run-1".into()),
            verdict: verdict.map(str::to_owned),
            ..noyce_store::JakeStepRow::default()
        };
        let here = ["run-1".to_owned()];
        assert!(!lost(&[step(Some("Access is denied."))], &[]));
        assert!(!lost(&[step(None)], &here), "it still makes its folder");
        assert!(!lost(&[step(Some(super::super::engine::DONE))], &here));
        assert!(lost(&[step(Some(super::super::engine::DONE))], &[]));
    }
}

//! Jake on several machines of the person. The relay's lease says which one runs him; that one
//! sends the others all he has, and they pass on what the person asks him there. With one machine
//! nothing here touches the network.

use super::guest::Said;
use super::link::{self, Link, proof};
use super::{accounts, chat, memory, work};
use crate::automation::store;
use crate::bot_lease::{Answer, ask as ask_lease, default_api, machine_name};
use crate::remote::CommandOrigin;
use chrono::{DateTime, Utc};
use noyce_core::jake::{
    JakeMachine, JakeSettings, QUIET, SAID, StepKind, TaskStatus, better, holds, may_claim,
    must_stop, thread,
};
use noyce_store::{Database, Error};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex as StdMutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

/// How often what changed is sent. The lease is looked at every third time.
const TICK: Duration = Duration::from_secs(5);
/// How often the work of a running step is saved for the others.
const SAVE_WORK: Duration = Duration::from_secs(60);
/// A machine that did not answer is left alone this long.
const LEFT_ALONE: Duration = Duration::from_secs(60);
/// A machine that could not be asked in is asked again after this.
const ASKED_IN_AGAIN: Duration = Duration::from_secs(20);
/// Until then nothing is passed on to the machine he is on after it did not answer.
const ASKED_AGAIN: Duration = Duration::from_secs(5);
/// What is sent at once, unless one thing alone is larger.
const AT_ONCE: usize = 4 * 1024 * 1024;
/// Rows that belong together arrive together, up to what the other side takes at once.
const ROWS_AT_ONCE: usize = 16 * 1024 * 1024;
/// A machine taken off the list that was not seen for this many days is not waited for.
const GIVEN_UP: i64 = 30;
/// A place in a text for the folder of the files sent to Jake, which differs between machines.
const HERE: &str = "{jake's folder}/";

/// What makes a machine one of Jake's. Only in a private file, and never sent but to a machine
/// the person added.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Group {
    secret: String,
    me: String,
    /// Of the newest holder this machine knows. An older one is not listened to.
    epoch: u64,
    /// Whether the list with this machine on it has arrived.
    joined: bool,
    /// Machines that still have to say yes.
    waiting: Vec<JakeMachine>,
    /// Who asked this one in, until the list has arrived.
    from: Option<JakeMachine>,
    /// Machines taken off the list that still have to hear of it, and since when. Until then
    /// the lease decides, so none of them can start him a second time.
    gone: Vec<JakeMachine>,
    gone_since: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Role {
    /// This is the only machine.
    #[default]
    Alone,
    Standby,
    /// It has the lease and unpacks what was carried here.
    Arriving,
    Holder,
}

/// Another machine asks to be let in.
struct Asks {
    machine: JakeMachine,
    secret: String,
    /// The yes is for this one, and not for another that asked since.
    code: String,
}

/// A time that neither a changed clock nor sleep makes younger than it is.
#[derive(Clone, Copy, Default)]
struct Moment {
    at: DateTime<Utc>,
    since: Option<Instant>,
}

impl Moment {
    fn now() -> Self {
        Self {
            at: Utc::now(),
            since: Some(Instant::now()),
        }
    }

    /// When it was, by what the clock says now.
    fn seen_from(self, now: DateTime<Utc>) -> DateTime<Utc> {
        let passed = self.since.map(|it| it.elapsed());
        let passed = passed.and_then(|it| chrono::Duration::from_std(it).ok());
        passed.map_or(self.at, |passed| self.at.min(now - passed))
    }

    /// The same, but never older than it is: a machine that slept has not waited.
    fn waited_since(self, now: DateTime<Utc>) -> DateTime<Utc> {
        let passed = self.since.map(|it| it.elapsed());
        let passed = passed.and_then(|it| chrono::Duration::from_std(it).ok());
        passed.map_or(self.at, |passed| self.at.max(now - passed))
    }
}

#[derive(Default)]
struct State {
    group: Group,
    role: Role,
    renewed: Moment,
    free_since: Option<Moment>,
    /// Who has him.
    on: Option<String>,
    /// Being handed over to a better machine.
    leaving: bool,
    /// A better machine answers, so he is on his way there.
    better: bool,
    asks: Option<Asks>,
    /// The secret of one the person said no to, until it has heard.
    refused: Option<String>,
    /// What he ran here has to end, though this is the only machine again.
    ends: bool,
    trouble: Option<String>,
}

fn file() -> PathBuf {
    noyce_platform::noyce_home().join("jake-machines.json")
}

static STATE: LazyLock<StdMutex<State>> = LazyLock::new(|| {
    let kept = std::fs::read(file()).ok();
    let group: Option<Group> = kept.and_then(|it| serde_json::from_slice(&it).ok());
    StdMutex::new(State {
        role: match &group {
            Some(_) => Role::Standby,
            None => Role::Alone,
        },
        group: group.unwrap_or_default(),
        ..State::default()
    })
});

/// What is his here changes hands: nothing is taken in while he starts or leaves.
static MOVING: Mutex<()> = Mutex::const_new(());

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn save(group: &Group) -> Result<(), String> {
    let bytes = serde_json::to_vec(group).map_err(|error| error.to_string())?;
    noyce_platform::write_private_file(&file(), &bytes)
        .map_err(|_| "Noyce could not save the list of Jake's machines.".to_owned())
}

/// Another machine of the person.
struct Peer {
    link: Link,
    /// What it has, by what it says itself. `None` until it was asked.
    has: Mutex<Option<BTreeMap<String, String>>>,
    /// Since it did not answer: until when it is left alone, and what was wrong.
    away: StdMutex<Option<(Instant, String)>>,
}

impl Peer {
    fn away(&self) -> MutexGuard<'_, Option<(Instant, String)>> {
        self.away.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

static PEERS: LazyLock<StdMutex<HashMap<String, Arc<Peer>>>> = LazyLock::new(StdMutex::default);

fn peer(machine: &JakeMachine) -> Arc<Peer> {
    let mut peers = PEERS.lock().unwrap_or_else(PoisonError::into_inner);
    let new = || {
        Arc::new(Peer {
            link: Link::new(&machine.id, &machine.name),
            has: Mutex::default(),
            away: StdMutex::default(),
        })
    };
    peers.entry(machine.id.clone()).or_insert_with(new).clone()
}

impl State {
    fn here(&self, now: DateTime<Utc>) -> bool {
        match self.role {
            Role::Alone => true,
            Role::Holder => !self.leaving && holds(self.renewed.seen_from(now), now),
            Role::Standby | Role::Arriving => false,
        }
    }
}

/// Whether Jake runs on this machine now.
pub(crate) fn here() -> bool {
    state().here(Utc::now())
}

/// Whether this is his only machine.
pub(super) fn alone() -> bool {
    state().role == Role::Alone
}

/// Whether he may begin something that takes long here.
pub(super) fn may_begin() -> bool {
    let state = state();
    state.here(Utc::now()) && !state.better
}

/// Whether what he runs here has to end, because he is or soon will be somewhere else.
pub(super) fn must_end() -> bool {
    let mut state = state();
    match state.role {
        Role::Alone => std::mem::take(&mut state.ends),
        Role::Standby => true,
        Role::Arriving => false,
        Role::Holder => {
            let now = Utc::now();
            must_stop(state.renewed.seen_from(now), now)
        }
    }
}

/// Several machines, for as long as Noyce runs.
pub(super) async fn serve(db: Arc<Mutex<Database>>) {
    let Ok(client) = link::client() else {
        return;
    };
    let mut ticker = tokio::time::interval(TICK);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut count = 0_u8;
    let mut saved = Instant::now();
    loop {
        ticker.tick().await;
        if count == 0 {
            // Also after this machine was taken off the list.
            super::guest::tidy(&db).await;
        }
        if alone() {
            count = (count + 1) % 3;
            continue;
        }
        let Ok(settings) = store(&db, Database::jake_settings).await else {
            continue;
        };
        if left(&settings) {
            leave(&db).await;
            continue;
        }
        if count == 0 {
            lease(&db, &client, &settings).await;
        }
        count = (count + 1) % 3;
        if !here() {
            continue;
        }
        invite(&db);
        tell_gone(&settings);
        if saved.elapsed() >= SAVE_WORK {
            saved = Instant::now();
            // What could not be saved is said in the log, and tried again.
            let _ = save_work(&db).await;
            // A project can have come to this machine since.
            bring(&db, false).await;
        }
        let me = state().group.me.clone();
        for machine in settings.machines.iter().filter(|it| it.id != me) {
            let (db, machine, settings) = (db.clone(), machine.clone(), settings.clone());
            tokio::spawn(async move { look_after(&db, &machine, &settings).await });
        }
    }
}

/// Whether this machine is no longer on the list, or the only one that is.
fn left(settings: &JakeSettings) -> bool {
    let state = state();
    let group = &state.group;
    let on_it = settings.machines.iter().any(|it| it.id == group.me);
    let given_up = Utc::now() - chrono::Duration::days(GIVEN_UP);
    let told = group.gone.is_empty() || group.gone_since.is_some_and(|it| it < given_up);
    let only = settings.machines.len() < 2 && group.waiting.is_empty() && told;
    group.joined && (!on_it || only)
}

/// Goes back to being the only machine. One that was taken off the list forgets all that is his:
/// he goes on elsewhere, and two of him would remind twice and work on the same tickets.
async fn leave(db: &Arc<Mutex<Database>>) {
    let _one = MOVING.lock().await;
    if alone() {
        return;
    }
    let ends = match left_with(db).await {
        Ok(forgot) => forgot,
        Err(error) => {
            // Tried again with the next look.
            tracing::warn!("Jake could not leave his other machines: {error}");
            return;
        }
    };
    let _ = std::fs::remove_file(file());
    *state() = State {
        ends,
        ..State::default()
    };
    crate::changes::notify(&["jake"], Vec::new());
}

/// Tells whether what is his was forgotten here.
async fn left_with(db: &Arc<Mutex<Database>>) -> Result<bool, String> {
    let (me, joined) = {
        let state = state();
        (state.group.me.clone(), state.group.joined)
    };
    if !joined {
        // He never came: all is as it was.
        return Ok(false);
    }
    let mut settings = store(db, Database::jake_settings).await?;
    if settings.machines.iter().any(|it| it.id == me) {
        settings.machines.clear();
        settings.stay = false;
        store(db, move |db| db.jake_set_settings(&settings)).await?;
        return Ok(false);
    }
    // From here on what is missing here is missing nowhere else.
    state().role = Role::Standby;
    chat::leave(db).await;
    let all = store(db, items).await?.into_keys().collect();
    accounts::settle(db, json!({"accounts": []})).await?;
    take_out(db, all, Vec::new()).await?;
    store(db, |db| {
        db.jake_forget_chats()?;
        db.jake_set_settings(&JakeSettings::default())
    })
    .await?;
    Ok(true)
}

/// Renews the lease, or looks whether it is free.
async fn lease(db: &Arc<Mutex<Database>>, client: &reqwest::Client, settings: &JakeSettings) {
    let (group, role) = {
        let state = state();
        if state.leaving {
            return;
        }
        (state.group.clone(), state.role)
    };
    let key = proof(&group.secret, "jake lease");
    let action = match role {
        Role::Standby => "read",
        _ => "renew",
    };
    // Counted from before the request: the relay cannot have started later.
    let before = Moment::now();
    let api = default_api();
    let ask = |action| ask_lease(client, &api, &key, action, &group.me, "", group.epoch);
    let mut answer = ask(action).await;
    if role == Role::Standby
        && let Answer::Lease(lease, _) = &answer
        && claims(lease, settings, &group.me, before)
    {
        answer = ask("renew").await;
    }
    if state().role != role {
        // Handed over or taken meanwhile: this is old.
        return;
    }
    settle(db, answer, before);
}

/// Whether a standby machine takes the lease it just read.
fn claims(lease: &Value, settings: &JakeSettings, me: &str, now: Moment) -> bool {
    let mut state = state();
    let holder = lease["holder"].as_str();
    if holder.is_some() {
        state.free_since = None;
        // Its own, from before Noyce was started again.
        return holder == Some(me);
    }
    let since = *state.free_since.get_or_insert(now);
    let since = since.waited_since(now.at);
    may_claim(&settings.machines, me, settings.stay, since, now.at)
}

fn settle(db: &Arc<Mutex<Database>>, answer: Answer, before: Moment) {
    let mut state = state();
    let before_that = (state.role, state.on.clone(), state.trouble.is_some());
    let lease = match answer {
        Answer::Lease(lease, _) => lease,
        Answer::Unreachable(why) => {
            tracing::debug!("Jake's lease could not be read: {why}");
            state.trouble =
                Some("Noyce cannot ask which computer Jake is on. Check the connection.".into());
            return;
        }
    };
    state.trouble = None;
    let holder = lease["holder"].as_str().map(str::to_owned);
    let mine = holder.as_ref() == Some(&state.group.me);
    state.on.clone_from(&holder);
    let epoch = lease["epoch"].as_u64().unwrap_or(0);
    // Also of another holder: a free lease is only given to who knows the last one.
    if epoch > state.group.epoch {
        state.group.epoch = epoch;
        if let Err(error) = save(&state.group) {
            tracing::warn!("{error}");
        }
    }
    match (mine, state.role) {
        (true, Role::Standby) => {
            state.role = Role::Arriving;
            state.renewed = before;
            state.free_since = None;
            tokio::spawn(arrive(db.clone()));
        }
        (true, _) => state.renewed = before,
        (false, Role::Holder | Role::Arriving) => state.role = Role::Standby,
        (false, _) => {}
    }
    let changed = before_that != (state.role, state.on.clone(), false);
    drop(state);
    if changed {
        crate::changes::notify(&["jake"], Vec::new());
    }
}

/// Unpacks the work that was carried here, then goes on with everything.
async fn arrive(db: Arc<Mutex<Database>>) {
    // What is still coming in from the last one is part of it.
    let _one = MOVING.lock().await;
    bring(&db, true).await;
    // What was given to an agent on the other machine is not answered any more.
    let chat = store(&db, Database::jake_chat).await.ok().flatten();
    let goes_on =
        chat.is_some_and(|it| !matches!(noyce_pty::host_is_running(&it.host_id), Ok(false)));
    let asked = store(&db, move |db| {
        if goes_on {
            return Ok(());
        }
        let (thread, _) = chat::read_from(db, false, Utc::now() - chrono::Duration::days(1))?;
        match thread.last() {
            Some(last) if last.mine && last.error.is_none() => {
                if db.jake_unanswered()?.is_empty() {
                    db.jake_message_failed(
                        &last.id,
                        "I moved to another computer before I could answer. Send it again.",
                    )?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    });
    if let Err(error) = asked.await {
        tracing::warn!("Jake could not look at what was asked last: {error}");
    }
    let mut state = state();
    if state.role == Role::Arriving {
        state.role = Role::Holder;
    }
    drop(state);
    chat::spawn(&db);
    crate::changes::notify(&["jake"], Vec::new());
}

/// Brings the work of his tasks over from where he was before. `all`: also of a task that has a
/// folder here, from before he left.
async fn bring(db: &Arc<Mutex<Database>>, all: bool) {
    let me = state().group.me.clone();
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
    let me = state().group.me.clone();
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

/// Sends a machine what changed, and hands him over when it is the better one.
async fn look_after(db: &Arc<Mutex<Database>>, machine: &JakeMachine, settings: &JakeSettings) {
    let peer = peer(machine);
    let Ok(mut has) = peer.has.try_lock() else {
        return;
    };
    if peer.away().as_ref().is_some_and(|it| it.0 > Instant::now()) {
        return;
    }
    let me = state().group.me.clone();
    let wanted = better(&settings.machines, &me);
    let is_better = wanted.iter().any(|it| it.id == machine.id);
    let mut sent = push(db, &peer, &mut has).await;
    if sent.is_ok() && is_better {
        state().better = true;
        if idle(db).await {
            sent = hand_over(db, &peer, &mut has).await;
        }
    }
    let away = sent.err().map(|why| {
        *has = None;
        if is_better {
            state().better = false;
        }
        (Instant::now() + LEFT_ALONE, why)
    });
    let changed = peer.away().is_some() != away.is_some();
    *peer.away() = away;
    if changed {
        crate::changes::notify(&["jake"], Vec::new());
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

async fn hand_over(
    db: &Arc<Mutex<Database>>,
    peer: &Peer,
    has: &mut Option<BTreeMap<String, String>>,
) -> Result<(), String> {
    state().leaving = true;
    let mut released = false;
    let done = async {
        // Never with less than he has, and only to one that answers now.
        save_work(db).await?;
        *has = None;
        push(db, peer, has).await?;
        let group = state().group.clone();
        let key = proof(&group.secret, "jake lease");
        let client = link::client()?;
        let api = default_api();
        released = true;
        ask_lease(&client, &api, &key, "release", &group.me, "", group.epoch).await;
        let yours = json!({"type": "jake_peer", "op": "yours"});
        peer.link.ask(&group.secret, yours).await
    }
    .await;
    let mut state = state();
    state.leaving = false;
    state.better = false;
    if done.is_err() && released {
        // It may have him all the same: nothing here until the lease says so.
        state.renewed = Moment::default();
    }
    done?;
    state.role = Role::Standby;
    state.free_since = None;
    drop(state);
    crate::changes::notify(&["jake"], Vec::new());
    Ok(())
}

/// Something that moves: what tells its versions apart, and where it is read when it has to go.
enum Item {
    Ready(Value),
    File(PathBuf),
    Pack(String, String),
    Accounts,
}

fn print(value: &str) -> String {
    accounts::print(value)[..16].to_owned()
}

/// Everything he has, by name.
fn items(db: &Database) -> Result<BTreeMap<String, (String, Item)>, Error> {
    let mut all = BTreeMap::new();
    let mut add = |name: String, value: Value| {
        let value = portable(value);
        all.insert(name, (print(&value.to_string()), Item::Ready(value)));
    };
    for (key, row) in db.jake_rows()? {
        add(format!("row/{key}"), row);
    }
    add("settings".into(), json!(db.jake_settings()?));
    let said = db.jake_said(DateTime::UNIX_EPOCH)?;
    let (mut said, _) = thread(Vec::new(), &said, Vec::new(), false);
    said.retain(|it| it.text.trim() != QUIET);
    for it in said.into_iter().chain(db.jake_said_elsewhere()?) {
        add(
            format!("said/{}", it.id),
            json!({"text": it.text, "at": it.at}),
        );
    }
    for (name, text) in memory::all() {
        add(format!("memory/{name}"), json!(text));
    }
    let known = accounts::all(db)?;
    all.insert(
        "accounts".into(),
        (print(&json!(known).to_string()), Item::Accounts),
    );
    for (task, print) in work::packs() {
        all.insert(
            format!("work/{task}"),
            (print.clone(), Item::Pack(task, print)),
        );
    }
    let files = std::fs::read_dir(chat::folder()).into_iter().flatten();
    for file in files.flatten() {
        let Ok(about) = file.metadata() else { continue };
        let fits = about.is_file() && about.len() < 15 * 1024 * 1024;
        if let Some(name) = file.file_name().to_str().filter(|_| fits) {
            // Files get a name of their own and never change.
            all.insert(
                format!("file/{name}"),
                (about.len().to_string(), Item::File(file.path())),
            );
        }
    }
    Ok(all)
}

impl Item {
    async fn load(self, db: &Arc<Mutex<Database>>) -> Result<Value, String> {
        let gone = "Something of Jake's could not be read.";
        match self {
            Self::Ready(value) => Ok(value),
            Self::File(path) => {
                let bytes = tokio::fs::read(path).await.map_err(|_| gone)?;
                Ok(json!(noyce_core::file_preview::encode_base64(&bytes)))
            }
            Self::Pack(task, print) => {
                let read = tokio::task::spawn_blocking(move || work::read(&task, &print));
                Ok(json!(read.await.ok().flatten().ok_or(gone)?))
            }
            Self::Accounts => accounts::carry(db).await,
        }
    }
}

/// The same text on every machine: without the folder his files are in here.
fn portable(value: Value) -> Value {
    let folder = chat::folder().to_string_lossy().into_owned();
    let (one, other) = (format!("{folder}/"), format!("{folder}\\"));
    swap(value, &|text| {
        text.replace(&one, HERE).replace(&other, HERE)
    })
}

fn at_home(value: Value) -> Value {
    let folder = chat::folder().join("");
    swap(value, &|text| text.replace(HERE, &folder.to_string_lossy()))
}

fn swap(value: Value, with: &impl Fn(&str) -> String) -> Value {
    match value {
        Value::String(text) => with(&text).into(),
        Value::Object(all) => {
            let all = all.into_iter().map(|(key, it)| (key, swap(it, with)));
            Value::Object(all.collect())
        }
        Value::Array(all) => all.into_iter().map(|it| swap(it, with)).collect(),
        other => other,
    }
}

/// Sends what the other machine does not have.
async fn push(
    db: &Arc<Mutex<Database>>,
    peer: &Peer,
    has: &mut Option<BTreeMap<String, String>>,
) -> Result<(), String> {
    let group = state().group.clone();
    let secret = group.secret.as_str();
    let known = |reply: &Value| -> BTreeMap<String, String> {
        serde_json::from_value(reply["has"].clone()).unwrap_or_default()
    };
    if has.is_none() {
        let what = json!({"type": "jake_peer", "op": "has"});
        *has = Some(known(&peer.link.ask(secret, what).await?));
    }
    let there = has.clone().unwrap_or_default();
    let mut mine = store(db, items).await?;
    if state().role != Role::Holder {
        // He left meanwhile, and what is missing now is not gone.
        return Err("Jake is on another computer by now.".to_owned());
    }
    let gone: Vec<&String> = there.keys().filter(|it| !mine.contains_key(*it)).collect();
    let gone = json!(gone);
    mine.retain(|name, it| there.get(name) != Some(&it.0));
    if mine.is_empty() && gone == json!([]) {
        return Ok(());
    }
    // What rows point to is there first. The rows, and what is gone, then come as one: a line
    // that breaks leaves the other machine with all of the old or all of the new.
    let (rows, rest): (Vec<_>, Vec<_>) = mine.into_iter().partition(|it| is_row(&it.0));
    let (mut some, mut size) = (Map::new(), 0);
    for (name, (_, item)) in rest {
        let value = item.load(db).await?;
        size += name.len() + value.to_string().len();
        some.insert(name, value);
        if size >= AT_ONCE {
            size = 0;
            send(peer, &group, std::mem::take(&mut some), None).await?;
        }
    }
    if !some.is_empty() {
        send(peer, &group, std::mem::take(&mut some), None).await?;
    }
    size = 0;
    for (name, (_, item)) in rows {
        let value = item.load(db).await?;
        let more = name.len() + value.to_string().len();
        if size + more > ROWS_AT_ONCE {
            size = 0;
            send(peer, &group, std::mem::take(&mut some), None).await?;
        }
        size += more;
        some.insert(name, value);
    }
    send(peer, &group, some, Some(gone)).await?;
    let what = json!({"type": "jake_peer", "op": "has"});
    *has = Some(known(&peer.link.ask(secret, what).await?));
    Ok(())
}

/// Whether it is kept in the database, where many change at once.
fn is_row(name: &str) -> bool {
    name.starts_with("row/") || name.starts_with("said/") || name == "settings"
}

async fn send(
    peer: &Peer,
    group: &Group,
    items: Map<String, Value>,
    gone: Option<Value>,
) -> Result<(), String> {
    let push = json!({
        "type": "jake_peer", "op": "push", "epoch": group.epoch, "from": group.me,
        "version": env!("CARGO_PKG_VERSION"), "items": items, "gone": gone,
    });
    peer.link.ask(&group.secret, push).await.map(|_| ())
}

/// Takes what the machine he runs on sent.
async fn take(db: &Arc<Mutex<Database>>, request: &Value) -> Result<(), String> {
    if request["version"] != env!("CARGO_PKG_VERSION") {
        return Err(format!(
            "{} has another version of Noyce. Update both.",
            machine_name()
        ));
    }
    let _one = MOVING.lock().await;
    let epoch = request["epoch"].as_u64().unwrap_or(0);
    let first = {
        let mut state = state();
        let older = epoch < state.group.epoch || state.role == Role::Alone;
        if older || state.role != Role::Standby && epoch == state.group.epoch {
            return Err("Jake is on another computer by now.".to_owned());
        }
        state.role = Role::Standby;
        state.on = request["from"].as_str().map(str::to_owned);
        if epoch > state.group.epoch {
            state.group.epoch = epoch;
            save(&state.group)?;
        }
        !state.group.joined && !request["items"]["settings"].is_null()
    };
    let gone: Vec<String> = serde_json::from_value(request["gone"].clone()).unwrap_or_default();
    let mut rows = Vec::new();
    let mut rest = Vec::new();
    for (name, value) in request["items"].as_object().into_iter().flatten() {
        let item = (name.clone(), at_home(value.clone()));
        if is_row(name) { &mut rows } else { &mut rest }.push(item);
    }
    for (name, value) in rest {
        keep(db, &name, value).await?;
    }
    if first {
        // Now what he was here is replaced, and not before.
        chat::leave(db).await;
        store(db, Database::jake_forget_chats).await?;
    }
    take_out(db, gone, rows).await?;
    if first {
        let mut state = state();
        state.group.joined = true;
        state.group.from = None;
        save(&state.group)?;
    }
    crate::changes::notify(&["jake"], Vec::new());
    Ok(())
}

/// Removes what is gone and puts `rows` in.
async fn take_out(
    db: &Arc<Mutex<Database>>,
    gone: Vec<String>,
    rows: Vec<(String, Value)>,
) -> Result<(), String> {
    let (in_rows, others): (Vec<String>, Vec<String>) = gone
        .into_iter()
        .partition(|it| it.starts_with("row/") || it.starts_with("said/"));
    tokio::task::spawn_blocking(move || {
        for name in &others {
            match name.split_once('/') {
                Some(("memory", name)) => memory::remove(name),
                Some(("work", task)) => work::drop_task(task),
                Some(("file", name)) => {
                    if let Some(file) = own_file(name) {
                        let _ = std::fs::remove_file(file);
                    }
                }
                _ => {}
            }
        }
    })
    .await
    .map_err(|error| error.to_string())?;
    store(db, move |db| {
        db.atomically(|db| {
            for name in &in_rows {
                match name.split_once('/') {
                    Some(("row", key)) => db.jake_drop_row(key)?,
                    Some((_, id)) => db.jake_unsay(id)?,
                    None => {}
                }
            }
            for (name, value) in &rows {
                match (name.split_once('/'), value) {
                    (Some(("row", key)), Value::Object(row)) => db.jake_put_row(key, row)?,
                    (Some(("said", id)), value) => {
                        let at = serde_json::from_value(value["at"].clone())?;
                        db.jake_unsay(id)?;
                        db.jake_add_own(id, SAID, value["text"].as_str().unwrap_or_default(), at)?;
                    }
                    (None, value) => {
                        db.jake_set_settings(&serde_json::from_value(value.clone())?)?;
                    }
                    _ => {}
                }
            }
            Ok::<_, Error>(())
        })
    })
    .await
}

/// A file someone sent to Jake, by its plain name.
fn own_file(name: &str) -> Option<PathBuf> {
    let plain = !name.is_empty() && !name.starts_with('.') && !name.contains(['/', '\\', ':']);
    plain.then(|| chat::folder().join(name))
}

async fn keep(db: &Arc<Mutex<Database>>, name: &str, value: Value) -> Result<(), String> {
    match name.split_once('/') {
        None if name == "accounts" => accounts::settle(db, value).await,
        Some(("memory", name)) => {
            let (name, text) = (
                name.to_owned(),
                value.as_str().unwrap_or_default().to_owned(),
            );
            let kept = tokio::task::spawn_blocking(move || {
                memory::change(&name, |_| Ok((Some(text), ())))
            });
            kept.await.map_err(|error| error.to_string())?
        }
        Some(("work", _)) => {
            let pack: work::Pack = serde_json::from_value(value).map_err(|it| it.to_string())?;
            let kept = tokio::task::spawn_blocking(move || work::keep(&pack)).await;
            kept.map_err(|error| error.to_string())?
        }
        Some(("file", name)) => keep_file(name, &value).await.map(|_| ()),
        // From a later version.
        _ => Ok(()),
    }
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
    let group = state().group.clone();
    let op = request["op"].as_str().unwrap_or_default();
    let member = !group.secret.is_empty()
        && request["member"] == proof(&group.secret, &format!("member:{key}"));
    let done = || Ok(json!({"type": "jake_peer"}));
    if op == "join" {
        return Ok(json!({"type": "jake_peer", "joined": wants_in(request, &group, member)?}));
    }
    if !member {
        return Err(format!(
            "{} is not one of Jake's machines any more. Add it again.",
            machine_name()
        ));
    }
    match op {
        "hello" => {
            let nonce = request["nonce"].as_str().unwrap_or_default();
            let proof = proof(&group.secret, &format!("{nonce}:{key}"));
            Ok(json!({"type": "jake_peer", "proof": proof}))
        }
        "has" => {
            let items = store(db, items).await?;
            let has: BTreeMap<String, String> =
                items.into_iter().map(|(name, it)| (name, it.0)).collect();
            Ok(json!({"type": "jake_peer", "has": has}))
        }
        "push" => {
            take(db, request).await?;
            done()
        }
        "yours" => {
            let before = Moment::now();
            let lease = proof(&group.secret, "jake lease");
            let client = link::client()?;
            let api = default_api();
            let answer =
                ask_lease(&client, &api, &lease, "renew", &group.me, "", group.epoch).await;
            let granted = matches!(answer, Answer::Lease(_, true));
            settle(db, answer, before);
            if granted {
                done()
            } else {
                Err("The lease was not free.".to_owned())
            }
        }
        "file" => {
            let name = request["name"].as_str().unwrap_or_default();
            let file = keep_file(name, &request["data"]).await?;
            Ok(json!({"type": "jake_peer", "path": file}))
        }
        "ask" if here() => {
            let origin = match request["phone"].as_bool() {
                Some(false) => CommandOrigin::Local,
                _ => CommandOrigin::Remote,
            };
            let reply = Box::pin(super::control::command(db, &request["request"], origin)).await;
            Ok(json!({"type": "jake_peer", "reply": portable(reply)}))
        }
        "step" => {
            let said = super::guest::asked(db, &super::engine::host(), request).await;
            Ok(json!({"type": "jake_peer", "said": said}))
        }
        "ask" => Err("Jake is on his way to another computer. Try again in a moment.".to_owned()),
        _ => Err(NEW.to_owned()),
    }
}

/// What a Noyce says to something it has not learned yet.
const NEW: &str = "Jake does not know that request.";

/// This machine's id in his list. Empty when there is no other one.
pub(super) fn own_id() -> String {
    state().group.me.clone()
}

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
            let group = state().group.clone();
            if machine.id == group.me {
                // He moved to where the step is.
                return Ok(super::guest::asked(&db, &super::engine::host(), &request).await);
            }
            let peer = peer(&machine);
            if let Some((until, why)) = peer.away().clone()
                && until > Instant::now()
            {
                return Err(why);
            }
            said(&machine.name, peer.link.ask(&group.secret, request).await)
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

/// Another machine wants this one for Jake too: the person has to say yes here. `None` once
/// they said no.
fn wants_in(request: &Value, group: &Group, member: bool) -> Result<Option<bool>, String> {
    if member {
        return Ok(Some(true));
    }
    if !group.secret.is_empty() {
        return Err(format!(
            "{} already shares Jake with other computers. Take it off that list first.",
            machine_name()
        ));
    }
    let word = |key: &str| request[key].as_str().unwrap_or_default().to_owned();
    let (id, name, secret) = (word("id"), word("name"), word("secret"));
    if !crate::account_devices::is_hex(&id, 32) || secret.len() != 64 {
        return Err("Jake does not know that request.".to_owned());
    }
    let name: String = name
        .chars()
        .filter(|it| !it.is_control())
        .take(60)
        .collect();
    let machine = JakeMachine { id, name };
    let mut state = state();
    if state.refused.take_if(|it| *it == secret).is_some() {
        return Ok(None);
    }
    let known = |it: &Asks| it.machine == machine && it.secret == secret;
    if !state.asks.as_ref().is_some_and(known) {
        let code = link::new_secret()?[..8].to_owned();
        state.asks = Some(Asks {
            machine,
            secret,
            code,
        });
        drop(state);
        crate::changes::notify(&["jake"], Vec::new());
    }
    Ok(Some(false))
}

/// Asks machines the person added whether they have been let in there.
fn invite(db: &Arc<Mutex<Database>>) {
    let group = state().group.clone();
    for machine in group.waiting.clone() {
        let (db, group) = (db.clone(), group.clone());
        tokio::spawn(async move {
            let peer = peer(&machine);
            let Ok(_one) = peer.has.try_lock() else {
                return;
            };
            if peer.away().as_ref().is_some_and(|it| it.0 > Instant::now()) {
                return;
            }
            let join = json!({
                "type": "jake_peer", "op": "join", "id": group.me, "name": machine_name(),
                "secret": group.secret,
            });
            let joined = match peer.link.invite(&group.secret, join).await {
                Ok(reply) => reply["joined"].as_bool(),
                Err(error) => {
                    *peer.away() = Some((Instant::now() + ASKED_IN_AGAIN, error));
                    return;
                }
            };
            *peer.away() = None;
            match joined {
                Some(true) => {}
                Some(false) => return,
                None => {
                    let mut state = state();
                    state.group.waiting.retain(|it| it.id != machine.id);
                    if let Err(error) = save(&state.group) {
                        tracing::warn!("{error}");
                    }
                    drop(state);
                    crate::changes::notify(&["jake"], Vec::new());
                    return;
                }
            }
            if let Err(error) = add_to_list(&db, machine).await {
                tracing::warn!("a machine could not be added for Jake: {error}");
            }
        });
    }
}

/// Tells machines that were off when they were taken off the list.
fn tell_gone(settings: &JakeSettings) {
    let group = state().group.clone();
    for machine in group.gone.clone() {
        let (group, settings) = (group.clone(), settings.clone());
        tokio::spawn(async move {
            let peer = peer(&machine);
            let Ok(_one) = peer.has.try_lock() else {
                return;
            };
            if peer.away().as_ref().is_some_and(|it| it.0 > Instant::now()) {
                return;
            }
            let only = Map::from_iter([("settings".to_owned(), json!(settings))]);
            if let Err(why) = send(&peer, &group, only, None).await {
                *peer.away() = Some((Instant::now() + LEFT_ALONE, why));
                return;
            }
            *peer.away() = None;
            peer.link.forget();
            let mut state = state();
            state.group.gone.retain(|it| it.id != machine.id);
            if let Err(error) = save(&state.group) {
                tracing::warn!("{error}");
            }
        });
    }
}

async fn add_to_list(db: &Arc<Mutex<Database>>, machine: JakeMachine) -> Result<(), String> {
    let id = machine.id.clone();
    store(db, move |db| {
        let mut settings = db.jake_settings()?;
        if settings.machines.iter().all(|it| it.id != machine.id) {
            settings.machines.push(machine);
        }
        db.jake_set_settings(&settings)
    })
    .await?;
    let mut state = state();
    state.group.waiting.retain(|it| it.id != id);
    state.group.joined = true;
    save(&state.group)?;
    drop(state);
    crate::changes::notify(&["jake"], Vec::new());
    Ok(())
}

/// What the settings show of the machines.
pub(super) fn shown(settings: &JakeSettings) -> Value {
    let state = state();
    let only = settings.machines.len() < 2 && state.group.waiting.is_empty();
    if state.role == Role::Alone || state.group.joined && only {
        let asks = state.asks.as_ref();
        let asks =
            asks.map(|it| json!({"id": it.machine.id, "name": it.machine.name, "code": it.code}));
        return json!({"asks": asks, "trouble": state.trouble});
    }
    let on = match state.role {
        Role::Alone => None,
        Role::Standby => state.on.clone(),
        Role::Arriving | Role::Holder => Some(state.group.me.clone()),
    };
    let one = |it: &JakeMachine| {
        let why = match state.role {
            Role::Holder => peer(it).away().as_ref().map(|it| it.1.clone()),
            _ => None,
        };
        json!({"id": it.id, "name": it.name, "away": why})
    };
    let list: Vec<Value> = match &state.group.from {
        // Nothing of the other one has arrived yet.
        Some(from) => {
            let me = JakeMachine {
                id: state.group.me.clone(),
                name: machine_name(),
            };
            vec![one(from), one(&me)]
        }
        None => settings.machines.iter().map(one).collect(),
    };
    let waiting: Vec<Value> = state.group.waiting.iter().map(one).collect();
    json!({
        "me": state.group.me,
        "on": on,
        "arriving": state.role == Role::Arriving,
        "joining": state.group.from.is_some(),
        "list": list,
        "waiting": waiting,
        "trouble": state.trouble,
    })
}

/// Passes a request on to the machine he runs on. `None` when he runs here.
pub(super) async fn elsewhere(
    db: &Arc<Mutex<Database>>,
    request: &Value,
    phone: bool,
) -> Option<Result<Value, String>> {
    if here() {
        return None;
    }
    let machines = store(db, |db| Ok(db.jake_settings()?.machines)).await;
    let (group, on, trouble) = {
        let state = state();
        let on = state.on.clone().filter(|it| *it != state.group.me);
        (state.group.clone(), on, state.trouble.clone())
    };
    let secret = group.secret;
    let known = machines.unwrap_or_default().into_iter().chain(group.from);
    let on = on.and_then(|on| known.into_iter().find(|it| it.id == on));
    let Some(on) = on else {
        return Some(Err(trouble.unwrap_or_else(|| {
            "Jake is moving to another computer. That takes about two minutes.".to_owned()
        })));
    };
    let peer = peer(&on);
    if let Some((until, why)) = peer.away().clone()
        && until > Instant::now()
    {
        return Some(Err(why));
    }
    let reply = pass_on(&on, &secret, request, phone).await;
    let away = reply.as_ref().err();
    *peer.away() = away.map(|why| (Instant::now() + ASKED_AGAIN, why.clone()));
    Some(reply)
}

async fn pass_on(
    on: &JakeMachine,
    secret: &str,
    request: &Value,
    phone: bool,
) -> Result<Value, String> {
    let link = &peer(on).link;
    let mut request = request.clone();
    // What was attached here goes first.
    let text = request["text"].as_str().unwrap_or_default().to_owned();
    for path in noyce_core::file_preview::attached_files(&text) {
        let path = PathBuf::from(path);
        let name = path.file_name().and_then(|it| it.to_str());
        let Some(name) = name.filter(|_| path.parent() == Some(&*chat::folder())) else {
            continue;
        };
        let bytes = tokio::fs::read(&path).await;
        let bytes = bytes.map_err(|_| "That file is not there any more.".to_owned())?;
        let data = noyce_core::file_preview::encode_base64(&bytes);
        let file = json!({"type": "jake_peer", "op": "file", "name": name, "data": data});
        link.ask(secret, file).await?;
    }
    request["text"] = portable(request["text"].take());
    let ask = json!({"type": "jake_peer", "op": "ask", "request": request, "phone": phone});
    let mut reply = link.ask(secret, ask).await?;
    Ok(at_home(reply["reply"].take()))
}

/// Which computers of the account Jake could also run on.
pub(super) async fn choices(db: &Arc<Mutex<Database>>) -> Result<Value, String> {
    let client = link::client()?;
    let auth = link::auth(&client).await?;
    let me = me(&auth.user_id).await?;
    let query = format!(
        "spawnt_desktops?user_id=eq.{}&select=id,name,remote_enabled,accepting,last_seen_at",
        auth.user_id
    );
    let all = link::directory(&client, &auth, &query).await?;
    let known = store(db, |db| Ok(db.jake_settings()?.machines)).await?;
    let waiting = state().group.waiting.clone();
    let lately = Utc::now() - chrono::Duration::minutes(3);
    let one = |it: &Value| {
        let id = it["id"].as_str()?;
        let taken = known.iter().chain(&waiting).any(|it| it.id == id);
        if id == me || taken {
            return None;
        }
        let seen: Option<DateTime<Utc>> = serde_json::from_value(it["last_seen_at"].clone()).ok();
        let on = it["remote_enabled"] == true && it["accepting"] != false;
        Some(json!({
            "id": id, "name": it["name"], "remote": on,
            "online": seen.is_some_and(|it| it > lately),
        }))
    };
    let found: Vec<Value> = all.iter().filter_map(one).collect();
    let remote = all
        .iter()
        .any(|it| it["id"] == *me && it["remote_enabled"] == true);
    Ok(json!({"type": "jake", "computers": found, "remote": remote}))
}

/// This machine in the account's list.
async fn me(owner: &str) -> Result<String, String> {
    crate::account_devices::AccountDevices::default()
        .snapshot_desktop_id(owner)
        .await
        .map_err(|_| "Noyce could not read this computer's id.".to_owned())
}

/// The person adds a computer. It has to be let in there too.
pub(super) async fn add(db: &Arc<Mutex<Database>>, name: &str) -> Result<(), String> {
    let found = choices(db).await?;
    if found["remote"] != true {
        return Err(
            "Turn on Remote on this computer first: that is how Jake's machines talk.".to_owned(),
        );
    }
    let all = found["computers"].as_array().cloned().unwrap_or_default();
    let mut all = all.into_iter().filter_map(|it| {
        let remote = it["remote"] == true;
        Some((serde_json::from_value::<JakeMachine>(it).ok()?, remote))
    });
    let (machine, remote) = all
        .find(|(it, _)| it.is(name))
        .ok_or_else(|| format!("There is no other computer called {name} on your account."))?;
    if !remote {
        return Err(format!("Turn on Remote on {} first.", machine.name));
    }
    let client = link::client()?;
    let auth = link::auth(&client).await?;
    let me = me(&auth.user_id).await?;
    if state().role == Role::Alone {
        let group = Group {
            secret: link::new_secret()?,
            me: me.clone(),
            joined: true,
            ..Group::default()
        };
        save(&group)?;
        let this = JakeMachine {
            id: me,
            name: machine_name(),
        };
        store(db, move |db| {
            let mut settings = db.jake_settings()?;
            settings.machines = vec![this];
            db.jake_set_settings(&settings)
        })
        .await?;
        let mut state = state();
        state.group = group;
        // Nobody else knows the lease yet.
        state.role = Role::Holder;
        state.renewed = Moment::now();
    }
    *peer(&machine).away() = None;
    let mut state = state();
    state.group.gone.retain(|it| it.id != machine.id);
    state.group.waiting.push(machine);
    save(&state.group)
}

/// The person lets this computer be one of Jake's, or not. What he knew here is kept in a file.
/// `code` says which one they saw.
pub(super) async fn allow(db: &Arc<Mutex<Database>>, code: &str, yes: bool) -> Result<(), String> {
    let asks = {
        let mut state = state();
        let asks = state.asks.take_if(|it| it.code == code);
        let asks = asks.ok_or("That computer does not ask any more. Look again.")?;
        if !yes {
            state.refused = Some(asks.secret);
            return Ok(());
        }
        asks
    };
    let before = store(db, |db| {
        let items = items(db)?.into_iter();
        let ready = items.filter_map(|(name, (_, it))| match it {
            Item::Ready(value) => Some((name, at_home(value))),
            _ => None,
        });
        Ok(Value::Object(ready.collect()))
    })
    .await?;
    let stamp = Utc::now().format("%Y%m%d-%H%M%S");
    let kept = noyce_platform::noyce_home().join(format!("jake-before-{stamp}.json"));
    noyce_platform::write_private_file(&kept, before.to_string().as_bytes())
        .map_err(|_| "Noyce could not keep what Jake knew here.".to_owned())?;
    let client = link::client()?;
    let auth = link::auth(&client).await?;
    let group = Group {
        secret: asks.secret,
        me: me(&auth.user_id).await?,
        from: Some(asks.machine.clone()),
        ..Group::default()
    };
    save(&group)?;
    let mut state = state();
    state.group = group;
    state.on = Some(asks.machine.id);
    state.role = Role::Standby;
    Ok(())
}

/// Whether `name` is this machine while he is on another one.
pub(super) async fn waits_here(db: &Arc<Mutex<Database>>, name: &str) -> bool {
    let me = {
        let state = state();
        if state.role != Role::Standby {
            return false;
        }
        state.group.me.clone()
    };
    let known = store(db, |db| Ok(db.jake_settings()?.machines)).await;
    let is = |it: &JakeMachine| it.id == me && it.is(name);
    name == me || known.unwrap_or_default().iter().any(is)
}

/// Takes this machine off the list from here, also when no other one answers.
pub(super) async fn quit(db: &Arc<Mutex<Database>>) -> Result<(), String> {
    let me = state().group.me.clone();
    let tell = json!({"type": "jake", "op": "remove_computer", "computer": me, "told": true});
    if let Some(Err(error)) = elsewhere(db, &tell, false).await {
        tracing::debug!("the machine Jake is on was not told: {error}");
    }
    store(db, move |db| {
        let mut settings = db.jake_settings()?;
        settings.machines.retain(|it| it.id != me);
        db.jake_set_settings(&settings)
    })
    .await?;
    leave(db).await;
    Ok(())
}

/// Takes a computer off the list, and tells it unless it asked for that itself.
pub(super) async fn remove(db: &Arc<Mutex<Database>>, id: &str, told: bool) -> Result<(), String> {
    let waiting = {
        let mut state = state();
        let before = state.group.waiting.len();
        state.group.waiting.retain(|it| !it.is(id));
        save_if(before != state.group.waiting.len(), &state.group)?
    };
    let (id, me) = (id.to_owned(), state().group.me.clone());
    let (machine, settings) = store(db, move |db| {
        let mut settings = db.jake_settings()?;
        let machine = settings.machines.iter().find(|it| it.is(&id)).cloned();
        settings
            .machines
            .retain(|it| Some(&it.id) != machine.as_ref().map(|it| &it.id));
        if machine.as_ref().is_some_and(|it| it.id != me) {
            db.jake_set_settings(&settings)?;
        }
        Ok((machine, settings))
    })
    .await?;
    let Some(machine) = machine else {
        return waiting
            .then_some(())
            .ok_or_else(|| "That computer is not on the list.".to_owned());
    };
    if machine.id == state().group.me {
        return leave_to(db, settings).await;
    }
    if !told {
        *peer(&machine).away() = None;
        let mut state = state();
        state.group.gone.push(machine);
        state.group.gone_since = Some(Utc::now());
        save(&state.group)?;
    }
    Ok(())
}

/// Leaves this machine, where he is now, once another one has all of it.
async fn leave_to(db: &Arc<Mutex<Database>>, settings: JakeSettings) -> Result<(), String> {
    let peers: Vec<_> = settings.machines.iter().map(peer).collect();
    let mut open = Vec::new();
    for peer in &peers {
        open.push((peer, peer.has.lock().await));
    }
    // Nothing begins here from now on.
    state().leaving = true;
    let done = async {
        save_work(db).await?;
        let mut why = "There is no other computer.".to_owned();
        let mut heard = false;
        for (peer, has) in &mut open {
            **has = None;
            let sent = async {
                push(db, peer, has).await?;
                let group = state().group.clone();
                let list = Map::from_iter([("settings".to_owned(), json!(settings))]);
                send(peer, &group, list, None).await
            };
            match sent.await {
                Ok(()) => heard = true,
                Err(error) => why = error,
            }
        }
        if !heard {
            return Err(format!(
                "He would forget what only this computer knows, because no other one could take it. {why}"
            ));
        }
        store(db, move |db| db.jake_set_settings(&settings)).await
    }
    .await;
    if let Err(error) = done {
        state().leaving = false;
        return Err(error);
    }
    let group = state().group.clone();
    let key = proof(&group.secret, "jake lease");
    let api = default_api();
    ask_lease(
        &link::client()?,
        &api,
        &key,
        "release",
        &group.me,
        "",
        group.epoch,
    )
    .await;
    leave(db).await;
    Ok(())
}

fn save_if(changed: bool, group: &Group) -> Result<bool, String> {
    if changed {
        save(group)?;
    }
    Ok(changed)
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
    fn a_changed_clock_gives_nobody_more_time() {
        let minute = Duration::from_secs(60);
        let (now, ago) = (Utc::now(), Instant::now().checked_sub(minute));
        let at = |seconds: i64| Moment {
            at: now - chrono::Duration::seconds(seconds),
            since: ago,
        };
        let passed = |it: DateTime<Utc>| (now - it).num_seconds();
        // The clock was set back: a minute has passed all the same.
        assert_eq!(passed(at(5).seen_from(now)), 60);
        // It slept: what runs him counts that, what waits for its turn does not.
        assert_eq!(passed(at(500).seen_from(now)), 500);
        assert_eq!(passed(at(500).waited_since(now)), 60);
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

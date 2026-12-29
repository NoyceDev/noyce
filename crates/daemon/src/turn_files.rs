//! The files of a chat's folder before and after each turn, so that a person can see what one
//! turn changed and bring files back to how they were before it.
//!
//! For prompts Noyce sends, the first picture (`file_picture.rs`) gets a bounded head start.
//! If the agent may have changed a file before the first picture was complete, the
//! turn has none and says so. Every agent whose messages Noyce reads is covered alike, also when
//! the prompt was typed in its terminal. What a picture shows is the folder: it cannot tell who
//! changed a file in it.

use crate::file_picture::{self as pictures, Picture, Place, Problem};
use crate::{ControlLock, reads};
use chrono::{DateTime, Utc};
use noyce_store::{Database, TurnFiles};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex as StdMutex, PoisonError};
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

type Db = Arc<Mutex<Database>>;

const LOOK_EVERY: Duration = Duration::from_secs(1);
/// Seconds between looks while no turn is open and nothing changed.
const REST: u8 = 5;
/// Looks in a row an agent has to be quiet before its turn counts as over.
const QUIET_LOOKS: u8 = 2;
/// A turn whose prompt never shows up in the agent's own history ends after this long.
const NO_PROMPT: chrono::Duration = chrono::Duration::minutes(10);
/// Pictures are kept this long, and only of the newest turns of a chat.
pub(crate) const KEEP_DAYS: i64 = 30;
pub(crate) const KEEP_TURNS: u32 = 100;
/// A message this new may be the one an agent found at work is answering.
const JUST_NOW: chrono::Duration = chrono::Duration::minutes(1);
const CLEAN_EVERY: Duration = Duration::from_secs(60 * 60);

const TOO_LATE: &str = "The agent may already have changed files when Noyce began to store them, so this turn has no picture.";
const AWAY: &str = "Noyce was not running when this turn ended, so its changes were not kept.";

/// Held while a chat's turn begins or ends.
static CHATS: ControlLock = ControlLock::new();

/// What the last looks saw.
#[derive(Default)]
struct Seen {
    /// Chats at work at the last look; `None` before the first.
    working: Option<HashSet<String>>,
    /// Turns whose agent was seen at work.
    worked: HashSet<String>,
    /// Looks in a row without work, for turns that are not over.
    quiet: HashMap<String, u8>,
    cleaned: Option<Instant>,
}

static SEEN: LazyLock<StdMutex<Seen>> = LazyLock::new(StdMutex::default);

fn seen() -> std::sync::MutexGuard<'static, Seen> {
    SEEN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The ref a turn's picture is kept under.
pub(crate) fn reference(turn: &str, when: &str) -> String {
    format!("{}{turn}/{when}", pictures::REFS)
}

/// The turn a ref belongs to, and when it began: its id is that time.
fn turn_of(reference: &str) -> Option<(&str, DateTime<Utc>)> {
    let id = reference.strip_prefix(pictures::REFS)?.split('/').next()?;
    let nanos = i64::from_str_radix(id, 16).ok()?;
    Some((id, DateTime::from_timestamp_nanos(nanos)))
}

pub(crate) async fn save(db: &Db, turn: &TurnFiles) {
    let turn = turn.clone();
    let _ = crate::automation::store(db, move |db| db.save_turn_files(&turn)).await;
}

/// Whether the person lets Noyce keep the files of each turn (Settings, General).
pub(crate) async fn enabled(db: &Db) -> bool {
    let read = reads::read(db, Database::get_feature_toggles).await;
    matches!(read, Some(Ok(on)) if on.turn_pictures_enabled)
}

/// Begins a turn before sending its prompt, waiting at most five seconds for its baseline.
pub(crate) async fn begin(db: &Db, chat: &str) {
    // On timeout the task finishes in the background; the early-write check still applies.
    if let Some(task) = spawn_begin(db, chat, false)
        && let Ok(Err(error)) = tokio::time::timeout(Duration::from_secs(5), task).await
    {
        tracing::warn!(%error, "turn baseline task stopped");
    }
}

fn spawn_begin(db: &Db, chat: &str, seen_at_work: bool) -> Option<tokio::task::JoinHandle<()>> {
    // A chat on an SSH machine is a terminal there: Noyce has no messages or turns of it.
    if crate::ssh_host::scoped().is_some() {
        return None;
    }
    let (db, chat, at) = (Arc::clone(db), chat.to_owned(), Utc::now());
    Some(tokio::spawn(async move {
        begin_at(&db, &chat, at, seen_at_work).await;
    }))
}

/// `seen_at_work`: Noyce sent no prompt, the agent was found working.
async fn begin_at(db: &Db, chat: &str, started_at: DateTime<Utc>, seen_at_work: bool) {
    if !enabled(db).await {
        return;
    }
    let Ok(folder) = crate::working_folder::find(db, chat).await else {
        return;
    };
    let _turn = CHATS.for_conversation(db, chat).await;
    let place = pictures::place(&folder).await;
    if place == Err(Problem::NotGit) {
        return;
    }
    let id = chat.to_owned();
    let read = reads::read(db, move |db| {
        let root = db.conversation_id(&id)?;
        let before = db.chat_turn_files(&root)?.pop();
        // A prompt typed in the agent's terminal may be stored before Noyce sees the agent work.
        let stored = db.newest_user_event(&root)?.filter(|(_, event, at)| {
            seen_at_work
                && started_at - *at < JUST_NOW
                && before.as_ref().and_then(|turn| turn.event_id.as_ref()) != Some(event)
        });
        let after = match stored {
            Some((seq, ..)) => seq - 1,
            None => db.newest_chat_seq()?,
        };
        Ok::<_, noyce_store::Error>((root, before, after))
    });
    let Some(Ok((root, before, after_seq))) = read.await else {
        return;
    };
    let before = before.filter(|last| last.ended_at.is_none());
    // The prompt Noyce sent began this turn while the look at the chats waited here.
    if seen_at_work && before.is_some() {
        return;
    }
    let mut turn = TurnFiles {
        id: format!("{:x}", crate::unique_id::unique_nanos()),
        conversation_id: root,
        event_id: None,
        after_seq,
        folder: folder.to_string_lossy().into_owned(),
        top: folder.to_string_lossy().into_owned(),
        git_dir: String::new(),
        started_at,
        ended_at: None,
        before: None,
        before_at: None,
        after: None,
        note: None,
        head: String::new(),
        branch: String::new(),
        shared: false,
        files: 0,
        added: 0,
        removed: 0,
    };
    let picture = match &place {
        Ok(place) => {
            turn.top = place.top.to_string_lossy().into_owned();
            turn.git_dir = place.common.to_string_lossy().into_owned();
            save(db, &turn).await;
            pictures::take(place, &reference(&turn.id, "before")).await
        }
        Err(problem) => Err(problem.clone()),
    };
    match &picture {
        Ok(picture) => {
            turn.before = Some(picture.id.clone());
            turn.before_at = Some(Utc::now());
            turn.head.clone_from(&picture.head);
            turn.branch.clone_from(&picture.branch);
        }
        Err(problem) => turn.note = Some(not_kept(problem)),
    }
    save(db, &turn).await;
    // The person wrote again before the last turn was seen to end: it ended here.
    if let Some(last) = before {
        let same_place = last.top == turn.top;
        let picture = picture.ok().filter(|_| same_place);
        end(db, last, Some(started_at), picture).await;
    }
}

fn not_kept(problem: &Problem) -> String {
    format!("The files of this turn were not kept. {problem}")
}

/// Ends `turn`: takes the second picture, or uses one just taken, and counts what changed.
async fn end(db: &Db, mut turn: TurnFiles, at: Option<DateTime<Utc>>, picture: Option<Picture>) {
    turn.ended_at = Some(at.unwrap_or_else(Utc::now));
    let asked = turn.clone();
    let read = reads::read(db, move |db| {
        let event = db.first_user_event_after(&asked.conversation_id, asked.after_seq)?;
        let early = match asked.before_at {
            Some(ready) => {
                db.may_have_changed_files(&asked.conversation_id, asked.started_at, ready)?
            }
            None => false,
        };
        let last = db
            .chat_turn_files(&asked.conversation_id)?
            .into_iter()
            .rfind(|turn| turn.id != asked.id && turn.started_at <= asked.started_at);
        Ok::<_, noyce_store::Error>((event, early, db.turn_was_shared(&asked)?, last))
    });
    let Some(Ok((event, early, shared, last))) = read.await else {
        return;
    };
    turn.event_id = event.map(|(_, event, _)| event);
    turn.shared = shared;
    if early && turn.note.is_none() {
        turn.before = None;
        turn.note = Some(TOO_LATE.into());
    }
    if turn.event_id.is_none() {
        // No message, so no turn of its own: the next clean-up takes its picture.
        turn.conversation_id = String::new();
        save(db, &turn).await;
        // The agent went on by itself (a job it had left running came back): that is still the
        // turn before, which now ends here. Otherwise the prompt never reached it.
        let went_on = seen().worked.contains(&turn.id);
        let Some(last) = last.filter(|last| {
            went_on
                // Not the files a person put back since.
                && last.event_id.is_some()
                && last.before.is_some()
                && last.note.is_none()
                && last.top == turn.top
        }) else {
            return;
        };
        turn = TurnFiles {
            ended_at: turn.ended_at,
            shared: last.shared || turn.shared,
            ..last
        };
    }
    if turn.note.is_none()
        && let Err(problem) = compare(db, &mut turn, picture).await
    {
        turn.after = None;
        turn.note = Some(problem);
    }
    save(db, &turn).await;
    let chat = turn.conversation_id;
    let ids = reads::read(db, move |db| db.conversation_member_ids(&chat)).await;
    if let Some(Ok(ids)) = ids {
        crate::changes::notify_messages(ids);
    }
}

/// Moves `turn` to the worktree `place` its agent made and went on in, so that it shows what
/// changed there. Not when it changed files where it began: the way back to those stays.
async fn follow(turn: &mut TurnFiles, folder: &Path, place: &Place) -> bool {
    let moved = async {
        let began = place_of(turn).await?;
        let before = turn.before.clone().unwrap_or_default();
        let left = pictures::now(&began).await?;
        if !pictures::differences(&began, &before, &left.id)
            .await?
            .is_empty()
        {
            return Ok(None);
        }
        pictures::made_since(place, turn.started_at, &reference(&turn.id, "before")).await
    };
    let picture = match moved.await {
        Ok(Some(picture)) => picture,
        Ok(None) => return false,
        Err(problem) => {
            let problem: Problem = problem;
            tracing::warn!("a turn could not follow its agent to a worktree: {problem}");
            return false;
        }
    };
    turn.folder = folder.to_string_lossy().into_owned();
    turn.top = place.top.to_string_lossy().into_owned();
    turn.git_dir = place.common.to_string_lossy().into_owned();
    turn.before = Some(picture.id);
    turn.head = picture.head;
    turn.branch = picture.branch;
    true
}

async fn compare(db: &Db, turn: &mut TurnFiles, picture: Option<Picture>) -> Result<(), String> {
    if turn.before.is_none() {
        return Err(AWAY.into());
    }
    let now = crate::working_folder::find(db, &turn.conversation_id).await;
    if let Ok(now) = now
        && now != Path::new(&turn.folder)
        && let Ok(place) = pictures::place(&now).await
        && place.top != Path::new(&turn.top)
        && !follow(turn, &now, &place).await
    {
        return Err(format!(
            "The agent moved to {} during this turn. Its work is there, but Noyce cannot show what this turn changed.",
            now.display()
        ));
    }
    let before = turn.before.clone().unwrap_or_default();
    let folder = PathBuf::from(&turn.folder);
    let told = |problem: Problem| not_kept(&problem);
    let place = pictures::place(&folder).await.map_err(told)?;
    let after = reference(&turn.id, "after");
    let picture = match picture {
        Some(picture) => pictures::keep(&place.top, &after, &picture.id)
            .await
            .map(|()| picture),
        None => pictures::take(&place, &after).await,
    }
    .map_err(told)?;
    (turn.files, turn.added, turn.removed) = pictures::counts(&place, &before, &picture.id)
        .await
        .map_err(told)?;
    turn.after = Some(picture.id);
    Ok(())
}

/// Watches every chat for turns that begin in an agent's own terminal and turns that end.
pub(crate) async fn serve(db: Db) {
    let mut ticker = tokio::time::interval(LOOK_EVERY);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut news = crate::changes::subscribe();
    let (mut open, mut rested) = (true, 0);
    loop {
        ticker.tick().await;
        let changed = is_news(&mut news);
        if !is_due(open, changed, &mut rested) {
            continue;
        }
        open = look(&db).await;
        clean_if_due(&db).await;
    }
}

/// Whether anything was announced since the last time.
fn is_news(news: &mut tokio::sync::broadcast::Receiver<crate::changes::Change>) -> bool {
    use tokio::sync::broadcast::error::TryRecvError;
    let mut any = false;
    while !matches!(
        news.try_recv(),
        Err(TryRecvError::Empty | TryRecvError::Closed)
    ) {
        any = true;
    }
    any
}

/// A turn begins with something an agent wrote, which is announced. With none open, nothing else
/// has to be asked of the database every second.
const fn is_due(open: bool, changed: bool, rested: &mut u8) -> bool {
    *rested += 1;
    let due = open || changed || *rested >= REST;
    if due {
        *rested = 0;
    }
    due
}

/// Answers whether a turn is open, or may be.
async fn look(db: &Db) -> bool {
    let read = reads::read(db, |db| {
        let mut open = Vec::new();
        for turn in db.open_turn_files()? {
            let prompt = db.first_user_event_after(&turn.conversation_id, turn.after_seq)?;
            open.push((turn, prompt.is_some()));
        }
        Ok::<_, noyce_store::Error>((db.working_chats()?, open))
    });
    let Some(Ok((working, open))) = read.await else {
        return true;
    };
    let mut any = !open.is_empty();
    let (began, over, missed) = judge(&mut seen(), working, open, Utc::now());
    any |= !began.is_empty();
    for chat in began {
        let _ = spawn_begin(db, &chat, true);
    }
    for (mut turn, missed) in over
        .into_iter()
        .map(|turn| (turn, false))
        .chain(missed.into_iter().map(|turn| (turn, true)))
    {
        let db = Arc::clone(db);
        tokio::spawn(async move {
            let _turn = CHATS.for_conversation(&db, &turn.conversation_id).await;
            // It may have ended while this waited, with the person's next message.
            let id = turn.id.clone();
            let Some(Ok(Some(now))) = reads::read(&db, move |db| db.turn_files(&id)).await else {
                return;
            };
            if now.ended_at.is_some() {
                return;
            }
            turn = now;
            if missed && turn.note.is_none() {
                turn.note = Some(AWAY.into());
            }
            end(&db, turn, None, None).await;
        });
    }
    any
}

/// From one look at the chats at work and the turns that go on (each with whether its message is
/// stored): chats that began to work without a turn, turns that are over, and turns that ended
/// while Noyce was not running.
fn judge(
    seen: &mut Seen,
    working: Vec<String>,
    open: Vec<(TurnFiles, bool)>,
    now: DateTime<Utc>,
) -> (Vec<String>, Vec<TurnFiles>, Vec<TurnFiles>) {
    let working: HashSet<String> = working.into_iter().collect();
    let first = seen.working.is_none();
    let known = seen.working.replace(working.clone()).unwrap_or_default();
    let has_turn: HashSet<&String> = open.iter().map(|(turn, _)| &turn.conversation_id).collect();
    let began = working
        .iter()
        // Work already going on when Noyce starts has no beginning to take a picture of.
        .filter(|chat| !first && !known.contains(*chat) && !has_turn.contains(chat))
        .cloned()
        .collect();
    let goes_on: HashSet<&String> = open.iter().map(|(turn, _)| &turn.id).collect();
    seen.worked.retain(|id| goes_on.contains(id));
    seen.quiet.retain(|id, _| goes_on.contains(id));
    let (mut over, mut missed) = (Vec::new(), Vec::new());
    for (turn, prompt) in open {
        if working.contains(&turn.conversation_id) {
            seen.worked.insert(turn.id.clone());
            seen.quiet.remove(&turn.id);
            continue;
        }
        if first {
            missed.push(turn);
            continue;
        }
        if !prompt && !seen.worked.contains(&turn.id) && now - turn.started_at < NO_PROMPT {
            continue;
        }
        let looks = seen.quiet.entry(turn.id.clone()).or_default();
        // Once in a while: the next looks still see it while its second picture is taken.
        *looks = (*looks + 1) % 60;
        if *looks == QUIET_LOOKS {
            over.push(turn);
        }
    }
    (began, over, missed)
}

async fn clean_if_due(db: &Db) {
    {
        let mut seen = seen();
        if seen.cleaned.is_some_and(|at| at.elapsed() < CLEAN_EVERY) {
            return;
        }
        seen.cleaned = Some(Instant::now());
    }
    clean(db).await;
}

/// Removes pictures past their time from the repositories, then forgets them; all of them once
/// the person turned pictures off. Gives how many turns it forgot: 1000 or so at once.
pub(crate) async fn clean(db: &Db) -> usize {
    let expired = reads::read(db, |db| {
        if db.get_feature_toggles()?.turn_pictures_enabled {
            let cutoff = Utc::now() - chrono::Duration::days(KEEP_DAYS);
            return db.expired_turn_files(cutoff, KEEP_TURNS, 1000);
        }
        let mut all = db.open_turn_files()?;
        all.extend(db.expired_turn_files(Utc::now(), 0, 1000)?);
        Ok(all)
    });
    let Some(Ok(expired)) = expired.await else {
        return 0;
    };
    let mut forgotten = 0;
    let mut repositories: HashMap<String, Vec<String>> = HashMap::new();
    for turn in expired {
        repositories.entry(turn.git_dir).or_default().push(turn.id);
    }
    for (repository, turns) in repositories {
        let mut references: Vec<String> = turns
            .iter()
            .flat_map(|turn| [reference(turn, "before"), reference(turn, "after")])
            .collect();
        references.extend(leftovers(db, &repository).await);
        // A stopped WSL distribution: next time.
        if repository.is_empty()
            || pictures::drop_refs(Path::new(&repository), &references)
                .await
                .is_ok()
        {
            let count = turns.len();
            let gone = crate::automation::store(db, move |db| db.delete_turn_files(&turns)).await;
            forgotten += gone.map_or(0, |()| count);
        }
    }
    forgotten
}

/// Refs past their time whose turns this database does not know: it is an older copy or a new
/// one, or they are of another Noyce. A younger one stays, as that Noyce may still use it.
async fn leftovers(db: &Db, repository: &str) -> Vec<String> {
    if repository.is_empty() {
        return Vec::new();
    }
    let cutoff = Utc::now() - chrono::Duration::days(KEEP_DAYS);
    let mut old = pictures::refs(Path::new(repository))
        .await
        .unwrap_or_default();
    old.retain(|name| turn_of(name).is_some_and(|(_, at)| at < cutoff));
    if old.is_empty() {
        return old;
    }
    let unknown = reads::read(db, move |db| {
        let mut unknown = Vec::new();
        for name in old {
            if let Some((id, _)) = turn_of(&name)
                && db.turn_files(id)?.is_none()
            {
                unknown.push(name);
            }
        }
        Ok::<_, noyce_store::Error>(unknown)
    });
    unknown.await.and_then(Result::ok).unwrap_or_default()
}

/// The checkout a stored turn is of.
pub(crate) async fn place_of(turn: &TurnFiles) -> Result<Place, Problem> {
    pictures::place(Path::new(&turn.folder)).await
}

#[cfg(test)]
#[path = "turn_files_tests.rs"]
pub(crate) mod tests;

//! Showing a running chat's new messages quickly.
//!
//! The regular reconcile pass sweeps every agent log tree and backs off to a minute when quiet,
//! and a WSL share sends no change notifications, so on its own a reply could wait for the next
//! sweep. Here the logs of live chats are followed one by one ([`noyce_ingest::live::LiveTail`]):
//! a size check every 250 ms while a chat is active, an ingest of only that file's new bytes when
//! it grew, and OS change notifications acted on at once. A chat started outside Noyce on a WSL
//! share (no notifications) is found by listing those roots alone, every few seconds
//! ([`GrowthScan`]). Open views are told the moment a chat's new messages are stored, through
//! the change notices (`messages`, see `changes`).

use noyce_ingest::live::{GrowthScan, LiveTail};
use noyce_ingest::watcher::LiveFeed;
use noyce_ingest::{DiscoveredFile, PassReport, list_unwatched_logs, log_file_for};
use noyce_platform::AgentRoot;
use noyce_store::Database;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use tokio::task::JoinHandle;

/// Coalesces a burst of change notifications (an agent writes several lines at once).
const DEBOUNCE: Duration = Duration::from_millis(40);
/// More chats than this in one pass (history read at start-up) are announced as "all chats".
const MAX_NAMED: usize = 256;

/// Whether a chat Noyce started is running: sweeps then stay at their base interval, so a new
/// log (a new chat, or one after `/clear`) is found within one interval even on a WSL share.
static BUSY: AtomicBool = AtomicBool::new(false);

/// Whether sweeps should keep their base interval instead of backing off.
pub(crate) fn holds_sweeps() -> bool {
    BUSY.load(Ordering::Acquire)
}

/// Announces new messages in `sessions` under every id their chats go by (a chat Noyce hosts
/// is shown under its host id, an agent's own chat under the agent's id).
fn announce(db: &Database, sessions: BTreeSet<String>, min_turns: BTreeMap<String, u64>) {
    if sessions.is_empty() {
        return;
    }
    crate::agent_habits::check_sessions_turns(db, &sessions);
    if sessions.len() > MAX_NAMED {
        crate::changes::notify_messages(vec!["*".to_owned()]);
        return;
    }
    let mut turns: BTreeMap<String, Option<u64>> = BTreeMap::new();
    for session in sessions {
        let min_turn = min_turns.get(&session).copied();
        let merge_turn = |entry: &mut Option<u64>| match (*entry, min_turn) {
            (Some(a), Some(b)) => *entry = Some(a.min(b)),
            (None, Some(b)) => *entry = Some(b),
            _ => {}
        };
        if let Ok(members) = db.conversation_member_ids(&session) {
            for member in members {
                merge_turn(turns.entry(member).or_insert(min_turn));
            }
        }
        merge_turn(turns.entry(session).or_insert(min_turn));
    }
    crate::changes::notify_messages_turns(turns.into_iter().collect());
}

/// State shared by the reconcile pass and the live follower.
pub(crate) struct Live {
    tail: Mutex<LiveTail>,
    roots: Mutex<Vec<AgentRoot>>,
    /// Whether some root gets no change notifications (a WSL share seen from Windows).
    unwatched: AtomicBool,
    scan: Mutex<GrowthScan>,
    feed: LiveFeed,
}

impl Live {
    pub(crate) fn new(feed: LiveFeed) -> Arc<Self> {
        Arc::new(Self {
            tail: Mutex::new(LiveTail::new()),
            roots: Mutex::new(Vec::new()),
            unwatched: AtomicBool::new(false),
            scan: Mutex::new(GrowthScan::new()),
            feed,
        })
    }

    /// Says where the agents keep their logs. Until this is known a notice about a log is dropped.
    pub(crate) fn look_in(&self, roots: Vec<AgentRoot>) {
        let unwatched = roots
            .iter()
            .any(|root| root.exists && noyce_platform::wsl::is_wsl_path(&root.path));
        self.unwatched.store(unwatched, Ordering::Release);
        *self.roots.lock().unwrap_or_else(PoisonError::into_inner) = roots;
    }

    /// Logs followed here, which a sweep leaves alone: their new lines are read and announced
    /// within a poll, where a sweep would announce them only when it finishes.
    pub(crate) fn followed(&self) -> HashSet<PathBuf> {
        self.tail().paths()
    }

    fn tail(&self) -> std::sync::MutexGuard<'_, LiveTail> {
        self.tail.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn scan(&self) -> std::sync::MutexGuard<'_, GrowthScan> {
        self.scan.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Lists the roots without change notifications when that is due; logs that are new or
    /// grew there become followed.
    fn scan_unwatched(&self, now: Instant) {
        if !self.unwatched.load(Ordering::Acquire) || !self.scan().due_in(now).is_zero() {
            return;
        }
        let roots = self
            .roots
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let started = Instant::now();
        let listing = list_unwatched_logs(&roots);
        let changed = self.scan().compare(listing, started, Instant::now());
        let mut tail = self.tail();
        for file in changed {
            if !tail.follows(&file.path) {
                tail.touched(file, now);
            }
        }
    }

    /// Takes in what a full sweep found: files that grew become followed, the logs of chats
    /// Noyce runs are pinned, and views of changed chats are told.
    pub(crate) fn after_sweep(
        &self,
        db: &Database,
        report: PassReport,
        hosted: &[noyce_pty::SessionRecord],
    ) {
        let now = Instant::now();
        let pins = if hosted.is_empty() {
            Vec::new()
        } else {
            pinned_logs(db, &report.roots)
        };
        BUSY.store(!hosted.is_empty(), Ordering::Release);
        self.look_in(report.roots);
        let mut tail = self.tail();
        for (file, size, modified) in &report.grown {
            tail.grew(file, *size, *modified, now);
        }
        tail.set_pins(&pins, now);
        // The follower sleeps until woken while it has nothing to check.
        if !tail.is_empty() || self.unwatched.load(Ordering::Acquire) {
            self.feed.wake();
        }
        drop(tail);
        announce(db, report.sessions, report.min_turns);
    }
}

/// Logs of the chats Noyce hosts right now, found by the conversation id their file is named by.
fn pinned_logs(db: &Database, roots: &[AgentRoot]) -> Vec<DiscoveredFile> {
    let mut pins = Vec::new();
    for native in crate::remote::live_hosted_native_ids(db) {
        let Some((_, raw)) = native.split_once(':') else {
            continue;
        };
        for path in db.source_files_naming(raw, 4).unwrap_or_default() {
            if let Some(file) = log_file_for(roots, std::path::Path::new(&path))
                && !pins.contains(&file)
            {
                pins.push(file);
            }
        }
    }
    pins
}

/// Starts the live follower on its own database connection. While nothing is followed and no
/// root lacks change notifications, it sleeps until notified, so an idle machine does no work.
pub(crate) fn spawn(db_path: PathBuf, live: Arc<Live>) -> JoinHandle<()> {
    tokio::spawn(async move {
        let db = match tokio::task::spawn_blocking(move || Database::open_migrated(&db_path)).await
        {
            Ok(Ok(db)) => db,
            Ok(Err(error)) => {
                tracing::error!("live chat follower could not open the database: {error}");
                return;
            }
            Err(_) => return,
        };
        let mut db = Some(db);
        loop {
            let now = Instant::now();
            let tail_wait = live.tail().interval(now, holds_sweeps());
            let scan_wait = live
                .unwatched
                .load(Ordering::Acquire)
                .then(|| live.scan().due_in(now));
            let wait = match (tail_wait, scan_wait) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
            match wait {
                Some(interval) => {
                    tokio::select! {
                        () = live.feed.changed() => tokio::time::sleep(DEBOUNCE).await,
                        () = tokio::time::sleep(interval) => {}
                    }
                }
                None => {
                    live.feed.changed().await;
                    tokio::time::sleep(DEBOUNCE).await;
                }
            }
            let Some(mut current) = db.take() else {
                return;
            };
            let shared = Arc::clone(&live);
            let Ok(returned) = tokio::task::spawn_blocking(move || {
                step(&shared, &mut current, noyce_pty::list_active_sessions);
                current
            })
            .await
            else {
                tracing::error!("live chat follower stopped");
                return;
            };
            db = Some(returned);
        }
    })
}

/// Ties chats read for the first time to the hosts they run in, as a sweep does at its end.
fn bind_new(
    db: &Database,
    read: &BTreeSet<String>,
    hosted: impl Fn() -> Vec<noyce_pty::SessionRecord>,
) {
    let alone = |id: &String| matches!(db.conversation_member_ids(id), Ok(ids) if ids.len() < 2);
    if !read.iter().any(alone) {
        return;
    }
    let hosted = hosted();
    let bound = crate::remote::binding_sessions(db, &[], &hosted)
        .and_then(|sessions| crate::remote::sync_conversation_bindings(db, &sessions, &hosted));
    if let Err(error) = bound {
        tracing::warn!("a new chat could not be tied to its host: {error}");
    }
}

/// One check: notified paths become followed, files that grew are ingested and announced.
fn step(live: &Live, db: &mut Database, hosted: impl Fn() -> Vec<noyce_pty::SessionRecord>) {
    let now = Instant::now();
    live.scan_unwatched(now);
    let notified = live.feed.drain();
    let changed = {
        let mut tail = live.tail();
        if !notified.is_empty() {
            let roots = live.roots.lock().unwrap_or_else(PoisonError::into_inner);
            for path in notified {
                if let Some(file) = log_file_for(&roots, &path) {
                    tail.touched(file, now);
                }
            }
        }
        tail.poll(now, |path| std::fs::metadata(path).ok().map(|m| m.len()))
    };
    if changed.is_empty() {
        return;
    }
    let roots = live
        .roots
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    match noyce_ingest::ingest_paths(db, &roots, &changed) {
        Ok(report) => {
            {
                let mut tail = live.tail();
                for (file, size, modified) in &report.grown {
                    tail.grew(file, *size, *modified, Instant::now());
                }
                for path in &report.unread {
                    tail.retry(path);
                }
            }
            bind_new(db, &report.sessions, hosted);
            announce(db, report.sessions, report.min_turns);
        }
        Err(error) => {
            tracing::warn!("live chat ingest failed: {error}");
            let mut tail = live.tail();
            for file in &changed {
                tail.retry(&file.path);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use noyce_core::AgentId;

    /// On a new computer the first sweep reads all of the old history, which takes minutes. A chat
    /// started meanwhile must not wait for it.
    #[tokio::test]
    async fn a_new_chat_is_read_before_the_first_sweep_ends() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().join("projects");
        let folder = root.join("-work-app");
        std::fs::create_dir_all(&folder).expect("mkdir");
        let watcher = noyce_ingest::watcher::IngestWatcher::with_paths(
            std::slice::from_ref(&root),
            Duration::from_secs(1),
            Duration::from_secs(1),
        );
        let path = dir.path().join("state.db");
        let db = Database::open(&path).expect("db");
        let live = Live::new(watcher.live_feed());
        live.look_in(vec![AgentRoot {
            agent: AgentId::ClaudeCode,
            path: root,
            exists: true,
        }]);
        let follower = spawn(path, Arc::clone(&live));
        let id = "11111111-2222-3333-4444-555555555555";
        std::fs::write(
            folder.join(format!("{id}.jsonl")),
            format!(
                "{{\"type\":\"user\",\"sessionId\":\"{id}\",\"cwd\":\"/work/app\",\"uuid\":\"u1\",\"timestamp\":\"2026-12-05T10:00:00Z\",\"message\":{{\"role\":\"user\",\"content\":\"hello\"}}}}\n"
            ),
        )
        .expect("write");
        let shown = || {
            db.conversation_chat(&format!("claude-code:{id}"), None, None)
                .expect("chat")
                .len()
        };
        for _ in 0..200 {
            if shown() > 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        follower.abort();
        assert_eq!(shown(), 1);
    }

    /// Its messages are looked up under the host's id, so until the two are tied a chat started
    /// during the first sweep stays empty, whatever its agent answered.
    #[test]
    fn a_new_chat_belongs_to_its_host_before_the_first_sweep_ends() {
        let dir = tempfile::tempdir().expect("tempdir");
        let id = "66666666-2222-3333-4444-555555555555";
        let log = dir.path().join(format!("{id}.jsonl"));
        std::fs::write(&log, format!("{{\"type\":\"user\",\"sessionId\":\"{id}\",\"cwd\":\"/work/app\",\"uuid\":\"u1\",\"timestamp\":\"2026-12-05T10:00:00Z\",\"message\":{{\"role\":\"user\",\"content\":\"hello\"}}}}\n")).expect("write");
        let mut db = Database::open_in_memory().expect("db");
        let live = Live::new(LiveFeed::default());
        live.look_in(vec![AgentRoot {
            agent: AgentId::ClaudeCode,
            path: dir.path().to_path_buf(),
            exists: true,
        }]);
        let file = DiscoveredFile {
            agent: AgentId::ClaudeCode,
            path: log,
        };
        live.tail().touched(file, Instant::now());
        let host = noyce_pty::SessionRecord {
            session_id: "jake-1".into(),
            agent: "claude-code".into(),
            repo_path: "/work/app".into(),
            model: None,
            host_pid: 1,
            child_pid: 2,
            port: 1,
            token: "t".into(),
            started_at: "2026-12-05T09:59:00Z".into(),
            native_id: Some(format!("claude-code:{id}")),
            first_input_at: None,
        };
        step(&live, &mut db, || vec![host.clone()]);
        assert_eq!(
            db.conversation_chat("jake-1", None, None)
                .expect("chat")
                .len(),
            1
        );
    }

    #[tokio::test]
    async fn a_followed_log_that_grows_is_ingested_and_announced() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().join("projects");
        let folder = root.join("-work-app");
        std::fs::create_dir_all(&folder).expect("mkdir");
        // No other test has this chat: all of them announce on the one feed of this process, and
        // the notices of this chat are counted below.
        let session = "77777777-2222-3333-4444-555555555555";
        let log = folder.join(format!("{session}.jsonl"));
        let line = |uuid: &str, text: &str| {
            format!(
                "{{\"type\":\"user\",\"sessionId\":\"{session}\",\"cwd\":\"/work/app\",\"uuid\":\"{uuid}\",\"timestamp\":\"2026-12-05T10:00:00Z\",\"message\":{{\"role\":\"user\",\"content\":\"{text}\"}}}}\n"
            )
        };
        std::fs::write(&log, line("u1", "first")).expect("write");
        let mut db = Database::open(&dir.path().join("state.db")).expect("db");
        let live = Live::new(LiveFeed::default());
        let file = DiscoveredFile {
            agent: AgentId::ClaudeCode,
            path: log.clone(),
        };
        *live.roots.lock().unwrap() = vec![AgentRoot {
            agent: AgentId::ClaudeCode,
            path: root,
            exists: true,
        }];
        live.tail().touched(file, Instant::now());
        let mut notices = crate::changes::subscribe();
        step(&live, &mut db, Vec::new);
        let id = &format!("claude-code:{session}");
        let first = db.conversation_chat(id, None, None).expect("chat");
        assert_eq!(first.len(), 1);
        // The agent appends; the next check reads only the new line.
        std::fs::OpenOptions::new()
            .append(true)
            .open(&log)
            .and_then(|mut f| std::io::Write::write_all(&mut f, line("u2", "second").as_bytes()))
            .expect("append");
        step(&live, &mut db, Vec::new);
        let second = db.conversation_chat(id, None, None).expect("chat");
        assert_eq!(second.len(), 2);
        assert!(second.iter().any(|e| e.content.contains("second")));
        // Nothing new: nothing read, nothing announced.
        step(&live, &mut db, Vec::new);
        let mut announced = Vec::new();
        while let Ok(change) = notices.try_recv() {
            // Other tests in this process announce theirs on the same feed.
            if change.topics == vec!["messages"] && change.chats.iter().any(|chat| chat == id) {
                announced.push(change.chats);
            }
        }
        assert_eq!(announced.len(), 2, "one notice per growth: {announced:?}");
    }
}

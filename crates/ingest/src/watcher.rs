//! File-system watcher and exponential idle back-off for ingestion (`SPEC §3.5`, `§4.4`).

use crate::{Error, ingest_all};
use notify::event::{AccessKind, AccessMode, ModifyKind};
use notify::{Event, EventKind, RecursiveMode, Watcher};
use noyce_platform::{discover_agent_roots, noyce_home};
use noyce_store::Database;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};
use tokio::sync::Notify;

/// Exponential idle back-off for background ingestion sweeps.
#[derive(Debug, Clone)]
pub struct IdleBackoff {
    base: Duration,
    max: Duration,
    current: Duration,
}

impl IdleBackoff {
    /// Creates a back-off schedule from `base` up to `max`.
    #[must_use]
    pub fn new(base: Duration, max: Duration) -> Self {
        let max = max.max(base);
        Self {
            base,
            max,
            current: base,
        }
    }

    /// Current wait duration before the next fallback scan.
    #[must_use]
    pub fn current(&self) -> Duration {
        self.current
    }

    /// Resets the interval back to `base` when activity is observed.
    pub fn on_activity(&mut self) {
        self.current = self.base;
    }

    /// Doubles the interval up to `max` after an idle pass.
    pub fn on_idle(&mut self) {
        let doubled = self.current.saturating_mul(2);
        self.current = doubled.min(self.max);
    }
}

/// Roots shared with the watcher callback so it can classify events.
#[derive(Default)]
struct Shared {
    /// Roots that exist and are watched directly.
    active: Vec<PathBuf>,
    /// Roots that do not exist yet; their nearest existing ancestor is watched.
    pending: Vec<PathBuf>,
}

/// File watcher + idle back-off coordinator for [`ingest_all`].
pub struct IngestWatcher {
    dirty: Arc<AtomicBool>,
    roots_changed: Arc<AtomicBool>,
    wakeup: Arc<Notify>,
    backoff: IdleBackoff,
    last_scan: Option<Instant>,
    roots: Vec<(PathBuf, RecursiveMode)>,
    shared: Arc<Mutex<Shared>>,
    watched: HashMap<PathBuf, RecursiveMode>,
    watcher: Option<notify::RecommendedWatcher>,
    live: LiveFeed,
}

/// Changed paths reported by the OS watcher, drained by the live-chat follower.
#[derive(Clone, Default)]
pub struct LiveFeed {
    paths: Arc<Mutex<Vec<PathBuf>>>,
    wakeup: Arc<Notify>,
}

impl LiveFeed {
    /// Most paths held between drains; a burst beyond it is left to the regular pass.
    const MAX: usize = 512;

    fn push(&self, paths: &[PathBuf]) {
        if let Ok(mut held) = self.paths.lock() {
            for path in paths {
                if held.len() < Self::MAX && !held.contains(path) {
                    held.push(path.clone());
                }
            }
        }
        self.wakeup.notify_one();
    }

    /// Takes the paths reported since the last call.
    #[must_use]
    pub fn drain(&self) -> Vec<PathBuf> {
        self.paths
            .lock()
            .map(|mut held| std::mem::take(&mut *held))
            .unwrap_or_default()
    }

    /// Wakes a [`LiveFeed::changed`] waiter (also used when new live files are known).
    pub fn wake(&self) {
        self.wakeup.notify_one();
    }

    /// Resolves when paths were reported or [`LiveFeed::wake`] was called.
    pub async fn changed(&self) {
        self.wakeup.notified().await;
    }
}

impl IngestWatcher {
    /// Starts watching discovered agent log directories and `NOYCE_HOME`.
    /// Missing roots are picked up when created; falls back to periodic back-off
    /// scans if the OS file watcher cannot be created.
    #[must_use]
    pub fn new(base_interval: Duration, max_idle_interval: Duration) -> Self {
        let mut roots: Vec<(PathBuf, RecursiveMode)> = discover_agent_roots()
            .into_iter()
            .map(|r| (r.path, RecursiveMode::Recursive))
            .collect();
        let home = noyce_home();
        // Only top-level files (status-line limits) matter in the Noyce home; recursive
        // watching would pick up worktrees and our own SQLite writes.
        // `sessions/` holds launched PTY records the daemon binds to conversations.
        roots.push((home.join("sessions"), RecursiveMode::NonRecursive));
        roots.push((home, RecursiveMode::NonRecursive));
        Self::watch(roots, base_interval, max_idle_interval)
    }

    /// Starts watching an explicit list of directories (recursive). Missing ones are
    /// watched through their nearest existing ancestor until they appear.
    #[must_use]
    pub fn with_paths(
        paths: &[PathBuf],
        base_interval: Duration,
        max_idle_interval: Duration,
    ) -> Self {
        let roots = paths
            .iter()
            .map(|p| (p.clone(), RecursiveMode::Recursive))
            .collect();
        Self::watch(roots, base_interval, max_idle_interval)
    }

    fn watch(
        roots: Vec<(PathBuf, RecursiveMode)>,
        base_interval: Duration,
        max_idle_interval: Duration,
    ) -> Self {
        let roots: Vec<(PathBuf, RecursiveMode)> = roots
            .into_iter()
            .map(|(p, mode)| (noyce_platform::canonical_watch_path(&p), mode))
            .collect();
        let dirty = Arc::new(AtomicBool::new(true));
        let roots_changed = Arc::new(AtomicBool::new(false));
        let wakeup = Arc::new(Notify::new());
        let shared = Arc::new(Mutex::new(Shared::default()));
        let dirty_cb = Arc::clone(&dirty);
        let changed_cb = Arc::clone(&roots_changed);
        let wakeup_cb = Arc::clone(&wakeup);
        let shared_cb = Arc::clone(&shared);

        let live = LiveFeed::default();
        let live_cb = live.clone();
        let watcher = notify::recommended_watcher(move |res: Result<Event, notify::Error>| {
            // Fail open: errors or a poisoned lock mark everything for a recheck.
            let (data, layout) = match (&res, shared_cb.lock()) {
                (Ok(event), Ok(roots)) => classify(event, &roots),
                _ => (true, true),
            };
            if layout {
                changed_cb.store(true, Ordering::Release);
            }
            if data || layout {
                dirty_cb.store(true, Ordering::Release);
                wakeup_cb.notify_one();
            }
            if data && let Ok(event) = &res {
                live_cb.push(&event.paths);
            }
        })
        .ok();

        let mut this = Self {
            dirty,
            roots_changed,
            wakeup,
            backoff: IdleBackoff::new(base_interval, max_idle_interval),
            last_scan: None,
            roots,
            shared,
            watched: HashMap::new(),
            watcher,
            live,
        };
        this.refresh_watches();
        this
    }

    /// Paths the OS reported changed inside the roots, for following live chats closely.
    #[must_use]
    pub fn live_feed(&self) -> LiveFeed {
        self.live.clone()
    }

    /// Re-derives the watch set: existing roots directly, missing roots through their
    /// nearest existing ancestor (non-recursive). Returns whether a missing root appeared.
    fn refresh_watches(&mut self) -> bool {
        let Some(w) = self.watcher.as_mut() else {
            return false;
        };
        let mut desired: HashMap<PathBuf, RecursiveMode> = HashMap::new();
        let mut next = Shared::default();
        for (root, mode) in &self.roots {
            // 9P shares deliver no reliable change events and an open watch would hold a
            // handle on the distro; WSL roots rely on the back-off poll (ADR 0060).
            if noyce_platform::wsl::is_wsl_path(root) {
                continue;
            }
            if root.is_dir() {
                next.active.push(root.clone());
                merge_mode(&mut desired, root.clone(), *mode);
                // A watch cannot report its own directory's deletion on every OS; the
                // parent sees it, so delete-and-recreate is caught. Other parent
                // entries are classified as unrelated and never wake ingestion.
                if let Some(parent) = root.parent().filter(|p| p.is_dir()) {
                    merge_mode(
                        &mut desired,
                        parent.to_path_buf(),
                        RecursiveMode::NonRecursive,
                    );
                }
            } else if let Some(ancestor) = root.ancestors().skip(1).find(|a| a.is_dir()) {
                next.pending.push(root.clone());
                merge_mode(
                    &mut desired,
                    ancestor.to_path_buf(),
                    RecursiveMode::NonRecursive,
                );
            }
        }
        let appeared = match self.shared.lock() {
            Ok(mut current) => {
                let appeared = next.active.iter().any(|r| current.pending.contains(r));
                *current = next;
                appeared
            }
            Err(_) => true,
        };
        // Re-add every watch so a deleted and recreated root gets a fresh OS handle and
        // ancestor watches no longer needed are dropped.
        for path in self.watched.keys() {
            let _ = w.unwatch(path);
        }
        self.watched.clear();
        for (path, mode) in desired {
            if w.watch(&path, mode).is_ok() {
                self.watched.insert(path, mode);
            }
        }
        appeared
    }

    /// Marks the watcher dirty and wakes the loop immediately.
    pub fn trigger(&self) {
        self.dirty.store(true, Ordering::Release);
        self.wakeup.notify_one();
    }

    /// Whether an OS watcher is active on at least one path. When `false`, callers
    /// should fall back to plain polling.
    #[must_use]
    pub fn is_watching(&self) -> bool {
        self.watcher.is_some() && !self.watched.is_empty()
    }

    /// Returns `Some(was_dirty)` when a scan is due (filesystem event, a root
    /// appearing, or back-off elapsed) and clears the dirty flag; `None` while idle.
    pub fn take_due(&mut self) -> Option<bool> {
        let elapsed = self
            .last_scan
            .is_none_or(|t| t.elapsed() >= self.backoff.current());
        // Root create/delete events and the slow fallback both recheck the roots.
        let recheck = self.roots_changed.swap(false, Ordering::AcqRel) || elapsed;
        if recheck && self.refresh_watches() {
            self.dirty.store(true, Ordering::Release);
        }
        let was_dirty = self.dirty.swap(false, Ordering::AcqRel);
        (was_dirty || elapsed).then_some(was_dirty)
    }

    /// Records a finished scan: `activity` resets the back-off, otherwise it doubles.
    pub fn record_scan(&mut self, activity: bool) {
        self.last_scan = Some(Instant::now());
        if activity {
            self.backoff.on_activity();
        } else {
            self.backoff.on_idle();
        }
    }

    /// Current idle back-off interval.
    #[must_use]
    pub fn current_interval(&self) -> Duration {
        self.backoff.current()
    }

    /// Waits until either a filesystem event arrives or the idle back-off elapses.
    pub async fn wait_next(&self) {
        if self.dirty.load(Ordering::Acquire) {
            return;
        }
        let sleep_dur = self.backoff.current();
        tokio::select! {
            () = self.wakeup.notified() => {}
            () = tokio::time::sleep(sleep_dur) => {}
        }
    }

    /// Runs [`ingest_all`] only if filesystem events arrived or the back-off elapsed.
    /// Returns `Ok(Some(count))` when a scan ran, or `Ok(None)` when skipped while idle.
    ///
    /// # Errors
    /// Returns [`Error`] if [`ingest_all`] fails.
    pub fn poll_if_needed(&mut self, db: &mut Database) -> Result<Option<u64>, Error> {
        let Some(was_dirty) = self.take_due() else {
            return Ok(None);
        };
        let ingested = ingest_all(db)?;
        self.record_scan(ingested > 0 || was_dirty);
        Ok(Some(ingested))
    }
}

fn merge_mode(map: &mut HashMap<PathBuf, RecursiveMode>, path: PathBuf, mode: RecursiveMode) {
    let entry = map.entry(path).or_insert(mode);
    if mode == RecursiveMode::Recursive {
        *entry = mode;
    }
}

/// Classifies an event as `(data, layout)`: `data` when it touches a watched root's
/// contents, `layout` when it creates or removes a root or one of its ancestors.
/// Unrelated churn in an ancestor (e.g. the home dir) is neither.
fn classify(event: &Event, roots: &Shared) -> (bool, bool) {
    if is_own_db_write(event) || is_read_only(event) {
        return (false, false);
    }
    // Parents report content changes of a root as `Modify` on the root itself;
    // only creates, removes and renames change which roots exist.
    let structural = matches!(
        event.kind,
        EventKind::Create(_)
            | EventKind::Remove(_)
            | EventKind::Modify(ModifyKind::Name(_))
            | EventKind::Any
            | EventKind::Other
    );
    let mut data = false;
    let mut layout = false;
    for path in &event.paths {
        if structural
            && roots
                .active
                .iter()
                .chain(&roots.pending)
                .any(|r| r.starts_with(path))
        {
            layout = true;
        } else if roots
            .active
            .iter()
            .any(|r| path.starts_with(r) && path != r)
        {
            data = true;
        }
    }
    (data, layout)
}

/// Opening or reading a file changes nothing. Linux reports every open, so without this each
/// sweep's own directory listing and file reads would wake the next sweep, and sweeps would
/// never back off. Closing a file opened for writing does mean new data.
fn is_read_only(event: &Event) -> bool {
    matches!(event.kind, EventKind::Access(kind)
        if kind != AccessKind::Close(AccessMode::Write))
}

/// Files Noyce itself writes must not wake ingestion (feedback loop): its SQLite files, and
/// the guardrail hold list every pass rewrites (it would make every pass schedule the next).
fn is_own_db_write(event: &Event) -> bool {
    !event.paths.is_empty()
        && event.paths.iter().all(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.contains(".db") || n == OWN_HOLD_LIST)
        })
}

/// Rewritten by the daemon after every pass (`pro::write_blocked`).
const OWN_HOLD_LIST: &str = "blocked-sessions.json";

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn idle_backoff_doubles_to_cap_and_resets_on_activity() {
        let mut backoff = IdleBackoff::new(Duration::from_secs(2), Duration::from_secs(30));
        assert_eq!(backoff.current(), Duration::from_secs(2));
        backoff.on_idle();
        assert_eq!(backoff.current(), Duration::from_secs(4));
        backoff.on_idle();
        assert_eq!(backoff.current(), Duration::from_secs(8));
        backoff.on_idle();
        assert_eq!(backoff.current(), Duration::from_secs(16));
        backoff.on_idle();
        assert_eq!(backoff.current(), Duration::from_secs(30));
        backoff.on_idle();
        assert_eq!(backoff.current(), Duration::from_secs(30));
        backoff.on_activity();
        assert_eq!(backoff.current(), Duration::from_secs(2));
    }

    #[tokio::test]
    async fn ingest_watcher_wakes_on_file_write_and_skips_idle_rescan() {
        const CHILD: &str = "NOYCE_WATCHER_TEST_CHILD";
        const NAME: &str =
            "watcher::tests::ingest_watcher_wakes_on_file_write_and_skips_idle_rescan";
        if std::env::var_os(CHILD).is_none() {
            // `ingest_all` discovers agent roots from the environment. Environment mutation
            // is unsafe in-process, so rerun this test in a child with every root redirected
            // to a temp dir; it must never read the real home directory.
            let home = tempdir().expect("home");
            let output = std::process::Command::new(std::env::current_exe().expect("exe"))
                .args(["--exact", NAME, "--test-threads=1"])
                .env(CHILD, "1")
                .env("HOME", home.path())
                .env("USERPROFILE", home.path())
                .env("NOYCE_HOME", home.path().join("noyce"))
                .env("SPAWNT_HOME", home.path().join("noyce"))
                .env("CLAUDE_CONFIG_DIR", home.path().join("claude"))
                .env("CODEX_HOME", home.path().join("codex"))
                .env("GEMINI_HOME", home.path().join("gemini"))
                .output()
                .expect("spawn child test");
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(
                output.status.success() && stdout.contains("1 passed"),
                "child failed: {stdout}{}",
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        }
        let dir = tempdir().expect("tempdir");
        let db_path = dir.path().join("ingest.db");
        let mut db = Database::open(&db_path).expect("db");
        let watch_dir = dir.path().join("logs");
        fs::create_dir_all(&watch_dir).expect("mkdir");

        let mut watcher = IngestWatcher::with_paths(
            std::slice::from_ref(&watch_dir),
            // Longer than the 3s wait below, so only the file event can make a scan due.
            Duration::from_secs(10),
            Duration::from_secs(30),
        );

        // Initial pass runs because dirty starts true.
        assert!(watcher.poll_if_needed(&mut db).expect("first").is_some());
        // macOS FSEvents may deliver the watched folder's own creation after the first pass, which
        // marks it dirty once more. Let such late events settle, then a clean watcher within its
        // backoff skips scanning.
        let settled = tokio::time::timeout(Duration::from_secs(3), async {
            while watcher.poll_if_needed(&mut db).expect("settle").is_some() {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        })
        .await;
        assert!(
            settled.is_ok(),
            "the watcher kept scanning while nothing changed"
        );
        assert_eq!(watcher.poll_if_needed(&mut db).expect("idle"), None);

        // Write a file and verify the OS watcher marks dirty / wakes wait_next.
        fs::write(watch_dir.join("rollout-test.jsonl"), "{}\n").expect("write");
        // A wake-up stored by an earlier event can return first: macOS FSEvents may
        // deliver the watched folder's own creation late. Keep waiting until the
        // write's event makes a scan due.
        let scanned = tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                watcher.wait_next().await;
                if watcher.poll_if_needed(&mut db).expect("dirty").is_some() {
                    break;
                }
            }
        })
        .await;
        assert!(
            scanned.is_ok(),
            "watcher should wake and scan on file write"
        );
    }

    #[test]
    fn noyce_own_writes_in_its_home_do_not_wake_ingestion() {
        let home = PathBuf::from("/home/a/.noyce");
        let roots = Shared {
            active: vec![home.clone()],
            pending: Vec::new(),
        };
        let write =
            |name: &str| Event::new(EventKind::Modify(ModifyKind::Any)).add_path(home.join(name));
        // Rewritten after every pass: waking on it would sweep every tick forever.
        assert_eq!(classify(&write(OWN_HOLD_LIST), &roots), (false, false));
        assert_eq!(classify(&write("state.db-wal"), &roots), (false, false));
        // The status line's limits file is real input.
        assert_eq!(
            classify(&write("claude-limits.json"), &roots),
            (true, false)
        );
    }

    #[test]
    fn a_sweep_reading_the_logs_does_not_wake_the_next_sweep() {
        let root = PathBuf::from("/home/a/.claude/projects");
        let roots = Shared {
            active: vec![root.clone()],
            pending: Vec::new(),
        };
        let log = root.join("p/s.jsonl");
        let event = |kind| Event::new(EventKind::Access(kind)).add_path(log.clone());
        assert_eq!(
            classify(&event(AccessKind::Open(AccessMode::Any)), &roots),
            (false, false)
        );
        assert_eq!(
            classify(&event(AccessKind::Close(AccessMode::Read)), &roots),
            (false, false)
        );
        assert_eq!(
            classify(&event(AccessKind::Close(AccessMode::Write)), &roots),
            (true, false),
            "a writer closing the log is new data"
        );
    }

    #[test]
    fn changed_paths_are_kept_for_the_live_follower_without_duplicates() {
        let feed = LiveFeed::default();
        let a = PathBuf::from("/logs/a.jsonl");
        feed.push(&[a.clone(), a.clone()]);
        feed.push(std::slice::from_ref(&a));
        assert_eq!(feed.drain(), vec![a]);
        assert!(feed.drain().is_empty());
    }

    #[test]
    fn wsl_roots_are_polled_not_watched() {
        // Skipped before any `is_dir` probe, so a stopped distro's share is never opened.
        let root = PathBuf::from(r"\\wsl.localhost\NoSuchDistro\home\a\.claude\projects");
        let mut watcher = IngestWatcher::with_paths(&[root], Duration::ZERO, Duration::ZERO);
        assert!(!watcher.is_watching(), "9P roots get no OS watch");
        assert_eq!(watcher.take_due(), Some(true));
        watcher.record_scan(false);
        // No events will ever arrive; the back-off poll still makes a scan due.
        assert_eq!(watcher.take_due(), Some(false));
    }
}

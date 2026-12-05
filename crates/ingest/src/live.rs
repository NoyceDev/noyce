//! Close following of live chat logs.
//!
//! A tree-wide sweep is slow on a WSL share and gets no change notifications there, so the
//! logs of chats that are running right now are followed one by one: a size check every
//! [`FAST`] while a chat is active, slowing to [`SLOW`], and dropped after [`KEEP_FOR`] without
//! growth. A changed file is ingested on its own (only its new bytes). Nothing is checked
//! when nothing is live, so an idle machine pays nothing.
//!
//! A chat started outside Noyce on a WSL share is found by [`GrowthScan`]: a directory listing
//! of those roots alone (sizes come with it, no file is opened), paced by what it costs.

use crate::DiscoveredFile;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// Check interval while a followed chat is active or a Noyce chat is running.
pub const FAST: Duration = Duration::from_millis(250);
/// Check interval for chats that went quiet but may continue.
pub const SLOW: Duration = Duration::from_secs(1);
/// How long a file counts as active after it last grew.
pub const ACTIVE_FOR: Duration = Duration::from_secs(90);
/// How long an unpinned file is followed after it last grew.
pub const KEEP_FOR: Duration = Duration::from_secs(10 * 60);
/// Files changed longer ago than this are history being read, not a live chat.
pub const RECENT_WRITE: Duration = Duration::from_secs(2 * 60);
/// Most files followed at once; the least recently grown is dropped first.
pub const MAX_FILES: usize = 64;
/// Least time between two listings of the roots no change notification covers.
pub const LIST_EVERY: Duration = Duration::from_secs(2);
/// Most time between two such listings.
pub const LIST_AT_MOST_EVERY: Duration = Duration::from_secs(60);
/// A listing may take at most one part in this many of the time, so a big tree is listed less
/// often instead of keeping the share busy.
pub const LIST_SHARE: u32 = 20;

#[derive(Debug, Clone)]
struct Followed {
    file: DiscoveredFile,
    /// Size known to be ingested (or last seen); `None` until first checked.
    size: Option<u64>,
    last_growth: Instant,
    pinned: bool,
}

/// The set of live chat logs and when to check them next.
#[derive(Debug, Default)]
pub struct LiveTail {
    files: HashMap<PathBuf, Followed>,
}

impl LiveTail {
    /// An empty set.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of files followed.
    #[must_use]
    pub fn len(&self) -> usize {
        self.files.len()
    }

    /// Whether nothing is followed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// Whether `path` is followed.
    #[must_use]
    pub fn follows(&self, path: &Path) -> bool {
        self.files.contains_key(path)
    }

    /// Records that an ingest read `file` up to `size`. Files whose last change is older than
    /// [`RECENT_WRITE`] (history read on start-up) are not followed unless already followed.
    pub fn grew(
        &mut self,
        file: &DiscoveredFile,
        size: u64,
        modified: Option<SystemTime>,
        now: Instant,
    ) {
        let recent = modified
            .and_then(|m| SystemTime::now().duration_since(m).ok())
            .is_none_or(|age| age <= RECENT_WRITE);
        if let Some(entry) = self.files.get_mut(&file.path) {
            entry.size = Some(size);
            entry.last_growth = now;
            return;
        }
        if !recent {
            return;
        }
        self.files.insert(
            file.path.clone(),
            Followed {
                file: file.clone(),
                size: Some(size),
                last_growth: now,
                pinned: false,
            },
        );
        self.trim();
    }

    /// Follows a file a change notification named; it is checked on the next poll.
    pub fn touched(&mut self, file: DiscoveredFile, now: Instant) {
        if let Some(entry) = self.files.get_mut(&file.path) {
            entry.last_growth = now;
            // Force a read: the event may be a rewrite the size alone would not show.
            entry.size = None;
            return;
        }
        self.files.insert(
            file.path.clone(),
            Followed {
                file,
                size: None,
                last_growth: now,
                pinned: false,
            },
        );
        self.trim();
    }

    /// Checks `path` again on the next poll, as a read of it failed. Unlike [`Self::touched`] this
    /// does not count as activity, so a file that keeps failing is still dropped in time.
    pub fn retry(&mut self, path: &Path) {
        if let Some(entry) = self.files.get_mut(path) {
            entry.size = None;
        }
    }

    /// Paths of the followed files.
    #[must_use]
    pub fn paths(&self) -> std::collections::HashSet<PathBuf> {
        self.files.keys().cloned().collect()
    }

    /// Sets the logs of the chats Noyce runs right now: followed for as long as they run.
    pub fn set_pins(&mut self, pins: &[DiscoveredFile], now: Instant) {
        for entry in self.files.values_mut() {
            entry.pinned = false;
        }
        for file in pins {
            self.files
                .entry(file.path.clone())
                .and_modify(|entry| entry.pinned = true)
                .or_insert_with(|| Followed {
                    file: file.clone(),
                    size: None,
                    // Pinned for running; activity is judged from real growth only.
                    last_growth: now.checked_sub(ACTIVE_FOR).unwrap_or(now),
                    pinned: true,
                });
        }
        self.trim();
    }

    /// How long to wait before the next check, or `None` when nothing is followed. `busy` is
    /// whether any chat Noyce started is running.
    #[must_use]
    pub fn interval(&self, now: Instant, busy: bool) -> Option<Duration> {
        if self.files.is_empty() {
            return None;
        }
        let active = self
            .files
            .values()
            .any(|f| f.size.is_none() || now.saturating_duration_since(f.last_growth) < ACTIVE_FOR);
        Some(if active || busy { FAST } else { SLOW })
    }

    /// Checks every followed file with `size_of` (a metadata call) and returns the ones that
    /// changed. Unpinned files quiet for [`KEEP_FOR`] are dropped first.
    pub fn poll(
        &mut self,
        now: Instant,
        mut size_of: impl FnMut(&Path) -> Option<u64>,
    ) -> Vec<DiscoveredFile> {
        self.files
            .retain(|_, f| f.pinned || now.saturating_duration_since(f.last_growth) < KEEP_FOR);
        let mut changed = Vec::new();
        for entry in self.files.values_mut() {
            let Some(len) = size_of(&entry.file.path) else {
                continue;
            };
            if entry.size != Some(len) {
                if entry.size.is_some() {
                    entry.last_growth = now;
                }
                // Provisional until the ingest reports what it read.
                entry.size = Some(len);
                changed.push(entry.file.clone());
            }
        }
        changed
    }

    fn trim(&mut self) {
        while self.files.len() > MAX_FILES {
            let Some(oldest) = self
                .files
                .iter()
                .filter(|(_, f)| !f.pinned)
                .min_by_key(|(_, f)| f.last_growth)
                .map(|(path, _)| path.clone())
            else {
                return;
            };
            self.files.remove(&oldest);
        }
    }
}

/// Finds logs that changed under roots no change notification covers, by comparing one
/// directory listing (with sizes) to the last.
#[derive(Debug, Default)]
pub struct GrowthScan {
    known: HashMap<PathBuf, u64>,
    primed: bool,
    next: Option<Instant>,
}

impl GrowthScan {
    /// An empty scan; its first listing only learns the sizes.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Time until the next listing is due.
    #[must_use]
    pub fn due_in(&self, now: Instant) -> Duration {
        self.next
            .map_or(Duration::ZERO, |next| next.saturating_duration_since(now))
    }

    /// Takes in a listing made from `started` to `finished` and returns the logs that are new
    /// or changed size since the last one. The next listing is due after [`LIST_EVERY`], or
    /// later when listing took long ([`LIST_SHARE`]).
    pub fn compare(
        &mut self,
        listing: Vec<(DiscoveredFile, u64)>,
        started: Instant,
        finished: Instant,
    ) -> Vec<DiscoveredFile> {
        let cost = finished.saturating_duration_since(started);
        let wait = cost
            .saturating_mul(LIST_SHARE)
            .clamp(LIST_EVERY, LIST_AT_MOST_EVERY);
        self.next = Some(finished + wait);
        let mut changed = Vec::new();
        let mut known = HashMap::with_capacity(listing.len());
        for (file, size) in listing {
            if self.primed && self.known.get(&file.path) != Some(&size) {
                changed.push(file.clone());
            }
            known.insert(file.path, size);
        }
        self.known = known;
        self.primed = true;
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use noyce_core::AgentId;
    use std::cell::RefCell;

    fn file(name: &str) -> DiscoveredFile {
        DiscoveredFile {
            agent: AgentId::ClaudeCode,
            path: PathBuf::from(format!("/logs/{name}.jsonl")),
        }
    }

    #[test]
    fn nothing_followed_means_no_checks_at_all() {
        let tail = LiveTail::new();
        assert_eq!(tail.interval(Instant::now(), false), None);
        assert_eq!(tail.interval(Instant::now(), true), None);
    }

    #[test]
    fn history_read_at_start_up_is_not_followed() {
        let mut tail = LiveTail::new();
        let old = SystemTime::now() - Duration::from_secs(3600);
        tail.grew(&file("old"), 10, Some(old), Instant::now());
        assert!(tail.is_empty());
        tail.grew(&file("new"), 10, Some(SystemTime::now()), Instant::now());
        assert_eq!(tail.len(), 1);
    }

    #[test]
    fn active_files_are_checked_fast_then_slow_then_dropped() {
        let mut tail = LiveTail::new();
        let t0 = Instant::now();
        tail.grew(&file("a"), 10, Some(SystemTime::now()), t0);
        assert_eq!(tail.interval(t0, false), Some(FAST));
        let quiet = t0 + ACTIVE_FOR + Duration::from_secs(1);
        assert_eq!(tail.interval(quiet, false), Some(SLOW));
        // A running Noyce chat keeps checks fast even when its log is quiet.
        assert_eq!(tail.interval(quiet, true), Some(FAST));
        let gone = t0 + KEEP_FOR + Duration::from_secs(1);
        assert!(tail.poll(gone, |_| Some(10)).is_empty());
        assert!(tail.is_empty());
        assert_eq!(tail.interval(gone, true), None);
    }

    #[test]
    fn poll_reports_growth_once_and_keeps_the_file_active() {
        let mut tail = LiveTail::new();
        let t0 = Instant::now();
        tail.grew(&file("a"), 10, Some(SystemTime::now()), t0);
        assert!(tail.poll(t0, |_| Some(10)).is_empty(), "unchanged size");
        let later = t0 + ACTIVE_FOR + Duration::from_secs(5);
        assert_eq!(tail.poll(later, |_| Some(25)), vec![file("a")]);
        assert_eq!(
            tail.interval(later, false),
            Some(FAST),
            "growth is activity"
        );
        assert!(tail.poll(later, |_| Some(25)).is_empty(), "reported once");
    }

    #[test]
    fn bytes_written_during_an_ingest_are_read_next_time() {
        let mut tail = LiveTail::new();
        let t0 = Instant::now();
        tail.grew(&file("a"), 10, Some(SystemTime::now()), t0);
        // Poll sees 30 bytes, but the ingest only got to read 20 of them.
        assert_eq!(tail.poll(t0, |_| Some(30)).len(), 1);
        tail.grew(&file("a"), 20, Some(SystemTime::now()), t0);
        assert_eq!(tail.poll(t0, |_| Some(30)), vec![file("a")]);
    }

    #[test]
    fn pinned_files_stay_while_their_chat_runs_and_are_read_on_first_sight() {
        let mut tail = LiveTail::new();
        let t0 = Instant::now();
        tail.set_pins(&[file("run")], t0);
        assert_eq!(tail.interval(t0, true), Some(FAST));
        assert_eq!(
            tail.poll(t0, |_| Some(5)),
            vec![file("run")],
            "first check reads"
        );
        let much_later = t0 + KEEP_FOR * 3;
        assert!(tail.poll(much_later, |_| Some(5)).is_empty());
        assert!(
            tail.follows(Path::new("/logs/run.jsonl")),
            "kept while running"
        );
        tail.set_pins(&[], much_later);
        tail.poll(much_later, |_| Some(5));
        assert!(tail.is_empty(), "dropped once the chat stops and is quiet");
    }

    #[test]
    fn missing_files_are_skipped_not_reported() {
        let mut tail = LiveTail::new();
        let t0 = Instant::now();
        tail.touched(file("gone"), t0);
        assert!(tail.poll(t0, |_| None).is_empty());
    }

    #[test]
    fn notified_files_are_read_on_the_next_check() {
        let mut tail = LiveTail::new();
        let t0 = Instant::now();
        tail.grew(&file("a"), 10, Some(SystemTime::now()), t0);
        tail.touched(file("a"), t0);
        tail.touched(file("b"), t0);
        let checked = RefCell::new(0);
        let mut changed = tail.poll(t0, |_| {
            *checked.borrow_mut() += 1;
            Some(10)
        });
        changed.sort_by(|x, y| x.path.cmp(&y.path));
        assert_eq!(changed, vec![file("a"), file("b")]);
        assert_eq!(*checked.borrow(), 2);
    }

    #[test]
    fn the_set_is_bounded_and_keeps_pinned_and_recent_files() {
        let mut tail = LiveTail::new();
        let t0 = Instant::now();
        tail.set_pins(&[file("pinned")], t0);
        for i in 0..(MAX_FILES + 10) {
            let at = t0 + Duration::from_millis(i as u64);
            tail.grew(&file(&format!("f{i}")), 1, Some(SystemTime::now()), at);
        }
        assert_eq!(tail.len(), MAX_FILES);
        assert!(tail.follows(Path::new("/logs/pinned.jsonl")));
        assert!(tail.follows(Path::new(&format!("/logs/f{}.jsonl", MAX_FILES + 9))));
        assert!(!tail.follows(Path::new("/logs/f0.jsonl")));
    }

    #[test]
    fn a_failed_read_is_tried_again_but_does_not_keep_the_file_forever() {
        let mut tail = LiveTail::new();
        let t0 = Instant::now();
        tail.grew(&file("a"), 10, Some(SystemTime::now()), t0);
        assert_eq!(tail.poll(t0, |_| Some(20)), vec![file("a")]);
        // The read failed: the next poll checks it again though the size did not move.
        tail.retry(Path::new("/logs/a.jsonl"));
        assert_eq!(tail.poll(t0, |_| Some(20)), vec![file("a")]);
        tail.retry(Path::new("/logs/a.jsonl"));
        let later = t0 + KEEP_FOR + Duration::from_secs(1);
        assert!(
            tail.poll(later, |_| Some(20)).is_empty(),
            "retries are not activity"
        );
        assert!(tail.is_empty());
    }

    #[test]
    fn a_listing_reports_new_and_grown_logs_after_the_first() {
        let mut scan = GrowthScan::new();
        let t0 = Instant::now();
        assert_eq!(scan.due_in(t0), Duration::ZERO);
        let first = vec![(file("a"), 10), (file("b"), 5)];
        assert!(
            scan.compare(first, t0, t0).is_empty(),
            "the first listing only learns sizes"
        );
        let second = vec![(file("a"), 10), (file("b"), 9), (file("c"), 1)];
        let mut changed = scan.compare(second, t0, t0);
        changed.sort_by(|x, y| x.path.cmp(&y.path));
        assert_eq!(changed, vec![file("b"), file("c")]);
    }

    #[test]
    fn a_slow_listing_is_made_less_often() {
        let mut scan = GrowthScan::new();
        let t0 = Instant::now();
        scan.compare(Vec::new(), t0, t0 + Duration::from_millis(30));
        assert_eq!(scan.due_in(t0 + Duration::from_millis(30)), LIST_EVERY);
        let t1 = t0 + Duration::from_secs(10);
        scan.compare(Vec::new(), t1, t1 + Duration::from_millis(500));
        assert_eq!(
            scan.due_in(t1 + Duration::from_millis(500)),
            Duration::from_secs(10),
            "half a second of listing waits twenty times that"
        );
        let t2 = t1 + Duration::from_secs(60);
        scan.compare(Vec::new(), t2, t2 + Duration::from_secs(9));
        assert_eq!(scan.due_in(t2 + Duration::from_secs(9)), LIST_AT_MOST_EVERY);
    }
}

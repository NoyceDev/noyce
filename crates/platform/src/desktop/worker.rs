//! What every backend does the same way around its one worker thread: asking it for something
//! and waiting no longer than [`CALL_TIMEOUT`], counting how often each window changed, and
//! the rules for the windows it remembers. No system call, so its tests run anywhere. What the
//! worker owns, how its thread sleeps and how a window is listened to stay with each backend.

use std::collections::HashMap;
use std::sync::mpsc;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use noyce_core::desktop::DesktopNode;

use super::{CACHE_IDLE_SECS, MAX_CACHED_WINDOWS};
use crate::Error;

/// Longest any one request to the worker may take.
const CALL_TIMEOUT: Duration = Duration::from_secs(8);

/// How long a cached tree is returned without reading the window again.
const CACHE_FRESH: Duration = Duration::from_millis(250);

/// Something for the worker thread to do with what it owns.
pub(super) type Job<W> = Box<dyn FnOnce(&mut W) + Send>;

/// The way to the worker thread. `W` is what the worker owns; it never leaves that thread.
pub(super) struct Calls<W> {
    jobs: Mutex<mpsc::Sender<Job<W>>>,
}

/// An answer the worker has yet to give.
pub(super) struct Answer<T>(mpsc::Receiver<Result<T, Error>>);

impl<W> Calls<W> {
    /// The way in, and the inbox the worker thread takes its jobs from. The worker ends when
    /// the inbox says the way in is gone.
    pub(super) fn new() -> (Self, mpsc::Receiver<Job<W>>) {
        let (jobs, inbox) = mpsc::channel();
        let calls = Self {
            jobs: Mutex::new(jobs),
        };
        (calls, inbox)
    }

    /// Hands `work` to the worker thread. [`Answer::wait`] then waits for it; a worker that
    /// sleeps until it is woken is woken in between. Work the worker only gets to after
    /// [`CALL_TIMEOUT`] is not done.
    pub(super) fn post<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut W) -> Result<T, Error> + Send + 'static,
    ) -> Result<Answer<T>, Error> {
        self.post_within(CALL_TIMEOUT, work)
    }

    fn post_within<T: Send + 'static>(
        &self,
        timeout: Duration,
        work: impl FnOnce(&mut W) -> Result<T, Error> + Send + 'static,
    ) -> Result<Answer<T>, Error> {
        let (reply, answer) = mpsc::channel();
        let asked = Instant::now();
        let job: Job<W> = Box::new(move |worker| {
            // Whoever asked was told it took too long and is gone. A click made now would come
            // out of nowhere, and the ones who ask next would wait behind work nobody wants.
            if asked.elapsed() >= timeout {
                return;
            }
            let _ = reply.send(work(worker));
        });
        self.jobs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .send(job)
            .map_err(|_| Error::DesktopTimeout)?;
        Ok(Answer(answer))
    }
}

impl<T> Answer<T> {
    /// Waits for the answer, [`CALL_TIMEOUT`] at most.
    pub(super) fn wait(self) -> Result<T, Error> {
        self.wait_for(CALL_TIMEOUT)
    }

    fn wait_for(self, timeout: Duration) -> Result<T, Error> {
        self.0
            .recv_timeout(timeout)
            .map_err(|_| Error::DesktopTimeout)?
    }
}

/// How often each remembered window changed, and the bell that rings when one does.
#[derive(Default)]
pub(super) struct Changes {
    seqs: Mutex<HashMap<u64, u64>>,
    changed: Condvar,
}

impl Changes {
    fn seqs(&self) -> MutexGuard<'_, HashMap<u64, u64>> {
        self.seqs.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// One window changed. A window nobody counts for stays uncounted.
    pub(super) fn bump(&self, window: u64) {
        self.bump_where(|counted| counted == window);
    }

    /// Something changed that may concern several windows: each counted one `concerned` says
    /// yes to.
    pub(super) fn bump_where(&self, concerned: impl Fn(u64) -> bool) {
        let mut seqs = self.seqs();
        for (window, seq) in seqs.iter_mut() {
            if concerned(*window) {
                *seq += 1;
            }
        }
        drop(seqs);
        self.changed.notify_all();
    }

    /// How often the window changed. Counting starts here, at 1.
    pub(super) fn seq(&self, window: u64) -> u64 {
        *self.seqs().entry(window).or_insert(1)
    }

    /// Stops counting for a window.
    pub(super) fn forget(&self, window: u64) {
        self.seqs().remove(&window);
    }

    /// Waits until the window changed after `after_seq`; gives the new sequence number, or
    /// [`Error::DesktopTimeout`].
    pub(super) fn wait(
        &self,
        window: u64,
        after_seq: u64,
        timeout: Duration,
    ) -> Result<u64, Error> {
        let until = Instant::now() + timeout;
        let mut seqs = self.seqs();
        loop {
            let now = seqs.get(&window).copied().unwrap_or(0);
            if now > after_seq {
                return Ok(now);
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Error::DesktopTimeout);
            }
            seqs = self
                .changed
                .wait_timeout(seqs, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }
}

/// A window's controls as they were last read. `E` is what a handle stands for on this
/// system.
pub(super) struct Tree<E> {
    /// The controls, as an agent gets them.
    pub(super) root: DesktopNode,
    /// Whether the window has more controls than were read.
    pub(super) truncated: bool,
    /// The system's own element of each handle.
    pub(super) elements: Vec<E>,
    read_seq: u64,
    read: Instant,
}

impl<E> Tree<E> {
    /// A tree read just now, when the window's change count was `seq`.
    pub(super) fn new(root: DesktopNode, truncated: bool, elements: Vec<E>, seq: u64) -> Self {
        Self {
            root,
            truncated,
            elements,
            read_seq: seq,
            read: Instant::now(),
        }
    }

    /// Whether it can be given again without reading the window. Not every app says when it
    /// changes, so a tree is trusted only for a moment.
    pub(super) fn fresh(&self, seq: u64) -> bool {
        self.read_seq == seq && self.read.elapsed() < CACHE_FRESH
    }
}

/// The windows nobody used for [`CACHE_IDLE_SECS`], out of each remembered window and when it
/// was last used.
pub(super) fn idle(now: Instant, used: impl Iterator<Item = (u64, Instant)>) -> Vec<u64> {
    let idle = Duration::from_secs(CACHE_IDLE_SECS);
    used.filter(|(_, used)| now.saturating_duration_since(*used) > idle)
        .map(|(window, _)| window)
        .collect()
}

/// The window to forget before one more is remembered: none while there is room for
/// [`MAX_CACHED_WINDOWS`], then the one used longest ago.
pub(super) fn crowded_out(used: impl ExactSizeIterator<Item = (u64, Instant)>) -> Option<u64> {
    if used.len() < MAX_CACHED_WINDOWS {
        return None;
    }
    used.min_by_key(|(_, used)| *used).map(|(window, _)| window)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use noyce_core::desktop::Role;

    use super::*;

    /// A worker thread that owns a number.
    fn counter() -> Calls<u32> {
        let (calls, inbox) = Calls::<u32>::new();
        std::thread::spawn(move || {
            let mut count = 0;
            for job in inbox {
                job(&mut count);
            }
        });
        calls
    }

    #[test]
    fn a_call_runs_on_the_worker_in_order_and_gives_its_answer() {
        let calls = counter();
        let add = |by: u32| {
            let answer = calls.post(move |count| {
                *count += by;
                Ok(*count)
            });
            answer.and_then(Answer::wait)
        };
        assert!(matches!(add(2), Ok(2)));
        assert!(matches!(add(3), Ok(5)));
        // What the work answers comes back as it is, an error too.
        let refused = calls.post(|_| Err::<(), _>(Error::DesktopWindowGone));
        assert!(matches!(
            refused.and_then(Answer::wait),
            Err(Error::DesktopWindowGone)
        ));
    }

    #[test]
    fn a_worker_that_is_gone_or_does_not_answer_is_a_timeout() {
        let (calls, inbox) = Calls::<u32>::new();
        // Nobody takes the job: the answer does not come.
        let waiting = calls.post(|count| Ok(*count));
        assert!(matches!(
            waiting.and_then(|answer| answer.wait_for(Duration::from_millis(20))),
            Err(Error::DesktopTimeout)
        ));
        // A job that is thrown away unanswered does not keep its caller waiting.
        let dropped = calls.post(|count| Ok(*count));
        drop(inbox);
        assert!(matches!(
            dropped.and_then(Answer::wait),
            Err(Error::DesktopTimeout)
        ));
        // And nothing more can be handed to a worker that is gone.
        assert!(matches!(
            calls.post(|count| Ok(*count)),
            Err(Error::DesktopTimeout)
        ));
    }

    #[test]
    fn work_nobody_waits_for_any_more_is_not_done() {
        let calls = counter();
        let short = Duration::from_millis(50);
        // The worker is busy for longer than anybody waits.
        let busy = calls.post(|_| {
            std::thread::sleep(Duration::from_millis(150));
            Ok(())
        });
        let late = calls.post_within(short, |count| {
            *count += 1;
            Ok(*count)
        });
        assert!(matches!(
            late.and_then(|answer| answer.wait_for(short)),
            Err(Error::DesktopTimeout)
        ));
        assert!(matches!(busy.and_then(Answer::wait), Ok(())));
        // It was passed over: the number is as it was, and the next to ask is answered.
        let now = calls.post(|count| Ok(*count));
        assert!(matches!(now.and_then(Answer::wait), Ok(0)));
    }

    #[test]
    fn a_change_counts_for_the_windows_it_concerns() {
        let changes = Changes::default();
        assert_eq!((changes.seq(1), changes.seq(2)), (1, 1));
        changes.bump(1);
        assert_eq!((changes.seq(1), changes.seq(2)), (2, 1));
        changes.bump_where(|_| true);
        assert_eq!((changes.seq(1), changes.seq(2)), (3, 2));
        changes.bump_where(|window| window == 2);
        assert_eq!((changes.seq(1), changes.seq(2)), (3, 3));
        // A window nobody counts for is not counted because it changed.
        changes.bump(7);
        assert_eq!(changes.seq(7), 1);
        changes.forget(1);
        changes.bump(1);
        assert_eq!(changes.seq(1), 1);
    }

    #[test]
    fn a_wait_ends_with_the_change_or_the_timeout() {
        let changes = Arc::new(Changes::default());
        let short = Duration::from_millis(20);
        // Already changed since: no waiting.
        assert_eq!(changes.seq(1), 1);
        assert!(matches!(changes.wait(1, 0, short), Ok(1)));
        assert!(matches!(
            changes.wait(1, 1, short),
            Err(Error::DesktopTimeout)
        ));
        // A window nobody counts for never changes.
        assert!(matches!(
            changes.wait(9, 0, short),
            Err(Error::DesktopTimeout)
        ));
        let other = changes.clone();
        let waiter = std::thread::spawn(move || other.wait(1, 1, Duration::from_secs(30)));
        // Another window's change wakes the waiter, which goes on waiting for its own.
        let _ = changes.seq(2);
        changes.bump(2);
        changes.bump(1);
        assert!(matches!(waiter.join(), Ok(Ok(2))));
    }

    #[test]
    fn a_tree_is_fresh_only_for_a_moment_and_until_the_window_changes() {
        let root = DesktopNode::new(Role::Window, "app");
        let mut tree = Tree::new(root, false, vec![7_u8], 4);
        assert!(tree.fresh(4));
        assert!(!tree.fresh(5));
        assert_eq!(
            (tree.elements.as_slice(), tree.truncated),
            (&[7][..], false)
        );
        assert_eq!(tree.root.name, "app");
        // As if it had been read a moment ago. (A clock that began later than that cannot say.)
        if let Some(earlier) = tree.read.checked_sub(CACHE_FRESH) {
            tree.read = earlier;
            assert!(!tree.fresh(4));
        }
    }

    #[test]
    fn windows_are_forgotten_when_idle_or_crowded_out() {
        let start = Instant::now();
        let at = |secs: u64| start + Duration::from_secs(secs);
        let used = [(1, at(0)), (2, at(10)), (3, at(200))];
        let now = at(CACHE_IDLE_SECS + 10);
        // Exactly the idle time is not yet too long.
        assert_eq!(idle(now, used.into_iter()), vec![1]);
        assert_eq!(
            idle(at(CACHE_IDLE_SECS), used.into_iter()),
            Vec::<u64>::new()
        );
        let mut both = idle(at(CACHE_IDLE_SECS + 11), used.into_iter());
        both.sort_unstable();
        assert_eq!(both, vec![1, 2]);

        assert_eq!(MAX_CACHED_WINDOWS, 3);
        assert_eq!(crowded_out(used[..2].iter().copied()), None);
        assert_eq!(crowded_out(used.into_iter()), Some(1));
        let used = [(1, at(30)), (2, at(10)), (3, at(20))];
        assert_eq!(crowded_out(used.into_iter()), Some(2));
    }
}

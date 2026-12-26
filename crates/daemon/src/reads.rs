//! Read-only database connections for the console's heavy list and usage reads.
//!
//! Every background loop and most handlers share one `Arc<Mutex<Database>>`. A read that waits
//! for that lock waits behind every write and every other read, so a busy machine (many chats
//! replying, the automation loop, an import) once kept the limits cards, the chat list and the
//! projects list waiting for most of a minute. SQLite in WAL mode lets any number of readers see
//! the last committed state while one connection writes, so these reads use connections of their
//! own and never touch the shared lock.
//!
//! The pool is tied to one shared handle. A handle with no file behind it (the in-memory
//! databases of tests) has no pool, and its reads take the shared lock as before.

use noyce_store::Database;
use std::any::Any;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex as StdMutex, PoisonError, Weak};
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

/// Idle read connections kept open per database; more open on demand and close after use.
const IDLE_READERS: usize = 4;

/// Reads from async callers that may run at once; the rest wait their turn, so a burst of heavy
/// list builds cannot take every core. A slot is held until the read ends, even if its caller
/// stops waiting. [`read_blocking`] takes no slot: its caller may already hold one.
const MAX_READS: usize = 8;

/// A total that took at least this long to read may be shown again after the database changed.
/// Quicker ones are simply read again.
const SLOW_TOTAL: Duration = Duration::from_millis(50);

/// The longest a total may be out of date. While agents work something is committed several
/// times a second, so a total valid only until the next commit was read again on every request.
const MAX_TOTAL_AGE: Duration = Duration::from_secs(60);

/// A slow total is kept for this many times as long as it took to read, up to
/// [`MAX_TOTAL_AGE`]: reading it again costs at most about a fiftieth of one core.
const KEEP_PER_READ: u32 = 50;

static READ_SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(MAX_READS);

struct Pool {
    path: PathBuf,
    idle: StdMutex<Vec<Database>>,
    kept: StdMutex<Option<Kept>>,
    /// One gate per total being asked for: a second window waits for the first one's answer.
    gates: StdMutex<HashMap<String, Arc<Mutex<()>>>>,
}

/// Results of [`kept`] reads and the connection that watches for changes.
struct Kept {
    watch: Database,
    /// Counts [`forget_totals`] calls, so a read that began before one is not kept after it.
    forgotten: u64,
    totals: HashMap<String, Total>,
}

/// One kept result, with the `data_version` and local hour it was read at.
struct Total {
    version: (i64, String),
    read_at: Instant,
    keep_for: Duration,
    value: Arc<dyn Any + Send + Sync>,
}

impl Total {
    fn is_good(&self, now: &(i64, String)) -> bool {
        self.version == *now || (self.version.1 == now.1 && self.read_at.elapsed() < self.keep_for)
    }
}

/// How long a total that took `took` to read may be shown after the database changed.
fn keep_for(took: Duration) -> Duration {
    if took < SLOW_TOTAL {
        return Duration::ZERO;
    }
    took.saturating_mul(KEEP_PER_READ).min(MAX_TOTAL_AGE)
}

impl Pool {
    fn take(&self) -> Option<Database> {
        let idle = self
            .idle
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop();
        idle.or_else(|| Database::open_read_only(&self.path).ok())
    }

    fn put(&self, db: Database) {
        let mut idle = self.idle.lock().unwrap_or_else(PoisonError::into_inner);
        if idle.len() < IDLE_READERS {
            idle.push(db);
        }
    }
}

type Registry = Vec<(Weak<Mutex<Database>>, Arc<Pool>)>;

static POOLS: LazyLock<StdMutex<Registry>> = LazyLock::new(|| StdMutex::new(Vec::new()));

/// Lets reads through `shared` use read-only connections to the database file at `path`.
pub(crate) fn register(shared: &Arc<Mutex<Database>>, path: PathBuf) {
    let mut pools = POOLS.lock().unwrap_or_else(PoisonError::into_inner);
    pools.retain(|(handle, _)| handle.strong_count() > 0 && handle.as_ptr() != Arc::as_ptr(shared));
    pools.push((
        Arc::downgrade(shared),
        Arc::new(Pool {
            path,
            idle: StdMutex::new(Vec::new()),
            kept: StdMutex::new(None),
            gates: StdMutex::new(HashMap::new()),
        }),
    ));
}

fn pool_for(shared: &Arc<Mutex<Database>>) -> Option<Arc<Pool>> {
    let pools = POOLS.lock().unwrap_or_else(PoisonError::into_inner);
    // A live weak handle to the same allocation is this very handle: the allocation cannot be
    // reused while a weak reference to it exists.
    pools
        .iter()
        .find(|(handle, _)| handle.as_ptr() == Arc::as_ptr(shared) && handle.strong_count() > 0)
        .map(|(_, pool)| Arc::clone(pool))
}

/// Runs `read` on a worker thread against a read-only connection, or against the shared handle
/// when it has no pool or a read connection cannot open. `read` must not write.
///
/// # Errors
/// Returns `None` if the worker thread stopped; otherwise whatever `read` returned.
pub(crate) async fn read<T, F>(shared: &Arc<Mutex<Database>>, read: F) -> Option<T>
where
    T: Send + 'static,
    F: FnOnce(&Database) -> T + Send + 'static,
{
    let shared = Arc::clone(shared);
    let slot = READ_SLOTS.acquire().await.ok()?;
    tokio::task::spawn_blocking(move || {
        let result = read_blocking(&shared, read);
        drop(slot);
        result
    })
    .await
    .ok()
}

/// The blocking form of [`read`], for code already on a worker thread.
pub(crate) fn read_blocking<T>(
    shared: &Arc<Mutex<Database>>,
    read: impl FnOnce(&Database) -> T,
) -> T {
    if let Some(pool) = pool_for(shared)
        && let Some(db) = pool.take()
    {
        let result = read(&db);
        pool.put(db);
        return result;
    }
    read(&shared.blocking_lock())
}

/// Like [`read`], for totals over the whole history (all-time project totals, 30-day spend)
/// that the console asks for on every refresh: a result is kept until the local hour changes
/// (`today` and `30d` move with the clock) or something is committed to the database, and one
/// that was slow to read for a little longer ([`keep_for`]), never more than a minute. Requests
/// for the same total at the same time share one read. `key` names the read and its arguments.
/// After a change the person must see at once, call [`forget_totals`].
pub(crate) async fn kept<T, F>(
    shared: &Arc<Mutex<Database>>,
    key: String,
    read: F,
) -> Option<Result<T, noyce_store::Error>>
where
    T: Clone + Send + Sync + 'static,
    F: FnOnce(&Database) -> Result<T, noyce_store::Error> + Send + 'static,
{
    let Some(pool) = pool_for(shared) else {
        return self::read(shared, read).await;
    };
    let gate = {
        let mut gates = pool.gates.lock().unwrap_or_else(PoisonError::into_inner);
        gates.retain(|_, gate| Arc::strong_count(gate) > 1);
        Arc::clone(gates.entry(key.clone()).or_default())
    };
    let _turn = gate.lock().await;
    // A kept total needs no read slot, so it does not queue behind the slow reads.
    let (known, key) = {
        let pool = Arc::clone(&pool);
        tokio::task::spawn_blocking(move || (pool.kept_total::<T>(&key), key))
            .await
            .ok()?
    };
    if let Some(value) = known {
        return Some(Ok(value));
    }
    self::read(shared, move |db| {
        let before = pool.version();
        let started = Instant::now();
        let value = read(db)?;
        if let Some(before) = before {
            pool.keep(key, before, started, Arc::new(value.clone()));
        }
        Ok(value)
    })
    .await
}

/// Drops every kept total, so the next request reads it again. For changes a person makes
/// themselves (archiving a project, setting a price) and expects to see right away.
pub(crate) fn forget_totals(shared: &Arc<Mutex<Database>>) {
    if let Some(pool) = pool_for(shared)
        && let Some(kept) = pool
            .kept
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_mut()
    {
        kept.forgotten += 1;
        kept.totals.clear();
    }
}

impl Pool {
    /// The database version and local hour now, as the watching connection sees them, and how
    /// often the totals were forgotten.
    fn version(&self) -> Option<((i64, String), u64)> {
        let mut held = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        if held.is_none() {
            *held = Some(Kept {
                watch: Database::open_read_only(&self.path).ok()?,
                forgotten: 0,
                totals: HashMap::new(),
            });
        }
        let hour = chrono::Local::now().format("%Y-%m-%d %H").to_string();
        let kept = held.as_ref()?;
        Some(((kept.watch.data_version().ok()?, hour), kept.forgotten))
    }

    fn kept_total<T: Clone + 'static>(&self, key: &str) -> Option<T> {
        let (now, _) = self.version()?;
        let held = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        let total = held.as_ref()?.totals.get(key)?;
        total
            .is_good(&now)
            .then(|| total.value.downcast_ref::<T>().cloned())?
    }

    fn keep(
        &self,
        key: String,
        (version, forgotten): ((i64, String), u64),
        read_at: Instant,
        value: Arc<dyn Any + Send + Sync>,
    ) {
        let mut held = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(kept) = held.as_mut().filter(|kept| kept.forgotten == forgotten) else {
            return;
        };
        let total = Total {
            keep_for: keep_for(read_at.elapsed()),
            version,
            read_at,
            value,
        };
        kept.totals.retain(|_, old| old.is_good(&total.version));
        kept.totals.insert(key, total);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::StatusCode;
    use tower::ServiceExt as _;

    fn file_database() -> (tempfile::TempDir, PathBuf, Arc<Mutex<Database>>) {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("state.db");
        let db = Database::open(&path).expect("db");
        (dir, path, Arc::new(Mutex::new(db)))
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn only_a_few_reads_run_at_once() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let (_dir, path, shared) = file_database();
        register(&shared, path);
        let running = Arc::new(AtomicUsize::new(0));
        let most = Arc::new(AtomicUsize::new(0));
        let reads = (0..MAX_READS * 3).map(|_| {
            let (running, most) = (Arc::clone(&running), Arc::clone(&most));
            read(&shared, move |_| {
                most.fetch_max(running.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                std::thread::sleep(std::time::Duration::from_millis(30));
                running.fetch_sub(1, Ordering::SeqCst);
            })
        });
        futures_util::future::join_all(reads).await;
        let most = most.load(Ordering::SeqCst);
        assert!((1..=MAX_READS).contains(&most), "{most} reads ran at once");
    }

    #[tokio::test]
    async fn reads_do_not_wait_for_the_shared_lock() {
        let (_dir, path, shared) = file_database();
        register(&shared, path);
        // Something holds the shared handle for a long time (an import, a slow loop).
        let held = Arc::clone(&shared).lock_owned().await;
        let read = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            read(&shared, |db| {
                db.list_projects().map(|projects| projects.len())
            }),
        )
        .await
        .expect("a pooled read must not queue behind the shared lock");
        assert_eq!(read.expect("worker").expect("query"), 0);
        drop(held);
    }

    #[tokio::test]
    async fn pooled_reads_see_what_the_shared_handle_committed() {
        let (_dir, path, shared) = file_database();
        register(&shared, path);
        shared
            .lock()
            .await
            .set_project_archived("p1", true)
            .expect("write");
        let archived = read(&shared, |db| db.archived_projects())
            .await
            .expect("worker")
            .expect("query");
        assert!(archived.contains("p1"));
    }

    #[tokio::test]
    async fn kept_totals_are_read_again_once_anything_is_committed() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let (_dir, path, shared) = file_database();
        register(&shared, path);
        let reads = Arc::new(AtomicUsize::new(0));
        let archived = || {
            let reads = Arc::clone(&reads);
            kept(&shared, "archived".to_owned(), move |db| {
                reads.fetch_add(1, Ordering::SeqCst);
                db.archived_projects().map(|projects| projects.len())
            })
        };
        assert_eq!(archived().await.expect("worker").expect("query"), 0);
        assert_eq!(archived().await.expect("worker").expect("query"), 0);
        assert_eq!(
            reads.load(Ordering::SeqCst),
            1,
            "kept until something changes"
        );
        shared
            .lock()
            .await
            .set_project_archived("p1", true)
            .expect("write");
        assert_eq!(archived().await.expect("worker").expect("query"), 1);
        assert_eq!(reads.load(Ordering::SeqCst), 2);
    }

    /// While agents work something is committed several times a second. A slow total is not read
    /// again for each of those, and a change the person made themselves still shows at once.
    #[tokio::test]
    async fn a_slow_total_outlives_a_commit_but_not_a_change_the_person_made() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let (_dir, path, shared) = file_database();
        register(&shared, path);
        let reads = Arc::new(AtomicUsize::new(0));
        let archived = || {
            let reads = Arc::clone(&reads);
            kept(&shared, "archived".to_owned(), move |db| {
                reads.fetch_add(1, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(200));
                db.archived_projects().map(|projects| projects.len())
            })
        };
        assert_eq!(archived().await.expect("worker").expect("query"), 0);
        for project in ["p1", "p2", "p3"] {
            shared
                .lock()
                .await
                .set_project_archived(project, true)
                .expect("write");
            assert_eq!(archived().await.expect("worker").expect("query"), 0);
        }
        assert_eq!(
            reads.load(Ordering::SeqCst),
            1,
            "one read for three commits"
        );
        forget_totals(&shared);
        assert_eq!(archived().await.expect("worker").expect("query"), 3);
        assert_eq!(reads.load(Ordering::SeqCst), 2);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn windows_that_ask_for_one_total_together_share_one_read() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let (_dir, path, shared) = file_database();
        register(&shared, path);
        let reads = Arc::new(AtomicUsize::new(0));
        let asked = (0..6).map(|_| {
            let reads = Arc::clone(&reads);
            kept(&shared, "slow".to_owned(), move |_| {
                std::thread::sleep(Duration::from_millis(100));
                Ok(reads.fetch_add(1, Ordering::SeqCst))
            })
        });
        for answer in futures_util::future::join_all(asked).await {
            assert_eq!(answer.expect("worker").expect("query"), 0);
        }
        assert_eq!(reads.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_total_is_never_more_than_a_minute_old() {
        assert_eq!(keep_for(Duration::from_millis(5)), Duration::ZERO);
        assert_eq!(keep_for(Duration::from_millis(100)), Duration::from_secs(5));
        assert_eq!(keep_for(Duration::from_secs(20)), Duration::from_secs(60));
    }

    #[tokio::test]
    async fn pooled_connections_refuse_writes() {
        let (_dir, path, shared) = file_database();
        register(&shared, path);
        let write = read(&shared, |db| db.set_project_archived("p1", true))
            .await
            .expect("worker");
        assert!(write.is_err(), "read connections are read-only");
    }

    /// The console's list refresh (chats, limits cards, today, projects) answers while the
    /// shared database lock is held, as it is during an import or a slow background step.
    #[tokio::test]
    async fn console_list_reads_answer_while_the_shared_lock_is_held() {
        use axum::body::Body;
        use axum::http::Request;

        let (_dir, path, shared) = file_database();
        register(&shared, path);
        let app = console(&shared);
        let held = Arc::clone(&shared).lock_owned().await;
        for uri in [
            "/api/v1/sessions?page=1&limit=100&include_subagents=true",
            "/api/v1/providers/overview",
            "/api/v1/report?range=today",
            "/api/v1/projects?range=all",
            "/api/v1/approvals",
            "/api/v1/activity/feed?needs_attention=true&limit=1",
            "/api/v1/activity/heatmap",
            "/api/v1/sessions/missing/chat",
            "/api/v1/sessions/missing/queue",
        ] {
            let request = Request::builder()
                .uri(uri)
                .header("Host", "127.0.0.1:41738")
                .header("Authorization", "Bearer reads-test")
                .body(Body::empty())
                .expect("request");
            let response = tokio::time::timeout(
                std::time::Duration::from_secs(10),
                app.clone().oneshot(request),
            )
            .await;
            assert!(
                response.is_ok(),
                "{uri} waited for the shared database lock"
            );
            let response = response.expect("answered").expect("response");
            assert_eq!(response.status(), StatusCode::OK, "{uri}");
        }
        drop(held);
    }

    fn console(shared: &Arc<Mutex<Database>>) -> axum::Router {
        crate::api::build_router(crate::api::AppState {
            db: Arc::clone(shared),
            bearer_token: "reads-test".to_owned(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        })
    }

    async fn ask(app: axum::Router, method: &str, uri: &str, body: &str) -> StatusCode {
        let request = axum::http::Request::builder()
            .method(method)
            .uri(uri)
            .header("Host", "127.0.0.1:41738")
            .header("Authorization", "Bearer reads-test")
            .header("Content-Type", "application/json")
            .body(axum::body::Body::from(body.to_owned()))
            .expect("request");
        app.oneshot(request).await.expect("response").status()
    }

    /// A chat whose folder is on a disk that takes seconds to answer (WSL, a network drive): what
    /// asks that disk must hold up neither the shared lock nor the approvals an agent waits for.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_slow_disk_holds_up_neither_the_shared_lock_nor_approvals() {
        use std::time::{Duration, Instant};
        const SOON: Duration = Duration::from_secs(1);
        let (dir, path, shared) = file_database();
        register(&shared, path);
        // See `workspace_files::is_folder`: a folder of this name answers after two seconds.
        let folder = dir.path().join("slow-disk");
        std::fs::create_dir(&folder).expect("folder");
        let git = std::process::Command::new("git")
            .args(["init", "-q"])
            .arg(&folder)
            .status();
        assert!(git.expect("git").success());
        shared
            .lock()
            .await
            .save_conversation_launch(
                "codex:slow-disk",
                "codex",
                folder.to_str().expect("path"),
                None,
            )
            .expect("launch");
        let app = console(&shared);
        let waiting = crate::approvals::global()
            .create("codex", "codex:slow-disk", "Bash", "ls", 60)
            .expect("approval");
        let decision = format!("/api/v1/approvals/{}/decision", waiting.id);
        for (method, uri, body) in [
            ("GET", "/api/v1/sessions/codex:slow-disk/artifacts", ""),
            ("GET", "/api/v1/sessions/codex:slow-disk/changes", ""),
            (
                "POST",
                "/api/v1/approvals",
                r#"{"agent":"codex","session_id":"codex:slow-disk","tool":"Bash","summary":"ls"}"#,
            ),
            (
                "POST",
                decision.as_str(),
                r#"{"decision":"allow","scope":"project"}"#,
            ),
        ] {
            let (router, uri_owned, body) = (app.clone(), uri.to_owned(), body.to_owned());
            let slow = tokio::spawn(async move { ask(router, method, &uri_owned, &body).await });
            tokio::time::sleep(Duration::from_millis(300)).await;
            let began = Instant::now();
            assert_eq!(
                ask(app.clone(), "GET", "/api/v1/approvals", "").await,
                StatusCode::OK
            );
            assert!(began.elapsed() < SOON, "{uri} held up the approvals");
            let began = Instant::now();
            drop(shared.lock().await);
            assert!(began.elapsed() < SOON, "{uri} held the shared lock");
            assert!(!slow.is_finished(), "{uri} did not ask the slow disk");
            let status = slow.await.expect("answered");
            assert!(status.is_success(), "{uri}: {status}");
        }
        for item in crate::approvals::global().pending() {
            if item.session_id == "codex:slow-disk" {
                crate::approvals::global().cancel(&item.id);
            }
        }
    }

    #[tokio::test]
    async fn approvals_do_not_queue_with_the_heavy_reads() {
        let (_dir, path, shared) = file_database();
        register(&shared, path);
        let every_slot = u32::try_from(MAX_READS).expect("slots");
        let taken = READ_SLOTS.acquire_many(every_slot).await.expect("slots");
        let answer = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            ask(console(&shared), "GET", "/api/v1/approvals", ""),
        )
        .await;
        drop(taken);
        assert_eq!(answer.expect("approvals waited"), StatusCode::OK);
    }

    #[tokio::test]
    async fn an_unregistered_handle_reads_through_the_shared_lock() {
        let shared = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
        shared
            .lock()
            .await
            .set_project_archived("p1", true)
            .expect("write");
        let archived = read(&shared, |db| db.archived_projects())
            .await
            .expect("worker")
            .expect("query");
        assert!(archived.contains("p1"));
    }
}

//! The request lane of one Remote link. Every phone request runs on its own task so one slow
//! request (a git command, a transcript read, a launch) never delays the next frame, a terminal
//! keystroke or a screen read. Only the orderings that must hold are kept: keystrokes of one
//! terminal, and prompts, queue commands and approvals of one chat, each run one after another.
//! Everything else runs at once, bounded by a cap that queues instead of running inline.
//! Submitting never waits, so the connection loop can always keep reading frames.

use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::mpsc;
use tokio::task::JoinSet;

/// Requests of one link that may run at the same time, apart from latency-critical ones.
pub(crate) const MAX_CONCURRENT_BULK: usize = 16;
/// Requests of one link that may wait (for a slot or an earlier request of their chat).
pub(crate) const MAX_WAITING: usize = 256;

pub(crate) type Handler = Arc<dyn Fn(Value) -> BoxFuture<'static, Value> + Send + Sync>;

/// The two ways back to the phone. Priority frames (terminal acks, screens, output, approvals)
/// are always written before bulk replies.
#[derive(Clone)]
pub(crate) struct Replies {
    pub(crate) priority: mpsc::Sender<Value>,
    pub(crate) bulk: mpsc::Sender<Value>,
}

/// Priority frames written in a row before one waiting bulk reply gets a turn.
pub(crate) const PRIORITY_BURST: u32 = 8;

/// Next frame to write: priority first, but after `PRIORITY_BURST` priority frames in a row one
/// waiting bulk reply goes out, so a busy terminal cannot starve every other answer. `streak`
/// carries the run length between calls. `None` once both channels are closed.
pub(crate) async fn next_outbound(
    priority: &mut mpsc::Receiver<Value>,
    bulk: &mut mpsc::Receiver<Value>,
    streak: &mut u32,
) -> Option<Value> {
    if *streak >= PRIORITY_BURST
        && let Ok(value) = bulk.try_recv()
    {
        *streak = 0;
        return Some(value);
    }
    tokio::select! {
        biased;
        value = priority.recv() => match value {
            Some(value) => {
                *streak += 1;
                Some(value)
            }
            None => bulk.recv().await,
        },
        value = bulk.recv() => match value {
            Some(value) => {
                *streak = 0;
                Some(value)
            }
            None => priority.recv().await,
        },
    }
}

/// Queues a reply from the connection loop without ever waiting. The loop is the only reader of
/// these channels, so awaiting a send there would deadlock once the channel is full. A full
/// channel hands the reply to a short task that waits for room instead.
pub(crate) fn send_detached(channel: &mpsc::Sender<Value>, value: Value) {
    match channel.try_send(value) {
        Ok(()) | Err(mpsc::error::TrySendError::Closed(_)) => {}
        Err(mpsc::error::TrySendError::Full(value)) => {
            let channel = channel.clone();
            tokio::spawn(async move {
                let _ = channel.send(value).await;
            });
        }
    }
}

fn is_priority(kind: &str) -> bool {
    matches!(
        kind,
        "terminal_input" | "terminal_screen" | "approval" | "approvals"
    )
}

/// The queue a request must wait in, so requests that share it keep their order. Approvals
/// carry the approval's own id, not a chat, so they run at once instead of sharing one queue.
fn order_key(kind: &str, session: Option<&str>) -> Option<String> {
    let session = session.unwrap_or_default();
    match kind {
        "terminal_input" => Some(format!("terminal:{session}")),
        "prompt" | "send_now" | "send_all" => Some(format!("chat:{session}")),
        _ => None,
    }
}

/// Requests that name their chat or terminal; one without it is refused up front rather than
/// sharing a queue with every other nameless request.
fn needs_session(kind: &str) -> bool {
    matches!(kind, "terminal_input" | "prompt" | "send_now" | "send_all")
}

/// Latency-critical requests without an order key that may run at once; more are refused.
pub(crate) const MAX_KEYLESS_PRIORITY: usize = 32;

struct Job {
    request: Value,
    kind: Value,
    request_id: Option<Value>,
    key: Option<String>,
    priority: bool,
}

/// What a running task holds, so its slot or queue can move on when it ends, however it ends.
struct Slot {
    key: Option<String>,
    counted: bool,
    keyless_priority: bool,
}

pub(crate) struct Lane {
    tasks: JoinSet<()>,
    slots: HashMap<tokio::task::Id, Slot>,
    handler: Handler,
    replies: Replies,
    running_bulk: usize,
    running_keyless_priority: usize,
    /// Queues of ordered requests; an entry exists while one of its requests runs.
    keyed: HashMap<String, VecDeque<Job>>,
    /// Unordered bulk requests waiting for a slot.
    waiting: VecDeque<Job>,
    queued: usize,
}

impl Lane {
    pub(crate) fn new(handler: Handler, replies: Replies) -> Self {
        Self {
            tasks: JoinSet::new(),
            slots: HashMap::new(),
            handler,
            replies,
            running_bulk: 0,
            running_keyless_priority: 0,
            keyed: HashMap::new(),
            waiting: VecDeque::new(),
            queued: 0,
        }
    }

    #[cfg(test)]
    pub(crate) fn is_idle(&self) -> bool {
        self.tasks.is_empty()
    }

    /// Accepts one request. Never waits.
    pub(crate) fn submit(&mut self, request: Value) {
        let kind = request.get("type").cloned().unwrap_or(Value::Null);
        let kind_str = kind.as_str().unwrap_or_default().to_owned();
        let session = request
            .get("session_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|id| !id.is_empty());
        let missing_session = needs_session(&kind_str) && session.is_none();
        let job = Job {
            request_id: request
                .get("request_id")
                .filter(|id| id.is_string())
                .cloned(),
            key: order_key(&kind_str, session),
            priority: is_priority(&kind_str),
            kind,
            request,
        };
        if missing_session {
            return self.refuse(job, "Choose a conversation first.");
        }
        if let Some(key) = job.key.clone() {
            if let Some(queue) = self.keyed.get_mut(&key) {
                if self.queued >= MAX_WAITING {
                    return self.reject(job);
                }
                self.queued += 1;
                queue.push_back(job);
            } else {
                self.keyed.insert(key, VecDeque::new());
                self.start(job);
            }
        } else if job.priority {
            if self.running_keyless_priority >= MAX_KEYLESS_PRIORITY {
                self.reject(job);
            } else {
                self.start(job);
            }
        } else if self.running_bulk < MAX_CONCURRENT_BULK {
            self.start(job);
        } else if self.queued >= MAX_WAITING {
            self.reject(job);
        } else {
            self.queued += 1;
            self.waiting.push_back(job);
        }
    }

    /// Answers a request the lane has no room for, without running it.
    fn reject(&mut self, job: Job) {
        self.refuse(job, "The desktop is busy. Try again in a moment.");
    }

    fn refuse(&mut self, job: Job, message: &'static str) {
        let replies = self.replies.clone();
        let handle = self.tasks.spawn(async move {
            let mut reply = json!({
                "type": "error",
                "request_type": job.kind,
                "message": message
            });
            if let Some(id) = job.request_id {
                reply["request_id"] = id;
            }
            let _ = replies.bulk.send(reply).await;
        });
        self.slots.insert(
            handle.id(),
            Slot {
                key: None,
                counted: false,
                keyless_priority: false,
            },
        );
    }

    fn start(&mut self, job: Job) {
        let counted = job.key.is_none() && !job.priority;
        let keyless_priority = job.key.is_none() && job.priority;
        if counted {
            self.running_bulk += 1;
        }
        if keyless_priority {
            self.running_keyless_priority += 1;
        }
        let key = job.key.clone();
        let handler = Arc::clone(&self.handler);
        let replies = self.replies.clone();
        let handle = self.tasks.spawn(async move {
            let began = Instant::now();
            let mut response = std::panic::AssertUnwindSafe(handler(job.request))
                .catch_unwind()
                .await
                .unwrap_or_else(|_| json!({"type": "error", "message": "The desktop could not answer that request."}));
            tracing::debug!(
                request = job.kind.as_str().unwrap_or("?"),
                ms = began.elapsed().as_millis() as u64,
                "remote request dispatched"
            );
            if response.get("type").and_then(Value::as_str) == Some("error") {
                response["request_type"] = job.kind;
            }
            if let Some(id) = job.request_id {
                response["request_id"] = id;
            }
            let lane = if job.priority {
                &replies.priority
            } else {
                &replies.bulk
            };
            let _ = lane.send(response).await;
        });
        self.slots.insert(
            handle.id(),
            Slot {
                key,
                counted,
                keyless_priority,
            },
        );
    }

    /// Waits for one task to end and starts whatever it was holding back. Pending forever
    /// while nothing runs, so it can sit in a `select!` arm.
    pub(crate) async fn settle(&mut self) {
        let Some(done) = self.tasks.join_next_with_id().await else {
            return std::future::pending().await;
        };
        // A task that ended abnormally still frees its slot and its queue.
        let id = match done {
            Ok((id, ())) => id,
            Err(error) => error.id(),
        };
        let Some(slot) = self.slots.remove(&id) else {
            return;
        };
        if slot.keyless_priority {
            self.running_keyless_priority = self.running_keyless_priority.saturating_sub(1);
        }
        if slot.counted {
            self.running_bulk = self.running_bulk.saturating_sub(1);
            if let Some(next) = self.waiting.pop_front() {
                self.queued -= 1;
                self.start(next);
            }
        }
        if let Some(key) = slot.key {
            match self.keyed.get_mut(&key).and_then(VecDeque::pop_front) {
                Some(next) => {
                    self.queued -= 1;
                    self.start(next);
                }
                None => {
                    self.keyed.remove(&key);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex as StdMutex;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    struct Rig {
        lane: Lane,
        priority: mpsc::Receiver<Value>,
        bulk: mpsc::Receiver<Value>,
    }

    fn rig(handler: Handler) -> Rig {
        let (p, priority) = mpsc::channel(64);
        let (b, bulk) = mpsc::channel(64);
        Rig {
            lane: Lane::new(
                handler,
                Replies {
                    priority: p,
                    bulk: b,
                },
            ),
            priority,
            bulk,
        }
    }

    /// Runs the lane's bookkeeping in the background like the connection loop does.
    async fn pump(lane: &mut Lane, ms: u64) {
        let _ = tokio::time::timeout(Duration::from_millis(ms), async {
            loop {
                lane.settle().await;
            }
        })
        .await;
    }

    fn fake() -> (Handler, Arc<StdMutex<Vec<String>>>) {
        let log = Arc::new(StdMutex::new(Vec::new()));
        let seen = Arc::clone(&log);
        let handler: Handler = Arc::new(move |request: Value| {
            let seen = Arc::clone(&seen);
            Box::pin(async move {
                let kind = request["type"].as_str().unwrap_or("").to_owned();
                let n = request["n"].as_u64().unwrap_or(0);
                match kind.as_str() {
                    "slow" => tokio::time::sleep(Duration::from_secs(5)).await,
                    // Earlier requests take longer, so only real ordering keeps them in sequence.
                    _ => {
                        tokio::time::sleep(Duration::from_millis(30u64.saturating_sub(n * 5))).await
                    }
                }
                seen.lock().unwrap().push(
                    format!("{kind}:{}", request["session_id"].as_str().unwrap_or(""))
                        + &format!(":{n}"),
                );
                json!({"type": format!("{kind}_ack"), "n": n})
            })
        });
        (handler, log)
    }

    #[tokio::test]
    async fn slow_request_does_not_delay_terminal_replies() {
        let (handler, _) = fake();
        let mut rig = rig(handler);
        rig.lane.submit(json!({"type": "slow", "request_id": "s"}));
        let began = Instant::now();
        rig.lane.submit(
            json!({"type": "terminal_input", "session_id": "t", "n": 5, "request_id": "a"}),
        );
        rig.lane.submit(
            json!({"type": "terminal_screen", "session_id": "t", "n": 5, "request_id": "b"}),
        );
        pump(&mut rig.lane, 150).await;
        let first = rig.priority.try_recv().expect("input ack");
        let second = rig.priority.try_recv().expect("screen reply");
        assert!(began.elapsed() < Duration::from_millis(200));
        assert_eq!(first["request_id"], "a");
        assert_eq!(second["request_id"], "b");
        assert!(rig.bulk.try_recv().is_err());
    }

    #[tokio::test]
    async fn slow_requests_filling_the_cap_queue_instead_of_blocking() {
        let (handler, _) = fake();
        let mut rig = rig(handler);
        for _ in 0..MAX_CONCURRENT_BULK + 5 {
            rig.lane.submit(json!({"type": "slow"}));
        }
        rig.lane
            .submit(json!({"type": "terminal_input", "session_id": "t", "n": 5}));
        pump(&mut rig.lane, 100).await;
        assert_eq!(
            rig.priority.try_recv().unwrap()["type"],
            "terminal_input_ack"
        );
        assert_eq!(rig.lane.waiting.len(), 5);
    }

    #[tokio::test]
    async fn overflow_is_refused_with_an_error_and_never_blocks() {
        let (handler, _) = fake();
        let mut rig = rig(handler);
        for _ in 0..MAX_CONCURRENT_BULK + MAX_WAITING + 3 {
            rig.lane.submit(json!({"type": "slow", "request_id": "x"}));
        }
        pump(&mut rig.lane, 100).await;
        let mut busy = 0;
        while let Ok(reply) = rig.bulk.try_recv() {
            assert_eq!(reply["type"], "error");
            busy += 1;
        }
        assert_eq!(busy, 3);
    }

    #[tokio::test]
    async fn terminal_input_keeps_order_per_terminal() {
        let (handler, log) = fake();
        let mut rig = rig(handler);
        for n in 0..5 {
            rig.lane
                .submit(json!({"type": "terminal_input", "session_id": "a", "n": n}));
            rig.lane
                .submit(json!({"type": "terminal_input", "session_id": "b", "n": n}));
        }
        pump(&mut rig.lane, 400).await;
        let log = log.lock().unwrap();
        for id in ["a", "b"] {
            let order: Vec<_> = log
                .iter()
                .filter(|e| e.contains(&format!(":{id}:")))
                .cloned()
                .collect();
            let expected: Vec<_> = (0..5).map(|n| format!("terminal_input:{id}:{n}")).collect();
            assert_eq!(order, expected);
        }
        // The two terminals ran side by side: not strictly all of a, then all of b.
        assert_ne!(log[4], "terminal_input:a:4");
    }

    #[tokio::test]
    async fn chat_requests_keep_order_per_chat() {
        let (handler, log) = fake();
        let mut rig = rig(handler);
        for (n, kind) in ["prompt", "send_now", "send_now", "send_all", "prompt"]
            .iter()
            .enumerate()
        {
            rig.lane
                .submit(json!({"type": kind, "session_id": "c", "n": n}));
        }
        rig.lane
            .submit(json!({"type": "prompt", "session_id": "other", "n": 0}));
        pump(&mut rig.lane, 400).await;
        let log = log.lock().unwrap();
        let order: Vec<_> = log.iter().filter(|e| e.contains(":c:")).cloned().collect();
        assert_eq!(
            order,
            [
                "prompt:c:0",
                "send_now:c:1",
                "send_now:c:2",
                "send_all:c:3",
                "prompt:c:4"
            ]
        );
    }

    #[tokio::test]
    async fn priority_frames_overtake_queued_bulk_replies() {
        let (p, mut priority) = mpsc::channel(8);
        let (b, mut bulk) = mpsc::channel(8);
        for n in 0..3 {
            b.send(json!({"type": "bulk", "n": n})).await.unwrap();
        }
        p.send(json!({"type": "terminal_input_ack"})).await.unwrap();
        p.send(json!({"type": "terminal_output"})).await.unwrap();
        let mut order = Vec::new();
        for _ in 0..5 {
            order.push(
                next_outbound(&mut priority, &mut bulk, &mut 0)
                    .await
                    .unwrap()["type"]
                    .as_str()
                    .unwrap()
                    .to_owned(),
            );
        }
        assert_eq!(
            order,
            [
                "terminal_input_ack",
                "terminal_output",
                "bulk",
                "bulk",
                "bulk"
            ]
        );
    }

    #[tokio::test]
    async fn continuous_priority_frames_still_let_bulk_replies_through() {
        let (p, mut priority) = mpsc::channel(64);
        let (b, mut bulk) = mpsc::channel(8);
        for _ in 0..40 {
            p.send(json!({"type": "terminal_output"})).await.unwrap();
        }
        b.send(json!({"type": "bulk"})).await.unwrap();
        let mut streak = 0;
        let mut position = None;
        for n in 0..41 {
            let frame = next_outbound(&mut priority, &mut bulk, &mut streak)
                .await
                .unwrap();
            if frame["type"] == "bulk" {
                position = Some(n);
                break;
            }
        }
        let position = position.expect("bulk reply was starved");
        assert!(
            position <= PRIORITY_BURST as usize,
            "bulk came at {position}"
        );
    }

    #[tokio::test]
    async fn detached_send_never_waits_on_a_full_channel() {
        let (tx, mut rx) = mpsc::channel(1);
        tx.send(json!({"n": 0})).await.unwrap();
        // Nobody reads yet: an awaited send here would hang this test.
        send_detached(&tx, json!({"n": 1}));
        assert_eq!(rx.recv().await.unwrap()["n"], 0);
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(1), rx.recv())
                .await
                .expect("queued reply arrives once there is room")
                .unwrap()["n"],
            1
        );
    }

    #[tokio::test]
    async fn approvals_do_not_share_one_queue() {
        let (handler, log) = fake();
        let mut rig = rig(handler);
        for n in 0..4 {
            rig.lane
                .submit(json!({"type": "approval", "id": format!("a{n}"), "n": n}));
        }
        pump(&mut rig.lane, 60).await;
        // All four run side by side: the first (slowest) does not hold back the rest.
        assert_eq!(log.lock().unwrap().len(), 4);
        assert!(rig.lane.keyed.is_empty());
    }

    #[tokio::test]
    async fn requests_without_a_session_are_refused_up_front() {
        let (handler, log) = fake();
        let mut rig = rig(handler);
        for kind in ["terminal_input", "prompt", "send_now", "send_all"] {
            rig.lane.submit(json!({"type": kind, "request_id": kind}));
        }
        pump(&mut rig.lane, 60).await;
        assert!(log.lock().unwrap().is_empty());
        for _ in 0..4 {
            let reply = rig.bulk.try_recv().expect("refusal");
            assert_eq!(reply["type"], "error");
            assert_eq!(reply["message"], "Choose a conversation first.");
        }
    }

    #[tokio::test]
    async fn keyless_priority_requests_are_capped() {
        let (handler, _) = fake();
        let mut rig = rig(handler);
        for _ in 0..MAX_KEYLESS_PRIORITY + 3 {
            rig.lane
                .submit(json!({"type": "terminal_screen", "request_id": "x"}));
        }
        // Not pumped: they all still run, so only the cap decides.
        let _ = tokio::time::timeout(Duration::from_millis(5), std::future::pending::<()>()).await;
        let mut busy = 0;
        while let Ok(reply) = rig.bulk.try_recv() {
            assert_eq!(reply["type"], "error");
            busy += 1;
        }
        assert_eq!(busy, 3);
    }

    #[tokio::test]
    async fn an_aborted_task_still_releases_its_key() {
        let handler: Handler = Arc::new(|request: Value| {
            Box::pin(async move {
                if request["n"] == 0 {
                    tokio::time::sleep(Duration::from_secs(60)).await;
                }
                json!({"type": "ok", "n": request["n"]})
            })
        });
        let mut rig = rig(handler);
        rig.lane
            .submit(json!({"type": "prompt", "session_id": "c", "n": 0}));
        rig.lane
            .submit(json!({"type": "prompt", "session_id": "c", "n": 1}));
        rig.lane.tasks.abort_all();
        pump(&mut rig.lane, 100).await;
        let reply = rig.priority.try_recv().or_else(|_| rig.bulk.try_recv());
        assert_eq!(reply.expect("queued request ran")["n"], 1);
    }

    #[tokio::test]
    async fn closing_the_room_mid_request_leaks_no_task() {
        struct Flag(Arc<AtomicBool>);
        impl Drop for Flag {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        let dropped = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&dropped);
        let handler: Handler = Arc::new(move |_| {
            let guard = Flag(Arc::clone(&flag));
            Box::pin(async move {
                let _guard = guard;
                tokio::time::sleep(Duration::from_secs(60)).await;
                json!({})
            })
        });
        let mut rig = rig(handler);
        rig.lane.submit(json!({"type": "sessions"}));
        rig.lane
            .submit(json!({"type": "prompt", "session_id": "c"}));
        rig.lane
            .submit(json!({"type": "prompt", "session_id": "c"}));
        pump(&mut rig.lane, 50).await;
        assert!(!rig.lane.is_idle());
        drop(rig);
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(dropped.load(Ordering::SeqCst));
    }
}

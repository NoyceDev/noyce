//! Remote terminal push streaming (`terminal_subscribe` / `terminal_unsubscribe`) and
//! per-terminal ordered input routing.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, Stream, StreamExt};
use serde_json::{Value, json};
use tokio::sync::{Mutex, mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Message as WsMessage;

use noyce_core::file_preview::encode_base64;
use noyce_store::Database;

/// Coalescing window for PTY output bursts pushed over Remote (30-50 ms).
pub(crate) const COALESCE_WINDOW: Duration = Duration::from_millis(40);
/// Terminals one phone may stream at once; a further subscribe is refused.
pub(crate) const MAX_SUBSCRIPTIONS: usize = 8;
/// How long connecting to a terminal's stream, or waiting for the database, may take.
const PREPARE_TIMEOUT: Duration = Duration::from_secs(10);
/// Maximum raw bytes per `terminal_output` frame so large bursts stay bounded and chunk cleanly.
pub(crate) const MAX_COALESCE_BYTES: usize = 32 * 1024;

/// Encodes raw terminal bytes into a `terminal_output` frame using standard base64.
pub(crate) fn encode_output_frame(session_id: &str, bytes: &[u8]) -> Value {
    json!({
        "type": "terminal_output",
        "session_id": session_id,
        "data_b64": encode_base64(bytes),
    })
}

async fn flush_buffer(session_id: &str, buf: &mut Vec<u8>, outgoing: &mpsc::Sender<Value>) -> bool {
    if buf.is_empty() {
        return true;
    }
    for chunk in buf.chunks(MAX_COALESCE_BYTES) {
        if outgoing
            .send(encode_output_frame(session_id, chunk))
            .await
            .is_err()
        {
            buf.clear();
            return false;
        }
    }
    buf.clear();
    true
}

/// Reads raw byte chunks from `stream`, coalesces them over `coalesce_window`, and pushes
/// base64 `terminal_output` frames to `outgoing` until cancelled or the stream ends.
pub(crate) async fn forward_pty_stream<S, E>(
    session_id: String,
    mut stream: S,
    outgoing: mpsc::Sender<Value>,
    mut cancel: watch::Receiver<bool>,
    coalesce_window: Duration,
) where
    S: Stream<Item = Result<Vec<u8>, E>> + Unpin,
{
    let mut buf = Vec::new();
    let mut deadline: Option<Pin<Box<tokio::time::Sleep>>> = None;

    loop {
        if *cancel.borrow() {
            break;
        }
        tokio::select! {
            biased;
            res = cancel.changed() => {
                if res.is_err() || *cancel.borrow() {
                    break;
                }
            }
            () = async {
                if let Some(sleep) = deadline.as_mut() {
                    sleep.await;
                }
            }, if deadline.is_some() => {
                deadline = None;
                if !flush_buffer(&session_id, &mut buf, &outgoing).await {
                    break;
                }
            }
            item = stream.next() => {
                match item {
                    Some(Ok(chunk)) => {
                        if chunk.is_empty() {
                            continue;
                        }
                        buf.extend_from_slice(&chunk);
                        if buf.len() >= MAX_COALESCE_BYTES {
                            deadline = None;
                            if !flush_buffer(&session_id, &mut buf, &outgoing).await {
                                break;
                            }
                        } else if deadline.is_none() {
                            deadline = Some(Box::pin(tokio::time::sleep(coalesce_window)));
                        }
                    }
                    Some(Err(_)) | None => {
                        let _ = flush_buffer(&session_id, &mut buf, &outgoing).await;
                        break;
                    }
                }
            }
        }
    }
}

struct SubscriptionEntry {
    cancel: watch::Sender<bool>,
    task: JoinHandle<()>,
}

/// Tracks active `terminal_subscribe` tasks for one Remote connection and cleans them up on
/// unsubscribe, session end, or room close (`Drop`).
pub(crate) struct TerminalSubscriptions {
    active: HashMap<String, SubscriptionEntry>,
    /// Latest subscribe token per session. A subscribe that is still preparing installs only
    /// while its token is the latest, so an unsubscribe (or a newer subscribe) cancels it.
    generations: HashMap<String, u64>,
    next_token: u64,
}

impl TerminalSubscriptions {
    pub(crate) fn new() -> Self {
        Self {
            active: HashMap::new(),
            generations: HashMap::new(),
            next_token: 0,
        }
    }

    #[cfg(test)]
    pub(crate) fn active_count(&self) -> usize {
        self.active.len()
    }

    pub(crate) fn prune_finished(&mut self) {
        let generations = &mut self.generations;
        self.active.retain(|id, entry| {
            let alive = !entry.task.is_finished();
            if !alive {
                generations.remove(id);
            }
            alive
        });
    }

    /// True when a subscribe for `session_id` would be one more than a phone may hold.
    pub(crate) fn at_capacity(&mut self, session_id: &str) -> bool {
        self.prune_finished();
        !self.generations.contains_key(session_id) && self.generations.len() >= MAX_SUBSCRIPTIONS
    }

    /// Forgets a subscribe that came to nothing, so it stops counting against the cap.
    fn forget(&mut self, session_id: &str, token: u64) {
        if self.generations.get(session_id) == Some(&token) && !self.active.contains_key(session_id)
        {
            self.generations.remove(session_id);
        }
    }

    pub(crate) fn subscribe_with_stream<S, E>(
        &mut self,
        session_id: String,
        stream: S,
        outgoing: mpsc::Sender<Value>,
        coalesce_window: Duration,
    ) where
        S: Stream<Item = Result<Vec<u8>, E>> + Send + Unpin + 'static,
        E: Send + 'static,
    {
        self.prune_finished();
        let token = self.generations.get(&session_id).copied();
        self.unsubscribe(&session_id);
        if let Some(token) = token {
            self.generations.insert(session_id.clone(), token);
        }
        let (cancel_tx, cancel_rx) = watch::channel(false);
        let id = session_id.clone();
        let task = tokio::spawn(async move {
            forward_pty_stream(id, stream, outgoing, cancel_rx, coalesce_window).await;
        });
        self.active.insert(
            session_id,
            SubscriptionEntry {
                cancel: cancel_tx,
                task,
            },
        );
    }

    /// Starts a subscribe for `session_id` and returns its token. Any earlier pending one is stale.
    pub(crate) fn begin(&mut self, session_id: &str) -> u64 {
        self.next_token += 1;
        self.generations
            .insert(session_id.to_owned(), self.next_token);
        self.next_token
    }

    /// Cancels a pending subscribe by making its token stale.
    pub(crate) fn cancel_pending(&mut self, session_id: &str) {
        self.generations.remove(session_id);
    }

    pub(crate) fn unsubscribe(&mut self, session_id: &str) -> bool {
        self.cancel_pending(session_id);
        let Some(entry) = self.active.remove(session_id) else {
            return false;
        };
        let _ = entry.cancel.send(true);
        if !entry.task.is_finished() {
            entry.task.abort();
        }
        true
    }
}

impl Drop for TerminalSubscriptions {
    fn drop(&mut self) {
        for (_, entry) in self.active.drain() {
            let _ = entry.cancel.send(true);
            if !entry.task.is_finished() {
                entry.task.abort();
            }
        }
    }
}

/// Resolves the active PTY `SessionRecord` for an agent chat or workspace shell id.
pub(crate) async fn resolve_terminal_host(
    db: &Arc<Mutex<Database>>,
    id: &str,
) -> Result<noyce_pty::SessionRecord, Value> {
    let hosted = noyce_pty::list_active_sessions();
    let host = {
        let Ok(guard) = tokio::time::timeout(PREPARE_TIMEOUT, db.lock()).await else {
            return Err(
                json!({"type": "error", "message": "The desktop is busy. Try again in a moment."}),
            );
        };
        let sessions = crate::remote::binding_sessions(&guard, &[id], &hosted).unwrap_or_default();
        crate::remote::conversation_host(&guard, id, &sessions, &hosted)
            .ok()
            .flatten()
            .cloned()
    };
    let host = host.or_else(|| {
        hosted
            .iter()
            .find(|h| {
                h.session_id == id
                    && (h.agent == "generic-cli"
                        || (h.agent == "terminal" && id.starts_with("workspace-terminal-")))
            })
            .cloned()
    });
    host.filter(|host| {
        matches!(
            host.agent.as_str(),
            "claude-code"
                | "claude"
                | "codex"
                | "antigravity"
                | "agy"
                | "acp"
                | "terminal"
                | "generic-cli"
        )
    })
    .ok_or_else(|| json!({"type": "error", "message": no_terminal_message(id)}))
}

/// Why a chat has no terminal to show: an SSH agent that is detached keeps running on its
/// machine and comes back with Reattach; any other agent is not running in Noyce.
pub(crate) fn no_terminal_message(id: &str) -> &'static str {
    if crate::ssh_remote::is_ssh_session_id(id) {
        "This agent is detached from its machine. It keeps running there. Press Reattach to see its terminal."
    } else {
        "The terminal is available while the agent runs in Noyce. Use Continue in Noyce to start it here."
    }
}

/// A terminal stream connected off the connection loop, ready to be installed on it.
pub(crate) type PtyByteStream = std::pin::Pin<Box<dyn Stream<Item = Result<Vec<u8>, ()>> + Send>>;

/// The outcome of preparing a `terminal_subscribe`: the reply for the phone and, when it
/// succeeded, the stream to push from.
pub(crate) struct PreparedSubscribe {
    pub(crate) reply: Value,
    pub(crate) stream: Option<(String, PtyByteStream)>,
    /// The chat this was for, so a failed prepare can stop counting against the cap.
    pub(crate) session: Option<String>,
}

/// Does all the database and network work of `terminal_subscribe` (host lookup, connecting to
/// the PTY stream, the first resize). It owns no connection state, so it runs on its own task and
/// hands the result back to the loop, which only installs it. A request with `after` (the cursor
/// of the phone's last `terminal_screen`) also gets every byte written since that cursor, so
/// nothing between the screen read and the subscribe is lost or repeated.
pub(crate) async fn prepare_subscribe(
    db: &Arc<Mutex<Database>>,
    request: &Value,
) -> PreparedSubscribe {
    let session = request
        .get("session_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(ToOwned::to_owned);
    let fail = |reply| PreparedSubscribe {
        reply,
        stream: None,
        session: session.clone(),
    };
    let Some(id) = session.as_deref() else {
        return fail(json!({"type": "error", "message": "Choose a conversation first."}));
    };
    #[cfg(test)]
    if id == "slow-resolve" {
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
    let host = match resolve_terminal_host(db, id).await {
        Ok(host) => host,
        Err(err) => return fail(err),
    };
    let url = subscribe_url(&host, request["after"].as_u64());
    let unavailable = || {
        fail(json!({
            "type": "error",
            "message": "Native terminal unavailable. Protocol-mode agents use conversation controls; open a native CLI session for an interactive terminal."
        }))
    };
    let Ok(Ok((mut ws, _))) =
        tokio::time::timeout(PREPARE_TIMEOUT, tokio_tungstenite::connect_async(&url)).await
    else {
        return unavailable();
    };
    if let (Some(cols), Some(rows)) = (
        request["cols"].as_u64().and_then(|n| u16::try_from(n).ok()),
        request["rows"].as_u64().and_then(|n| u16::try_from(n).ok()),
    ) && (20..=500).contains(&cols)
        && (4..=200).contains(&rows)
    {
        let resize = json!({"resize": {"cols": cols, "rows": rows}}).to_string();
        let _ = ws.send(WsMessage::Text(resize.into())).await;
    }
    let (_write, read) = ws.split();
    let byte_stream = read.filter_map(|msg| async move {
        match msg {
            Ok(WsMessage::Binary(b)) => Some(Ok::<Vec<u8>, ()>(b.to_vec())),
            _ => None,
        }
    });
    PreparedSubscribe {
        reply: json!({"type": "terminal_subscribe_ack", "session_id": id}),
        stream: Some((id.to_owned(), Box::pin(byte_stream))),
        session,
    }
}

/// The stream URL for a host: live output only, plus the bytes since `after` when given.
pub(crate) fn subscribe_url(host: &noyce_pty::SessionRecord, after: Option<u64>) -> String {
    let mut url = format!(
        "ws://127.0.0.1:{}/stream?token={}&initial=false",
        host.port, host.token
    );
    if let Some(after) = after {
        url.push_str(&format!("&after={after}"));
    }
    url
}

/// Installs a prepared stream on the connection's subscriptions and returns the phone's reply.
pub(crate) fn install_subscription(
    subs: &mut TerminalSubscriptions,
    prepared: PreparedSubscribe,
    token: u64,
    outgoing: mpsc::Sender<Value>,
) -> Value {
    if let Some((id, stream)) = prepared.stream
        && subs.generations.get(&id) == Some(&token)
    {
        subs.subscribe_with_stream(id, stream, outgoing, COALESCE_WINDOW);
    } else if let Some(session) = prepared.session.as_deref() {
        subs.forget(session, token);
    }
    prepared.reply
}

/// Handles `terminal_unsubscribe`: stops pushing `terminal_output` for `session_id`.
pub(crate) fn unsubscribe(subs: &mut TerminalSubscriptions, request: &Value) -> Value {
    let Some(id) = request
        .get("session_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|id| !id.is_empty())
    else {
        return json!({"type": "error", "message": "Choose a conversation first."});
    };
    subs.unsubscribe(id);
    json!({"type": "terminal_unsubscribe_ack", "session_id": id})
}

type InputSenderFn = Arc<
    dyn Fn(
            noyce_pty::SessionRecord,
            Vec<u8>,
            Option<String>,
        ) -> Pin<Box<dyn Future<Output = Result<(), ()>> + Send>>
        + Send
        + Sync,
>;

struct InputJob {
    host: noyce_pty::SessionRecord,
    bytes: Vec<u8>,
    request_id: Option<String>,
    reply: oneshot::Sender<Result<(), ()>>,
}

/// Routes `terminal_input` through a per-session ordered queue so keystrokes never race and
/// never block `run_connection` or perform a `/screen` read inside the ack.
pub(crate) struct TerminalInputRouter {
    queues: HashMap<String, mpsc::Sender<InputJob>>,
    sender: InputSenderFn,
}

impl TerminalInputRouter {
    pub(crate) fn new() -> Self {
        Self::with_sender(|host, bytes, request_id| {
            Box::pin(async move {
                noyce_pty::send_input_with_id(&host, &bytes, request_id.as_deref())
                    .await
                    .map_err(|_| ())
            })
        })
    }

    pub(crate) fn with_sender<F, Fut>(sender: F) -> Self
    where
        F: Fn(noyce_pty::SessionRecord, Vec<u8>, Option<String>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<(), ()>> + Send + 'static,
    {
        Self {
            queues: HashMap::new(),
            sender: Arc::new(move |host, bytes, req_id| Box::pin(sender(host, bytes, req_id))),
        }
    }

    pub(crate) fn submit(
        &mut self,
        session_id: &str,
        host: noyce_pty::SessionRecord,
        bytes: Vec<u8>,
        request_id: Option<String>,
    ) -> oneshot::Receiver<Result<(), ()>> {
        let (reply_tx, reply_rx) = oneshot::channel();
        let job = InputJob {
            host,
            bytes,
            request_id,
            reply: reply_tx,
        };
        let job = match self.queues.get(session_id) {
            Some(tx) if !tx.is_closed() => match tx.try_send(job) {
                Ok(()) => return reply_rx,
                Err(
                    mpsc::error::TrySendError::Full(job) | mpsc::error::TrySendError::Closed(job),
                ) => job,
            },
            _ => job,
        };
        let (tx, mut rx) = mpsc::channel::<InputJob>(64);
        let sender = Arc::clone(&self.sender);
        tokio::spawn(async move {
            while let Some(job) = rx.recv().await {
                let res = sender(job.host, job.bytes, job.request_id).await;
                let _ = job.reply.send(res);
            }
        });
        let _ = tx.try_send(job);
        self.queues.insert(session_id.to_owned(), tx);
        reply_rx
    }
}

/// Validates and enqueues `terminal_input` for ordered per-session delivery. The router is locked
/// only for the enqueue itself, never while the database is read, so a slow lookup for one
/// terminal does not hold up the others (the lane already orders the input of one terminal).
pub(crate) async fn enqueue_input(
    router: &Mutex<TerminalInputRouter>,
    db: &Arc<Mutex<Database>>,
    request: &Value,
) -> Result<(String, Option<Value>, oneshot::Receiver<Result<(), ()>>), Value> {
    let Some(id) = request
        .get("session_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|id| !id.is_empty())
    else {
        return Err(json!({"type": "error", "message": "Choose a conversation first."}));
    };
    let Some(input) = request
        .get("text")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty() && text.len() <= 4096)
    else {
        return Err(json!({"type": "error", "message": "Terminal input must be 1-4096 bytes."}));
    };
    let host = resolve_terminal_host(db, id).await?;
    let request_id = request
        .get("request_id")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    let rx = router
        .lock()
        .await
        .submit(id, host, input.as_bytes().to_vec(), request_id);
    Ok((id.to_owned(), request.get("request_id").cloned(), rx))
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::stream;
    use std::time::Duration;
    use tokio::sync::{broadcast, mpsc, watch};

    fn tokio_stream_from_mpsc<T>(rx: mpsc::Receiver<T>) -> impl Stream<Item = T> + Unpin {
        Box::pin(stream::unfold(rx, |mut rx| async move {
            rx.recv().await.map(|item| (item, rx))
        }))
    }

    fn broadcast_stream(
        rx: broadcast::Receiver<Vec<u8>>,
    ) -> impl Stream<Item = Result<Vec<u8>, ()>> + Unpin {
        Box::pin(stream::unfold(rx, |mut rx| async move {
            loop {
                match rx.recv().await {
                    Ok(bytes) => return Some((Ok(bytes), rx)),
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => return None,
                }
            }
        }))
    }

    fn decode_b64(input: &str) -> Vec<u8> {
        const TABLE: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = Vec::with_capacity(input.len() * 3 / 4);
        let bytes = input.as_bytes();
        let mut i = 0;
        while i + 3 < bytes.len() {
            let val = |c: u8| -> Option<u32> {
                if c == b'=' {
                    Some(0)
                } else {
                    TABLE.iter().position(|&b| b == c).map(|p| p as u32)
                }
            };
            let a = val(bytes[i]).expect("b64");
            let b = val(bytes[i + 1]).expect("b64");
            let c = val(bytes[i + 2]).expect("b64");
            let d = val(bytes[i + 3]).expect("b64");
            let triple = (a << 18) | (b << 12) | (c << 6) | d;
            out.push(((triple >> 16) & 0xff) as u8);
            if bytes[i + 2] != b'=' {
                out.push(((triple >> 8) & 0xff) as u8);
            }
            if bytes[i + 3] != b'=' {
                out.push((triple & 0xff) as u8);
            }
            i += 4;
        }
        out
    }

    #[tokio::test]
    async fn coalescing_window_batches_rapid_writes_and_separates_delayed_writes() {
        let (tx, rx) = mpsc::channel::<Result<Vec<u8>, ()>>(16);
        let (out_tx, mut out_rx) = mpsc::channel(16);
        let (_cancel_tx, cancel_rx) = watch::channel(false);
        let s = tokio_stream_from_mpsc(rx);
        let handle = tokio::spawn(forward_pty_stream(
            "sess-1".into(),
            s,
            out_tx,
            cancel_rx,
            Duration::from_millis(40),
        ));

        tx.send(Ok(b"hello ".to_vec())).await.expect("send 1");
        tx.send(Ok(b"world".to_vec())).await.expect("send 2");

        let frame1 = tokio::time::timeout(Duration::from_millis(250), out_rx.recv())
            .await
            .expect("frame1 timeout")
            .expect("frame1");
        assert_eq!(frame1["type"], "terminal_output");
        assert_eq!(frame1["session_id"], "sess-1");
        assert_eq!(
            decode_b64(frame1["data_b64"].as_str().expect("b64")),
            b"hello world"
        );

        tokio::time::sleep(Duration::from_millis(60)).await;
        tx.send(Ok(b"next".to_vec())).await.expect("send 3");
        let frame2 = tokio::time::timeout(Duration::from_millis(250), out_rx.recv())
            .await
            .expect("frame2 timeout")
            .expect("frame2");
        assert_eq!(
            decode_b64(frame2["data_b64"].as_str().expect("b64")),
            b"next"
        );

        drop(tx);
        handle.await.expect("join");
    }

    #[tokio::test]
    async fn base64_round_trip_and_binary_non_utf8_bytes() {
        let binary: Vec<u8> = vec![0x00, 0xff, 0xfe, 0x1b, b'[', b'3', b'1', b'm', 0x80, 0x9f];
        let frame = encode_output_frame("sess-bin", &binary);
        assert_eq!(frame["type"], "terminal_output");
        assert_eq!(frame["session_id"], "sess-bin");
        assert!(frame["data_b64"].is_string());
        assert_eq!(decode_b64(frame["data_b64"].as_str().expect("b64")), binary);
    }

    #[tokio::test]
    async fn large_burst_preserves_all_bytes_in_order_across_bounded_frames() {
        let total = 100 * 1024;
        let payload: Vec<u8> = (0..total).map(|i| (i % 251) as u8).collect();
        let chunks = payload
            .chunks(4096)
            .map(|c| Ok::<Vec<u8>, ()>(c.to_vec()))
            .collect::<Vec<_>>();
        let (out_tx, mut out_rx) = mpsc::channel(32);
        let (_cancel_tx, cancel_rx) = watch::channel(false);

        forward_pty_stream(
            "sess-burst".into(),
            stream::iter(chunks),
            out_tx,
            cancel_rx,
            Duration::from_millis(40),
        )
        .await;

        let mut received = Vec::new();
        while let Some(frame) = out_rx.recv().await {
            let decoded = decode_b64(frame["data_b64"].as_str().expect("b64"));
            assert!(decoded.len() <= MAX_COALESCE_BYTES);
            received.extend_from_slice(&decoded);
        }
        assert_eq!(received, payload);
    }

    #[tokio::test]
    async fn unsubscribe_and_drop_clean_up_without_leaking_tasks() {
        let (tx, rx) = mpsc::channel::<Result<Vec<u8>, ()>>(8);
        let (out_tx, _out_rx) = mpsc::channel(8);
        let mut subs = TerminalSubscriptions::new();
        subs.subscribe_with_stream(
            "sess-clean".into(),
            tokio_stream_from_mpsc(rx),
            out_tx,
            Duration::from_millis(40),
        );
        assert_eq!(subs.active_count(), 1);
        assert!(subs.unsubscribe("sess-clean"));
        assert_eq!(subs.active_count(), 0);
        // Unsubscribing again is a clean no-op.
        assert!(!subs.unsubscribe("sess-clean"));
        // Task was cancelled, so sender should observe closed receiver shortly.
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(tx.is_closed());

        // Drop also cancels all remaining subscriptions.
        let (tx2, rx2) = mpsc::channel::<Result<Vec<u8>, ()>>(8);
        let (out_tx2, _out_rx2) = mpsc::channel(8);
        subs.subscribe_with_stream(
            "sess-drop".into(),
            tokio_stream_from_mpsc(rx2),
            out_tx2,
            Duration::from_millis(40),
        );
        drop(subs);
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(tx2.is_closed());
    }

    fn prepared(id: &str) -> PreparedSubscribe {
        let (_tx, rx) = mpsc::channel::<Result<Vec<u8>, ()>>(1);
        PreparedSubscribe {
            reply: json!({"type": "terminal_subscribe_ack", "session_id": id}),
            stream: Some((id.to_owned(), Box::pin(tokio_stream_from_mpsc(rx)))),
            session: Some(id.to_owned()),
        }
    }

    #[tokio::test]
    async fn unsubscribe_while_preparing_drops_the_late_stream() {
        let mut subs = TerminalSubscriptions::new();
        let (out, _rx) = mpsc::channel(4);
        let token = subs.begin("s");
        subs.unsubscribe("s");
        install_subscription(&mut subs, prepared("s"), token, out.clone());
        assert_eq!(
            subs.active_count(),
            0,
            "a cancelled subscribe must not resurrect"
        );
        // A newer subscribe supersedes an older one still preparing.
        let old = subs.begin("s");
        let new = subs.begin("s");
        install_subscription(&mut subs, prepared("s"), old, out.clone());
        assert_eq!(subs.active_count(), 0);
        install_subscription(&mut subs, prepared("s"), new, out);
        assert_eq!(subs.active_count(), 1);
    }

    #[tokio::test]
    async fn a_phone_may_hold_only_so_many_subscriptions() {
        let mut subs = TerminalSubscriptions::new();
        let (out, _rx) = mpsc::channel(4);
        for n in 0..MAX_SUBSCRIPTIONS {
            let id = format!("s{n}");
            assert!(!subs.at_capacity(&id));
            let token = subs.begin(&id);
            install_subscription(&mut subs, prepared(&id), token, out.clone());
        }
        assert!(subs.at_capacity("one-more"));
        // Re-subscribing a terminal it already streams is not "one more".
        assert!(!subs.at_capacity("s0"));
        subs.unsubscribe("s0");
        assert!(!subs.at_capacity("one-more"));
    }

    #[tokio::test]
    async fn a_failed_prepare_stops_counting_against_the_cap() {
        let mut subs = TerminalSubscriptions::new();
        let (out, _rx) = mpsc::channel(4);
        for n in 0..MAX_SUBSCRIPTIONS {
            let id = format!("f{n}");
            let token = subs.begin(&id);
            let failed = PreparedSubscribe {
                reply: json!({"type": "error"}),
                stream: None,
                session: Some(id),
            };
            install_subscription(&mut subs, failed, token, out.clone());
        }
        assert!(!subs.at_capacity("fresh"));
    }

    #[test]
    fn subscribe_url_carries_the_cursor_for_catch_up() {
        let host = noyce_pty::SessionRecord {
            session_id: "s".into(),
            agent: "terminal".into(),
            repo_path: ".".into(),
            model: None,
            host_pid: 0,
            child_pid: 0,
            port: 4242,
            token: "tok".into(),
            started_at: String::new(),
            native_id: None,
            first_input_at: None,
        };
        assert_eq!(
            subscribe_url(&host, Some(17)),
            "ws://127.0.0.1:4242/stream?token=tok&initial=false&after=17"
        );
        assert_eq!(
            subscribe_url(&host, None),
            "ws://127.0.0.1:4242/stream?token=tok&initial=false"
        );
    }

    #[tokio::test]
    async fn rapid_subscribe_unsubscribe_replaces_cleanly() {
        let mut subs = TerminalSubscriptions::new();
        let (out_tx, mut out_rx) = mpsc::channel(16);
        for i in 0..10 {
            let (tx, rx) = mpsc::channel::<Result<Vec<u8>, ()>>(4);
            subs.subscribe_with_stream(
                "sess-rapid".into(),
                tokio_stream_from_mpsc(rx),
                out_tx.clone(),
                Duration::from_millis(40),
            );
            if i % 2 == 0 {
                subs.unsubscribe("sess-rapid");
            }
            drop(tx);
        }
        let (tx_final, rx_final) = mpsc::channel::<Result<Vec<u8>, ()>>(4);
        subs.subscribe_with_stream(
            "sess-rapid".into(),
            tokio_stream_from_mpsc(rx_final),
            out_tx,
            Duration::from_millis(30),
        );
        tx_final.send(Ok(b"alive".to_vec())).await.expect("send");
        let frame = tokio::time::timeout(Duration::from_millis(250), out_rx.recv())
            .await
            .expect("frame timeout")
            .expect("frame");
        assert_eq!(
            decode_b64(frame["data_b64"].as_str().expect("b64")),
            b"alive"
        );
    }

    #[tokio::test]
    async fn two_phones_subscribed_to_same_terminal_receive_independent_streams() {
        let (bcast_tx, _) = broadcast::channel::<Vec<u8>>(16);
        let mut subs1 = TerminalSubscriptions::new();
        let mut subs2 = TerminalSubscriptions::new();
        let (out1_tx, mut out1_rx) = mpsc::channel(16);
        let (out2_tx, mut out2_rx) = mpsc::channel(16);

        subs1.subscribe_with_stream(
            "sess-shared".into(),
            broadcast_stream(bcast_tx.subscribe()),
            out1_tx,
            Duration::from_millis(30),
        );
        subs2.subscribe_with_stream(
            "sess-shared".into(),
            broadcast_stream(bcast_tx.subscribe()),
            out2_tx,
            Duration::from_millis(30),
        );

        bcast_tx.send(b"ping".to_vec()).expect("bcast");
        let f1 = tokio::time::timeout(Duration::from_millis(250), out1_rx.recv())
            .await
            .expect("f1")
            .expect("f1");
        let f2 = tokio::time::timeout(Duration::from_millis(250), out2_rx.recv())
            .await
            .expect("f2")
            .expect("f2");
        assert_eq!(decode_b64(f1["data_b64"].as_str().expect("b64")), b"ping");
        assert_eq!(decode_b64(f2["data_b64"].as_str().expect("b64")), b"ping");

        // Unsubscribing phone 1 leaves phone 2 receiving output.
        subs1.unsubscribe("sess-shared");
        bcast_tx.send(b"pong".to_vec()).expect("bcast 2");
        let f2_next = tokio::time::timeout(Duration::from_millis(250), out2_rx.recv())
            .await
            .expect("f2 next")
            .expect("f2 next");
        assert_eq!(
            decode_b64(f2_next["data_b64"].as_str().expect("b64")),
            b"pong"
        );
    }

    #[tokio::test]
    async fn session_ending_while_subscribed_flushes_and_exits_cleanly() {
        let (tx, rx) = mpsc::channel::<Result<Vec<u8>, ()>>(8);
        let (out_tx, mut out_rx) = mpsc::channel(8);
        let mut subs = TerminalSubscriptions::new();
        subs.subscribe_with_stream(
            "sess-end".into(),
            tokio_stream_from_mpsc(rx),
            out_tx,
            Duration::from_millis(500),
        );
        tx.send(Ok(b"final-bytes".to_vec())).await.expect("send");
        // Drop sender immediately before the 500ms coalescing timer fires.
        drop(tx);

        let frame = tokio::time::timeout(Duration::from_millis(250), out_rx.recv())
            .await
            .expect("flush on end")
            .expect("frame");
        assert_eq!(
            decode_b64(frame["data_b64"].as_str().expect("b64")),
            b"final-bytes"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
        subs.prune_finished();
        assert_eq!(subs.active_count(), 0);
    }

    #[tokio::test]
    async fn per_terminal_input_router_preserves_order_without_screen_read() {
        let seen = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
        let seen_clone = Arc::clone(&seen);
        let mut router = TerminalInputRouter::with_sender(move |_host, bytes, _req_id| {
            let seen = Arc::clone(&seen_clone);
            Box::pin(async move {
                // First chunk takes longer to verify FIFO ordering rather than concurrent race.
                if bytes == b"1" {
                    tokio::time::sleep(Duration::from_millis(25)).await;
                }
                seen.lock().await.push(bytes);
                Ok(())
            })
        });
        let dummy_host = noyce_pty::SessionRecord {
            session_id: "sess-in".into(),
            agent: "terminal".into(),
            repo_path: ".".into(),
            model: None,
            host_pid: 0,
            child_pid: 0,
            port: 1,
            token: "t".into(),
            started_at: String::new(),
            native_id: None,
            first_input_at: None,
        };
        let r1 = router.submit(
            "sess-in",
            dummy_host.clone(),
            b"1".to_vec(),
            Some("a".into()),
        );
        let r2 = router.submit(
            "sess-in",
            dummy_host.clone(),
            b"2".to_vec(),
            Some("b".into()),
        );
        let r3 = router.submit("sess-in", dummy_host, b"3".to_vec(), Some("c".into()));
        assert!(r1.await.expect("r1").is_ok());
        assert!(r2.await.expect("r2").is_ok());
        assert!(r3.await.expect("r3").is_ok());
        let recorded = seen.lock().await.clone();
        assert_eq!(recorded, vec![b"1".to_vec(), b"2".to_vec(), b"3".to_vec()]);
    }
}

#[cfg(test)]
mod no_terminal_tests {
    use super::no_terminal_message;

    #[test]
    fn a_detached_ssh_chat_is_told_to_reattach() {
        assert!(no_terminal_message("ssh-1797679501006961200").contains("Press Reattach"));
        assert!(no_terminal_message("codex-123").contains("Continue in Noyce"));
        assert!(no_terminal_message("ssh-abc").contains("Continue in Noyce"));
    }
}

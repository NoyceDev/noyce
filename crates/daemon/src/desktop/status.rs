//! What the person is shown while an agent has the screen: which agent, which app, what it
//! is doing and where. The overlay and the console read it; nothing here is stored.

use std::convert::Infallible;
use std::sync::LazyLock;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use futures_util::Stream;
use noyce_core::desktop::Rect;
use serde::Serialize;
use tokio::sync::watch;

use crate::api::{AppState, validate_auth};

/// The state of computer use right now.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub(crate) struct Status {
    /// Whether an agent has an app open for use. The pill with Stop shows while it does.
    pub(crate) active: bool,
    /// Whether the person's mouse and keyboard are held back: steps are running.
    pub(crate) locked: bool,
    /// The chat the agent works in.
    pub(crate) chat: String,
    /// The agent's name.
    pub(crate) agent: String,
    /// The app's name.
    pub(crate) app: String,
    /// The window's place on screen, in pixels.
    pub(crate) window: Option<Rect>,
    /// What the agent is doing, in plain words; never text it types.
    pub(crate) step: String,
    /// Where the step happens: the drawn pointer goes there.
    pub(crate) target: Option<Rect>,
    /// The kind of step (`invoke`, `type`, ...), for how the pointer is drawn.
    pub(crate) op: String,
    /// Whether to draw the agent's pointer.
    pub(crate) pointer: bool,
    /// Goes up with every step, so the same place twice is still two steps.
    pub(crate) seq: u64,
}

static STATUS: LazyLock<watch::Sender<Status>> =
    LazyLock::new(|| watch::channel(Status::default()).0);

/// The status now.
pub(crate) fn now() -> Status {
    STATUS.borrow().clone()
}

/// Changes the status and tells everyone who watches.
pub(crate) fn update(change: impl FnOnce(&mut Status)) {
    STATUS.send_modify(|status| {
        change(status);
        status.seq += 1;
    });
    crate::changes::notify(&["desktop"], Vec::new());
}

/// Nobody has the screen.
pub(crate) fn clear() {
    update(|status| {
        let seq = status.seq;
        *status = Status {
            seq,
            ..Status::default()
        };
    });
}

/// `GET /api/v1/desktop/stream`: the status, then every change of it, for the overlay.
///
/// # Errors
/// `UNAUTHORIZED` without the daemon's token.
pub(crate) async fn stream_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let receiver = STATUS.subscribe();
    let stream =
        futures_util::stream::unfold((receiver, true), |(mut receiver, first)| async move {
            if !first && receiver.changed().await.is_err() {
                return None;
            }
            let status = receiver.borrow_and_update().clone();
            let event = Event::default()
                .json_data(&status)
                .unwrap_or_else(|_| Event::default());
            Some((Ok(event), (receiver, false)))
        });
    Ok(Sse::new(stream).keep_alive(KeepAlive::default()))
}

//! What the person is shown while an agent has the screen: which agent, which app, what it
//! is doing and where. The overlay and the console read it; nothing here is stored.

use std::convert::Infallible;
use std::sync::LazyLock;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use futures_util::Stream;
use noyce_core::desktop::Rect;
use noyce_core::question::Question;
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
    /// A question of computer use that waits for the person. The desktop app shows it above
    /// everything, because Noyce is rarely in front while an agent uses another app.
    pub(crate) ask: Option<Ask>,
}

/// A waiting card of computer use: the same one the chat and the phone show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Ask {
    /// The card's id, for `POST /api/v1/approvals/{id}/answer`.
    pub(crate) id: String,
    /// Who asks.
    pub(crate) agent: String,
    /// The questions with their choices, as on the card.
    pub(crate) questions: Vec<Question>,
}

/// Shows a waiting card above everything until it is dropped: answered, withdrawn or timed out.
pub(crate) struct Asking(String);

impl Asking {
    /// Shows the card `id`.
    pub(crate) fn show(id: &str, agent: &str, questions: &[Question]) -> Self {
        let ask = Ask {
            id: id.to_owned(),
            agent: agent.to_owned(),
            questions: questions.to_vec(),
        };
        update(|status| status.ask = Some(ask));
        Self(id.to_owned())
    }
}

impl Drop for Asking {
    fn drop(&mut self) {
        // Only its own card: another one may be shown by now.
        if now().ask.is_some_and(|ask| ask.id == self.0) {
            update(|status| status.ask = None);
        }
    }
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
        // A card that still waits is not over because the session is.
        let (seq, ask) = (status.seq, status.ask.take());
        *status = Status {
            seq,
            ask,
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

//! The message the hosted agent is writing: heard from Claude Code's hook, read from Codex's
//! screen or taken from the protocol, and given to whoever asks for something newer.

use crate::agent_tools::{REPLY_HOOK_PATH, reading_marker};
use crate::history::History;
use crate::{Error, HostState, Scrollback, SessionRecord, authorize_loopback, host_client};
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router};
use noyce_core::screen_reply::{Ink, Row, Run, ScreenReply, Seen};
use noyce_core::writing::{Piece, Writing};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Shortest time between two readings of the screen.
const READ_EVERY: Duration = Duration::from_millis(60);
/// What Codex sends when a redraw is complete, and when the next one starts.
const DRAWN: &[u8] = b"\x1b[?2026l";
const DRAWING: &[u8] = b"\x1b[?2026h";
/// How often a waiting reader looks for something newer, and the longest it may wait.
const LOOK_EVERY: Duration = Duration::from_millis(100);
const LONGEST_WAIT: Duration = Duration::from_secs(2);
/// Text that has not changed for this long is not being written any more: it is in the log by now,
/// or the person stopped it.
const LEFT: Duration = Duration::from_secs(20);

/// How long after the last question a chat still counts as open.
const OPEN: Duration = Duration::from_secs(30);

/// Reads the reply from complete screens only: between two redraws half of it may be missing.
#[derive(Debug, Default)]
pub(crate) struct ScreenReader {
    reply: ScreenReply,
    last: Option<Instant>,
    /// A complete screen that has not been read yet.
    unread: bool,
}

fn last_of(data: &[u8], mark: &[u8]) -> Option<usize> {
    data.windows(mark.len()).rposition(|part| part == mark)
}

impl ScreenReader {
    /// Draws `data`, and reads the screen where a redraw ends in it.
    pub(crate) fn draw(
        &mut self,
        parser: &mut vt100::Parser,
        history: &mut History,
        data: &[u8],
        writing: &mut Writing,
    ) {
        let Some(drawn) = last_of(data, DRAWN).map(|at| at + DRAWN.len()) else {
            self.unread &= last_of(data, DRAWING).is_none();
            history.feed(parser, data);
            return;
        };
        let (screen, rest) = data.split_at(drawn);
        history.feed(parser, screen);
        self.unread = true;
        if self.last.is_none_or(|at| at.elapsed() >= READ_EVERY) {
            self.read(parser, writing);
        }
        self.unread &= last_of(rest, DRAWING).is_none();
        history.feed(parser, rest);
    }

    /// Reads a complete screen that was drawn too soon after the one before.
    pub(crate) fn read(&mut self, parser: &vt100::Parser, writing: &mut Writing) {
        if !std::mem::take(&mut self.unread) {
            return;
        }
        self.last = Some(Instant::now());
        let screen = parser.screen();
        let cols = usize::from(screen.size().1);
        match self.reply.read(&rows(screen), cols) {
            Seen::Unclear => {}
            Seen::Nothing => writing.clear(),
            Seen::Reply(number, text) => writing.set(&number.to_string(), &text, false),
        }
    }
}

/// The rows of `screen` as runs of text drawn alike.
fn rows(screen: &vt100::Screen) -> Vec<Row> {
    let (height, width) = screen.size();
    (0..height)
        .map(|at| {
            let mut row: Row = Vec::new();
            for cell in (0..width).filter_map(|col| screen.cell(at, col)) {
                if cell.is_wide_continuation() {
                    continue;
                }
                let text = cell.contents();
                let blank = text.trim().is_empty();
                let ink = match cell.fgcolor() {
                    vt100::Color::Default => Ink::Plain,
                    vt100::Color::Idx(_) => Ink::Theme,
                    vt100::Color::Rgb(..) => Ink::Exact,
                };
                let shown = if text.is_empty() { " " } else { &text };
                match row.last_mut() {
                    Some(run) if blank || (run.bold, run.ink) == (cell.bold(), ink) => {
                        run.text.push_str(shown);
                    }
                    _ => row.push(Run {
                        text: shown.to_owned(),
                        bold: !blank && cell.bold(),
                        ink: if blank { Ink::Plain } else { ink },
                    }),
                }
            }
            row
        })
        .collect()
}

/// The message being written, as a host tells it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Written {
    /// Position number: it changes whenever `text` does.
    pub at: u64,
    /// The text so far, up to the end of a paragraph, line or sentence.
    pub text: String,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct After {
    after: Option<u64>,
    wait_ms: Option<u64>,
}

fn hear(scrollback: &Mutex<Scrollback>, piece: Piece) -> StatusCode {
    match scrollback.lock() {
        Ok(mut output) => {
            output.writing.add(piece);
            StatusCode::OK
        }
        Err(_) => StatusCode::SERVICE_UNAVAILABLE,
    }
}

/// Takes the pieces Claude Code sends itself. `token` is good for nothing else: it is in the
/// environment of every program the agent runs, where the host's own token must not be.
pub(crate) fn reply_hook(token: String, scrollback: Arc<Mutex<Scrollback>>) -> Router {
    Router::new()
        .route(REPLY_HOOK_PATH, axum::routing::post(reply_hook_handler))
        .with_state((token, scrollback))
}

async fn reply_hook_handler(
    headers: HeaderMap,
    State((token, scrollback)): State<(String, Arc<Mutex<Scrollback>>)>,
    Json(payload): Json<serde_json::Value>,
) -> StatusCode {
    if let Err(status) = authorize_loopback(&headers, &token) {
        return status;
    }
    noyce_core::writing::from_claude_hook(&payload)
        .map_or(StatusCode::OK, |piece| hear(&scrollback, piece))
}

/// Takes a piece of the message from the launch hook of an agent in WSL (`noyce hook --launch`).
pub(crate) async fn post_handler(
    headers: HeaderMap,
    State(state): State<Arc<HostState>>,
    Json(piece): Json<Piece>,
) -> StatusCode {
    if let Err(status) = authorize_loopback(&headers, &state.token) {
        return status;
    }
    hear(&state.scrollback, piece)
}

/// Lets the hook of this chat in WSL speak while someone reads it: it looks for the marker file,
/// and without one it ends before it starts Noyce.
fn note_reader(state: &Arc<HostState>) {
    let marker = reading_marker(&noyce_platform::noyce_home(), &state.session_id);
    {
        let Ok(mut output) = state.scrollback.lock() else {
            return;
        };
        if output.reader.replace(Instant::now()).is_some() {
            return;
        }
        let _ = std::fs::write(&marker, "");
    }
    let state = Arc::clone(state);
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(OPEN / 6).await;
            let Ok(mut output) = state.scrollback.lock() else {
                return;
            };
            if output.reader.is_none_or(|at| at.elapsed() >= OPEN) {
                output.reader = None;
                let _ = std::fs::remove_file(&marker);
                return;
            }
        }
    });
}

/// Answers with the newest text as soon as its position is not `after`, or when the wait is over.
pub(crate) async fn get_handler(
    headers: HeaderMap,
    State(state): State<Arc<HostState>>,
    Query(query): Query<After>,
) -> Response {
    if let Err(status) = authorize_loopback(&headers, &state.token) {
        return status.into_response();
    }
    if cfg!(windows) && state.agent.starts_with("claude") {
        note_reader(&state);
    }
    let wait = Duration::from_millis(query.wait_ms.unwrap_or(0)).min(LONGEST_WAIT);
    let until = Instant::now() + wait;
    loop {
        let written = match state.scrollback.lock() {
            Ok(mut output) => {
                let output = &mut *output;
                if let Some(reply) = &mut output.reply {
                    reply.read(&output.parser, &mut output.writing);
                }
                let at = output.writing.at();
                match output.written {
                    Some((known, since)) if known == at => {
                        if since.elapsed() >= LEFT {
                            output.writing.clear();
                        }
                    }
                    _ => output.written = Some((at, Instant::now())),
                }
                Written {
                    at: output.writing.at(),
                    text: output.writing.text().to_owned(),
                }
            }
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        };
        if query.after != Some(written.at) || Instant::now() >= until {
            return Json(written).into_response();
        }
        tokio::time::sleep(LOOK_EVERY).await;
    }
}

/// The message the hosted agent is writing, as soon as its position is not `after` or `wait` is
/// over.
///
/// # Errors
/// Returns [`Error`] when the host cannot be reached or was started by a Noyce without this.
pub async fn written(record: &SessionRecord, after: u64, wait: Duration) -> Result<Written, Error> {
    let error = |error: reqwest::Error| Error::Process(error.to_string());
    let wait = wait.min(LONGEST_WAIT).as_millis();
    host_client()?
        .get(format!(
            "http://127.0.0.1:{}/writing?after={after}&wait_ms={wait}",
            record.port
        ))
        .bearer_auth(&record.token)
        .send()
        .await
        .map_err(error)?
        .error_for_status()
        .map_err(error)?
        .json()
        .await
        .map_err(error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SCROLLBACK_BYTES;
    use std::sync::atomic::AtomicBool;

    /// Pieces go in with the host's token only, a reader on Windows makes the hook in WSL speak, a
    /// reader waits for something newer, and text that nobody finished is gone after a while.
    #[tokio::test]
    async fn a_reader_gets_the_newest_text_and_waits_for_more() {
        let (input_tx, _input_rx) = std::sync::mpsc::channel();
        let (output_tx, _) = tokio::sync::broadcast::channel(8);
        let state = Arc::new(HostState {
            protocol: false,
            agent: "claude".into(),
            token: "writing-test".into(),
            session_id: "writing-test".into(),
            child_pid: 0,
            scrollback: Arc::new(Mutex::new(Scrollback::new(SCROLLBACK_BYTES))),
            output_tx,
            input_tx,
            stopping: Arc::new(AtomicBool::new(false)),
            resize: Arc::new(|_, _| {}),
            turn: None,
            recent_input_ids: Arc::new(Mutex::new(std::collections::VecDeque::new())),
            last_ctrl_c: Arc::new(Mutex::new(None)),
        });
        let mut headers = HeaderMap::new();
        headers.insert("host", "127.0.0.1:41738".parse().expect("host"));
        let hear = |headers: &HeaderMap, index: u64, delta: &str| {
            let piece = Piece {
                message: "m".into(),
                index: Some(index),
                delta: delta.into(),
                last: false,
            };
            post_handler(headers.clone(), State(Arc::clone(&state)), Json(piece))
        };
        let read = |headers: &HeaderMap, after: Option<u64>, wait_ms: Option<u64>| {
            let reply = get_handler(
                headers.clone(),
                State(Arc::clone(&state)),
                Query(After { after, wait_ms }),
            );
            async move {
                let body = axum::body::to_bytes(reply.await.into_body(), 65_536)
                    .await
                    .expect("body");
                serde_json::from_slice::<Written>(&body).ok()
            }
        };
        assert_eq!(hear(&headers, 0, "One. ").await, StatusCode::UNAUTHORIZED);
        assert_eq!(read(&headers, None, None).await, None);
        headers.insert(
            "authorization",
            "Bearer writing-test".parse().expect("token"),
        );
        let marker = reading_marker(&noyce_platform::noyce_home(), "writing-test");
        std::fs::create_dir_all(marker.parent().expect("parent")).expect("folder");
        assert!(!marker.exists());
        assert_eq!(read(&headers, None, None).await, Some(Written::default()));
        assert_eq!(marker.exists(), cfg!(windows));
        let _ = std::fs::remove_file(&marker);
        assert_eq!(hear(&headers, 0, "One. ").await, StatusCode::OK);
        let first = read(&headers, Some(0), Some(2_000)).await.expect("first");
        assert_eq!(first.text, "One.");
        let (second, _) = tokio::join!(read(&headers, Some(first.at), Some(2_000)), async {
            tokio::time::sleep(Duration::from_millis(150)).await;
            hear(&headers, 1, "Two. Three").await
        });
        let second = second.expect("second");
        assert_eq!(second.text, "One. Two.");
        assert!(second.at > first.at);
        // Nothing newer: the same answer when the wait is over.
        assert_eq!(
            read(&headers, Some(second.at), Some(120)).await,
            Some(second.clone())
        );
        let long_ago = Instant::now().checked_sub(LEFT).expect("time");
        state.scrollback.lock().expect("lock").written = Some((second.at, long_ago));
        let left = read(&headers, None, None).await.expect("left");
        assert_eq!(left.text, "");
        assert!(left.at > second.at);
    }

    /// What Claude Code 2.1.358 sent is the reply, with the token of this hook only.
    #[tokio::test]
    async fn claude_sends_its_reply_to_the_host_itself() {
        let recorded =
            include_str!("../../../fixtures/claude-code/v2.1.358/message-display-hooks.jsonl");
        let scrollback = Arc::new(Mutex::new(Scrollback::new(SCROLLBACK_BYTES)));
        let send = |token: &str, piece: &str| {
            let mut headers = HeaderMap::new();
            headers.insert("host", "127.0.0.1:41738".parse().expect("host"));
            headers.insert(
                "authorization",
                format!("Bearer {token}").parse().expect("token"),
            );
            let state = State(("reply".to_owned(), Arc::clone(&scrollback)));
            let payload = serde_json::from_str(piece).expect("json");
            reply_hook_handler(headers, state, Json(payload))
        };
        let first = recorded.lines().next().expect("piece");
        assert_eq!(send("other", first).await, StatusCode::UNAUTHORIZED);
        assert_eq!(scrollback.lock().expect("lock").writing.at(), 0);
        let mut whole = String::new();
        for piece in recorded.lines() {
            assert_eq!(send("reply", piece).await, StatusCode::OK);
            let piece: serde_json::Value = serde_json::from_str(piece).expect("json");
            whole.push_str(piece["delta"].as_str().expect("delta"));
        }
        let output = scrollback.lock().expect("lock");
        assert!(!whole.trim().is_empty());
        assert_eq!(output.writing.text().trim(), whole.trim());
    }

    /// Codex 0.179 in a real 24x80 terminal, drawing a step and a long reply from a scripted model.
    #[test]
    fn codex_text_is_read_from_the_bytes_of_its_terminal() {
        let recorded = include_bytes!("../../../fixtures/codex/v0.179/growing-reply.pty");
        let sent = include_str!("../../../fixtures/codex/v0.179/growing-reply.md");
        // However the bytes are cut, half a redraw is never taken for the reply.
        for size in [512, 4096] {
            let mut parser = vt100::Parser::new(24, 80, 0);
            let (mut reader, mut writing) = (ScreenReader::default(), Writing::default());
            let (mut seen, mut longest) = (0, 0);
            for chunk in recorded.chunks(size) {
                reader.last = None;
                reader.draw(&mut parser, &mut History::default(), chunk, &mut writing);
                reader.read(&parser, &mut writing);
                let text = writing.text();
                assert!(
                    text.is_empty()
                        || noyce_core::writing::is_stored(text, sent)
                        || text.starts_with("I'll look"),
                    "{size}: {text}"
                );
                seen = seen.max(writing.at());
                longest = longest.max(text.len());
            }
            assert!(seen > 10, "{size}: {seen}");
            assert!(longest > sent.len() * 8 / 10, "{size}: {longest}");
        }
    }
}

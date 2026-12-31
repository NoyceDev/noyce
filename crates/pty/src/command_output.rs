//! What a command of the hosted agent has printed, for an agent that tells it to its host only
//! (Codex). Given to the daemon while the command runs, and kept in memory only.

use crate::{Error, HostState, SessionRecord, authorize_loopback, host_client};
use axum::Json;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use noyce_core::task_output::CommandOutput;
use serde::Deserialize;
use std::sync::Arc;
use std::time::{Duration, Instant};

const LOOK_EVERY: Duration = Duration::from_millis(100);
const LONGEST_WAIT: Duration = Duration::from_secs(2);

#[derive(Debug, Deserialize)]
pub(crate) struct Asked {
    session: u64,
    seen: Option<u64>,
    wait_ms: Option<u64>,
}

/// Answers with the output of a terminal session as soon as it goes past `seen` or the command
/// ends, or when the wait is over.
pub(crate) async fn get_handler(
    headers: HeaderMap,
    State(state): State<Arc<HostState>>,
    Query(asked): Query<Asked>,
) -> Response {
    if let Err(status) = authorize_loopback(&headers, &state.token) {
        return status.into_response();
    }
    let wait = Duration::from_millis(asked.wait_ms.unwrap_or(0)).min(LONGEST_WAIT);
    let until = Instant::now() + wait;
    loop {
        let found = match state.scrollback.lock() {
            Ok(output) => match output.commands.of_session(asked.session) {
                Some(it) if it.ended || asked.seen != Some(it.end()) || Instant::now() >= until => {
                    Some(it.clone())
                }
                Some(_) => None,
                None => return StatusCode::NOT_FOUND.into_response(),
            },
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        };
        if let Some(found) = found {
            return Json(found).into_response();
        }
        tokio::time::sleep(LOOK_EVERY).await;
    }
}

/// The output of the terminal session `session` of a hosted agent, as soon as there is more than
/// `seen` or `wait` is over. `None`: this host never heard of it.
///
/// # Errors
/// Returns [`Error`] when the host cannot be reached or does not answer as expected.
pub async fn command_output(
    record: &SessionRecord,
    session: u64,
    seen: Option<u64>,
    wait: Duration,
) -> Result<Option<CommandOutput>, Error> {
    let error = |error: reqwest::Error| Error::Process(error.to_string());
    let wait = wait.min(LONGEST_WAIT).as_millis();
    let seen = seen.map(|at| format!("&seen={at}")).unwrap_or_default();
    let reply = host_client()?
        .get(format!(
            "http://127.0.0.1:{}/command-output?session={session}&wait_ms={wait}{seen}",
            record.port
        ))
        .bearer_auth(&record.token)
        .send()
        .await
        .map_err(error)?;
    if reply.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    reply
        .error_for_status()
        .map_err(error)?
        .json()
        .await
        .map(Some)
        .map_err(error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{SCROLLBACK_BYTES, Scrollback};
    use serde_json::json;
    use std::sync::Mutex;
    use std::sync::atomic::AtomicBool;

    #[tokio::test]
    async fn a_reader_with_the_token_waits_for_more_output_until_the_command_ends() {
        let (input_tx, _input_rx) = std::sync::mpsc::channel();
        let (output_tx, _) = tokio::sync::broadcast::channel(8);
        let state = Arc::new(HostState {
            protocol: true,
            agent: "codex".into(),
            token: "output-test".into(),
            session_id: "output-test".into(),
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
        let hear = |method: &str, params: serde_json::Value| {
            state
                .scrollback
                .lock()
                .expect("lock")
                .commands
                .hear_codex(method, &params);
        };
        let mut headers = HeaderMap::new();
        headers.insert("host", "127.0.0.1:41738".parse().expect("host"));
        let read = |headers: &HeaderMap, session, seen, wait_ms| {
            get_handler(
                headers.clone(),
                State(Arc::clone(&state)),
                Query(Asked {
                    session,
                    seen,
                    wait_ms,
                }),
            )
        };
        let body = |reply: Response| async {
            let bytes = axum::body::to_bytes(reply.into_body(), 65_536)
                .await
                .expect("body");
            serde_json::from_slice::<CommandOutput>(&bytes).expect("output")
        };
        assert_eq!(
            read(&headers, 7, None, None).await.status(),
            StatusCode::UNAUTHORIZED
        );
        headers.insert(
            "authorization",
            "Bearer output-test".parse().expect("token"),
        );
        assert_eq!(
            read(&headers, 7, None, None).await.status(),
            StatusCode::NOT_FOUND
        );
        hear(
            "item/started",
            json!({"item":{"type":"commandExecution","id":"a","processId":"7"}}),
        );
        hear(
            "item/commandExecution/outputDelta",
            json!({"itemId":"a","delta":"one\n"}),
        );
        assert_eq!(
            body(read(&headers, 7, None, None).await).await.text,
            "one\n"
        );
        let began = Instant::now();
        let (more, ()) = tokio::join!(read(&headers, 7, Some(4), Some(2_000)), async {
            tokio::time::sleep(Duration::from_millis(150)).await;
            hear(
                "item/commandExecution/outputDelta",
                json!({"itemId":"a","delta":"two\n"}),
            );
        });
        assert_eq!(body(more).await.text, "one\ntwo\n");
        assert!(began.elapsed() < Duration::from_millis(1_500));
        hear("item/completed", json!({"item":{"id":"a"}}));
        let last = body(read(&headers, 7, Some(8), Some(2_000)).await).await;
        assert!(last.ended);
    }
}

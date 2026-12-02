use crate::approvals::client::Endpoint;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::LazyLock;
use std::time::Duration;
use tokio::sync::{Mutex, oneshot};

struct Job {
    request: Value,
    claimed: bool,
    reply: oneshot::Sender<Value>,
}

static JOBS: LazyLock<Mutex<HashMap<String, Job>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
const WAIT: Duration = Duration::from_secs(30);
const UNAVAILABLE: &str = "The agent action expired because the browser did not respond in time. Open the target chat in Gnomcode Desktop and request the action again.";

fn error(message: &str) -> Value {
    json!({ "type": "error", "message": message })
}

pub(crate) async fn handle(request: Value) -> Value {
    let Some(session) = request["session_id"]
        .as_str()
        .filter(|id| !id.is_empty() && id.len() <= 256 && !id.chars().any(char::is_control))
    else {
        return error(
            "Could not route the browser action because the session ID is missing or invalid. Supply the ID of the open Gnomcode chat.",
        );
    };
    let mut jobs = JOBS.lock().await;
    jobs.retain(|_, job| !job.reply.is_closed());

    match request["type"].as_str() {
        Some("browser_agent") => {
            let action = request["action"].as_str().unwrap_or_default();
            let valid = match action {
                "open" => request["url"].as_str().is_some_and(allowed_url),
                "list" => true,
                "text" | "screenshot" => request["tab_id"].as_str().is_some_and(|id| {
                    !id.is_empty()
                        && id.len() <= 40
                        && id.bytes().all(|byte| {
                            byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'
                        })
                }),
                _ => false,
            };
            if !valid {
                return error(
                    "Could not queue the browser action because its arguments are invalid. Supply an HTTP or HTTPS URL for open, or a tab ID from list for text or screenshot.",
                );
            }
            if jobs.len() >= 16 || jobs.contains_key(session) {
                return error(
                    "Could not queue the browser action because the browser is busy. Finish or stop the pending request and retry.",
                );
            }
            let Ok(id) = crate::generate_bearer_token() else {
                return error(
                    "Could not queue the browser action because a request ID could not be generated. Retry the action.",
                );
            };
            let (reply, response) = oneshot::channel();
            jobs.insert(session.to_owned(), Job {
                    request: json!({
                        "id": id, "action": action,
                        "url": (action == "open").then_some(&request["url"]),
                        "tab_id": matches!(action, "text" | "screenshot").then_some(&request["tab_id"]),
                    }),
                claimed: false,
                reply,
            });
            drop(jobs);
            match tokio::time::timeout(WAIT, response).await {
                Ok(Ok(result)) => result,
                _ => error(UNAVAILABLE),
            }
        }
        Some("browser_poll") => {
            let request = jobs.get_mut(session).filter(|job| !job.claimed).map(|job| {
                job.claimed = true;
                job.request.clone()
            });
            json!({ "type": "browser_poll", "request": request,
                "active_id": jobs.get(session).map(|job| &job.request["id"]) })
        }
        Some("browser_reply") => {
            let matches = request["id"].is_string()
                && jobs
                    .get(session)
                    .is_some_and(|job| job.claimed && job.request["id"] == request["id"]);
            if matches && let Some(job) = jobs.remove(session) {
                let result = if request["stopped"] == true {
                    error(
                        "The browser action was stopped in the workspace. Ask the user before requesting it again.",
                    )
                } else if let Some(message) = request["error"]
                    .as_str()
                    .filter(|message| message.len() <= 1024)
                {
                    error(message)
                } else {
                    json!({ "type": "browser_agent", "result": request["result"] })
                };
                let _ = job.reply.send(result);
                return json!({ "type": "browser_reply" });
            }
            error(
                "Could not finish the action because the request expired. Request it again in the current workspace.",
            )
        }
        _ => error(
            "Could not run the browser command because the action is unknown. Use open, list, text or screenshot.",
        ),
    }
}

fn allowed_url(value: &str) -> bool {
    value.len() <= 2048
        && (value
            .get(..7)
            .is_some_and(|scheme| scheme.eq_ignore_ascii_case("http://"))
            || value
                .get(..8)
                .is_some_and(|scheme| scheme.eq_ignore_ascii_case("https://")))
        && reqwest::Url::parse(value).is_ok_and(|url| {
            url.has_host() && url.username().is_empty() && url.password().is_none()
        })
}

pub(crate) async fn call_daemon(payload: Value) -> Value {
    let Some(endpoint) = Endpoint::from_daemon_info() else {
        return error(
            "Could not reach the browser because Gnomcode is offline. Start Gnomcode Desktop and retry.",
        );
    };
    let Ok(client) = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
    else {
        return error(
            "Could not contact the browser because the local HTTP client could not start. Restart Gnomcode and retry.",
        );
    };
    let response = client
        .post(format!("http://127.0.0.1:{}/api/v1/command", endpoint.port))
        .bearer_auth(endpoint.token)
        .timeout(WAIT + Duration::from_secs(3))
        .json(&payload)
        .send()
        .await;
    if let Ok(response) = response.and_then(reqwest::Response::error_for_status)
        && let Ok(body) = response.json().await
    {
        return body;
    }
    error(
        "Could not complete the browser action because the local daemon did not answer. Open Gnomcode Desktop and retry.",
    )
}

//! Codex `app-server` JSON-RPC protocol driver for phone and console approvals (ADR 0045).
//!
//! Translates Codex server-initiated approval requests (`item/commandExecution/requestApproval`,
//! `item/fileChange/requestApproval`, `item/permissions/requestApproval`, `applyPatchApproval`,
//! `execCommandApproval`, and the MCP tool-call form of `mcpServer/elicitation/request`) into
//! ADR 0032 `/api/v1/approvals` requests. Nothing is ever
//! auto-approved: `NoDecision`, timeout, or missing listener resolves to `cancel`/`abort`/empty
//! permissions rather than `accept`.

use crate::Error;
use noyce_core::question::{Answer, Choice, Question};
use noyce_core::redact::redact_summary;
use serde_json::{Value, json};
use std::time::Duration;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt};

/// Decision outcome mapped from ADR 0032 `GET /api/v1/approvals/{id}/wait`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalOutcome {
    /// Approved once by the user.
    Allow,
    /// The explicitly approved native command for this provider session.
    AllowForSession,
    /// Denied by the user.
    Deny,
    /// No decision (no listener, expired, or cancelled): never auto-allow.
    NoDecision,
}

/// Parsed Codex `app-server` approval request ready for ADR 0032 registration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodexApprovalRequest {
    /// JSON-RPC request `id` to echo in the response.
    pub rpc_id: Value,
    /// JSON-RPC method name.
    pub method: String,
    /// Normalized tool label (`Bash`, `Edit`, `Permissions`).
    pub tool: String,
    /// Redacted one-line summary (no file contents or secrets).
    pub summary: String,
    /// Raw `permissions` object when `method == "item/permissions/requestApproval"`.
    pub requested_permissions: Option<Value>,
    /// Exact display scope when the provider explicitly offers a session choice.
    pub session_scope: Option<String>,
}

/// Extracts an ADR 0032 approval request from a Codex `app-server` JSON-RPC server request.
/// Returns `None` for notifications or non-approval requests.
#[must_use]
pub fn parse_server_request(msg: &Value) -> Option<CodexApprovalRequest> {
    let rpc_id = msg.get("id")?.clone();
    if rpc_id.is_null() {
        return None;
    }
    let method = msg.get("method").and_then(Value::as_str)?;
    let params = msg.get("params").unwrap_or(&Value::Null);

    let session_scope = (method == "item/commandExecution/requestApproval")
        .then(|| command_session_scope(params))
        .flatten();
    match method {
        "item/commandExecution/requestApproval" | "execCommandApproval" => {
            let command = params
                .get("command")
                .and_then(|v| {
                    v.as_str().map(str::to_owned).or_else(|| {
                        v.as_array().map(|arr| {
                            arr.iter()
                                .filter_map(Value::as_str)
                                .collect::<Vec<_>>()
                                .join(" ")
                        })
                    })
                })
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    params
                        .get("reason")
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                })
                .unwrap_or_else(|| "Run command".to_owned());
            Some(CodexApprovalRequest {
                rpc_id,
                method: method.to_owned(),
                tool: "Bash".to_owned(),
                summary: redact_summary("Bash", &command),
                requested_permissions: None,
                session_scope,
            })
        }
        "item/fileChange/requestApproval" | "applyPatchApproval" => {
            let detail = params
                .get("reason")
                .and_then(Value::as_str)
                .or_else(|| params.get("grantRoot").and_then(Value::as_str))
                .unwrap_or("Apply workspace file changes");
            Some(CodexApprovalRequest {
                rpc_id,
                method: method.to_owned(),
                tool: "Edit".to_owned(),
                summary: redact_summary("Edit", detail),
                requested_permissions: None,
                session_scope: None,
            })
        }
        "item/permissions/requestApproval" => {
            let detail = params
                .get("reason")
                .and_then(Value::as_str)
                .unwrap_or("Additional sandbox permissions");
            Some(CodexApprovalRequest {
                rpc_id,
                method: method.to_owned(),
                tool: "Permissions".to_owned(),
                summary: redact_summary("Permissions", detail),
                requested_permissions: params.get("permissions").cloned(),
                session_scope: None,
            })
        }
        // Codex asks before an MCP tool runs with an empty-form elicitation. Other
        // elicitations ask for typed input Noyce cannot collect, so they stay unsupported.
        "mcpServer/elicitation/request"
            if params.pointer("/_meta/codex_approval_kind") == Some(&json!("mcp_tool_call")) =>
        {
            let server = params
                .get("serverName")
                .and_then(Value::as_str)
                .unwrap_or("MCP server");
            let tool = params
                .pointer("/_meta/tool_name")
                .and_then(Value::as_str)
                .unwrap_or("tool");
            Some(CodexApprovalRequest {
                rpc_id,
                method: method.to_owned(),
                tool: "MCP".to_owned(),
                summary: redact_summary("MCP", &format!("{server} {tool}")),
                requested_permissions: None,
                session_scope: None,
            })
        }
        _ => None,
    }
}

fn command_session_scope(params: &Value) -> Option<String> {
    if params["kind"] != "command"
        || [
            "networkApprovalContext",
            "additionalPermissions",
            "approvalId",
            "proposedNetworkPolicyAmendments",
        ]
        .iter()
        .any(|key| !params[*key].is_null())
        || !params["availableDecisions"]
            .as_array()?
            .iter()
            .any(|choice| choice == "acceptForSession")
    {
        return None;
    }
    let command = params["command"].as_str()?.trim();
    let cwd = params["cwd"].as_str()?.trim();
    if command.is_empty() || cwd.is_empty() || params["command"] != command || params["cwd"] != cwd
    {
        return None;
    }
    let scope = format!("{command} in {cwd}");
    (redact_summary("", &scope) == scope
        && noyce_core::redact::redact_chat_content(&scope) == scope
        && !scope.chars().any(char::is_control))
    .then_some(scope)
}

/// Builds the JSON-RPC response payload for a Codex `app-server` approval request.
///
/// Safety invariant: `ApprovalOutcome::NoDecision` NEVER maps to `accept` / `approved`.
#[must_use]
pub fn build_approval_response(req: &CodexApprovalRequest, outcome: ApprovalOutcome) -> Value {
    let result = match req.method.as_str() {
        "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => {
            let decision = match outcome {
                ApprovalOutcome::Allow => "accept",
                ApprovalOutcome::AllowForSession if req.session_scope.is_some() => {
                    "acceptForSession"
                }
                ApprovalOutcome::AllowForSession => "cancel",
                ApprovalOutcome::Deny => "decline",
                ApprovalOutcome::NoDecision => "cancel",
            };
            json!({ "decision": decision })
        }
        "execCommandApproval" | "applyPatchApproval" => {
            let decision = match outcome {
                ApprovalOutcome::Allow => "approved",
                ApprovalOutcome::Deny => "denied",
                ApprovalOutcome::NoDecision | ApprovalOutcome::AllowForSession => "abort",
            };
            json!({ "decision": decision })
        }
        "item/permissions/requestApproval" => {
            let permissions = match outcome {
                ApprovalOutcome::Allow => req
                    .requested_permissions
                    .clone()
                    .unwrap_or_else(|| json!({})),
                ApprovalOutcome::Deny
                | ApprovalOutcome::NoDecision
                | ApprovalOutcome::AllowForSession => json!({}),
            };
            json!({ "permissions": permissions })
        }
        "mcpServer/elicitation/request" => match outcome {
            ApprovalOutcome::Allow => json!({ "action": "accept", "content": {} }),
            ApprovalOutcome::Deny => json!({ "action": "decline" }),
            ApprovalOutcome::NoDecision | ApprovalOutcome::AllowForSession => {
                json!({ "action": "cancel" })
            }
        },
        _ => json!({ "decision": "cancel" }),
    };

    json!({
        "jsonrpc": "2.0",
        "id": req.rpc_id,
        "result": result,
    })
}

/// Sends `initialize` and `initialized` to a Codex `app-server` stdio stream.
///
/// # Errors
/// Returns [`Error::Process`] if writing fails.
pub async fn send_initialize<W: AsyncWrite + Unpin>(writer: &mut W, id: u64) -> Result<(), Error> {
    let init = json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "initialize",
        "params": {
            "clientInfo": {
                "name": "noyce",
                "title": "Noyce",
                "version": env!("CARGO_PKG_VERSION"),
            },
            "capabilities": {
                "experimentalApi": true,
            }
        }
    });
    let mut line = serde_json::to_string(&init).map_err(|e| Error::Process(e.to_string()))?;
    line.push('\n');
    writer
        .write_all(line.as_bytes())
        .await
        .map_err(|e| Error::Process(e.to_string()))?;
    writer
        .write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"initialized\"}\n")
        .await
        .map_err(|e| Error::Process(e.to_string()))?;
    writer
        .flush()
        .await
        .map_err(|e| Error::Process(e.to_string()))
}

/// Bridges Codex `app-server` approval requests from `reader` through `decide`,
/// writing JSON-RPC responses to `writer`.
///
/// # Errors
/// Returns [`Error::Process`] on I/O failure.
pub async fn pump_approvals<R, W, F, Fut>(
    reader: R,
    mut writer: W,
    mut decide: F,
) -> Result<(), Error>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
    F: FnMut(CodexApprovalRequest) -> Fut,
    Fut: std::future::Future<Output = ApprovalOutcome>,
{
    let mut lines = reader.lines();
    while let Some(line) = lines
        .next_line()
        .await
        .map_err(|e| Error::Process(e.to_string()))?
    {
        let Ok(msg) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let Some(req) = parse_server_request(&msg) else {
            continue;
        };
        let outcome = decide(req.clone()).await;
        let resp = build_approval_response(&req, outcome);
        let mut out = serde_json::to_string(&resp).map_err(|e| Error::Process(e.to_string()))?;
        out.push('\n');
        writer
            .write_all(out.as_bytes())
            .await
            .map_err(|e| Error::Process(e.to_string()))?;
        writer
            .flush()
            .await
            .map_err(|e| Error::Process(e.to_string()))?;
    }
    Ok(())
}

/// Forwards one approval request to the daemon's ADR 0032 `/api/v1/approvals` API
/// and waits up to the daemon's hold window for a decision.
pub async fn request_daemon_approval(
    daemon_port: u16,
    bearer_token: &str,
    session_id: &str,
    req: &CodexApprovalRequest,
) -> ApprovalOutcome {
    let Ok(client) = reqwest::Client::builder()
        .no_proxy()
        .connect_timeout(Duration::from_millis(50))
        .timeout(Duration::from_secs(95))
        .build()
    else {
        return ApprovalOutcome::NoDecision;
    };
    let create_url = format!("http://127.0.0.1:{daemon_port}/api/v1/approvals");
    let Ok(create_resp) = client
        .post(&create_url)
        .header("Authorization", format!("Bearer {bearer_token}"))
        .json(&json!({
            "agent": "codex",
            "session_id": session_id,
            "tool": req.tool,
            "summary": req.summary,
            "native_session_scope": req.session_scope,
        }))
        .send()
        .await
    else {
        return ApprovalOutcome::NoDecision;
    };
    let Ok(created) = create_resp.json::<Value>().await else {
        return ApprovalOutcome::NoDecision;
    };
    if created.get("hold").and_then(Value::as_bool) != Some(true) {
        return ApprovalOutcome::NoDecision;
    }
    let Some(id) = created.get("id").and_then(Value::as_str) else {
        return ApprovalOutcome::NoDecision;
    };
    let wait_url = format!("http://127.0.0.1:{daemon_port}/api/v1/approvals/{id}/wait");
    let Ok(wait_resp) = client
        .get(&wait_url)
        .header("Authorization", format!("Bearer {bearer_token}"))
        .send()
        .await
    else {
        return ApprovalOutcome::NoDecision;
    };
    let Ok(waited) = wait_resp.json::<Value>().await else {
        return ApprovalOutcome::NoDecision;
    };
    match waited.get("outcome").and_then(Value::as_str) {
        Some("allow") => ApprovalOutcome::Allow,
        Some("allow_provider_session") if req.session_scope.is_some() => {
            ApprovalOutcome::AllowForSession
        }
        Some("deny") => ApprovalOutcome::Deny,
        _ => ApprovalOutcome::NoDecision,
    }
}

/// A Codex `item/tool/requestUserInput` request translated for a question card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodexQuestionRequest {
    /// JSON-RPC request `id` to echo in the response.
    pub rpc_id: Value,
    /// The questions, cleaned and bounded.
    pub questions: Vec<Question>,
}

/// What the person did with a question card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuestionOutcome {
    /// Answered, one answer per question.
    Answered(Vec<Answer>),
    /// Chose to skip the questions.
    Skipped,
    /// Nobody answered in time, or no one could: the request is refused, never guessed.
    NoDecision,
}

/// Translates a Codex `item/tool/requestUserInput` server request. `None` for any other
/// message, and for questions that cannot go on a card (a secret, or nothing answerable).
#[must_use]
pub fn parse_user_input_request(msg: &Value) -> Option<CodexQuestionRequest> {
    if msg.get("method").and_then(Value::as_str) != Some("item/tool/requestUserInput") {
        return None;
    }
    let rpc_id = msg.get("id").filter(|id| !id.is_null())?.clone();
    let raw = msg.pointer("/params/questions")?.as_array()?;
    let mut questions = Vec::with_capacity(raw.len());
    for item in raw {
        // A secret is typed where it is asked, never sent through a card or a phone.
        if item.get("isSecret").and_then(Value::as_bool) == Some(true) {
            return None;
        }
        let options = match item.get("options") {
            None | Some(Value::Null) => Vec::new(),
            Some(options) => options
                .as_array()?
                .iter()
                .map(|o| {
                    Some(Choice {
                        label: o.get("label")?.as_str()?.to_owned(),
                        description: o
                            .get("description")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned(),
                    })
                })
                .collect::<Option<Vec<_>>>()?,
        };
        let free_text =
            options.is_empty() || item.get("isOther").and_then(Value::as_bool) == Some(true);
        questions.push(Question {
            id: item.get("id")?.as_str()?.to_owned(),
            header: item
                .get("header")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            text: item.get("question")?.as_str()?.to_owned(),
            options,
            multi: false,
            free_text,
        });
    }
    let cleaned = noyce_core::question::sanitize(&questions)?;
    // Codex matches answers by id: an id changed by cleaning would not match.
    cleaned
        .iter()
        .zip(&questions)
        .all(|(c, q)| c.id == q.id)
        .then_some(CodexQuestionRequest {
            rpc_id,
            questions: cleaned,
        })
}

/// JSON-RPC reply to a Codex `item/tool/requestUserInput` request.
#[must_use]
pub fn build_user_input_response(req: &CodexQuestionRequest, outcome: &QuestionOutcome) -> Value {
    match outcome {
        QuestionOutcome::Answered(answers) => {
            let map: serde_json::Map<String, Value> = answers
                .iter()
                .map(|a| (a.question_id.clone(), json!({"answers": a.values})))
                .collect();
            json!({"jsonrpc": "2.0", "id": req.rpc_id, "result": {"answers": map}})
        }
        QuestionOutcome::Skipped => {
            json!({"jsonrpc": "2.0", "id": req.rpc_id, "result": {"answers": {}}})
        }
        QuestionOutcome::NoDecision => json!({
            "jsonrpc": "2.0",
            "id": req.rpc_id,
            "error": {"code": -32000, "message": "No answer was given in Noyce."},
        }),
    }
}

/// Sends questions to the daemon's approval API and waits for the person's answers.
pub async fn request_daemon_answers(
    daemon_port: u16,
    bearer_token: &str,
    session_id: &str,
    req: &CodexQuestionRequest,
) -> QuestionOutcome {
    request_question_card(
        daemon_port,
        bearer_token,
        session_id,
        "codex",
        &req.questions,
    )
    .await
}

/// Shows questions in a hosted chat and waits for a validated answer or an explicit skip.
pub async fn request_question_card(
    daemon_port: u16,
    bearer_token: &str,
    session_id: &str,
    agent: &str,
    questions: &[Question],
) -> QuestionOutcome {
    let Ok(client) = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_millis(50))
        .timeout(Duration::from_secs(95))
        .build()
    else {
        return QuestionOutcome::NoDecision;
    };
    let auth = format!("Bearer {bearer_token}");
    let Ok(created) = client
        .post(format!("http://127.0.0.1:{daemon_port}/api/v1/approvals"))
        .header("Authorization", &auth)
        .json(&json!({
            "agent": agent,
            "session_id": session_id,
            "tool": "Question",
            "summary": "",
            "questions": questions,
        }))
        .send()
        .await
    else {
        return QuestionOutcome::NoDecision;
    };
    let Ok(created) = created.json::<Value>().await else {
        return QuestionOutcome::NoDecision;
    };
    let Some(id) = created
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| {
            !id.is_empty()
                && id
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        })
        .filter(|_| created.get("hold").and_then(Value::as_bool) == Some(true))
    else {
        return QuestionOutcome::NoDecision;
    };
    let Ok(waited) = client
        .get(format!(
            "http://127.0.0.1:{daemon_port}/api/v1/approvals/{id}/wait"
        ))
        .header("Authorization", &auth)
        .send()
        .await
    else {
        return QuestionOutcome::NoDecision;
    };
    let Ok(waited) = waited.json::<Value>().await else {
        return QuestionOutcome::NoDecision;
    };
    match waited.get("outcome").and_then(Value::as_str) {
        Some("allow") => waited
            .get("answers")
            .and_then(|a| serde_json::from_value::<Vec<Answer>>(a.clone()).ok())
            .and_then(|a| noyce_core::question::validate(questions, &a))
            .map_or(QuestionOutcome::NoDecision, QuestionOutcome::Answered),
        Some("deny") => QuestionOutcome::Skipped,
        _ => QuestionOutcome::NoDecision,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_decision_never_auto_approves_codex_requests() {
        let cases = [
            json!({
                "jsonrpc": "2.0",
                "id": 10,
                "method": "item/commandExecution/requestApproval",
                "params": { "command": "cargo test", "threadId": "t1", "turnId": "u1", "itemId": "i1" }
            }),
            json!({
                "jsonrpc": "2.0",
                "id": 11,
                "method": "item/fileChange/requestApproval",
                "params": { "reason": "Write src/main.rs", "threadId": "t1", "turnId": "u1", "itemId": "i2", "startedAtMs": 1 }
            }),
            json!({
                "jsonrpc": "2.0",
                "id": 12,
                "method": "item/permissions/requestApproval",
                "params": { "reason": "Read /tmp", "permissions": { "network": { "enabled": true } } }
            }),
            json!({
                "jsonrpc": "2.0",
                "id": 13,
                "method": "applyPatchApproval",
                "params": { "reason": "Patch file" }
            }),
            mcp_tool_call(14),
        ];

        for raw in cases {
            let req = parse_server_request(&raw).expect("approval request");
            let resp = build_approval_response(&req, ApprovalOutcome::NoDecision);
            let result = resp.get("result").expect("result");
            assert_ne!(
                result.get("decision").and_then(Value::as_str),
                Some("accept")
            );
            assert_ne!(
                result.get("decision").and_then(Value::as_str),
                Some("approved")
            );
            assert_ne!(result.get("action").and_then(Value::as_str), Some("accept"));
            if req.method == "item/permissions/requestApproval" {
                assert_eq!(result.get("permissions"), Some(&json!({})));
            }
        }
    }

    /// The request Codex 0.172 sent live before running a Noyce MCP tool.
    fn mcp_tool_call(id: u64) -> Value {
        json!({"method":"mcpServer/elicitation/request","id":id,"params":{
            "threadId":"t1","turnId":"u1","serverName":"noyce","environmentId":null,"mode":"form",
            "_meta":{"codex_approval_kind":"mcp_tool_call","persist":["session","always"],
                "tool_name":"noyce_quota_status","tool_description":"Read limits.","tool_params":{},
                "tool_params_display":[]},
            "message":"Allow the noyce MCP server to run tool \"noyce_quota_status\"?",
            "requestedSchema":{"type":"object","properties":{}}}})
    }

    #[test]
    fn mcp_tool_calls_become_approvals_and_other_elicitations_do_not() {
        let req = parse_server_request(&mcp_tool_call(3)).expect("mcp tool approval");
        assert_eq!(req.tool, "MCP");
        assert_eq!(req.summary, "MCP: noyce noyce_quota_status");
        for (outcome, action) in [
            (ApprovalOutcome::Allow, "accept"),
            (ApprovalOutcome::Deny, "decline"),
            (ApprovalOutcome::AllowForSession, "cancel"),
            (ApprovalOutcome::NoDecision, "cancel"),
        ] {
            let resp = build_approval_response(&req, outcome);
            assert_eq!(resp["id"], json!(3));
            assert_eq!(resp["result"]["action"], json!(action));
        }
        let mut form = mcp_tool_call(4);
        form["params"]["_meta"] = json!({});
        form["params"]["requestedSchema"]["properties"] = json!({"name":{"type":"string"}});
        assert!(parse_server_request(&form).is_none());
    }

    #[tokio::test]
    async fn pump_approvals_bridges_allow_and_deny_responses() {
        let input = concat!(
            "{\"jsonrpc\":\"2.0\",\"method\":\"turn/started\",\"params\":{}}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"item/commandExecution/requestApproval\",\"params\":{\"command\":\"git status --token secret123\"}}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":8,\"method\":\"item/fileChange/requestApproval\",\"params\":{\"reason\":\"Edit config\"}}\n",
        );
        let mut out = Vec::new();
        pump_approvals(input.as_bytes(), &mut out, |req| async move {
            assert!(!req.summary.contains("secret123"));
            if req.rpc_id == json!(7) {
                ApprovalOutcome::Allow
            } else {
                ApprovalOutcome::Deny
            }
        })
        .await
        .expect("pump");

        let lines: Vec<Value> = String::from_utf8(out)
            .expect("utf8")
            .lines()
            .map(|l| serde_json::from_str(l).expect("json"))
            .collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0]["id"], json!(7));
        assert_eq!(lines[0]["result"]["decision"], json!("accept"));
        assert_eq!(lines[1]["id"], json!(8));
        assert_eq!(lines[1]["result"]["decision"], json!("decline"));
    }
}

#[cfg(test)]
mod native_scope_tests {
    use super::*;

    #[test]
    fn exact_session_choice_requires_an_advertised_plain_command() {
        let mut message = json!({"id":1,"method":"item/commandExecution/requestApproval","params":{
            "kind":"command","command":"git status","cwd":"C:/fixture","availableDecisions":["accept","acceptForSession","decline"]
        }});
        let request = parse_server_request(&message).unwrap();
        assert_eq!(
            request.session_scope.as_deref(),
            Some("git status in C:/fixture")
        );
        assert_eq!(
            build_approval_response(&request, ApprovalOutcome::AllowForSession)["result"]["decision"],
            "acceptForSession"
        );
        message["params"]["networkApprovalContext"] = json!({"host":"example.invalid"});
        let network = parse_server_request(&message).unwrap();
        assert!(network.session_scope.is_none());
        assert_eq!(
            build_approval_response(&network, ApprovalOutcome::AllowForSession)["result"]["decision"],
            "cancel"
        );
        message["params"]["networkApprovalContext"] = Value::Null;
        message["params"]["command"] = json!("git  status");
        assert!(
            parse_server_request(&message)
                .unwrap()
                .session_scope
                .is_none()
        );
        message["params"]["command"] = json!("git status");
        message["params"]["availableDecisions"] = Value::Null;
        assert!(
            parse_server_request(&message)
                .unwrap()
                .session_scope
                .is_none()
        );
    }

    fn user_input(questions: Value) -> Value {
        json!({"jsonrpc":"2.0","id":31,"method":"item/tool/requestUserInput",
               "params":{"threadId":"t","turnId":"u","itemId":"i","isBlocking":true,"questions":questions}})
    }

    #[test]
    fn codex_questions_translate_and_answers_go_back_by_id() {
        let req = parse_user_input_request(&user_input(json!([
            {"id":"db","header":"Database","question":"Which database?","isOther":true,
             "options":[{"label":"Postgres","description":"Server"},{"label":"SQLite","description":"File"}]},
            {"id":"name","header":"Name","question":"Project name?","options":null}
        ])))
        .expect("questions");
        assert_eq!(req.rpc_id, json!(31));
        assert!(req.questions[0].free_text && !req.questions[0].multi);
        assert_eq!(req.questions[0].options[1].label, "SQLite");
        assert!(req.questions[1].free_text && req.questions[1].options.is_empty());
        let answers = vec![
            Answer {
                question_id: "db".into(),
                values: vec!["SQLite".into()],
            },
            Answer {
                question_id: "name".into(),
                values: vec!["widget".into()],
            },
        ];
        let reply = build_user_input_response(&req, &QuestionOutcome::Answered(answers));
        assert_eq!(reply["id"], 31);
        assert_eq!(
            reply["result"]["answers"]["db"]["answers"],
            json!(["SQLite"])
        );
        assert_eq!(
            reply["result"]["answers"]["name"]["answers"],
            json!(["widget"])
        );
        let skipped = build_user_input_response(&req, &QuestionOutcome::Skipped);
        assert_eq!(skipped["result"]["answers"], json!({}));
        let none = build_user_input_response(&req, &QuestionOutcome::NoDecision);
        assert!(none.get("result").is_none() && none["error"]["code"] == -32000);
    }

    #[test]
    fn secret_or_unreadable_codex_questions_stay_in_the_terminal() {
        assert!(
            parse_user_input_request(&user_input(json!([
                {"id":"key","header":"Key","question":"API key?","isSecret":true}
            ])))
            .is_none()
        );
        assert!(parse_user_input_request(&user_input(json!([]))).is_none());
        assert!(parse_user_input_request(&user_input(json!([{"id":"x"}]))).is_none());
        assert!(
            parse_user_input_request(
                &json!({"jsonrpc":"2.0","method":"item/tool/requestUserInput","params":{}})
            )
            .is_none()
        );
    }

    #[tokio::test]
    async fn daemon_answers_reach_codex_only_when_they_fit() {
        use axum::routing::{get, post};
        async fn serve(wait: Value) -> u16 {
            let app = axum::Router::new()
                .route(
                    "/api/v1/approvals",
                    post(|| async { axum::Json(json!({"hold": true, "id": "q1"})) }),
                )
                .route(
                    "/api/v1/approvals/q1/wait",
                    get(move || async move { axum::Json(wait) }),
                );
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind");
            let port = listener.local_addr().expect("addr").port();
            tokio::spawn(async move {
                let _ = axum::serve(listener, app).await;
            });
            port
        }
        let req = parse_user_input_request(&user_input(json!([
            {"id":"db","header":"","question":"Which?","options":[{"label":"A","description":""}]}
        ])))
        .expect("questions");
        for (wait, expected) in [
            (
                json!({"outcome":"allow","answers":[{"question_id":"db","values":["A"]}]}),
                QuestionOutcome::Answered(vec![Answer {
                    question_id: "db".into(),
                    values: vec!["A".into()],
                }]),
            ),
            (
                json!({"outcome":"allow","answers":[{"question_id":"db","values":["B"]}]}),
                QuestionOutcome::NoDecision,
            ),
            (json!({"outcome":"deny"}), QuestionOutcome::Skipped),
            (json!({"outcome":"none"}), QuestionOutcome::NoDecision),
        ] {
            let port = serve(wait).await;
            assert_eq!(request_daemon_answers(port, "t", "s", &req).await, expected);
        }
    }
}

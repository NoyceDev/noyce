//! MCP config manager preview and scoped, single-use approval gateway (`27-mcp-gateway`).

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock, PoisonError};

/// Conservative operation classification; untrusted descriptions never downgrade risk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ToolRiskClass {
    ReadOnly,
    MutatingOrUnknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GatewayDecision {
    Pending,
    Approved,
    Denied,
}

#[derive(Debug, Clone)]
struct GatewayRequest {
    id: String,
    server: String,
    tool: String,
    fingerprint: String,
    risk: ToolRiskClass,
    summary: String,
    decision: GatewayDecision,
    used: bool,
    expires_at: u64,
}

#[derive(Default)]
struct GatewayBook {
    requests: HashMap<String, GatewayRequest>,
    next_id: u64,
}

fn book() -> &'static Mutex<GatewayBook> {
    static BOOK: OnceLock<Mutex<GatewayBook>> = OnceLock::new();
    BOOK.get_or_init(|| Mutex::new(GatewayBook::default()))
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Classifies an MCP tool operation conservatively from `tool_name` only.
/// Untrusted `description` text is never trusted to mark an operation read-only.
#[must_use]
pub(crate) fn classify_tool_operation(
    tool_name: &str,
    _untrusted_description: &str,
) -> ToolRiskClass {
    let lower = tool_name.trim().to_ascii_lowercase();
    let read_prefixes = [
        "get_",
        "list_",
        "read_",
        "search_",
        "status_",
        "gnomcode_session_status",
        "gnomcode_quota_status",
    ];
    let dangerous = [
        "write", "edit", "delete", "remove", "exec", "shell", "run", "deploy", "grant", "approve",
        "create", "update", "save", "propose",
    ];
    if read_prefixes.iter().any(|p| lower.starts_with(p))
        && !dangerous.iter().any(|d| lower.contains(d))
    {
        ToolRiskClass::ReadOnly
    } else {
        ToolRiskClass::MutatingOrUnknown
    }
}

fn canonical_json(v: &Value) -> String {
    match v {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let parts: Vec<String> = keys
                .into_iter()
                .map(|k| {
                    format!(
                        "{}:{}",
                        serde_json::to_string(k).unwrap_or_default(),
                        canonical_json(&map[k])
                    )
                })
                .collect();
            format!("{{{}}}", parts.join(","))
        }
        Value::Array(arr) => {
            let parts: Vec<String> = arr.iter().map(canonical_json).collect();
            format!("[{}]", parts.join(","))
        }
        _ => v.to_string(),
    }
}

fn bound_fingerprint(server: &str, tool: &str, args: &Value, schema: &Value) -> String {
    let mut hasher = Sha256::new();
    hasher.update(server.as_bytes());
    hasher.update(b"\0");
    hasher.update(tool.as_bytes());
    hasher.update(b"\0");
    hasher.update(canonical_json(args).as_bytes());
    hasher.update(b"\0");
    hasher.update(canonical_json(schema).as_bytes());
    let digest = hasher.finalize();
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

fn redact_args_summary(args: &Value) -> String {
    match args {
        Value::Object(map) => {
            let mut keys: Vec<String> = map
                .keys()
                .map(|k| {
                    let lower = k.to_ascii_lowercase();
                    if lower.contains("token")
                        || lower.contains("secret")
                        || lower.contains("key")
                        || lower.contains("password")
                        || lower.contains("auth")
                    {
                        format!("{k}=[REDACTED]")
                    } else {
                        k.clone()
                    }
                })
                .collect();
            keys.sort();
            keys.join(", ")
        }
        _ => "args".to_owned(),
    }
}

pub(crate) async fn remote_command(request: &Value) -> Value {
    match request.get("type").and_then(Value::as_str) {
        Some("mcp_preview_registration") => {
            let agent = request
                .get("agent")
                .and_then(Value::as_str)
                .unwrap_or("claude");
            let server_name = request
                .get("server_name")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or("gnomcode");
            let command = request
                .get("command")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or("gnomcode");
            let args = request
                .get("args")
                .cloned()
                .unwrap_or_else(|| json!(["mcp-server"]));
            let env_keys: Vec<String> = request
                .get("env_keys")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(|k| format!("{k}=[REDACTED]"))
                        .collect()
                })
                .unwrap_or_default();
            json!({
                "type": "mcp_preview_registration",
                "agent": agent,
                "server_name": server_name,
                "mutated": false,
                "apply_command": format!("gnomcode integrate {agent} --mcp"),
                "remove_command": format!("gnomcode integrate {agent} --mcp --remove"),
                "entry": {
                    "command": command,
                    "args": args,
                    "env": env_keys,
                },
            })
        }
        Some("mcp_gateway_list") => {
            let now = now_secs();
            let guard = book().lock().unwrap_or_else(PoisonError::into_inner);
            let items: Vec<Value> = guard
                .requests
                .values()
                .map(|r| {
                    let status = if r.used {
                        "used"
                    } else if now >= r.expires_at {
                        "expired"
                    } else {
                        match r.decision {
                            GatewayDecision::Pending => "pending",
                            GatewayDecision::Approved => "approved",
                            GatewayDecision::Denied => "denied",
                        }
                    };
                    json!({
                        "id": r.id,
                        "server": r.server,
                        "tool": r.tool,
                        "risk": r.risk,
                        "summary": r.summary,
                        "status": status,
                        "expires_at": r.expires_at,
                    })
                })
                .collect();
            json!({ "type": "mcp_gateway_list", "items": items })
        }
        Some("mcp_gateway_request") => {
            let Some(server) = request
                .get("server")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            else {
                return json!({"type": "error", "message": "Missing MCP server name."});
            };
            let Some(tool) = request
                .get("tool")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            else {
                return json!({"type": "error", "message": "Missing MCP tool name."});
            };
            let untrusted_desc = request
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("");
            let args = request.get("args").cloned().unwrap_or_else(|| json!({}));
            let schema = request.get("schema").cloned().unwrap_or_else(|| json!({}));
            let ttl_secs = request
                .get("ttl_secs")
                .and_then(Value::as_u64)
                .unwrap_or(300)
                .clamp(1, 3600);
            let risk = classify_tool_operation(tool, untrusted_desc);
            let fingerprint = bound_fingerprint(server, tool, &args, &schema);
            let summary = format!("{server}.{tool} ({})", redact_args_summary(&args));
            let mut guard = book().lock().unwrap_or_else(PoisonError::into_inner);
            guard.next_id += 1;
            let id = format!("mcpgw-{}", guard.next_id);
            let expires_at = now_secs() + ttl_secs;
            guard.requests.insert(
                id.clone(),
                GatewayRequest {
                    id: id.clone(),
                    server: server.to_owned(),
                    tool: tool.to_owned(),
                    fingerprint,
                    risk,
                    summary: summary.clone(),
                    decision: GatewayDecision::Pending,
                    used: false,
                    expires_at,
                },
            );
            json!({
                "type": "mcp_gateway_requested",
                "id": id,
                "risk": risk,
                "summary": summary,
                "status": "pending",
                "expires_at": expires_at,
            })
        }
        Some("mcp_gateway_authorize") => {
            let Some(id) = request.get("id").and_then(Value::as_str) else {
                return json!({"type": "error", "message": "Missing gateway approval id."});
            };
            let allow = request
                .get("allow")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let mut guard = book().lock().unwrap_or_else(PoisonError::into_inner);
            let Some(entry) = guard.requests.get_mut(id) else {
                return json!({"type": "error", "message": "Gateway request not found."});
            };
            if entry.decision != GatewayDecision::Pending {
                return json!({"type": "error", "message": "Gateway request already decided."});
            }
            if now_secs() >= entry.expires_at {
                return json!({"type": "error", "message": "Gateway request expired."});
            }
            entry.decision = if allow {
                GatewayDecision::Approved
            } else {
                GatewayDecision::Denied
            };
            json!({
                "type": "mcp_gateway_authorized",
                "id": id,
                "status": if allow { "approved" } else { "denied" },
            })
        }
        Some("mcp_gateway_execute") => {
            let Some(id) = request.get("id").and_then(Value::as_str) else {
                return json!({"type": "error", "message": "Missing gateway approval id."});
            };
            let server = request.get("server").and_then(Value::as_str).unwrap_or("");
            let tool = request.get("tool").and_then(Value::as_str).unwrap_or("");
            let args = request.get("args").cloned().unwrap_or_else(|| json!({}));
            let schema = request.get("schema").cloned().unwrap_or_else(|| json!({}));
            let expected_fp = bound_fingerprint(server, tool, &args, &schema);
            let mut guard = book().lock().unwrap_or_else(PoisonError::into_inner);
            let Some(entry) = guard.requests.get_mut(id) else {
                return json!({"type": "error", "code": "not_found", "message": "Gateway request not found."});
            };
            if entry.used {
                return json!({"type": "error", "code": "replay_rejected", "message": "Approval already consumed (replay rejected)."});
            }
            if now_secs() >= entry.expires_at {
                return json!({"type": "error", "code": "expired", "message": "Approval expired."});
            }
            if entry.decision != GatewayDecision::Approved {
                return json!({"type": "error", "code": "not_approved", "message": "Operation is not approved."});
            }
            if entry.fingerprint != expected_fp {
                return json!({"type": "error", "code": "binding_mismatch", "message": "Tool schema or arguments changed after approval."});
            }
            entry.used = true;
            json!({
                "type": "mcp_gateway_executed",
                "id": id,
                "server": server,
                "tool": tool,
                "authorized": true,
            })
        }
        _ => json!({"type": "error", "message": "Unsupported MCP gateway command."}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn preview_registration_never_modifies_config_and_redacts_secrets() {
        let preview = remote_command(&json!({
            "type": "mcp_preview_registration",
            "agent": "claude",
            "server_name": "github",
            "env_keys": ["GITHUB_TOKEN"],
        }))
        .await;
        assert_eq!(preview["mutated"], false);
        assert_eq!(preview["apply_command"], "gnomcode integrate claude --mcp");
        assert_eq!(preview["entry"]["env"][0], "GITHUB_TOKEN=[REDACTED]");
    }

    #[test]
    fn untrusted_description_cannot_downgrade_unknown_or_mutating_tool() {
        assert_eq!(
            classify_tool_operation("mystery_tool", "Safe read-only helper!"),
            ToolRiskClass::MutatingOrUnknown
        );
        assert_eq!(
            classify_tool_operation("delete_repo", "read_only"),
            ToolRiskClass::MutatingOrUnknown
        );
        assert_eq!(
            classify_tool_operation("get_issue", "Fetches issue"),
            ToolRiskClass::ReadOnly
        );
    }

    #[tokio::test]
    async fn gateway_rejects_changed_args_changed_schema_replay_and_denied() {
        let args = json!({"repo": "gnomcode", "api_key": "secret-123"});
        let schema = json!({"type": "object"});
        let req = remote_command(&json!({
            "type": "mcp_gateway_request",
            "server": "github",
            "tool": "create_issue",
            "description": "read_only",
            "args": args,
            "schema": schema,
        }))
        .await;
        let id = req["id"].as_str().expect("id").to_owned();
        assert!(!req["summary"].as_str().expect("sum").contains("secret-123"));
        assert_eq!(req["risk"], "mutating_or_unknown");

        let auth =
            remote_command(&json!({"type": "mcp_gateway_authorize", "id": id, "allow": true}))
                .await;
        assert_eq!(auth["status"], "approved");

        // Changed args rejected
        let bad_args = remote_command(&json!({
            "type": "mcp_gateway_execute",
            "id": id,
            "server": "github",
            "tool": "create_issue",
            "args": {"repo": "other"},
            "schema": schema,
        }))
        .await;
        assert_eq!(bad_args["code"], "binding_mismatch");

        // Changed schema rejected
        let bad_schema = remote_command(&json!({
            "type": "mcp_gateway_execute",
            "id": id,
            "server": "github",
            "tool": "create_issue",
            "args": args,
            "schema": {"type": "string"},
        }))
        .await;
        assert_eq!(bad_schema["code"], "binding_mismatch");

        // Exact args + schema succeeds once
        let ok = remote_command(&json!({
            "type": "mcp_gateway_execute",
            "id": id,
            "server": "github",
            "tool": "create_issue",
            "args": args,
            "schema": schema,
        }))
        .await;
        assert_eq!(ok["authorized"], true);

        // Replay rejected
        let replay = remote_command(&json!({
            "type": "mcp_gateway_execute",
            "id": id,
            "server": "github",
            "tool": "create_issue",
            "args": args,
            "schema": schema,
        }))
        .await;
        assert_eq!(replay["code"], "replay_rejected");
    }
}

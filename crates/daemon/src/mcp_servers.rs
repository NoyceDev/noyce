//! Settings > MCP servers: the servers Noyce adds to the agents it starts, the servers found in
//! the agents' own settings (import), a live test of one server, and what one chat got.
//!
//! Environment and header values go to the system secret store and are never sent back; the
//! app only learns which keys have a saved value.

use crate::api::{AppState, validate_auth};
use axum::Json;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use noyce_pty::mcp_servers::{
    self as mcp, McpServer, PREF_KEY, SECRET_NAME, ServerValues, Transport, Values, handshake,
    import,
};
use noyce_store::Database;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;

/// How long a test may take (an `npx` server can download itself first).
const TEST_LIMIT: Duration = Duration::from_secs(45);

type ApiError = (StatusCode, Json<Value>);

fn error(status: StatusCode, message: impl Into<String>) -> ApiError {
    (
        status,
        Json(json!({"ok": false, "message": message.into()})),
    )
}

fn authorize(headers: &HeaderMap, state: &AppState) -> Result<(), ApiError> {
    validate_auth(headers, &state.bearer_token).map_err(|status| {
        error(
            status,
            "Noyce could not verify this request, so nothing was changed. Reload the app and try again.",
        )
    })
}

const STORE_ERROR: &str = "Noyce could not read or save its settings database. Check that the disk has free space and the Noyce data folder is writable, then try again.";

fn secret_store_error(action: &str) -> ApiError {
    error(
        StatusCode::INTERNAL_SERVER_ERROR,
        format!(
            "Noyce could not {action} in your system's secure storage (Credential Manager, Keychain or Secret Service). Make sure it is available and unlocked, then try again. On Linux this needs secret-tool (the libsecret-tools package) and an unlocked keyring."
        ),
    )
}

#[derive(Debug, Deserialize)]
pub(crate) struct ProfileQuery {
    #[serde(default)]
    profile_id: Option<String>,
}

fn resolve_profile(db: &Database, requested: Option<&str>) -> Result<String, ApiError> {
    crate::profiles::effective_profile_id(db, requested)
        .map_err(|msg| error(StatusCode::BAD_REQUEST, msg))
}

/// Reads the saved server list for `profile_id` (fail closed for non-default profiles).
fn load_servers_for_profile(db: &Database, profile_id: &str) -> Result<Vec<McpServer>, ApiError> {
    let text = db
        .get_profile_pref(profile_id, PREF_KEY)
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, STORE_ERROR))?;
    match text {
        None => Ok(Vec::new()),
        Some(text) => serde_json::from_str(&text).map_err(|_| {
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Noyce's saved MCP server list is damaged and can't be read. Remove and add the servers again.",
            )
        }),
    }
}

fn save_servers_for_profile(
    db: &Database,
    profile_id: &str,
    servers: &[McpServer],
) -> Result<(), ApiError> {
    let text = serde_json::to_string(servers)
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, STORE_ERROR))?;
    db.set_profile_pref(profile_id, PREF_KEY, &text)
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, STORE_ERROR))
}

async fn load_values_for_profile(profile_id: &str) -> Result<Values, ApiError> {
    let pid = profile_id.to_owned();
    let loaded = tokio::task::spawn_blocking(move || {
        crate::profiles::load_profile_secret(&pid, SECRET_NAME)
    })
    .await
    .map_err(|_| secret_store_error("read the saved values"))?
    .map_err(|_| secret_store_error("read the saved values"))?;
    Ok(loaded
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default())
}

async fn save_values_for_profile(profile_id: &str, values: Values) -> Result<(), ApiError> {
    let pid = profile_id.to_owned();
    tokio::task::spawn_blocking(move || {
        let text = serde_json::to_string(&values).unwrap_or_else(|_| "{}".to_owned());
        if values.is_empty() {
            crate::profiles::delete_profile_secret(&pid, SECRET_NAME)
        } else {
            crate::profiles::save_profile_secret(&pid, SECRET_NAME, &text)
        }
    })
    .await
    .map_err(|_| secret_store_error("save the values"))?
    .map_err(|_| secret_store_error("save the values"))
}

/// Agents a server can be limited to, for the app.
fn agent_choices() -> Vec<Value> {
    mcp::AGENTS
        .iter()
        .map(|id| json!({"id": id, "label": mcp::agent_label(id)}))
        .collect()
}

fn view(server: &McpServer, values: Option<&Values>) -> Value {
    let saved = values.and_then(|all| all.get(&server.id));
    let has_value: serde_json::Map<String, Value> = server
        .transport
        .secret_keys()
        .iter()
        .map(|key| {
            let known = saved.map(|v| v.for_transport(&server.transport).contains_key(key));
            (key.clone(), known.map_or(Value::Null, Value::Bool))
        })
        .collect();
    let mut value = serde_json::to_value(server).unwrap_or_default();
    value["has_value"] = Value::Object(has_value);
    value
}

fn project_folders(db: &Database) -> Vec<String> {
    let mut folders: Vec<String> = db
        .list_projects()
        .map(|projects| {
            projects
                .into_iter()
                .map(|p| p.repo_root)
                .filter(|root| !root.trim().is_empty())
                .collect()
        })
        .unwrap_or_default();
    folders.sort();
    folders.dedup();
    folders
}

/// `GET settings/mcp-servers`: the managed list (keys only), the agent choices and the known
/// project folders.
pub(crate) async fn list_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Query(query): Query<ProfileQuery>,
) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    let (profile_id, servers, projects, tools) = {
        let db = state.db.lock().await;
        let pid = resolve_profile(&db, query.profile_id.as_deref())?;
        let tools = db
            .get_feature_toggles()
            .map(|t| t.agent_tools_enabled)
            .unwrap_or(true);
        (
            pid.clone(),
            load_servers_for_profile(&db, &pid)?,
            project_folders(&db),
            tools,
        )
    };
    // Values are read only to say which keys have one; a store that can't be read says unknown.
    let needs_values = servers
        .iter()
        .any(|s| !s.transport.secret_keys().is_empty());
    let values = if needs_values {
        load_values_for_profile(&profile_id).await.ok()
    } else {
        None
    };
    let values_unreadable = needs_values && values.is_none();
    Ok(Json(json!({
        "servers": servers.iter().map(|s| view(s, values.as_ref())).collect::<Vec<_>>(),
        "agents": agent_choices(),
        "projects": projects,
        "noyce_tools": tools,
        "values_unreadable": values_unreadable,
    })))
}

/// One key and its new value; `None` or empty keeps the saved value.
#[derive(Debug, Deserialize)]
pub(crate) struct KeyValue {
    key: String,
    #[serde(default)]
    value: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct SaveRequest {
    #[serde(default)]
    profile_id: Option<String>,
    server: McpServer,
    #[serde(default)]
    values: Vec<KeyValue>,
}

/// The server with its key list taken from `values`, and the new values given.
fn with_keys(
    mut server: McpServer,
    values: &[KeyValue],
) -> (McpServer, Vec<(String, Option<String>)>) {
    let keys: Vec<String> = values.iter().map(|kv| kv.key.trim().to_owned()).collect();
    match &mut server.transport {
        Transport::Stdio {
            env_keys,
            args,
            command,
        } => {
            *env_keys = keys;
            *command = command.trim().to_owned();
            args.retain(|arg| !arg.is_empty());
        }
        Transport::Http { header_keys, url } | Transport::Sse { header_keys, url } => {
            *header_keys = keys;
            *url = url.trim().to_owned();
        }
    }
    server.name = server.name.trim().to_owned();
    let given = values
        .iter()
        .map(|kv| {
            (
                kv.key.trim().to_owned(),
                kv.value.clone().filter(|v| !v.is_empty()),
            )
        })
        .collect();
    (server, given)
}

/// The values of `server` after applying `given` to `saved`.
///
/// # Errors
/// When a key has neither a new nor a saved value.
fn merged_values(
    server: &McpServer,
    given: &[(String, Option<String>)],
    saved: Option<&ServerValues>,
) -> Result<ServerValues, String> {
    let empty = std::collections::BTreeMap::new();
    let before = saved.map_or(&empty, |s| s.for_transport(&server.transport));
    let mut map = std::collections::BTreeMap::new();
    for (key, value) in given {
        let value = match value {
            Some(value) => value.clone(),
            None => before.get(key).cloned().ok_or_else(|| {
                format!("Enter a value for {key}. Values are kept in your system's secure storage.")
            })?,
        };
        map.insert(key.clone(), value);
    }
    Ok(match server.transport {
        Transport::Stdio { .. } => ServerValues {
            env: map,
            headers: std::collections::BTreeMap::new(),
        },
        _ => ServerValues {
            env: std::collections::BTreeMap::new(),
            headers: map,
        },
    })
}

/// `POST settings/mcp-servers`: adds or changes one server.
pub(crate) async fn save_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(request): Json<SaveRequest>,
) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    let (mut server, given) = with_keys(request.server, &request.values);
    if server.id.trim().is_empty() {
        server.id = mcp::new_id();
    }
    let (profile_id, mut servers) = {
        let db = state.db.lock().await;
        let pid = resolve_profile(&db, request.profile_id.as_deref())?;
        let servers = load_servers_for_profile(&db, &pid)?;
        (pid, servers)
    };
    mcp::validate(&server, &servers).map_err(|m| error(StatusCode::BAD_REQUEST, m))?;
    let had_values = servers
        .iter()
        .find(|s| s.id == server.id)
        .is_some_and(|s| !s.transport.secret_keys().is_empty());
    let has_values = !given.is_empty();
    if has_values || had_values {
        let mut all = load_values_for_profile(&profile_id).await?;
        if has_values {
            let merged = merged_values(&server, &given, all.get(&server.id))
                .map_err(|m| error(StatusCode::BAD_REQUEST, m))?;
            all.insert(server.id.clone(), merged);
        } else {
            all.remove(&server.id);
        }
        save_values_for_profile(&profile_id, all).await?;
    }
    match servers.iter_mut().find(|s| s.id == server.id) {
        Some(existing) => *existing = server.clone(),
        None => servers.push(server.clone()),
    }
    save_servers_for_profile(&*state.db.lock().await, &profile_id, &servers)?;
    Ok(Json(json!({"ok": true, "server": view(&server, None)})))
}

#[derive(Debug, Deserialize)]
pub(crate) struct IdRequest {
    #[serde(default)]
    profile_id: Option<String>,
    id: String,
}

/// `DELETE settings/mcp-servers`: removes one server and its values.
pub(crate) async fn delete_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(request): Json<IdRequest>,
) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    let db = state.db.lock().await;
    let profile_id = resolve_profile(&db, request.profile_id.as_deref())?;
    let mut servers = load_servers_for_profile(&db, &profile_id)?;
    let Some(index) = servers.iter().position(|s| s.id == request.id) else {
        return Err(error(
            StatusCode::NOT_FOUND,
            "That server is no longer in the list. Reload Settings to see the current list.",
        ));
    };
    let removed = servers.remove(index);
    save_servers_for_profile(&db, &profile_id, &servers)?;
    drop(db);
    if !removed.transport.secret_keys().is_empty() {
        // Best effort: a value left behind belongs to no server and is never used.
        if let Ok(mut all) = load_values_for_profile(&profile_id).await
            && all.remove(&removed.id).is_some()
            && save_values_for_profile(&profile_id, all).await.is_err()
        {
            tracing::warn!(
                "An MCP server's saved values could not be removed from the secret store"
            );
        }
    }
    Ok(Json(json!({"ok": true})))
}

fn scan_now(projects: Vec<String>) -> import::Scan {
    let locations = import::Locations::for_home(&noyce_platform::user_home_dir());
    let mut scan = import::scan(&locations, &projects);
    let plugins = noyce_platform::noyce_home().join("plugins");
    scan.servers.extend(
        crate::plugins::mcp_servers(&plugins)
            .into_iter()
            .map(|entry| plugin_found(&plugins, entry)),
    );
    scan
}

/// A server a plugin that is on offers. Nothing runs it until the person imports it here,
/// having seen its exact command.
fn plugin_found(root: &std::path::Path, entry: crate::plugins::McpServerEntry) -> import::Found {
    let mut notes = vec![format!(
        "Offered by the plugin {}. Import it only if you trust this command.",
        entry.plugin
    )];
    if !entry.env.is_empty() {
        notes.push("Its variables have no values yet. Enter them after importing.".to_owned());
    }
    import::Found {
        key: format!("plugin|{}|{}", entry.plugin, entry.id),
        agent: "plugin".to_owned(),
        origin: format!("Plugin {}", entry.plugin),
        path: root.join(&entry.plugin).to_string_lossy().into_owned(),
        project: None,
        name: entry.id,
        transport: Transport::Stdio {
            command: entry.command,
            args: entry.args,
            env_keys: entry.env,
        },
        disabled: false,
        noyce: false,
        notes,
        values: ServerValues::default(),
    }
}

async fn scan_with_projects(
    state: &AppState,
    requested_profile: Option<&str>,
) -> Result<(String, import::Scan, Vec<McpServer>), ApiError> {
    let (profile_id, projects, servers) = {
        let db = state.db.lock().await;
        let pid = resolve_profile(&db, requested_profile)?;
        (
            pid.clone(),
            project_folders(&db),
            load_servers_for_profile(&db, &pid)?,
        )
    };
    let scan = tokio::task::spawn_blocking(move || scan_now(projects))
        .await
        .map_err(|_| {
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Reading the agents' settings stopped unexpectedly. Try again.",
            )
        })?;
    Ok((profile_id, scan, servers))
}

/// `GET settings/mcp-servers/found`: servers in the agents' own settings (keys only).
pub(crate) async fn found_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Query(query): Query<ProfileQuery>,
) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    let (_, scan, servers) = scan_with_projects(&state, query.profile_id.as_deref()).await?;
    let found: Vec<Value> = scan
        .servers
        .iter()
        .map(|found| {
            let managed = servers
                .iter()
                .find(|s| s.transport.same_target(&found.transport))
                .map(|s| s.name.clone());
            let mut value = serde_json::to_value(found).unwrap_or_default();
            value["agent_label"] = json!(if found.agent == "plugin" {
                "a plugin"
            } else {
                mcp::agent_label(&found.agent)
            });
            value["managed_as"] = json!(managed);
            value
        })
        .collect();
    Ok(Json(json!({"found": found, "problems": scan.problems})))
}

#[derive(Debug, Deserialize)]
pub(crate) struct ImportRequest {
    #[serde(default)]
    profile_id: Option<String>,
    key: String,
}

/// `POST settings/mcp-servers/import`: copies one found server into Noyce's list. The agent's
/// own file is read again and never changed.
pub(crate) async fn import_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(request): Json<ImportRequest>,
) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    let (profile_id, scan, servers) =
        scan_with_projects(&state, request.profile_id.as_deref()).await?;
    let Some(found) = scan.servers.iter().find(|f| f.key == request.key) else {
        return Err(error(
            StatusCode::NOT_FOUND,
            "That server is no longer in the agent's settings. Select Scan again to see the current list.",
        ));
    };
    if found.noyce {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "This is Noyce's own server. Agents get it from Settings > Agents > Give agents Noyce tools.",
        ));
    }
    let server = import::to_managed(found, &servers, mcp::new_id());
    mcp::validate(&server, &servers).map_err(|m| error(StatusCode::BAD_REQUEST, m))?;
    let given = found.values.for_transport(&found.transport);
    if !given.is_empty() {
        let mut all = load_values_for_profile(&profile_id).await?;
        all.insert(server.id.clone(), found.values.clone());
        save_values_for_profile(&profile_id, all).await?;
    }
    let mut servers = servers;
    servers.push(server.clone());
    save_servers_for_profile(&*state.db.lock().await, &profile_id, &servers)?;
    Ok(Json(json!({"ok": true, "server": view(&server, None)})))
}

#[derive(Debug, Deserialize)]
pub(crate) struct TestRequest {
    #[serde(default)]
    profile_id: Option<String>,
    /// A saved server to test as saved.
    #[serde(default)]
    id: Option<String>,
    /// A server being edited, tested before it is saved.
    #[serde(default)]
    server: Option<McpServer>,
    #[serde(default)]
    values: Vec<KeyValue>,
}

/// `POST settings/mcp-servers/test`: starts or connects to one server and lists its tools.
pub(crate) async fn test_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(request): Json<TestRequest>,
) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    let (profile_id, servers) = {
        let db = state.db.lock().await;
        let pid = resolve_profile(&db, request.profile_id.as_deref())?;
        let servers = load_servers_for_profile(&db, &pid)?;
        (pid, servers)
    };
    let (server, given) = match (request.server, request.id) {
        (Some(draft), _) => with_keys(draft, &request.values),
        (None, Some(id)) => {
            let Some(server) = servers.iter().find(|s| s.id == id).cloned() else {
                return Err(error(
                    StatusCode::NOT_FOUND,
                    "That server is no longer in the list. Reload Settings to see the current list.",
                ));
            };
            let keys = server
                .transport
                .secret_keys()
                .iter()
                .map(|k| (k.clone(), None))
                .collect();
            (server, keys)
        }
        (None, None) => return Err(error(StatusCode::BAD_REQUEST, "Choose a server to test.")),
    };
    if let Transport::Stdio { command, .. } = &server.transport
        && command.trim().is_empty()
    {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "Enter the command that starts the server, then test.",
        ));
    }
    if let Transport::Http { url, .. } | Transport::Sse { url, .. } = &server.transport
        && !url.starts_with("http://")
        && !url.starts_with("https://")
    {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "Enter the server's full address, starting with http:// or https://, then test.",
        ));
    }
    let needs_saved = given.iter().any(|(_, v)| v.is_none());
    let saved = if needs_saved {
        load_values_for_profile(&profile_id)
            .await?
            .remove(&server.id)
    } else {
        None
    };
    let values = merged_values(&server, &given, saved.as_ref())
        .map_err(|m| error(StatusCode::BAD_REQUEST, m))?;
    let cwd = server
        .projects
        .as_ref()
        .and_then(|p| p.iter().map(std::path::PathBuf::from).find(|p| p.is_dir()))
        .unwrap_or_else(noyce_platform::user_home_dir);
    let outcome = handshake::test(&server, &values, &cwd, TEST_LIMIT).await;
    Ok(Json(serde_json::to_value(outcome).unwrap_or_default()))
}

/// Whether `id` is a session id that is safe in a file name.
fn safe_session_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The host id a chat's launch record is filed under: its live host, else its saved target,
/// else the id as given.
fn record_host(db: &Database, session: &str, hosted: &[noyce_pty::SessionRecord]) -> String {
    let sessions = db.list_active_sessions(usize::MAX).unwrap_or_default();
    crate::remote::conversation_host(db, session, &sessions, hosted)
        .ok()
        .flatten()
        .map(|host| host.session_id.clone())
        .or_else(|| {
            db.conversation_target(session)
                .ok()
                .flatten()
                .map(|(host, _, _)| host)
        })
        .unwrap_or_else(|| session.to_owned())
}

/// Remote `chat_mcp_servers`: what the chat's latest launch got. The app names the chat by
/// its transcript id (`claude-code:<uuid>`); launch records are keyed by the host that ran it.
pub(crate) async fn chat_command(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let Some(session) = request.get("session_id").and_then(Value::as_str) else {
        return json!({"type": "error", "message": "Missing session_id."});
    };
    if session.is_empty()
        || session.len() > 128
        || session.contains(['/', '\\', '.'])
        || session.chars().any(char::is_control)
    {
        return json!({"type": "error", "message": "That chat id is not valid."});
    }
    let host = {
        let guard = db.lock().await;
        record_host(&guard, session, &noyce_pty::list_active_sessions())
    };
    // A chat Noyce never launched has no record, which the section shows as such.
    let record = safe_session_id(&host)
        .then(|| mcp::read_record(&noyce_platform::noyce_home(), &host))
        .flatten();
    json!({"type": "chat_mcp_servers", "record": record})
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kv(key: &str, value: Option<&str>) -> KeyValue {
        KeyValue {
            key: key.into(),
            value: value.map(str::to_owned),
        }
    }

    fn server() -> McpServer {
        McpServer {
            id: "m1".into(),
            name: " github ".into(),
            enabled: true,
            transport: Transport::Stdio {
                command: " npx ".into(),
                args: vec!["-y".into(), String::new(), "gh".into()],
                env_keys: vec!["IGNORED".into()],
            },
            agents: None,
            projects: None,
            imported_from: None,
        }
    }

    #[test]
    fn a_native_chat_id_finds_the_host_its_record_is_filed_under() {
        let db = Database::open_in_memory().expect("database");
        db.save_conversation_launch("host-1", "claude-code", "/repo", None)
            .expect("launch");
        db.bind_conversation_host("host-1", "claude-code:abc")
            .expect("bind");
        assert_eq!(record_host(&db, "claude-code:abc", &[]), "host-1");
        assert_eq!(record_host(&db, "host-1", &[]), "host-1");
        assert_eq!(record_host(&db, "unknown", &[]), "unknown");
        assert!(!safe_session_id("claude-code:abc"));
    }

    #[test]
    fn keys_come_from_the_values_list_and_blanks_keep_saved_values() {
        let (server, given) =
            with_keys(server(), &[kv("TOKEN", Some("new")), kv("OTHER", Some(""))]);
        assert_eq!(server.name, "github");
        assert_eq!(
            server.transport,
            Transport::Stdio {
                command: "npx".into(),
                args: vec!["-y".into(), "gh".into()],
                env_keys: vec!["TOKEN".into(), "OTHER".into()],
            }
        );
        assert_eq!(given[1], ("OTHER".to_owned(), None));
        let saved = ServerValues {
            env: [("OTHER".to_owned(), "kept".to_owned())].into(),
            headers: Default::default(),
        };
        let merged = merged_values(&server, &given, Some(&saved)).expect("merged");
        assert_eq!(merged.env["TOKEN"], "new");
        assert_eq!(merged.env["OTHER"], "kept");
        let error = merged_values(&server, &given, None).expect_err("no saved value");
        assert!(error.contains("Enter a value for OTHER"));
    }

    #[test]
    fn views_never_carry_values() {
        let (server, _) = with_keys(server(), &[kv("TOKEN", Some("secret-value"))]);
        let mut all = Values::new();
        all.insert(
            "m1".into(),
            ServerValues {
                env: [("TOKEN".to_owned(), "secret-value".to_owned())].into(),
                headers: Default::default(),
            },
        );
        let shown = view(&server, Some(&all));
        assert_eq!(shown["has_value"]["TOKEN"], true);
        assert!(!shown.to_string().contains("secret-value"));
        assert_eq!(view(&server, None)["has_value"]["TOKEN"], Value::Null);
    }

    #[test]
    fn session_ids_are_checked_before_reading_a_record() {
        assert!(safe_session_id("host-1_a"));
        for bad in ["", "../x", "a/b", "a\\b", "a.b"] {
            assert!(!safe_session_id(bad), "{bad}");
        }
    }

    #[tokio::test]
    async fn chat_record_is_read_by_session() {
        let db = Arc::new(Mutex::new(
            Database::open(&tempfile::tempdir().expect("dir").path().join("s.db")).expect("db"),
        ));
        let reply = chat_command(&db, &json!({"session_id": "../etc"})).await;
        assert_eq!(reply["type"], "error");
        let reply = chat_command(&db, &json!({"session_id": "no-such-chat-xyz"})).await;
        assert_eq!(reply["type"], "chat_mcp_servers");
        assert_eq!(reply["record"], Value::Null);
    }
}

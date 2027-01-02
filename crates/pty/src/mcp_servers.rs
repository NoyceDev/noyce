//! MCP servers Noyce manages and adds to the agents it starts in a chat.
//!
//! The list (names, commands, addresses, scopes) is kept in Noyce's settings; environment and
//! header values are kept together in one entry of the system secret store ([`SECRET_NAME`]) and
//! are never sent back to the app or written to a log. At launch each agent gets the enabled
//! servers in scope through the same per-launch route as Noyce's own tools:
//!
//! - Claude Code: entries in the `--mcp-config` file Noyce writes for the launch. Values are
//!   written as `${NOYCE_MCP_...}` references and given to the agent in its environment, so the
//!   file holds no secret.
//! - Codex: `-c mcp_servers.<name>.*` overrides; header values travel in the environment
//!   (`env_http_headers`).
//! - Antigravity: the `mcpServers` of the ACP `session/new` request, so only chats in protocol
//!   mode ("Phone and console approvals"). A terminal Antigravity reads only its own MCP list and
//!   has no per-launch option, so nothing is attached there and the chat says so.
//!
//! The agents' own settings files are only ever read: to import servers, and to avoid a name
//! that the agent already uses.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};

pub mod handshake;
pub mod import;

/// Settings key (desktop preferences) that holds the server list.
pub const PREF_KEY: &str = "mcp_servers";
/// Secret store entry that holds every server's environment and header values.
pub const SECRET_NAME: &str = "mcp_server_values";

/// Agents Noyce can add servers to, as stored ids.
pub const AGENTS: [&str; 3] = ["claude-code", "codex", "antigravity"];

/// How a server is reached.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Transport {
    /// A program the agent starts, talking over stdin and stdout.
    Stdio {
        /// Program to run.
        command: String,
        /// Arguments, one per item.
        #[serde(default)]
        args: Vec<String>,
        /// Names of the environment variables it gets (values are secrets).
        #[serde(default)]
        env_keys: Vec<String>,
    },
    /// A streamable HTTP endpoint.
    Http {
        /// Address.
        url: String,
        /// Names of the headers sent (values are secrets).
        #[serde(default)]
        header_keys: Vec<String>,
    },
    /// A legacy HTTP + server-sent events endpoint.
    Sse {
        /// Address of the event stream.
        url: String,
        /// Names of the headers sent (values are secrets).
        #[serde(default)]
        header_keys: Vec<String>,
    },
}

impl Transport {
    /// `stdio`, `http` or `sse`.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Stdio { .. } => "stdio",
            Self::Http { .. } => "http",
            Self::Sse { .. } => "sse",
        }
    }

    /// Environment variable names (stdio) or header names (HTTP and SSE).
    #[must_use]
    pub fn secret_keys(&self) -> &[String] {
        match self {
            Self::Stdio { env_keys, .. } => env_keys,
            Self::Http { header_keys, .. } | Self::Sse { header_keys, .. } => header_keys,
        }
    }

    /// Whether two transports reach the same server (secrets aside).
    #[must_use]
    pub fn same_target(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::Stdio { command, args, .. },
                Self::Stdio {
                    command: c2,
                    args: a2,
                    ..
                },
            ) => command == c2 && args == a2,
            (Self::Http { url, .. }, Self::Http { url: u2, .. })
            | (Self::Sse { url, .. }, Self::Sse { url: u2, .. }) => {
                url.trim_end_matches('/') == u2.trim_end_matches('/')
            }
            _ => false,
        }
    }
}

/// One server Noyce manages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpServer {
    /// Stable id (`m` and hex digits).
    pub id: String,
    /// Name agents see; tools show up as `mcp__<name>__<tool>` in Claude Code.
    pub name: String,
    /// Whether it is added to new launches.
    #[serde(default = "yes")]
    pub enabled: bool,
    /// How it is reached.
    pub transport: Transport,
    /// Agents (stored ids) that get it; `None` means every agent Noyce can add it to.
    #[serde(default)]
    pub agents: Option<Vec<String>>,
    /// Project folders it is added in (a chat in the folder or below it, worktrees included);
    /// `None` means every folder.
    #[serde(default)]
    pub projects: Option<Vec<String>>,
    /// Where it was imported from, in plain words, when it was imported.
    #[serde(default)]
    pub imported_from: Option<String>,
}

fn yes() -> bool {
    true
}

/// Environment and header values of one server.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerValues {
    /// Environment variable values by name.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// Header values by name.
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
}

impl ServerValues {
    /// The values for `transport`'s keys (environment for stdio, headers otherwise).
    #[must_use]
    pub fn for_transport(&self, transport: &Transport) -> &BTreeMap<String, String> {
        match transport {
            Transport::Stdio { .. } => &self.env,
            _ => &self.headers,
        }
    }
}

/// Every server's values, by server id. This is what the secret store entry holds.
pub type Values = BTreeMap<String, ServerValues>;

/// A new server id.
#[must_use]
pub fn new_id() -> String {
    let mut bytes = [0u8; 6];
    if getrandom::fill(&mut bytes).is_err() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        bytes.copy_from_slice(&nanos.to_le_bytes()[..6]);
    }
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!("m{hex}")
}

/// Plain name of a stored agent id.
#[must_use]
pub fn agent_label(agent: &str) -> &str {
    match noyce_core::canonical_agent(agent) {
        "claude-code" => "Claude Code",
        "codex" => "Codex",
        "antigravity" => "Antigravity",
        "opencode" => "OpenCode",
        other => other,
    }
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn valid_env_key(key: &str) -> bool {
    let mut bytes = key.bytes();
    bytes
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
        && key.len() <= 128
}

fn valid_header_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 128
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

fn valid_url(url: &str) -> bool {
    reqwest::Url::parse(url)
        .is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some())
}

/// Checks a server before it is saved, against the other saved servers. The message says what
/// to change.
///
/// # Errors
/// A plain description of the first problem found.
pub fn validate(server: &McpServer, others: &[McpServer]) -> Result<(), String> {
    let name = server.name.trim();
    if name.is_empty() {
        return Err("Enter a name for the server.".into());
    }
    if !valid_name(name) {
        return Err(format!(
            "The name \"{name}\" can't be used. Use letters, numbers, - or _ only (up to 64), because agents use it in tool names."
        ));
    }
    if name.eq_ignore_ascii_case(noyce_core::integration::MCP_KEY)
        || name.eq_ignore_ascii_case(noyce_core::integration::LEGACY_MCP_KEY)
    {
        return Err(format!(
            "The name \"{name}\" is kept for Noyce's own tools. Choose another name."
        ));
    }
    if others
        .iter()
        .any(|other| other.id != server.id && other.name.eq_ignore_ascii_case(name))
    {
        return Err(format!(
            "Another server is already called \"{name}\". Choose a different name."
        ));
    }
    match &server.transport {
        Transport::Stdio {
            command,
            args,
            env_keys,
        } => {
            if command.trim().is_empty() {
                return Err("Enter the command that starts the server, such as npx.".into());
            }
            if command.contains('\0') || args.iter().any(|arg| arg.contains('\0')) {
                return Err(
                    "The command or its arguments contain a character that can't be used.".into(),
                );
            }
            if let Some(bad) = env_keys.iter().find(|key| !valid_env_key(key)) {
                return Err(format!(
                    "\"{bad}\" is not a valid environment variable name. Use letters, numbers and _, not starting with a number."
                ));
            }
            if let Some(dup) = duplicate(env_keys) {
                return Err(format!("The variable {dup} is listed twice."));
            }
        }
        Transport::Http { url, header_keys } | Transport::Sse { url, header_keys } => {
            if !valid_url(url.trim()) {
                return Err(
                    "Enter the server's full address, starting with http:// or https://.".into(),
                );
            }
            if let Some(bad) = header_keys.iter().find(|key| !valid_header_key(key)) {
                return Err(format!(
                    "\"{bad}\" is not a valid header name. Use letters, numbers and -, such as Authorization."
                ));
            }
            if let Some(dup) = duplicate(header_keys) {
                return Err(format!("The header {dup} is listed twice."));
            }
        }
    }
    if let Some(agents) = &server.agents {
        if agents.is_empty() {
            return Err("Choose at least one agent, or choose All agents.".into());
        }
        if let Some(bad) = agents.iter().find(|a| !AGENTS.contains(&a.as_str())) {
            return Err(format!("Noyce can't add servers to the agent \"{bad}\"."));
        }
    }
    if let Some(projects) = &server.projects {
        if projects.is_empty() {
            return Err("Add at least one project folder, or choose All projects.".into());
        }
        if let Some(bad) = projects.iter().find(|p| !looks_absolute(p)) {
            return Err(format!(
                "\"{bad}\" is not a full folder path. Use the whole path, such as C:\\code\\app or /home/me/app."
            ));
        }
    }
    Ok(())
}

fn duplicate(keys: &[String]) -> Option<&str> {
    keys.iter()
        .enumerate()
        .find(|(i, key)| keys[..*i].iter().any(|k| k.eq_ignore_ascii_case(key)))
        .map(|(_, key)| key.as_str())
}

fn looks_absolute(path: &str) -> bool {
    let bytes = path.as_bytes();
    path.starts_with('/')
        || path.starts_with("\\\\")
        || (bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && matches!(bytes[2], b'\\' | b'/'))
}

// ---------------------------------------------------------------------------------------------
// Scope
// ---------------------------------------------------------------------------------------------

/// A path in one comparable form: forward slashes, no trailing slash, and lower case when it
/// is a Windows path (drive letter or UNC), whose file system ignores case.
fn comparable(path: &str) -> String {
    let windows = path.contains('\\') || path.as_bytes().get(1) == Some(&b':');
    let mut text = path.replace('\\', "/");
    while text.len() > 1 && text.ends_with('/') {
        text.pop();
    }
    if windows { text.to_lowercase() } else { text }
}

/// Whether `path` is `folder` or inside it.
#[must_use]
pub fn path_within(path: &str, folder: &str) -> bool {
    let (path, folder) = (comparable(path), comparable(folder));
    path == folder
        || path
            .strip_prefix(&folder)
            .is_some_and(|rest| rest.starts_with('/') || folder.ends_with('/'))
}

/// The main checkout of a git worktree at `repo`, read from its `.git` file
/// (`gitdir: <main>/.git/worktrees/<name>`), so a worktree chat counts as its project.
#[must_use]
pub fn main_checkout(repo: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(repo.join(".git")).ok()?;
    let gitdir = text
        .lines()
        .find_map(|line| line.strip_prefix("gitdir:"))?
        .trim();
    let normalized = gitdir.replace('\\', "/");
    let cut = normalized.find("/.git/worktrees/")?;
    let main = PathBuf::from(&gitdir[..cut]);
    Some(if main.is_absolute() {
        main
    } else {
        repo.join(main)
    })
}

/// The folders a launch in `repo` counts as: the folder itself and, for a worktree, its main
/// checkout.
#[must_use]
pub fn launch_folders(repo: &Path) -> Vec<String> {
    let mut folders = vec![repo.to_string_lossy().into_owned()];
    if let Some(main) = main_checkout(repo) {
        folders.push(main.to_string_lossy().into_owned());
    }
    folders
}

/// Whether `server` is added to a launch of `agent` (any slug) working in one of `folders`.
#[must_use]
pub fn in_scope(server: &McpServer, agent: &str, folders: &[String]) -> bool {
    let agent = noyce_core::canonical_agent(agent);
    server.enabled
        && server
            .agents
            .as_ref()
            .is_none_or(|agents| agents.iter().any(|a| a == agent))
        && server.projects.as_ref().is_none_or(|projects| {
            projects
                .iter()
                .any(|project| folders.iter().any(|folder| path_within(folder, project)))
        })
}

// ---------------------------------------------------------------------------------------------
// Launch plan
// ---------------------------------------------------------------------------------------------

/// How an agent takes servers for one launch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    /// Claude Code `--mcp-config` file.
    Claude,
    /// Codex `-c` overrides.
    Codex,
    /// ACP `session/new` (Antigravity in protocol mode, and every agent that speaks ACP).
    Acp,
    /// Antigravity in a terminal: Noyce's own entries in Antigravity's MCP list, which it reads
    /// when it starts (it has no per-launch option and does not expand `${VAR}` references).
    AgyFile,
    /// The agent has no per-launch option here; the text says why.
    None(&'static str),
}

/// Antigravity in a terminal: why nothing is attached.
pub const AGY_TERMINAL_VALUES: &str = "Antigravity in a terminal reads servers from its own MCP list file, where Noyce won't write saved values. Turn on Phone and console approvals for Antigravity (noyce protocol-approvals enable antigravity) to get it in those chats, or add it yourself with agy mcp add.";

/// The note on a server written to Antigravity's own list.
pub const AGY_FILE_NOTE: &str = "Written to Antigravity's own MCP list, which Antigravity reads when it starts. Noyce updates its entries there at each Antigravity launch.";

/// Key that marks an entry in Antigravity's MCP list as written by Noyce.
pub const AGY_OWNED_KEY: &str = "noyceManaged";

/// Why other agents get nothing.
pub const OTHER_AGENTS: &str = "Noyce can't add MCP servers to this agent. It adds them to Claude Code, Codex and Antigravity chats and to agents that speak ACP; add servers to other agents in their own settings.";

/// The route for `agent` launched in a terminal (`protocol` false) or in protocol mode.
#[must_use]
pub fn route(agent: &str, protocol: bool) -> Route {
    match noyce_core::canonical_agent(agent) {
        "claude-code" => Route::Claude,
        "codex" => Route::Codex,
        "acp" => Route::Acp,
        "antigravity" if protocol => Route::Acp,
        "antigravity" => Route::AgyFile,
        _ => Route::None(OTHER_AGENTS),
    }
}

/// A server added to a launch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attached {
    /// Its name in Noyce.
    pub name: String,
    /// The name the agent sees (differs when the agent already uses the name).
    pub attached_as: String,
    /// `stdio`, `http` or `sse`.
    pub transport: String,
    /// Plain note, such as why it was renamed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// A server in scope that was not added, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Skipped {
    /// Its name in Noyce.
    pub name: String,
    /// Why, in plain words.
    pub reason: String,
}

/// What one launch gets.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Plan {
    /// Entries for the Claude Code `--mcp-config` file.
    pub claude: Map<String, Value>,
    /// Codex `-c` overrides.
    pub codex_args: Vec<String>,
    /// ACP `session/new` `mcpServers` items.
    pub acp: Vec<Value>,
    /// Entries for Antigravity's own MCP list (terminal launches).
    pub agy_file: Map<String, Value>,
    /// Environment the agent process needs (values referenced by the entries above).
    pub env: Vec<(String, String)>,
    /// Servers added.
    pub attached: Vec<Attached>,
    /// Servers in scope that were not added.
    pub skipped: Vec<Skipped>,
}

/// The environment variable that carries one value to the agent.
fn value_var(server_id: &str, slot: &str) -> String {
    let id: String = server_id
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_uppercase();
    let slot: String = slot
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect();
    format!("NOYCE_MCP_{id}_{slot}")
}

fn toml_string(value: &str) -> String {
    // A JSON string is a valid TOML basic string.
    serde_json::to_string(value).unwrap_or_else(|_| "\"\"".to_owned())
}

/// A name for `name` that `taken` does not use: `name-noyce`, then `name-noyce-2`, ...
fn free_name(name: &str, taken: &dyn Fn(&str) -> bool) -> String {
    let base = format!("{name}-noyce");
    if !taken(&base) {
        return base;
    }
    (2..)
        .map(|n| format!("{base}-{n}"))
        .find(|candidate| !taken(candidate))
        .unwrap_or(base)
}

/// Builds what one launch gets. `servers` are every managed server, `values` their secrets,
/// `folders` the launch folders ([`launch_folders`]) and `own` the servers the agent already
/// has in its own settings for this folder (name and transport), which keep their names: a
/// managed server with the same target is not added twice, and one with a different target is
/// added under a free name.
#[must_use]
pub fn plan(
    servers: &[McpServer],
    values: &Values,
    agent: &str,
    protocol: bool,
    folders: &[String],
    own: &[(String, Transport)],
) -> Plan {
    let mut plan = Plan::default();
    let route = route(agent, protocol);
    let label = agent_label(agent);
    let mut used: Vec<String> = vec![
        noyce_core::integration::MCP_KEY.to_owned(),
        noyce_core::integration::LEGACY_MCP_KEY.to_owned(),
    ];
    used.extend(own.iter().map(|(name, _)| name.clone()));
    for server in servers.iter().filter(|s| in_scope(s, agent, folders)) {
        if let Route::None(why) = route {
            plan.skipped.push(Skipped {
                name: server.name.clone(),
                reason: why.to_owned(),
            });
            continue;
        }
        if let Some((_, _)) = own.iter().find(|(name, t)| {
            name.eq_ignore_ascii_case(&server.name) && t.same_target(&server.transport)
        }) {
            plan.skipped.push(Skipped {
                name: server.name.clone(),
                reason: format!(
                    "{label} already has this server in its own settings, so it gets it from there."
                ),
            });
            continue;
        }
        let unsupported = match (route, &server.transport) {
            (Route::Codex, Transport::Sse { .. }) => Some(
                "Codex connects only to streamable HTTP servers, not SSE. Use the server's HTTP address if it has one.",
            ),
            (Route::AgyFile, Transport::Sse { .. }) => Some(
                "Antigravity takes command (stdio) and HTTP servers from Noyce, not SSE. Use the server's HTTP address if it has one.",
            ),
            (Route::AgyFile, t) if !t.secret_keys().is_empty() => Some(AGY_TERMINAL_VALUES),
            (Route::Acp, Transport::Http { .. } | Transport::Sse { .. }) => Some(
                "Antigravity takes only command (stdio) servers from Noyce. Add this one with agy mcp add.",
            ),
            _ => None,
        };
        if let Some(why) = unsupported {
            plan.skipped.push(Skipped {
                name: server.name.clone(),
                reason: why.to_owned(),
            });
            continue;
        }
        let server_values = values.get(&server.id);
        let empty = BTreeMap::new();
        let given = server_values.map_or(&empty, |v| v.for_transport(&server.transport));
        let missing: Vec<&String> = server
            .transport
            .secret_keys()
            .iter()
            .filter(|key| !given.contains_key(*key))
            .collect();
        if !missing.is_empty() {
            plan.skipped.push(Skipped {
                name: server.name.clone(),
                reason: format!(
                    "Its saved value for {} could not be read. Open Settings > MCP servers, enter the value again and save.",
                    missing
                        .iter()
                        .map(|k| k.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            });
            continue;
        }
        let is_used = |candidate: &str| used.iter().any(|u| u.eq_ignore_ascii_case(candidate));
        let (attached_as, mut note) = if is_used(&server.name) {
            let free = free_name(&server.name, &is_used);
            let note = format!(
                "Added as {free}, because {label} already has a different server named {}.",
                server.name
            );
            (free, Some(note))
        } else {
            (server.name.clone(), None)
        };
        if route == Route::AgyFile {
            note = Some(note.map_or_else(
                || AGY_FILE_NOTE.to_owned(),
                |n| format!("{n} {AGY_FILE_NOTE}"),
            ));
        }
        used.push(attached_as.clone());
        add_entry(&mut plan, route, server, given, &attached_as);
        plan.attached.push(Attached {
            name: server.name.clone(),
            attached_as,
            transport: server.transport.kind().to_owned(),
            note,
        });
    }
    plan
}

fn add_entry(
    plan: &mut Plan,
    route: Route,
    server: &McpServer,
    given: &BTreeMap<String, String>,
    name: &str,
) {
    let keys = server.transport.secret_keys();
    let vars: Vec<(String, String, String)> = keys
        .iter()
        .enumerate()
        .filter_map(|(index, key)| {
            let slot = match server.transport {
                Transport::Stdio { .. } => key.clone(),
                _ => format!("H{index}"),
            };
            given
                .get(key)
                .map(|value| (key.clone(), value_var(&server.id, &slot), value.clone()))
        })
        .collect();
    match (route, &server.transport) {
        (Route::Claude, transport) => {
            let refs: Map<String, Value> = vars
                .iter()
                .map(|(key, var, _)| (key.clone(), json!(format!("${{{var}}}"))))
                .collect();
            let entry = match transport {
                Transport::Stdio { command, args, .. } => {
                    json!({"type": "stdio", "command": command, "args": args, "env": refs})
                }
                Transport::Http { url, .. } => json!({"type": "http", "url": url, "headers": refs}),
                Transport::Sse { url, .. } => json!({"type": "sse", "url": url, "headers": refs}),
            };
            plan.claude.insert(name.to_owned(), entry);
            plan.env
                .extend(vars.into_iter().map(|(_, var, value)| (var, value)));
        }
        (Route::Codex, Transport::Stdio { command, args, .. }) => {
            let key = |field: &str| format!("mcp_servers.{name}.{field}");
            let args = format!(
                "[{}]",
                args.iter()
                    .map(|a| toml_string(a))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            plan.codex_args.extend([
                "-c".to_owned(),
                format!("{}={}", key("command"), toml_string(command)),
                "-c".to_owned(),
                format!("{}={args}", key("args")),
            ]);
            if !vars.is_empty() {
                // Codex has no way to rename a variable it forwards, so values go inline.
                let env = vars
                    .iter()
                    .map(|(k, _, value)| format!("{k}={}", toml_string(value)))
                    .collect::<Vec<_>>()
                    .join(", ");
                plan.codex_args
                    .extend(["-c".to_owned(), format!("{}={{{env}}}", key("env"))]);
            }
        }
        (Route::Codex, Transport::Http { url, .. }) => {
            let key = |field: &str| format!("mcp_servers.{name}.{field}");
            plan.codex_args.extend([
                "-c".to_owned(),
                format!("{}={}", key("url"), toml_string(url)),
            ]);
            if !vars.is_empty() {
                let headers = vars
                    .iter()
                    .map(|(k, var, _)| format!("{}={}", toml_string(k), toml_string(var)))
                    .collect::<Vec<_>>()
                    .join(", ");
                plan.codex_args.extend([
                    "-c".to_owned(),
                    format!("{}={{{headers}}}", key("env_http_headers")),
                ]);
                plan.env
                    .extend(vars.into_iter().map(|(_, var, value)| (var, value)));
            }
        }
        (Route::AgyFile, Transport::Stdio { command, args, .. }) => {
            plan.agy_file.insert(
                name.to_owned(),
                json!({"command": command, "args": args, AGY_OWNED_KEY: true}),
            );
        }
        (Route::AgyFile, Transport::Http { url, .. }) => {
            plan.agy_file.insert(
                name.to_owned(),
                json!({"serverUrl": url, AGY_OWNED_KEY: true}),
            );
        }
        (Route::Acp, Transport::Stdio { command, args, .. }) => {
            let env: Vec<Value> = vars
                .iter()
                .map(|(k, _, value)| json!({"name": k, "value": value}))
                .collect();
            plan.acp
                .push(json!({"name": name, "command": command, "args": args, "env": env}));
        }
        _ => {}
    }
}

// ---------------------------------------------------------------------------------------------
// This process's launches
// ---------------------------------------------------------------------------------------------

struct State {
    profile_id: String,
    servers: Option<Vec<McpServer>>,
    values: Option<Values>,
    acp: Vec<Value>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            profile_id: noyce_core::profiles::DEFAULT_PROFILE_ID.to_owned(),
            servers: None,
            values: None,
            acp: Vec::new(),
        }
    }
}

fn state() -> &'static Mutex<State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(State::default()))
}

/// Records the saved servers for launches from this process under the default profile.
#[cfg_attr(not(test), allow(dead_code))]
pub fn set_configured(servers: Vec<McpServer>) {
    set_configured_for_profile(noyce_core::profiles::DEFAULT_PROFILE_ID.to_owned(), servers);
}

/// Records the saved servers and active profile id for launches from this process.
pub fn set_configured_for_profile(profile_id: String, servers: Vec<McpServer>) {
    let mut guard = state().lock().unwrap_or_else(PoisonError::into_inner);
    guard.profile_id = if profile_id.trim().is_empty() {
        noyce_core::profiles::DEFAULT_PROFILE_ID.to_owned()
    } else {
        profile_id
    };
    guard.servers = Some(servers);
    guard.values = None;
}

/// Reads the values from the secret store once per process, only when a server needs them.
fn values_for(servers: &[&McpServer]) -> Values {
    if servers.iter().all(|s| s.transport.secret_keys().is_empty()) {
        return Values::new();
    }
    let mut guard = state().lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(values) = &guard.values {
        return values.clone();
    }
    let pid = if guard.profile_id.trim().is_empty() {
        noyce_core::profiles::DEFAULT_PROFILE_ID.to_owned()
    } else {
        guard.profile_id.clone()
    };
    let scoped = noyce_core::profiles::secret_key(&pid, SECRET_NAME);
    let loaded = match noyce_platform::secrets::load_secret(&scoped) {
        Ok(Some(text)) => Ok(Some(text)),
        Ok(None) if pid == noyce_core::profiles::DEFAULT_PROFILE_ID => {
            noyce_platform::secrets::load_secret(SECRET_NAME)
        }
        other => other,
    };
    let values = match loaded {
        Ok(Some(text)) => serde_json::from_str(&text).unwrap_or_else(|_| {
            tracing::warn!("MCP server values could not be read: the stored entry is damaged");
            Values::new()
        }),
        Ok(None) => Values::new(),
        Err(_) => {
            tracing::warn!("MCP server values could not be read from the system secret store");
            Values::new()
        }
    };
    guard.values = Some(values.clone());
    values
}

/// The plan for a launch of `agent` in `repo` from this process, with the agent's own servers
/// read from its settings for name clashes. `None` when the list was never set.
#[must_use]
pub fn current_plan(agent: &str, repo: &Path, protocol: bool) -> Option<Plan> {
    let servers = state()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .servers
        .clone()?;
    let folders = launch_folders(repo);
    let in_scope_list: Vec<&McpServer> = servers
        .iter()
        .filter(|s| in_scope(s, agent, &folders))
        .collect();
    if in_scope_list.is_empty() {
        return Some(Plan::default());
    }
    let values = values_for(&in_scope_list);
    // A WSL agent reads the distro's settings, which are not read here.
    let own = if crate::wsl::target(repo).is_some() {
        Vec::new()
    } else {
        import::own_servers(agent, repo, &noyce_platform::user_home_dir())
    };
    Some(plan(&servers, &values, agent, protocol, &folders, &own))
}

/// Replaces Noyce's own entries (marked [`AGY_OWNED_KEY`]) in the text of Antigravity's MCP
/// list with `entries`. The person's entries and other keys are kept. `Ok(None)` when nothing
/// changes; an empty file counts as no servers.
///
/// # Errors
/// When the text is not a JSON object with an object `mcpServers`, so it is left alone.
pub fn edit_agy_list(
    text: &str,
    entries: &Map<String, Value>,
) -> Result<Option<String>, &'static str> {
    let mut root: Value = if text.trim().is_empty() {
        json!({})
    } else {
        serde_json::from_str(text).map_err(|_| "it is not valid JSON")?
    };
    let root_map = root.as_object_mut().ok_or("it is not a JSON object")?;
    let servers = root_map
        .entry("mcpServers")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or("its mcpServers is not an object")?;
    let before = servers.clone();
    servers.retain(|_, entry| entry.get(AGY_OWNED_KEY) != Some(&Value::Bool(true)));
    for (name, entry) in entries {
        if !servers.contains_key(name) {
            servers.insert(name.clone(), entry.clone());
        }
    }
    if *servers == before {
        return Ok(None);
    }
    serde_json::to_string_pretty(&root)
        .map(Some)
        .map_err(|_| "it could not be written back")
}

/// Records the ACP servers the next `session/new` from this process sends.
pub fn set_acp_servers(servers: Vec<Value>) {
    state().lock().unwrap_or_else(PoisonError::into_inner).acp = servers;
}

/// The ACP `mcpServers` for `session/new`.
#[must_use]
pub fn acp_servers() -> Value {
    Value::Array(
        state()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .acp
            .clone(),
    )
}

/// What a chat's launch got, kept beside its Claude config in Noyce's data folder. Holds names
/// only, never values.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// Stored agent id.
    pub agent: String,
    /// When the launch happened (RFC 3339).
    pub launched_at: String,
    /// Whether Noyce's own tools (`noyce`) were added.
    pub noyce_tools: bool,
    /// The name the agent knows them by in this launch, when it is not `noyce`
    /// ([`crate::agent_tools::LAUNCH_KEY`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub noyce_name: Option<String>,
    /// Servers added.
    pub attached: Vec<Attached>,
    /// Servers in scope that were not added.
    pub skipped: Vec<Skipped>,
}

/// Where the record for `session_id` lives under Noyce's data folder `home`.
#[must_use]
pub fn record_path(home: &Path, session_id: &str) -> PathBuf {
    home.join("agent-tools")
        .join(format!("{session_id}.servers.json"))
}

/// Writes the launch record for `session_id`. Best effort.
pub fn write_record(session_id: &str, record: &Record) {
    let path = record_path(&noyce_platform::noyce_home(), session_id);
    let written = path
        .parent()
        .is_some_and(|dir| std::fs::create_dir_all(dir).is_ok())
        && serde_json::to_vec(record)
            .ok()
            .is_some_and(|bytes| noyce_platform::write_private_file(&path, &bytes).is_ok());
    if !written {
        tracing::warn!("The chat's MCP server list could not be recorded");
    }
}

/// Reads the launch record for `session_id` from Noyce's data folder `home`.
#[must_use]
pub fn read_record(home: &Path, session_id: &str) -> Option<Record> {
    let bytes = std::fs::read(record_path(home, session_id)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// A record for a launch of `agent` that got `plan`.
#[must_use]
pub fn record_for(agent: &str, plan: &Plan, noyce_tools: bool) -> Record {
    Record {
        agent: noyce_core::canonical_agent(agent).to_owned(),
        launched_at: chrono::Utc::now().to_rfc3339(),
        noyce_tools,
        noyce_name: None,
        attached: plan.attached.clone(),
        skipped: plan.skipped.clone(),
    }
}

impl Record {
    /// The name the agent knows Noyce's tools by, when the launch has them.
    #[must_use]
    pub fn tools_name(&self) -> Option<&str> {
        self.noyce_tools.then(|| {
            self.noyce_name
                .as_deref()
                .unwrap_or(noyce_core::integration::MCP_KEY)
        })
    }
}

/// Replaces every saved value found in `text` with `[hidden]`, then hides anything else that
/// looks like a credential.
#[must_use]
pub fn redact(text: &str, secrets: &[&str]) -> String {
    let mut out = text.to_owned();
    for secret in secrets.iter().filter(|s| s.len() >= 3) {
        out = out.replace(*secret, "[hidden]");
    }
    noyce_core::redact::redact_chat_content(&out)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod e2e;

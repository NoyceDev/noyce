//! Reads MCP servers already set up in each agent's own settings. Files are only read, never
//! changed.

use super::{McpServer, ServerValues, Transport};
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// A server found in an agent's settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Found {
    /// Stable key for this entry: agent, file, project and name.
    pub key: String,
    /// Stored agent id whose settings hold it.
    pub agent: String,
    /// Where it comes from, in plain words.
    pub origin: String,
    /// The settings file.
    pub path: String,
    /// The project folder it is limited to, for per-project entries.
    pub project: Option<String>,
    /// Its name there.
    pub name: String,
    /// How it is reached (key names only).
    pub transport: Transport,
    /// Whether the agent has it turned off.
    pub disabled: bool,
    /// Whether it is Noyce's own server.
    pub noyce: bool,
    /// Things Noyce can't copy, in plain words.
    pub notes: Vec<String>,
    /// Its values. Never sent to the app.
    #[serde(skip)]
    pub values: ServerValues,
}

/// A settings file that could not be read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Problem {
    /// Stored agent id.
    pub agent: String,
    /// The file.
    pub path: String,
    /// What is wrong and what to do, in plain words.
    pub message: String,
}

/// Everything found.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Scan {
    /// Servers found.
    pub servers: Vec<Found>,
    /// Files that could not be read.
    pub problems: Vec<Problem>,
}

struct Ctx<'a> {
    agent: &'a str,
    path: &'a str,
    origin: String,
    project: Option<String>,
}

impl Ctx<'_> {
    fn found(
        &self,
        name: &str,
        transport: Transport,
        values: ServerValues,
        disabled: bool,
        mut notes: Vec<String>,
    ) -> Found {
        let noyce = is_noyce(&transport);
        if values
            .env
            .values()
            .chain(values.headers.values())
            .any(|value| value.contains("${") || value.starts_with('$'))
        {
            notes.push("Some values point to environment variables (such as ${TOKEN}). Noyce copies them as written, so enter the real values after importing.".to_owned());
        }
        Found {
            key: format!(
                "{}|{}|{}|{}",
                self.agent,
                self.path,
                self.project.as_deref().unwrap_or(""),
                name
            ),
            agent: self.agent.to_owned(),
            origin: self.origin.clone(),
            path: self.path.to_owned(),
            project: self.project.clone(),
            name: name.to_owned(),
            transport,
            disabled,
            noyce,
            notes,
            values,
        }
    }
}

/// Noyce's own `mcp-server` entry (written by `noyce integrate --mcp` or the tools setting),
/// whatever it is called.
fn is_noyce(transport: &Transport) -> bool {
    match transport {
        Transport::Stdio { command, args, .. } => {
            noyce_core::integration::own_program_name(command).is_some()
                && args.first().is_some_and(|a| a == "mcp-server")
        }
        _ => false,
    }
}

fn string_map(value: Option<&Value>) -> BTreeMap<String, String> {
    value
        .and_then(Value::as_object)
        .map(|map| {
            map.iter()
                .filter_map(|(k, v)| {
                    let text = match v {
                        Value::String(s) => s.clone(),
                        Value::Number(_) | Value::Bool(_) => v.to_string(),
                        _ => return None,
                    };
                    Some((k.clone(), text))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn string_list(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|v| match v {
                    Value::String(s) => Some(s.clone()),
                    Value::Number(_) | Value::Bool(_) => Some(v.to_string()),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default()
}

fn stdio(
    command: &str,
    args: Vec<String>,
    env: BTreeMap<String, String>,
) -> (Transport, ServerValues) {
    (
        Transport::Stdio {
            command: command.to_owned(),
            args,
            env_keys: env.keys().cloned().collect(),
        },
        ServerValues {
            env,
            headers: BTreeMap::new(),
        },
    )
}

fn remote(url: &str, sse: bool, headers: BTreeMap<String, String>) -> (Transport, ServerValues) {
    let header_keys = headers.keys().cloned().collect();
    let transport = if sse {
        Transport::Sse {
            url: url.to_owned(),
            header_keys,
        }
    } else {
        Transport::Http {
            url: url.to_owned(),
            header_keys,
        }
    };
    (
        transport,
        ServerValues {
            env: BTreeMap::new(),
            headers,
        },
    )
}

fn json_problem(agent: &str, path: &str, error: &serde_json::Error) -> Problem {
    Problem {
        agent: agent.to_owned(),
        path: path.to_owned(),
        message: format!(
            "This file is not valid JSON (line {}, column {}), so its servers can't be listed. Fix the file in a text editor; Noyce never changes it.",
            error.line(),
            error.column()
        ),
    }
}

fn shape_problem(agent: &str, path: &str, what: &str) -> Problem {
    Problem {
        agent: agent.to_owned(),
        path: path.to_owned(),
        message: format!("{what} Fix the file in a text editor; Noyce never changes it."),
    }
}

/// One `mcpServers` object in the Claude Code / `.mcp.json` shape.
fn claude_servers(map: &serde_json::Map<String, Value>, ctx: &Ctx<'_>, scan: &mut Scan) {
    for (name, entry) in map {
        let Some(entry) = entry.as_object() else {
            continue;
        };
        let kind = entry.get("type").and_then(Value::as_str);
        let url = entry.get("url").and_then(Value::as_str);
        let command = entry.get("command").and_then(Value::as_str);
        let (transport, values) = match (kind, command, url) {
            (Some("sse"), _, Some(url)) => remote(url, true, string_map(entry.get("headers"))),
            (Some("http" | "streamable-http"), _, Some(url)) | (None, None, Some(url)) => {
                remote(url, false, string_map(entry.get("headers")))
            }
            (Some("stdio") | None, Some(command), _) => stdio(
                command,
                string_list(entry.get("args")),
                string_map(entry.get("env")),
            ),
            _ => continue,
        };
        let disabled = entry.get("disabled").and_then(Value::as_bool) == Some(true);
        scan.servers
            .push(ctx.found(name, transport, values, disabled, Vec::new()));
    }
}

/// Claude Code's user settings (`~/.claude.json`): global `mcpServers` and each project's.
pub fn parse_claude_user(text: &str, path: &str, scan: &mut Scan) {
    let agent = "claude-code";
    let root: Value = match serde_json::from_str(text) {
        Ok(root) => root,
        Err(error) => return scan.problems.push(json_problem(agent, path, &error)),
    };
    let Some(root) = root.as_object() else {
        return scan.problems.push(shape_problem(
            agent,
            path,
            "This file is not a JSON object.",
        ));
    };
    if let Some(servers) = root.get("mcpServers").and_then(Value::as_object) {
        let ctx = Ctx {
            agent,
            path,
            origin: "Claude Code, your user settings".into(),
            project: None,
        };
        claude_servers(servers, &ctx, scan);
    }
    if let Some(projects) = root.get("projects").and_then(Value::as_object) {
        for (project, settings) in projects {
            if let Some(servers) = settings.get("mcpServers").and_then(Value::as_object) {
                let ctx = Ctx {
                    agent,
                    path,
                    origin: format!("Claude Code, your settings for {project}"),
                    project: Some(project.clone()),
                };
                claude_servers(servers, &ctx, scan);
            }
        }
    }
}

/// A project's shared `.mcp.json` (Claude Code).
pub fn parse_mcp_json(text: &str, path: &str, project: &str, scan: &mut Scan) {
    let agent = "claude-code";
    let root: Value = match serde_json::from_str(text) {
        Ok(root) => root,
        Err(error) => return scan.problems.push(json_problem(agent, path, &error)),
    };
    match root.get("mcpServers") {
        Some(Value::Object(servers)) => {
            let ctx = Ctx {
                agent,
                path,
                origin: format!("Claude Code, the project file .mcp.json in {project}"),
                project: Some(project.to_owned()),
            };
            claude_servers(servers, &ctx, scan);
        }
        None => {}
        Some(_) => scan.problems.push(shape_problem(
            agent,
            path,
            "Its mcpServers is not an object.",
        )),
    }
}

/// Codex's `config.toml`: every `[mcp_servers.<name>]` table.
pub fn parse_codex(text: &str, path: &str, scan: &mut Scan) {
    let agent = "codex";
    let root: toml::Table = match text.parse() {
        Ok(root) => root,
        Err(error) => {
            let line = error
                .span()
                .map(|span| text[..span.start.min(text.len())].lines().count().max(1));
            return scan.problems.push(Problem {
                agent: agent.to_owned(),
                path: path.to_owned(),
                message: format!(
                    "This file is not valid TOML{}, so its servers can't be listed. Fix the file in a text editor; Noyce never changes it.",
                    line.map(|l| format!(" (near line {l})")).unwrap_or_default()
                ),
            });
        }
    };
    let Some(servers) = root.get("mcp_servers") else {
        return;
    };
    let Some(servers) = servers.as_table() else {
        return scan.problems.push(shape_problem(
            agent,
            path,
            "Its mcp_servers is not a table.",
        ));
    };
    let ctx = Ctx {
        agent,
        path,
        origin: "Codex, your config.toml".into(),
        project: None,
    };
    let as_json = |value: Option<&toml::Value>| -> Option<Value> {
        value.and_then(|v| serde_json::to_value(v).ok())
    };
    for (name, entry) in servers {
        let Some(entry) = entry.as_table() else {
            continue;
        };
        let mut notes = Vec::new();
        let (transport, values) = if let Some(command) =
            entry.get("command").and_then(toml::Value::as_str)
        {
            if let Some(vars) = entry.get("env_vars").and_then(toml::Value::as_array)
                && !vars.is_empty()
            {
                notes.push("It also takes variables from your environment (env_vars). Add their values after importing.".to_owned());
            }
            stdio(
                command,
                string_list(as_json(entry.get("args")).as_ref()),
                string_map(as_json(entry.get("env")).as_ref()),
            )
        } else if let Some(url) = entry.get("url").and_then(toml::Value::as_str) {
            if entry.get("bearer_token_env_var").is_some()
                || entry.get("env_http_headers").is_some()
            {
                notes.push("Some of its headers come from environment variables. Add those headers after importing.".to_owned());
            }
            remote(
                url,
                false,
                string_map(as_json(entry.get("http_headers")).as_ref()),
            )
        } else {
            continue;
        };
        let disabled = entry.get("enabled").and_then(toml::Value::as_bool) == Some(false);
        scan.servers
            .push(ctx.found(name, transport, values, disabled, notes));
    }
}

/// Gemini CLI `settings.json` or Antigravity's `mcp_config.json` (`mcpServers`, with `url` for
/// SSE, `httpUrl` or `serverUrl` for HTTP).
pub fn parse_gemini(text: &str, path: &str, origin: &str, scan: &mut Scan) {
    let agent = "antigravity";
    if text.trim().is_empty() {
        return;
    }
    let root: Value = match serde_json::from_str(text) {
        Ok(root) => root,
        Err(error) => return scan.problems.push(json_problem(agent, path, &error)),
    };
    let servers = match root.get("mcpServers") {
        Some(Value::Object(servers)) => servers,
        None => return,
        Some(_) => {
            return scan.problems.push(shape_problem(
                agent,
                path,
                "Its mcpServers is not an object.",
            ));
        }
    };
    let ctx = Ctx {
        agent,
        path,
        origin: origin.to_owned(),
        project: None,
    };
    for (name, entry) in servers {
        let Some(entry) = entry.as_object() else {
            continue;
        };
        let str_of = |key: &str| entry.get(key).and_then(Value::as_str);
        let (transport, values) = if let Some(command) = str_of("command") {
            stdio(
                command,
                string_list(entry.get("args")),
                string_map(entry.get("env")),
            )
        } else if let Some(url) = str_of("httpUrl").or_else(|| str_of("serverUrl")) {
            remote(url, false, string_map(entry.get("headers")))
        } else if let Some(url) = str_of("url") {
            remote(url, true, string_map(entry.get("headers")))
        } else {
            continue;
        };
        let disabled = entry.get("disabled").and_then(Value::as_bool) == Some(true);
        let mut found = ctx.found(name, transport, values, disabled, Vec::new());
        // An entry Noyce wrote for a terminal Antigravity chat is Noyce's, not the person's.
        found.noyce |= entry.get(super::AGY_OWNED_KEY).and_then(Value::as_bool) == Some(true);
        scan.servers.push(found);
    }
}

/// Removes `//` and `/* */` comments outside strings (OpenCode allows JSON with comments).
#[must_use]
pub fn strip_json_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut in_string = false;
    while let Some(c) = chars.next() {
        if in_string {
            out.push(c);
            if c == '\\' {
                if let Some(next) = chars.next() {
                    out.push(next);
                }
            } else if c == '"' {
                in_string = false;
            }
            continue;
        }
        match (c, chars.peek()) {
            ('"', _) => {
                in_string = true;
                out.push(c);
            }
            ('/', Some('/')) => {
                for skipped in chars.by_ref() {
                    if skipped == '\n' {
                        out.push('\n');
                        break;
                    }
                }
            }
            ('/', Some('*')) => {
                chars.next();
                let mut last = ' ';
                for skipped in chars.by_ref() {
                    if last == '*' && skipped == '/' {
                        break;
                    }
                    if skipped == '\n' {
                        out.push('\n');
                    }
                    last = skipped;
                }
            }
            _ => out.push(c),
        }
    }
    out
}

/// OpenCode's `opencode.json` (`mcp`, `local` with a command list or `remote` with a URL).
pub fn parse_opencode(text: &str, path: &str, project: Option<&str>, scan: &mut Scan) {
    let agent = "opencode";
    let root: Value = match serde_json::from_str(&strip_json_comments(text)) {
        Ok(root) => root,
        Err(error) => return scan.problems.push(json_problem(agent, path, &error)),
    };
    let servers = match root.get("mcp") {
        Some(Value::Object(servers)) => servers,
        None => return,
        Some(_) => {
            return scan
                .problems
                .push(shape_problem(agent, path, "Its mcp is not an object."));
        }
    };
    let ctx = Ctx {
        agent,
        path,
        origin: project.map_or_else(
            || "OpenCode, your user settings".to_owned(),
            |p| format!("OpenCode, the project file in {p}"),
        ),
        project: project.map(str::to_owned),
    };
    for (name, entry) in servers {
        let Some(entry) = entry.as_object() else {
            continue;
        };
        let (transport, values) = match entry.get("type").and_then(Value::as_str) {
            Some("local") => {
                let mut command = string_list(entry.get("command"));
                if command.is_empty() {
                    continue;
                }
                let program = command.remove(0);
                stdio(&program, command, string_map(entry.get("environment")))
            }
            Some("remote") => match entry.get("url").and_then(Value::as_str) {
                Some(url) => remote(url, false, string_map(entry.get("headers"))),
                None => continue,
            },
            _ => continue,
        };
        let disabled = entry.get("enabled").and_then(Value::as_bool) == Some(false);
        scan.servers
            .push(ctx.found(name, transport, values, disabled, Vec::new()));
    }
}

/// The settings files this computer's agents use, under the home folder `home`.
#[derive(Debug, Clone)]
pub struct Locations {
    /// Claude Code's `.claude.json`.
    pub claude_user: PathBuf,
    /// Codex's `config.toml`.
    pub codex: PathBuf,
    /// Gemini CLI's `settings.json`.
    pub gemini_settings: PathBuf,
    /// Antigravity's `mcp_config.json`.
    pub antigravity: PathBuf,
    /// OpenCode's user config (`opencode.json` or `.jsonc`).
    pub opencode: Vec<PathBuf>,
}

impl Locations {
    /// Locations for `home`, honouring `CLAUDE_CONFIG_DIR` and `CODEX_HOME`.
    #[must_use]
    pub fn for_home(home: &Path) -> Self {
        let env_dir = noyce_core::env::user_dir;
        let claude_dir = env_dir("CLAUDE_CONFIG_DIR");
        let codex_home = env_dir("CODEX_HOME").unwrap_or_else(|| home.join(".codex"));
        let opencode_dir = env_dir("XDG_CONFIG_HOME")
            .unwrap_or_else(|| home.join(".config"))
            .join("opencode");
        Self {
            claude_user: noyce_core::integration::claude_user_config_path(
                claude_dir.as_deref(),
                home,
            ),
            codex: codex_home.join("config.toml"),
            gemini_settings: home.join(".gemini").join("settings.json"),
            antigravity: crate::agent_tools::antigravity_config(home),
            opencode: vec![
                opencode_dir.join("opencode.json"),
                opencode_dir.join("opencode.jsonc"),
            ],
        }
    }
}

fn read(path: &Path, agent: &str, scan: &mut Scan) -> Option<String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Some(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => {
            scan.problems.push(Problem {
                agent: agent.to_owned(),
                path: path.to_string_lossy().into_owned(),
                message: format!(
                    "Noyce could not open this file ({}). Check that your account can read it.",
                    error.kind()
                ),
            });
            None
        }
    }
}

/// Reads every agent's settings in `locations`, plus the project files (`.mcp.json`,
/// `opencode.json`) of `projects`.
#[must_use]
pub fn scan(locations: &Locations, projects: &[String]) -> Scan {
    let mut scan = Scan::default();
    let path_text = |p: &Path| p.to_string_lossy().into_owned();
    if let Some(text) = read(&locations.claude_user, "claude-code", &mut scan) {
        parse_claude_user(&text, &path_text(&locations.claude_user), &mut scan);
    }
    if let Some(text) = read(&locations.codex, "codex", &mut scan) {
        parse_codex(&text, &path_text(&locations.codex), &mut scan);
    }
    if let Some(text) = read(&locations.gemini_settings, "antigravity", &mut scan) {
        parse_gemini(
            &text,
            &path_text(&locations.gemini_settings),
            "Gemini CLI settings (Antigravity reads its own list)",
            &mut scan,
        );
    }
    if let Some(text) = read(&locations.antigravity, "antigravity", &mut scan) {
        parse_gemini(
            &text,
            &path_text(&locations.antigravity),
            "Antigravity, its MCP list",
            &mut scan,
        );
    }
    for path in &locations.opencode {
        if let Some(text) = read(path, "opencode", &mut scan) {
            parse_opencode(&text, &path_text(path), None, &mut scan);
        }
    }
    let mut seen: Vec<String> = Vec::new();
    for project in projects {
        let key = super::comparable(project);
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        let dir = Path::new(project);
        // A project whose folder was deleted (or a stray path inside `.git`) has no settings to
        // read; skip it rather than report its missing files as unreadable.
        if !dir.is_dir() || dir.components().any(|part| part.as_os_str() == ".git") {
            continue;
        }
        let mcp = dir.join(".mcp.json");
        if let Some(text) = read(&mcp, "claude-code", &mut scan) {
            parse_mcp_json(&text, &path_text(&mcp), project, &mut scan);
        }
        for name in ["opencode.json", "opencode.jsonc"] {
            let file = dir.join(name);
            if let Some(text) = read(&file, "opencode", &mut scan) {
                parse_opencode(&text, &path_text(&file), Some(project), &mut scan);
            }
        }
    }
    scan
}

/// The servers `agent` already has for a launch in `repo` (names and transports), from its own
/// settings under `home`. Unreadable files count as none.
#[must_use]
pub fn own_servers(agent: &str, repo: &Path, home: &Path) -> Vec<(String, Transport)> {
    let locations = Locations::for_home(home);
    let mut scan = Scan::default();
    let folders = super::launch_folders(repo);
    match noyce_core::canonical_agent(agent) {
        "claude-code" => {
            if let Ok(text) = std::fs::read_to_string(&locations.claude_user) {
                parse_claude_user(&text, "", &mut scan);
            }
            for folder in &folders {
                if let Ok(text) = std::fs::read_to_string(Path::new(folder).join(".mcp.json")) {
                    parse_mcp_json(&text, "", folder, &mut scan);
                }
            }
            scan.servers.retain(|found| {
                found.project.as_ref().is_none_or(|project| {
                    folders
                        .iter()
                        .any(|folder| super::comparable(folder) == super::comparable(project))
                })
            });
        }
        "codex" => {
            if let Ok(text) = std::fs::read_to_string(&locations.codex) {
                parse_codex(&text, "", &mut scan);
            }
        }
        "antigravity" => {
            if let Ok(text) = std::fs::read_to_string(&locations.antigravity) {
                parse_gemini(&text, "", "", &mut scan);
            }
        }
        "opencode" => {
            let mut files = locations.opencode.clone();
            for folder in &folders {
                for name in ["opencode.json", "opencode.jsonc"] {
                    files.push(Path::new(folder).join(name));
                }
            }
            for text in files
                .iter()
                .filter_map(|it| std::fs::read_to_string(it).ok())
            {
                parse_opencode(&text, "", None, &mut scan);
            }
        }
        _ => {}
    }
    scan.servers
        .into_iter()
        .filter(|found| !found.noyce)
        .map(|found| (found.name, found.transport))
        .collect()
}

/// A managed server copied from `found`, named so it does not clash with `existing`, with
/// `id`. A per-project entry stays limited to its project; the rest apply everywhere.
#[must_use]
pub fn to_managed(found: &Found, existing: &[McpServer], id: String) -> McpServer {
    let base: String = found
        .name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .take(56)
        .collect();
    let base = if base.is_empty() {
        "server".to_owned()
    } else {
        base
    };
    let taken = |name: &str| {
        existing.iter().any(|s| s.name.eq_ignore_ascii_case(name))
            || name.eq_ignore_ascii_case(noyce_core::integration::MCP_KEY)
            || name.eq_ignore_ascii_case(noyce_core::integration::LEGACY_MCP_KEY)
    };
    let name = if taken(&base) {
        (2..)
            .map(|n| format!("{base}-{n}"))
            .find(|n| !taken(n))
            .unwrap_or(base)
    } else {
        base
    };
    McpServer {
        id,
        name,
        enabled: true,
        transport: found.transport.clone(),
        agents: None,
        projects: found.project.clone().map(|p| vec![p]),
        imported_from: Some(found.origin.clone()),
    }
}

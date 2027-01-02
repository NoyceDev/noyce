//! Noyce's own tools (`noyce mcp-server`) for agents started from Noyce, attached to one launch
//! through each agent's per-run option. The agent's settings files are never written when a
//! per-launch option exists: Claude Code reads a config file Noyce keeps in its data folder
//! (`--mcp-config`, without `--strict-mcp-config`, so the person's own servers still load),
//! Codex takes `-c` overrides, and Antigravity in protocol mode (`agy acp`) takes `mcpServers`
//! in `session/new`. Antigravity in a terminal reads the MCP list of every folder of its
//! workspace (`<folder>/.agents/mcp_config.json`), so it gets a folder in Noyce's data folder
//! with `--add-dir` ([`antigravity_args`]). The user's installed Noyce (never an isolated
//! `NOYCE_HOME` or dev copy) also keeps a single `noyce` entry in Antigravity's own MCP config
//! (the file `agy mcp add` writes); a launch whose program that entry already starts adds
//! nothing, and one it does not start gets its own under another name ([`AgyTools`]). The chat
//! comes from `NOYCE_HOST_SESSION_ID` in the agent's environment, which Antigravity passes to
//! the servers it starts. Attaching fails open: when the program path or a config file is
//! unavailable the agent starts without the tools.

use noyce_core::agent_cli::CliScan;
use noyce_core::integration::MCP_KEY;
use serde_json::{Value, json};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

const UNKNOWN: u8 = 0;
const ON: u8 = 1;
const OFF: u8 = 2;
static SETTING: AtomicU8 = AtomicU8::new(UNKNOWN);

/// Records the "Give agents Noyce tools" setting for launches from this process. The session
/// host sets it when it could read the setting; until then (tests, embedded hosts, an unreadable
/// setting) nothing is attached and Antigravity's config is left alone.
pub fn set_enabled(on: bool) {
    SETTING.store(if on { ON } else { OFF }, Ordering::Relaxed);
}

fn enabled() -> bool {
    SETTING.load(Ordering::Relaxed) == ON
}

static DESKTOP: AtomicU8 = AtomicU8::new(UNKNOWN);

/// Records the "Computer use" setting for launches from this process, like [`set_enabled`].
pub fn set_desktop(on: bool) {
    DESKTOP.store(if on { ON } else { OFF }, Ordering::Relaxed);
}

static SUGGESTIONS: AtomicU8 = AtomicU8::new(UNKNOWN);

/// Records the "Suggested messages" setting for launches from this process, like [`set_enabled`]:
/// until it is known the agent starts as the person set it up.
pub fn set_suggestions(on: bool) {
    SUGGESTIONS.store(if on { ON } else { OFF }, Ordering::Relaxed);
}

/// Claude Code's own switch for the next message it suggests. A version that does not know the
/// variable ignores it.
pub const SUGGESTIONS_ENV: &str = "CLAUDE_CODE_ENABLE_PROMPT_SUGGESTION";

/// Whether to turn the agent's suggested messages on or off for this launch; `None` leaves the
/// agent as the person set it up. They cost a request each, so they are turned on only where
/// somebody reads them, and never when the person turned them off in the agent.
pub(crate) fn suggestions_for(agent: &str, repo: &Path, env: &[(String, String)]) -> Option<bool> {
    if !noyce_core::capabilities::capabilities(agent, false).suggestions {
        return None;
    }
    match SUGGESTIONS.load(Ordering::Relaxed) {
        OFF => return Some(false),
        ON => {}
        _ => return None,
    }
    if only_noyce(env) || env.iter().any(|(key, _)| key == crate::UNATTENDED_ENV) {
        return None;
    }
    let given = |name: &str| {
        env.iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.clone())
    };
    let user_dir = match given("CLAUDE_CONFIG_DIR") {
        Some(dir) if crate::wsl::target(repo).is_none() => PathBuf::from(dir),
        _ => claude_user_dir(repo)?,
    };
    let own = given(SUGGESTIONS_ENV).or_else(|| std::env::var(SUGGESTIONS_ENV).ok());
    (!suggestions_turned_off(own.as_deref(), &claude_settings(repo, &user_dir)?)).then_some(true)
}

/// Whether the person turned suggested messages off in Claude Code: with its variable (`own`, or
/// the `env` block of a settings file) or its setting.
fn suggestions_turned_off(own: Option<&str>, settings: &[Value]) -> bool {
    let off = |value: &str| {
        matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "0" | "false" | "no" | "off"
        )
    };
    own.is_some_and(off)
        || settings.iter().any(|it| {
            it["promptSuggestionEnabled"] == false
                || it["env"][SUGGESTIONS_ENV].as_str().is_some_and(off)
        })
}

/// Variable naming the Noyce chat host an attached server belongs to; `noyce mcp-server` uses it
/// as the default browser-pane session.
pub const SESSION_ENV: &str = "NOYCE_HOST_SESSION_ID";

/// Environment for an agent launched for the chat host `session_id`, so `noyce` commands it runs
/// (`noyce browser`) know which chat started it. A WSL agent also gets the
/// variable in `WSLENV`, appended to `forwarded` (the inherited list), so the Windows engine it
/// runs through interop sees it too.
#[must_use]
pub fn launch_env(session_id: &str, wsl: bool, forwarded: Option<&str>) -> Vec<(String, String)> {
    let mut env = vec![(SESSION_ENV.to_owned(), session_id.to_owned())];
    if wsl {
        let list = match forwarded.filter(|list| !list.is_empty()) {
            Some(list)
                if list
                    .split(':')
                    .any(|item| item.split('/').next() == Some(SESSION_ENV)) =>
            {
                list.to_owned()
            }
            Some(list) => format!("{list}:{SESSION_ENV}"),
            None => SESSION_ENV.to_owned(),
        };
        // Inherited path variables must cross as paths, not raw `C:\...` text.
        env.push((
            "WSLENV".to_owned(),
            crate::wsl::wslenv_with_paths(&list, &[]),
        ));
    }
    env
}

/// [`launch_env`] for a launch of `session_id` in `repo` from this process.
pub(crate) fn launch_env_for(session_id: &str, repo: &Path) -> Vec<(String, String)> {
    launch_env(
        session_id,
        crate::wsl::target(repo).is_some(),
        std::env::var("WSLENV").ok().as_deref(),
    )
}

/// Names of the tools `noyce mcp-server` offers (the daemon's tests keep this in step).
pub const TOOL_NAMES: &[&str] = &[
    "ask_question",
    "noyce_quota_status",
    "noyce_targets",
    "noyce_propose_handoff",
    "noyce_context",
    "noyce_record_decision",
    "noyce_memory",
    "noyce_jake",
    "noyce_tell_jake",
    "noyce_chat",
    "noyce_app",
    "noyce_steps",
    "noyce_calendar",
    "noyce_mail",
    "noyce_browser",
    "noyce_workspace",
    "noyce_worktree",
    "noyce_device",
    "noyce_desktop",
    "noyce_automation",
    "noyce_running",
    "noyce_pr_status",
    "noyce_worker",
    "noyce_session_status",
    "noyce_github",
    "noyce_gitlab",
    "noyce_bitbucket",
    "noyce_jira",
    "noyce_linear",
    "noyce_slack",
    "noyce_discord",
];

/// The tool that uses other apps on this computer.
const DESKTOP_TOOL: &str = "noyce_desktop";

/// What Codex calls the server that offers only [`DESKTOP_TOOL`].
const DESKTOP_KEY: &str = "noyce_desktop";

/// Seconds an agent waits for one Noyce tool call. The defaults of Codex and OpenCode (60) and
/// Antigravity (180) are shorter than a call waits for the person to approve it (five minutes),
/// so the call would fail first. Claude Code waits for hours on its own.
pub const TOOL_TIMEOUT_SECS: u64 = 400;

/// Whether `agent` loads MCP tools lazily: it lists servers by name and leaves each tool's
/// schema in a file the model must read first, so models that skip that step report the server
/// has no tools. Antigravity does this; Claude Code and Codex put every tool in front of the
/// model when the chat starts.
#[must_use]
pub fn lists_tools_lazily(agent: &str) -> bool {
    noyce_core::canonical_agent(agent) == "antigravity"
}

/// What Antigravity calls Noyce's tools in Jake's chat. Its global `noyce` would make it rename a
/// second one of that name (`noyce_f3bb065a`, agy 1.6.3), which nobody could tell Jake about.
pub const JAKE_KEY: &str = "noyce-jake";

/// Note put in front of the first prompt of a chat Noyce drives whose agent got Noyce's tools
/// as `server` but loads them lazily ([`lists_tools_lazily`]); `None` for every other agent. The block is
/// wrapped in [`noyce_core::redact::TOOLS_NOTE_TAG`] so titles and chat bubbles leave it out.
#[must_use]
pub fn first_prompt_note(agent: &str, server: Option<&str>) -> Option<String> {
    let server = server.filter(|_| lists_tools_lazily(agent))?;
    let tag = noyce_core::redact::TOOLS_NOTE_TAG;
    Some(format!(
        "<{tag}>\nNoyce started this chat and connected its MCP server `{server}`. Its tools are ready to use: {}. \
If they are not in your tool list, read each tool's schema (`<toolName>.json` in the `{server}` folder of your MCP tool directory) and call it through your MCP tool call with server `{server}`. \
This note comes from Noyce, not from the person.\n</{tag}>",
        TOOL_NAMES.join(", ")
    ))
}

/// How a terminal agent from a CLI profile takes MCP servers.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "flag")]
pub enum GenericMcp {
    /// Not said (a remote shell, an older launch record): nothing is attached and no note shown.
    #[default]
    Unknown,
    /// The program has no MCP option: the chat shows [`GENERIC_NO_TOOLS`].
    Unsupported,
    /// The program takes a Claude-style `{"mcpServers": ...}` file after this option.
    ConfigFlag(String),
}

/// Shown in a CLI profile chat whose program has no MCP option Noyce can pass.
pub const GENERIC_NO_TOOLS: &str = "[NOTE] This agent can't use Noyce tools: its CLI profile names no MCP config option. If the program takes an MCP config file, add that option to the profile in Settings.";

/// Whether `flag` can be passed as a CLI profile's MCP config option: one `-` or `--` word.
#[must_use]
pub fn valid_mcp_flag(flag: &str) -> bool {
    let name = flag.strip_prefix("--").or_else(|| flag.strip_prefix('-'));
    name.is_some_and(|name| {
        name.starts_with(|c: char| c.is_ascii_alphanumeric())
            && name.len() <= 40
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    })
}

/// Arguments that attach Noyce's tools to a CLI profile launch in `cwd`, and the note its chat
/// shows when it cannot take them. Nothing while the setting is off.
pub(crate) fn generic_tools(
    session_id: &str,
    cwd: &Path,
    mcp: &GenericMcp,
) -> (Vec<String>, Option<&'static str>) {
    if !enabled() {
        return (Vec::new(), None);
    }
    match mcp {
        GenericMcp::Unknown => (Vec::new(), None),
        GenericMcp::Unsupported => {
            let mut record =
                crate::mcp_servers::record_for("generic-cli", &Default::default(), false);
            record.skipped.push(crate::mcp_servers::Skipped {
                name: MCP_KEY.to_owned(),
                reason: GENERIC_NO_TOOLS.trim_start_matches("[NOTE] ").to_owned(),
            });
            crate::mcp_servers::write_record(session_id, &record);
            (Vec::new(), Some(GENERIC_NO_TOOLS))
        }
        GenericMcp::ConfigFlag(flag) if valid_mcp_flag(flag) => {
            let args = current_server(session_id, cwd)
                .and_then(|server| write_claude_config(session_id, cwd, &server.claude_config()))
                .map(|path| vec![flag.clone(), path])
                .unwrap_or_default();
            crate::mcp_servers::write_record(
                session_id,
                &crate::mcp_servers::record_for(
                    "generic-cli",
                    &Default::default(),
                    !args.is_empty(),
                ),
            );
            (args, None)
        }
        GenericMcp::ConfigFlag(_) => (Vec::new(), None),
    }
}

/// Variable OpenCode reads inline config from; it is merged over the person's own config files,
/// which stay untouched.
pub const OPENCODE_CONFIG_ENV: &str = "OPENCODE_CONFIG_CONTENT";

impl ToolServer {
    /// OpenCode inline config (`mcp` entry of type `local`).
    #[must_use]
    pub fn opencode_config(&self) -> Value {
        let env: serde_json::Map<String, Value> = self
            .env()
            .into_iter()
            .map(|(key, value)| (key.to_owned(), json!(value)))
            .collect();
        json!({"mcp": {MCP_KEY: {
            "type": "local",
            "command": [self.command, "mcp-server"],
            "environment": env,
            "enabled": true,
            // OpenCode gives up after a minute on its own; a tool may wait for the person.
            "timeout": TOOL_TIMEOUT_SECS * 1000,
        }}})
    }
}

/// Adds OpenCode's inline config with Noyce's server to `env` for a launch in `repo`, unless the
/// person already sets that variable. A WSL agent also gets it in `WSLENV`.
pub(crate) fn extend_opencode_env(env: &mut Vec<(String, String)>, session_id: &str, repo: &Path) {
    let only = only_noyce(env);
    let given = env.iter().find(|(key, _)| key == OPENCODE_CONFIG_ENV);
    let given = given
        .map(|(_, value)| value.clone())
        .or_else(|| std::env::var(OPENCODE_CONFIG_ENV).ok());
    if given.is_some() && !only {
        tracing::warn!(
            "Noyce tools not attached to OpenCode: OPENCODE_CONFIG_CONTENT is already set"
        );
        return;
    }
    let server = current_server(session_id, repo);
    let lock = opencode_lock(env);
    if server.is_none() && lock.is_none() {
        return;
    }
    let mut config = server
        .as_ref()
        .map_or_else(|| json!({"mcp": {}}), ToolServer::opencode_config);
    if only {
        let given = given.and_then(|it| serde_json::from_str::<Value>(&it).ok());
        config = only_noyce_opencode(given, config, own_names("opencode", repo));
        env.retain(|(key, _)| key != OPENCODE_CONFIG_ENV);
    }
    // Without Noyce's tools it is held back all the same.
    if let Some(lock) = lock {
        config["permission"] = lock;
    }
    let wsl = server.as_ref().map_or_else(
        || noyce_core::wsl::origin_of(&repo.to_string_lossy()).starts_with("wsl:"),
        |it| it.wsl,
    );
    add_opencode_env(env, wsl, &config);
    if server.is_none() {
        return;
    }
    crate::mcp_servers::write_record(
        session_id,
        &crate::mcp_servers::record_for("opencode", &Default::default(), true),
    );
}

/// What OpenCode may not do in this launch, as its own rules: nothing but talk, or nothing but
/// read. A run is over once its report is there, so that is the one file it may write.
/// Checked with `opencode debug agent build --tool` (1.19.6); the last rule that fits counts.
fn opencode_lock(env: &[(String, String)]) -> Option<Value> {
    let is = |key: &str, level: &str| env.iter().any(|(k, v)| k == key && v == level);
    let edit = if is(crate::PROJECT_TRUST_ENV, crate::TALK) {
        json!("deny")
    } else if is(crate::UNATTENDED_ENV, "read") {
        json!({"*": "deny", ".noyce/automation/REPORT.md": "allow"})
    } else {
        return None;
    };
    Some(json!({"bash": "deny", "edit": edit, "external_directory": "deny"}))
}

/// The person's inline config (`given`) with Noyce's tools (`ours`) and every other server off.
fn only_noyce_opencode(given: Option<Value>, ours: Value, own: Vec<String>) -> Value {
    let mut config = given.filter(Value::is_object).unwrap_or_else(|| json!({}));
    let inline = config["mcp"]
        .as_object()
        .map(|it| it.keys().cloned().collect());
    let inline: Vec<String> = inline.unwrap_or_default();
    config["mcp"] = ours["mcp"].clone();
    for name in own.into_iter().chain(inline).filter(|it| it != MCP_KEY) {
        config["mcp"][name] = json!({"enabled": false});
    }
    config
}

fn add_opencode_env(env: &mut Vec<(String, String)>, wsl: bool, config: &Value) {
    env.push((OPENCODE_CONFIG_ENV.to_owned(), config.to_string()));
    if wsl {
        match env.iter_mut().rev().find(|(key, _)| key == "WSLENV") {
            Some((_, list)) => {
                list.push(':');
                list.push_str(OPENCODE_CONFIG_ENV);
            }
            None => env.push(("WSLENV".to_owned(), OPENCODE_CONFIG_ENV.to_owned())),
        }
    }
}

/// The `noyce mcp-server` process one launch should start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolServer {
    /// Program the agent runs: the engine (or its windowless launcher), or for a WSL agent the
    /// interop path of the Windows engine.
    pub command: String,
    /// Noyce chat (host) ID, passed as [`SESSION_ENV`].
    pub session_id: String,
    /// The agent runs inside WSL, so [`SESSION_ENV`] must be forwarded with `WSLENV`.
    pub wsl: bool,
}

impl ToolServer {
    fn env(&self) -> Vec<(&'static str, &str)> {
        let mut env = vec![(SESSION_ENV, self.session_id.as_str())];
        // The browser pane follows "Let agents use the web" for this launch too (a bot can turn
        // it off for one run); the server cannot see the agent's own environment everywhere.
        let web_off = !crate::web_enabled();
        if web_off {
            env.push((crate::WEB_ACCESS_ENV, "off"));
        }
        if self.wsl {
            env.push((
                "WSLENV",
                if web_off {
                    "NOYCE_HOST_SESSION_ID:NOYCE_WEB_ACCESS"
                } else {
                    SESSION_ENV
                },
            ));
        }
        env
    }

    /// The Claude Code `--mcp-config` document.
    #[must_use]
    pub fn claude_config(&self) -> Value {
        let env: serde_json::Map<String, Value> = self
            .env()
            .into_iter()
            .map(|(key, value)| (key.to_owned(), json!(value)))
            .collect();
        json!({"mcpServers": {MCP_KEY: {
            "type": "stdio",
            "command": self.command,
            "args": ["mcp-server"],
            "env": env,
        }}})
    }

    /// Codex `-c` config overrides. Values are TOML; a JSON string is a valid TOML basic string.
    #[must_use]
    pub fn codex_args(&self) -> Vec<String> {
        self.codex_args_at(noyce_core::env::user_dir("NOYCE_HOME").as_deref())
    }

    /// Codex starts its servers without its own environment, so a Noyce that keeps its data in
    /// `home` has to say so, or the server opens the default one and knows none of the chats.
    fn codex_args_at(&self, home: Option<&Path>) -> Vec<String> {
        let toml = |value: &str| serde_json::to_string(value).unwrap_or_default();
        let home = home.filter(|_| !self.wsl).and_then(Path::to_str);
        let env = self
            .env()
            .into_iter()
            .chain(home.map(|home| ("NOYCE_HOME", home)))
            .map(|(key, value)| format!("{key}={}", toml(value)))
            .collect::<Vec<_>>()
            .join(", ");
        vec![
            "-c".into(),
            format!("mcp_servers.{MCP_KEY}.command={}", toml(&self.command)),
            "-c".into(),
            format!("mcp_servers.{MCP_KEY}.args=[\"mcp-server\"]"),
            "-c".into(),
            format!("mcp_servers.{MCP_KEY}.env={{{env}}}"),
            "-c".into(),
            format!("mcp_servers.{MCP_KEY}.tool_timeout_sec={TOOL_TIMEOUT_SECS}"),
        ]
    }

    /// The desktop tool under a server of its own ([`DESKTOP_KEY`]), which Codex calls directly
    /// and not from its code tool: what code prints is text, so a picture taken from there never
    /// reaches the model. Only this tool, because each one offered so is in every request.
    /// `launch` is what Codex gets besides, for whether Noyce's tools are called without asking.
    fn codex_desktop_args(&self, launch: &[String]) -> Vec<String> {
        let own = format!("mcp_servers.{MCP_KEY}.");
        let desktop = format!("mcp_servers.{DESKTOP_KEY}.");
        let mut args: Vec<String> = self
            .codex_args()
            .iter()
            .map(|arg| arg.replacen(&own, &desktop, 1))
            .collect();
        let mut set = |value: String| args.extend(["-c".to_owned(), value]);
        set(format!("{desktop}enabled_tools=[\"{DESKTOP_TOOL}\"]"));
        set(format!("{own}disabled_tools=[\"{DESKTOP_TOOL}\"]"));
        set(format!(
            "features.code_mode.direct_only_tool_namespaces=[\"mcp__{DESKTOP_KEY}\"]"
        ));
        let free = "default_tools_approval_mode=\"approve\"";
        if launch.contains(&format!("{own}{free}")) {
            set(format!("{desktop}{free}"));
        }
        args
    }

    /// ACP `session/new` `mcpServers` entry for Antigravity in protocol mode.
    #[must_use]
    pub fn acp_entry(&self) -> Value {
        let env: Vec<Value> = self
            .env()
            .into_iter()
            .map(|(name, value)| json!({"name": name, "value": value}))
            .collect();
        json!({
            "name": MCP_KEY,
            "command": self.command,
            "args": ["mcp-server"],
            "env": env,
        })
    }

    /// The MCP list Antigravity reads from a folder of its workspace
    /// (`<folder>/.agents/mcp_config.json`), with this server as `name`.
    #[must_use]
    pub fn agy_config(&self, name: &str) -> Value {
        let env: serde_json::Map<String, Value> = self
            .env()
            .into_iter()
            .map(|(key, value)| (key.to_owned(), json!(value)))
            .collect();
        json!({"mcpServers": {name: {
            "command": self.command,
            "args": ["mcp-server"],
            "env": env,
            "timeoutSeconds": TOOL_TIMEOUT_SECS,
        }}})
    }
}

/// The server for one launch, or `None` when `exe` (the running engine) is unknown or, for a
/// WSL workspace, not on a drive WSL can reach. WSL agents run the Windows engine through
/// interop, the same path `noyce integrate` writes for a distro.
#[must_use]
pub fn server_for(session_id: &str, repo: &Path, exe: Option<&Path>) -> Option<ToolServer> {
    let Some(exe) = exe else {
        tracing::warn!("Noyce tools not attached: the Noyce program path is unavailable");
        return None;
    };
    let wsl = crate::wsl::target(repo).is_some();
    let command = if wsl {
        let Some(interop) = noyce_platform::wsl::windows_to_wsl_path(&exe.to_string_lossy()) else {
            tracing::warn!("Noyce tools not attached: Noyce is not on a drive WSL can reach");
            return None;
        };
        interop
    } else {
        noyce_platform::executables::hook_launcher(exe)
            .to_string_lossy()
            .into_owned()
    };
    Some(ToolServer {
        command,
        session_id: session_id.to_owned(),
        wsl,
    })
}

/// Whether the Claude settings this launch reads (`CLAUDE_CONFIG_DIR`, else `~/.claude`)
/// already list Noyce's MCP server, added by `noyce integrate claude --mcp`.
fn claude_registered() -> bool {
    // Claude Code reads user-scope MCP servers from .claude.json (in CLAUDE_CONFIG_DIR when set,
    // otherwise the home folder), which is where `noyce integrate claude --mcp` writes them.
    let config_dir = noyce_core::env::user_dir("CLAUDE_CONFIG_DIR");
    let path = noyce_core::integration::claude_user_config_path(
        config_dir.as_deref(),
        &noyce_platform::user_home_dir(),
    );
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .is_some_and(|settings| noyce_core::integration::claude_settings_have_mcp_server(&settings))
}

/// How long a launch's Claude config file is kept when its session was never cleaned up.
const KEEP_CONFIG: std::time::Duration = std::time::Duration::from_secs(7 * 24 * 60 * 60);

/// Where the Claude config for `session_id` lives under Noyce's data folder `home`.
pub(crate) fn config_path(home: &Path, session_id: &str) -> std::path::PathBuf {
    home.join("agent-tools").join(format!("{session_id}.json"))
}

/// Removes config files and launch folders ([`agy_folder`]) in `dir` last written before
/// `cutoff` (sessions that ended without their record being removed). Best effort.
fn prune(dir: &Path, cutoff: std::time::SystemTime) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let stale = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .is_ok_and(|modified| modified < cutoff);
        let path = entry.path();
        if stale && path.extension().is_some_and(|ext| ext == "json") {
            let _ = std::fs::remove_file(path);
        } else if stale && path.is_dir() {
            let _ = std::fs::remove_dir_all(path);
        }
    }
}

/// Writes the Claude config for `session_id` into Noyce's data folder and returns the path the
/// agent reads it from (the `/mnt/<drive>` form for a WSL agent). Files older than a week are
/// pruned first; a session's own file goes when its record is removed.
fn write_claude_config(session_id: &str, repo: &Path, config: &Value) -> Option<String> {
    let path = config_path(&noyce_platform::noyce_home(), session_id);
    if let (Some(dir), Some(cutoff)) = (
        path.parent(),
        std::time::SystemTime::now().checked_sub(KEEP_CONFIG),
    ) {
        prune(dir, cutoff);
    }
    let written = path
        .parent()
        .is_some_and(|dir| std::fs::create_dir_all(dir).is_ok())
        && noyce_platform::write_private_file(&path, config.to_string().as_bytes()).is_ok();
    if !written {
        tracing::warn!("Noyce tools not attached: the agent tools config could not be written");
        return None;
    }
    if crate::wsl::target(repo).is_some() {
        noyce_platform::wsl::windows_to_wsl_path(&path.to_string_lossy())
    } else {
        Some(path.to_string_lossy().into_owned())
    }
}

/// Arguments that attach `server` to one launch of `agent`; empty when the setting is off, the
/// agent has no per-launch option, Claude already lists the server, or (fail open) there is no
/// server or the Claude config could not be written.
pub fn launch_args(
    enabled: bool,
    agent: &str,
    server: Option<&ToolServer>,
    claude_has_it: bool,
    write_claude: impl FnOnce(&Value) -> Option<String>,
) -> Vec<String> {
    launch_args_with(
        enabled,
        agent,
        server,
        claude_has_it,
        &crate::mcp_servers::Plan::default(),
        write_claude,
    )
}

/// [`launch_args`] plus the MCP servers Noyce manages (`managed`): Claude gets one config file
/// holding both, Codex gets both sets of overrides. The managed servers are attached whatever
/// the "Give agents Noyce tools" setting says.
pub fn launch_args_with(
    enabled: bool,
    agent: &str,
    server: Option<&ToolServer>,
    claude_has_it: bool,
    managed: &crate::mcp_servers::Plan,
    write_claude: impl FnOnce(&Value) -> Option<String>,
) -> Vec<String> {
    let server = server.filter(|_| enabled);
    match agent {
        "claude" | "claude-code" => {
            let mut servers = serde_json::Map::new();
            if let Some(server) = server.filter(|_| !claude_has_it)
                && let Some(Value::Object(own)) = server.claude_config().get("mcpServers")
            {
                servers.extend(own.clone());
            }
            servers.extend(managed.claude.clone());
            if servers.is_empty() {
                return Vec::new();
            }
            write_claude(&json!({ "mcpServers": servers }))
                .map(|path| vec!["--mcp-config".to_owned(), path])
                .unwrap_or_default()
        }
        "codex" => {
            let mut args = server.map(ToolServer::codex_args).unwrap_or_default();
            args.extend(managed.codex_args.iter().cloned());
            args
        }
        _ => Vec::new(),
    }
}

/// The server for a launch from this process when the setting is on.
pub(crate) fn current_server(session_id: &str, repo: &Path) -> Option<ToolServer> {
    if !enabled() {
        return None;
    }
    server_for(
        session_id,
        repo,
        noyce_platform::executables::own_program().ok().as_deref(),
    )
}

/// Antigravity's MCP server list (the file `agy mcp add` writes) for the home folder `home`.
/// Antigravity reads it from the user's home folder whatever `GEMINI_HOME` says.
#[must_use]
pub fn antigravity_config(home: &Path) -> PathBuf {
    home.join(".gemini").join("config").join("mcp_config.json")
}

/// Whether an Antigravity server entry is the one Noyce writes.
fn is_own_entry(entry: &Value) -> bool {
    entry
        .get("command")
        .and_then(Value::as_str)
        .and_then(noyce_core::integration::own_program_name)
        .is_some()
        && entry.get("args") == Some(&json!(["mcp-server"]))
}

/// Command path of an existing Noyce entry in Antigravity's MCP config, if present.
fn existing_own_command(text: &str) -> Option<String> {
    let root: Value = serde_json::from_str(text).ok()?;
    let entry = root.get("mcpServers")?.get(MCP_KEY)?;
    is_own_entry(entry)
        .then(|| {
            entry
                .get("command")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .flatten()
}

/// Adds Noyce's `noyce` entry running `command` (or with `None` removes it) in the text of
/// Antigravity's MCP config. `Ok(None)` when nothing changes, which includes a `noyce` entry
/// the person made for something else. Other entries and keys are kept; a `disabled` flag the
/// person set on ours is kept too. An empty file counts as no servers.
///
/// # Errors
/// When the text is not a JSON object with an object `mcpServers`, so it is left alone.
pub fn edit_antigravity_config(
    text: &str,
    command: Option<&str>,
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
    match (command, servers.get(MCP_KEY).map(is_own_entry)) {
        (_, Some(false)) | (None, None) => return Ok(None),
        (None, Some(true)) => {
            servers.remove(MCP_KEY);
        }
        (Some(command), Some(true)) => {
            let Some(entry) = servers.get_mut(MCP_KEY) else {
                return Ok(None);
            };
            // A limit the person set stays.
            let limited = entry.get("timeoutSeconds").is_some();
            if entry["command"] == command && limited {
                return Ok(None);
            }
            entry["command"] = json!(command);
            if !limited {
                entry["timeoutSeconds"] = json!(TOOL_TIMEOUT_SECS);
            }
        }
        (Some(command), None) => {
            servers.insert(
                MCP_KEY.to_owned(),
                json!({"command": command, "args": ["mcp-server"], "timeoutSeconds": TOOL_TIMEOUT_SECS}),
            );
        }
    }
    serde_json::to_string_pretty(&root)
        .map(Some)
        .map_err(|_| "it could not be written back")
}

/// Applies [`edit_antigravity_config`] to the file at `path`, replacing it atomically. A
/// missing file is created only to add the entry; an unreadable or malformed one is left alone.
fn sync_antigravity_file(path: &Path, command: Option<&str>) {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound && command.is_some() => {
            String::new()
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
        Err(error) => {
            tracing::warn!(%error, "Antigravity MCP config left alone: it could not be read");
            return;
        }
    };
    let updated = match edit_antigravity_config(&text, command) {
        Ok(Some(updated)) => updated,
        Ok(None) => return,
        Err(why) => {
            tracing::warn!("Antigravity MCP config left alone: {why}");
            return;
        }
    };
    if let Some(new_command) = command
        && let Some(previous) = existing_own_command(&text)
        && previous != new_command
    {
        tracing::warn!(
            path = %path.display(),
            previous = %previous,
            current = %new_command,
            "Antigravity MCP config: replacing noyce entry from a different Noyce install"
        );
    }
    let temp = path.with_extension("json.noyce-tmp");
    let written = path
        .parent()
        .is_some_and(|dir| std::fs::create_dir_all(dir).is_ok())
        && std::fs::write(&temp, updated).is_ok()
        && std::fs::rename(&temp, path).is_ok();
    if !written {
        let _ = std::fs::remove_file(&temp);
        tracing::warn!("Antigravity MCP config could not be updated");
    }
}

/// The home folder of an agent working in `repo`: the user's, or for a WSL workspace the distro
/// home that holds it (`/home/<user>` or `/root`).
fn launch_home(repo: &Path) -> Option<PathBuf> {
    let Some((distro, cwd)) = crate::wsl::target(repo) else {
        return Some(noyce_platform::user_home_dir());
    };
    let share = noyce_platform::wsl::distro_share(&distro);
    let mut parts = cwd.split('/').filter(|part| !part.is_empty());
    match parts.next() {
        Some("home") => Some(share.join("home").join(parts.next()?)),
        Some("root") => Some(share.join("root")),
        _ => None,
    }
}

/// The Antigravity config an agent working in `repo` reads.
fn antigravity_config_for(repo: &Path) -> Option<PathBuf> {
    launch_home(repo).map(|home| antigravity_config(&home))
}

/// Keeps Noyce's entry in the Antigravity config for a launch in `repo` in step with the
/// setting: added when on, removed when off, untouched when the setting is unknown or when running
/// an isolated `NOYCE_HOME` or dev copy.
pub(crate) fn sync_antigravity(session_id: &str, repo: &Path) {
    let command = match SETTING.load(Ordering::Relaxed) {
        ON => match current_server(session_id, repo) {
            Some(server) => Some(server.command),
            None => return,
        },
        OFF => None,
        _ => return,
    };
    let Some(path) = antigravity_config_for(repo) else {
        tracing::warn!("Noyce tools not attached: the WSL home folder is unknown");
        return;
    };
    sync_antigravity_when(
        noyce_platform::is_isolated_or_dev_copy(),
        &path,
        command.as_deref(),
    );
}

fn sync_antigravity_when(isolated_or_dev: bool, path: &Path, command: Option<&str>) {
    if isolated_or_dev {
        tracing::info!(
            path = %path.display(),
            "Antigravity MCP config left alone: running an isolated NOYCE_HOME or dev copy"
        );
        return;
    }
    sync_antigravity_file(path, command);
}

/// Brings the managed MCP servers Noyce writes into Antigravity's MCP list (for a launch in
/// `repo`) in step with `entries`: its earlier entries are replaced, the person's are kept. A
/// missing file is created only to add entries; an unreadable or malformed one is left alone.
/// Skipped when running an isolated `NOYCE_HOME` or dev copy.
pub(crate) fn sync_antigravity_managed(repo: &Path, entries: &serde_json::Map<String, Value>) {
    let Some(path) = antigravity_config_for(repo) else {
        return;
    };
    sync_antigravity_managed_when(noyce_platform::is_isolated_or_dev_copy(), &path, entries);
}

fn sync_antigravity_managed_when(
    isolated_or_dev: bool,
    path: &Path,
    entries: &serde_json::Map<String, Value>,
) {
    if isolated_or_dev {
        tracing::info!(
            path = %path.display(),
            "Antigravity managed MCP list left alone: running an isolated NOYCE_HOME or dev copy"
        );
        return;
    }
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound && !entries.is_empty() => {
            String::new()
        }
        Err(_) => return,
    };
    let updated = match crate::mcp_servers::edit_agy_list(&text, entries) {
        Ok(Some(updated)) => updated,
        Ok(None) => return,
        Err(why) => {
            tracing::warn!("Antigravity MCP list left alone: {why}");
            return;
        }
    };
    let temp = path.with_extension("json.noyce-tmp");
    let written = path
        .parent()
        .is_some_and(|dir| std::fs::create_dir_all(dir).is_ok())
        && std::fs::write(&temp, updated).is_ok()
        && std::fs::rename(&temp, path).is_ok();
    if !written {
        let _ = std::fs::remove_file(&temp);
        tracing::warn!("Antigravity MCP list could not be updated");
    }
}

/// Removes Noyce's entry from the Antigravity config in the home folder `home`, when the
/// setting is turned off. Skipped when running an isolated `NOYCE_HOME` or dev copy.
pub fn remove_antigravity_entry(home: &Path) {
    sync_antigravity_when(
        noyce_platform::is_isolated_or_dev_copy(),
        &antigravity_config(home),
        None,
    );
}

/// What Antigravity calls Noyce's tools in a launch whose own MCP config has a `noyce` that is
/// not this program: another Noyce (the installed one beside a development build), or a server
/// the person gave that name. Of two servers of one name it starts the one in its own config
/// and never the other (agy 1.6.7), and in protocol mode it renames the second.
pub const LAUNCH_KEY: &str = "noyce-launch";

/// How one launch of Antigravity gets the tools of the Noyce that starts it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgyTools {
    /// Its own MCP config already starts this program as `noyce`: nothing is added, so the
    /// tools are not there twice.
    Listed,
    /// Passed with the launch.
    Launch {
        /// The name the server gets.
        name: &'static str,
        /// Its own MCP config has the `noyce` of another Noyce, which is refused for this
        /// launch, so only the tools of this one answer.
        refuse_listed: bool,
    },
}

impl AgyTools {
    /// The name the agent knows the tools by.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Listed => MCP_KEY,
            Self::Launch { name, .. } => name,
        }
    }

    /// Whether the `noyce` of the agent's own MCP config is refused for this launch.
    #[must_use]
    pub const fn refuses_listed(self) -> bool {
        matches!(
            self,
            Self::Launch {
                refuse_listed: true,
                ..
            }
        )
    }
}

/// [`AgyTools`] for a server that runs `command`, beside the text of Antigravity's own MCP
/// config (`None` when there is none, or it cannot be read).
#[must_use]
pub fn antigravity_tools(config: Option<&str>, command: &str) -> AgyTools {
    let listed = config
        .and_then(|text| serde_json::from_str::<Value>(text).ok())
        .and_then(|root| root.get("mcpServers")?.get(MCP_KEY).cloned());
    match listed {
        None => AgyTools::Launch {
            name: MCP_KEY,
            refuse_listed: false,
        },
        Some(entry) if is_own_entry(&entry) && entry["command"] == command => AgyTools::Listed,
        Some(entry) => AgyTools::Launch {
            name: LAUNCH_KEY,
            refuse_listed: is_own_entry(&entry),
        },
    }
}

/// [`antigravity_tools`] for `server` in a launch in `repo`.
pub(crate) fn antigravity_tools_for(repo: &Path, server: &ToolServer) -> AgyTools {
    let config = antigravity_config_for(repo).and_then(|path| std::fs::read_to_string(path).ok());
    antigravity_tools(config.as_deref(), &server.command)
}

/// The folder a terminal launch of Antigravity for `session_id` gets with `--add-dir`, under
/// Noyce's data folder `home`. All it holds is the MCP list of that launch.
pub(crate) fn agy_folder(home: &Path, session_id: &str) -> PathBuf {
    home.join("agent-tools").join(session_id)
}

/// Writes the MCP list of one Antigravity launch into its [`agy_folder`] and returns the folder
/// as the agent sees it (the `/mnt/<drive>` form for a WSL agent).
fn write_agy_config(session_id: &str, repo: &Path, config: &Value) -> Option<String> {
    let folder = agy_folder(&noyce_platform::noyce_home(), session_id);
    if let (Some(dir), Some(cutoff)) = (
        folder.parent(),
        std::time::SystemTime::now().checked_sub(KEEP_CONFIG),
    ) {
        prune(dir, cutoff);
    }
    let list = folder.join(".agents");
    let written = std::fs::create_dir_all(&list).is_ok()
        && noyce_platform::write_private_file(
            &list.join("mcp_config.json"),
            config.to_string().as_bytes(),
        )
        .is_ok();
    if !written {
        tracing::warn!("Noyce tools not attached: the agent tools config could not be written");
        return None;
    }
    if crate::wsl::target(repo).is_some() {
        noyce_platform::wsl::windows_to_wsl_path(&folder.to_string_lossy())
    } else {
        Some(folder.to_string_lossy().into_owned())
    }
}

/// Adds `server` to the arguments of one terminal launch of Antigravity, as `how` says, and
/// returns whether the launch has Noyce's tools. `write` saves the MCP list and returns its
/// folder, which the launch gets with `--add-dir`: Antigravity reads the list of every folder
/// of its workspace, and nothing of its own settings is written. When the list cannot be saved
/// the arguments stay as they are (fail open).
pub fn antigravity_args(
    arguments: &mut Vec<String>,
    server: &ToolServer,
    how: AgyTools,
    write: impl FnOnce(&Value) -> Option<String>,
) -> bool {
    let AgyTools::Launch {
        name,
        refuse_listed,
    } = how
    else {
        return true;
    };
    let Some(folder) = write(&server.agy_config(name)) else {
        return false;
    };
    arguments.extend(["--add-dir".to_owned(), folder]);
    if refuse_listed {
        refuse_listed_noyce(arguments, name);
    }
    true
}

/// Refuses the `noyce` of Antigravity's own MCP config for one launch, and gives what the launch
/// allowed it to `name` instead. agy reads one `--settings` only, the last (checked with 1.6.7),
/// so the rule joins the settings the launch already has. A settings file is not Noyce's to
/// change: the launch then keeps both servers.
fn refuse_listed_noyce(arguments: &mut Vec<String>, name: &str) {
    let listed = format!("mcp({MCP_KEY}/*)");
    let at = arguments.iter().position(|arg| arg == "--settings");
    let at = at.map(|at| at + 1);
    let mut settings = match at {
        None => json!({}),
        Some(at) => match arguments
            .get(at)
            .map(|it| serde_json::from_str::<Value>(it))
        {
            Some(Ok(settings)) if settings.is_object() => settings,
            _ => return,
        },
    };
    if !settings["permissions"].is_object() {
        settings["permissions"] = json!({});
    }
    let rules = &mut settings["permissions"];
    if let Some(allow) = rules.get_mut("allow").and_then(Value::as_array_mut) {
        for rule in allow.iter_mut().filter(|rule| **rule == listed.as_str()) {
            *rule = json!(format!("mcp({name}/*)"));
        }
    }
    match rules.get_mut("deny").and_then(Value::as_array_mut) {
        Some(deny) => deny.push(json!(listed)),
        None => rules["deny"] = json!([listed]),
    }
    match at.and_then(|at| arguments.get_mut(at)) {
        Some(given) => *given = settings.to_string(),
        None => arguments.extend(["--settings".to_owned(), settings.to_string()]),
    }
}

/// Set for an agent that works for Jake: it gets Noyce's tools and no others. The person's own MCP
/// servers and the apps their agent account is connected to act without Noyce's yes.
pub const ONLY_NOYCE_TOOLS_ENV: &str = "NOYCE_ONLY_NOYCE_TOOLS";

/// Whether a launch with these variables gets Noyce's tools only.
pub(crate) fn only_noyce(env: &[(String, String)]) -> bool {
    env.iter().any(|(key, _)| key == ONLY_NOYCE_TOOLS_ENV)
        || std::env::var_os(ONLY_NOYCE_TOOLS_ENV).is_some()
}

/// Arguments that leave out every tool that is not Noyce's; `own` are the person's MCP servers.
/// Antigravity has no such option; it asks before each of them.
pub(crate) fn only_noyce_args(agent: &str, own: &[String]) -> Vec<String> {
    match agent {
        "claude" | "claude-code" => vec!["--strict-mcp-config".into()],
        "codex" => {
            let mut args = Vec::new();
            for feature in ["apps", "plugins"] {
                args.extend(["-c".into(), format!("features.{feature}=false")]);
            }
            // One table: a name in the path of an override may not have quotes or dots.
            let off: Vec<String> = own
                .iter()
                .filter_map(|name| serde_json::to_string(name).ok())
                .map(|name| format!("{name}={{enabled=false}}"))
                .collect();
            if !off.is_empty() {
                args.extend(["-c".into(), format!("mcp_servers={{{}}}", off.join(","))]);
            }
            args
        }
        _ => Vec::new(),
    }
}

/// Codex's root options for its servers: Noyce's `tools`, the managed ones in `plan`, and with
/// `leave_out` none but Noyce's. That list is one table, which replaces all set before it, so it
/// comes first.
pub(crate) fn codex_root_args(
    tools: Option<&ToolServer>,
    plan: &[String],
    leave_out: Option<&[String]>,
) -> Vec<String> {
    let mut args = leave_out.map_or_else(Vec::new, |own| only_noyce_args("codex", own));
    args.extend(tools.map(ToolServer::codex_args).unwrap_or_default());
    args.extend_from_slice(plan);
    args
}

/// Names of the MCP servers the person set up in the agent itself, without Noyce's.
pub(crate) fn own_names(agent: &str, repo: &Path) -> Vec<String> {
    // An agent in WSL reads the distro's settings. Codex does not start when told to leave out
    // a server it does not have.
    if crate::wsl::target(repo).is_some() {
        return Vec::new();
    }
    let own =
        crate::mcp_servers::import::own_servers(agent, repo, &noyce_platform::user_home_dir())
            .into_iter();
    own.map(|(name, _)| name)
        .filter(|it| it != MCP_KEY)
        .collect()
}

/// In a project the person trusts, Codex calls Noyce's own tools without asking, as Claude Code
/// does there (`mcp__noyce__*`). What others would see still waits for the person in Noyce.
fn codex_tool_trust(arguments: &[String]) -> Vec<String> {
    let trusted = ["workspace-write", "on-request"];
    if !trusted
        .iter()
        .all(|it| arguments.iter().any(|arg| arg == it))
    {
        return Vec::new();
    }
    let mode = format!("mcp_servers.{MCP_KEY}.default_tools_approval_mode=\"approve\"");
    vec!["-c".into(), mode]
}

/// Appends [`launch_args_with`] for a terminal launch of `agent` in `repo` (Noyce's tools and
/// the managed MCP servers in scope); for Antigravity, brings its MCP config in step with the
/// setting and appends [`antigravity_args`] for what that config does not already start. The
/// chat's record of what it got is written when the server list is known.
pub(crate) fn attach(
    mut launch: crate::LaunchCommand,
    session_id: &str,
    agent: &str,
    repo: &Path,
    only: bool,
) -> crate::LaunchCommand {
    let managed = if only {
        launch
            .arguments
            .extend(only_noyce_args(agent, &own_names(agent, repo)));
        Some(crate::mcp_servers::Plan::default())
    } else {
        crate::mcp_servers::current_plan(agent, repo, false)
    };
    if matches!(agent, "agy" | "antigravity") {
        sync_antigravity(session_id, repo);
        // After the sync, so an entry the installed Noyce just wrote counts as listed.
        let server = current_server(session_id, repo);
        let how = server
            .as_ref()
            .map(|server| antigravity_tools_for(repo, server));
        let tools = match (&server, how) {
            (Some(server), Some(how)) => {
                antigravity_args(&mut launch.arguments, server, how, |config| {
                    write_agy_config(session_id, repo, config)
                })
            }
            _ => false,
        };
        if let Some(plan) = &managed {
            // It cannot leave servers out, so for Jake its list stays as it is.
            if !only {
                sync_antigravity_managed(repo, &plan.agy_file);
            }
            let mut record = crate::mcp_servers::record_for(agent, plan, tools);
            record.noyce_name = how
                .map(AgyTools::name)
                .filter(|name| *name != MCP_KEY)
                .map(str::to_owned);
            crate::mcp_servers::write_record(session_id, &record);
        }
        return launch;
    }
    let mut plan = managed.clone().unwrap_or_default();
    let tools_agent = matches!(agent, "claude" | "claude-code" | "codex");
    let server = if enabled() && tools_agent {
        current_server(session_id, repo)
    } else {
        None
    };
    if tools_agent {
        // A WSL agent reads the distro's settings, which `integrate --mcp` from Windows never writes.
        let claude_has_it = !only
            && enabled()
            && agent != "codex"
            && crate::wsl::target(repo).is_none()
            && claude_registered();
        let args = launch_args_with(
            enabled(),
            agent,
            server.as_ref(),
            claude_has_it,
            &plan,
            |config| write_claude_config(session_id, repo, config),
        );
        if agent != "codex" && !plan.claude.is_empty() && args.is_empty() {
            // The config file could not be written, so nothing from it reaches the agent.
            for attached in std::mem::take(&mut plan.attached) {
                plan.skipped.push(crate::mcp_servers::Skipped {
                    name: attached.name,
                    reason: "Noyce could not write the agent's MCP config file in its data folder. Check that the folder is writable and there is free disk space, then start the chat again.".to_owned(),
                });
            }
        }
        if agent == "codex" && server.is_some() {
            let trusted = codex_tool_trust(&launch.arguments);
            launch.arguments.extend(trusted);
            let desktop = codex_desktop(server.as_ref(), &launch.arguments);
            launch.arguments.extend(desktop);
        }
        launch.arguments.extend(args);
    }
    if matches!(agent, "claude" | "claude-code") {
        launch
            .arguments
            .extend(approval_hook_launch(session_id, repo));
    }
    if managed.is_some() {
        crate::mcp_servers::write_record(
            session_id,
            &crate::mcp_servers::record_for(agent, &plan, server.is_some()),
        );
    }
    launch
}

/// Argument that marks the per-launch approval hook, so an integrated hook in the person's
/// own Claude settings knows to stand down instead of asking twice.
pub const LAUNCH_HOOK_ARG: &str = "--launch";

/// Where the per-launch Claude settings for `session_id` live under Noyce's data folder.
#[must_use]
pub fn hook_settings_path(home: &Path, session_id: &str) -> std::path::PathBuf {
    home.join("agent-hooks").join(format!("{session_id}.json"))
}

/// The empty file that is there while a screen reads what the chat's agent in WSL is writing.
/// Without it nobody has the chat open, and the hook that hears the reply does nothing.
#[must_use]
pub fn reading_marker(home: &Path, session_id: &str) -> std::path::PathBuf {
    hook_settings_path(home, session_id).with_extension("read")
}

/// Variable with the token of the hook that hears the reply. It opens nothing else of the host:
/// every program the agent runs sees it.
pub const REPLY_TOKEN_ENV: &str = "NOYCE_REPLY_TOKEN";

/// Path on the host that takes what the hook heard.
pub(crate) const REPLY_HOOK_PATH: &str = "/reply-hook";

/// The first Codex seen to take a server whose tools it calls directly. One that does not know the
/// option could refuse to start, so an older one gets Noyce's tools as before.
const CALLS_DIRECTLY: [u32; 3] = [0, 179, 0];

/// Environment key of a session host whose Codex is new enough for [`CALLS_DIRECTLY`].
pub(crate) const CALLS_DIRECTLY_ENV: &str = "NOYCE_INTERNAL_CALLS_DIRECTLY";

/// Codex's options for the desktop tool as a server of its own, when computer use is on and this
/// Codex knows them; none otherwise.
pub(crate) fn codex_desktop(server: Option<&ToolServer>, launch: &[String]) -> Vec<String> {
    let on =
        DESKTOP.load(Ordering::Relaxed) == ON && std::env::var_os(CALLS_DIRECTLY_ENV).is_some();
    server
        .filter(|_| on)
        .map(|server| server.codex_desktop_args(launch))
        .unwrap_or_default()
}

/// The first Claude Code with a hook for the reply. One before it stops at its start, until the
/// person presses Enter, to say that it does not know this hook.
const TELLS_REPLY: [u32; 3] = [2, 1, 152];

/// How long a launch waits to hear the agent's version.
const VERSION_WAIT: Duration = Duration::from_secs(2);

/// Whether the agent that says `version` (`2.1.358 (Claude Code)`, `codex-cli 0.179.0`) is `first`
/// or newer.
fn version_from(version: &str, first: [u32; 3]) -> bool {
    let number = |word: &str| {
        let mut parts = word.split('.').map(str::parse::<u32>);
        match (parts.next(), parts.next(), parts.next()) {
            (Some(Ok(major)), Some(Ok(minor)), Some(Ok(patch))) => Some([major, minor, patch]),
            _ => None,
        }
    };
    version
        .split_whitespace()
        .find_map(number)
        .is_some_and(|it| it >= first)
}

/// Environment key of a session host whose Claude Code is new enough, so the host does not ask.
pub(crate) const TELLS_REPLY_ENV: &str = "NOYCE_INTERNAL_TELLS_REPLY";

/// The programs that said they are new enough, and when. They only get newer by themselves, so a
/// "yes" holds for a day; anything else is asked again at the next launch.
static TELLING: Mutex<Vec<(Vec<OsString>, SystemTime)>> = Mutex::new(Vec::new());
const YES_HOLDS: Duration = Duration::from_secs(24 * 60 * 60);

/// Whether the Claude Code a launch in `repo` starts tells the reply it is writing. `scan` is what
/// the launch found in the WSL distro. One that does not say its version in time counts as too
/// old: its replies then show when they are finished.
pub(crate) async fn tells_reply(repo: PathBuf, scan: Option<Arc<CliScan>>) -> bool {
    new_enough("claude", TELLS_REPLY, repo, scan).await
}

/// Whether the Codex a launch in `repo` starts is new enough for [`CALLS_DIRECTLY`].
pub(crate) async fn calls_directly(repo: PathBuf, scan: Option<Arc<CliScan>>) -> bool {
    new_enough("codex", CALLS_DIRECTLY, repo, scan).await
}

async fn new_enough(
    program: &'static str,
    first: [u32; 3],
    repo: PathBuf,
    scan: Option<Arc<CliScan>>,
) -> bool {
    let command =
        tokio::task::spawn_blocking(move || version_command(program, &repo, scan.as_deref()));
    match command.await {
        Ok(Some(command)) => says_it_is(first, command).await,
        _ => false,
    }
}

fn version_command(
    program: &str,
    repo: &Path,
    scan: Option<&CliScan>,
) -> Option<std::process::Command> {
    let Some((distro, _)) = crate::wsl::target(repo) else {
        let mut command = noyce_platform::executables::background_agent_command(program);
        command.arg("--version");
        return Some(command);
    };
    let asked = crate::LaunchCommand {
        executable: program.to_owned(),
        arguments: vec!["--version".to_owned()],
    };
    let asked = crate::wsl::wrap_resolved(&distro, "/", &asked, &[], scan).ok()?;
    let mut command = noyce_platform::executables::background_command(asked.executable);
    command.args(asked.arguments);
    Some(command)
}

async fn says_it_is(first: [u32; 3], command: std::process::Command) -> bool {
    let program: Vec<OsString> = std::iter::once(command.get_program())
        .chain(command.get_args())
        .map(ToOwned::to_owned)
        .collect();
    let lately = |at: &SystemTime| at.elapsed().is_ok_and(|age| age < YES_HOLDS);
    if TELLING
        .lock()
        .is_ok_and(|known| known.iter().any(|(it, at)| *it == program && lately(at)))
    {
        return true;
    }
    let answer = tokio::process::Command::from(command)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output();
    let yes = matches!(
        tokio::time::timeout(VERSION_WAIT, answer).await,
        Ok(Ok(output)) if version_from(&String::from_utf8_lossy(&output.stdout), first)
    );
    if yes && let Ok(mut known) = TELLING.lock() {
        known.retain(|(it, _)| *it != program);
        known.push((program, SystemTime::now()));
    }
    yes
}

/// How the reply gets from Claude Code to the host of its chat.
#[derive(Debug, Clone)]
pub enum ReplyHook {
    /// Claude Code sends it to the host's port itself; no program is started.
    Http(u16),
    /// From WSL the port of a host on Windows is out of reach: a shell starts Noyce, only while
    /// the marker at this path is there.
    Shell(String),
}

/// Runs the program in `$2` as the hook only while the marker in `$1` is there. Claude calls it for
/// every few words of a reply, and a shell costs a small part of what starting Noyce does.
const WHILE_READ: &str = r#"[ -e "$1" ] || exit 0; exec "$2" hook "$3""#;

/// Claude settings holding Noyce's `PermissionRequest` hook running `command`, plus its limits
/// `status_line` when there is one and, with `suggestions`, the hook that hears the message Claude
/// suggests next. `reply` adds the one that hears the reply while Claude writes it: Claude waits at
/// most 50 ms for a host that does not answer, and never for a shell (`async`). Passed with
/// `--settings` for one launch; the person's own Claude settings are never written.
#[must_use]
pub fn hook_settings(
    command: &str,
    status_line: Option<&str>,
    suggestions: bool,
    reply: Option<&ReplyHook>,
) -> Value {
    let mut settings = json!({"hooks": {"PermissionRequest": [{"hooks": [{
        "type": "command",
        "command": command,
        "args": ["hook", LAUNCH_HOOK_ARG],
        "timeout": noyce_core::approval::HOOK_TIMEOUT_SECS,
        "onFailure": "continue",
    }]}]}});
    if let Some(reply) = reply {
        let hook = match reply {
            ReplyHook::Http(port) => json!({
                "type": "http",
                "url": format!("http://127.0.0.1:{port}{REPLY_HOOK_PATH}"),
                "headers": {"Authorization": format!("Bearer ${REPLY_TOKEN_ENV}")},
                "allowedEnvVars": [REPLY_TOKEN_ENV],
                "timeout": 0.05,
                "onFailure": "continue",
            }),
            ReplyHook::Shell(marker) => json!({
                "type": "command",
                "command": "/bin/sh",
                "args": ["-c", WHILE_READ, "noyce", marker, command, LAUNCH_HOOK_ARG],
                "timeout": 5,
                "async": true,
                "onFailure": "continue",
            }),
        };
        settings["hooks"]["MessageDisplay"] = json!([{"hooks": [hook]}]);
    }
    if suggestions {
        settings["hooks"]["SubagentStop"] = json!([{"hooks": [{
            "type": "command",
            "command": command,
            "args": ["hook", LAUNCH_HOOK_ARG],
            "timeout": 5,
            "onFailure": "continue",
        }]}]);
    }
    if let Some(line) = status_line {
        settings["statusLine"] = json!({"type": "command", "command": line});
    }
    settings
}

/// Noyce's limits status line for a Claude launch in `repo` running `command`, when neither the
/// user's Claude settings in `user_dir` nor the project's set one of their own. Settings Noyce
/// cannot read count as set, and a program in a folder that goes away gets none.
fn status_line_for(
    repo: &Path,
    user_dir: &Path,
    command: &str,
    origin: Option<&str>,
) -> Option<String> {
    if noyce_core::integration::is_transient_program(command) {
        return None;
    }
    noyce_core::integration::launch_status_line(&claude_settings(repo, user_dir)?, command, origin)
}

/// The Claude settings files that count for a launch in `repo`: the user's in `user_dir`, then the
/// project's. `None` when one of them cannot be read.
fn claude_settings(repo: &Path, user_dir: &Path) -> Option<Vec<Value>> {
    let project = repo.join(".claude");
    let mut settings = Vec::new();
    for path in [
        user_dir.join("settings.json"),
        project.join("settings.json"),
        project.join("settings.local.json"),
    ] {
        match std::fs::read(&path) {
            Ok(bytes) => settings.push(serde_json::from_slice(&bytes).ok()?),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return None,
        }
    }
    Some(settings)
}

/// The Claude folder of the place `repo` is in: this computer's (`CLAUDE_CONFIG_DIR`, else
/// `~/.claude`) or a WSL distro's.
fn claude_user_dir(repo: &Path) -> Option<PathBuf> {
    if crate::wsl::target(repo).is_some() {
        return Some(launch_home(repo)?.join(".claude"));
    }
    Some(
        noyce_core::env::user_dir("CLAUDE_CONFIG_DIR")
            .unwrap_or_else(|| noyce_platform::user_home_dir().join(".claude")),
    )
}

/// [`status_line_for`] with the Claude settings of the place `repo` is in; a WSL distro's readings
/// are tagged with it.
fn launch_status_line(repo: &Path, command: &str) -> Option<String> {
    let user_dir = claude_user_dir(repo)?;
    let Some((distro, _)) = crate::wsl::target(repo) else {
        return status_line_for(repo, &user_dir, command, None);
    };
    let origin = format!("wsl:{distro}");
    noyce_core::wsl::valid_origin(&origin).then_some(())?;
    status_line_for(repo, &user_dir, command, Some(&origin))
}

/// Variable set on a Claude process whose launch carries Noyce's approval hook. An
/// integrated hook (from `noyce integrate claude`) seeing it leaves prompts to the launch hook.
pub const LAUNCH_HOOK_ENV: &str = "NOYCE_LAUNCH_HOOK";

/// Sets [`LAUNCH_HOOK_ENV`] in `env`, for WSL too.
pub fn mark_launch_hook(env: &mut Vec<(String, String)>) {
    set_across_wsl(env, LAUNCH_HOOK_ENV, "1");
}

/// Sets `name` in `env` and lists it in `WSLENV`, so it crosses into WSL too.
pub(crate) fn set_across_wsl(env: &mut Vec<(String, String)>, name: &str, value: &str) {
    env.retain(|(key, _)| key != name);
    env.push((name.to_owned(), value.to_owned()));
    let listed = |list: &str| {
        list.split(':')
            .any(|item| item.split('/').next() == Some(name))
    };
    if let Some((_, list)) = env.iter_mut().find(|(key, _)| key == "WSLENV") {
        if !listed(list) {
            if !list.is_empty() {
                list.push(':');
            }
            list.push_str(name);
        }
        return;
    }
    let list = match std::env::var("WSLENV").ok().filter(|list| !list.is_empty()) {
        Some(list) if listed(&list) => list,
        Some(list) => format!("{list}:{name}"),
        None => name.to_owned(),
    };
    env.push(("WSLENV".to_owned(), list));
}

/// Writes the per-launch Claude settings holding Noyce's approval hook for `session_id`, and the
/// one for suggested messages with `suggestions`. `reply_port` is the host's port when this Claude
/// Code [tells its reply](tells_reply).
/// Returns whether the launch carries the hook: false (fail open, Claude asks in its terminal)
/// for other agents or when the program path or the file cannot be had.
pub(crate) fn prepare_approval_hook(
    session_id: &str,
    repo: &Path,
    agent: &str,
    suggestions: bool,
    reply_port: Option<u16>,
) -> bool {
    let path = hook_settings_path(&noyce_platform::noyce_home(), session_id);
    let _ = std::fs::remove_file(&path);
    if !matches!(agent, "claude" | "claude-code") {
        return false;
    }
    let Some(server) = server_for(
        session_id,
        repo,
        noyce_platform::executables::own_program().ok().as_deref(),
    ) else {
        return false;
    };
    if let (Some(dir), Some(cutoff)) = (
        path.parent(),
        std::time::SystemTime::now().checked_sub(KEEP_CONFIG),
    ) {
        prune(dir, cutoff);
    }
    let marker = reading_marker(&noyce_platform::noyce_home(), session_id);
    let _ = std::fs::remove_file(&marker);
    let reply = reply_port.and_then(|port| {
        if server.wsl {
            noyce_platform::wsl::windows_to_wsl_path(&marker.to_string_lossy())
                .map(ReplyHook::Shell)
        } else {
            Some(ReplyHook::Http(port))
        }
    });
    let written = path
        .parent()
        .is_some_and(|dir| std::fs::create_dir_all(dir).is_ok())
        && noyce_platform::write_private_file(
            &path,
            hook_settings(
                &server.command,
                launch_status_line(repo, &server.command).as_deref(),
                suggestions,
                reply.as_ref(),
            )
            .to_string()
            .as_bytes(),
        )
        .is_ok();
    if !written {
        tracing::warn!(
            "approval cards not attached: the launch settings file could not be written"
        );
    }
    written
}

/// `--settings <file>` for a launch whose hook file [`prepare_approval_hook`] wrote.
fn approval_hook_launch(session_id: &str, repo: &Path) -> Vec<String> {
    let path = hook_settings_path(&noyce_platform::noyce_home(), session_id);
    if !path.is_file() {
        return Vec::new();
    }
    let shown = if crate::wsl::target(repo).is_some() {
        noyce_platform::wsl::windows_to_wsl_path(&path.to_string_lossy())
    } else {
        Some(path.to_string_lossy().into_owned())
    };
    shown.map_or_else(Vec::new, |shown| vec!["--settings".to_owned(), shown])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(wsl: bool) -> ToolServer {
        ToolServer {
            command: r"C:\Program Files\Noyce\noyce-hook.exe".into(),
            session_id: "host-1".into(),
            wsl,
        }
    }

    #[test]
    fn opencode_gets_its_own_inline_config_with_the_session_env() {
        let mut env = vec![("WSLENV".to_owned(), "NOYCE_HOST_SESSION_ID".to_owned())];
        add_opencode_env(&mut env, true, &server(true).opencode_config());
        let config: Value = serde_json::from_str(&env[1].1).expect("json");
        assert_eq!(env[1].0, OPENCODE_CONFIG_ENV);
        let entry = &config["mcp"][MCP_KEY];
        assert_eq!(entry["type"], "local");
        assert_eq!(entry["command"][1], "mcp-server");
        assert_eq!(entry["environment"][SESSION_ENV], "host-1");
        assert_eq!(entry["timeout"], 400_000, "long enough for a yes");
        assert_eq!(env[0].1, "NOYCE_HOST_SESSION_ID:OPENCODE_CONFIG_CONTENT");
        let mut plain = Vec::new();
        add_opencode_env(&mut plain, false, &server(false).opencode_config());
        assert_eq!(plain.len(), 1);
    }

    #[test]
    fn cli_profile_mcp_options_are_checked_and_off_means_nothing() {
        assert!(valid_mcp_flag("--mcp-config"));
        assert!(valid_mcp_flag("-m"));
        for bad in ["", "--", "mcp", "--a b", "--x=1", "---"] {
            assert!(!valid_mcp_flag(bad), "{bad}");
        }
        let parsed: GenericMcp =
            serde_json::from_str(r#"{"kind":"config_flag","flag":"--mcp-config"}"#).expect("json");
        assert_eq!(parsed, GenericMcp::ConfigFlag("--mcp-config".into()));
        assert_eq!(GenericMcp::default(), GenericMcp::Unknown);
        assert!(!GENERIC_NO_TOOLS.contains('\u{2014}'));
    }

    #[test]
    fn only_lazy_agents_with_tools_get_the_first_prompt_note() {
        assert!(first_prompt_note("claude", Some(MCP_KEY)).is_none());
        assert!(first_prompt_note("codex", Some(MCP_KEY)).is_none());
        assert!(first_prompt_note("opencode", Some(MCP_KEY)).is_none());
        assert!(first_prompt_note("antigravity", None).is_none());
        assert!(first_prompt_note("agy", Some(MCP_KEY)).is_some());
    }

    #[test]
    fn the_antigravity_note_names_every_tool_and_is_hidden_from_display() {
        let jake = first_prompt_note("antigravity", Some(JAKE_KEY)).expect("note");
        assert!(
            jake.contains("`noyce-jake`") && !jake.contains("`noyce`"),
            "{jake}"
        );
        let note = first_prompt_note("antigravity", Some(MCP_KEY)).expect("note");
        for &name in TOOL_NAMES {
            assert!(note.contains(name), "{name}");
        }
        assert!(!note.contains('\u{2014}'));
        let prompt = format!("{note}\n\nCheck my limits");
        assert_eq!(
            noyce_core::redact::clean_user_text(&prompt),
            "Check my limits"
        );
        assert_eq!(
            noyce_core::chat_title::title_from_prompt(&prompt).as_deref(),
            Some("Check my limits")
        );
    }

    #[test]
    fn claude_gets_an_mcp_config_file_only_when_on_and_not_already_registered() {
        let s = server(false);
        let mut seen = None;
        let args = launch_args(true, "claude", Some(&s), false, |config| {
            seen = Some(config.clone());
            Some("/data/agent-tools/host-1.json".into())
        });
        assert_eq!(args, ["--mcp-config", "/data/agent-tools/host-1.json"]);
        assert!(!args.iter().any(|a| a == "--strict-mcp-config"));
        let entry = &seen.expect("config")["mcpServers"]["noyce"];
        assert_eq!(entry["command"], s.command);
        assert_eq!(entry["args"], json!(["mcp-server"]));
        assert_eq!(entry["env"][SESSION_ENV], "host-1");
        assert!(entry["env"].get("WSLENV").is_none());

        let writes = std::cell::Cell::new(0);
        let write = |_: &Value| {
            writes.set(writes.get() + 1);
            Some("x".to_owned())
        };
        assert!(launch_args(false, "claude", Some(&s), false, write).is_empty());
        assert!(launch_args(true, "claude", Some(&s), true, write).is_empty());
        assert_eq!(
            writes.get(),
            0,
            "no config file when off or already registered"
        );
    }

    #[test]
    fn an_agent_of_jakes_gets_no_tools_but_noyces() {
        assert_eq!(only_noyce_args("claude-code", &[]), ["--strict-mcp-config"]);
        let codex = only_noyce_args("codex", &["my mail".into(), "a.b".into()]);
        for off in [
            "features.apps=false",
            "features.plugins=false",
            r#"mcp_servers={"my mail"={enabled=false},"a.b"={enabled=false}}"#,
        ] {
            assert!(codex.iter().any(|arg| arg == off), "{off}: {codex:?}");
        }
        let given = json!({"provider": {"x": {}}, "mcp": {"mail": {"type": "local"}}});
        let ours = json!({"mcp": {"noyce": {"type": "local"}}});
        let opencode = only_noyce_opencode(Some(given), ours, vec!["files".into()]);
        assert_eq!(
            opencode,
            json!({"provider": {"x": {}}, "mcp": {
                "noyce": {"type": "local"}, "mail": {"enabled": false}, "files": {"enabled": false}
            }})
        );
        assert!(!only_noyce(&[]));
        assert!(only_noyce(&[(ONLY_NOYCE_TOOLS_ENV.into(), "1".into())]));
    }

    /// Codex applies `-c` in order, and a whole table takes the place of what was set in it: with
    /// the list last, Noyce's own server was gone and Codex did not start (0.179).
    #[test]
    fn the_servers_left_out_do_not_take_noyces_with_them() {
        let own = ["rea".to_owned()];
        let args = codex_root_args(Some(&server(false)), &[], Some(&own));
        let at = |part: &str| args.iter().position(|arg| arg.starts_with(part));
        let list = at("mcp_servers={").expect("the list");
        assert!(at("mcp_servers.noyce.command=").expect("Noyce's") > list);
        let plan = ["-c".to_owned(), "mcp_servers.mail.command=\"m\"".to_owned()];
        let args = codex_root_args(Some(&server(false)), &plan, None);
        assert!(!args.iter().any(|arg| arg.starts_with("mcp_servers={")));
        assert_eq!(args[args.len() - 2..], plan);
    }

    #[test]
    fn codex_asks_before_noyce_tools_unless_the_project_is_trusted() {
        for level in ["edits", "full"] {
            let args = codex_tool_trust(&crate::project_trust_args("codex", level));
            assert_eq!(args.len(), 2, "{level}");
        }
        assert!(codex_tool_trust(&crate::project_trust_args("codex", "ask")).is_empty());
        let unattended = crate::unattended_args("codex", "commands");
        assert!(codex_tool_trust(&unattended).is_empty());
    }

    #[test]
    fn codex_gets_config_overrides_only_when_on() {
        let s = server(false);
        let args = launch_args(true, "codex", Some(&s), false, |_| None);
        assert_eq!(
            args,
            [
                "-c",
                r#"mcp_servers.noyce.command="C:\\Program Files\\Noyce\\noyce-hook.exe""#,
                "-c",
                r#"mcp_servers.noyce.args=["mcp-server"]"#,
                "-c",
                r#"mcp_servers.noyce.env={NOYCE_HOST_SESSION_ID="host-1"}"#,
                "-c",
                "mcp_servers.noyce.tool_timeout_sec=400",
            ]
        );
        assert!(launch_args(false, "codex", Some(&s), false, |_| None).is_empty());
        // Codex has no duplicate to avoid: the override replaces a same-named entry.
        assert_eq!(launch_args(true, "codex", Some(&s), true, |_| None), args);
    }

    #[test]
    fn opencode_is_held_to_talking_or_reading() {
        let locked = |key: &str, level: &str| {
            let mut env = vec![(key.to_owned(), level.to_owned())];
            // Also where Noyce's own tools cannot be attached.
            extend_opencode_env(&mut env, "host-1", Path::new("/nowhere"));
            let config = env.iter().find(|(key, _)| key == OPENCODE_CONFIG_ENV)?;
            let config: Value = serde_json::from_str(&config.1).unwrap();
            config.get("permission").cloned()
        };
        let talks = locked(crate::PROJECT_TRUST_ENV, crate::TALK).unwrap();
        assert_eq!(
            (&talks["bash"], &talks["edit"]),
            (&json!("deny"), &json!("deny"))
        );
        let reads = locked(crate::UNATTENDED_ENV, "read").unwrap();
        assert_eq!(reads["bash"], "deny");
        assert_eq!(
            reads["edit"].to_string(),
            r#"{"*":"deny",".noyce/automation/REPORT.md":"allow"}"#,
            "the last rule that fits counts"
        );
        assert_eq!(locked(crate::UNATTENDED_ENV, "commands"), None);
    }

    #[test]
    fn an_agent_that_only_talks_has_no_terminal() {
        for agent in ["claude-code", "codex", "antigravity"] {
            let args = crate::project_trust_args(agent, crate::TALK).join(" ");
            for word in [
                "Bash",
                "workspace-write",
                "accept",
                "on-request",
                "dangerously",
            ] {
                assert!(!args.contains(word), "{agent}: {args}");
            }
            assert!(args.contains("noyce"), "{agent}: {args}");
        }
    }

    #[test]
    fn codex_tells_the_server_where_noyce_keeps_its_data() {
        let at = Path::new("/data/noyce");
        assert!(
            server(false).codex_args_at(Some(at))[5]
                .ends_with(r#"env={NOYCE_HOST_SESSION_ID="host-1", NOYCE_HOME="/data/noyce"}"#)
        );
        // The Windows engine a WSL agent starts keeps its own environment.
        assert!(!server(true).codex_args_at(Some(at))[5].contains("NOYCE_HOME"));
    }

    #[test]
    fn fails_open_without_a_server_or_a_config_file() {
        assert!(launch_args(true, "claude", None, false, |_| Some("x".into())).is_empty());
        assert!(launch_args(true, "codex", None, false, |_| None).is_empty());
        assert!(launch_args(true, "claude", Some(&server(false)), false, |_| None).is_empty());
        assert!(server_for("host-1", Path::new("."), None).is_none());
        assert!(
            server_for(
                "host-1",
                Path::new(r"\\wsl.localhost\Ubuntu\home\a\p"),
                Some(Path::new("/opt/noyce/noyce"))
            )
            .is_none(),
            "a WSL agent cannot run an engine off a Windows drive"
        );
    }

    #[test]
    fn stale_config_files_are_pruned_and_fresh_ones_kept() {
        let home = tempfile::tempdir().expect("home");
        let old = config_path(home.path(), "old-host");
        let fresh = config_path(home.path(), "fresh-host");
        std::fs::create_dir_all(old.parent().expect("dir")).expect("dir");
        std::fs::write(&old, "{}").expect("old");
        std::fs::write(&fresh, "{}").expect("fresh");
        let now = std::time::SystemTime::now();
        std::fs::File::options()
            .write(true)
            .open(&old)
            .expect("open")
            .set_modified(now - KEEP_CONFIG - std::time::Duration::from_secs(60))
            .expect("age");
        prune(old.parent().expect("dir"), now - KEEP_CONFIG);
        assert!(!old.exists());
        assert!(fresh.exists());
        // The folder of an Antigravity launch goes the same way.
        let folder = agy_folder(home.path(), "agy-host");
        std::fs::create_dir_all(folder.join(".agents")).expect("folder");
        prune(old.parent().expect("dir"), now - KEEP_CONFIG);
        assert!(folder.exists());
        prune(
            old.parent().expect("dir"),
            now + std::time::Duration::from_secs(60),
        );
        assert!(!folder.exists());
    }

    #[test]
    fn launched_agents_know_their_chat_and_wsl_forwards_it() {
        assert_eq!(
            launch_env("host-1", false, Some("X")),
            [(SESSION_ENV.to_owned(), "host-1".to_owned())]
        );
        let wslenv = |forwarded| launch_env("host-1", true, forwarded)[1].1.clone();
        assert_eq!(wslenv(None), SESSION_ENV);
        assert_eq!(wslenv(Some("")), SESSION_ENV);
        assert_eq!(
            wslenv(Some("USERPROFILE/p")),
            "USERPROFILE/p:NOYCE_HOST_SESSION_ID"
        );
        assert_eq!(
            wslenv(Some("NOYCE_HOST_SESSION_ID:A")),
            "NOYCE_HOST_SESSION_ID:A"
        );
    }

    fn managed() -> crate::mcp_servers::Plan {
        let mut plan = crate::mcp_servers::Plan::default();
        plan.claude.insert(
            "github".into(),
            json!({"type": "stdio", "command": "npx", "args": [], "env": {}}),
        );
        plan.codex_args = vec!["-c".into(), r#"mcp_servers.github.command="npx""#.into()];
        plan
    }

    #[test]
    fn claude_gets_one_config_file_with_noyce_tools_and_managed_servers() {
        let s = server(false);
        let plan = managed();
        let mut seen = None;
        let args = launch_args_with(true, "claude", Some(&s), false, &plan, |config| {
            seen = Some(config.clone());
            Some("/data/agent-tools/host-1.json".into())
        });
        assert_eq!(args, ["--mcp-config", "/data/agent-tools/host-1.json"]);
        let servers = seen.expect("config")["mcpServers"].clone();
        assert!(servers.get("noyce").is_some() && servers.get("github").is_some());

        // Tools off, or Claude already lists Noyce: the managed servers still go in.
        for (enabled, has_it) in [(false, false), (true, true)] {
            let mut seen = None;
            let args = launch_args_with(enabled, "claude", Some(&s), has_it, &plan, |config| {
                seen = Some(config.clone());
                Some("x".into())
            });
            assert_eq!(args, ["--mcp-config", "x"]);
            let servers = seen.expect("config")["mcpServers"].clone();
            assert!(servers.get("noyce").is_none(), "{servers}");
            assert!(servers.get("github").is_some());
        }
        // Nothing to attach: no file.
        let empty = crate::mcp_servers::Plan::default();
        assert!(
            launch_args_with(false, "claude", Some(&s), false, &empty, |_| Some(
                "x".into()
            ))
            .is_empty()
        );
    }

    #[test]
    fn codex_gets_noyce_and_managed_overrides() {
        let s = server(false);
        let plan = managed();
        let args = launch_args_with(true, "codex", Some(&s), false, &plan, |_| None);
        assert_eq!(args.len(), 10);
        assert_eq!(args[8..], plan.codex_args[..]);
        assert_eq!(
            launch_args_with(false, "codex", Some(&s), false, &plan, |_| None),
            plan.codex_args
        );
        assert!(
            launch_args_with(true, "opencode", Some(&s), false, &plan, |_| Some(
                "x".into()
            ))
            .is_empty()
        );
    }

    #[test]
    fn other_agents_get_nothing() {
        let s = server(false);
        for agent in ["agy", "antigravity", "opencode", "generic-cli:x"] {
            assert!(launch_args(true, agent, Some(&s), false, |_| Some("x".into())).is_empty());
        }
    }

    /// Antigravity's own MCP config with one `noyce` entry.
    fn agy_list(entry: &Value) -> String {
        json!({"mcpServers": {"mine": {"command": "node"}, "noyce": entry}}).to_string()
    }

    #[test]
    fn antigravity_gets_its_tools_with_the_launch_in_a_folder_of_noyces() {
        let s = server(false);
        // No `noyce` in its own config, or one that cannot be read: the launch brings it.
        let lists = [
            None,
            Some("{}"),
            Some("not json"),
            Some(r#"{"mcpServers":[]}"#),
        ];
        for list in lists {
            let how = antigravity_tools(list, &s.command);
            assert_eq!(how.name(), "noyce", "{list:?}");
            assert!(!how.refuses_listed());
            let mut args = vec!["--model".to_owned(), "m".to_owned()];
            let mut seen = None;
            assert!(antigravity_args(&mut args, &s, how, |config| {
                seen = Some(config.clone());
                Some("/data/agent-tools/host-1".into())
            }));
            // The folder is the only thing said to the agent: no settings, none of its files.
            assert_eq!(args[2..], ["--add-dir", "/data/agent-tools/host-1"]);
            let entry = seen.expect("config")["mcpServers"]["noyce"].clone();
            assert_eq!(entry["command"], s.command);
            assert_eq!(entry["args"], json!(["mcp-server"]));
            assert_eq!(entry["env"], json!({SESSION_ENV: "host-1"}));
            assert_eq!(entry["timeoutSeconds"], 400, "long enough for a yes");
        }
        // The list could not be saved: the agent starts as it would without Noyce.
        let mut args = vec!["--model".to_owned()];
        let how = antigravity_tools(None, &s.command);
        assert!(!antigravity_args(&mut args, &s, how, |_| None));
        assert_eq!(args, ["--model"]);
        // It lives in Noyce's data folder, beside the Claude config of a launch.
        let folder = agy_folder(Path::new("/data"), "host-1");
        assert_eq!(folder, Path::new("/data/agent-tools/host-1"));
        assert_ne!(folder, config_path(Path::new("/data"), "host-1"));
    }

    #[test]
    fn antigravity_tools_are_not_there_twice_and_this_noyces_win() {
        let s = server(false);
        // Its own config already starts this program: nothing is added or written.
        let same = agy_list(&json!({"command": s.command, "args": ["mcp-server"]}));
        let how = antigravity_tools(Some(&same), &s.command);
        assert_eq!(how, AgyTools::Listed);
        assert_eq!(how.name(), "noyce");
        let mut args = vec!["--model".to_owned()];
        let mut wrote = false;
        assert!(antigravity_args(&mut args, &s, how, |_| {
            wrote = true;
            None
        }));
        assert!(!wrote);
        assert_eq!(args, ["--model"]);

        // It starts another Noyce (the installed one, and this is a development build): this
        // launch's comes under a name of its own and the other is refused for the launch.
        let other = agy_list(&json!({"command": HOOK, "args": ["mcp-server"], "disabled": true}));
        let how = antigravity_tools(Some(&other), &s.command);
        assert_eq!(how.name(), LAUNCH_KEY);
        assert!(how.refuses_listed());
        let mut args = Vec::new();
        let mut seen = None;
        assert!(antigravity_args(&mut args, &s, how, |config| {
            seen = Some(config.clone());
            Some("dir".into())
        }));
        assert_eq!(
            args,
            [
                "--add-dir",
                "dir",
                "--settings",
                r#"{"permissions":{"deny":["mcp(noyce/*)"]}}"#
            ]
        );
        let servers = seen.expect("config")["mcpServers"].clone();
        assert_eq!(servers[LAUNCH_KEY]["command"], s.command);
        assert!(servers.get("noyce").is_none(), "one server, not two");

        // A `noyce` the person made for something else is theirs: it is not refused.
        let theirs = agy_list(&json!({"command": "node", "args": ["mine.js"]}));
        let how = antigravity_tools(Some(&theirs), &s.command);
        assert_eq!(how.name(), LAUNCH_KEY);
        assert!(!how.refuses_listed());
        let mut args = Vec::new();
        assert!(antigravity_args(&mut args, &s, how, |_| Some("dir".into())));
        assert_eq!(args, ["--add-dir", "dir"]);
    }

    #[test]
    fn refusing_another_noyce_joins_the_settings_the_launch_already_has() {
        let s = server(false);
        let how = AgyTools::Launch {
            name: LAUNCH_KEY,
            refuse_listed: true,
        };
        let settings_of = |given: Vec<String>| {
            let mut args = given;
            assert!(antigravity_args(&mut args, &s, how, |_| Some("dir".into())));
            let named: Vec<_> = args.iter().filter(|arg| *arg == "--settings").collect();
            assert_eq!(named.len(), 1, "agy reads one only: {args:?}");
            let at = args.iter().position(|arg| arg == "--settings").expect("it");
            serde_json::from_str::<Value>(&args[at + 1]).expect("json")
        };
        // Jake may use Noyce's tools without a question: that goes to this launch's.
        let talk = settings_of(crate::talk_args("agy"));
        assert_eq!(
            talk["permissions"]["deny"],
            json!(["command(*)", "write_file(*)", "mcp(noyce/*)"])
        );
        assert_eq!(talk["permissions"]["allow"], json!(["mcp(noyce-launch/*)"]));
        // Another setting of the launch stays.
        let sandboxed = settings_of(crate::unattended_args("agy", "commands"));
        assert_eq!(sandboxed["toolPermission"], "proceed-in-sandbox");
        assert_eq!(sandboxed["permissions"]["deny"], json!(["mcp(noyce/*)"]));
        // A settings file is not Noyce's to change.
        let mut args = vec!["--settings".to_owned(), r"C:\mine\agy.json".to_owned()];
        assert!(antigravity_args(&mut args, &s, how, |_| Some("dir".into())));
        assert_eq!(
            args,
            ["--settings", r"C:\mine\agy.json", "--add-dir", "dir"]
        );
    }

    #[test]
    fn wsl_agents_run_the_engine_through_interop_and_forward_the_session() {
        let s = server_for(
            "host-1",
            Path::new(r"\\wsl.localhost\Ubuntu\home\a\p"),
            Some(Path::new(r"C:\Program Files\Noyce\noyce.exe")),
        )
        .expect("server");
        assert_eq!(s.command, "/mnt/c/Program Files/Noyce/noyce.exe");
        assert!(s.wsl);
        assert_eq!(
            s.claude_config()["mcpServers"]["noyce"]["env"]["WSLENV"],
            SESSION_ENV
        );
        assert!(s.codex_args()[5].contains(r#"WSLENV="NOYCE_HOST_SESSION_ID""#));
    }

    const HOOK: &str = r"C:\N\noyce-hook.exe";

    #[test]
    fn antigravity_entry_is_added_to_an_empty_or_missing_server_list() {
        for text in ["", "  \n", "{}"] {
            let out = edit_antigravity_config(text, Some(HOOK))
                .expect("ok")
                .expect("changed");
            let value: Value = serde_json::from_str(&out).expect("json");
            assert_eq!(
                value,
                json!({"mcpServers": {"noyce": {
                    "command": HOOK, "args": ["mcp-server"], "timeoutSeconds": 400
                }}})
            );
        }
    }

    #[test]
    fn antigravity_edit_keeps_other_entries_and_keys() {
        let text = r#"{"theme":"x","mcpServers":{"fs":{"command":"npx","args":["-y","fs"],"disabled":true}}}"#;
        let added = edit_antigravity_config(text, Some(HOOK))
            .expect("ok")
            .expect("changed");
        let value: Value = serde_json::from_str(&added).expect("json");
        assert_eq!(value["theme"], "x");
        assert_eq!(value["mcpServers"]["fs"]["disabled"], true);
        assert_eq!(value["mcpServers"]["noyce"]["command"], HOOK);
        // Idempotent, then removed without touching the rest.
        assert_eq!(edit_antigravity_config(&added, Some(HOOK)), Ok(None));
        let removed = edit_antigravity_config(&added, None)
            .expect("ok")
            .expect("changed");
        assert_eq!(
            serde_json::from_str::<Value>(&removed).expect("json"),
            serde_json::from_str::<Value>(text).expect("json")
        );
        assert_eq!(edit_antigravity_config(&removed, None), Ok(None));
    }

    #[test]
    fn antigravity_edit_updates_our_path_but_never_a_foreign_noyce_entry() {
        let ours = r#"{"mcpServers":{"noyce":{"command":"C:\\old\\noyce.exe","args":["mcp-server"],"disabled":true}}}"#;
        let moved = edit_antigravity_config(ours, Some(HOOK))
            .expect("ok")
            .expect("changed");
        let value: Value = serde_json::from_str(&moved).expect("json");
        assert_eq!(value["mcpServers"]["noyce"]["command"], HOOK);
        assert_eq!(
            value["mcpServers"]["noyce"]["disabled"], true,
            "the person's choice stays"
        );
        assert_eq!(value["mcpServers"]["noyce"]["timeoutSeconds"], 400);
        let own = moved.replace("400", "-1");
        assert_eq!(edit_antigravity_config(&own, Some(HOOK)), Ok(None));
        let foreign = r#"{"mcpServers":{"noyce":{"command":"node","args":["mine.js"]}}}"#;
        assert_eq!(edit_antigravity_config(foreign, Some(HOOK)), Ok(None));
        assert_eq!(edit_antigravity_config(foreign, None), Ok(None));
    }

    #[test]
    fn malformed_antigravity_config_is_left_alone() {
        for text in ["{not json", "[]", r#"{"mcpServers":[]}"#] {
            assert!(edit_antigravity_config(text, Some(HOOK)).is_err(), "{text}");
        }
        let dir = tempfile::tempdir().expect("dir");
        let path = antigravity_config(dir.path());
        std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        std::fs::write(&path, "{not json").expect("write");
        sync_antigravity_file(&path, Some(HOOK));
        assert_eq!(std::fs::read_to_string(&path).expect("read"), "{not json");
        // A missing file is created to add the entry, and nothing is created to remove it.
        let other = tempfile::tempdir().expect("dir");
        sync_antigravity_file(&antigravity_config(other.path()), None);
        assert!(!antigravity_config(other.path()).exists());
        sync_antigravity_file(&antigravity_config(other.path()), Some(HOOK));
        let written = std::fs::read_to_string(antigravity_config(other.path())).expect("read");
        assert!(written.contains("mcp-server"));
    }

    #[test]
    fn wsl_antigravity_config_lives_in_the_distro_home() {
        let config = antigravity_config_for(Path::new(r"\\wsl.localhost\Ubuntu\home\me\proj"))
            .expect("home");
        assert!(config.ends_with(Path::new("home/me/.gemini/config/mcp_config.json")));
        assert!(antigravity_config_for(Path::new(r"\\wsl.localhost\Ubuntu\srv\proj")).is_none());
    }

    /// Nobody reads the chat: the shell ends at once and Noyce is never started.
    #[cfg(unix)]
    #[test]
    fn the_hook_for_the_reply_starts_noyce_only_while_someone_reads() {
        use std::io::Write as _;
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().expect("dir");
        let marker = reading_marker(dir.path(), "chat it's");
        std::fs::create_dir_all(marker.parent().expect("parent")).expect("folder");
        let (program, heard) = (dir.path().join("my noyce"), dir.path().join("heard"));
        let script = format!(
            "#!/bin/sh\n{{ echo \"$@\"; cat; }} > '{}'\n",
            heard.display()
        );
        std::fs::write(&program, script).expect("program");
        let runnable = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(&program, runnable).expect("runnable");
        let program = program.to_string_lossy();
        let reply = ReplyHook::Shell(marker.to_string_lossy().into_owned());
        let settings = hook_settings(&program, None, false, Some(&reply));
        let hook = &settings["hooks"]["MessageDisplay"][0]["hooks"][0];
        assert_eq!(hook["async"], true);
        let args: Vec<&str> = hook["args"]
            .as_array()
            .expect("args")
            .iter()
            .filter_map(Value::as_str)
            .collect();
        let run = || {
            let mut child = std::process::Command::new(hook["command"].as_str().expect("command"))
                .args(&args)
                .stdin(std::process::Stdio::piped())
                .spawn()
                .expect("spawn");
            // The shell may be gone before it is written to.
            let _ = child.stdin.take().expect("stdin").write_all(b"piece");
            assert!(child.wait().expect("wait").success());
        };
        run();
        assert!(!heard.exists());
        std::fs::write(&marker, "").expect("marker");
        run();
        let heard = std::fs::read_to_string(&heard).expect("heard");
        assert_eq!(heard, format!("hook {LAUNCH_HOOK_ARG}\npiece"));
    }

    #[test]
    fn only_a_claude_that_knows_the_hook_for_the_reply_gets_it() {
        for (version, tells) in [
            ("2.1.358 (Claude Code)\n", true),
            ("2.1.152 (Claude Code)", true),
            ("2.1.150 (Claude Code)", false),
            ("1.9.999", false),
            ("3.0.0", true),
            ("", false),
            ("claude: not found", false),
        ] {
            assert_eq!(version_from(version, TELLS_REPLY), tells, "{version}");
        }
    }

    #[test]
    fn only_a_codex_known_to_call_a_server_directly_is_told_to() {
        for (version, knows) in [
            ("codex-cli 0.179.0\n", true),
            ("codex-cli 0.180.1", true),
            ("codex-cli 1.0.0", true),
            ("codex-cli 0.178.0", false),
            ("codex-cli 0.179.0-alpha.1", false),
            ("", false),
        ] {
            assert_eq!(version_from(version, CALLS_DIRECTLY), knows, "{version}");
        }
    }

    #[test]
    fn codex_gets_the_desktop_tool_once_and_under_its_own_server() {
        let s = server(false);
        let args = s.codex_desktop_args(&[]);
        let values: Vec<&str> = args.iter().skip(1).step_by(2).map(String::as_str).collect();
        assert!(args.iter().step_by(2).all(|flag| flag == "-c"));
        assert_eq!(
            values,
            [
                r#"mcp_servers.noyce_desktop.command="C:\\Program Files\\Noyce\\noyce-hook.exe""#,
                r#"mcp_servers.noyce_desktop.args=["mcp-server"]"#,
                r#"mcp_servers.noyce_desktop.env={NOYCE_HOST_SESSION_ID="host-1"}"#,
                "mcp_servers.noyce_desktop.tool_timeout_sec=400",
                r#"mcp_servers.noyce_desktop.enabled_tools=["noyce_desktop"]"#,
                r#"mcp_servers.noyce.disabled_tools=["noyce_desktop"]"#,
                r#"features.code_mode.direct_only_tool_namespaces=["mcp__noyce_desktop"]"#,
            ]
        );
        // Called without asking only where Noyce's other tools are.
        let trusted = codex_tool_trust(&crate::project_trust_args("codex", "edits"));
        assert!(!trusted.is_empty());
        assert_eq!(
            s.codex_desktop_args(&trusted).last().map(String::as_str),
            Some(r#"mcp_servers.noyce_desktop.default_tools_approval_mode="approve""#)
        );
    }

    /// Asking takes a third of a second in WSL, so a chat start does it once a day.
    #[cfg(unix)]
    #[tokio::test]
    async fn only_a_yes_about_the_hook_for_the_reply_is_remembered() {
        let dir = tempfile::tempdir().expect("dir");
        let ask = async |name: &str, version: &str| {
            let (script, log) = (
                dir.path().join(name),
                dir.path().join(format!("{name}.log")),
            );
            let text = format!("echo asked >> '{}'; echo '{version}'", log.display());
            std::fs::write(&script, text).expect("script");
            let mut command = std::process::Command::new("/bin/sh");
            command.arg(&script);
            let yes = says_it_is(TELLS_REPLY, command).await;
            let asked = std::fs::read_to_string(&log).map_or(0, |log| log.lines().count());
            (yes, asked)
        };
        assert_eq!(ask("new", "2.1.358 (Claude Code)").await, (true, 1));
        assert_eq!(ask("new", "2.1.358 (Claude Code)").await, (true, 1));
        // Another program (or distro) is asked for itself, and a "no" every time.
        assert_eq!(ask("old", "2.1.139 (Claude Code)").await, (false, 1));
        assert_eq!(ask("old", "2.1.139 (Claude Code)").await, (false, 2));
        assert_eq!(ask("old", "2.1.152 (Claude Code)").await, (true, 3));
        // A day later the "yes" is asked for again.
        for (_, at) in TELLING.lock().expect("known").iter_mut() {
            *at -= YES_HOLDS;
        }
        assert_eq!(ask("new", "2.1.139 (Claude Code)").await, (false, 2));
    }

    #[test]
    fn launch_hook_settings_hold_only_the_marked_hooks() {
        let settings = hook_settings(r"C:\N\noyce-hook.exe", None, false, None);
        assert_eq!(settings["hooks"].as_object().expect("hooks").len(), 1);
        let reply = ReplyHook::Http(41738);
        let settings = hook_settings(r"C:\N\noyce-hook.exe", None, false, Some(&reply));
        assert!(settings.get("statusLine").is_none());
        let hooks = settings["hooks"].as_object().expect("hooks");
        assert_eq!(hooks.len(), 2);
        // Claude waits for the one that hears the reply before it draws: 50 ms at the most. The
        // file names the variable, never the token.
        let writing = &settings["hooks"]["MessageDisplay"][0]["hooks"][0];
        assert_eq!(writing["type"], "http");
        assert_eq!(writing["url"], "http://127.0.0.1:41738/reply-hook");
        assert_eq!(writing["timeout"], 0.05);
        assert_eq!(
            writing["headers"]["Authorization"],
            "Bearer $NOYCE_REPLY_TOKEN"
        );
        assert_eq!(writing["allowedEnvVars"], json!([REPLY_TOKEN_ENV]));
        let handler = &settings["hooks"]["PermissionRequest"][0]["hooks"][0];
        assert_eq!(handler["command"], r"C:\N\noyce-hook.exe");
        assert_eq!(handler["args"], json!(["hook", LAUNCH_HOOK_ARG]));
        assert_eq!(handler["timeout"], noyce_core::approval::HOOK_TIMEOUT_SECS);
        assert_eq!(handler["onFailure"], "continue");
        let home = Path::new("/data");
        assert_eq!(
            hook_settings_path(home, "host-1"),
            home.join("agent-hooks").join("host-1.json")
        );
    }

    #[test]
    fn suggested_messages_have_their_own_launch_hook() {
        let settings = hook_settings("/opt/noyce/noyce-hook", None, true, None);
        assert_eq!(settings["hooks"].as_object().expect("hooks").len(), 2);
        let handler = &settings["hooks"]["SubagentStop"][0]["hooks"][0];
        assert_eq!(handler["command"], "/opt/noyce/noyce-hook");
        assert_eq!(handler["args"], json!(["hook", LAUNCH_HOOK_ARG]));
        assert_eq!(handler["onFailure"], "continue");
    }

    /// One test for the setting: it is shared by the process, so its states are tried in turn.
    #[test]
    fn suggested_messages_follow_the_setting_and_the_persons_own_choice() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (user, repo) = (dir.path().join("user"), dir.path().join("repo"));
        std::fs::create_dir_all(&user).expect("user");
        std::fs::create_dir_all(repo.join(".claude")).expect("repo");
        let profile = ("CLAUDE_CONFIG_DIR".to_owned(), user.display().to_string());
        let with = |extra: &[(&str, &str)]| {
            let mut env = vec![profile.clone()];
            env.extend(
                extra
                    .iter()
                    .map(|(k, v)| ((*k).to_owned(), (*v).to_owned())),
            );
            suggestions_for("claude", &repo, &env)
        };
        assert_eq!(with(&[]), None, "an unknown setting changes nothing");
        set_suggestions(true);
        assert_eq!(with(&[]), Some(true));
        assert_eq!(with(&[(SUGGESTIONS_ENV, "true")]), Some(true));
        assert_eq!(with(&[(SUGGESTIONS_ENV, "false")]), None);
        // Nobody reads the box of a run nobody watches, or of Jake's agent.
        assert_eq!(with(&[(crate::UNATTENDED_ENV, "edits")]), None);
        assert_eq!(with(&[(ONLY_NOYCE_TOOLS_ENV, "1")]), None);
        for agent in ["codex", "agy", "antigravity", "opencode", "generic-cli"] {
            assert_eq!(suggestions_for(agent, &repo, &[]), None, "{agent}");
        }
        // Turned off in Claude Code: by the person, in the project, or in a settings `env` block.
        let off = r#"{"promptSuggestionEnabled":false}"#;
        let by_env = format!(r#"{{"env":{{"{SUGGESTIONS_ENV}":"false"}}}}"#);
        for (file, text) in [
            (user.join("settings.json"), off),
            (repo.join(".claude").join("settings.json"), off),
            (
                repo.join(".claude").join("settings.local.json"),
                by_env.as_str(),
            ),
            (user.join("settings.json"), "{unreadable"),
        ] {
            std::fs::write(&file, text).expect("write");
            assert_eq!(with(&[]), None, "{} {text}", file.display());
            std::fs::remove_file(&file).expect("remove");
        }
        std::fs::write(
            user.join("settings.json"),
            r#"{"promptSuggestionEnabled":true}"#,
        )
        .expect("write");
        assert_eq!(with(&[]), Some(true));
        // Off in Noyce: no request is spent on a message nobody sees.
        set_suggestions(false);
        assert_eq!(with(&[]), Some(false));
        assert_eq!(suggestions_for("codex", &repo, &[]), None);
        SUGGESTIONS.store(UNKNOWN, Ordering::Relaxed);
    }

    #[test]
    fn launch_status_line_is_passed_only_when_the_place_sets_none() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (user, repo) = (dir.path().join("user"), dir.path().join("repo"));
        std::fs::create_dir_all(&user).expect("user");
        std::fs::create_dir_all(repo.join(".claude")).expect("repo");
        let program = "/opt/noyce/bin/noyce";
        assert_eq!(
            status_line_for(&repo, &user, program, Some("wsl:Ubuntu")).as_deref(),
            Some("\"/opt/noyce/bin/noyce\" statusline --origin wsl:Ubuntu")
        );
        let line = status_line_for(&repo, &user, program, None);
        assert_eq!(line.as_deref(), Some("\"/opt/noyce/bin/noyce\" statusline"));
        let settings = hook_settings(program, line.as_deref(), false, None);
        assert_eq!(
            settings["statusLine"]["command"],
            line.as_deref().unwrap_or("")
        );
        // A temporary Noyce folder never ends up in a launch.
        assert!(status_line_for(&repo, &user, "/tmp/.mount_N/noyce", None).is_none());
        // The project's own status line is never hidden.
        let custom = r#"{"statusLine":{"type":"command","command":"my-line"}}"#;
        std::fs::write(repo.join(".claude").join("settings.local.json"), custom).expect("local");
        assert!(status_line_for(&repo, &user, program, None).is_none());
        std::fs::remove_file(repo.join(".claude").join("settings.local.json")).expect("rm");
        // Nor the user's; and settings Noyce cannot read count as set.
        std::fs::write(user.join("settings.json"), custom).expect("user");
        assert!(status_line_for(&repo, &user, program, None).is_none());
        std::fs::write(user.join("settings.json"), "{bad").expect("bad");
        assert!(status_line_for(&repo, &user, program, None).is_none());
    }

    #[test]
    fn the_launch_hook_flag_travels_into_wsl() {
        let mut env = vec![("WSLENV".to_owned(), "NOYCE_HOST_SESSION_ID".to_owned())];
        mark_launch_hook(&mut env);
        mark_launch_hook(&mut env);
        assert_eq!(
            env,
            [
                (
                    "WSLENV".to_owned(),
                    "NOYCE_HOST_SESSION_ID:NOYCE_LAUNCH_HOOK".to_owned()
                ),
                (LAUNCH_HOOK_ENV.to_owned(), "1".to_owned()),
            ]
        );
    }

    #[test]
    fn acp_entry_delivers_noyce_tools_per_launch() {
        let s = server(false);
        let entry = s.acp_entry();
        assert_eq!(entry["name"], "noyce");
        assert_eq!(entry["command"], s.command);
        assert_eq!(entry["args"], json!(["mcp-server"]));
        assert_eq!(
            entry["env"],
            json!([{"name": SESSION_ENV, "value": "host-1"}])
        );
    }

    #[test]
    fn existing_own_command_detects_different_noyce_install() {
        let ours = r#"{"mcpServers":{"noyce":{"command":"C:\\Program Files\\Noyce\\noyce-hook.exe","args":["mcp-server"]}}}"#;
        assert_eq!(
            existing_own_command(ours).as_deref(),
            Some(r"C:\Program Files\Noyce\noyce-hook.exe")
        );
        let foreign = r#"{"mcpServers":{"noyce":{"command":"node","args":["mine.js"]}}}"#;
        assert_eq!(existing_own_command(foreign), None);
    }

    #[test]
    fn isolated_or_dev_copy_never_touches_antigravity_global_config() {
        let dir = tempfile::tempdir().expect("dir");
        let path = antigravity_config(dir.path());
        std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        let original = r#"{"mcpServers":{"noyce":{"command":"C:\\Program Files\\Noyce\\noyce-hook.exe","args":["mcp-server"]},"user":{"command":"npx","args":["-y","fs"]}}}"#;
        std::fs::write(&path, original).expect("write");

        sync_antigravity_when(true, &path, Some(r"D:\test\noyce-hook.exe"));
        assert_eq!(std::fs::read_to_string(&path).expect("read"), original);

        let mut managed = serde_json::Map::new();
        managed.insert(
            "github".into(),
            json!({"command": "npx", "args": [], "noyceManaged": true}),
        );
        sync_antigravity_managed_when(true, &path, &managed);
        assert_eq!(std::fs::read_to_string(&path).expect("read"), original);

        sync_antigravity_when(true, &path, None);
        assert_eq!(std::fs::read_to_string(&path).expect("read"), original);
    }

    #[test]
    fn each_agents_config_path_and_per_launch_isolation_in_temp_dirs() {
        let home = tempfile::tempdir().expect("home");
        let locations = crate::mcp_servers::import::Locations::for_home(home.path());

        // Antigravity: ~/.gemini/config/mcp_config.json
        assert_eq!(
            locations.antigravity,
            home.path()
                .join(".gemini")
                .join("config")
                .join("mcp_config.json")
        );
        assert_eq!(antigravity_config(home.path()), locations.antigravity);

        // Claude Code: ~/.claude.json (or $CLAUDE_CONFIG_DIR/.claude.json)
        let claude_path = noyce_core::integration::claude_user_config_path(None, home.path());
        assert_eq!(claude_path, home.path().join(".claude.json"));
        let custom_claude_dir = home.path().join("custom-claude");
        assert_eq!(
            noyce_core::integration::claude_user_config_path(Some(&custom_claude_dir), home.path()),
            custom_claude_dir.join(".claude.json")
        );

        // Codex: $CODEX_HOME/config.toml, else ~/.codex/config.toml
        let env_dir = noyce_core::env::user_dir;
        assert_eq!(
            locations.codex,
            env_dir("CODEX_HOME")
                .unwrap_or_else(|| home.path().join(".codex"))
                .join("config.toml")
        );

        // OpenCode: $XDG_CONFIG_HOME/opencode/opencode.json(c), else ~/.config/opencode/...
        // (GitHub's Linux runners set XDG_CONFIG_HOME.)
        assert!(
            locations.opencode.contains(
                &env_dir("XDG_CONFIG_HOME")
                    .unwrap_or_else(|| home.path().join(".config"))
                    .join("opencode")
                    .join("opencode.json")
            )
        );

        // Gemini: ~/.gemini/settings.json
        assert_eq!(
            locations.gemini_settings,
            home.path().join(".gemini").join("settings.json")
        );

        // Launching Claude, Codex, OpenCode, or Gemini with per-launch config never writes global files.
        let s = server(false);
        let plan = managed();
        for agent in ["claude", "codex", "opencode", "gemini"] {
            let _ = launch_args_with(true, agent, Some(&s), false, &plan, |_| {
                Some(
                    config_path(home.path(), "host-1")
                        .to_string_lossy()
                        .into_owned(),
                )
            });
        }
        assert!(!claude_path.exists());
        // Checked under the temp home: CODEX_HOME or XDG_CONFIG_HOME may point at this machine's real
        // folders, which can already hold the user's own files.
        assert!(!home.path().join(".codex").join("config.toml").exists());
        assert!(!locations.gemini_settings.exists());
        for name in ["opencode.json", "opencode.jsonc"] {
            assert!(
                !home
                    .path()
                    .join(".config")
                    .join("opencode")
                    .join(name)
                    .exists()
            );
        }
        assert!(!locations.antigravity.exists());
    }
}

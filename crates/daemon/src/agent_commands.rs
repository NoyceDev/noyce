//! Read-only discovery of the skills and slash commands an agent's own CLI offers, for the
//! composer's "/" menu. Reads only the frontmatter or first lines of files inside the agent's
//! skill, command and plugin folders. Never writes agent config and never follows links out.

use noyce_core::slash_commands::{self, Host, Run};
use noyce_store::Database;
use serde::Serialize;
use serde_json::{Value, json};
use std::io::Read as _;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use tokio::sync::Mutex;

const MAX_ITEMS: usize = 200;
const MAX_PLUGINS: usize = 100;
const MAX_DIR_ENTRIES: usize = 500;
const MAX_COMMAND_DEPTH: usize = 4;
const MAX_HEAD_BYTES: u64 = 8 * 1024;
const MAX_JSON_BYTES: u64 = 1024 * 1024;
const MAX_DESCRIPTION_CHARS: usize = 280;
const MAX_NAME_LEN: usize = 64;

/// Whether an entry is a skill (a folder with `SKILL.md`) or a command (a Markdown file).
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Kind {
    Skill,
    Command,
}

/// One entry in the "/" menu.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub(crate) struct AgentCommand {
    pub kind: Kind,
    /// Name as the agent shows it, e.g. `review`, `my-plugin:lint` or `prompts:draft`.
    pub name: String,
    /// Text placed in the composer, as the agent's CLI expects it.
    pub insert: String,
    pub description: String,
    /// Where it was found: `project`, `user`, `plugin`, `project:<folder>` for nested commands,
    /// `agent` when only the agent's own list reported it, or `builtin` for a built-in.
    pub source: String,
    /// What the agent says goes after the name, e.g. `[issue description]`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub hint: String,
    /// How it runs in this chat (`prompt`, `terminal` or `limits`), see `core::slash_commands`.
    pub run: Run,
}

/// Folders one agent reads its skills and commands from.
pub(crate) struct Roots {
    /// Claude config dir (`CLAUDE_CONFIG_DIR` or `~/.claude`).
    pub claude: PathBuf,
    /// Codex home (`CODEX_HOME` or `~/.codex`).
    pub codex: PathBuf,
    /// The chat's project folder, for project-level entries.
    pub project: Option<PathBuf>,
    /// WSL distro the agent runs in, to map Linux plugin paths onto the distro share.
    pub distro: Option<String>,
}

#[derive(Default)]
struct Collector {
    items: Vec<AgentCommand>,
    truncated: bool,
}

impl Collector {
    fn push(&mut self, kind: Kind, name: String, description: String, source: String) {
        let insert = format!("/{name} ");
        self.push_insert(kind, name, insert, description, source);
    }

    fn push_insert(
        &mut self,
        kind: Kind,
        name: String,
        insert: String,
        description: String,
        source: String,
    ) {
        if self.truncated || self.items.iter().any(|item| item.insert == insert) {
            return;
        }
        if self.items.len() >= MAX_ITEMS {
            self.truncated = true;
            return;
        }
        self.items.push(AgentCommand {
            kind,
            name,
            insert,
            description,
            source,
            hint: String::new(),
            run: Run::Prompt,
        });
    }
}

/// Lists `agent`'s skills and commands, capped at [`MAX_ITEMS`]; the flag says whether more existed.
pub(crate) fn discover(agent: &str, roots: &Roots) -> (Vec<AgentCommand>, bool) {
    let mut out = Collector::default();
    match agent {
        "claude-code" => claude(roots, &mut out),
        "codex" => {
            codex(&roots.codex, &mut out);
            codex_skills(roots, &mut out);
        }
        _ => {}
    }
    (out.items, out.truncated)
}

fn claude(roots: &Roots, out: &mut Collector) {
    if let Some(project) = &roots.project {
        let dot = project.join(".claude");
        skills(&dot.join("skills"), "", "project", out);
        commands(&dot.join("commands"), "", "project", &mut Vec::new(), out);
    }
    skills(&roots.claude.join("skills"), "", "user", out);
    commands(
        &roots.claude.join("commands"),
        "",
        "user",
        &mut Vec::new(),
        out,
    );
    for (plugin, dir) in claude_plugins(roots) {
        let prefix = format!("{plugin}:");
        skills(&dir.join("skills"), &prefix, "plugin", out);
        commands(
            &dir.join("commands"),
            &prefix,
            "plugin",
            &mut Vec::new(),
            out,
        );
    }
}

/// Codex custom prompts: `$CODEX_HOME/prompts/*.md`, invoked as `/prompts:<name>`.
fn codex(home: &Path, out: &mut Collector) {
    for (path, name, is_dir) in list_dir(&home.join("prompts")) {
        if is_dir {
            continue;
        }
        let Some(stem) = markdown_stem(&name) else {
            continue;
        };
        if let Some(head) = read_head(&path) {
            out.push(
                Kind::Command,
                format!("prompts:{stem}"),
                description(&head),
                "user".to_owned(),
            );
        }
    }
}

/// Codex skills, mentioned as `$name` in its composer. Read from the folders Codex reads:
/// `.agents/skills` and `.codex/skills` in the project, `~/.agents/skills` and `$CODEX_HOME/skills`.
fn codex_skills(roots: &Roots, out: &mut Collector) {
    let mut dirs = Vec::new();
    if let Some(project) = &roots.project {
        dirs.push((project.join(".agents").join("skills"), "project"));
        dirs.push((project.join(".codex").join("skills"), "project"));
    }
    if let Some(home) = roots.codex.parent() {
        dirs.push((home.join(".agents").join("skills"), "user"));
    }
    dirs.push((roots.codex.join("skills"), "user"));
    for (dir, source) in dirs {
        let mut found = Collector::default();
        skills(&dir, "", source, &mut found);
        for item in found.items {
            let insert = format!("${} ", item.name);
            out.push_insert(
                Kind::Skill,
                item.name,
                insert,
                item.description,
                item.source,
            );
        }
    }
}

/// `<dir>/<skill>/SKILL.md`; the frontmatter `name` wins over the folder name.
fn skills(dir: &Path, prefix: &str, source: &str, out: &mut Collector) {
    for (path, folder, is_dir) in list_dir(dir) {
        if out.truncated {
            return;
        }
        if !is_dir || !valid_name(&folder) {
            continue;
        }
        let Some(head) = read_head(&path.join("SKILL.md")) else {
            continue;
        };
        let name = split_front(&head)
            .0
            .and_then(|front| field(front, "name"))
            .filter(|name| valid_name(name))
            .unwrap_or(folder);
        out.push(
            Kind::Skill,
            format!("{prefix}{name}"),
            description(&head),
            source.to_owned(),
        );
    }
}

/// `<dir>/**/*.md`. A command's name is its file name; subfolders only label where it came from,
/// the way Claude Code shows `(project:frontend)`.
fn commands(dir: &Path, prefix: &str, source: &str, nest: &mut Vec<String>, out: &mut Collector) {
    for (path, name, is_dir) in list_dir(dir) {
        if out.truncated {
            return;
        }
        if is_dir {
            if nest.len() + 1 < MAX_COMMAND_DEPTH {
                nest.push(name);
                commands(&path, prefix, source, nest, out);
                nest.pop();
            }
            continue;
        }
        let Some(stem) = markdown_stem(&name) else {
            continue;
        };
        let Some(head) = read_head(&path) else {
            continue;
        };
        let label = if nest.is_empty() {
            source.to_owned()
        } else {
            format!("{source}:{}", nest.join(":"))
        };
        out.push(
            Kind::Command,
            format!("{prefix}{stem}"),
            description(&head),
            label,
        );
    }
}

/// Enabled plugins from `plugins/installed_plugins.json`, each with its install folder. A plugin
/// counts as enabled when the closest settings file (project local, project, user) says `true`.
fn claude_plugins(roots: &Roots) -> Vec<(String, PathBuf)> {
    let plugins_dir = roots.claude.join("plugins");
    let Some(installed) = read_json(&plugins_dir.join("installed_plugins.json")) else {
        return Vec::new();
    };
    let Some(map) = installed.get("plugins").and_then(Value::as_object) else {
        return Vec::new();
    };
    let mut settings = Vec::new();
    if let Some(project) = &roots.project {
        let dot = project.join(".claude");
        settings.extend(read_json(&dot.join("settings.local.json")));
        settings.extend(read_json(&dot.join("settings.json")));
    }
    settings.extend(read_json(&roots.claude.join("settings.json")));
    let mut found = Vec::new();
    for (key, entries) in map {
        let enabled = settings.iter().find_map(|s| {
            s.get("enabledPlugins")
                .and_then(|plugins| plugins.get(key))
                .and_then(Value::as_bool)
        });
        let name = key.split('@').next().unwrap_or_default();
        if enabled != Some(true) || !valid_name(name) {
            continue;
        }
        let dir = entries
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|entry| entry.get("installPath").and_then(Value::as_str))
            .find_map(|path| plugin_dir(path, &plugins_dir, roots.distro.as_deref()));
        if let Some(dir) = dir {
            found.push((name.to_owned(), dir));
            if found.len() >= MAX_PLUGINS {
                break;
            }
        }
    }
    found
}

/// An install path, mapped onto the distro share for WSL agents, accepted only inside `plugins/`.
fn plugin_dir(install: &str, plugins_dir: &Path, distro: Option<&str>) -> Option<PathBuf> {
    let path = match distro {
        Some(distro) if install.starts_with('/') => {
            PathBuf::from(noyce_core::wsl::linux_to_unc(distro, install)?)
        }
        _ => PathBuf::from(install),
    };
    let inside = path.starts_with(plugins_dir)
        && !path.components().any(|c| matches!(c, Component::ParentDir));
    (inside && std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir())).then_some(path)
}

/// Sorted `(path, name, is_dir)` of a folder's visible entries; links and dotfiles are skipped.
fn list_dir(dir: &Path) -> Vec<(PathBuf, String, bool)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut list: Vec<_> = entries
        .take(MAX_DIR_ENTRIES)
        .flatten()
        .filter_map(|entry| {
            let kind = entry.file_type().ok()?;
            let name = entry.file_name().into_string().ok()?;
            if kind.is_symlink() || name.starts_with('.') || !(kind.is_dir() || kind.is_file()) {
                return None;
            }
            Some((entry.path(), name, kind.is_dir()))
        })
        .collect();
    list.sort_by(|a, b| a.1.cmp(&b.1));
    list
}

/// The first [`MAX_HEAD_BYTES`] of a regular file (not a link).
fn read_head(path: &Path) -> Option<String> {
    if !std::fs::symlink_metadata(path).is_ok_and(|m| m.is_file()) {
        return None;
    }
    let mut bytes = Vec::new();
    noyce_platform::open_shared_read(path)
        .ok()?
        .take(MAX_HEAD_BYTES)
        .read_to_end(&mut bytes)
        .ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

fn read_json(path: &Path) -> Option<Value> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_JSON_BYTES {
        return None;
    }
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

fn markdown_stem(file: &str) -> Option<&str> {
    let (stem, ext) = file.rsplit_once('.')?;
    (ext.eq_ignore_ascii_case("md") && valid_name(stem)).then_some(stem)
}

/// Names that can be typed after `/` unchanged.
fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME_LEN
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// Splits YAML frontmatter (between `---` lines) from the body. Unclosed frontmatter yields neither.
fn split_front(text: &str) -> (Option<&str>, &str) {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let Some(rest) = text.strip_prefix("---") else {
        return (None, text);
    };
    let Some(newline) = rest.find('\n') else {
        return (None, "");
    };
    if !rest[..newline].trim().is_empty() {
        return (None, text);
    }
    let rest = &rest[newline + 1..];
    let mut offset = 0;
    for line in rest.split_inclusive('\n') {
        if matches!(line.trim_end(), "---" | "...") {
            return (Some(&rest[..offset]), &rest[offset + line.len()..]);
        }
        offset += line.len();
    }
    (None, "")
}

/// A top-level frontmatter value: plain, quoted, folded (`>`), literal (`|`) or continued on
/// indented lines. Enough YAML for `name` and `description`.
fn field(front: &str, key: &str) -> Option<String> {
    let mut lines = front.lines();
    while let Some(line) = lines.next() {
        let Some(value) = line
            .strip_prefix(key)
            .and_then(|rest| rest.strip_prefix(':'))
        else {
            continue;
        };
        let value = value.trim();
        let block = value.starts_with('|') || value.starts_with('>');
        let mut parts: Vec<&str> = if block || value.is_empty() {
            Vec::new()
        } else {
            vec![value]
        };
        parts.extend(
            lines
                .take_while(|l| l.trim().is_empty() || l.starts_with([' ', '\t']))
                .map(str::trim)
                .filter(|l| !l.is_empty()),
        );
        let joined = parts.join(" ");
        let text = if block { joined } else { unquote(&joined) };
        return (!text.trim().is_empty()).then(|| text.trim().to_owned());
    }
    None
}

fn unquote(value: &str) -> String {
    let inner = |q: char| {
        value
            .strip_prefix(q)
            .and_then(|v| v.strip_suffix(q))
            .filter(|_| value.len() >= 2)
    };
    if let Some(v) = inner('"') {
        v.replace("\\\"", "\"").replace("\\\\", "\\")
    } else if let Some(v) = inner('\'') {
        v.replace("''", "'")
    } else {
        value.to_owned()
    }
}

/// Frontmatter `description`, else the first non-empty body line, on one line and capped.
fn description(head: &str) -> String {
    let (front, body) = split_front(head);
    let text = front
        .and_then(|front| field(front, "description"))
        .or_else(|| {
            body.lines()
                .map(|l| l.trim().trim_start_matches('#').trim())
                .find(|l| !l.is_empty())
                .map(ToOwned::to_owned)
        })
        .unwrap_or_default();
    let flat = text
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if flat.chars().count() <= MAX_DESCRIPTION_CHARS {
        return flat;
    }
    let cut: String = flat.chars().take(MAX_DESCRIPTION_CHARS - 3).collect();
    format!("{}...", cut.trim_end())
}

fn error(message: &str) -> Value {
    json!({"type": "error", "message": message})
}

/// Adds the prompts of plugins that are on (Settings > Plugins); picking one inserts its text.
fn with_plugin_prompts(items: &mut Vec<AgentCommand>) {
    for (plugin, name, description, prompt) in crate::plugins::slash_commands() {
        if items.len() >= MAX_ITEMS + 50 || items.iter().any(|item| item.name == name) {
            continue;
        }
        items.push(AgentCommand {
            kind: Kind::Command,
            name,
            insert: prompt,
            description,
            source: format!("plugin:{plugin}"),
            hint: String::new(),
            run: Run::Prompt,
        });
    }
}

/// Handles `{"type":"agent_commands","agent":..,"session_id"?:..,"folder"?:..,"distro"?:..}` from
/// the desktop app and Remote. The project folder comes from the chat when `session_id` is given.
pub(crate) async fn remote_command(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let agent = request
        .get("agent")
        .and_then(Value::as_str)
        .filter(|a| !a.is_empty() && a.len() <= 128)
        .map(ToOwned::to_owned);
    let Some(agent) = agent else {
        return error("Choose an agent first, then type / again to see its skills and commands.");
    };
    let distro = request
        .get("distro")
        .and_then(Value::as_str)
        .filter(|d| !d.is_empty())
        .map(ToOwned::to_owned);
    if distro
        .as_deref()
        .is_some_and(|d| !noyce_core::wsl::valid_origin(&format!("wsl:{d}")))
    {
        return error(
            "That WSL distribution name is not valid. Pick where the chat runs again, then retry.",
        );
    }
    let session = request
        .get("session_id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty() && id.len() <= 256)
        .map(ToOwned::to_owned);
    let folder = match request
        .get("session_id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
    {
        Some(id) => crate::workspace_files::resolve_session_workspace(&*db.lock().await, id).ok(),
        None => request
            .get("folder")
            .and_then(Value::as_str)
            .filter(|f| !f.trim().is_empty() && f.len() <= 4096)
            .map(PathBuf::from),
    };
    let listed = agent.clone();
    let found = tokio::task::spawn_blocking(move || {
        let project = folder.filter(|f| f.is_absolute() && f.is_dir());
        let distro = distro.or_else(|| {
            project
                .as_ref()
                .and_then(|f| noyce_core::wsl::distro_of(&f.to_string_lossy()).map(str::to_owned))
        });
        let (claude, codex) = match &distro {
            // Touching a stopped distro's share would boot it, so check it runs first.
            Some(d) => {
                let running = noyce_platform::wsl::running_distros()
                    .iter()
                    .any(|r| r.eq_ignore_ascii_case(d));
                let home = running
                    .then(|| crate::onboarding::wsl_home(d))
                    .flatten()
                    .ok_or_else(|| d.clone())?;
                (home.join(".claude"), home.join(".codex"))
            }
            None => (
                crate::vendor_limits::claude_config_dir(),
                std::env::var_os("CODEX_HOME")
                    .filter(|v| !v.is_empty())
                    .map_or_else(
                        || noyce_platform::user_home_dir().join(".codex"),
                        PathBuf::from,
                    ),
            ),
        };
        let probe = Probe {
            folder: project.clone(),
            distro: distro.clone(),
        };
        let (mut items, truncated) = discover(
            &agent,
            &Roots {
                claude,
                codex,
                project,
                distro,
            },
        );
        with_plugin_prompts(&mut items);
        Ok::<_, String>((items, truncated, probe))
    })
    .await;
    match found {
        Ok(Ok((mut items, truncated, probe))) => {
            let host = match session {
                Some(id) => chat_host(db, &id).await,
                None => None,
            };
            let agent = listed;
            let live = reported(&agent, probe.folder.as_deref(), probe.distro.as_deref()).await;
            let listed_by_agent = live.is_some();
            merge(&agent, host, &mut items, live.unwrap_or_default());
            json!({
                "type": "agent_commands",
                "agent": request.get("agent"),
                "items": items,
                "truncated": truncated,
                "host": host,
                "listed_by_agent": listed_by_agent,
            })
        }
        Ok(Err(distro)) => error(&format!(
            "WSL distribution {distro} is not running, so its agent folders cannot be read. Open a {distro} terminal, then retry."
        )),
        Err(_) => {
            error("Reading the agent's skill and command folders stopped unexpectedly. Retry.")
        }
    }
}

/// The text of the Codex custom prompt `$CODEX_HOME/prompts/<stem>.md` on this computer.
pub(crate) fn codex_prompt_body(stem: &str) -> Option<String> {
    if !valid_name(stem) {
        return None;
    }
    let home = std::env::var_os("CODEX_HOME")
        .filter(|v| !v.is_empty())
        .map_or_else(
            || noyce_platform::user_home_dir().join(".codex"),
            PathBuf::from,
        );
    let path = home.join("prompts").join(format!("{stem}.md"));
    let file = std::fs::File::open(path).ok()?;
    let mut text = String::new();
    file.take(256 * 1024).read_to_string(&mut text).ok()?;
    Some(text)
}

/// Where the live listing runs: the chat's folder, inside its WSL distro when it has one.
struct Probe {
    folder: Option<PathBuf>,
    distro: Option<String>,
}

/// The folder a probe starts in: on this computer, or a Linux folder inside a running distro.
struct Place {
    local: PathBuf,
    wsl: Option<(String, String)>,
}

impl Place {
    /// The folder as the agent sees it, for protocol messages.
    fn agent_cwd(&self) -> String {
        self.wsl.as_ref().map_or_else(
            || self.local.to_string_lossy().into_owned(),
            |(_, cwd)| cwd.clone(),
        )
    }
}

/// One command as the agent itself reported it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Reported {
    pub name: String,
    pub description: String,
    pub hint: String,
}

/// Whether the chat's agent runs in its own terminal or through Noyce's protocol host. Only a
/// protocol host reports whether a turn is busy, so an answer to that question means protocol.
async fn chat_host(db: &Arc<Mutex<Database>>, id: &str) -> Option<Host> {
    let record = {
        let guard = db.lock().await;
        let sessions = guard.list_active_sessions(usize::MAX).ok()?;
        let hosted = noyce_pty::list_active_sessions();
        crate::remote::conversation_host(&guard, id, &sessions, &hosted)
            .ok()
            .flatten()
            .cloned()
    }?;
    Some(if noyce_pty::is_protocol(&record).await == Some(true) {
        Host::Protocol
    } else {
        Host::Terminal
    })
}

/// Puts the agent's own list first in authority: its descriptions and hints win, entries only it
/// knows are added, then the built-ins its protocol leaves out, and every entry gets its `run`.
pub(crate) fn merge(
    agent: &str,
    host: Option<Host>,
    items: &mut Vec<AgentCommand>,
    live: Vec<Reported>,
) {
    let host = host.unwrap_or(Host::Terminal);
    let mut reported_names = Vec::with_capacity(live.len());
    for entry in live {
        if slash_commands::parse(&format!("/{}", entry.name)) != Some((entry.name.as_str(), "")) {
            continue;
        }
        reported_names.push(entry.name.clone());
        let insert = format!("/{} ", entry.name);
        if let Some(found) = items.iter_mut().find(|item| item.insert == insert) {
            if !entry.description.is_empty() {
                found.description = clip(&entry.description);
            }
            found.hint = clip(&entry.hint);
        } else if items.len() < MAX_ITEMS + 100 {
            items.push(AgentCommand {
                kind: Kind::Command,
                name: entry.name,
                insert,
                description: clip(&entry.description),
                source: "agent".to_owned(),
                hint: clip(&entry.hint),
                run: Run::Prompt,
            });
        }
    }
    for builtin in slash_commands::builtins(agent) {
        let insert = format!("/{} ", builtin.name);
        if !items.iter().any(|item| item.insert == insert) {
            items.push(AgentCommand {
                kind: Kind::Command,
                name: builtin.name.to_owned(),
                insert,
                description: builtin.description.to_owned(),
                source: "builtin".to_owned(),
                hint: String::new(),
                run: Run::Prompt,
            });
        }
    }
    for item in items.iter_mut() {
        if !item.insert.starts_with('/') {
            continue; // a Noyce plugin prompt: its text is sent as written
        }
        let reported = reported_names.contains(&item.name) || item.source != "builtin";
        item.run = slash_commands::run(agent, host, &item.name, reported);
    }
}

fn clip(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= MAX_DESCRIPTION_CHARS {
        return text;
    }
    let mut out: String = text.chars().take(MAX_DESCRIPTION_CHARS - 3).collect();
    out.push_str("...");
    out
}

const PROBE_WAIT: std::time::Duration = std::time::Duration::from_secs(12);
const PROBE_KEEP: std::time::Duration = std::time::Duration::from_secs(600);
const PROBE_LIMIT: u64 = 4 * 1024 * 1024;

type ProbeCache = std::sync::Mutex<Vec<(String, std::time::Instant, Vec<Reported>)>>;
static PROBES: std::sync::OnceLock<ProbeCache> = std::sync::OnceLock::new();

/// The commands the agent itself reports for `folder`, cached for ten minutes. Claude Code
/// answers its `initialize` control request; Antigravity sends `available_commands_update` once
/// an ACP session opens. Neither sends a prompt. Codex has no such list; `None` then.
async fn reported(
    agent: &str,
    folder: Option<&Path>,
    distro: Option<&str>,
) -> Option<Vec<Reported>> {
    let key = format!(
        "{agent}\n{}\n{}",
        distro.unwrap_or_default(),
        folder
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_default()
    );
    let cache = PROBES.get_or_init(Default::default);
    if let Ok(list) = cache.lock()
        && let Some((_, at, items)) = list.iter().find(|(k, _, _)| *k == key)
        && at.elapsed() < PROBE_KEEP
    {
        return Some(items.clone());
    }
    let temp = tempfile::tempdir().ok()?;
    let local = folder.map_or_else(|| temp.path().to_path_buf(), Path::to_path_buf);
    // A WSL chat's agent runs inside its distro (already checked to be running), so ask it there.
    let wsl = distro.map(|d| {
        let cwd = folder
            .and_then(noyce_pty::wsl::target)
            .filter(|(owner, _)| owner.eq_ignore_ascii_case(d))
            .map_or_else(|| "/tmp".to_owned(), |(_, cwd)| cwd);
        (d.to_owned(), cwd)
    });
    let place = Place { local, wsl };
    let found = match agent {
        "claude-code" | "claude" => tokio::time::timeout(PROBE_WAIT, claude_reported(&place)).await,
        "antigravity" | "agy" => tokio::time::timeout(PROBE_WAIT, acp_reported(&place)).await,
        _ => return None,
    }
    .ok()
    .flatten()?;
    if let Ok(mut list) = cache.lock() {
        list.retain(|(k, at, _)| *k != key && at.elapsed() < PROBE_KEEP);
        list.push((key, std::time::Instant::now(), found.clone()));
    }
    Some(found)
}

async fn spawn(name: &str, args: &[&str], place: &Place) -> Option<tokio::process::Child> {
    let mut command = if let Some((distro, cwd)) = place.wsl.clone() {
        let inner = noyce_pty::LaunchCommand {
            executable: name.to_owned(),
            arguments: args.iter().map(|a| (*a).to_owned()).collect(),
        };
        // It may scan the distro (`wsl.exe`), so off the async workers.
        let wrapped =
            tokio::task::spawn_blocking(move || noyce_pty::wsl::wrap(&distro, &cwd, &inner))
                .await
                .ok()?
                .ok()?;
        let mut command = std::process::Command::new(wrapped.executable);
        command.args(wrapped.arguments);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt as _;
            command.creation_flags(0x0800_0000);
        }
        tokio::process::Command::from(command)
    } else {
        if !noyce_platform::executables::executable_available(name) {
            return None;
        }
        let mut command = tokio::process::Command::from(
            noyce_platform::executables::background_agent_command(name),
        );
        command.args(args).current_dir(&place.local);
        command
    };
    command
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    command.spawn().ok()
}

async fn claude_reported(place: &Place) -> Option<Vec<Reported>> {
    use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _};
    // Hooks off, no tools, nothing saved: the same quiet start the model list uses. MCP servers
    // load as configured so their prompts are listed the way the agent's own "/" shows them.
    let mut child = spawn(
        "claude",
        &[
            "--print",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
            "--no-session-persistence",
            "--settings",
            r#"{"disableAllHooks":true}"#,
            "--tools",
            "",
        ],
        place,
    )
    .await?;
    let mut input = child.stdin.take()?;
    input
        .write_all(b"{\"type\":\"control_request\",\"request_id\":\"noyce-commands\",\"request\":{\"subtype\":\"initialize\",\"hooks\":{}}}\n")
        .await
        .ok()?;
    let mut output = tokio::io::BufReader::new(child.stdout.take()?.take(PROBE_LIMIT));
    let mut line = String::new();
    while output.read_line(&mut line).await.ok()? > 0 {
        if let Ok(value) = serde_json::from_str::<Value>(&line)
            && value["type"] == "control_response"
            && value["response"]["request_id"] == "noyce-commands"
        {
            drop(input);
            let _ = child.start_kill();
            return claude_commands(&value["response"]["response"]);
        }
        line.clear();
    }
    None
}

/// The `commands` of Claude Code's `initialize` reply.
pub(crate) fn claude_commands(response: &Value) -> Option<Vec<Reported>> {
    let list = response.get("commands")?.as_array()?;
    Some(
        list.iter()
            .filter_map(|c| {
                let name = c.get("name")?.as_str()?;
                // Internal entries start with "__" and are not offered in the agent's own menu.
                (!name.starts_with("__")).then(|| Reported {
                    name: name.to_owned(),
                    description: c
                        .get("description")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    hint: c
                        .get("argumentHint")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                })
            })
            .collect(),
    )
}

async fn acp_reported(place: &Place) -> Option<Vec<Reported>> {
    use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _};
    let mut child = spawn("agy", &["acp"], place).await?;
    let cwd = place.agent_cwd();
    let mut input = child.stdin.take()?;
    let init = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":1,"clientCapabilities":{}}});
    let new = json!({"jsonrpc":"2.0","id":2,"method":"session/new","params":{"cwd": cwd, "mcpServers": []}});
    for message in [init, new] {
        input
            .write_all(format!("{message}\n").as_bytes())
            .await
            .ok()?;
    }
    let mut output = tokio::io::BufReader::new(child.stdout.take()?.take(PROBE_LIMIT));
    let mut line = String::new();
    while output.read_line(&mut line).await.ok()? > 0 {
        if let Ok(value) = serde_json::from_str::<Value>(&line)
            && let Some(found) = acp_commands(&value)
        {
            drop(input);
            let _ = child.start_kill();
            return Some(found);
        }
        line.clear();
    }
    None
}

/// The commands of an ACP `available_commands_update` notification, else `None`.
pub(crate) fn acp_commands(message: &Value) -> Option<Vec<Reported>> {
    if message.get("method")?.as_str()? != "session/update" {
        return None;
    }
    let update = message.pointer("/params/update")?;
    if update.get("sessionUpdate")?.as_str()? != "available_commands_update" {
        return None;
    }
    Some(
        update
            .get("availableCommands")?
            .as_array()?
            .iter()
            .filter_map(|c| {
                Some(Reported {
                    name: c.get("name")?.as_str()?.to_owned(),
                    description: c
                        .get("description")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    hint: c
                        .pointer("/input/hint")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                })
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        fs::write(path, text).expect("write");
    }

    fn roots(base: &Path, project: Option<PathBuf>) -> Roots {
        Roots {
            claude: base.join("claude"),
            codex: base.join("codex"),
            project,
            distro: None,
        }
    }

    fn names(items: &[AgentCommand]) -> Vec<&str> {
        items.iter().map(|i| i.name.as_str()).collect()
    }

    #[test]
    fn frontmatter_values_in_every_shape() {
        let head = "---\r\nname: \"my-skill\"\r\ndescription: >-\r\n  Folded across\r\n  two lines\r\nother: x\r\n---\r\n# Title\r\n";
        let (front, body) = split_front(head);
        let front = front.expect("front");
        assert_eq!(field(front, "name").as_deref(), Some("my-skill"));
        assert_eq!(
            field(front, "description").as_deref(),
            Some("Folded across two lines")
        );
        assert_eq!(body.trim(), "# Title");
        assert_eq!(
            field("description: 'It''s quoted'\n", "description").as_deref(),
            Some("It's quoted")
        );
        assert_eq!(
            field(
                "description: starts here\n  and continues\nname: x\n",
                "description"
            )
            .as_deref(),
            Some("starts here and continues")
        );
        assert_eq!(field("descriptions: no\n", "description"), None);
        assert_eq!(field("description:\nname: x\n", "description"), None);
        assert_eq!(description("No frontmatter\nsecond"), "No frontmatter");
        assert_eq!(
            description("---\nargument-hint: x\n---\n\n## Do the thing\n"),
            "Do the thing"
        );
        assert_eq!(description("---\ndescription: never closed\n"), "");
        let long = format!("---\ndescription: {}\n---\n", "word ".repeat(100));
        let cut = description(&long);
        assert!(cut.ends_with("...") && cut.chars().count() <= MAX_DESCRIPTION_CHARS);
    }

    #[test]
    fn claude_lists_project_user_and_nested_commands() {
        let base = tempfile::tempdir().expect("temp");
        let project = base.path().join("repo");
        write(
            &project.join(".claude/skills/deploy/SKILL.md"),
            "---\nname: deploy\ndescription: Ship it\n---\n",
        );
        write(
            &project.join(".claude/commands/frontend/component.md"),
            "Make a component\n",
        );
        write(
            &base.path().join("claude/skills/folder-name/SKILL.md"),
            "---\ndescription: Uses the folder name\n---\n",
        );
        write(
            &base.path().join("claude/commands/review.md"),
            "---\ndescription: Review the diff\n---\nbody",
        );
        write(
            &base.path().join("claude/commands/notes.txt"),
            "not a command",
        );
        write(&base.path().join("claude/commands/.hidden.md"), "hidden");
        write(
            &base.path().join("claude/commands/a/b/c/d/too-deep.md"),
            "deep",
        );
        // The project copy wins over a user command of the same name.
        write(
            &base.path().join("claude/commands/component.md"),
            "User copy",
        );

        let (items, truncated) = discover("claude-code", &roots(base.path(), Some(project)));
        assert!(!truncated);
        assert_eq!(
            names(&items),
            ["deploy", "component", "folder-name", "review"]
        );
        assert_eq!(items[0].kind, Kind::Skill);
        assert_eq!(items[0].insert, "/deploy ");
        assert_eq!(items[0].source, "project");
        assert_eq!(items[1].kind, Kind::Command);
        assert_eq!(items[1].source, "project:frontend");
        assert_eq!(items[1].description, "Make a component");
        assert_eq!(items[2].description, "Uses the folder name");
        assert_eq!(items[3].source, "user");
    }

    #[test]
    fn claude_plugins_are_namespaced_and_only_when_enabled() {
        let base = tempfile::tempdir().expect("temp");
        let claude = base.path().join("claude");
        let on = claude.join("plugins/cache/market/tools/1.0.0");
        let off = claude.join("plugins/cache/market/quiet/1.0.0");
        let outside = base.path().join("elsewhere/rogue");
        for dir in [&on, &off, &outside] {
            write(
                &dir.join("skills/lint/SKILL.md"),
                "---\nname: lint\ndescription: Lint\n---\n",
            );
            write(&dir.join("commands/fmt.md"), "Format code");
        }
        let installed = json!({"version": 2, "plugins": {
            "tools@market": [{"scope": "user", "installPath": on}],
            "quiet@market": [{"scope": "user", "installPath": off}],
            "rogue@market": [{"scope": "user", "installPath": outside}],
            "escape@market": [{"scope": "user", "installPath": claude.join("plugins/../../elsewhere/rogue")}],
        }});
        write(
            &claude.join("plugins/installed_plugins.json"),
            &installed.to_string(),
        );
        write(
            &claude.join("settings.json"),
            &json!({"enabledPlugins": {"tools@market": true, "quiet@market": true, "rogue@market": true, "escape@market": true}}).to_string(),
        );
        let project = base.path().join("repo");
        write(
            &project.join(".claude/settings.json"),
            &json!({"enabledPlugins": {"quiet@market": false}}).to_string(),
        );

        let (items, _) = discover("claude-code", &roots(base.path(), Some(project)));
        assert_eq!(names(&items), ["tools:lint", "tools:fmt"]);
        assert_eq!(items[0].insert, "/tools:lint ");
        assert_eq!(items[0].source, "plugin");
    }

    #[test]
    fn codex_prompts_use_the_prompts_namespace() {
        let base = tempfile::tempdir().expect("temp");
        write(
            &base.path().join("codex/prompts/draft-pr.md"),
            "---\ndescription: Draft a PR\nargument-hint: TITLE\n---\nWrite $1",
        );
        write(
            &base.path().join("codex/prompts/nested/skip.md"),
            "Codex reads only the top level",
        );
        let (items, _) = discover("codex", &roots(base.path(), None));
        assert_eq!(names(&items), ["prompts:draft-pr"]);
        assert_eq!(items[0].insert, "/prompts:draft-pr ");
        assert_eq!(items[0].description, "Draft a PR");
    }

    #[test]
    fn missing_folders_and_other_agents_list_nothing() {
        let base = tempfile::tempdir().expect("temp");
        let missing = Some(base.path().join("no-such-project"));
        assert_eq!(
            discover("claude-code", &roots(base.path(), missing)),
            (Vec::new(), false)
        );
        assert_eq!(
            discover("codex", &roots(base.path(), None)),
            (Vec::new(), false)
        );
        write(&base.path().join("claude/commands/x.md"), "x");
        assert_eq!(
            discover("antigravity", &roots(base.path(), None)),
            (Vec::new(), false)
        );
    }

    #[test]
    fn results_are_capped() {
        let base = tempfile::tempdir().expect("temp");
        for i in 0..(MAX_ITEMS + 5) {
            write(
                &base.path().join(format!("claude/commands/c{i:03}.md")),
                "x",
            );
        }
        let (items, truncated) = discover("claude-code", &roots(base.path(), None));
        assert_eq!(items.len(), MAX_ITEMS);
        assert!(truncated);
        assert_eq!(items[0].name, "c000");
    }

    #[cfg(unix)]
    #[test]
    fn links_out_of_the_folders_are_not_followed() {
        let base = tempfile::tempdir().expect("temp");
        write(
            &base.path().join("secret/SKILL.md"),
            "---\ndescription: secret\n---\n",
        );
        write(&base.path().join("secret.md"), "secret");
        fs::create_dir_all(base.path().join("claude/skills")).expect("mkdir");
        fs::create_dir_all(base.path().join("claude/commands")).expect("mkdir");
        std::os::unix::fs::symlink(
            base.path().join("secret"),
            base.path().join("claude/skills/linked"),
        )
        .expect("link");
        std::os::unix::fs::symlink(
            base.path().join("secret.md"),
            base.path().join("claude/commands/linked.md"),
        )
        .expect("link");
        assert_eq!(
            discover("claude-code", &roots(base.path(), None)),
            (Vec::new(), false)
        );
    }

    fn fixture(path: &str) -> Value {
        let file = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures")
            .join(path);
        serde_json::from_str(&fs::read_to_string(file).expect("fixture")).expect("json")
    }

    /// Every command the agent reports is in the menu and selectable (inserts `/name `).
    fn assert_menu_covers(items: &[AgentCommand], reported: &[Reported]) {
        assert!(!reported.is_empty());
        for entry in reported {
            let item = items
                .iter()
                .find(|item| item.insert == format!("/{} ", entry.name));
            assert!(item.is_some(), "/{} missing from the menu", entry.name);
            assert_eq!(item.map(|i| i.name.as_str()), Some(entry.name.as_str()));
        }
    }

    #[test]
    fn claude_menu_matches_the_list_claude_reports() {
        let value = fixture("claude-code/2.1.240/initialize-commands.json");
        let reported = claude_commands(&value["response"]["response"]).expect("commands");
        assert!(reported.iter().all(|r| !r.name.starts_with("__")));
        let mut items = Vec::new();
        merge(
            "claude-code",
            Some(Host::Terminal),
            &mut items,
            reported.clone(),
        );
        assert_menu_covers(&items, &reported);
        let find = |name: &str| items.iter().find(|i| i.name == name).expect(name);
        assert_eq!(find("usage").run, Run::Terminal);
        assert_eq!(find("compact").run, Run::Prompt);
        assert_eq!(find("demo-skill").run, Run::Prompt);
        assert_eq!(find("debug").hint, "[issue description]");
        // Built-ins only the terminal app shows are listed too, and open the terminal.
        assert_eq!(find("status").run, Run::Terminal);
        assert_eq!(find("rewind").source, "builtin");
    }

    #[test]
    fn antigravity_menu_matches_its_acp_command_list() {
        let reported =
            acp_commands(&fixture("antigravity/1.5.25/available-commands.json")).expect("commands");
        let mut items = Vec::new();
        merge(
            "antigravity",
            Some(Host::Protocol),
            &mut items,
            reported.clone(),
        );
        assert_menu_covers(&items, &reported);
        assert_eq!(items.len(), reported.len());
        assert!(items.iter().all(|i| i.run == Run::Prompt));
        let skills = items
            .iter()
            .find(|i| i.name == "find-skills")
            .expect("skill");
        assert_eq!(skills.hint, "what you want to do");
        assert!(acp_commands(&json!({"method": "session/update", "params": {"update": {"sessionUpdate": "agent_message_chunk"}}})).is_none());
    }

    #[test]
    fn agent_descriptions_win_and_disk_entries_stay() {
        let dir = tempfile::tempdir().expect("tmp");
        write(
            &dir.path().join("claude/commands/ship.md"),
            "---\ndescription: From disk\n---\nbody",
        );
        let (mut items, _) = discover("claude-code", &roots(dir.path(), None));
        merge(
            "claude-code",
            None,
            &mut items,
            vec![
                Reported {
                    name: "ship".into(),
                    description: "From the agent".into(),
                    hint: "<target>".into(),
                },
                Reported {
                    name: "mcp__srv__greet".into(),
                    description: "MCP prompt".into(),
                    hint: String::new(),
                },
                Reported {
                    name: "bad name".into(),
                    description: String::new(),
                    hint: String::new(),
                },
            ],
        );
        let ship = items.iter().find(|i| i.name == "ship").expect("ship");
        assert_eq!(
            (
                ship.description.as_str(),
                ship.hint.as_str(),
                ship.source.as_str()
            ),
            ("From the agent", "<target>", "user")
        );
        assert!(
            items
                .iter()
                .any(|i| i.name == "mcp__srv__greet" && i.source == "agent")
        );
        assert!(!items.iter().any(|i| i.name == "bad name"));
    }

    #[test]
    fn codex_protocol_chats_mark_how_each_built_in_runs() {
        let mut items = Vec::new();
        merge("codex", Some(Host::Protocol), &mut items, Vec::new());
        let run = |name: &str| items.iter().find(|i| i.name == name).expect(name).run;
        assert_eq!(run("status"), Run::Limits);
        assert_eq!(run("compact"), Run::Prompt);
        assert_eq!(run("diff"), Run::Terminal);
        assert_eq!(items.len(), slash_commands::builtins("codex").len());
    }

    /// Live check against the installed CLIs: `cargo test -p noyce-daemon live_menu -- --ignored`.
    #[tokio::test]
    #[ignore = "starts the installed Claude Code and Antigravity CLIs"]
    async fn live_menu_matches_what_the_agents_report() {
        for agent in ["claude-code", "antigravity"] {
            let Some(reported) = reported(agent, None, None).await else {
                eprintln!("{agent}: CLI not available, skipped");
                continue;
            };
            let mut items = Vec::new();
            merge(agent, None, &mut items, reported.clone());
            assert_menu_covers(&items, &reported);
            eprintln!(
                "{agent}: {} reported, {} in the menu",
                reported.len(),
                items.len()
            );
        }
    }

    #[test]
    fn codex_skills_are_listed_as_dollar_mentions() {
        let dir = tempfile::tempdir().expect("tmp");
        let project = dir.path().join("repo");
        write(
            &project.join(".agents/skills/lint/SKILL.md"),
            "---\nname: lint\ndescription: Lint it\n---\n",
        );
        write(
            &dir.path().join("codex/skills/notes/SKILL.md"),
            "---\ndescription: Notes\n---\n",
        );
        write(
            &dir.path().join(".agents/skills/home-skill/SKILL.md"),
            "---\ndescription: Home\n---\n",
        );
        let (items, _) = discover("codex", &roots(dir.path(), Some(project)));
        let inserts: Vec<&str> = items
            .iter()
            .filter(|i| i.kind == Kind::Skill)
            .map(|i| i.insert.as_str())
            .collect();
        assert_eq!(inserts, ["$lint ", "$home-skill ", "$notes "]);
    }

    #[test]
    fn wsl_place_resolves_linux_cwd_and_falls_back_to_tmp() {
        let unc = PathBuf::from(r"\\wsl.localhost\Ubuntu-22.04\home\dev\app");
        let wsl_cwd = noyce_pty::wsl::target(&unc)
            .filter(|(owner, _)| owner.eq_ignore_ascii_case("Ubuntu-22.04"))
            .map_or_else(|| "/tmp".to_owned(), |(_, cwd)| cwd);
        let place = Place {
            local: unc,
            wsl: Some(("Ubuntu-22.04".to_owned(), wsl_cwd)),
        };
        assert_eq!(place.agent_cwd(), "/home/dev/app");

        let fallback = Place {
            local: PathBuf::from("."),
            wsl: Some(("Ubuntu-22.04".to_owned(), "/tmp".to_owned())),
        };
        assert_eq!(fallback.agent_cwd(), "/tmp");
    }
}

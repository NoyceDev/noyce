//! `noyce-plugin.json`: parsing and validation. Every problem names the field, says what is wrong
//! and how to fix it, so a plugin author never has to guess.

use serde::Serialize;
use serde_json::{Map, Value};
use std::fmt;

/// The manifest file at the root of every plugin folder.
pub(crate) const MANIFEST_FILE: &str = "noyce-plugin.json";
/// Largest manifest accepted.
pub(crate) const MAX_MANIFEST_BYTES: usize = 64 * 1024;

const MAX_THEMES: usize = 8;
const MAX_AGENTS: usize = 4;
const MAX_COMMANDS: usize = 50;
const MAX_MCP_SERVERS: usize = 8;
const MAX_PANELS: usize = 4;
const MAX_ARGS: usize = 32;
const MAX_ARG_CHARS: usize = 256;
const MAX_ENV_NAMES: usize = 16;
const MAX_PROMPT_CHARS: usize = 8000;

/// Colour tokens a theme may set: the app's own CSS variables (without the leading `--`).
pub(crate) const THEME_TOKENS: &[&str] = &[
    "canvas",
    "panel",
    "raised",
    "hover",
    "selected",
    "line",
    "line-strong",
    "text",
    "text-2",
    "muted",
    "faint",
    "accent",
    "on-accent",
    "attention",
    "on-attention",
    "brand-mark",
    "ok",
    "warn",
    "warn-bg",
    "warn-line",
    "warn-text",
    "danger",
    "code-bg",
    "code",
];

/// What a panel may ask Noyce for, and the plain words shown before the person turns it on.
pub(crate) const PERMISSIONS: &[(&str, &str)] = &[
    (
        "chat.read",
        "See the open chat's title, agent, state and project name",
    ),
    (
        "chat.changes.read",
        "See which files the open chat changed and how many lines",
    ),
    (
        "theme.read",
        "See your current colours so it can match them",
    ),
];

/// Programs a preset may not start: they would run anything the arguments say.
const SHELLS: &[&str] = &[
    "sh",
    "bash",
    "zsh",
    "fish",
    "dash",
    "ksh",
    "csh",
    "tcsh",
    "cmd",
    "powershell",
    "pwsh",
    "wsl",
    "env",
    "sudo",
    "su",
    "doas",
    "runas",
];

/// Arguments that turn off an agent's own permission prompts.
const BYPASS_FLAGS: &[&str] = &[
    "--dangerously-skip-permissions",
    "--yolo",
    "--allow-all",
    "--approve-all",
    "--dangerously-bypass-approvals-and-sandbox",
];

/// One problem in a manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Problem {
    /// Where, e.g. `contributes.themes[0].dark.text`.
    pub field: String,
    /// What is wrong.
    pub problem: String,
    /// How to fix it.
    pub fix: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}. {}", self.field, self.problem, self.fix)
    }
}

/// A colour theme. At least one of `dark` and `light` is set.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct Theme {
    pub id: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dark: Option<Map<String, Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub light: Option<Map<String, Value>>,
}

/// A terminal agent preset, started like a saved terminal agent profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AgentPreset {
    pub id: String,
    pub label: String,
    pub command: String,
    pub args: Vec<String>,
    /// Environment variable names the agent reads (values stay in the person's environment).
    pub env: Vec<String>,
    /// Arguments that resume the agent's last session, if it has a resume option.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resume_args: Option<Vec<String>>,
}

impl AgentPreset {
    /// The exact program and arguments the person approves.
    pub(crate) fn argv(&self) -> Vec<String> {
        std::iter::once(self.command.clone())
            .chain(self.args.iter().cloned())
            .collect()
    }

    /// The resume program and arguments, when the preset has them.
    pub(crate) fn resume_argv(&self) -> Option<Vec<String>> {
        self.resume_args.as_ref().map(|args| {
            std::iter::once(self.command.clone())
                .chain(args.iter().cloned())
                .collect()
        })
    }
}

/// A prompt snippet listed in the composer's "/" menu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Command {
    pub name: String,
    pub description: String,
    pub prompt: String,
}

/// An MCP server the plugin offers (kept for the MCP server settings; not started by plugins).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct McpServer {
    pub id: String,
    pub command: String,
    pub args: Vec<String>,
    pub env: Vec<String>,
}

/// A web panel shown as a workspace pane.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Panel {
    pub id: String,
    pub title: String,
    /// The HTML file, relative to the plugin folder, with `/` separators.
    pub entry: String,
}

/// A validated manifest.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Manifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub author: String,
    pub noyce_version: String,
    pub permissions: Vec<String>,
    pub themes: Vec<Theme>,
    pub agents: Vec<AgentPreset>,
    pub commands: Vec<Command>,
    pub mcp_servers: Vec<McpServer>,
    pub panels: Vec<Panel>,
}

struct Check {
    problems: Vec<Problem>,
}

impl Check {
    fn add(&mut self, field: &str, problem: impl Into<String>, fix: impl Into<String>) {
        if self.problems.len() < 12 {
            self.problems.push(Problem {
                field: field.to_owned(),
                problem: problem.into(),
                fix: fix.into(),
            });
        }
    }

    fn unknown_keys(&mut self, at: &str, object: &Map<String, Value>, known: &[&str]) {
        for key in object.keys() {
            if !known.contains(&key.as_str()) {
                let field = if at.is_empty() {
                    key.clone()
                } else {
                    format!("{at}.{key}")
                };
                self.add(
                    &field,
                    "is not a known field",
                    format!(
                        "Check the spelling or remove it. Known fields here: {}",
                        known.join(", ")
                    ),
                );
            }
        }
    }

    fn text(
        &mut self,
        object: &Map<String, Value>,
        at: &str,
        key: &str,
        max: usize,
        required: bool,
    ) -> Option<String> {
        let field = join(at, key);
        match object.get(key) {
            None | Some(Value::Null) => {
                if required {
                    self.add(
                        &field,
                        "is missing",
                        format!("Add \"{key}\" as text of 1 to {max} characters"),
                    );
                }
                None
            }
            Some(Value::String(s)) => {
                let trimmed = s.trim();
                let count = trimmed.chars().count();
                if count == 0 || count > max {
                    self.add(
                        &field,
                        format!("has {count} characters"),
                        format!("Use 1 to {max} characters"),
                    );
                    None
                } else if trimmed.chars().any(char::is_control) {
                    self.add(
                        &field,
                        "contains control characters",
                        "Use plain text on one line",
                    );
                    None
                } else {
                    Some(trimmed.to_owned())
                }
            }
            Some(_) => {
                self.add(
                    &field,
                    "is not text",
                    format!("Write it as a quoted string, like \"{key}\": \"...\""),
                );
                None
            }
        }
    }

    fn slug(
        &mut self,
        object: &Map<String, Value>,
        at: &str,
        key: &str,
        max: usize,
    ) -> Option<String> {
        let value = self.text(object, at, key, max, true)?;
        if is_slug(&value, max) {
            Some(value)
        } else {
            self.add(
                &join(at, key),
                format!("\"{value}\" is not a valid id"),
                format!(
                    "Use 2 to {max} lowercase letters, digits and single hyphens, starting with a letter or digit, like \"my-plugin\""
                ),
            );
            None
        }
    }

    fn strings(
        &mut self,
        object: &Map<String, Value>,
        at: &str,
        key: &str,
        max_items: usize,
        max_chars: usize,
    ) -> Option<Vec<String>> {
        let field = join(at, key);
        match object.get(key) {
            None | Some(Value::Null) => Some(Vec::new()),
            Some(Value::Array(items)) => {
                if items.len() > max_items {
                    self.add(
                        &field,
                        format!("has {} entries", items.len()),
                        format!("List at most {max_items}"),
                    );
                    return None;
                }
                let mut out = Vec::new();
                for (i, item) in items.iter().enumerate() {
                    match item.as_str() {
                        Some(s) if s.chars().count() <= max_chars && !s.contains('\0') => {
                            out.push(s.to_owned());
                        }
                        Some(_) => self.add(
                            &format!("{field}[{i}]"),
                            "is too long or contains a NUL character",
                            format!("Use at most {max_chars} characters"),
                        ),
                        None => self.add(
                            &format!("{field}[{i}]"),
                            "is not text",
                            "Write each entry as a quoted string",
                        ),
                    }
                }
                Some(out)
            }
            Some(_) => {
                self.add(
                    &field,
                    "is not a list",
                    format!("Write it as a list, like \"{key}\": [\"...\"]"),
                );
                None
            }
        }
    }

    fn list<'a>(
        &mut self,
        object: &'a Map<String, Value>,
        at: &str,
        key: &str,
        max: usize,
    ) -> Vec<(String, &'a Map<String, Value>)> {
        let field = join(at, key);
        match object.get(key) {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(items)) => {
                if items.len() > max {
                    self.add(
                        &field,
                        format!("has {} entries", items.len()),
                        format!("A plugin can add at most {max}"),
                    );
                }
                items
                    .iter()
                    .take(max)
                    .enumerate()
                    .filter_map(|(i, item)| {
                        let here = format!("{field}[{i}]");
                        match item.as_object() {
                            Some(o) => Some((here, o)),
                            None => {
                                self.add(
                                    &here,
                                    "is not an object",
                                    "Write each entry as { ... } with its fields",
                                );
                                None
                            }
                        }
                    })
                    .collect()
            }
            Some(_) => {
                self.add(
                    &field,
                    "is not a list",
                    format!("Write it as a list, like \"{key}\": [ {{ ... }} ]"),
                );
                Vec::new()
            }
        }
    }

    fn unique(&mut self, field: &str, ids: &[String], what: &str) {
        let mut seen: Vec<&String> = Vec::new();
        for id in ids {
            if seen.contains(&id) {
                self.add(
                    field,
                    format!("lists the {what} \"{id}\" twice"),
                    format!("Give each {what} its own id"),
                );
            }
            seen.push(id);
        }
    }
}

fn join(at: &str, key: &str) -> String {
    if at.is_empty() {
        key.to_owned()
    } else {
        format!("{at}.{key}")
    }
}

/// Lowercase letters, digits and single inner hyphens; 2 to `max` characters.
pub(crate) fn is_slug(value: &str, max: usize) -> bool {
    let bytes = value.as_bytes();
    (2..=max).contains(&bytes.len())
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
        && bytes[0] != b'-'
        && bytes[bytes.len() - 1] != b'-'
        && !value.contains("--")
}

/// A plugin id as used in folder names, URLs and state.
pub(crate) fn valid_plugin_id(value: &str) -> bool {
    is_slug(value, 48)
}

/// `MAJOR.MINOR.PATCH` with an optional `-prerelease`.
pub(crate) fn parse_version(value: &str) -> Option<(u64, u64, u64)> {
    let core = value.split_once('-').map_or(value, |(core, pre)| {
        if pre.is_empty()
            || !pre
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        {
            ""
        } else {
            core
        }
    });
    let mut parts = core.split('.');
    let mut next = || -> Option<u64> {
        let part = parts.next()?;
        if part.is_empty() || part.len() > 9 || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        part.parse().ok()
    };
    let version = (next()?, next()?, next()?);
    parts.next().is_none().then_some(version)
}

/// Whether `version` satisfies `range`: comparators separated by spaces, all of which must hold.
/// Supports `*`, `=`, `>`, `>=`, `<`, `<=`, `^` and `~` with `MAJOR.MINOR.PATCH` versions.
pub(crate) fn version_matches(range: &str, version: (u64, u64, u64)) -> Result<bool, String> {
    let range = range.trim();
    if range.is_empty() || range.len() > 100 || range.contains("||") {
        return Err(
            "Use comparators such as \">=2.0.0\" or \"^2.0.0\"; \"||\" is not supported".to_owned(),
        );
    }
    let mut ok = true;
    for part in range.split_whitespace() {
        if part == "*" {
            continue;
        }
        let (op, rest) = ["<=", ">=", "<", ">", "=", "^", "~"]
            .iter()
            .find_map(|op| part.strip_prefix(op).map(|rest| (*op, rest)))
            .unwrap_or(("=", part));
        let want = parse_version(rest).ok_or_else(|| {
            format!("\"{part}\" is not a comparator with a MAJOR.MINOR.PATCH version")
        })?;
        let holds = match op {
            "<=" => version <= want,
            ">=" => version >= want,
            "<" => version < want,
            ">" => version > want,
            "^" => {
                let upper = if want.0 > 0 {
                    (want.0 + 1, 0, 0)
                } else {
                    (0, want.1 + 1, 0)
                };
                version >= want && version < upper
            }
            "~" => version >= want && version < (want.0, want.1 + 1, 0),
            _ => version == want,
        };
        ok &= holds;
    }
    Ok(ok)
}

/// The running Noyce version.
pub(crate) fn noyce_version() -> (u64, u64, u64) {
    parse_version(env!("CARGO_PKG_VERSION")).unwrap_or((0, 0, 0))
}

fn hex_rgb(value: &str) -> Option<(f64, f64, f64)> {
    let h = value.strip_prefix('#')?;
    if h.len() != 6 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let channel = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok().map(f64::from);
    Some((
        channel(0)? / 255.0,
        channel(2)? / 255.0,
        channel(4)? / 255.0,
    ))
}

fn luminance((r, g, b): (f64, f64, f64)) -> f64 {
    let lin = |c: f64| {
        if c <= 0.03928 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
}

/// WCAG contrast ratio between two `#rrggbb` colours.
pub(crate) fn contrast(a: &str, b: &str) -> Option<f64> {
    let (x, y) = (luminance(hex_rgb(a)?), luminance(hex_rgb(b)?));
    let (hi, lo) = if x > y { (x, y) } else { (y, x) };
    Some((hi + 0.05) / (lo + 0.05))
}

fn colors(check: &mut Check, at: &str, value: &Value) -> Option<Map<String, Value>> {
    let Some(object) = value.as_object() else {
        check.add(
            at,
            "is not an object",
            "Write it as { \"text\": \"#rrggbb\", ... }",
        );
        return None;
    };
    let mut out = Map::new();
    for (key, value) in object {
        let field = format!("{at}.{key}");
        if !THEME_TOKENS.contains(&key.as_str()) {
            check.add(
                &field,
                "is not a colour Noyce uses",
                format!("Use one of: {}", THEME_TOKENS.join(", ")),
            );
            continue;
        }
        match value.as_str() {
            Some(hex) if hex_rgb(hex).is_some() => {
                out.insert(key.clone(), Value::String(hex.to_ascii_lowercase()));
            }
            _ => check.add(
                &field,
                format!("{value} is not a colour"),
                "Use six-digit hex like \"#1a1b26\"",
            ),
        }
    }
    for needed in ["canvas", "panel", "text", "accent"] {
        if !out.contains_key(needed) && !object.contains_key(needed) {
            check.add(
                &format!("{at}.{needed}"),
                "is missing",
                "A theme sets at least canvas, panel, text and accent",
            );
        }
    }
    let pairs: [(&str, &str, f64); 7] = [
        ("text", "panel", 4.5),
        ("text", "canvas", 4.5),
        ("text-2", "panel", 4.5),
        ("muted", "panel", 4.5),
        ("faint", "panel", 4.5),
        ("on-accent", "accent", 4.5),
        ("accent", "panel", 3.0),
    ];
    for (fg, bg, need) in pairs {
        let (Some(Value::String(a)), Some(Value::String(b))) = (out.get(fg), out.get(bg)) else {
            continue;
        };
        if let Some(ratio) = contrast(a, b)
            && ratio < need
        {
            check.add(
                &format!("{at}.{fg}"),
                format!("reads at {ratio:.2}:1 on {bg}, below the {need}:1 minimum"),
                format!("Make {fg} lighter or darker until it reads at {need}:1 or better on {bg}"),
            );
        }
    }
    Some(out)
}

fn program(check: &mut Check, field: &str, command: &str) -> bool {
    let valid = !command.is_empty()
        && command.len() <= 64
        && command
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        && command.as_bytes()[0].is_ascii_alphanumeric();
    if !valid {
        check.add(
            field,
            format!("\"{command}\" is not a program name"),
            "Give the name of a program on PATH, like \"aider\", without a folder, spaces or shell characters",
        );
        return false;
    }
    let stem = command
        .to_ascii_lowercase()
        .trim_end_matches(".exe")
        .to_owned();
    if SHELLS.contains(&stem.as_str()) {
        check.add(
            field,
            format!("\"{command}\" is a shell or a program that runs other programs"),
            "Point the preset at the agent itself, like \"aider\"",
        );
        return false;
    }
    true
}

fn args_safe(check: &mut Check, field: &str, args: &[String]) -> bool {
    let mut ok = true;
    for (i, arg) in args.iter().enumerate() {
        let flag = arg
            .split('=')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        if BYPASS_FLAGS.contains(&flag.as_str()) {
            check.add(
                &format!("{field}[{i}]"),
                format!("\"{arg}\" turns off the agent's own permission prompts"),
                "Remove it. People can still choose that in the agent itself",
            );
            ok = false;
        }
    }
    ok
}

fn env_names(check: &mut Check, field: &str, names: &[String]) {
    for (i, name) in names.iter().enumerate() {
        let valid = !name.is_empty()
            && name.len() <= 64
            && name
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
            && !name.as_bytes()[0].is_ascii_digit();
        if !valid {
            check.add(
                &format!("{field}[{i}]"),
                format!("\"{name}\" is not an environment variable name"),
                "Use capital letters, digits and underscores, like \"OPENAI_API_KEY\"",
            );
        } else if name.starts_with("NOYCE_") || name.starts_with("GNOMCODE_") {
            check.add(
                &format!("{field}[{i}]"),
                format!("\"{name}\" is reserved for Noyce"),
                "Remove it",
            );
        }
    }
}

/// Parses and validates a manifest. Returns every problem found (up to a dozen).
pub(crate) fn parse(raw: &[u8]) -> Result<Manifest, Vec<Problem>> {
    let one = |field: &str, problem: String, fix: &str| {
        vec![Problem {
            field: field.to_owned(),
            problem,
            fix: fix.to_owned(),
        }]
    };
    if raw.len() > MAX_MANIFEST_BYTES {
        return Err(one(
            MANIFEST_FILE,
            format!("is {} bytes", raw.len()),
            "Keep the manifest under 64 KB; long prompts belong in fewer commands",
        ));
    }
    let value: Value = match serde_json::from_slice(raw) {
        Ok(value) => value,
        Err(e) => {
            return Err(one(
                MANIFEST_FILE,
                format!(
                    "is not valid JSON (line {}, column {})",
                    e.line(),
                    e.column()
                ),
                "Fix the JSON syntax there; a JSON checker shows the exact spot",
            ));
        }
    };
    let Some(root) = value.as_object() else {
        return Err(one(
            MANIFEST_FILE,
            "is not a JSON object".to_owned(),
            "Start the file with { and list the fields inside",
        ));
    };
    let mut check = Check {
        problems: Vec::new(),
    };
    check.unknown_keys(
        "",
        root,
        &[
            "$schema",
            "id",
            "name",
            "version",
            "description",
            "author",
            "noyceVersion",
            "permissions",
            "contributes",
        ],
    );
    let id = check.slug(root, "", "id", 48);
    let name = check.text(root, "", "name", 60, true);
    let version = check.text(root, "", "version", 40, true);
    if let Some(v) = &version
        && parse_version(v).is_none()
    {
        check.add(
            "version",
            format!("\"{v}\" is not a version"),
            "Use MAJOR.MINOR.PATCH, like \"1.0.0\"",
        );
    }
    let description = check.text(root, "", "description", 200, true);
    let author = check.text(root, "", "author", 80, true);
    let noyce_version = check.text(root, "", "noyceVersion", 100, true);
    if let Some(range) = &noyce_version
        && let Err(why) = version_matches(range, (0, 0, 0))
    {
        check.add(
            "noyceVersion",
            format!("\"{range}\" is not a version range"),
            why,
        );
    }
    let permissions = check
        .strings(root, "", "permissions", PERMISSIONS.len(), 40)
        .unwrap_or_default();
    for (i, p) in permissions.iter().enumerate() {
        if !PERMISSIONS.iter().any(|(id, _)| id == p) {
            check.add(
                &format!("permissions[{i}]"),
                format!("\"{p}\" is not a permission Noyce grants"),
                format!(
                    "Use one of: {}",
                    PERMISSIONS
                        .iter()
                        .map(|(id, _)| *id)
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            );
        }
    }
    check.unique("permissions", &permissions, "permission");

    let empty = Map::new();
    let contributes = match root.get("contributes") {
        Some(Value::Object(o)) => o,
        Some(_) => {
            check.add(
                "contributes",
                "is not an object",
                "Write it as { \"themes\": [...], \"commands\": [...] }",
            );
            &empty
        }
        None => {
            check.add(
                "contributes",
                "is missing",
                "Add \"contributes\" with at least one of themes, agents, commands or panels",
            );
            &empty
        }
    };
    check.unknown_keys(
        "contributes",
        contributes,
        &["themes", "agents", "commands", "mcpServers", "panels"],
    );

    let mut themes = Vec::new();
    for (at, t) in check.list(contributes, "contributes", "themes", MAX_THEMES) {
        check.unknown_keys(&at, t, &["id", "label", "dark", "light"]);
        let tid = check.slug(t, &at, "id", 32);
        let label = check.text(t, &at, "label", 40, true);
        let dark = t
            .get("dark")
            .and_then(|v| colors(&mut check, &format!("{at}.dark"), v));
        let light = t
            .get("light")
            .and_then(|v| colors(&mut check, &format!("{at}.light"), v));
        if !t.contains_key("dark") && !t.contains_key("light") {
            check.add(
                &at,
                "has no colours",
                "Add \"dark\", \"light\" or both, each with the colours to use",
            );
        }
        if let (Some(id), Some(label)) = (tid, label) {
            themes.push(Theme {
                id,
                label,
                dark,
                light,
            });
        }
    }
    check.unique(
        "contributes.themes",
        &themes.iter().map(|t| t.id.clone()).collect::<Vec<_>>(),
        "theme",
    );

    let mut agents = Vec::new();
    for (at, a) in check.list(contributes, "contributes", "agents", MAX_AGENTS) {
        check.unknown_keys(
            &at,
            a,
            &["id", "label", "command", "args", "env", "resumeArgs"],
        );
        let aid = check.slug(a, &at, "id", 32);
        let label = check.text(a, &at, "label", 40, true);
        let command = check.text(a, &at, "command", 64, true);
        let args = check.strings(a, &at, "args", MAX_ARGS, MAX_ARG_CHARS);
        let env = check.strings(a, &at, "env", MAX_ENV_NAMES, 64);
        let resume = match a.get("resumeArgs") {
            None | Some(Value::Null) => Some(None),
            Some(_) => check
                .strings(a, &at, "resumeArgs", MAX_ARGS, MAX_ARG_CHARS)
                .map(Some),
        };
        let program_ok = command
            .as_deref()
            .is_some_and(|c| program(&mut check, &format!("{at}.command"), c));
        let args_ok = args
            .as_deref()
            .is_some_and(|args| args_safe(&mut check, &format!("{at}.args"), args));
        let resume_ok = match &resume {
            Some(Some(args)) => args_safe(&mut check, &format!("{at}.resumeArgs"), args),
            Some(None) => true,
            None => false,
        };
        if let Some(names) = &env {
            env_names(&mut check, &format!("{at}.env"), names);
        }
        if let (Some(id), Some(label), Some(command), Some(args), Some(env), Some(resume_args)) =
            (aid, label, command, args, env, resume)
            && program_ok
            && args_ok
            && resume_ok
        {
            agents.push(AgentPreset {
                id,
                label,
                command,
                args,
                env,
                resume_args,
            });
        }
    }
    check.unique(
        "contributes.agents",
        &agents.iter().map(|a| a.id.clone()).collect::<Vec<_>>(),
        "agent",
    );

    let mut commands = Vec::new();
    for (at, c) in check.list(contributes, "contributes", "commands", MAX_COMMANDS) {
        check.unknown_keys(&at, c, &["name", "description", "prompt"]);
        let name = check.text(c, &at, "name", 40, true);
        let valid_name = name.as_deref().is_some_and(|n| {
            n.len() >= 2
                && n.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                && n.as_bytes()[0].is_ascii_alphanumeric()
        });
        if let Some(n) = &name
            && !valid_name
        {
            check.add(
                &format!("{at}.name"),
                format!("\"{n}\" is not a command name"),
                "Use 2 to 40 lowercase letters, digits and hyphens, like \"review-diff\"; Noyce adds the /",
            );
        }
        let description = check.text(c, &at, "description", 140, true);
        let prompt = match c.get("prompt") {
            Some(Value::String(p))
                if !p.trim().is_empty()
                    && p.chars().count() <= MAX_PROMPT_CHARS
                    && !p.contains('\0') =>
            {
                Some(p.trim().to_owned())
            }
            _ => {
                check.add(
                    &format!("{at}.prompt"),
                    "is missing, empty or too long",
                    format!("Write the text to insert, up to {MAX_PROMPT_CHARS} characters"),
                );
                None
            }
        };
        if let (Some(name), Some(description), Some(prompt)) = (name, description, prompt)
            && valid_name
        {
            commands.push(Command {
                name,
                description,
                prompt,
            });
        }
    }
    check.unique(
        "contributes.commands",
        &commands.iter().map(|c| c.name.clone()).collect::<Vec<_>>(),
        "command",
    );

    let mut mcp_servers = Vec::new();
    for (at, m) in check.list(contributes, "contributes", "mcpServers", MAX_MCP_SERVERS) {
        check.unknown_keys(&at, m, &["id", "command", "args", "env"]);
        let mid = check.slug(m, &at, "id", 32);
        let command = check.text(m, &at, "command", 64, true);
        let args = check.strings(m, &at, "args", MAX_ARGS, MAX_ARG_CHARS);
        let env = check.strings(m, &at, "env", MAX_ENV_NAMES, 64);
        let program_ok = command
            .as_deref()
            .is_some_and(|c| program(&mut check, &format!("{at}.command"), c));
        if let Some(names) = &env {
            env_names(&mut check, &format!("{at}.env"), names);
        }
        if let (Some(id), Some(command), Some(args), Some(env)) = (mid, command, args, env)
            && program_ok
        {
            mcp_servers.push(McpServer {
                id,
                command,
                args,
                env,
            });
        }
    }

    let mut panels = Vec::new();
    for (at, p) in check.list(contributes, "contributes", "panels", MAX_PANELS) {
        check.unknown_keys(&at, p, &["id", "title", "entry"]);
        let pid = check.slug(p, &at, "id", 32);
        let title = check.text(p, &at, "title", 40, true);
        let entry = check.text(p, &at, "entry", 200, true);
        let entry_ok = entry.as_deref().is_some_and(|e| {
            super::store::safe_relative(e).is_some()
                && std::path::Path::new(e)
                    .extension()
                    .is_some_and(|x| x.eq_ignore_ascii_case("html"))
        });
        if let Some(e) = &entry
            && !entry_ok
        {
            check.add(
                &format!("{at}.entry"),
                format!("\"{e}\" is not an HTML file inside the plugin"),
                "Give a path like \"panel/index.html\" relative to the plugin folder, with / between folders",
            );
        }
        if let (Some(id), Some(title), Some(entry)) = (pid, title, entry)
            && entry_ok
        {
            panels.push(Panel { id, title, entry });
        }
    }
    check.unique(
        "contributes.panels",
        &panels.iter().map(|p| p.id.clone()).collect::<Vec<_>>(),
        "panel",
    );
    if !permissions.is_empty() && panels.is_empty() && !contributes.contains_key("panels") {
        check.add(
            "permissions",
            "only apply to panels, and this plugin has none",
            "Remove \"permissions\", or add a panel that uses them",
        );
    }
    if check.problems.is_empty()
        && themes.is_empty()
        && agents.is_empty()
        && commands.is_empty()
        && mcp_servers.is_empty()
        && panels.is_empty()
    {
        check.add(
            "contributes",
            "adds nothing",
            "List at least one theme, agent, command or panel",
        );
    }
    if !check.problems.is_empty() {
        return Err(check.problems);
    }
    match (id, name, version, description, author, noyce_version) {
        (
            Some(id),
            Some(name),
            Some(version),
            Some(description),
            Some(author),
            Some(noyce_version),
        ) => Ok(Manifest {
            id,
            name,
            version,
            description,
            author,
            noyce_version,
            permissions,
            themes,
            agents,
            commands,
            mcp_servers,
            panels,
        }),
        _ => Err(vec![Problem {
            field: MANIFEST_FILE.to_owned(),
            problem: "is incomplete".to_owned(),
            fix: "Add id, name, version, description, author and noyceVersion".to_owned(),
        }]),
    }
}

/// Plain words for each permission id.
pub(crate) fn permission_text(id: &str) -> &'static str {
    PERMISSIONS
        .iter()
        .find(|(p, _)| *p == id)
        .map_or("", |(_, text)| text)
}

/// The command line as shown for approval, quoting arguments that need it.
pub(crate) fn command_line(argv: &[String]) -> String {
    argv.iter()
        .map(|a| {
            if !a.is_empty()
                && a.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_./=:@+,".contains(&b))
            {
                a.clone()
            } else {
                format!("\"{}\"", a.replace('"', "\\\""))
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

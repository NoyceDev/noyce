//! Installed plugins on disk. Each lives in `<noyce home>/plugins/<id>/`; `plugins.json` beside
//! them records whether it is on, where it came from and the fingerprint of what the person
//! approved (agent commands and panel permissions). A plugin whose approved fingerprint no longer
//! matches its manifest adds nothing until it is reviewed again.
//!
//! Adding a plugin is two steps: stage (copy into `.staging/<id>/`, validate, describe) and
//! commit (move into place). Nothing a plugin ships is ever run by Noyce: files are copied,
//! read as JSON, or served to a sandboxed panel.

use super::manifest::{self, MANIFEST_FILE, Manifest, Problem};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command as Process, Stdio};
use std::time::{Duration, Instant, SystemTime};

/// Most files one plugin may hold.
pub(crate) const MAX_FILES: usize = 200;
/// Largest single file.
pub(crate) const MAX_FILE_BYTES: u64 = 1024 * 1024;
/// Largest plugin in total.
pub(crate) const MAX_TOTAL_BYTES: u64 = 2 * 1024 * 1024;
const MAX_DEPTH: usize = 8;
const STATE_FILE: &str = "plugins.json";
const STAGING: &str = ".staging";
const GIT_TIMEOUT: Duration = Duration::from_secs(120);
const STAGE_TTL: Duration = Duration::from_secs(3600);

/// A failure in plain words, with what to do next; `problems` lists manifest issues.
#[derive(Debug)]
pub(crate) struct Failure {
    pub message: String,
    pub problems: Vec<Problem>,
}

impl Failure {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            problems: Vec::new(),
        }
    }
}

type Result<T> = std::result::Result<T, Failure>;

/// Where a plugin came from, for updates and for the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub(crate) enum Source {
    Folder {
        path: String,
    },
    Zip {
        name: String,
    },
    Git {
        url: String,
        #[serde(default)]
        reference: Option<String>,
        commit: String,
    },
}

impl Source {
    fn label(&self) -> String {
        match self {
            Self::Folder { path } => format!("Folder {path}"),
            Self::Zip { name } => format!("Zip file {name}"),
            Self::Git {
                url,
                reference,
                commit,
            } => {
                let short: String = commit.chars().take(7).collect();
                match reference {
                    Some(r) => format!("{url} at {r} ({short})"),
                    None => format!("{url} ({short})"),
                }
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Record {
    enabled: bool,
    source: Source,
    installed_at: String,
    /// Fingerprint of the agent commands and permissions the person approved.
    #[serde(default)]
    approved: Option<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct State {
    #[serde(default)]
    plugins: BTreeMap<String, Record>,
}

#[derive(Debug, Serialize, Deserialize)]
struct StageMeta {
    source: Source,
}

/// The plugins folder under the Noyce data folder.
pub(crate) fn root() -> PathBuf {
    noyce_platform::noyce_home().join("plugins")
}

fn segment_ok(segment: &str) -> bool {
    const RESERVED: &[&str] = &[
        "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
        "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
    ];
    let stem = segment
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    !segment.is_empty()
        && segment.len() <= 100
        && !segment.starts_with('.')
        && !segment.ends_with('.')
        && !segment.ends_with(' ')
        && !segment.chars().any(|c| {
            c.is_control() || matches!(c, '\\' | '/' | ':' | '<' | '>' | '"' | '|' | '?' | '*')
        })
        && !RESERVED.contains(&stem.as_str())
}

/// A plugin-relative path with `/` separators, as a path below the plugin folder; `None` when it
/// could leave the folder, names a hidden file or is otherwise unsafe.
pub(crate) fn safe_relative(path: &str) -> Option<PathBuf> {
    if path.is_empty() || path.len() > 240 {
        return None;
    }
    let mut out = PathBuf::new();
    let mut depth = 0;
    for segment in path.split('/') {
        if !segment_ok(segment) {
            return None;
        }
        depth += 1;
        out.push(segment);
    }
    (depth <= MAX_DEPTH).then_some(out)
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

fn random_id() -> Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes)
        .map_err(|_| Failure::new("Noyce could not prepare a folder for the plugin. Try again."))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn valid_stage_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn io_failure(what: &str) -> impl Fn(std::io::Error) -> Failure + '_ {
    move |e| {
        Failure::new(format!(
            "Noyce could not {what}: {e}. Check that the plugins folder is writable and has space, then try again."
        ))
    }
}

fn load_state(root: &Path) -> State {
    fs::read(root.join(STATE_FILE))
        .ok()
        .and_then(|raw| serde_json::from_slice(&raw).ok())
        .unwrap_or_default()
}

/// The plugin list for a change. Unlike [`load_state`], a list that exists but can't be read is
/// an error, so a change never replaces it with a list that forgot every installed plugin.
fn load_state_for_change(root: &Path) -> Result<State> {
    match fs::read(root.join(STATE_FILE)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(State::default()),
        Err(e) => Err(io_failure("read the plugin list")(e)),
        Ok(raw) => serde_json::from_slice(&raw).map_err(|_| {
            Failure::new(
                "Noyce's plugin list (plugins.json in the plugins folder) is damaged, so nothing was changed to keep your installed plugins. Restore plugins.json from a backup, or move it out of the plugins folder and add your plugins again.",
            )
        }),
    }
}

fn save_state(root: &Path, state: &State) -> Result<()> {
    fs::create_dir_all(root).map_err(io_failure("create the plugins folder"))?;
    let bytes = serde_json::to_vec_pretty(state)
        .map_err(|_| Failure::new("Noyce could not save the plugin list. Try again."))?;
    let tmp = root.join(format!("{STATE_FILE}.tmp"));
    fs::write(&tmp, bytes).map_err(io_failure("save the plugin list"))?;
    fs::rename(&tmp, root.join(STATE_FILE)).map_err(io_failure("save the plugin list"))
}

/// What the person approves: the exact agent commands and the panel permissions.
pub(crate) fn fingerprint(m: &Manifest) -> String {
    let mut permissions = m.permissions.clone();
    permissions.sort();
    let agents: Vec<Value> = m
        .agents
        .iter()
        .map(|a| json!([a.id, a.argv(), a.resume_argv()]))
        .collect();
    let canonical = json!({"agents": agents, "permissions": permissions});
    let digest = Sha256::digest(canonical.to_string().as_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

fn read_manifest(dir: &Path) -> Result<Manifest> {
    let path = dir.join(MANIFEST_FILE);
    let meta = fs::symlink_metadata(&path).map_err(|_| {
        Failure::new(format!(
            "There is no {MANIFEST_FILE} at the top of this plugin. Choose the folder (or zip) that holds it."
        ))
    })?;
    if !meta.is_file() || meta.len() > manifest::MAX_MANIFEST_BYTES as u64 {
        return Err(Failure::new(format!(
            "{MANIFEST_FILE} is not a regular file under 64 KB. Replace it with the plugin's manifest."
        )));
    }
    let raw = fs::read(&path).map_err(io_failure("read the plugin manifest"))?;
    manifest::parse(&raw).map_err(|problems| Failure {
        message: format!(
            "{MANIFEST_FILE} has {} problem{}. Fix {} and try again.",
            problems.len(),
            if problems.len() == 1 { "" } else { "s" },
            if problems.len() == 1 { "it" } else { "them" }
        ),
        problems,
    })
}

fn compatible(m: &Manifest) -> std::result::Result<(), String> {
    let current = manifest::noyce_version();
    match manifest::version_matches(&m.noyce_version, current) {
        Ok(true) => Ok(()),
        Ok(false) => Err(format!(
            "{} needs Noyce {}; this is Noyce {}.{}.{}. Update Noyce, or ask the author for a version that supports it.",
            m.name, m.noyce_version, current.0, current.1, current.2
        )),
        Err(why) => Err(format!("noyceVersion is not a version range: {why}.")),
    }
}

fn check_panels(dir: &Path, m: &Manifest) -> Result<()> {
    for panel in &m.panels {
        let ok = safe_relative(&panel.entry)
            .map(|rel| dir.join(rel))
            .and_then(|p| fs::symlink_metadata(p).ok())
            .is_some_and(|meta| meta.is_file());
        if !ok {
            return Err(Failure {
                message: format!(
                    "The panel \"{}\" points to {}, which is not in the plugin. Add the file or fix the path.",
                    panel.title, panel.entry
                ),
                problems: vec![Problem {
                    field: "contributes.panels.entry".to_owned(),
                    problem: format!("{} is missing", panel.entry),
                    fix: "Add the HTML file at that path inside the plugin folder".to_owned(),
                }],
            });
        }
    }
    Ok(())
}

struct Budget {
    files: usize,
    bytes: u64,
}

impl Budget {
    fn take(&mut self, size: u64, name: &str) -> Result<()> {
        self.files += 1;
        self.bytes += size;
        if size > MAX_FILE_BYTES {
            return Err(Failure::new(format!(
                "{name} is larger than 1 MB. Plugins hold small files only; remove it or make it smaller."
            )));
        }
        if self.files > MAX_FILES {
            return Err(Failure::new(format!(
                "The plugin has more than {MAX_FILES} files. Remove files it does not need (build output, tests, node_modules)."
            )));
        }
        if self.bytes > MAX_TOTAL_BYTES {
            return Err(Failure::new(
                "The plugin is larger than 2 MB in total. Remove files it does not need (build output, tests, node_modules).",
            ));
        }
        Ok(())
    }
}

/// Copies a plugin folder, skipping hidden entries (`.git` included) and refusing links.
fn copy_tree(from: &Path, to: &Path, depth: usize, budget: &mut Budget) -> Result<()> {
    if depth > MAX_DEPTH {
        return Err(Failure::new(
            "The plugin's folders are nested more than 8 deep. Flatten them.",
        ));
    }
    fs::create_dir_all(to).map_err(io_failure("copy the plugin"))?;
    let entries = fs::read_dir(from).map_err(io_failure("read the plugin folder"))?;
    let mut names: Vec<_> = entries.filter_map(std::result::Result::ok).collect();
    names.sort_by_key(fs::DirEntry::file_name);
    for entry in names {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            return Err(Failure::new(
                "A file name in the plugin is not valid text. Rename it.",
            ));
        };
        if name.starts_with('.') {
            continue;
        }
        if !segment_ok(name) {
            return Err(Failure::new(format!(
                "\"{name}\" is not a file name Noyce accepts in a plugin. Rename it with letters, digits, dashes and dots."
            )));
        }
        let meta =
            fs::symlink_metadata(entry.path()).map_err(io_failure("read the plugin folder"))?;
        if meta.file_type().is_symlink() {
            return Err(Failure::new(format!(
                "\"{name}\" is a link. Plugins cannot contain links; replace it with the real file."
            )));
        }
        let target = to.join(name);
        if meta.is_dir() {
            copy_tree(&entry.path(), &target, depth + 1, budget)?;
        } else if meta.is_file() {
            budget.take(meta.len(), name)?;
            fs::copy(entry.path(), &target).map_err(io_failure("copy the plugin"))?;
        }
    }
    Ok(())
}

fn staging(root: &Path) -> PathBuf {
    root.join(STAGING)
}

fn clean_old_stages(root: &Path) {
    let Ok(entries) = fs::read_dir(staging(root)) else {
        return;
    };
    for entry in entries.flatten() {
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| SystemTime::now().duration_since(t).ok())
            .is_some_and(|age| age > STAGE_TTL);
        if old {
            let path = entry.path();
            let _ = if path.is_dir() {
                fs::remove_dir_all(&path)
            } else {
                fs::remove_file(&path)
            };
        }
    }
}

fn new_stage(root: &Path) -> Result<(String, PathBuf)> {
    clean_old_stages(root);
    let id = random_id()?;
    let dir = staging(root).join(&id);
    fs::create_dir_all(&dir).map_err(io_failure("prepare a folder for the plugin"))?;
    Ok((id, dir))
}

fn drop_stage(root: &Path, id: &str) {
    let base = staging(root);
    let _ = fs::remove_dir_all(base.join(id));
    let _ = fs::remove_dir_all(base.join(format!("{id}-clone")));
    let _ = fs::remove_file(base.join(format!("{id}.json")));
}

/// Validates a staged plugin and describes it for the review step.
fn finish_stage(root: &Path, id: &str, dir: &Path, source: Source) -> Result<Value> {
    let result = (|| {
        let m = read_manifest(dir)?;
        compatible(&m).map_err(Failure::new)?;
        check_panels(dir, &m)?;
        let meta = serde_json::to_vec(&StageMeta {
            source: source.clone(),
        })
        .map_err(|_| Failure::new("Noyce could not prepare the plugin. Try again."))?;
        fs::write(staging(root).join(format!("{id}.json")), meta)
            .map_err(io_failure("prepare the plugin"))?;
        let state = load_state(root);
        let existing = state.plugins.get(&m.id);
        let installed_version = existing
            .and_then(|_| read_manifest(&root.join(&m.id)).ok())
            .map(|old| old.version);
        Ok(review(
            &m,
            Some(id),
            &source,
            installed_version,
            existing.is_some_and(|r| r.enabled),
        ))
    })();
    if result.is_err() {
        drop_stage(root, id);
    }
    result
}

fn agent_installed(command: &str) -> bool {
    noyce_platform::executables::resolve_terminal_executable(command).is_some()
}

/// The review: everything the plugin adds and may access, in plain words.
fn review(
    m: &Manifest,
    stage_id: Option<&str>,
    source: &Source,
    installed_version: Option<String>,
    was_enabled: bool,
) -> Value {
    json!({
        "type": "plugin_review",
        "stage_id": stage_id,
        "id": m.id,
        "name": m.name,
        "version": m.version,
        "description": m.description,
        "author": m.author,
        "source": source.label(),
        "installed_version": installed_version,
        "was_enabled": was_enabled,
        "themes": m.themes.iter().map(|t| &t.label).collect::<Vec<_>>(),
        "commands": m.commands.iter().map(|c| json!({"name": c.name, "description": c.description})).collect::<Vec<_>>(),
        "agents": m.agents.iter().map(|a| json!({
            "label": a.label,
            "command_line": manifest::command_line(&a.argv()),
            "resume_line": a.resume_argv().map(|argv| manifest::command_line(&argv)),
            "env": a.env,
            "installed": agent_installed(&a.command),
        })).collect::<Vec<_>>(),
        "panels": m.panels.iter().map(|p| &p.title).collect::<Vec<_>>(),
        "permissions": m.permissions.iter().map(|p| json!({"id": p, "text": manifest::permission_text(p)})).collect::<Vec<_>>(),
        "mcp_servers": m.mcp_servers.iter().map(|s| json!({
            "id": s.id,
            "command_line": manifest::command_line(&std::iter::once(s.command.clone()).chain(s.args.iter().cloned()).collect::<Vec<_>>()),
            "env": s.env,
        })).collect::<Vec<_>>(),
    })
}

/// Stages a plugin from a folder on this computer.
pub(crate) fn stage_folder(root: &Path, path: &str) -> Result<Value> {
    let folder = PathBuf::from(path.trim());
    if !folder.is_absolute() || !folder.is_dir() {
        return Err(Failure::new(
            "That folder does not exist on this computer. Choose the plugin's folder again.",
        ));
    }
    let (id, dir) = new_stage(root)?;
    let copied = copy_tree(&folder, &dir, 0, &mut Budget { files: 0, bytes: 0 });
    if let Err(e) = copied {
        drop_stage(root, &id);
        return Err(e);
    }
    let source = Source::Folder {
        path: folder.to_string_lossy().into_owned(),
    };
    finish_stage(root, &id, &dir, source)
}

/// Stages a plugin from files the app read out of a zip file.
pub(crate) fn stage_files(root: &Path, name: &str, files: &[(String, Vec<u8>)]) -> Result<Value> {
    if files.is_empty() {
        return Err(Failure::new(
            "The zip file is empty. Choose the plugin's zip file again.",
        ));
    }
    // A zip of a folder holds `folder/noyce-plugin.json`: install what is inside that folder.
    let prefix = if files.iter().any(|(p, _)| p == MANIFEST_FILE) {
        String::new()
    } else {
        let first = files[0].0.split('/').next().unwrap_or_default().to_owned();
        let shared = files
            .iter()
            .all(|(p, _)| p.split_once('/').is_some_and(|(head, _)| head == first));
        if shared
            && files
                .iter()
                .any(|(p, _)| *p == format!("{first}/{MANIFEST_FILE}"))
        {
            format!("{first}/")
        } else {
            String::new()
        }
    };
    let (id, dir) = new_stage(root)?;
    let written = (|| {
        let mut budget = Budget { files: 0, bytes: 0 };
        for (path, bytes) in files {
            let inner = path.strip_prefix(&prefix).unwrap_or(path);
            if inner.split('/').any(|s| s.starts_with('.')) {
                continue;
            }
            let rel = safe_relative(inner).ok_or_else(|| {
                Failure::new(format!(
                    "The zip holds \"{path}\", a path Noyce does not accept (it leaves the plugin folder or has unusual characters). Rebuild the zip from the plugin folder."
                ))
            })?;
            budget.take(bytes.len() as u64, inner)?;
            let target = dir.join(rel);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(io_failure("unpack the plugin"))?;
            }
            fs::write(&target, bytes).map_err(io_failure("unpack the plugin"))?;
        }
        Ok(())
    })();
    if let Err(e) = written {
        drop_stage(root, &id);
        return Err(e);
    }
    let name: String = name.chars().filter(|c| !c.is_control()).take(120).collect();
    finish_stage(root, &id, &dir, Source::Zip { name })
}

/// Whether `url` is a git address Noyce will clone: https, ssh, `user@host:path` or file.
pub(crate) fn valid_git_url(url: &str) -> bool {
    let scp = || {
        url.split_once('@').is_some_and(|(user, rest)| {
            !user.is_empty()
                && user
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
                && rest.split_once(':').is_some_and(|(host, path)| {
                    !host.is_empty()
                        && host
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
                        && !path.is_empty()
                })
        })
    };
    url.len() <= 400
        && !url.starts_with('-')
        && !url.chars().any(|c| c.is_control() || c.is_whitespace())
        && (url.starts_with("https://")
            || url.starts_with("ssh://")
            || url.starts_with("file://")
            || scp())
}

/// A tag, branch or commit to check out.
pub(crate) fn valid_reference(reference: &str) -> bool {
    !reference.is_empty()
        && reference.len() <= 100
        && reference.as_bytes()[0].is_ascii_alphanumeric()
        && !reference.contains("..")
        && !reference.ends_with('/')
        && reference
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'/'))
}

fn is_commit(reference: &str) -> bool {
    (7..=40).contains(&reference.len()) && reference.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Runs git with prompts off, ext transports off and a time limit; returns stdout.
fn git(args: &[&str], cwd: Option<&Path>, scratch: &Path) -> Result<String> {
    let out_path = scratch.with_extension("git-out");
    let err_path = scratch.with_extension("git-err");
    let stdout = fs::File::create(&out_path).map_err(io_failure("run git"))?;
    let stderr = fs::File::create(&err_path).map_err(io_failure("run git"))?;
    let mut command = Process::new("git");
    command
        .args(noyce_platform::executables::GIT_NO_BACKGROUND)
        .args([
            "-c",
            "protocol.ext.allow=never",
            "-c",
            "core.symlinks=false",
            "-c",
            "submodule.recurse=false",
        ])
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ASKPASS", "")
        .env("SSH_ASKPASS", "")
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(stderr);
    if let Some(dir) = cwd {
        command.current_dir(dir);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(0x0800_0000);
    }
    let mut child = command.spawn().map_err(|_| {
        Failure::new("Git is not installed or not on PATH. Install Git, then try again.")
    })?;
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() > GIT_TIMEOUT => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = fs::remove_file(&out_path);
                let _ = fs::remove_file(&err_path);
                return Err(Failure::new(
                    "Git took longer than 2 minutes. Check the address and your connection, then try again.",
                ));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => return Err(io_failure("run git")(e)),
        }
    };
    let out = fs::read_to_string(&out_path).unwrap_or_default();
    let err = fs::read_to_string(&err_path).unwrap_or_default();
    let _ = fs::remove_file(&out_path);
    let _ = fs::remove_file(&err_path);
    if status.success() {
        Ok(out)
    } else {
        let detail: String = err
            .lines()
            .rfind(|l| !l.trim().is_empty())
            .unwrap_or("git failed")
            .chars()
            .take(240)
            .collect();
        Err(Failure::new(format!(
            "Git could not get the plugin: {detail}. Check the address, the tag and that you can reach the repository, then try again."
        )))
    }
}

/// The newest version tag (`1.2.3` or `v1.2.3`) the repository offers.
fn newest_tag(url: &str, scratch: &Path) -> Result<Option<String>> {
    let listing = git(&["ls-remote", "--tags", "--refs", "--", url], None, scratch)?;
    Ok(listing
        .lines()
        .filter_map(|line| line.split('\t').nth(1)?.strip_prefix("refs/tags/"))
        .filter_map(|tag| {
            let version = manifest::parse_version(tag.strip_prefix('v').unwrap_or(tag))?;
            Some((version, tag.to_owned()))
        })
        .max()
        .map(|(_, tag)| tag))
}

/// Stages a plugin from a git repository: `reference` (tag, branch or commit), else the newest
/// version tag, else the default branch.
pub(crate) fn stage_git(root: &Path, url: &str, reference: Option<&str>) -> Result<Value> {
    let url = url.trim();
    if !valid_git_url(url) {
        return Err(Failure::new(
            "That is not a git address Noyce can use. Use an https://, ssh:// or git@host:path address.",
        ));
    }
    if let Some(r) = reference
        && !valid_reference(r)
    {
        return Err(Failure::new(
            "That tag or commit is not valid. Use a tag like v1.0.0, a branch name or a commit id.",
        ));
    }
    let (id, dir) = new_stage(root)?;
    let clone = staging(root).join(format!("{id}-clone"));
    let result = (|| {
        let reference = match reference {
            Some(r) => Some(r.to_owned()),
            None => newest_tag(url, &dir)?,
        };
        let clone_str = clone.to_string_lossy().into_owned();
        match reference.as_deref() {
            Some(r) if is_commit(r) => {
                git(
                    &["clone", "--quiet", "--no-checkout", "--", url, &clone_str],
                    None,
                    &dir,
                )?;
                git(&["checkout", "--quiet", "--detach", r], Some(&clone), &dir)?;
            }
            Some(r) => {
                git(
                    &[
                        "clone", "--quiet", "--depth", "1", "--branch", r, "--", url, &clone_str,
                    ],
                    None,
                    &dir,
                )?;
            }
            None => {
                git(
                    &["clone", "--quiet", "--depth", "1", "--", url, &clone_str],
                    None,
                    &dir,
                )?;
            }
        }
        let commit = git(&["rev-parse", "HEAD"], Some(&clone), &dir)?
            .trim()
            .to_owned();
        copy_tree(&clone, &dir, 0, &mut Budget { files: 0, bytes: 0 })?;
        let _ = fs::remove_dir_all(&clone);
        Ok(Source::Git {
            url: url.to_owned(),
            reference,
            commit,
        })
    })();
    match result {
        Ok(source) => finish_stage(root, &id, &dir, source),
        Err(e) => {
            drop_stage(root, &id);
            Err(e)
        }
    }
}

/// Stages the newer version of an installed plugin from where it came from.
pub(crate) fn stage_update(root: &Path, plugin: &str) -> Result<Value> {
    let state = load_state(root);
    let record = state
        .plugins
        .get(plugin)
        .ok_or_else(|| Failure::new("That plugin is not installed. Reload the list."))?;
    match &record.source {
        Source::Folder { path } => stage_folder(root, path),
        Source::Zip { .. } => Err(Failure::new(
            "This plugin came from a zip file. To update it, add the newer zip file.",
        )),
        Source::Git {
            url,
            reference,
            commit,
        } => {
            // A version tag moves to the newest version tag; a branch is fetched again.
            let follow = reference.as_deref().filter(|r| {
                manifest::parse_version(r.strip_prefix('v').unwrap_or(r)).is_none() && !is_commit(r)
            });
            let staged = stage_git(root, url, follow)?;
            let same = staged
                .get("stage_id")
                .and_then(Value::as_str)
                .and_then(|id| {
                    let raw = fs::read(staging(root).join(format!("{id}.json"))).ok()?;
                    let meta: StageMeta = serde_json::from_slice(&raw).ok()?;
                    match meta.source {
                        Source::Git { commit: new, .. } => Some((id.to_owned(), new == *commit)),
                        _ => None,
                    }
                });
            if let Some((id, true)) = same {
                drop_stage(root, &id);
                return Err(Failure::new(
                    "This plugin is already up to date: there is no newer version tag.",
                ));
            }
            Ok(staged)
        }
    }
}

/// A commit in progress: which plugin it replaces and the install time its saved record will
/// carry. It exists only while files are being moved, so a crash in between is undone.
#[derive(Debug, Serialize, Deserialize)]
struct CommitJournal {
    plugin: String,
    installed_at: String,
}

fn journal_path(root: &Path, stage_id: &str) -> PathBuf {
    staging(root).join(format!("{stage_id}.commit"))
}

/// Puts the files of an unfinished commit back: the new version returns to its stage and the
/// previous version (if any) to the plugins folder. False when a move failed.
fn undo_commit(root: &Path, stage_id: &str, plugin: &str) -> bool {
    let base = staging(root);
    let (dir, old, target) = (
        base.join(stage_id),
        base.join(format!("{stage_id}-old")),
        root.join(plugin),
    );
    // The new version is in place only when its stage folder is gone.
    if !dir.exists() && target.exists() && fs::rename(&target, &dir).is_err() {
        return false;
    }
    if old.exists() && (target.exists() || fs::rename(&old, &target).is_err()) {
        return false;
    }
    true
}

/// Finishes or undoes commits a crash interrupted: one whose record reached the plugin list
/// keeps its new files; any other gets its previous version back.
pub(crate) fn recover_interrupted(root: &Path) {
    let Ok(entries) = fs::read_dir(staging(root)) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("commit") {
            continue;
        }
        let Some(stage_id) = path.file_stem().and_then(|s| s.to_str()).map(str::to_owned) else {
            continue;
        };
        let Some(journal) = fs::read(&path)
            .ok()
            .and_then(|raw| serde_json::from_slice::<CommitJournal>(&raw).ok())
            .filter(|j| valid_stage_id(&stage_id) && manifest::valid_plugin_id(&j.plugin))
        else {
            let _ = fs::remove_file(&path);
            continue;
        };
        // An unreadable list can't say whether the commit finished; leave it for later.
        let Ok(state) = load_state_for_change(root) else {
            continue;
        };
        let committed = state
            .plugins
            .get(&journal.plugin)
            .is_some_and(|r| r.installed_at == journal.installed_at);
        if committed {
            let base = staging(root);
            let _ = fs::remove_dir_all(base.join(format!("{stage_id}-old")));
            let _ = fs::remove_file(base.join(format!("{stage_id}.json")));
            let _ = fs::remove_file(&path);
        } else if undo_commit(root, &stage_id, &journal.plugin) {
            let _ = fs::remove_file(&path);
        } else {
            tracing::warn!("An interrupted plugin install could not be undone yet");
        }
    }
}

/// Moves a staged plugin into place. `enable` turns it on and records the approval of what the
/// review showed. The previous version is kept until the plugin list is saved, and put back
/// if that save fails.
pub(crate) fn commit(root: &Path, stage_id: &str, enable: bool) -> Result<String> {
    if !valid_stage_id(stage_id) {
        return Err(Failure::new(
            "That review has expired. Add the plugin again.",
        ));
    }
    recover_interrupted(root);
    let mut state = load_state_for_change(root)?;
    let base = staging(root);
    let dir = base.join(stage_id);
    let meta: StageMeta = fs::read(base.join(format!("{stage_id}.json")))
        .ok()
        .and_then(|raw| serde_json::from_slice(&raw).ok())
        .ok_or_else(|| Failure::new("That review has expired. Add the plugin again."))?;
    let m = read_manifest(&dir)?;
    compatible(&m).map_err(Failure::new)?;
    check_panels(&dir, &m)?;
    let target = root.join(&m.id);
    let old = base.join(format!("{stage_id}-old"));
    let installed_at = now();
    let journal = journal_path(root, stage_id);
    let journal_bytes = serde_json::to_vec(&CommitJournal {
        plugin: m.id.clone(),
        installed_at: installed_at.clone(),
    })
    .map_err(|_| Failure::new("Noyce could not prepare the plugin. Try again."))?;
    fs::write(&journal, journal_bytes).map_err(io_failure("prepare the plugin"))?;
    if target.exists()
        && let Err(e) = fs::rename(&target, &old)
    {
        let _ = fs::remove_file(&journal);
        return Err(io_failure(
            "replace the installed version (close any panel of this plugin first)",
        )(e));
    }
    if let Err(e) = fs::rename(&dir, &target) {
        if old.exists() {
            let _ = fs::rename(&old, &target);
        }
        let _ = fs::remove_file(&journal);
        return Err(io_failure("install the plugin")(e));
    }
    state.plugins.insert(
        m.id.clone(),
        Record {
            enabled: enable,
            source: meta.source,
            installed_at,
            approved: enable.then(|| fingerprint(&m)),
        },
    );
    if let Err(failure) = save_state(root, &state) {
        if undo_commit(root, stage_id, &m.id) {
            let _ = fs::remove_file(&journal);
            return Err(Failure::new(format!(
                "{} The previous version is still installed, and you can add this one again.",
                failure.message
            )));
        }
        // The journal stays, so the next plugin action puts the previous version back.
        return Err(failure);
    }
    let _ = fs::remove_dir_all(&old);
    let _ = fs::remove_file(base.join(format!("{stage_id}.json")));
    let _ = fs::remove_file(&journal);
    Ok(m.id)
}

/// Drops a staged plugin the person did not add.
pub(crate) fn cancel(root: &Path, stage_id: &str) {
    if valid_stage_id(stage_id) {
        drop_stage(root, stage_id);
    }
}

/// Turns a plugin on or off. Turning on a plugin whose agent commands or permissions were not
/// approved (or changed since) returns the review instead, unless `approve` is set.
pub(crate) fn set_enabled(
    root: &Path,
    plugin: &str,
    enabled: bool,
    approve: bool,
) -> Result<Option<Value>> {
    let mut state = load_state_for_change(root)?;
    let Some(record) = state.plugins.get_mut(plugin) else {
        return Err(Failure::new(
            "That plugin is not installed. Reload the list.",
        ));
    };
    if enabled {
        let m = read_manifest(&root.join(plugin))?;
        compatible(&m).map_err(Failure::new)?;
        let fp = fingerprint(&m);
        if record.approved.as_deref() != Some(fp.as_str()) && !approve {
            return Ok(Some(review(
                &m,
                None,
                &record.source,
                Some(m.version.clone()),
                record.enabled,
            )));
        }
        record.approved = Some(fp);
    }
    record.enabled = enabled;
    save_state(root, &state)?;
    Ok(None)
}

/// Deletes a plugin and its files.
pub(crate) fn remove(root: &Path, plugin: &str) -> Result<()> {
    if !manifest::valid_plugin_id(plugin) {
        return Err(Failure::new(
            "That plugin is not installed. Reload the list.",
        ));
    }
    let mut state = load_state_for_change(root)?;
    let dir = root.join(plugin);
    if state.plugins.remove(plugin).is_none() && !dir.exists() {
        return Err(Failure::new(
            "That plugin is not installed. Reload the list.",
        ));
    }
    if dir.exists() {
        fs::remove_dir_all(&dir).map_err(io_failure(
            "delete the plugin's files (close any panel of this plugin first)",
        ))?;
    }
    save_state(root, &state)
}

/// A plugin that is on, approved and works with this Noyce.
struct Active {
    manifest: Manifest,
}

fn active(root: &Path) -> Vec<Active> {
    let state = load_state(root);
    state
        .plugins
        .iter()
        .filter(|(_, r)| r.enabled)
        .filter_map(|(id, r)| {
            if !manifest::valid_plugin_id(id) {
                return None;
            }
            let m = read_manifest(&root.join(id)).ok()?;
            (m.id == *id
                && compatible(&m).is_ok()
                && r.approved.as_deref() == Some(fingerprint(&m).as_str()))
            .then_some(Active { manifest: m })
        })
        .collect()
}

fn adds(m: &Manifest) -> Vec<String> {
    let mut out = Vec::new();
    let plural = |n: usize, one: &str, many: &str| {
        if n == 1 {
            one.to_owned()
        } else {
            format!("{n} {many}")
        }
    };
    if !m.themes.is_empty() {
        out.push(format!(
            "{}: {}",
            plural(m.themes.len(), "A theme", "themes"),
            m.themes
                .iter()
                .map(|t| t.label.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if !m.commands.is_empty() {
        out.push(format!(
            "{} for the / menu",
            plural(m.commands.len(), "A prompt", "prompts")
        ));
    }
    for a in &m.agents {
        out.push(format!(
            "Agent {}: runs {}",
            a.label,
            manifest::command_line(&a.argv())
        ));
    }
    for p in &m.panels {
        out.push(format!("Panel: {}", p.title));
    }
    for s in &m.mcp_servers {
        out.push(format!("MCP server {} to import in MCP servers", s.id));
    }
    out
}

/// Every installed plugin, for Settings.
pub(crate) fn list(root: &Path) -> Vec<Value> {
    let state = load_state(root);
    state
        .plugins
        .iter()
        .map(|(id, r)| {
            let m = read_manifest(&root.join(id));
            let source = json!({"kind": match r.source {
                Source::Folder { .. } => "folder",
                Source::Zip { .. } => "zip",
                Source::Git { .. } => "git",
            }, "label": r.source.label()});
            match m {
                Ok(m) => {
                    let approved = r.approved.as_deref() == Some(fingerprint(&m).as_str());
                    let problem = compatible(&m).err();
                    json!({
                        "id": id,
                        "name": m.name,
                        "version": m.version,
                        "description": m.description,
                        "author": m.author,
                        "enabled": r.enabled,
                        "needs_review": r.enabled && !approved,
                        "active": r.enabled && approved && problem.is_none(),
                        "problem": problem,
                        "source": source,
                        "can_update": !matches!(r.source, Source::Zip { .. }),
                        "adds": adds(&m),
                    })
                }
                Err(e) => json!({
                    "id": id,
                    "name": id,
                    "version": "",
                    "description": "",
                    "author": "",
                    "enabled": r.enabled,
                    "needs_review": false,
                    "active": false,
                    "problem": format!("{} Remove this plugin and add it again.", e.message),
                    "source": source,
                    "can_update": !matches!(r.source, Source::Zip { .. }),
                    "adds": Vec::<String>::new(),
                }),
            }
        })
        .collect()
}

/// Builds the address of a plugin's panel file from the plugin id and the entry path.
pub(crate) type PanelUrl<'a> = &'a dyn Fn(&str, &str) -> String;

/// What the plugins that are on add to the app. `panel_url` builds the address of a panel file
/// (local only); `None` leaves agents and panels out (Remote: they work on the desktop only).
pub(crate) fn contributions(root: &Path, panel_url: Option<PanelUrl<'_>>) -> Value {
    let mut themes = Vec::new();
    let mut commands = Vec::new();
    let mut agents = Vec::new();
    let mut panels = Vec::new();
    for Active { manifest: m } in active(root) {
        for t in &m.themes {
            themes.push(json!({
                "key": format!("{}/{}", m.id, t.id),
                "plugin": m.id,
                "plugin_name": m.name,
                "label": t.label,
                "dark": t.dark,
                "light": t.light,
            }));
        }
        for c in &m.commands {
            commands.push(json!({
                "plugin": m.id,
                "name": c.name,
                "description": c.description,
                "prompt": c.prompt,
            }));
        }
        let Some(url) = panel_url else { continue };
        for a in &m.agents {
            agents.push(json!({
                "plugin": m.id,
                "id": a.id,
                "label": a.label,
                "agent": format!("generic-cli:plugin:{}:{}", m.id, a.id),
                "command_line": manifest::command_line(&a.argv()),
                "installed": agent_installed(&a.command),
            }));
        }
        for p in &m.panels {
            panels.push(json!({
                "key": format!("{}:{}", m.id, p.id),
                "plugin": m.id,
                "plugin_name": m.name,
                "id": p.id,
                "title": p.title,
                "url": url(&m.id, &p.entry),
                "permissions": m.permissions,
            }));
        }
    }
    json!({
        "type": "plugin_contributions",
        "themes": themes,
        "commands": commands,
        "agents": agents,
        "panels": panels,
    })
}

/// Prompt snippets for the "/" menu: (plugin, name, description, prompt).
pub(crate) fn commands(root: &Path) -> Vec<(String, String, String, String)> {
    active(root)
        .into_iter()
        .flat_map(|Active { manifest: m }| {
            m.commands
                .into_iter()
                .map(move |c| (m.id.clone(), c.name, c.description, c.prompt))
        })
        .collect()
}

/// True when a plugin that is on adds an agent whose command runs here.
pub(crate) fn any_agent_installed(root: &Path) -> bool {
    active(root).iter().any(|a| {
        a.manifest
            .agents
            .iter()
            .any(|agent| agent_installed(&agent.command))
    })
}

/// The terminal agent profile behind `plugin:<plugin>:<agent>`, only while the plugin is on and
/// its command is the one the person approved.
pub(crate) fn agent_profile(
    root: &Path,
    profile_id: &str,
) -> Option<noyce_adapters::generic_cli::Profile> {
    let (plugin, agent) = profile_id.strip_prefix("plugin:")?.split_once(':')?;
    let m = active(root)
        .into_iter()
        .find(|a| a.manifest.id == plugin)?
        .manifest;
    let a = m.agents.into_iter().find(|a| a.id == agent)?;
    Some(noyce_adapters::generic_cli::Profile {
        id: profile_id.to_owned(),
        name: a.label.clone(),
        command: a.command.clone(),
        args: a.args.clone(),
        directory: String::new(),
        env: BTreeMap::new(),
        resume: a.resume_argv().unwrap_or_default(),
        icon: String::new(),
        mcp_config_flag: String::new(),
    })
}

/// An MCP server listed by a plugin that is on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct McpServerEntry {
    pub plugin: String,
    pub id: String,
    pub command: String,
    pub args: Vec<String>,
    pub env: Vec<String>,
}

/// MCP servers that plugins which are on list. Not approved by the person yet: Settings > MCP
/// servers offers them for import, showing the exact command, and nothing runs them before that.
pub(crate) fn mcp_servers(root: &Path) -> Vec<McpServerEntry> {
    active(root)
        .into_iter()
        .flat_map(|Active { manifest: m }| {
            m.mcp_servers.into_iter().map(move |s| McpServerEntry {
                plugin: m.id.clone(),
                id: s.id,
                command: s.command,
                args: s.args,
                env: s.env,
            })
        })
        .collect()
}

/// Content types a panel may load.
fn content_type(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "woff2" => "font/woff2",
        "txt" => "text/plain; charset=utf-8",
        _ => return None,
    })
}

/// A file of a panel plugin that is on, if `rel` stays inside its folder.
pub(crate) fn panel_file(root: &Path, plugin: &str, rel: &str) -> Option<(Vec<u8>, &'static str)> {
    if !manifest::valid_plugin_id(plugin) {
        return None;
    }
    let relative = safe_relative(rel)?;
    let kind = content_type(&relative)?;
    active(root)
        .iter()
        .find(|a| a.manifest.id == plugin && !a.manifest.panels.is_empty())?;
    let base = root.join(plugin).canonicalize().ok()?;
    let full = base.join(&relative);
    let meta = fs::symlink_metadata(&full).ok()?;
    if meta.file_type().is_symlink() || !meta.is_file() || meta.len() > MAX_FILE_BYTES {
        return None;
    }
    let resolved = full.canonicalize().ok()?;
    if !resolved.starts_with(&base) {
        return None;
    }
    Some((fs::read(resolved).ok()?, kind))
}

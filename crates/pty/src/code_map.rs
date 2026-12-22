//! The code map: a local index of a project's code that agents Noyce starts can ask where things
//! are defined and what calls them. The index and its tools come from the bundled
//! codebase-memory-mcp program (MIT); `noyce code-map` starts it for one agent, builds the map
//! when the chat starts and brings it up to date when the agent asks and some time has passed.
//!
//! Each project has its own map under `NOYCE_HOME/code-map`, so an agent never sees another
//! project's code. Whenever the map cannot be used, the agent gets a server without tools.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::mcp_servers::{McpServer, Transport};

/// The name agents see.
pub const NAME: &str = "code-map";
/// Points to the program when it is not beside `noyce`.
const BINARY_ENV: &str = "NOYCE_CODE_MAP_BINARY";
/// A project with more files is mapped only when the person says so.
pub const MAX_FILES: usize = 50_000;
/// Shortest time between two runs. After a long run it is ten times that run, because one
/// changed file costs a whole run (about 12 seconds for 2,000 files).
const FRESH: Duration = Duration::from_secs(60);
/// Longest a question waits for the first map.
const FIRST_WAIT: Duration = Duration::from_secs(5);
/// Longest a question waits for a newer map; it is answered from the one there is after that.
const WAIT: Duration = Duration::from_secs(2);
const INDEX_LIMIT: Duration = Duration::from_secs(15 * 60);
/// Days until the map of a project nobody opens is removed.
const KEEP_DAYS: i64 = 30;

static ENABLED: AtomicBool = AtomicBool::new(false);

/// Whether launches from this process get the code map (the setting; off until it is read).
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

/// The bundled program, when this copy of Noyce has it.
#[must_use]
pub fn binary() -> Option<PathBuf> {
    let name = if cfg!(windows) {
        "codebase-memory-mcp.exe"
    } else {
        "codebase-memory-mcp"
    };
    std::env::var_os(BINARY_ENV)
        .map(PathBuf::from)
        .or_else(|| Some(std::env::current_exe().ok()?.with_file_name(name)))
        .filter(|path| path.is_file())
}

/// How far a project's map is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// The first map is being made.
    Indexing,
    /// Agents can use it.
    Ready,
    /// More than [`MAX_FILES`] files, and the person has not said to map it anyway.
    TooLarge,
    /// The last try did not work.
    Failed,
}

/// What is known about a project's map.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    /// The project folder.
    pub path: PathBuf,
    /// How far it is.
    pub state: State,
    /// Files in the project, ignored ones left out.
    pub files: usize,
    /// When this was written.
    pub at: DateTime<Utc>,
}

/// A project and where its map is kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    root: PathBuf,
    folder: PathBuf,
}

impl Project {
    /// The Git project that holds `repo`, with its map under `home`. `None` outside a project,
    /// and for a home folder that is itself a repository.
    #[must_use]
    pub fn of(home: &Path, repo: &Path) -> Option<Self> {
        let root = repo.ancestors().find(|dir| dir.join(".git").exists())?;
        if root == noyce_platform::user_home_dir() {
            return None;
        }
        // FNV-1a: the same project keeps its folder across releases of Rust.
        let key = root
            .to_string_lossy()
            .bytes()
            .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
            });
        Some(Self {
            root: root.to_path_buf(),
            folder: home.join("code-map").join(format!("{key:016x}")),
        })
    }

    /// What is known about the map, if anything.
    #[must_use]
    pub fn status(&self) -> Option<Status> {
        // A run that was cut off left "indexing" behind.
        read_status(&self.folder).filter(|status| {
            status.state != State::Indexing
                || (Utc::now() - status.at)
                    .to_std()
                    .is_ok_and(|age| age < INDEX_LIMIT)
        })
    }

    /// Whether the person turned the map on or off for this project alone.
    #[must_use]
    pub fn choice(&self) -> Option<bool> {
        let text = std::fs::read_to_string(self.folder.join("choice")).ok()?;
        Some(text.trim() == "on")
    }

    /// Turns the map on (whatever the project's size) or off for this project. Off removes it.
    ///
    /// # Errors
    /// When the choice cannot be saved.
    pub fn choose(&self, on: bool) -> Result<(), noyce_platform::Error> {
        let text = if on { "on" } else { "off" };
        noyce_platform::write_private_file(&self.folder.join("choice"), text.as_bytes())?;
        if !on {
            clear(&self.folder);
        }
        Ok(())
    }

    /// Whether agents get the map here.
    fn wanted(&self) -> bool {
        match self.choice() {
            Some(on) => on,
            None => self.status().is_none_or(|s| s.state != State::TooLarge),
        }
    }

    fn set_status(&self, state: State, files: usize) {
        let status = Status {
            path: self.root.clone(),
            state,
            files,
            at: Utc::now(),
        };
        let saved =
            serde_json::to_vec(&status).is_ok_and(|text| write_status(&self.folder, &text).is_ok());
        if !saved {
            tracing::warn!("code map status could not be saved");
        }
    }

    /// The program, set up for this project and at low priority.
    fn tool(&self, binary: &Path) -> Command {
        #[cfg(unix)]
        let mut command = {
            let mut command = Command::new("nice");
            command.args(["-n", "10"]).arg(binary);
            command
        };
        #[cfg(not(unix))]
        let mut command = Command::new(binary);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt as _;
            // No console window, below normal priority.
            command.creation_flags(0x0800_0000 | 0x0000_4000);
        }
        command
            .current_dir(&self.root)
            // Two threads: a third slower than all of them, and the computer stays usable.
            .env("CBM_WORKERS", "2")
            .env("CBM_CACHE_DIR", self.folder.join("cache"))
            .env("CBM_RUNTIME_DIR", runtime(&self.folder));
        command
    }

    /// Makes the folders and sets the program up: no web page, no watcher.
    fn prepare(&self, binary: &Path) -> std::io::Result<()> {
        private_dir(&self.folder.join("cache"))?;
        private_dir(&runtime(&self.folder))?;
        if self.status().is_some() {
            return Ok(());
        }
        for (key, value) in [("ui_enabled", "false"), ("watcher_enabled", "false")] {
            let status = noyce_platform::run_quietly(
                self.tool(binary).args(["config", "set", key, value]),
                Duration::from_secs(20),
            )?;
            if !status.success() {
                return Err(std::io::Error::other("its settings could not be saved"));
            }
        }
        Ok(())
    }

    /// Makes the map or brings it up to date.
    fn index(&self, binary: &Path) {
        // Turned off while this chat was open.
        if self.choice() == Some(false) || !self.folder.join("cache").is_dir() {
            return;
        }
        let before = self.status().map(|status| status.state);
        let files = count_files(&self.root);
        if files > MAX_FILES && self.choice() != Some(true) {
            self.set_status(State::TooLarge, files);
            return;
        }
        if before != Some(State::Ready) {
            self.set_status(State::Indexing, files);
        }
        let done = noyce_platform::run_quietly(
            self.tool(binary)
                .args(["cli", "index_repository", "--repo-path"])
                .arg(&self.root),
            INDEX_LIMIT,
        );
        let state = if done.is_ok_and(|status| status.success()) {
            State::Ready
        } else {
            tracing::warn!("the code map could not be brought up to date");
            // An earlier map still answers.
            before
                .filter(|state| *state == State::Ready)
                .unwrap_or(State::Failed)
        };
        self.set_status(state, files);
    }
}

/// Where the program keeps its socket. The path must stay short on Unix.
fn runtime(folder: &Path) -> PathBuf {
    if cfg!(windows) {
        return folder.join("run");
    }
    let temp = std::fs::canonicalize("/tmp").unwrap_or_else(|_| "/tmp".into());
    // The home folder is part of the name, so two Noyce data folders never share one.
    let home = folder
        .to_string_lossy()
        .bytes()
        .fold(5381_u32, |h, b| h.wrapping_mul(33) ^ u32::from(b));
    temp.join(format!("noyce-map-{home:08x}"))
}

fn private_dir(path: &Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    builder.create(path)
}

fn read_status(folder: &Path) -> Option<Status> {
    serde_json::from_slice(&std::fs::read(folder.join("status.json")).ok()?).ok()
}

fn write_status(folder: &Path, text: &[u8]) -> Result<(), noyce_platform::Error> {
    noyce_platform::write_private_file(&folder.join("status.json"), text)
}

/// Removes a map; what the person chose for the project stays.
fn clear(folder: &Path) {
    let _ = std::fs::remove_file(folder.join("status.json"));
    for part in [folder.join("cache"), runtime(folder)] {
        let _ = std::fs::remove_dir_all(part);
    }
    // Only goes when nothing is left in it.
    let _ = std::fs::remove_dir(folder);
}

fn folders(home: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(home.join("code-map"))
        .into_iter()
        .flatten()
        .filter_map(|entry| Some(entry.ok()?.path()))
        .collect()
}

/// Removes every map, for when the setting is turned off.
pub fn clear_all(home: &Path) {
    folders(home).iter().for_each(|folder| clear(folder));
}

/// Removes the maps of folders that are gone (a removed worktree) or not opened for a while.
fn prune(home: &Path) {
    let old = Utc::now() - chrono::Duration::days(KEEP_DAYS);
    for folder in folders(home) {
        if read_status(&folder).is_some_and(|s| !s.path.exists() || s.at < old) {
            clear(&folder);
        }
    }
}

/// Files Git knows or would add; 0 when Git cannot say.
fn count_files(root: &Path) -> usize {
    let mut git = Command::new("git");
    git.args(["ls-files", "-z", "-co", "--exclude-standard"])
        .current_dir(root)
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        git.creation_flags(0x0800_0000);
    }
    git.output()
        .map_or(0, |out| out.stdout.iter().filter(|b| **b == 0).count())
}

/// The project of `repo` when this copy of Noyce can map it.
#[must_use]
pub fn project_for(repo: &Path) -> Option<Project> {
    // A WSL agent would run the Windows program on a network path.
    if binary().is_none() || crate::wsl::target(repo).is_some() {
        return None;
    }
    Project::of(&noyce_platform::noyce_home(), repo)
}

/// The server entry for a launch of `agent` in `repo`, when it should get the map.
pub(crate) fn server(agent: &str, protocol: bool, repo: &Path) -> Option<McpServer> {
    if !ENABLED.load(Ordering::Relaxed) {
        return None;
    }
    let project = project_for(repo).filter(Project::wanted)?;
    let exe = std::env::current_exe().ok()?;
    let command = noyce_platform::executables::hook_launcher(&exe);
    Some(entry(&project, &command, agent, protocol))
}

fn entry(project: &Project, command: &Path, agent: &str, protocol: bool) -> McpServer {
    let mut args = vec![NAME.to_owned()];
    // Antigravity in a terminal reads one list for every folder, so that entry names none.
    if noyce_core::canonical_agent(agent) != "antigravity" || protocol {
        args.extend(["--repo".to_owned(), project.root.to_string_lossy().into()]);
    }
    McpServer {
        id: NAME.to_owned(),
        name: NAME.to_owned(),
        enabled: true,
        transport: Transport::Stdio {
            command: command.to_string_lossy().into_owned(),
            args,
            env_keys: Vec::new(),
        },
        agents: None,
        projects: None,
        imported_from: None,
    }
}

/// One map being kept fresh: at most one run at a time.
struct Indexer {
    project: Project,
    binary: PathBuf,
    /// Whether a run is going on, and when the next one may start.
    run: Mutex<(bool, Option<Instant>)>,
    ended: Condvar,
}

impl Indexer {
    /// Starts a run unless one is going on or the last one was a moment ago.
    fn start(self: &Arc<Self>) {
        let mut run = self.run.lock().unwrap_or_else(PoisonError::into_inner);
        if run.0 || run.1.is_some_and(|next| Instant::now() < next) {
            return;
        }
        run.0 = true;
        let this = Arc::clone(self);
        std::thread::spawn(move || {
            let started = Instant::now();
            this.project.index(&this.binary);
            let next = Instant::now() + FRESH.max(started.elapsed() * 10);
            *this.run.lock().unwrap_or_else(PoisonError::into_inner) = (false, Some(next));
            this.ended.notify_all();
        });
    }

    /// Brings the map up to date and waits a little for it.
    fn refresh(self: &Arc<Self>) {
        self.start();
        let ready = self
            .project
            .status()
            .is_some_and(|s| s.state == State::Ready);
        let wait = if ready { WAIT } else { FIRST_WAIT };
        let run = self.run.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = self.ended.wait_timeout_while(run, wait, |run| run.0);
    }
}

/// `noyce code-map`: serves the map of the project in `repo` (else the current folder) over
/// stdio until the agent closes it.
///
/// # Errors
/// When the agent's side of the connection breaks.
pub fn run(repo: Option<PathBuf>) -> std::io::Result<()> {
    let input = std::io::stdin().lock();
    let home = noyce_platform::noyce_home();
    // Without a folder this came from a shared list: only an agent Noyce started gets a map.
    let ours = repo.is_some() || std::env::var_os(crate::agent_tools::SESSION_ENV).is_some();
    let ready = binary().filter(|_| ours).and_then(|binary| {
        let project = Project::of(&home, &repo.or_else(|| std::env::current_dir().ok())?)?;
        project.wanted().then_some((project, binary))
    });
    let Some((project, binary)) = ready else {
        return idle(input, std::io::stdout().lock());
    };
    prune(&home);
    serve(project, binary, input)
}

fn serve(project: Project, binary: PathBuf, mut input: impl BufRead) -> std::io::Result<()> {
    let started = project.prepare(&binary).and_then(|()| {
        project
            .tool(&binary)
            .args(["--tool-profile=scout", "--ui=false"])
            .stdin(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
    });
    let mut child = match started {
        Ok(child) => child,
        Err(error) => {
            tracing::warn!(%error, "the code map could not start");
            return idle(input, std::io::stdout().lock());
        }
    };
    let indexer = Arc::new(Indexer {
        project,
        binary,
        run: Mutex::new((false, None)),
        ended: Condvar::new(),
    });
    indexer.start();
    if let Some(mut tool) = child.stdin.take() {
        let mut line = Vec::new();
        while input.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
            if serde_json::from_slice::<Value>(&line).is_ok_and(|m| m["method"] == "tools/call") {
                indexer.refresh();
            }
            if tool.write_all(&line).and_then(|()| tool.flush()).is_err() {
                break;
            }
            line.clear();
        }
    }
    // Its input is closed: it ends by itself, or is ended.
    for _ in 0..100 {
        if child.try_wait()?.is_some() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    child.kill()?;
    child.wait().map(|_| ())
}

/// A server without tools, so an agent never reports a broken one.
fn idle(input: impl BufRead, mut output: impl Write) -> std::io::Result<()> {
    for line in input.lines() {
        let Ok(message) = serde_json::from_str::<Value>(&line?) else {
            continue;
        };
        let Some(id) = message.get("id") else {
            continue;
        };
        let mut reply = json!({ "jsonrpc": "2.0", "id": id });
        match message["method"].as_str().unwrap_or_default() {
            "initialize" => {
                reply["result"] = json!({
                    "protocolVersion": message["params"]["protocolVersion"],
                    "capabilities": { "tools": {} },
                    "serverInfo": { "name": NAME, "version": env!("CARGO_PKG_VERSION") }
                });
            }
            "tools/list" => reply["result"] = json!({ "tools": [] }),
            "ping" => reply["result"] = json!({}),
            _ => {
                reply["error"] =
                    json!({ "code": -32601, "message": "There is no code map in this folder." });
            }
        }
        writeln!(output, "{reply}")?;
        output.flush()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(home: &Path) -> Project {
        let repo = home.join("work/app");
        std::fs::create_dir_all(repo.join(".git")).expect("repo");
        std::fs::create_dir_all(repo.join("src")).expect("src");
        Project::of(home, &repo.join("src")).expect("project")
    }

    #[test]
    fn a_map_belongs_to_the_whole_project_and_to_no_other() {
        let home = tempfile::tempdir().expect("home");
        let app = project(home.path());
        assert!(app.root.ends_with("app"));
        assert!(app.folder.starts_with(home.path().join("code-map")));
        let other = home.path().join("work/other");
        std::fs::create_dir_all(other.join(".git")).expect("repo");
        let other = Project::of(home.path(), &other).expect("project");
        assert_ne!(app.folder, other.folder);
        assert_ne!(runtime(&app.folder), runtime(&other.folder));
        assert_eq!(Project::of(home.path(), &home.path().join("work")), None);
        #[cfg(unix)]
        assert!(runtime(&app.folder).as_os_str().len() < 60);
    }

    #[test]
    fn only_the_shared_list_of_antigravity_names_no_folder() {
        let home = tempfile::tempdir().expect("home");
        let app = project(home.path());
        let args = |agent: &str, protocol: bool| {
            let server = entry(&app, Path::new("noyce"), agent, protocol);
            crate::mcp_servers::validate(&server, &[]).expect("valid");
            match server.transport {
                Transport::Stdio { args, .. } => args,
                _ => Vec::new(),
            }
        };
        let folder = app.root.to_string_lossy().into_owned();
        for (agent, protocol) in [("claude", false), ("codex", true), ("antigravity", true)] {
            assert_eq!(args(agent, protocol), ["code-map", "--repo", &folder]);
        }
        assert_eq!(args("agy", false), ["code-map"]);
    }

    #[test]
    fn a_map_that_was_turned_off_is_not_made_again() {
        let home = tempfile::tempdir().expect("home");
        let app = project(home.path());
        app.index(Path::new("not there"));
        assert_eq!(app.status(), None);
    }

    #[test]
    fn a_large_project_waits_for_the_person() {
        let home = tempfile::tempdir().expect("home");
        let app = project(home.path());
        assert!(app.wanted());
        app.set_status(State::TooLarge, MAX_FILES + 1);
        assert!(!app.wanted());
        app.choose(true).expect("on");
        assert!(app.wanted());
        app.choose(false).expect("off");
        assert!(!app.wanted() && app.status().is_none());
    }

    #[test]
    fn maps_of_folders_that_are_gone_are_removed_and_choices_stay() {
        let home = tempfile::tempdir().expect("home");
        let app = project(home.path());
        app.set_status(State::Ready, 1);
        std::fs::create_dir_all(app.folder.join("cache")).expect("cache");
        private_dir(&runtime(&app.folder)).expect("runtime");
        prune(home.path());
        assert!(app.folder.join("cache").exists());
        std::fs::remove_dir_all(&app.root).expect("remove");
        prune(home.path());
        assert!(!app.folder.exists() && !runtime(&app.folder).exists());

        let app = project(home.path());
        app.choose(true).expect("on");
        app.set_status(State::Ready, 1);
        clear_all(home.path());
        assert_eq!((app.status(), app.choice()), (None, Some(true)));
    }

    #[test]
    fn without_a_map_the_agent_gets_a_server_without_tools() {
        let input = concat!(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            "\nnot json\n",
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call"}"#,
            "\n"
        );
        let mut output = Vec::new();
        idle(input.as_bytes(), &mut output).expect("serve");
        let replies: Vec<Value> = output
            .split(|b| *b == b'\n')
            .filter_map(|line| serde_json::from_slice(line).ok())
            .collect();
        assert_eq!(replies.len(), 3);
        assert_eq!(replies[0]["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(replies[1]["result"]["tools"], json!([]));
        assert_eq!(replies[2]["error"]["code"], -32601);
    }

    /// A stand-in for the program that writes down how it was called.
    #[cfg(unix)]
    #[test]
    fn the_map_is_made_at_the_start_and_only_the_projects_own_folders_are_used() {
        use std::os::unix::fs::PermissionsExt as _;
        let home = tempfile::tempdir().expect("home");
        let app = project(home.path());
        let log = home.path().join("log");
        let fake = home.path().join("fake");
        let script = format!(
            "#!/bin/sh\necho \"$CBM_CACHE_DIR $*\" >> '{0}'\ncase \"$1\" in --*) cat >> '{0}';; esac\n",
            log.display()
        );
        std::fs::write(&fake, script).expect("script");
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).expect("mode");
        let call = "{\"id\":1,\"method\":\"tools/call\"}\n";
        serve(app.clone(), fake, call.as_bytes()).expect("serve");
        let text = std::fs::read_to_string(&log).expect("log");
        let cache = app.folder.join("cache").display().to_string();
        for part in [
            "config set ui_enabled false",
            "config set watcher_enabled false",
            "--tool-profile=scout --ui=false",
            "cli index_repository --repo-path",
        ] {
            assert!(text.contains(&format!("{cache} {part}")), "{part}: {text}");
        }
        assert!(text.contains("tools/call"), "{text}");
        assert_eq!(app.status().map(|s| s.state), Some(State::Ready));
        let _ = std::fs::remove_dir_all(runtime(&app.folder));
    }
}

//! The runner of the desktop benchmark (`noyce evals desktop`): prepares a case, lets an agent do
//! it with the desktop tool, checks the result, and puts the computer back as it was.
//!
//! It never uses the person's own Noyce folder: a suite gets a fresh temporary one with a daemon
//! of its own. The agents keep their own folders, because they are signed in there.

use std::collections::BTreeSet;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use noyce_core::TrustLevel;
use noyce_core::desktop_eval::{
    Arm, Check, DesktopCase, DesktopEvalReport, DesktopRun, RunMetrics, SetupStep, SkippedRun,
    Suite, build_desktop_report, with_work,
};
use noyce_platform::desktop_bench::ProcessMeter;
use noyce_store::{Database, SessionTokens};
use serde_json::{Value, json};
use thiserror::Error;
use tokio::sync::watch;

use crate::approvals::client::{Endpoint, call};
use crate::desktop::{GRANTS_PREF, ROUTINES_PREF, TOOL};

/// Said after every instruction.
const CLOSING: &str = "Use the noyce_desktop tool for this, and say DONE when it is finished.";

/// Why a run or a suite could not be done. None of these says anything about the agent.
#[derive(Debug, Error)]
pub enum Error {
    /// A file or program could not be used.
    #[error("{0}")]
    Io(#[from] std::io::Error),
    /// The system refused something.
    #[error(transparent)]
    Platform(#[from] noyce_platform::Error),
    /// The benchmark's own database could not be used.
    #[error(transparent)]
    Store(#[from] noyce_store::Error),
    /// The folder is not a temporary one apart from the person's own Noyce.
    #[error("The benchmark only runs in a temporary folder apart from your own Noyce, not in {0}.")]
    NotTemporary(String),
    /// The case cannot be used.
    #[error("{0}")]
    Case(String),
    /// Nothing to replay.
    #[error(
        "There is no saved routine to replay: it comes from a successful tree-batch run of the same case and agent in the same command."
    )]
    NoRoutine,
    /// The benchmark's daemon or the agent did not get going, or broke off.
    #[error("{0}")]
    Agent(String),
    /// The person ended the benchmark.
    #[error("The benchmark was ended.")]
    Cancelled,
    /// Something the runner changed is still changed.
    #[error("Not put back: {0}")]
    NotRestored(String),
}

/// How long a run waits.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// The turn is over when the agent was quiet for this long.
    pub quiet: Duration,
    /// A run is given up after this.
    pub longest: Duration,
    /// Time between two looks at the chat.
    pub tick: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            quiet: Duration::from_secs(20),
            longest: Duration::from_secs(15 * 60),
            tick: Duration::from_secs(1),
        }
    }
}

/// What a chat is started with.
#[derive(Debug, Clone, Copy)]
pub struct Start<'a> {
    /// The Noyce folder of the benchmark.
    pub home: &'a Path,
    /// The folder the agent works in.
    pub work: &'a Path,
    /// What the tool is limited to.
    pub arm: Arm,
    /// Agent id.
    pub agent: &'a str,
    /// The message to send.
    pub prompt: &'a str,
    /// The saved routines the tool starts with, as the daemon stores them.
    pub routines: Option<&'a str>,
}

/// One look at a running chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Look {
    /// The agent is working, or a card of it was answered just now.
    pub working: bool,
    /// Approval cards answered now: the desktop tool's allowed, every other one refused.
    pub answered: u32,
    /// Why the run cannot go on, in plain words: the agent waits at a question that nobody
    /// can answer from here (one only its own terminal shows). The run ends at once and
    /// counts as not done.
    pub asks: Option<String>,
}

/// What a finished chat used and did.
#[derive(Debug, Clone, Default)]
pub struct Used {
    /// Model calls and tokens, when the agent reported any.
    pub tokens: Option<SessionTokens>,
    /// Steps the tool ran.
    pub steps: u32,
    /// Times a run was stopped.
    pub stops: u32,
    /// Time between one batch's end and the next one's start.
    pub idle_gap_ms: u64,
    /// 95th percentile of the daemon's processor use, in percent of one core.
    pub cpu_pct_p95: Option<f32>,
    /// Largest memory use of the daemon.
    pub rss_mb_max: Option<u32>,
    /// The saved routines afterwards, as the daemon stores them.
    pub routines: Option<String>,
}

/// A chat with an agent at work. Dropping it stops the agent and its daemon.
pub trait Chat: Send {
    /// Looks at the chat once and answers its approval cards: the desktop tool's are allowed,
    /// every other one is refused.
    fn look(&mut self) -> impl Future<Output = Result<Look, Error>> + Send;
    /// What the chat used. With `save_as`, first saves its steps as a routine of that name when
    /// the agent saved none.
    fn used(&mut self, save_as: Option<&str>) -> impl Future<Output = Result<Used, Error>> + Send;
}

/// What a run needs from outside itself, so that tests can stand in for the agent and the system.
pub trait Launcher: Sync {
    /// The chat it starts.
    type Chat: Chat;
    /// Starts the agent and sends it the message.
    fn start(&self, start: Start<'_>) -> impl Future<Output = Result<Self::Chat, Error>> + Send;
    /// Ends when the person wants the benchmark to end.
    fn cancelled(&self) -> impl Future<Output = ()> + Send {
        std::future::pending()
    }
    /// How long a run waits.
    fn limits(&self) -> Limits {
        Limits::default()
    }
    /// Opens an app of a case. The process started is closed after the run.
    fn open_app(&self, app: &str, args: &[String]) -> Result<Option<Child>, Error>;
    /// Reads a registry value.
    fn registry(&self, key: &str, name: &str) -> Result<Option<u32>, Error>;
    /// Writes a registry value, or removes it.
    fn set_registry(&self, key: &str, name: &str, value: Option<u32>) -> Result<(), Error>;
    /// Whether a window of the app has this in its title.
    fn window_titled(&self, app: &str, text: &str) -> Result<bool, Error>;
    /// The windows that are open.
    fn windows(&self) -> Vec<OpenWindow> {
        Vec::new()
    }
    /// Closes a window the run opened. Its program is ended when the run started it too: an
    /// app that waits at a question of its own ("Replace the file?") ignores a request to close.
    fn close_window(&self, _window: &OpenWindow, _run_began: u64) {}
}

/// Refuses a folder that is not inside the system's temporary folder, or that holds or is part
/// of the person's own Noyce folder.
fn check_home(home: &Path, own: &Path) -> Result<(), Error> {
    let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let (at, temp, own) = (real(home), real(&std::env::temp_dir()), real(own));
    let fits = at.is_dir()
        && at != temp
        && at.starts_with(&temp)
        && !at.starts_with(&own)
        && !own.starts_with(&at);
    if fits {
        Ok(())
    } else {
        Err(Error::NotTemporary(home.display().to_string()))
    }
}

/// A window that is open: its id, app, process and when that process started (Unix seconds).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenWindow {
    /// The window's id.
    pub id: u64,
    /// The app's id.
    pub app: String,
    /// The process that owns it.
    pub pid: u32,
    /// When that process started, in Unix seconds.
    pub process_started: u64,
}

/// What a run changed on the computer, put back by [`Changes::undo`], at the latest when dropped.
struct Changes<'a, L: Launcher> {
    launcher: &'a L,
    registry: Vec<(String, String, Option<u32>)>,
    apps: Vec<Child>,
    work: PathBuf,
    /// The case's app and the windows that were open before it: an app that hands over to a
    /// program already running (File Explorer, a Store app) leaves a window no process of the
    /// run owns.
    app: String,
    open_before: Vec<u64>,
    /// When the run began, in Unix seconds.
    began: u64,
}

impl<L: Launcher> Changes<'_, L> {
    fn undo(&mut self) -> Result<(), Error> {
        let mut left = Vec::new();
        let windows = self.launcher.windows();
        for window in &windows {
            if window.app.eq_ignore_ascii_case(&self.app) && !self.open_before.contains(&window.id)
            {
                // A process is ended only when all it shows came with this case: one that
                // also shows an older window, or another app's (the program Store apps share),
                // only loses the case's window.
                let only_the_case = windows.iter().filter(|w| w.pid == window.pid).all(|w| {
                    w.app.eq_ignore_ascii_case(&self.app) && !self.open_before.contains(&w.id)
                });
                let began = if only_the_case { self.began } else { u64::MAX };
                self.launcher.close_window(window, began);
            }
        }
        for mut app in self.apps.drain(..) {
            // Held since its start, so the process id is still its own.
            if matches!(app.try_wait(), Ok(None))
                && noyce_platform::stop_owned_process(app.id()).is_err()
            {
                left.push(format!("a started app still runs (process {})", app.id()));
            }
        }
        for (key, name, old) in self.registry.drain(..) {
            if self.launcher.set_registry(&key, &name, old).is_err() {
                let old = old.map_or_else(|| "absent".to_owned(), |n| n.to_string());
                left.push(format!(r"registry value {key}\{name} (it was {old})"));
            }
        }
        if let Err(error) = remove_folder(&self.work) {
            // It goes with the folder of the whole benchmark at the latest.
            tracing::warn!(%error, "a work folder is still in use");
        }
        if left.is_empty() {
            Ok(())
        } else {
            Err(Error::NotRestored(left.join("; ")))
        }
    }
}

impl<L: Launcher> Drop for Changes<'_, L> {
    fn drop(&mut self) {
        if let Err(error) = self.undo() {
            tracing::error!("{error}");
        }
    }
}

/// Removes a folder. A program that just ended can keep a file in it for a moment.
fn remove_folder(folder: &Path) -> std::io::Result<()> {
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        match std::fs::remove_dir_all(folder) {
            Err(error) if folder.exists() && Instant::now() < until => {
                tracing::debug!(%error, "folder still in use");
                std::thread::sleep(Duration::from_millis(200));
            }
            Err(error) if folder.exists() => return Err(error),
            _ => return Ok(()),
        }
    }
}

fn number(value: &str) -> Result<u32, Error> {
    value
        .parse()
        .map_err(|_| Error::Case(format!("The registry value {value} is not a whole number.")))
}

/// The registry values a case sets or checks.
fn registry_names(case: &DesktopCase) -> BTreeSet<(&str, &str)> {
    let set = case.setup.iter().filter_map(|step| match step {
        SetupStep::Registry { key, name, .. } => Some((key.as_str(), name.as_str())),
        _ => None,
    });
    let checked = case.checks.iter().filter_map(|check| match check {
        Check::RegistryEquals { key, name, .. } => Some((key.as_str(), name.as_str())),
        _ => None,
    });
    set.chain(checked).collect()
}

/// A file's text as the checks compare it, or `None` when it cannot be read.
fn text_of(path: &str) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    Some(
        text.trim_start_matches('\u{feff}')
            .replace("\r\n", "\n")
            .trim_end_matches('\n')
            .to_owned(),
    )
}

/// What a settings program prints for a value, without the quotes around a text.
fn setting(program: &str, args: [&str; 3]) -> Result<String, Error> {
    let out = noyce_platform::executables::background_command(program)
        .args(args)
        .output()?;
    let text = String::from_utf8_lossy(&out.stdout);
    Ok(text.trim().trim_matches('\'').to_owned())
}

fn passes<L: Launcher>(launcher: &L, check: &Check) -> Result<bool, Error> {
    Ok(match check {
        Check::FileContains { path, text } => text_of(path).is_some_and(|t| t.contains(text)),
        Check::FileEquals { path, text } => {
            text_of(path).is_some_and(|t| t == text.trim_end_matches('\n'))
        }
        Check::FileExists { path, exists } => Path::new(path).exists() == *exists,
        Check::RegistryEquals { key, name, value } => {
            launcher.registry(key, name)? == Some(number(value)?)
        }
        Check::GsettingsEquals { schema, key, value } => {
            setting("gsettings", ["get", schema, key])? == value.trim_matches('\'')
        }
        Check::DefaultsEquals { domain, key, value } => {
            setting("defaults", ["read", domain, key])? == *value
        }
        Check::WindowTitleContains { app, text } => launcher.window_titled(app, text)?,
    })
}

/// A path as it is written inside JSON, without the quotes.
fn in_json(path: &str) -> String {
    json!(path).to_string().trim_matches('"').to_owned()
}

/// Does one case once. `home` is the benchmark's temporary folder; it also keeps the routines
/// that `tree-batch` runs leave for `replay`.
///
/// # Errors
/// Returns an error when the run could not be done or measured. A run the agent did not finish
/// is no error: it comes back without success.
pub async fn run_case<L: Launcher>(
    case: &DesktopCase,
    arm: Arm,
    agent: &str,
    home: &Path,
    launcher: &L,
) -> Result<RunMetrics, Error> {
    check_home(home, &noyce_platform::noyce_home())?;
    let kept = home
        .join("routines")
        .join(format!("{}-{agent}.json", case.id));
    let work = tempfile::Builder::new()
        .prefix("work-")
        .tempdir_in(home)?
        .keep();
    let mut changes = Changes {
        launcher,
        registry: Vec::new(),
        apps: Vec::new(),
        work: work.clone(),
        app: case.app.clone(),
        open_before: launcher.windows().iter().map(|window| window.id).collect(),
        began: u64::try_from(chrono::Utc::now().timestamp()).unwrap_or(0),
    };
    let measured = tokio::select! {
        measured = measure(case, arm, agent, home, &kept, &mut changes) => measured,
        () = launcher.cancelled() => Err(Error::Cancelled),
    };
    // The chat and its daemon are gone by now, so nothing changes these any more.
    changes.undo()?;
    measured
}

async fn measure<L: Launcher>(
    case: &DesktopCase,
    arm: Arm,
    agent: &str,
    home: &Path,
    kept: &Path,
    changes: &mut Changes<'_, L>,
) -> Result<RunMetrics, Error> {
    let launcher = changes.launcher;
    let folder = changes.work.clone();
    let work = folder
        .to_str()
        .ok_or_else(|| Error::Case("The temporary folder's name cannot be written.".to_owned()))?;
    let routines = if arm == Arm::Replay {
        let saved = std::fs::read_to_string(kept).map_err(|_| Error::NoRoutine)?;
        Some(saved.replace("{work}", &in_json(work)))
    } else {
        None
    };
    let case = with_work(case, work);
    for (key, name) in registry_names(&case) {
        let old = launcher.registry(key, name)?;
        changes
            .registry
            .push((key.to_owned(), name.to_owned(), old));
    }
    for step in &case.setup {
        match step {
            SetupStep::WriteFile { path, text } => {
                if let Some(parent) = Path::new(path).parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::write(path, text)?;
            }
            SetupStep::DeleteFile { path } => match std::fs::remove_file(path) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    return Err(error.into());
                }
                _ => {}
            },
            SetupStep::Registry { key, name, value } => {
                launcher.set_registry(key, name, Some(number(value)?))?;
            }
            SetupStep::Launch { app, args } => changes.apps.extend(launcher.open_app(app, args)?),
        }
    }
    let prompt = format!("{} {CLOSING}", case.instruction);
    let mut chat = launcher
        .start(Start {
            home,
            work: &folder,
            arm,
            agent,
            prompt: &prompt,
            routines: routines.as_deref(),
        })
        .await?;
    let limits = launcher.limits();
    let began = Instant::now();
    let mut last_work = began;
    let mut approvals = 0;
    let mut ended_early = None;
    let ended = loop {
        let look = chat.look().await?;
        approvals += look.answered;
        if look.asks.is_some() {
            ended_early = look.asks;
            break false;
        }
        if look.working {
            last_work = Instant::now();
        } else if last_work.elapsed() >= limits.quiet {
            break true;
        }
        if began.elapsed() >= limits.longest {
            ended_early = Some(
                "The agent was still working when the longest time for a run was over.".to_owned(),
            );
            break false;
        }
        tokio::time::sleep(limits.tick).await;
    };
    let wall = if ended {
        last_work - began
    } else {
        began.elapsed()
    };
    let mut success = ended;
    for check in &case.checks {
        success = success && passes(launcher, check)?;
    }
    let keep = success && arm == Arm::TreeBatch;
    let used = chat.used(keep.then_some(case.id.as_str())).await?;
    if keep && let Some(routines) = &used.routines {
        if let Some(folder) = kept.parent() {
            std::fs::create_dir_all(folder)?;
        }
        std::fs::write(kept, routines.replace(&in_json(work), "{work}"))?;
    }
    Ok(RunMetrics {
        success,
        model_calls: used.tokens.map(|t| t.calls),
        input_tokens: used.tokens.map(|t| t.input),
        output_tokens: used.tokens.map(|t| t.output),
        token_trust: used.tokens.map_or(TrustLevel::Unknown, |t| t.trust),
        wall_ms: u64::try_from(wall.as_millis()).unwrap_or(u64::MAX),
        idle_gap_ms: used.idle_gap_ms,
        agent_steps: used.steps,
        stops: used.stops,
        approvals,
        daemon_cpu_pct_p95: used.cpu_pct_p95,
        daemon_rss_mb_max: used.rss_mb_max,
        ended_early,
    })
}

/// What a suite runs.
#[derive(Debug, Clone, Copy)]
pub struct Plan<'a> {
    /// The cases, in order.
    pub cases: &'a [DesktopCase],
    /// Agent ids.
    pub agents: &'a [String],
    /// The arms; always run in report order, so that `tree-batch` comes before `replay`.
    pub arms: &'a [Arm],
    /// Times each is run.
    pub runs: u32,
}

/// Runs every case with every agent in every arm, one after another, in a fresh temporary folder
/// that is removed afterwards. `progress` gets a line before each run and after the last.
///
/// Ends early, with what was measured so far, when the person ends it or when something a run
/// changed could not be put back.
///
/// # Errors
/// Returns an error when the temporary folder cannot be made.
pub async fn run_suite<L: Launcher>(
    plan: Plan<'_>,
    launcher: &L,
    mut progress: impl FnMut(&str),
) -> Result<DesktopEvalReport, Error> {
    let home = tempfile::Builder::new()
        .prefix("noyce-bench-")
        .tempdir()?
        .keep();
    let mut runs = Vec::new();
    let mut skipped = Vec::new();
    let arms: Vec<Arm> = Arm::ALL
        .into_iter()
        .filter(|arm| plan.arms.contains(arm))
        .collect();
    let all = plan.cases.iter().flat_map(|case| {
        plan.agents.iter().flat_map({
            let arms = &arms;
            move |agent| {
                arms.iter()
                    .flat_map(move |arm| (0..plan.runs).map(move |_| (case, agent, *arm)))
            }
        })
    });
    for (case, agent, arm) in all {
        progress(&format!("{}, {}, {agent}", case.id, arm.as_str()));
        match run_case(case, arm, agent, &home, launcher).await {
            Ok(metrics) => {
                if let Some(why) = &metrics.ended_early {
                    progress(&format!("This run was ended early. {why}"));
                }
                runs.push(DesktopRun {
                    case: case.id.clone(),
                    arm,
                    agent: agent.clone(),
                    metrics,
                });
            }
            Err(error) => {
                skipped.push(SkippedRun {
                    case: case.id.clone(),
                    arm,
                    agent: agent.clone(),
                    reason: error.to_string(),
                });
                if matches!(error, Error::Cancelled | Error::NotRestored(_)) {
                    progress(&format!("Ended early. {error}"));
                    break;
                }
            }
        }
    }
    if let Err(error) = remove_folder(&home) {
        progress(&format!(
            "Could not remove {} ({error}). Delete it yourself: it holds a copy of what your agents wrote during the benchmark.",
            home.display()
        ));
    }
    let mut report = build_desktop_report(
        chrono::Utc::now(),
        &noyce_platform::hostname(),
        plan.cases,
        runs,
    );
    report.skipped = skipped;
    Ok(report)
}

/// The suite this computer can run.
#[must_use]
pub fn suite_here() -> Option<Suite> {
    match std::env::consts::OS {
        "windows" => Some(Suite::Waa40),
        "linux" => Some(Suite::OsWorld),
        "macos" => Some(Suite::Macos),
        _ => None,
    }
}

/// The cases in the `*.json` files of a folder.
///
/// # Errors
/// Returns an error when a file cannot be read or is not a case.
pub fn cases_in(folder: &Path) -> Result<Vec<DesktopCase>, Error> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(folder)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect();
    paths.sort();
    paths
        .iter()
        .map(|path| {
            serde_json::from_str(&std::fs::read_to_string(path)?)
                .map_err(|error| Error::Case(format!("{}: {error}", path.display())))
        })
        .collect()
}

/// Stores a report with owner-only access.
///
/// # Errors
/// Returns an error when it cannot be written.
pub fn save_report(path: &Path, report: &DesktopEvalReport) -> Result<(), Error> {
    let bytes = serde_json::to_vec_pretty(report).map_err(std::io::Error::from)?;
    noyce_platform::write_private_file(path, &bytes)?;
    Ok(())
}

/// Starts real agents through a `noyce daemon` of the benchmark's own, and uses the real system.
pub struct NoyceLauncher {
    ended: watch::Receiver<bool>,
    models: Vec<(String, String)>,
}

impl NoyceLauncher {
    /// A launcher that Ctrl+C ends. Needs a tokio runtime.
    #[must_use]
    pub fn new() -> Self {
        Self::with_models(Vec::new())
    }

    /// [`NoyceLauncher::new`] where the agents of `models` (agent id, model) run that model
    /// instead of their own default.
    #[must_use]
    pub fn with_models(models: Vec<(String, String)>) -> Self {
        let (end, ended) = watch::channel(false);
        tokio::spawn(async move {
            // Without the signal there is no Ctrl+C to end it; the sender stays either way.
            if tokio::signal::ctrl_c().await.is_ok() {
                end.send_replace(true);
            }
            end.closed().await;
        });
        Self { ended, models }
    }
}

impl Default for NoyceLauncher {
    fn default() -> Self {
        Self::new()
    }
}

/// How long a request to the benchmark's daemon may take. A message waits for the agent's start.
const REPLY: Duration = Duration::from_secs(40);
/// How long the daemon and then the agent may take to get ready.
const READY: Duration = Duration::from_secs(90);
/// How long the daemon may take over its own start before a run. It reads no agent log from
/// before its start (`NOYCE_INGEST_SINCE`), so this is a matter of seconds, for the first run too.
const SETTLE: Duration = Duration::from_secs(30);
/// How long the daemon gets to read the last of the agent's log after a run, how often the
/// chat's totals are read meanwhile, and how many readings in a row must agree.
const TOTALS: Duration = Duration::from_secs(30);
const TOTALS_EVERY: Duration = Duration::from_secs(1);
const TOTALS_AGREE: u32 = 3;
/// How many looks in a row must find the agent at a question in its own terminal, with no card
/// waiting, before the run is ended. A question the daemon holds as a card shows in the terminal
/// too until the card is answered, and the screen is read a moment after the answer.
const TERMINAL_LOOKS: u32 = 3;

/// Calls the daemon without holding up the other tasks.
async fn ask(
    endpoint: &Endpoint,
    method: &'static str,
    path: String,
    body: Option<Value>,
) -> Option<Value> {
    let endpoint = endpoint.clone();
    tokio::task::spawn_blocking(move || call(&endpoint, method, &path, body.as_ref(), REPLY))
        .await
        .ok()
        .flatten()
}

async fn command(endpoint: &Endpoint, body: Value) -> Result<Value, Error> {
    let kind = body["type"].as_str().unwrap_or_default().to_owned();
    let reply = ask(endpoint, "POST", "/api/v1/command".to_owned(), Some(body))
        .await
        .ok_or_else(|| Error::Agent(format!("Noyce did not answer {kind}.")))?;
    if reply["type"] == "error" {
        let why = reply["message"].as_str().unwrap_or("no reason given");
        return Err(Error::Agent(format!("{kind}: {why}")));
    }
    Ok(reply)
}

/// A chat in the benchmark's own daemon.
pub struct NoyceChat {
    daemon: Child,
    endpoint: Endpoint,
    home: PathBuf,
    /// Empty until the chat is started.
    id: String,
    meter: ProcessMeter,
    cpu: Vec<f32>,
    rss: u64,
    terminal: TerminalQuestion,
}

impl Drop for NoyceChat {
    /// Blocks: it also runs when a run is cut short, and nothing else happens meanwhile.
    fn drop(&mut self) {
        if !self.id.is_empty() {
            let path = format!("/api/v1/sessions/{}/stop", self.id);
            let _ = call(&self.endpoint, "POST", &path, Some(&json!({})), REPLY);
        }
        let _ = noyce_platform::stop_owned_process(self.daemon.id());
        let _ = self.daemon.wait();
        // An agent's host outlives its daemon, so one that was not stopped is ended here.
        for entry in std::fs::read_dir(self.home.join("sessions"))
            .into_iter()
            .flatten()
            .flatten()
        {
            let record = std::fs::read(entry.path())
                .ok()
                .and_then(|raw| serde_json::from_slice::<noyce_pty::SessionRecord>(&raw).ok());
            if let Some(record) = record
                && noyce_pty::host_is_alive(&record)
            {
                let _ = noyce_platform::stop_owned_process(record.host_pid);
            }
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

impl NoyceChat {
    /// The ready daemon of the benchmark, before any chat.
    async fn daemon(start: &Start<'_>) -> Result<Self, Error> {
        let home = start.home.join("noyce");
        std::fs::create_dir_all(&home)?;
        {
            // What an earlier run was allowed or saved must not help this one.
            let db = Database::open(&home.join("state.db"))?;
            db.conn_execute_pref(GRANTS_PREF, "[]")?;
            db.conn_execute_pref(ROUTINES_PREF, start.routines.unwrap_or("{}"))?;
            let mut toggles = db.get_feature_toggles()?;
            toggles.agent_desktop_control_enabled = true;
            db.set_feature_toggles(&toggles)?;
        }
        // Antigravity in a terminal takes its tools from its own settings, which name the
        // installed Noyce and which this run must not touch; through its protocol it gets the
        // tools of the Noyce that starts it.
        noyce_pty::protocol_host::set_protocol_approvals_in(&home, "antigravity", true)
            .map_err(|error| Error::Agent(error.to_string()))?;
        let info = home.join("daemon.json");
        let _ = std::fs::remove_file(&info);
        let port = std::net::TcpListener::bind(("127.0.0.1", 0))?
            .local_addr()?
            .port();
        let mut command = Command::new(noyce_platform::executables::own_program()?);
        // Nothing of the Noyce this was typed in, such as its folder, may reach this one.
        for (name, _) in std::env::vars_os() {
            let word = name.to_string_lossy().to_uppercase();
            if ["NOYCE_", "GNOMCODE_", "SPAWNT_", "CLAUDECODE"]
                .iter()
                .any(|start| word.starts_with(start))
            {
                command.env_remove(&name);
            }
        }
        command
            .args(["daemon", "--port", &port.to_string()])
            .env("NOYCE_HOME", &home)
            .env("NOYCE_AUTO_UPDATE", "0")
            .env("NOYCE_DISABLE_WSL", "1")
            .env("NOYCE_DESKTOP_BENCH_ARM", start.arm.as_str())
            // Only what the agents write from now on is read: the chat of this run, not the
            // years of history before it, which took the first run minutes to get through.
            .env(
                "NOYCE_INGEST_SINCE",
                chrono::Utc::now().timestamp().to_string(),
            )
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        // A console of its own also keeps this console's Ctrl+C from it.
        crate::ssh::hide_window(&mut command);
        let daemon = command.spawn()?;
        let pid = daemon.id();
        let mut chat = Self {
            daemon,
            endpoint: Endpoint {
                port,
                token: String::new(),
            },
            home,
            id: String::new(),
            meter: ProcessMeter::new(pid),
            cpu: Vec::new(),
            rss: 0,
            terminal: TerminalQuestion::default(),
        };
        let until = Instant::now() + READY;
        loop {
            let ready = std::fs::read(&info)
                .ok()
                .and_then(|raw| serde_json::from_slice::<crate::DaemonInfo>(&raw).ok())
                .filter(|info| info.pid == pid);
            if let Some(info) = ready {
                chat.endpoint = Endpoint {
                    port: info.port,
                    token: info.token,
                };
                let asked = json!({ "type": "desktop_bench_stats" });
                if command_ready(&chat.endpoint, asked).await {
                    return Ok(chat);
                }
            }
            if Instant::now() >= until || !matches!(chat.daemon.try_wait(), Ok(None)) {
                return Err(Error::Agent(
                    "The benchmark's own Noyce did not start.".to_owned(),
                ));
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    /// Waits until the daemon is done with its own start, which would count as the run's work.
    async fn settle(&mut self) {
        let until = Instant::now() + SETTLE;
        let mut calm = 0;
        while calm < 5 && Instant::now() < until {
            tokio::time::sleep(Duration::from_secs(1)).await;
            calm = match self.meter.read() {
                Some((cpu, _)) if cpu < 20.0 => calm + 1,
                _ => 0,
            };
        }
    }

    async fn setup(&self) -> Option<Value> {
        let path = format!("/api/v1/sessions/{}/setup", self.id);
        ask(&self.endpoint, "GET", path, None).await
    }

    /// The agent's own words when the last thing in the chat is its error.
    async fn could_not_run(&self) -> Option<String> {
        let path = format!("/api/v1/sessions/{}/chat", self.id);
        let chat = ask(&self.endpoint, "GET", path, None).await?;
        let last = chat.as_array()?.last()?;
        (last["status"] == "error")
            .then(|| last["content"].as_str().map(str::to_owned))
            .flatten()
    }

    /// The model calls of the chat as the daemon has them now.
    async fn totals(&self) -> Option<SessionTokens> {
        let hosted = ask(
            &self.endpoint,
            "GET",
            "/api/v1/sessions/hosted".to_owned(),
            None,
        )
        .await?;
        let native = hosted["sessions"]
            .as_array()?
            .iter()
            .find(|row| row["session_id"] == self.id.as_str())?["native_id"]
            .as_str()?;
        Database::open_read_only(&self.home.join("state.db"))
            .and_then(|db| db.session_token_totals(native))
            .ok()
    }

    /// The model calls of the chat, once the daemon has read all the agent wrote about them.
    async fn tokens(&self) -> Option<SessionTokens> {
        // One pass over the agents' logs, which this waits for: what is on disk by now is read
        // before the totals are, also what only a pass reads (Antigravity's model calls). Its
        // answer says nothing but that the pass is over.
        let pass = Some(json!({}));
        let _ = ask(&self.endpoint, "POST", "/api/v1/reconcile".to_owned(), pass).await;
        settled_totals(|| self.totals(), TOTALS_EVERY, TOTALS).await
    }

    fn routines(&self) -> Result<Option<String>, Error> {
        Ok(Database::open_read_only(&self.home.join("state.db"))?
            .conn_query_pref(ROUTINES_PREF)?
            .filter(|raw| !matches!(raw.trim(), "" | "{}")))
    }
}

async fn command_ready(endpoint: &Endpoint, body: Value) -> bool {
    command(endpoint, body).await.is_ok()
}

/// How the runner answers a card of the desktop tool: everything is allowed. The answer is one
/// of the card's own choices, "Always" where it is offered and the first one otherwise ("Allow",
/// "Open"): a word the card does not offer is no answer, and the card would wait out its time.
fn answers(card: &Value) -> Value {
    let answers: Vec<Value> = card["questions"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|question| {
            let mut offered = question["options"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|option| option["label"].as_str());
            let first = offered.next().unwrap_or("Allow");
            let value = if first == "Always" || offered.any(|label| label == "Always") {
                "Always"
            } else {
                first
            };
            json!({ "question_id": question["id"], "values": [value] })
        })
        .collect();
    json!({ "answers": answers })
}

/// Whether a waiting approval is an agent asking to call the desktop tool, and nothing else.
fn own_tool_call(card: &Value) -> bool {
    card["questions"].is_null()
        // Claude Code names the tool it asks for, with the server it comes from.
        && (card["tool"] == format!("mcp__noyce__{TOOL}")
            || card["summary"]
                .as_str()
                // The whole line, not its last word: a shell command may end in any word.
                .is_some_and(|summary| summary.trim() == format!("execute: MCP Tool {TOOL}")))
}

/// What the runner does with a waiting card.
#[derive(Debug, PartialEq)]
enum Reply {
    /// The agent asks to call the desktop tool, which is the run itself: allowed.
    Allow,
    /// A card of the desktop tool: answered with these choices.
    Answer(Value),
    /// Anything else (a command, another tool, a question for the person): refused. It is not
    /// the runner's to allow, and nobody else is there. A refused agent goes on with the task;
    /// one left waiting held the run until its longest time was over.
    Refuse,
}

impl Reply {
    fn to(card: &Value) -> Self {
        if own_tool_call(card) {
            Self::Allow
        } else if card["tool"] == TOOL && card["questions"].is_array() {
            Self::Answer(answers(card))
        } else {
            Self::Refuse
        }
    }

    /// Where the reply to the card `id` is posted, and what is posted.
    fn request(self, id: &str) -> (String, Value) {
        let decision = format!("/api/v1/approvals/{id}/decision");
        match self {
            Self::Allow => (decision, json!({ "decision": "allow" })),
            Self::Refuse => (decision, json!({ "decision": "deny" })),
            Self::Answer(answers) => (format!("/api/v1/approvals/{id}/answer"), answers),
        }
    }
}

/// The cards that wait for an answer. Asked for as the console asks, which tells the daemon that
/// somebody is there to answer: it then holds a question Claude Code's hook brings (to run a
/// command, say) as a card, where it would otherwise leave it to Claude's own terminal, which
/// nobody answers in a run.
async fn waiting(endpoint: &Endpoint) -> Result<Vec<Value>, Error> {
    let listed = ask(endpoint, "GET", "/api/v1/approvals".to_owned(), None)
        .await
        .ok_or_else(|| Error::Agent("Noyce did not answer approvals.".to_owned()))?;
    Ok(listed["items"].as_array().cloned().unwrap_or_default())
}

/// Answers every waiting card (see [`Reply`]). Says how many answers were taken, and whether a
/// card waited at all.
async fn answer_cards(endpoint: &Endpoint) -> Result<(u32, bool), Error> {
    let waiting = waiting(endpoint).await?;
    let mut answered = 0;
    for card in &waiting {
        let id = card["id"].as_str().unwrap_or_default();
        let (path, body) = Reply::to(card).request(id);
        if ask(endpoint, "POST", path, Some(body)).await.is_some() {
            answered += 1;
        }
    }
    Ok((answered, !waiting.is_empty()))
}

/// Tells a question that stays in the agent's own terminal from one that is passing by.
#[derive(Debug, Default)]
struct TerminalQuestion {
    looks: u32,
}

impl TerminalQuestion {
    /// Takes one look: `blocker` is the screen the chat says its agent waits at, `cards` whether
    /// a card waited. True once the agent has waited there for [`TERMINAL_LOOKS`] looks.
    fn stays(&mut self, blocker: Option<&str>, cards: bool) -> bool {
        self.looks = if blocker.is_some() && !cards {
            self.looks + 1
        } else {
            0
        };
        self.looks >= TERMINAL_LOOKS
    }
}

/// Why a run ends at a screen of the agent's own terminal.
fn terminal_reason(agent: &str, blocker: &str) -> String {
    let what = if blocker == "permission" {
        "asked in its own terminal whether it may run a command or use a tool"
    } else {
        "stopped at a question in its own terminal"
    };
    format!("{agent} {what}. Nobody answers there during a benchmark run, so the run was ended.")
}

/// Reads a chat's model calls with `read` every `every` until [`TOTALS_AGREE`] readings in a
/// row are the same, so the last calls, which the daemon reads from the agent's log a moment
/// after they were made, are counted too. After `limit` it is the last reading, and `None` when
/// there never was one: not reported, never zero.
async fn settled_totals<R, F>(
    mut read: R,
    every: Duration,
    limit: Duration,
) -> Option<SessionTokens>
where
    R: FnMut() -> F + Send,
    F: Future<Output = Option<SessionTokens>> + Send,
{
    let until = Instant::now() + limit;
    let mut last = None;
    let mut same = 0;
    loop {
        // No calls is no reading: the log was not read yet, or the agent reports none.
        let now = read().await.filter(|totals| totals.calls > 0);
        same = match now {
            Some(_) if now == last => same + 1,
            Some(_) => 1,
            None => 0,
        };
        last = now.or(last);
        if same >= TOTALS_AGREE || Instant::now() >= until {
            return last;
        }
        tokio::time::sleep(every).await;
    }
}

/// The value 95 of 100 readings do not go over.
fn p95(readings: &[f32]) -> Option<f32> {
    let mut sorted = readings.to_vec();
    sorted.sort_by(f32::total_cmp);
    sorted
        .get((sorted.len() * 95).div_ceil(100).saturating_sub(1))
        .copied()
}

impl Chat for NoyceChat {
    async fn look(&mut self) -> Result<Look, Error> {
        if let Some((cpu, rss)) = self.meter.read() {
            self.cpu.push(cpu);
            self.rss = self.rss.max(rss);
        }
        // A card that was just answered, or still waits: either way the agent goes on.
        let (answered, cards) = answer_cards(&self.endpoint).await?;
        // No answer about the chat is no sign that it ended.
        let Some(setup) = self.setup().await else {
            return Ok(Look {
                working: true,
                answered,
                asks: None,
            });
        };
        // A question the daemon could not hold as a card (Claude Code's hook gives it half a
        // second) stays in the agent's own terminal, where nobody answers: the run ends now,
        // with the reason, instead of after the quiet time without one.
        let blocker = setup["blocker"].as_str();
        let stays = self.terminal.stays(blocker, cards);
        if let Some(blocker) = blocker.filter(|_| stays) {
            let agent = setup["agent"].as_str().unwrap_or("The agent");
            return Ok(Look {
                working: false,
                answered,
                asks: Some(terminal_reason(agent, blocker)),
            });
        }
        let working = cards || setup["busy"] == true;
        if !working && let Some(limit) = setup["limit_message"].as_str() {
            return Err(Error::Agent(format!("The agent is out of usage: {limit}")));
        }
        // A turn the agent could not run at all (a model its account may not use, say) is not a
        // task it failed: the report says why instead of counting a run of three seconds.
        if !working && let Some(why) = self.could_not_run().await {
            return Err(Error::Agent(format!("The agent could not run: {why}")));
        }
        Ok(Look {
            working,
            answered,
            asks: None,
        })
    }

    async fn used(&mut self, save_as: Option<&str>) -> Result<Used, Error> {
        let stats = command(&self.endpoint, json!({ "type": "desktop_bench_stats" })).await?;
        let count = |name: &str| u32::try_from(stats[name].as_u64().unwrap_or(0)).unwrap_or(0);
        if let Some(name) = save_as
            && self.routines()?.is_none()
        {
            let save = json!({
                "type": "desktop_agent",
                "action": "routine_save",
                "session_id": self.id,
                "name": name,
            });
            // Steps that cannot be replayed leave the replay arm without a routine, and it says so.
            if let Err(error) = command(&self.endpoint, save).await {
                tracing::info!(%error, "no routine from this run");
            }
        }
        Ok(Used {
            tokens: self.tokens().await,
            steps: count("steps"),
            stops: count("stops"),
            idle_gap_ms: stats["idle_gap_ms"].as_u64().unwrap_or(0),
            cpu_pct_p95: p95(&self.cpu),
            rss_mb_max: (self.rss > 0)
                .then(|| u32::try_from(self.rss / (1024 * 1024)).unwrap_or(u32::MAX)),
            routines: self.routines()?,
        })
    }
}

impl Launcher for NoyceLauncher {
    type Chat = NoyceChat;

    async fn start(&self, start: Start<'_>) -> Result<NoyceChat, Error> {
        let mut chat = NoyceChat::daemon(&start).await?;
        chat.settle().await;
        let work = start.work.display().to_string();
        // The agent's own question before it uses a tool or this new folder would wait forever.
        // This is the scoped level, for the work folder only, kept in the temporary Noyce folder.
        command(
            &chat.endpoint,
            json!({ "type": "set_project_trust", "folder": work, "level": "edits" }),
        )
        .await?;
        let launched = ask(
            &chat.endpoint,
            "POST",
            "/api/v1/sessions/launch".to_owned(),
            Some(json!({
                "agent": start.agent,
                "repo_path": work,
                "model": self
                    .models
                    .iter()
                    .find(|(agent, _)| agent == start.agent)
                    .map(|(_, model)| model),
            })),
        )
        .await
        .ok_or_else(|| {
            Error::Agent(format!(
                "{} could not be started. Check that it is installed and signed in.",
                start.agent
            ))
        })?;
        chat.id = launched["session_id"]
            .as_str()
            .ok_or_else(|| Error::Agent("The started chat has no id.".to_owned()))?
            .to_owned();
        let path = format!("/api/v1/sessions/{}/prompt", chat.id);
        let until = Instant::now() + READY;
        loop {
            // From before the message on, the daemon holds what the agent asks as a card.
            let _ = waiting(&chat.endpoint).await;
            // Looking at the setup also answers the agent's question about the new folder.
            let setup = chat.setup().await.unwrap_or_default();
            // With an id, asking again after a lost answer does not send it twice.
            let message = json!({ "id": "bench", "text": start.prompt });
            if setup["blocker"].is_null()
                && ask(&chat.endpoint, "POST", path.clone(), Some(message))
                    .await
                    .is_some_and(|reply| reply["ok"] == true)
            {
                return Ok(chat);
            }
            if Instant::now() >= until {
                return Err(Error::Agent(format!(
                    "{} did not accept the message. It may need to be signed in or set up first.",
                    start.agent
                )));
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }

    async fn cancelled(&self) {
        let _ = self.ended.clone().wait_for(|ended| *ended).await;
    }

    fn open_app(&self, app: &str, args: &[String]) -> Result<Option<Child>, Error> {
        let child = noyce_platform::desktop_bench::app_command(app, args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        Ok(Some(child))
    }

    fn registry(&self, key: &str, name: &str) -> Result<Option<u32>, Error> {
        Ok(noyce_platform::desktop_bench::registry_dword(key, name)?)
    }

    fn set_registry(&self, key: &str, name: &str, value: Option<u32>) -> Result<(), Error> {
        Ok(noyce_platform::desktop_bench::set_registry_dword(
            key, name, value,
        )?)
    }

    fn windows(&self) -> Vec<OpenWindow> {
        noyce_platform::desktop::desktop_backend()
            .and_then(|backend| backend.windows())
            .unwrap_or_default()
            .into_iter()
            .map(|window| OpenWindow {
                id: window.window.0,
                app: window.app.0,
                pid: window.pid,
                process_started: window.process_started,
            })
            .collect()
    }

    fn close_window(&self, window: &OpenWindow, run_began: u64) {
        // A process that began with the run is the run's own; an older one (File Explorer,
        // an app the person had open) only loses the window.
        if window.process_started >= run_began && window.pid != 0 {
            let _ = noyce_platform::stop_owned_process(window.pid);
        } else {
            noyce_platform::desktop_bench::close_window(noyce_core::desktop::WindowRef(window.id));
        }
    }

    fn window_titled(&self, app: &str, text: &str) -> Result<bool, Error> {
        let windows = noyce_platform::desktop::desktop_backend()?.windows()?;
        Ok(windows
            .iter()
            .any(|window| window.app.0 == app && window.title.contains(text)))
    }
}

#[cfg(test)]
mod tests;

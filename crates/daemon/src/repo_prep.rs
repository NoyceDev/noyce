//! Start a chat from a hosted repository: a durable, cancellable preparation.
//!
//! A preparation checks the machine, the agent, Git, disk space and the sign-in, then clones the
//! repository into a managed folder (`~/noyce/repos/<host>/<owner>/<repo>`, or
//! `$NOYCE_HOME/repos/...`) or reuses a clone whose `origin` matches, fetches the chosen branch,
//! cuts a worktree for the chat from it, and starts the agent there through the normal launch.
//!
//! Safety rules, all enforced here:
//! - A token reaches git only through the child environment, read by a credential helper given
//!   with `-c` for that one command. It is never in argv, a remote URL or `.git/config`.
//! - Nothing is reset, pulled or switched: fetch updates `refs/remotes/origin/<branch>` only, and
//!   the worktree is cut from that ref, so dirty files, local branches and other folders stay.
//! - A folder that is not a clone of the same repository is never touched; another one is used.
//! - Clones go to a hidden `.<repo>.noyce-partial-<id>` folder and are renamed into place only
//!   when complete, so a cancelled or failed clone never looks like a real one.
//! - Repository setup scripts are not run.
//!
//! Every step's output is redacted and bounded. Records are written to
//! `$NOYCE_HOME/repo-preps/<id>.json` so a preparation outlives a closed window, and one cut short
//! by a restart is shown as stopped, ready to retry.

use crate::repo_list::GitCred;
use crate::worktree_session::{self as wt, WorktreeRecord};
use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::Duration;
use tokio::sync::{Mutex, watch};

const CLONE_TIMEOUT: Duration = Duration::from_secs(60 * 60);
const FETCH_TIMEOUT: Duration = Duration::from_secs(20 * 60);
const QUICK_TIMEOUT: Duration = Duration::from_secs(60);
const OUTPUT_LINES: usize = 12;
const OUTPUT_CHARS: usize = 1500;
const MAX_FOLDERS: usize = 20;
/// What tells a clone that is not finished from a real one.
const PARTIAL: &str = ".noyce-partial-";
const KEEP_RECORDS: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// Environment variables the credential helper reads.
const ENV_USER: &str = "NOYCE_GIT_USERNAME";
const ENV_TOKEN: &str = "NOYCE_GIT_TOKEN";
const ENV_HOST: &str = "NOYCE_GIT_HOST";

/// Clears any configured helper for this one command, then answers `get` from the environment.
const HELPER_RESET: &str = "credential.helper=";
/// It answers only for HTTPS on the one host the token belongs to: git asks again after a
/// redirect or for another remote, and those must not get the token.
const HELPER: &str = "credential.helper=!f() { test \"$1\" = get || return 0; p=; h=; while IFS= read -r l; do case \"$l\" in protocol=https) p=1;; \"host=$NOYCE_GIT_HOST\") h=1;; esac; done; if test -n \"$p\" && test -n \"$h\" && test -n \"$NOYCE_GIT_HOST\"; then printf 'username=%s\\npassword=%s\\n' \"$NOYCE_GIT_USERNAME\" \"$NOYCE_GIT_TOKEN\"; fi; }; f";

// ---------------------------------------------------------------------------------------------
// Records

/// The steps of a preparation, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum StepId {
    Host,
    Agent,
    Checks,
    Clone,
    Fetch,
    Worktree,
    Launch,
}

impl StepId {
    const ALL: [Self; 7] = [
        Self::Host,
        Self::Agent,
        Self::Checks,
        Self::Clone,
        Self::Fetch,
        Self::Worktree,
        Self::Launch,
    ];

    /// The steps `spec` needs: a repository without an agent is only cloned.
    fn of(spec: &PrepSpec) -> impl Iterator<Item = Self> {
        let only = spec.agent == NO_AGENT;
        let starts = |it: &Self| matches!(it, Self::Agent | Self::Worktree | Self::Launch);
        Self::ALL.into_iter().filter(move |it| !only || !starts(it))
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Host => "Reach the machine",
            Self::Agent => "Check the agent",
            Self::Checks => "Check Git, disk space and sign-in",
            Self::Clone => "Clone or find the repository",
            Self::Fetch => "Fetch the branch",
            Self::Worktree => "Create the chat's worktree",
            Self::Launch => "Start the agent",
        }
    }
}

/// Where one step is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum StepState {
    Pending,
    Running,
    Done,
    Failed,
    Canceled,
}

/// One step, as shown in the New chat box.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Step {
    pub(crate) id: StepId,
    pub(crate) label: String,
    pub(crate) state: StepState,
    /// One plain sentence: what happened.
    #[serde(default)]
    pub(crate) detail: String,
    /// The last lines git printed, redacted and bounded.
    #[serde(default)]
    pub(crate) output: String,
}

/// The agent of a repository that is only cloned.
pub(crate) const NO_AGENT: &str = "none";

/// Where the whole preparation is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Phase {
    Running,
    Done,
    Failed,
    Canceled,
}

/// What to prepare. Holds no secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PrepSpec {
    /// `github`, `gitlab` or `bitbucket`; `None` for a clone URL typed by the person, which uses
    /// their own Git credentials.
    pub(crate) provider: Option<String>,
    pub(crate) clone_url: String,
    /// `owner/name` for display.
    pub(crate) display: String,
    /// Folder segments under the managed root: host, owner path, name.
    pub(crate) folder: Vec<String>,
    pub(crate) branch: Option<String>,
    /// A WSL distribution, or `None` for this computer.
    pub(crate) distro: Option<String>,
    pub(crate) agent: String,
    pub(crate) model: Option<String>,
    pub(crate) effort: Option<String>,
    /// The agent account profile the chat starts with.
    pub(crate) agent_profile: Option<String>,
    /// The Noyce profile whose sign-ins are used.
    pub(crate) conn_profile: String,
    /// Started from a paired phone: the chat is shared with Remote.
    #[serde(default)]
    pub(crate) remote_origin: bool,
    /// The console can ask the project trust question: hold before the launch until it has,
    /// when no trust level covers the clone yet.
    #[serde(default)]
    pub(crate) ask_trust: bool,
}

/// A preparation as stored and shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PrepRecord {
    pub(crate) id: String,
    pub(crate) phase: Phase,
    pub(crate) steps: Vec<Step>,
    pub(crate) error: Option<String>,
    pub(crate) spec: PrepSpec,
    /// The chat this preparation starts (its worktree and session share this id).
    pub(crate) session_id: String,
    pub(crate) machine: String,
    pub(crate) clone_path: Option<String>,
    pub(crate) worktree_path: Option<String>,
    pub(crate) branch: Option<String>,
    /// The launch reply once the agent started.
    pub(crate) launch: Option<Value>,
    /// The clone folder whose trust the person is being asked about; the launch waits for it.
    #[serde(default)]
    pub(crate) waiting_trust: Option<String>,
    /// The clone was made by this preparation; one that was there is only used.
    #[serde(default)]
    pub(crate) made: bool,
    pub(crate) attempts: u32,
    pub(crate) created_at: String,
    pub(crate) updated_at: String,
}

impl PrepRecord {
    fn new(id: String, spec: PrepSpec) -> Self {
        let now = chrono::Utc::now().to_rfc3339();
        let stamp = crate::unique_id::unique_nanos();
        let agent_slug: String = spec
            .agent
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        Self {
            session_id: format!("{agent_slug}-{stamp}"),
            machine: spec.distro.as_deref().map_or_else(
                || "This computer".to_owned(),
                |d| format!("WSL {}", noyce_core::wsl::distro_label(d)),
            ),
            id,
            phase: Phase::Running,
            steps: StepId::of(&spec)
                .map(|id| Step {
                    id,
                    label: id.label().to_owned(),
                    state: StepState::Pending,
                    detail: String::new(),
                    output: String::new(),
                })
                .collect(),
            error: None,
            spec,
            clone_path: None,
            worktree_path: None,
            branch: None,
            launch: None,
            waiting_trust: None,
            made: false,
            attempts: 1,
            created_at: now.clone(),
            updated_at: now,
        }
    }

    fn step_mut(&mut self, id: StepId) -> Option<&mut Step> {
        self.steps.iter_mut().find(|s| s.id == id)
    }

    /// The reply shape the console reads.
    pub(crate) fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "phase": self.phase,
            "steps": self.steps,
            "error": self.error,
            "repo": {
                "provider": self.spec.provider,
                "display": self.spec.display,
                "clone_url": self.spec.clone_url,
            },
            "agent": self.spec.agent,
            "machine": self.machine,
            "branch": self.branch.as_deref().or(self.spec.branch.as_deref()),
            "clone_path": self.clone_path.as_deref().map(|p| noyce_platform::workspaces::display_path(Path::new(p))),
            "worktree_path": self.worktree_path.as_deref().map(|p| noyce_platform::workspaces::display_path(Path::new(p))),
            "session_id": (self.phase == Phase::Done && self.spec.agent != NO_AGENT).then_some(&self.session_id),
            "launch": self.launch,
            // The folder as project trust stores it, so the answer covers this clone.
            "waiting_trust": self.waiting_trust,
            "attempts": self.attempts,
            "created_at": self.created_at,
            "updated_at": self.updated_at,
        })
    }
}

// ---------------------------------------------------------------------------------------------
// Host: sign-ins, agent checks and the launch, swapped for fakes in tests

/// What a preparation needs from the rest of Noyce.
pub(crate) trait PrepHost: Send + Sync {
    /// The token git uses for this repository, or `None` for the person's own credentials.
    fn credential<'a>(
        &'a self,
        spec: &'a PrepSpec,
    ) -> BoxFuture<'a, Result<Option<GitCred>, String>>;
    /// Whether the agent can start on the machine; a short sentence when it can.
    fn agent_ready<'a>(
        &'a self,
        spec: &'a PrepSpec,
        root: &'a Path,
    ) -> BoxFuture<'a, Result<String, String>>;
    /// Starts the agent in the prepared worktree; returns the launch reply.
    fn launch<'a>(
        &'a self,
        spec: &'a PrepSpec,
        record: &'a WorktreeRecord,
    ) -> BoxFuture<'a, Result<Value, String>>;
    /// Told where a repository without an agent was cloned.
    fn cloned<'a>(&'a self, _folder: &'a Path) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }
    /// Whether a clone may leave the contents of old versions on the server, where Git gets them
    /// when somebody looks at one.
    fn light<'a>(&'a self, _spec: &'a PrepSpec) -> BoxFuture<'a, bool> {
        Box::pin(async { false })
    }
    /// Answers with the reason when a clone or fetch that writes to `folder` has to end early.
    fn ends<'a>(&'a self, _folder: &'a Path) -> BoxFuture<'a, String> {
        Box::pin(std::future::pending())
    }
    /// The reason why a finished clone in `folder` is not kept.
    fn refuses<'a>(&'a self, _folder: &'a Path) -> BoxFuture<'a, Option<String>> {
        Box::pin(async { None })
    }
    /// Whether the person already chose a trust level that covers `path`.
    fn trust_chosen(&self, path: &Path) -> bool {
        crate::project_trust::chosen(path)
    }
}

/// Where a preparation keeps things, and who answers for the rest.
#[derive(Clone)]
pub(crate) struct PrepEnv {
    /// Managed clones on this computer.
    pub(crate) local_root: PathBuf,
    pub(crate) worktree_root: PathBuf,
    pub(crate) state_dir: PathBuf,
    /// Accept `file://` addresses (tests only).
    pub(crate) allow_local_urls: bool,
    pub(crate) host: Arc<dyn PrepHost>,
}

/// The managed clone folder on this computer.
pub(crate) fn default_local_root() -> PathBuf {
    noyce_platform::home_override().map_or_else(
        || noyce_platform::user_home_dir().join("noyce").join("repos"),
        |home| home.join("repos"),
    )
}

/// The live environment: real sign-ins, agents and launches.
pub(crate) fn live_env(db: &Arc<Mutex<noyce_store::Database>>) -> PrepEnv {
    PrepEnv {
        local_root: default_local_root(),
        worktree_root: wt::managed_root(),
        state_dir: noyce_platform::noyce_home().join("repo-preps"),
        allow_local_urls: false,
        host: Arc::new(LiveHost { db: Arc::clone(db) }),
    }
}

struct LiveHost {
    db: Arc<Mutex<noyce_store::Database>>,
}

impl PrepHost for LiveHost {
    fn cloned<'a>(&'a self, folder: &'a Path) -> BoxFuture<'a, ()> {
        Box::pin(crate::folders::remember(&self.db, folder))
    }

    fn credential<'a>(
        &'a self,
        spec: &'a PrepSpec,
    ) -> BoxFuture<'a, Result<Option<GitCred>, String>> {
        Box::pin(async move {
            let Some(provider) = spec
                .provider
                .as_deref()
                .and_then(crate::connections::Provider::parse)
            else {
                return Ok(None);
            };
            let source = crate::repo_list::resolve_source(
                &self.db,
                &spec.conn_profile,
                provider,
                &crate::connections::Endpoints::live(),
            )
            .await?;
            if !crate::repo_list::url_matches_host(&spec.clone_url, &source.git_host) {
                return Err(format!(
                    "{} is not on {}, so Noyce will not send that sign-in there. Use Clone URL for other hosts.",
                    spec.display, source.git_host
                ));
            }
            Ok(crate::repo_list::git_credential(&source).await)
        })
    }

    fn agent_ready<'a>(
        &'a self,
        spec: &'a PrepSpec,
        root: &'a Path,
    ) -> BoxFuture<'a, Result<String, String>> {
        Box::pin(async move {
            let agent = spec.agent.as_str();
            if !agent.starts_with("generic-cli") {
                match crate::wsl_launch::preflight(agent, root, false).await {
                    Ok(_) => {}
                    Err(
                        crate::wsl_launch::Refusal::Missing(message)
                        | crate::wsl_launch::Refusal::Worktree(message),
                    ) => {
                        return Err(format!(
                            "{message} Or pick another agent, then press Retry."
                        ));
                    }
                    Err(crate::wsl_launch::Refusal::BadFolder) if spec.distro.is_some() => {
                        return Err("Noyce could not open the repositories folder in WSL. Start the distribution, then press Retry.".to_owned());
                    }
                    Err(crate::wsl_launch::Refusal::BadFolder) => {
                        return Err("Noyce could not open the repositories folder. Check it exists, then press Retry.".to_owned());
                    }
                }
            }
            let guard = self.db.lock().await;
            crate::profiles::resolve_profile_env(&guard, agent, root, spec.agent_profile.as_deref())
                .map(|_| "The agent is ready.".to_owned())
        })
    }

    fn launch<'a>(
        &'a self,
        spec: &'a PrepSpec,
        record: &'a WorktreeRecord,
    ) -> BoxFuture<'a, Result<Value, String>> {
        Box::pin(async move {
            let payload = crate::api::LaunchSessionRequest {
                agent: spec.agent.clone(),
                repo_path: record.repo.clone(),
                model: spec.model.clone(),
                effort: spec.effort.clone(),
                worktree: false,
                worktree_branch: None,
                profile_id: spec.agent_profile.clone(),
                prepared: Some(record.clone()),
                keep_tree: false,
            };
            let response = crate::api::sessions::launch_with_db(Arc::clone(&self.db), payload)
                .await
                .map_err(|status| {
                    format!("The agent could not be started ({status}). Press Retry.")
                })?;
            let status = response.status();
            let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
                .await
                .unwrap_or_default();
            let body: Value = serde_json::from_slice(&bytes).unwrap_or_default();
            if !status.is_success() {
                return Err(body
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("The agent could not be started. Press Retry.")
                    .to_owned());
            }
            if spec.remote_origin {
                let _ = self
                    .db
                    .lock()
                    .await
                    .set_conversation_remote_exposed(&record.session_id, true);
            }
            crate::changes::notify(&["chats", "projects", "activity", "worktrees"], Vec::new());
            Ok(body)
        })
    }
}

// ---------------------------------------------------------------------------------------------
// Addresses

/// Checks a clone address and returns the folder segments it is kept under.
///
/// # Errors
/// A sentence naming what is wrong with the address.
pub(crate) fn parse_clone_url(raw: &str, allow_local: bool) -> Result<Vec<String>, String> {
    let url = raw.trim();
    let bad = || {
        "Enter a Git address that starts with https:// or ssh://, or looks like git@host:owner/repo.git.".to_owned()
    };
    if url.is_empty()
        || url.len() > 1024
        || url.starts_with('-')
        || url.chars().any(|c| c.is_control() || c.is_whitespace())
        || url.contains("::")
    {
        return Err(bad());
    }
    let (host, path) = if let Some((scheme, rest)) = url.split_once("://") {
        match scheme.to_ascii_lowercase().as_str() {
            "https" | "ssh" => {}
            "file" if allow_local => {
                let path = rest.trim_start_matches('/');
                return folder_segments("local", path);
            }
            "http" => {
                return Err(
                    "Noyce clones over https or ssh only, so your sign-in is never sent unencrypted. Use the https:// address."
                        .to_owned(),
                );
            }
            _ => return Err(bad()),
        }
        let (authority, path) = rest.split_once('/').ok_or_else(bad)?;
        let (userinfo, host) = match authority.rsplit_once('@') {
            Some((user, host)) => (Some(user), host),
            None => (None, authority),
        };
        if userinfo.is_some_and(|u| u.contains(':')) {
            return Err("Remove the password or token from the address. Noyce passes sign-ins to Git separately and never stores them in a URL.".to_owned());
        }
        if userinfo.is_some() && scheme.eq_ignore_ascii_case("https") {
            return Err("Remove the user name from the address (the part before @). Git asks your credential manager for it instead.".to_owned());
        }
        (host.to_owned(), path.to_owned())
    } else if let Some((left, path)) = url.split_once(':')
        && !left.contains('/')
        && !left.is_empty()
    {
        let host = left.rsplit('@').next().unwrap_or(left);
        (host.to_owned(), path.to_owned())
    } else {
        return Err(bad());
    };
    // One letter is a Windows drive (`C:/folder`), not a host.
    if host.len() < 2 || host.starts_with('-') {
        return Err(bad());
    }
    folder_segments(&host.to_ascii_lowercase(), &path)
}

fn safe_segment(raw: &str) -> Option<String> {
    let clean: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let clean = clean.trim_matches(|c| c == '.' || c == '-').to_owned();
    (!clean.is_empty()).then_some(clean)
}

fn folder_segments(host: &str, path: &str) -> Result<Vec<String>, String> {
    let parts: Vec<&str> = path
        .trim_end_matches('/')
        .trim_end_matches(".git")
        .split('/')
        .filter(|p| !p.is_empty())
        .collect();
    if parts.is_empty() || parts.iter().any(|p| *p == "." || *p == "..") {
        return Err("The address does not name a repository (owner/name).".to_owned());
    }
    let mut out = vec![safe_segment(host).ok_or("The address has no host name.")?];
    // Keep the last three path parts at most: owner (or group path) and name.
    let skip = parts.len().saturating_sub(3);
    for part in &parts[skip..] {
        out.push(safe_segment(part).ok_or("The address has an unusable folder name.")?);
    }
    if out.len() < 2 {
        return Err("The address does not name a repository.".to_owned());
    }
    Ok(out)
}

/// Host and path of a remote, without scheme, user, port quirks or `.git`, for comparing two.
fn remote_key(url: &str) -> String {
    let url = url.trim();
    if let Some(rest) = url.strip_prefix("file://") {
        return rest
            .trim_start_matches('/')
            .trim_end_matches('/')
            .trim_end_matches(".git")
            .replace('\\', "/")
            .to_ascii_lowercase();
    }
    noyce_core::byovm::normalize_repo_id(url).unwrap_or_else(|| {
        url.trim_end_matches('/')
            .trim_end_matches(".git")
            .replace('\\', "/")
            .to_ascii_lowercase()
    })
}

/// Whether two remote addresses name the same repository.
pub(crate) fn same_remote(a: &str, b: &str) -> bool {
    remote_key(a) == remote_key(b)
}

// ---------------------------------------------------------------------------------------------
// Running git

/// The git argv for `args`: with a token, the helper that reads it from the environment comes
/// first. The token itself is never part of it.
pub(crate) fn git_argv(args: &[&str], cred: Option<&GitCred>) -> Vec<String> {
    let mut argv = Vec::with_capacity(args.len() + 4);
    if cred.is_some() {
        argv.extend(["-c", HELPER_RESET, "-c", HELPER].map(str::to_owned));
    }
    argv.extend(args.iter().map(|a| (*a).to_owned()));
    argv
}

/// The environment that carries a token to the helper.
pub(crate) fn cred_env(cred: &GitCred) -> [(&'static str, String); 3] {
    [
        (ENV_USER, cred.username.clone()),
        (ENV_TOKEN, cred.token.clone()),
        (ENV_HOST, cred.host.clone()),
    ]
}

/// Removes `user:secret@` from any URL in `line`.
fn mask_userinfo(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(at) = rest.find("://") {
        let (head, tail) = rest.split_at(at + 3);
        out.push_str(head);
        let end = tail
            .find(|c: char| c == '/' || c.is_whitespace() || c == '\'' || c == '"')
            .unwrap_or(tail.len());
        let authority = &tail[..end];
        match authority.rsplit_once('@') {
            Some((_, host)) => {
                out.push_str("***@");
                out.push_str(host);
            }
            None => out.push_str(authority),
        }
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}

/// Redacts and bounds what git printed: no token, no URL credentials, the last lines only.
pub(crate) fn clean_output(raw: &str, token: Option<&str>) -> String {
    let mut text = raw.to_owned();
    if let Some(token) = token.filter(|t| !t.is_empty()) {
        text = text.replace(token, "[hidden]");
    }
    let lines: Vec<String> = text
        .split(['\r', '\n'])
        .map(str::trim_end)
        .filter(|l| !l.trim().is_empty())
        .map(|l| noyce_core::redact::redact_chat_content(&mask_userinfo(l)))
        .map(|l| l.chars().take(200).collect())
        .collect();
    let start = lines.len().saturating_sub(OUTPUT_LINES);
    let mut out = lines[start..].join("\n");
    if out.chars().count() > OUTPUT_CHARS {
        out = out
            .chars()
            .rev()
            .take(OUTPUT_CHARS)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
    }
    out
}

#[derive(Debug)]
enum RunError {
    GitMissing,
    TimedOut,
    Io(String),
}

struct GitOut {
    ok: bool,
    stdout: String,
    stderr: String,
}

type Sink<'a> = &'a (dyn Fn(&str) + Send + Sync);

tokio::task_local! {
    /// Nobody asked for this right now: no window may ask for a password, and Git gives way to
    /// what the person is doing.
    static QUIET: ();
}

/// Whether Git reads `url` without a sign-in of Noyce: it is public, or the person's own
/// credentials open it.
pub(crate) async fn opens_alone(dir: &Path, url: &str) -> bool {
    let args = ["ls-remote", "--", url, "HEAD"];
    let out = QUIET.scope((), git_run(dir, &args, None, QUICK_TIMEOUT, None));
    out.await.is_ok_and(|out| out.ok)
}

async fn git_run(
    dir: &Path,
    args: &[&str],
    cred: Option<&GitCred>,
    timeout: Duration,
    sink: Option<Sink<'_>>,
) -> Result<GitOut, RunError> {
    use tokio::io::AsyncReadExt as _;
    let argv = git_argv(args, cred);
    let argv: Vec<&str> = argv.iter().map(String::as_str).collect();
    let mut native = noyce_platform::executables::workspace_command("git", dir, &argv)
        .map_err(|e| RunError::Io(e.to_string()))?;
    noyce_platform::process_tree::ProcessTree::apart(&mut native);
    let mut command = tokio::process::Command::from(native);
    command
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
        .env("LC_ALL", "C")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    let quiet = QUIET.try_with(|()| ()).is_ok();
    if quiet {
        // Empty is none: Git then does not start the program that asks in a window.
        command
            .env("GIT_ASKPASS", "")
            .env("SSH_ASKPASS_REQUIRE", "never");
    }
    if let Some(cred) = cred {
        command.envs(cred_env(cred));
        if noyce_core::wsl::distro_of(&dir.to_string_lossy()).is_some() {
            let mut keys = std::env::var("WSLENV").unwrap_or_default();
            if !keys.is_empty() {
                keys.push(':');
            }
            keys.push_str(&format!("{ENV_USER}/u:{ENV_TOKEN}/u:{ENV_HOST}/u"));
            command.env("WSLENV", keys);
        }
    }
    let mut child = command.spawn().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            RunError::GitMissing
        } else {
            RunError::Io(e.to_string())
        }
    })?;
    // Dropped before `child`: once `git` is gone, nothing says what it had started.
    let tree = child
        .id()
        .map(noyce_platform::process_tree::ProcessTree::new);
    if quiet && let Some(pid) = child.id() {
        // Only slower for the person when it does not work.
        let _ = noyce_platform::priority::lower_priority(pid);
    }
    let mut stdout = child.stdout.take();
    let mut stderr = child.stderr.take();
    let token = cred.map(|c| c.token.as_str());
    let read_out = async {
        let mut buf = Vec::new();
        if let Some(out) = stdout.as_mut() {
            let _ = out.take(4 << 20).read_to_end(&mut buf).await;
        }
        String::from_utf8_lossy(&buf).into_owned()
    };
    let read_err = async {
        let mut all = String::new();
        let mut chunk = [0_u8; 4096];
        if let Some(err) = stderr.as_mut() {
            loop {
                match err.read(&mut chunk).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        all.push_str(&String::from_utf8_lossy(&chunk[..n]));
                        if all.len() > 64 * 1024 {
                            let cut = all.len() - 32 * 1024;
                            let cut = (cut..all.len())
                                .find(|i| all.is_char_boundary(*i))
                                .unwrap_or(all.len());
                            all.drain(..cut);
                        }
                        if let Some(sink) = sink {
                            sink(&clean_output(&all, token));
                        }
                    }
                }
            }
        }
        all
    };
    let work = async {
        let (out, err, status) = tokio::join!(read_out, read_err, child.wait());
        (out, err, status)
    };
    let (out, err, status) = tokio::time::timeout(timeout, work)
        .await
        .map_err(|_| RunError::TimedOut)?;
    let status = status.map_err(|e| RunError::Io(e.to_string()))?;
    if let Some(tree) = tree {
        tree.finished();
    }
    Ok(GitOut {
        ok: status.success(),
        stdout: out.trim().to_owned(),
        stderr: err,
    })
}

// ---------------------------------------------------------------------------------------------
// Registry

struct Prep {
    record: std::sync::Mutex<PrepRecord>,
    cancel: watch::Sender<bool>,
    /// Set once the person answered the trust question; the launch goes on.
    proceed: watch::Sender<bool>,
    running: AtomicBool,
    cred: std::sync::Mutex<Option<GitCred>>,
    env: PrepEnv,
}

static PREPS: LazyLock<std::sync::Mutex<HashMap<String, Arc<Prep>>>> =
    LazyLock::new(Default::default);
static REPO_LOCKS: LazyLock<std::sync::Mutex<HashMap<String, Arc<Mutex<()>>>>> =
    LazyLock::new(Default::default);

fn repo_lock(key: &Path) -> Arc<Mutex<()>> {
    let key = key.to_string_lossy().to_ascii_lowercase();
    REPO_LOCKS
        .lock()
        .map(|mut locks| Arc::clone(locks.entry(key).or_default()))
        .unwrap_or_default()
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 80 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

impl Prep {
    fn snapshot(&self) -> PrepRecord {
        self.record
            .lock()
            .map(|r| r.clone())
            .unwrap_or_else(|poisoned| poisoned.into_inner().clone())
    }

    fn update(&self, change: impl FnOnce(&mut PrepRecord)) {
        let snapshot = {
            let Ok(mut record) = self.record.lock() else {
                return;
            };
            change(&mut record);
            record.updated_at = chrono::Utc::now().to_rfc3339();
            record.clone()
        };
        save(&self.env.state_dir, &snapshot);
    }

    fn step(&self, id: StepId, state: StepState, detail: Option<String>) {
        self.update(|r| {
            if let Some(step) = r.step_mut(id) {
                step.state = state;
                if let Some(detail) = detail {
                    step.detail = detail;
                }
                if state == StepState::Running {
                    step.output.clear();
                }
            }
        });
    }

    /// Live output while a step runs; kept in memory, written with the next state change.
    fn output(&self, id: StepId, text: &str) {
        if let Ok(mut record) = self.record.lock()
            && let Some(step) = record.step_mut(id)
        {
            text.clone_into(&mut step.output);
        }
    }

    fn cred(&self) -> Option<GitCred> {
        self.cred.lock().ok().and_then(|c| c.clone())
    }
}

fn save(dir: &Path, record: &PrepRecord) {
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let Ok(raw) = serde_json::to_vec_pretty(record) else {
        return;
    };
    let path = dir.join(format!("{}.json", record.id));
    let tmp = dir.join(format!("{}.json.tmp", record.id));
    if std::fs::write(&tmp, raw).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}

/// Reads a stored preparation. One that was running when Noyce stopped is shown as stopped.
fn load(dir: &Path, id: &str) -> Option<PrepRecord> {
    if !valid_id(id) {
        return None;
    }
    let raw = std::fs::read(dir.join(format!("{id}.json"))).ok()?;
    let mut record: PrepRecord = serde_json::from_slice(&raw).ok()?;
    if record.phase == Phase::Running {
        record.waiting_trust = None;
        record.phase = Phase::Failed;
        record.error = Some("Noyce stopped while this repository was being prepared. Press Retry to continue; finished work is reused.".to_owned());
        for step in &mut record.steps {
            if step.state == StepState::Running {
                step.state = StepState::Failed;
            }
        }
    }
    Some(record)
}

fn prune(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|m| m.elapsed().ok())
            .is_some_and(|age| age > KEEP_RECORDS);
        if old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

fn find(env: &PrepEnv, id: &str) -> Option<Arc<Prep>> {
    if let Some(prep) = PREPS.lock().ok()?.get(id) {
        return Some(Arc::clone(prep));
    }
    let record = load(&env.state_dir, id)?;
    let (cancel, _) = watch::channel(false);
    let prep = Arc::new(Prep {
        record: std::sync::Mutex::new(record),
        cancel,
        proceed: watch::channel(false).0,
        running: AtomicBool::new(false),
        cred: std::sync::Mutex::new(None),
        env: env.clone(),
    });
    PREPS.lock().ok()?.insert(id.to_owned(), Arc::clone(&prep));
    Some(prep)
}

/// Starts a preparation and returns its first state.
pub(crate) fn start(env: &PrepEnv, spec: PrepSpec) -> PrepRecord {
    prune(&env.state_dir);
    let id = format!("prep-{}", crate::unique_id::unique_nanos());
    let record = PrepRecord::new(id.clone(), spec);
    save(&env.state_dir, &record);
    let (cancel, _) = watch::channel(false);
    let (proceed, _) = watch::channel(false);
    let prep = Arc::new(Prep {
        record: std::sync::Mutex::new(record.clone()),
        cancel,
        proceed,
        running: AtomicBool::new(true),
        cred: std::sync::Mutex::new(None),
        env: env.clone(),
    });
    if let Ok(mut preps) = PREPS.lock() {
        preps.insert(id, Arc::clone(&prep));
    }
    tokio::spawn(drive(prep));
    record
}

/// Prepares `spec` while nobody waits for it, and answers when that is over. It is not listed and
/// leaves no record.
pub(crate) async fn quietly(env: &PrepEnv, spec: PrepSpec) -> PrepRecord {
    let id = format!("quiet-{}", crate::unique_id::unique_nanos());
    let prep = Arc::new(Prep {
        record: std::sync::Mutex::new(PrepRecord::new(id.clone(), spec)),
        cancel: watch::channel(false).0,
        proceed: watch::channel(false).0,
        running: AtomicBool::new(true),
        cred: std::sync::Mutex::new(None),
        env: env.clone(),
    });
    QUIET.scope((), drive(Arc::clone(&prep))).await;
    let _ = std::fs::remove_file(env.state_dir.join(format!("{id}.json")));
    prep.snapshot()
}

/// The current state of a preparation.
pub(crate) fn status(env: &PrepEnv, id: &str) -> Option<PrepRecord> {
    find(env, id).map(|prep| prep.snapshot())
}

/// Asks a running preparation to stop. A clone or fetch in flight is stopped and its partial
/// folder removed; the agent launch itself is not interrupted once it began.
pub(crate) fn cancel(env: &PrepEnv, id: &str) -> Option<PrepRecord> {
    let prep = find(env, id)?;
    if prep.running.load(Ordering::SeqCst) {
        prep.cancel.send_replace(true);
    }
    Some(prep.snapshot())
}

/// Goes on with a preparation that waits for the trust question, once the person answered it.
pub(crate) fn proceed(env: &PrepEnv, id: &str) -> Option<PrepRecord> {
    let prep = find(env, id)?;
    prep.proceed.send_replace(true);
    Some(prep.snapshot())
}

/// Runs a failed or cancelled preparation again. Finished work (the clone, the fetched branch)
/// is found and reused; nothing is cloned twice.
pub(crate) fn retry(env: &PrepEnv, id: &str) -> Option<PrepRecord> {
    let prep = find(env, id)?;
    if prep.running.swap(true, Ordering::SeqCst) {
        return Some(prep.snapshot());
    }
    if prep.snapshot().phase == Phase::Done {
        prep.running.store(false, Ordering::SeqCst);
        return Some(prep.snapshot());
    }
    prep.cancel.send_replace(false);
    prep.proceed.send_replace(false);
    prep.update(|r| {
        r.phase = Phase::Running;
        r.error = None;
        r.attempts += 1;
        for step in &mut r.steps {
            step.state = StepState::Pending;
            step.output.clear();
        }
    });
    let snapshot = prep.snapshot();
    tokio::spawn(drive(prep));
    Some(snapshot)
}

// ---------------------------------------------------------------------------------------------
// The steps

#[derive(Default)]
struct Ctx {
    root: Option<PathBuf>,
    clone: Option<PathBuf>,
    partial: Option<PathBuf>,
    branch: Option<String>,
    commit: Option<String>,
    worktree: Option<WorktreeRecord>,
    repo_guard: Option<tokio::sync::OwnedMutexGuard<()>>,
}

struct Fail {
    message: String,
    output: String,
}

impl From<String> for Fail {
    fn from(message: String) -> Self {
        Self {
            message,
            output: String::new(),
        }
    }
}

async fn drive(prep: Arc<Prep>) {
    let mut cancel_rx = prep.cancel.subscribe();
    let mut ctx = Ctx::default();
    let mut outcome: Result<(), (StepId, Fail)> = Ok(());
    let mut canceled = false;
    for step in StepId::of(&prep.snapshot().spec) {
        if *cancel_rx.borrow() {
            canceled = true;
            break;
        }
        prep.step(step, StepState::Running, Some(String::new()));
        if step == StepId::Launch && wait_for_trust(&prep, &ctx, &mut cancel_rx).await {
            canceled = true;
            prep.step(step, StepState::Canceled, None);
            break;
        }
        let result = if step == StepId::Launch {
            run_step(&prep, step, &mut ctx).await
        } else {
            tokio::select! {
                result = run_step(&prep, step, &mut ctx) => result,
                _ = cancel_rx.wait_for(|c| *c) => {
                    canceled = true;
                    Err(Fail::from("Cancelled.".to_owned()))
                }
            }
        };
        match result {
            Ok(detail) => prep.step(step, StepState::Done, Some(detail)),
            Err(_) if canceled => {
                prep.step(step, StepState::Canceled, None);
                break;
            }
            Err(fail) => {
                outcome = Err((step, fail));
                break;
            }
        }
    }
    // Leave nothing half made: a partial clone is removed, an unused worktree too.
    if let Some(partial) = ctx.partial.take() {
        remove_partial(&partial).await;
    }
    let finished = outcome.is_ok() && !canceled;
    if finished
        && prep.snapshot().spec.agent == NO_AGENT
        && let Some(clone) = &ctx.clone
    {
        prep.env.host.cloned(clone).await;
    }
    if !finished && let Some(record) = ctx.worktree.take() {
        if Path::new(&record.path).exists() {
            wt::abort_launch(&prep.env.worktree_root, &record).await;
        }
        prep.update(|r| r.worktree_path = None);
    }
    drop(ctx.repo_guard.take());
    prep.update(|r| match (&outcome, canceled) {
        (_, true) => {
            r.phase = Phase::Canceled;
            r.error = Some(
                "Cancelled. Nothing in your folders was changed; press Retry to start again."
                    .to_owned(),
            );
        }
        (Ok(()), false) => {
            r.phase = Phase::Done;
            r.error = None;
        }
        (Err((step, fail)), false) => {
            r.phase = Phase::Failed;
            r.error = Some(fail.message.clone());
            if let Some(s) = r.step_mut(*step) {
                s.state = StepState::Failed;
                s.detail.clone_from(&fail.message);
                if !fail.output.is_empty() {
                    s.output.clone_from(&fail.output);
                }
            }
        }
    });
    prep.running.store(false, Ordering::SeqCst);
}

/// Holds the launch until the person chose how much the agent may do in a new project, when the
/// console asked for that and no trust level covers the folder yet. `true` when cancelled.
async fn wait_for_trust(
    prep: &Arc<Prep>,
    ctx: &Ctx,
    cancel_rx: &mut watch::Receiver<bool>,
) -> bool {
    let Some(clone) = ctx.clone.clone() else {
        return false;
    };
    let probe = ctx
        .worktree
        .as_ref()
        .map_or_else(|| clone.clone(), |tree| PathBuf::from(&tree.path));
    if !prep.snapshot().spec.ask_trust
        || prep.env.host.trust_chosen(&probe)
        || prep.env.host.trust_chosen(&clone)
    {
        return false;
    }
    prep.update(|r| r.waiting_trust = Some(clone.to_string_lossy().into_owned()));
    prep.step(
        StepId::Launch,
        StepState::Running,
        Some("Waiting for you to choose what the agent may do in this project.".to_owned()),
    );
    let mut proceed_rx = prep.proceed.subscribe();
    let canceled = tokio::select! {
        _ = proceed_rx.wait_for(|go| *go) => false,
        _ = cancel_rx.wait_for(|c| *c) => true,
    };
    prep.update(|r| r.waiting_trust = None);
    canceled
}

/// The folder a repository is cloned to, unless something else is there.
fn managed(root: &Path, folder: &[String]) -> PathBuf {
    folder.iter().fold(root.to_path_buf(), |at, it| at.join(it))
}

/// Removes what clones of `folder` left half made, unless one runs.
pub(crate) async fn sweep(root: &Path, folder: &[String]) {
    let base = managed(root, folder);
    let Ok(_one) = repo_lock(&base).try_lock_owned() else {
        return;
    };
    let name = base.file_name().map(|it| it.to_string_lossy().into_owned());
    let (Some(parent), Some(name)) = (base.parent(), name) else {
        return;
    };
    for entry in std::fs::read_dir(parent).into_iter().flatten().flatten() {
        let file = entry.file_name().to_string_lossy().into_owned();
        let of = file
            .split_once(PARTIAL)
            .and_then(|it| it.0.strip_prefix('.'));
        let of = of.and_then(|it| it.strip_prefix(&*name));
        let number = |it: &str| it.is_empty() || it[1..].parse::<usize>().is_ok();
        if of.is_some_and(|it| (it.is_empty() || it.starts_with('-')) && number(it)) {
            remove_partial(&entry.path()).await;
        }
    }
}

/// Deletes a clone in `folder` of Noyce's own when `keeps` has no reason against it, which is
/// answered otherwise. No preparation uses the clone meanwhile.
pub(crate) async fn remove_clone(
    root: &Path,
    folder: &[String],
    clone: &Path,
    keeps: impl Future<Output = Option<String>>,
) -> Result<(), String> {
    let base = managed(root, folder);
    let _one = repo_lock(&base).lock_owned().await;
    if !clone.exists() {
        return Ok(());
    }
    if let Some(why) = keeps.await {
        return Err(why);
    }
    // Under another name first: on Windows that fails while a program uses it.
    let name = clone.file_name().unwrap_or_default().to_string_lossy();
    let gone = clone.with_file_name(format!(
        ".{name}{PARTIAL}{}",
        crate::unique_id::unique_nanos()
    ));
    std::fs::rename(clone, &gone)
        .map_err(|_| "Another program uses it. Close that, then try again.".to_owned())?;
    remove_partial(&gone).await;
    Ok(())
}

async fn remove_partial(path: &Path) {
    for _ in 0..10 {
        if !path.exists() || std::fs::remove_dir_all(path).is_ok() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    tracing::warn!("a half made copy of a project could not be removed; the next look tries again");
}

async fn run_step(prep: &Arc<Prep>, step: StepId, ctx: &mut Ctx) -> Result<String, Fail> {
    let spec = prep.snapshot().spec;
    match step {
        StepId::Host => step_host(prep, &spec, ctx).await,
        StepId::Agent => {
            let root = ctx.root.clone().unwrap_or_default();
            Ok(prep.env.host.agent_ready(&spec, &root).await?)
        }
        StepId::Checks => step_checks(prep, &spec, ctx).await,
        StepId::Clone => step_clone(prep, &spec, ctx).await,
        StepId::Fetch => step_fetch(prep, &spec, ctx).await,
        StepId::Worktree => step_worktree(prep, ctx).await,
        StepId::Launch => step_launch(prep, &spec, ctx).await,
    }
}

async fn step_host(prep: &Arc<Prep>, spec: &PrepSpec, ctx: &mut Ctx) -> Result<String, Fail> {
    let root = match &spec.distro {
        None => prep.env.local_root.clone(),
        Some(distro) => wsl_root(distro).await?,
    };
    std::fs::create_dir_all(&root).map_err(|e| {
        format!(
            "Noyce could not create {} ({e}). Check that the drive is available, then press Retry.",
            root.display()
        )
    })?;
    ctx.root = Some(root);
    Ok(format!("{} is ready.", prep.snapshot().machine))
}

/// The root of a WSL distribution as a Windows share, after checking its name.
fn wsl_share(distro: &str) -> Result<PathBuf, String> {
    if distro.is_empty()
        || distro.starts_with('-')
        || !distro
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    {
        return Err("That WSL distribution name is not valid. Pick it again in Run in.".to_owned());
    }
    if !cfg!(windows) {
        return Err("WSL is available on Windows only. Pick This computer in Run in.".to_owned());
    }
    Ok(PathBuf::from(format!("\\\\wsl.localhost\\{distro}\\")))
}

async fn wsl_root(distro: &str) -> Result<PathBuf, String> {
    let share = wsl_share(distro)?;
    let native = noyce_platform::executables::workspace_command(
        "sh",
        &share,
        &["-c", "printf %s \"$HOME\""],
    )
    .map_err(|e| format!("{e}"))?;
    let out = tokio::time::timeout(
        QUICK_TIMEOUT,
        tokio::process::Command::from(native).output(),
    )
    .await
    .map_err(|_| {
        format!("WSL {distro} did not answer within a minute. Open it once, then press Retry.")
    })?
    .map_err(|_| format!("Noyce could not start WSL {distro}. Open it once, then press Retry."))?;
    let home = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    noyce_core::wsl::linux_to_unc(
        distro,
        &format!("{}/noyce/repos", home.trim_end_matches('/')),
    )
    .filter(|_| out.status.success() && home.starts_with('/'))
    .map(PathBuf::from)
    .ok_or_else(|| {
        format!(
            "Noyce could not find your home folder in WSL {distro}. Open it once, then press Retry."
        )
    })
}

async fn step_checks(prep: &Arc<Prep>, spec: &PrepSpec, ctx: &mut Ctx) -> Result<String, Fail> {
    let root = ctx.root.clone().unwrap_or_default();
    let machine = prep.snapshot().machine;
    let version = match git_run(&root, &["--version"], None, QUICK_TIMEOUT, None).await {
        Ok(out) if out.ok => out.stdout,
        Ok(_) | Err(RunError::GitMissing) => {
            return Err(format!(
                "Git is not installed on {machine}. Install Git, then press Retry."
            )
            .into());
        }
        Err(error) => {
            return Err(
                format!("Noyce could not run Git on {machine} ({error:?}). Press Retry.").into(),
            );
        }
    };
    if std::env::var_os("NOYCE_SKIP_DISK_GUARD").is_none() {
        noyce_core::byovm::check_min_disk_space(
            noyce_platform::disk_free_bytes(&root),
            "clone the repository",
        )
        .map_err(|e| format!("{e} Free some space, then press Retry."))?;
    }
    let cred = prep.env.host.credential(spec).await?;
    let signed = match (&cred, &spec.provider) {
        (Some(_), Some(provider)) => format!("using your {} sign-in", provider_name(provider)),
        (None, Some(_)) => "using your own Git credentials".to_owned(),
        (_, None) => "using your own Git credentials for this address".to_owned(),
    };
    if let Ok(mut slot) = prep.cred.lock() {
        *slot = cred;
    }
    Ok(format!("{version}, {signed}."))
}

fn provider_name(id: &str) -> &'static str {
    crate::connections::Provider::parse(id).map_or("Git", crate::connections::Provider::name)
}

fn git_failure(spec: &PrepSpec, action: &str, stderr: &str, token: Option<&str>) -> Fail {
    let lower = stderr.to_ascii_lowercase();
    let host = spec.folder.first().cloned().unwrap_or_default();
    let message = if lower.contains("couldn't find remote ref") {
        format!(
            "The branch {} is not on {} any more. Pick another branch, then press Retry.",
            spec.branch.as_deref().unwrap_or("you chose"),
            spec.display
        )
    } else if [
        "authentication failed",
        "could not read username",
        "could not read password",
        "terminal prompts disabled",
        "permission denied",
        "access denied",
        "repository not found",
        "not found",
        "403",
        "401",
        "does not appear to be a git repository",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
    {
        match &spec.provider {
            Some(provider) => format!(
                "{} did not let this sign-in read {}. The repository may have been removed from the app's access, or the sign-in ended. Check the repository access on {}, or sign in again under Settings, Connections, then press Retry. Nothing on this computer was changed.",
                provider_name(provider),
                spec.display,
                provider_name(provider)
            ),
            None => format!(
                "Git could not read {} with your credentials. Check the address, and set up access to {host} (an SSH key or your credential manager), then press Retry.",
                spec.display
            ),
        }
    } else if [
        "could not resolve host",
        "unable to access",
        "timed out",
        "network is unreachable",
        "connection refused",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
    {
        format!("Noyce could not reach {host}. Check the internet connection, then press Retry.")
    } else {
        let last = clean_output(stderr, token)
            .lines()
            .last()
            .unwrap_or("no details")
            .to_owned();
        format!("{action} stopped: {last}. Press Retry, or check the output below.")
    };
    Fail {
        message,
        output: clean_output(stderr, token),
    }
}

fn run_failure(machine: &str, error: &RunError, action: &str) -> Fail {
    Fail::from(match error {
        RunError::GitMissing => {
            format!("Git is not installed on {machine}. Install Git, then press Retry.")
        }
        RunError::TimedOut => {
            format!(
                "{action} took too long and was stopped. Check the connection, then press Retry."
            )
        }
        RunError::Io(e) => format!("{action} could not run ({e}). Press Retry."),
    })
}

async fn origin_of(dir: &Path) -> Option<String> {
    if !dir.join(".git").exists() {
        return None;
    }
    let out = git_run(
        dir,
        &["config", "--get", "remote.origin.url"],
        None,
        QUICK_TIMEOUT,
        None,
    )
    .await
    .ok()?;
    out.ok.then_some(out.stdout)
}

async fn step_clone(prep: &Arc<Prep>, spec: &PrepSpec, ctx: &mut Ctx) -> Result<String, Fail> {
    let root = ctx.root.clone().unwrap_or_default();
    let base = managed(&root, &spec.folder);
    let lock = repo_lock(&base);
    let guard = match Arc::clone(&lock).try_lock_owned() {
        Ok(guard) => guard,
        Err(_) => {
            prep.update(|r| {
                if let Some(s) = r.step_mut(StepId::Clone) {
                    s.detail =
                        "Waiting for another chat that is preparing this repository.".to_owned();
                }
            });
            lock.lock_owned().await
        }
    };
    ctx.repo_guard = Some(guard);
    let name = base
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "repo".to_owned());
    let mut skipped = Vec::new();
    for n in 1..=MAX_FOLDERS {
        let dest = if n == 1 {
            base.clone()
        } else {
            base.with_file_name(format!("{name}-{n}"))
        };
        if dest.exists() {
            match origin_of(&dest).await {
                Some(origin) if same_remote(&origin, &spec.clone_url) => {
                    ctx.clone = Some(dest.clone());
                    prep.update(|r| r.clone_path = Some(dest.to_string_lossy().into_owned()));
                    let mut detail = format!(
                        "Reusing your clone in {}. Its files and branches are left as they are.",
                        display(&dest)
                    );
                    if !skipped.is_empty() {
                        detail.push_str(&format!(" {}", skipped.join(" ")));
                    }
                    return Ok(detail);
                }
                _ => {
                    skipped.push(format!(
                        "{} holds other files, so Noyce left it alone.",
                        display(&dest)
                    ));
                    continue;
                }
            }
        }
        clone_into(prep, spec, ctx, &dest).await?;
        let mut detail = format!(
            "Cloned into {}. Edits that were not pushed from another computer are not included.",
            display(&dest)
        );
        if !skipped.is_empty() {
            detail.push_str(&format!(" {}", skipped.join(" ")));
        }
        return Ok(detail);
    }
    Err(Fail::from(format!(
        "Noyce found {MAX_FOLDERS} folders named {name} under {} that are not clones of {}. Move or rename some of them, then press Retry.",
        display(base.parent().unwrap_or(&root)),
        spec.display
    )))
}

fn display(path: &Path) -> String {
    noyce_platform::workspaces::display_path(path)
}

async fn clone_into(
    prep: &Arc<Prep>,
    spec: &PrepSpec,
    ctx: &mut Ctx,
    dest: &Path,
) -> Result<(), Fail> {
    let parent = dest.parent().map(Path::to_path_buf).unwrap_or_default();
    std::fs::create_dir_all(&parent).map_err(|e| {
        format!(
            "Noyce could not create {} ({e}). Check the drive, then press Retry.",
            display(&parent)
        )
    })?;
    let name = dest
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let marker = format!(".{name}{PARTIAL}");
    // The repository lock is held: any partial clone here was left by an earlier attempt.
    if let Ok(entries) = std::fs::read_dir(&parent) {
        for entry in entries.flatten() {
            if entry.file_name().to_string_lossy().starts_with(&marker) {
                remove_partial(&entry.path()).await;
            }
        }
    }
    let id = prep.snapshot().id;
    let partial_name = format!("{marker}{id}");
    let partial = parent.join(&partial_name);
    ctx.partial = Some(partial.clone());
    let cred = prep.cred();
    let sink_prep = Arc::clone(prep);
    let sink = move |text: &str| sink_prep.output(StepId::Clone, text);
    let machine = prep.snapshot().machine;
    let mut args = vec!["clone", "--progress", "--origin", "origin"];
    if prep.env.host.light(spec).await {
        args.push("--filter=blob:none");
    }
    args.extend(["--", &spec.clone_url, &partial_name]);
    let out = tokio::select! {
        out = git_run(&parent, &args, cred.as_ref(), CLONE_TIMEOUT, Some(&sink)) => out,
        why = prep.env.host.ends(&partial) => return Err(why.into()),
    }
    .map_err(|e| run_failure(&machine, &e, "Cloning"))?;
    if !out.ok {
        remove_partial(&partial).await;
        ctx.partial = None;
        return Err(git_failure(
            spec,
            "Cloning",
            &out.stderr,
            cred.as_ref().map(|c| c.token.as_str()),
        ));
    }
    if let Some(why) = prep.env.host.refuses(&partial).await {
        return Err(why.into());
    }
    let mut moved = Err(std::io::Error::other("not tried"));
    for _ in 0..10 {
        moved = std::fs::rename(&partial, dest);
        if moved.is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    moved.map_err(|e| {
        format!(
            "The clone finished but could not be moved into {} ({e}). Close programs using that folder, then press Retry.",
            display(dest)
        )
    })?;
    ctx.partial = None;
    ctx.clone = Some(dest.to_path_buf());
    prep.update(|r| {
        r.clone_path = Some(dest.to_string_lossy().into_owned());
        r.made = true;
    });
    Ok(())
}

async fn default_branch(clone: &Path, cred: Option<&GitCred>) -> Option<String> {
    if let Ok(out) = git_run(
        clone,
        &["ls-remote", "--symref", "origin", "HEAD"],
        cred,
        QUICK_TIMEOUT,
        None,
    )
    .await
        && out.ok
        && let Some(branch) = out.stdout.lines().find_map(|line| {
            line.strip_prefix("ref: refs/heads/")
                .and_then(|rest| rest.split('\t').next())
                .map(str::to_owned)
        })
    {
        return Some(branch);
    }
    let out = git_run(
        clone,
        &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"],
        None,
        QUICK_TIMEOUT,
        None,
    )
    .await
    .ok()?;
    out.ok
        .then(|| out.stdout.strip_prefix("origin/").map(str::to_owned))
        .flatten()
}

async fn step_fetch(prep: &Arc<Prep>, spec: &PrepSpec, ctx: &mut Ctx) -> Result<String, Fail> {
    let clone = ctx.clone.clone().unwrap_or_default();
    let cred = prep.cred();
    let machine = prep.snapshot().machine;
    let branch = match spec.branch.as_deref().map(str::trim).filter(|b| !b.is_empty()) {
        Some(branch) => branch.to_owned(),
        None => default_branch(&clone, cred.as_ref()).await.ok_or_else(|| {
            format!(
                "{} has no commits yet, so there is nothing to start a chat on. Push a first commit, then press Retry.",
                spec.display
            )
        })?,
    };
    let valid = branch.len() <= 200
        && !branch.starts_with('-')
        && git_run(
            &clone,
            &["check-ref-format", "--branch", &branch],
            None,
            QUICK_TIMEOUT,
            None,
        )
        .await
        .is_ok_and(|out| out.ok);
    if !valid {
        return Err(format!(
            "\"{branch}\" is not a valid branch name. Pick a branch from the list."
        )
        .into());
    }
    prep.update(|r| r.branch = Some(branch.clone()));
    let sink_prep = Arc::clone(prep);
    let sink = move |text: &str| sink_prep.output(StepId::Fetch, text);
    let refspec = format!("+refs/heads/{branch}:refs/remotes/origin/{branch}");
    let args = ["fetch", "--no-tags", "--progress", "origin", &refspec];
    let written = clone.join(".git");
    let out = tokio::select! {
        out = git_run(&clone, &args, cred.as_ref(), FETCH_TIMEOUT, Some(&sink)) => out,
        why = prep.env.host.ends(&written) => return Err(why.into()),
    }
    .map_err(|e| run_failure(&machine, &e, "Fetching"))?;
    if !out.ok {
        let mut fail = git_failure(
            spec,
            "Fetching",
            &out.stderr,
            cred.as_ref().map(|c| c.token.as_str()),
        );
        if out
            .stderr
            .to_ascii_lowercase()
            .contains("couldn't find remote ref")
        {
            fail.message = format!(
                "The branch {branch} is not on {} any more. Pick another branch, then press Retry.",
                spec.display
            );
        }
        return Err(fail);
    }
    let rev = format!("refs/remotes/origin/{branch}^{{commit}}");
    let commit = git_run(
        &clone,
        &["rev-parse", "--verify", &rev],
        None,
        QUICK_TIMEOUT,
        None,
    )
    .await
    .ok()
    .filter(|o| o.ok)
    .map(|o| o.stdout)
    .ok_or_else(|| format!("Noyce fetched {branch} but could not read it. Press Retry."))?;
    if QUIET.try_with(|()| ()).is_ok() {
        // A clone that leaves contents on the server gets the new ones now, in one go: a worktree
        // of this branch then needs no connection. Any other clone has them, so nothing happens.
        let args = ["diff", "--shortstat", "--no-renames", "--no-ext-diff"];
        let args = [&args[..], &["--no-textconv", "HEAD", &rev, "--"]].concat();
        let _ = git_run(&clone, &args, cred.as_ref(), FETCH_TIMEOUT, None).await;
    }
    ctx.branch = Some(branch.clone());
    let short: String = commit.chars().take(8).collect();
    ctx.commit = Some(commit);
    Ok(format!("Fetched {branch} at {short}."))
}

async fn step_worktree(prep: &Arc<Prep>, ctx: &mut Ctx) -> Result<String, Fail> {
    let record = prep.snapshot();
    let root = &prep.env.worktree_root;
    let existing =
        wt::load_record(root, &record.session_id).filter(|r| Path::new(&r.path).is_dir());
    let tree = match existing {
        Some(tree) => tree,
        None => {
            let clone = ctx.clone.clone().unwrap_or_default();
            let branch = ctx.branch.clone().unwrap_or_default();
            let commit = ctx.commit.clone().unwrap_or_default();
            wt::create_from(
                root,
                &clone,
                &record.session_id,
                None,
                Some(wt::BaseRef {
                    branch: &branch,
                    commit: &commit,
                }),
            )
            .await
            .map_err(|e| Fail::from(e.to_string()))?
        }
    };
    let detail = format!(
        "Branch {} in {}. Setup scripts in the repository were not run.",
        tree.branch,
        display(Path::new(&tree.path))
    );
    prep.update(|r| r.worktree_path = Some(tree.path.clone()));
    ctx.worktree = Some(tree);
    // Other chats may use the clone again now.
    drop(ctx.repo_guard.take());
    Ok(detail)
}

async fn step_launch(prep: &Arc<Prep>, spec: &PrepSpec, ctx: &mut Ctx) -> Result<String, Fail> {
    if *prep.cancel.borrow() {
        return Err(Fail::from("Cancelled.".to_owned()));
    }
    let Some(tree) = ctx.worktree.clone() else {
        return Err(Fail::from(
            "The worktree is missing. Press Retry.".to_owned(),
        ));
    };
    let reply = prep.env.host.launch(spec, &tree).await?;
    prep.update(|r| r.launch = Some(reply));
    // The chat owns the worktree now.
    ctx.worktree = None;
    Ok("The agent started.".to_owned())
}

// ---------------------------------------------------------------------------------------------
// Commands

fn text<'a>(request: &'a Value, key: &str) -> Option<&'a str> {
    request
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|v| !v.is_empty())
}

/// Builds what to prepare from a `repo_prepare` request.
///
/// # Errors
/// A sentence naming the missing or unusable field.
pub(crate) fn spec_from_request(
    request: &Value,
    conn_profile: &str,
    remote_origin: bool,
    allow_local: bool,
) -> Result<PrepSpec, String> {
    let clone_url = text(request, "clone_url")
        .ok_or("Choose a repository, or enter its clone URL.")?
        .to_owned();
    let provider = match text(request, "provider") {
        Some(p @ ("github" | "gitlab" | "bitbucket")) => Some(p.to_owned()),
        Some(_) => {
            return Err("Choose GitHub, GitLab or Bitbucket, or enter a clone URL.".to_owned());
        }
        None => None,
    };
    let folder = parse_clone_url(&clone_url, allow_local)?;
    let agent = text(request, "agent")
        .ok_or("Choose an agent first.")?
        .to_owned();
    if agent.len() > 120 || agent.starts_with('-') || agent.chars().any(char::is_control) {
        return Err("That agent name is not valid.".to_owned());
    }
    let display = text(request, "full_name").map_or_else(
        || folder[1..].join("/"),
        |name| name.chars().take(200).collect(),
    );
    let distro = text(request, "distro").map(str::to_owned);
    Ok(PrepSpec {
        provider,
        clone_url,
        display,
        folder,
        branch: text(request, "branch").map(str::to_owned),
        distro,
        agent,
        model: text(request, "model").map(str::to_owned),
        effort: text(request, "effort").map(str::to_owned),
        agent_profile: text(request, "profile_id").map(str::to_owned),
        conn_profile: conn_profile.to_owned(),
        remote_origin,
        ask_trust: request["ask_trust"] == true,
    })
}

fn error(message: impl Into<String>) -> Value {
    json!({"type": "error", "message": message.into()})
}

fn prep_reply(record: Option<PrepRecord>) -> Value {
    match record {
        Some(record) => json!({"type": "repo_prep", "prep": record.to_json()}),
        None => error("That preparation is no longer known. Start the chat again."),
    }
}

async fn conn_profile(db: &Arc<Mutex<noyce_store::Database>>, request: &Value) -> String {
    match text(request, "connection_profile") {
        Some(profile) => profile.to_owned(),
        None => db
            .lock()
            .await
            .active_profile_id()
            .unwrap_or_else(|_| noyce_core::profiles::DEFAULT_PROFILE_ID.to_owned()),
    }
}

/// Lists a remote's branches with `git ls-remote`, default branch first.
async fn branches(
    dir: &Path,
    url: &str,
    cred: Option<&GitCred>,
) -> Result<(Vec<String>, Option<String>), String> {
    let out = git_run(
        dir,
        &["ls-remote", "--symref", "--", url, "HEAD", "refs/heads/*"],
        cred,
        QUICK_TIMEOUT,
        None,
    )
    .await
    .map_err(|e| match e {
        RunError::GitMissing => "Git is not installed. Install Git, then try again.".to_owned(),
        RunError::TimedOut => {
            "Listing branches took too long. Check the connection, then try again.".to_owned()
        }
        RunError::Io(e) => format!("Noyce could not run Git ({e})."),
    })?;
    if !out.ok {
        let spec = PrepSpec {
            provider: None,
            clone_url: url.to_owned(),
            display: url.to_owned(),
            folder: Vec::new(),
            branch: None,
            distro: None,
            agent: String::new(),
            model: None,
            effort: None,
            agent_profile: None,
            conn_profile: String::new(),
            remote_origin: false,
            ask_trust: false,
        };
        return Err(git_failure(
            &spec,
            "Listing branches",
            &out.stderr,
            cred.map(|c| c.token.as_str()),
        )
        .message);
    }
    let mut default = None;
    let mut list = Vec::new();
    for line in out.stdout.lines() {
        if let Some(rest) = line.strip_prefix("ref: refs/heads/") {
            default = rest.split('\t').next().map(str::to_owned);
        } else if let Some((_, name)) = line.split_once('\t')
            && let Some(branch) = name.strip_prefix("refs/heads/")
        {
            list.push(branch.to_owned());
        }
    }
    list.sort_by_key(|b| b.to_ascii_lowercase());
    if let Some(d) = &default
        && let Some(at) = list.iter().position(|b| b == d)
    {
        let d = list.remove(at);
        list.insert(0, d);
    }
    list.truncate(1000);
    Ok((list, default))
}

/// Answers the repository commands; `remote_origin` is true for a paired phone.
pub(crate) async fn command(
    db: &Arc<Mutex<noyce_store::Database>>,
    request: &Value,
    remote_origin: bool,
) -> Value {
    let env = live_env(db);
    command_in(db, &env, request, remote_origin).await
}

async fn command_in(
    db: &Arc<Mutex<noyce_store::Database>>,
    env: &PrepEnv,
    request: &Value,
    remote_origin: bool,
) -> Value {
    let kind = request
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default();
    match kind {
        "repo_sources" => {
            let profile = conn_profile(db, request).await;
            let providers = crate::repo_list::sources_json(&*db.lock().await, &profile);
            json!({"type": "repo_sources", "providers": providers})
        }
        "repo_list" => {
            let Some(provider) =
                text(request, "provider").and_then(crate::connections::Provider::parse)
            else {
                return error("Choose GitHub, GitLab or Bitbucket.");
            };
            let profile = conn_profile(db, request).await;
            let source = match crate::repo_list::resolve_source(
                db,
                &profile,
                provider,
                &crate::connections::Endpoints::live(),
            )
            .await
            {
                Ok(source) => source,
                Err(message) => return error(message),
            };
            let page = request
                .get("page")
                .and_then(Value::as_u64)
                .map_or(1, |p| p.clamp(1, 1000) as usize);
            let query: String = text(request, "query")
                .unwrap_or_default()
                .chars()
                .take(100)
                .collect();
            let refresh = request.get("refresh").and_then(Value::as_bool) == Some(true);
            let key = format!("{profile}|{}|{}", provider.id(), source.via);
            match crate::repo_list::list(
                &source,
                &key,
                &query,
                text(request, "owner"),
                page,
                refresh,
            )
            .await
            {
                Ok(listing) => json!({
                    "type": "repo_list",
                    "provider": provider.id(),
                    "via": source.via,
                    "items": listing.items,
                    "page": listing.page,
                    "has_more": listing.has_more,
                    "owners": listing.owners,
                }),
                Err(message) => error(message),
            }
        }
        "repo_branches" => {
            let Some(url) = text(request, "clone_url") else {
                return error("Choose a repository first.");
            };
            if let Err(message) = parse_clone_url(url, env.allow_local_urls) {
                return error(message);
            }
            let cred = match text(request, "provider") {
                Some(_) => {
                    let mut spec = match spec_from_request(
                        &json!({"clone_url": url, "provider": text(request, "provider"), "agent": "none"}),
                        &conn_profile(db, request).await,
                        false,
                        env.allow_local_urls,
                    ) {
                        Ok(spec) => spec,
                        Err(message) => return error(message),
                    };
                    spec.display = url.to_owned();
                    match env.host.credential(&spec).await {
                        Ok(cred) => cred,
                        Err(message) => return error(message),
                    }
                }
                None => None,
            };
            let dir = match text(request, "distro") {
                Some(distro) => match wsl_share(distro) {
                    Ok(share) => share,
                    Err(message) => return error(message),
                },
                None => noyce_platform::user_home_dir(),
            };
            match branches(&dir, url, cred.as_ref()).await {
                Ok((list, default)) => {
                    json!({"type": "repo_branches", "branches": list, "default_branch": default})
                }
                Err(message) => error(message),
            }
        }
        "repo_prepare" => {
            let profile = conn_profile(db, request).await;
            match spec_from_request(request, &profile, remote_origin, env.allow_local_urls) {
                Ok(spec) => prep_reply(Some(start(env, spec))),
                Err(message) => error(message),
            }
        }
        "repo_prep_status" => prep_reply(text(request, "id").and_then(|id| status(env, id))),
        "repo_prep_cancel" => prep_reply(text(request, "id").and_then(|id| cancel(env, id))),
        "repo_prep_retry" => prep_reply(text(request, "id").and_then(|id| retry(env, id))),
        "repo_prep_continue" => prep_reply(text(request, "id").and_then(|id| proceed(env, id))),
        _ => error("Unknown repository command."),
    }
}

#[cfg(test)]
#[path = "repo_prep_tests.rs"]
mod tests;

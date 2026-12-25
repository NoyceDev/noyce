//! The open pull requests of every project on one page: yours, the ones waiting for your review
//! and the ones Noyce chats and workers opened.
//!
//! Nothing here runs by itself. The page asks (`pull_requests`), gets what was read last at once,
//! and each host whose turn it is is read behind that answer, so a slow or failing host never holds
//! the others up. A host is read at most once a minute, less often when it says so or when many
//! repositories would use up the account's allowance (see [`hosts`]).

mod hosts;
#[cfg(test)]
mod tests;

use crate::connections::{Endpoints, Provider};
use crate::forge::{ForgeKind, RemoteForge};
use crate::ssh::SshTarget;
use hosts::{Ask, Failure, MINUTE, Pr, Read};
use noyce_core::place::Place;
use noyce_store::Database;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex as StdMutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

type Db = Arc<Mutex<Database>>;

/// Repositories read on one host; the projects used longest ago are left out and said so.
const MOST_REPOS: usize = 60;
/// A read that has not ended after this long counts as failed.
const READ_LIMIT: Duration = Duration::from_secs(60);
/// The longest wait between tries of a host that keeps failing.
const LONGEST_RETRY: Duration = Duration::from_secs(900);
/// How long the repository addresses read on an SSH machine are used.
const ORIGINS_FOR: Duration = Duration::from_secs(600);
/// Which chat opened or works on which pull request, newest last.
const CHATS_KEY: &str = "pull_requests.chats";
const MOST_CHATS: usize = 500;

/// A project folder a repository is checked out in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct Spot {
    id: String,
    name: String,
    folder: String,
    place: Place,
}

/// The repositories of one host, read with one profile's sign-in.
#[derive(Debug, Clone)]
struct Group {
    profile: (String, String),
    provider: Provider,
    host: String,
    /// By lower-case `owner/name`, with the projects each belongs to.
    repos: BTreeMap<String, Vec<Spot>>,
    left_out: usize,
}

/// A chat that made or works on a pull request.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Work {
    /// Of this address.
    Url(String),
    /// On this branch of the repository in this folder (and SSH machine).
    Branch {
        machine: Option<String>,
        folder: String,
        branch: String,
    },
}

/// Everything the page needs that is on this computer.
#[derive(Debug, Default)]
struct Here {
    groups: BTreeMap<String, Group>,
    /// Projects on a host Noyce cannot read, by host.
    elsewhere: BTreeMap<String, Vec<String>>,
    /// Projects without a repository address.
    without: Vec<String>,
    /// SSH machines with the project folders whose repositories are read there.
    machines: Vec<(SshTarget, Vec<String>)>,
    /// Newest first.
    chats: Vec<(Work, String)>,
}

/// What is kept of one host between two looks at the page.
#[derive(Debug, Default)]
struct Kept {
    prs: Vec<Pr>,
    unseen: Vec<String>,
    more: Vec<(String, u64)>,
    /// Stopped WSL distributions whose own `gh` was not asked.
    asleep: Vec<String>,
    read_at: Option<String>,
    failure: Option<Failure>,
    fails: u32,
    /// When the read that runs now began.
    reading: Option<Instant>,
    /// Never read before this: the minute, and what the host asked for.
    not_before: Option<Instant>,
    /// Not read again by itself before this, after failures. Refresh does not wait for it.
    retry: Option<Instant>,
}

impl Kept {
    fn is_reading(&self, now: Instant) -> bool {
        self.reading
            .is_some_and(|began| now.duration_since(began) < READ_LIMIT * 2)
    }

    fn is_due(&self, now: Instant, refresh: bool) -> bool {
        !self.is_reading(now)
            && self.not_before.is_none_or(|at| now >= at)
            && (refresh || self.retry.is_none_or(|at| now >= at))
    }

    fn end(&mut self, result: Result<Read, Failure>, now: Instant) {
        self.reading = None;
        match result {
            Ok(read) => {
                self.prs = read.prs;
                self.unseen = read.unseen;
                self.more = read.more;
                self.read_at = Some(chrono::Utc::now().to_rfc3339());
                self.failure = None;
                self.fails = 0;
                self.not_before = Some(now + read.wait.max(MINUTE));
                self.retry = None;
            }
            // Nothing was asked of the host: the next look after signing in reads it.
            Err(failure) if failure.code == "sign_in" => {
                self.prs.clear();
                self.unseen.clear();
                self.more.clear();
                self.not_before = Some(now + Duration::from_secs(10));
                self.retry = None;
                self.failure = Some(failure);
            }
            Err(failure) => {
                self.fails = self.fails.saturating_add(1);
                self.not_before = Some(now + failure.wait.unwrap_or(MINUTE).max(MINUTE));
                self.retry =
                    Some(now + (MINUTE * (1 << (self.fails - 1).min(4))).min(LONGEST_RETRY));
                self.failure = Some(failure);
            }
        }
    }
}

/// The repository addresses read on one SSH machine, by folder; `None` for one without.
#[derive(Debug, Default, Clone)]
struct Origins {
    found: HashMap<String, Option<String>>,
    error: Option<String>,
    reading: Option<Instant>,
    next: Option<Instant>,
}

/// What was read, for as long as Noyce runs. Never written to disk.
#[derive(Default)]
struct Board {
    hosts: StdMutex<HashMap<String, Kept>>,
    machines: StdMutex<HashMap<String, Origins>>,
}

static BOARD: LazyLock<Arc<Board>> = LazyLock::new(Default::default);

fn lock<T>(of: &StdMutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Handles `pull_requests` and `pull_request_chat`.
pub(crate) async fn command(db: &Db, request: &Value) -> Value {
    if request["type"] == "pull_request_chat" {
        let word = |key: &str| request[key].as_str().unwrap_or_default().trim().to_owned();
        let (url, chat) = (word("url"), word("session_id"));
        if chat.is_empty() || !is_web(&url) {
            return json!({"type": "error", "message": "Name the chat and the pull request's address."});
        }
        remember_chat(&*db.lock().await, &url, &chat);
        return json!({"type": "pull_request_chat", "ok": true});
    }
    let origins: HashMap<(String, String), Option<String>> = lock(&BOARD.machines)
        .iter()
        .flat_map(|(machine, read)| {
            read.found
                .iter()
                .map(|(folder, url)| ((machine.clone(), folder.clone()), url.clone()))
        })
        .collect();
    let Some(Ok(here)) = crate::reads::read(db, move |db| look_here(db, &origins)).await else {
        return json!({"type": "error", "message": "Could not read your projects. Try again."});
    };
    let refresh = request["refresh"] == true;
    BOARD.read_machines(&here.machines);
    BOARD.read_hosts(db, &here, refresh);
    BOARD.page(&here, Instant::now())
}

fn is_web(url: &str) -> bool {
    url.len() <= 500
        && (url.starts_with("https://") || url.starts_with("http://"))
        && !url.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// Notes that `chat` opened or works on the pull request at `url`, so the page can open it.
pub(crate) fn remember_chat(db: &Database, url: &str, chat: &str) {
    let mut chats = remembered(db);
    chats.retain(|(known, _)| known != url);
    chats.push((url.to_owned(), chat.to_owned()));
    let old = chats.len().saturating_sub(MOST_CHATS);
    if let Err(error) = db.conn_execute_pref(CHATS_KEY, &json!(chats[old..]).to_string()) {
        tracing::warn!(%error, "could not note which chat a pull request belongs to");
    }
}

fn remembered(db: &Database) -> Vec<(String, String)> {
    db.conn_query_pref(CHATS_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------------------------
// What is on this computer

/// The host and repository of a project key (`host/owner/name`, see
/// [`noyce_core::Project::from_origin`]).
fn forge_of(key: &str, gitlab: Option<&str>) -> RemoteForge {
    // `https://user:token@host/...` is kept as `user/token@host/...`.
    let key = key.rsplit_once('@').map_or(key, |(_, rest)| rest);
    // An ssh or web port became a part of its own: `host/2222/group/name`.
    let mut parts = key.splitn(3, '/');
    if let (Some(host), Some(port), Some(path)) = (parts.next(), parts.next(), parts.next())
        && port.chars().all(|c| c.is_ascii_digit())
        && path.contains('/')
        && host != crate::forge::DEFAULT_GITLAB_HOST
    {
        for host in [format!("{host}:{port}"), host.to_owned()] {
            let forge = crate::forge::detect_forge(&format!("https://{host}/{path}"), gitlab);
            if forge.kind != ForgeKind::Unknown {
                return forge;
            }
        }
    }
    crate::forge::detect_forge(&format!("https://{key}"), gitlab)
}

/// The profile a repository belongs to, worked out from its address and folder alone: reading the
/// folder could wake a stopped WSL distribution.
fn profile_of(
    profiles: &[noyce_core::profiles::Profile],
    active: Option<&str>,
    home: &str,
    remote: &str,
    folder: &str,
) -> (String, String) {
    use noyce_core::profiles as core;
    let id = core::resolve_profile(
        profiles,
        &core::ProfileResolutionInput {
            explicit_profile_id: None,
            repo_remote_url: Some(remote),
            folder_path: Some(folder),
            active_profile_id: active,
            home_dir: Some(home),
        },
    )
    .map_or_else(
        |_| core::DEFAULT_PROFILE_ID.to_owned(),
        |found| found.profile_id,
    );
    let name = profiles
        .iter()
        .find(|profile| profile.id == id)
        .map_or_else(|| id.clone(), |profile| profile.name.clone());
    (id, name)
}

fn look_here(
    db: &Database,
    origins: &HashMap<(String, String), Option<String>>,
) -> Result<Here, noyce_store::Error> {
    let mut here = Here::default();
    let archived = db.archived_projects()?;
    let used = db.projects_last_used()?;
    let profiles = db.list_profiles()?;
    let active = db.active_profile_id().ok();
    let home = noyce_platform::user_home_dir()
        .to_string_lossy()
        .into_owned();
    // (address, project), the project used last first.
    let mut projects: Vec<(Option<String>, Spot)> = Vec::new();
    let mut listed: Vec<noyce_core::Project> = db
        .list_projects()?
        .into_iter()
        .filter(|project| {
            // A folder on an SSH machine has no folder here; it is read from its machine below.
            !project.repo_root.trim().is_empty()
                && !project.is_unassigned()
                && !project.is_scratch()
                && !archived.contains(&project.id)
        })
        .collect();
    listed.sort_by(|a, b| used.get(&b.id).cmp(&used.get(&a.id)));
    for project in listed {
        let address = project
            .has_remote_key()
            .then(|| project.canonical_key.clone());
        projects.push((
            address,
            Spot {
                place: Place::of_folder(&project.repo_root),
                id: project.id,
                name: project.name,
                folder: project.repo_root,
            },
        ));
    }
    let targets = crate::ssh::load_targets(db);
    for row in crate::ssh_remote::project_rows(db) {
        let Some(place @ Place::Ssh { .. }) = row.place else {
            continue;
        };
        let Place::Ssh {
            machine_id, folder, ..
        } = &place
        else {
            continue;
        };
        if row.archived {
            continue;
        }
        if let Some(target) = targets.iter().find(|target| &target.id == machine_id) {
            match here.machines.iter_mut().find(|(t, _)| t.id == target.id) {
                Some((_, folders)) => folders.push(folder.clone()),
                None => here.machines.push((target.clone(), vec![folder.clone()])),
            }
        }
        // Not read yet: it is neither listed nor called a project without an address.
        let Some(address) = origins.get(&(machine_id.clone(), folder.clone())) else {
            continue;
        };
        let spot = Spot {
            id: row.id,
            name: row.name,
            folder: folder.clone(),
            place: place.clone(),
        };
        projects.push((address.clone(), spot));
    }

    let mut gitlab_hosts: HashMap<String, Option<String>> = HashMap::new();
    for (address, spot) in projects {
        let Some(address) = address else {
            here.without.push(spot.name);
            continue;
        };
        let profile = profile_of(&profiles, active.as_deref(), &home, &address, &spot.folder);
        let gitlab = gitlab_hosts.entry(profile.0.clone()).or_insert_with(|| {
            crate::forge::load_saved_gitlab_config_for_profile(&profile.0).map(|cfg| cfg.host)
        });
        let forge = match address.contains("://") || address.contains("git@") {
            true => crate::forge::detect_forge(&address, gitlab.as_deref()),
            false => forge_of(&address, gitlab.as_deref()),
        };
        let provider = match forge.kind {
            ForgeKind::Github => Provider::Github,
            ForgeKind::Gitlab => Provider::Gitlab,
            ForgeKind::Bitbucket => Provider::Bitbucket,
            ForgeKind::Unknown if forge.host.is_empty() => {
                here.without.push(spot.name);
                continue;
            }
            ForgeKind::Unknown => {
                here.elsewhere
                    .entry(forge.host)
                    .or_default()
                    .push(spot.name);
                continue;
            }
        };
        let group = here
            .groups
            .entry(format!("{}|{}|{}", profile.0, provider.id(), forge.host))
            .or_insert_with(|| Group {
                profile,
                provider,
                host: forge.host,
                repos: BTreeMap::new(),
                left_out: 0,
            });
        let repo = forge.project_path.to_ascii_lowercase();
        if group.repos.len() >= MOST_REPOS && !group.repos.contains_key(&repo) {
            group.left_out += 1;
            continue;
        }
        group.repos.entry(repo).or_default().push(spot);
    }
    here.chats = chats(db)?;
    Ok(here)
}

/// The chats that made or work on a pull request, newest first and without deleted ones.
fn chats(db: &Database) -> Result<Vec<(Work, String)>, noyce_store::Error> {
    let mut found: Vec<(Work, String)> = remembered(db)
        .into_iter()
        .rev()
        .map(|(url, chat)| (Work::Url(url), chat))
        .collect();
    found.extend(
        crate::workers::pull_requests(db)
            .into_iter()
            .map(|(url, chat)| (Work::Url(url), chat)),
    );
    for profile in crate::bots::all_profile_ids(db) {
        let tasks: Vec<crate::bots::BotTask> =
            crate::bots::load_json_for_profile(db, &profile, crate::bots::INBOX_KEY)
                .unwrap_or_default();
        found.extend(
            tasks
                .into_iter()
                .rev()
                .filter_map(|task| Some((Work::Url(task.pr_url?), task.session_id?))),
        );
    }
    let mut trees: Vec<_> =
        crate::worktree_session::record_index(&crate::worktree_session::managed_root())
            .into_values()
            .collect();
    trees.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    found.extend(trees.into_iter().map(|tree| {
        let work = Work::Branch {
            machine: None,
            folder: crate::project_trust::normalize(&tree.repo),
            branch: tree.branch,
        };
        (work, tree.session_id)
    }));
    let mut remote = crate::ssh_remote::load_sessions(db);
    remote.sort_by(|a, b| b.started_at.cmp(&a.started_at));
    found.extend(remote.into_iter().filter_map(|session| {
        let tree = session.worktree?;
        let work = Work::Branch {
            machine: Some(session.target_id),
            folder: crate::project_trust::normalize(&tree.repo),
            branch: tree.branch,
        };
        Some((work, session.session_id))
    }));
    let hidden = db.hidden_conversations()?;
    let mut kept = Vec::with_capacity(found.len());
    for (work, chat) in found {
        let root = db.conversation_id(&chat)?;
        if !hidden.contains(&root) && !hidden.contains(&chat) {
            kept.push((work, root));
        }
    }
    Ok(kept)
}

/// The chat a pull request came from: the one that opened it, else the newest one whose worktree
/// is on its branch.
fn chat_of<'a>(chats: &'a [(Work, String)], pr: &Pr, spots: &[Spot]) -> Option<&'a str> {
    let by = |matches: &dyn Fn(&Work) -> bool| {
        chats
            .iter()
            .find(|(work, _)| matches(work))
            .map(|(_, chat)| chat.as_str())
    };
    by(&|work| matches!(work, Work::Url(url) if url.trim_end_matches('/') == pr.url)).or_else(
        || {
            // The same branch name in someone's fork is another branch.
            if pr.fork {
                return None;
            }
            by(&|work| {
                let Work::Branch {
                    machine,
                    folder,
                    branch,
                } = work
                else {
                    return false;
                };
                *branch == pr.source_branch
                    && spots.iter().any(|spot| {
                        let on = match &spot.place {
                            Place::Ssh { machine_id, .. } => Some(machine_id),
                            _ => None,
                        };
                        on == machine.as_ref()
                            && crate::project_trust::normalize(&spot.folder) == *folder
                    })
            })
        },
    )
}

// ---------------------------------------------------------------------------------------------
// Reading and answering

/// The project folders in running WSL distributions, and the names of the stopped ones: a page
/// that is only looked at never starts one.
fn awake(
    wsl: impl IntoIterator<Item = (String, PathBuf)>,
    running: &[String],
) -> (Vec<PathBuf>, Vec<String>) {
    let (mut folders, mut asleep) = (Vec::new(), Vec::new());
    for (distro, folder) in wsl {
        if running
            .iter()
            .any(|name| name.eq_ignore_ascii_case(&distro))
        {
            folders.push(folder);
        } else {
            asleep.push(distro);
        }
    }
    (folders, asleep)
}

/// Prints the `origin` of each folder, one line each, empty for one without.
const ORIGINS_SCRIPT: &str = r#"for folder in "$@"; do
printf '%s\n' "$(git -C "$folder" remote get-url origin 2>/dev/null | head -n 1)"
done"#;

impl Board {
    /// Starts reading each host whose turn it is.
    fn read_hosts(self: &Arc<Self>, db: &Db, here: &Here, refresh: bool) {
        let now = Instant::now();
        for (key, group) in &here.groups {
            {
                let mut hosts = lock(&self.hosts);
                let kept = hosts.entry(key.clone()).or_default();
                if !kept.is_due(now, refresh) {
                    continue;
                }
                kept.reading = Some(now);
            }
            let mut wsl: BTreeMap<String, (String, PathBuf)> = BTreeMap::new();
            for spot in group.repos.values().flatten() {
                if let Place::Wsl { distro } = &spot.place {
                    wsl.entry(distro.to_ascii_lowercase())
                        .or_insert_with(|| (distro.clone(), PathBuf::from(&spot.folder)));
                }
            }
            // Only GitHub is asked through a command line tool there.
            if group.provider != Provider::Github {
                wsl.clear();
            }
            let mut ask = Ask {
                profile: group.profile.0.clone(),
                provider: group.provider,
                host: group.host.clone(),
                repos: group.repos.keys().cloned().collect::<BTreeSet<_>>(),
                wsl: Vec::new(),
            };
            let (board, db, key) = (Arc::clone(self), Arc::clone(db), key.clone());
            tokio::spawn(async move {
                let mut asleep = Vec::new();
                if !wsl.is_empty() {
                    let running =
                        tokio::task::spawn_blocking(noyce_platform::wsl::running_distros_recent)
                            .await
                            .unwrap_or_default();
                    (ask.wsl, asleep) = awake(wsl.into_values(), &running);
                }
                let endpoints = Endpoints::live();
                let read = hosts::read(&db, &ask, &endpoints);
                let result = tokio::time::timeout(READ_LIMIT, read)
                    .await
                    .unwrap_or_else(|_| Err(Failure::too_slow(ask.provider.name())));
                let mut hosts = lock(&board.hosts);
                let kept = hosts.entry(key).or_default();
                kept.asleep = asleep;
                kept.end(result, Instant::now());
            });
        }
    }

    /// Starts reading the repository addresses on each SSH machine that has unread folders or was
    /// last read long ago.
    fn read_machines(self: &Arc<Self>, machines: &[(SshTarget, Vec<String>)]) {
        let now = Instant::now();
        for (target, folders) in machines {
            {
                let mut all = lock(&self.machines);
                let origins = all.entry(target.id.clone()).or_default();
                let reading = origins
                    .reading
                    .is_some_and(|began| now.duration_since(began) < READ_LIMIT * 2);
                if reading || origins.next.is_some_and(|next| now < next) {
                    continue;
                }
                origins.reading = Some(now);
            }
            let (board, target, folders) = (Arc::clone(self), target.clone(), folders.clone());
            tokio::spawn(async move {
                let args: Vec<&str> = folders.iter().map(String::as_str).collect();
                let ran = crate::ssh_remote::run_raw(
                    &target,
                    ORIGINS_SCRIPT,
                    &args,
                    None,
                    Duration::from_secs(30),
                )
                .await;
                let mut all = lock(&board.machines);
                let origins = all.entry(target.id.clone()).or_default();
                origins.reading = None;
                match ran {
                    Ok(ran) => {
                        let printed = String::from_utf8_lossy(&ran.stdout).into_owned();
                        origins.found = folders
                            .into_iter()
                            .zip(printed.lines().map(|line| {
                                Some(line.trim().to_owned()).filter(|url| !url.is_empty())
                            }))
                            .collect();
                        origins.error = None;
                        origins.next = Some(Instant::now() + ORIGINS_FOR);
                    }
                    Err(error) => {
                        origins.error = error.reply()["message"].as_str().map(str::to_owned);
                        origins.next = Some(Instant::now() + MINUTE * 5);
                    }
                }
            });
        }
    }

    /// The page as it is known now.
    fn page(&self, here: &Here, now: Instant) -> Value {
        let mut rows: Vec<(String, Value)> = Vec::new();
        let mut hosts = Vec::new();
        let mut any_reading = false;
        let several = here
            .groups
            .values()
            .map(|group| &group.profile.0)
            .collect::<BTreeSet<_>>()
            .len()
            > 1;
        let none = Kept::default();
        let all = lock(&self.hosts);
        for (key, group) in &here.groups {
            let kept = all.get(key).unwrap_or(&none);
            let reading = kept.is_reading(now);
            any_reading |= reading;
            for pr in &kept.prs {
                // Its project may have been archived since the read.
                let Some(spots) = group.repos.get(&pr.repo.to_ascii_lowercase()) else {
                    continue;
                };
                let mut row = json!(pr);
                row["provider"] = json!(group.provider.id());
                row["projects"] = json!(spots);
                row["chat_id"] = json!(chat_of(&here.chats, pr, spots));
                rows.push((pr.updated_at.clone(), row));
            }
            let next = kept
                .not_before
                .map(|at| at.saturating_duration_since(now).as_secs());
            hosts.push(json!({
                "id": key,
                "provider": group.provider.id(),
                "name": group.provider.name(),
                "host": group.host,
                "profile": several.then_some(&group.profile.1),
                "projects": group.repos.len(),
                "left_out": group.left_out,
                "reading": reading,
                "read_at": kept.read_at,
                "next_read_in": next.unwrap_or(0),
                "error": kept.failure.as_ref().map(|failure| json!({
                    "code": failure.code, "message": failure.message,
                })),
                "unseen": kept.unseen,
                // It matters only when something is missing that its sign-in might show.
                "asleep": if kept.failure.is_some() || !kept.unseen.is_empty() {
                    kept.asleep.as_slice()
                } else {
                    &[]
                },
                "more": kept.more.iter()
                    .map(|(repo, total)| json!({"repo": repo, "total": total}))
                    .collect::<Vec<_>>(),
            }));
        }
        drop(all);
        let machines: Vec<Value> = {
            let all = lock(&self.machines);
            here.machines
                .iter()
                .filter_map(|(target, _)| {
                    let origins = all.get(&target.id)?;
                    let reading = origins.reading.is_some();
                    any_reading |= reading;
                    (reading || origins.error.is_some()).then(|| {
                        json!({
                            "name": crate::ssh::machine_name(target),
                            "reading": reading,
                            "error": origins.error,
                        })
                    })
                })
                .collect()
        };
        rows.sort_by(|a, b| b.0.cmp(&a.0));
        json!({
            "type": "pull_requests",
            "reading": any_reading,
            "pull_requests": rows.into_iter().map(|(_, row)| row).collect::<Vec<_>>(),
            "hosts": hosts,
            "machines": machines,
            "elsewhere": here.elsewhere.iter()
                .map(|(host, projects)| json!({"host": host, "projects": projects}))
                .collect::<Vec<_>>(),
            "without": here.without,
        })
    }
}

/// Takes the chats this phone may not see off the page, and says only that there is one.
pub(crate) fn hide_chats(reply: &mut Value, visible: impl Fn(&str) -> bool) {
    let rows = reply["pull_requests"].as_array_mut();
    for row in rows.into_iter().flatten() {
        if row["chat_id"].as_str().is_some_and(|chat| !visible(chat)) {
            row["chat_id"] = Value::Null;
            row["chat_hidden"] = json!(true);
        }
    }
}

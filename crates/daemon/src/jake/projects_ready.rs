//! The projects the person used last, copied to where Jake may work next. The computer that has
//! him writes the list to the account; that one and the next in line clone what they lack, through
//! `repo_prep`: into Noyce's own folder, without setup scripts, one at a time, and not on battery
//! or on a connection that costs extra. A folder of the person's is never changed.

use crate::remote::CommandOrigin;
use crate::repo_list::GitCred;
use crate::repo_prep::{self, Phase, PrepEnv, PrepHost, PrepSpec};
use crate::worktree_session::{self as worktrees, WorktreeRecord};
use chrono::{DateTime, Utc};
use futures_util::future::BoxFuture;
use noyce_core::Project;
use noyce_core::jake::{
    FREE_BYTES, MOST_BYTES, MOST_COPIES, SharedProject, copy_again_after, newest, repo_key,
};
use noyce_core::profiles::DEFAULT_PROFILE_ID;
use noyce_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex as StdMutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::sync::{Mutex, Notify};

/// The first look after Noyce started, and the time between two.
const FIRST: Duration = Duration::from_secs(60);
const LOOK: Duration = Duration::from_secs(5 * 60);
/// How often a copy gets what is new on its server.
const FETCH_HOURS: i64 = 1;
/// How often a running clone is measured, and every how many times the computer is asked again
/// whether it is plugged in.
const MEASURE: Duration = Duration::from_secs(3);
const ASK_AGAIN: u32 = 10;
/// A project that is too large is looked at again after this.
const LARGE_AGAIN: chrono::Duration = chrono::Duration::days(30);
/// Projects looked up in the local history.
const RECENT: usize = 20;

/// What this needs to know of Jake in the account.
pub(super) trait Shared: Send + Sync {
    /// Whether he has more than one computer. With one nothing here does anything.
    fn several(&self) -> bool;
    fn is_holder(&self) -> bool;
    /// Whether this computer takes him over when the one that has him is off.
    fn next_in_line(&self) -> bool;
    /// The item `projects`.
    fn read(&self) -> Option<Value>;
    /// Writes the item. Only the computer that has him may.
    fn write(&self, projects: Value) -> BoxFuture<'_, Result<(), String>>;
    /// Tells the computer that has him which projects are used here.
    fn tell(&self, projects: Value) -> BoxFuture<'_, Result<(), String>>;
}

/// The person's account.
struct Account {
    db: Arc<Mutex<Database>>,
}

impl Shared for Account {
    fn several(&self) -> bool {
        !super::hop::alone()
    }

    fn is_holder(&self) -> bool {
        super::hop::here()
    }

    fn next_in_line(&self) -> bool {
        super::house::next_in_line()
    }

    fn read(&self) -> Option<Value> {
        super::account::read("projects")
    }

    fn write(&self, projects: Value) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(super::account::write("projects", projects))
    }

    fn tell(&self, projects: Value) -> BoxFuture<'_, Result<(), String>> {
        let request = json!({"type": "jake", "op": "projects_used", "projects": projects});
        Box::pin(async move {
            // Passed on like anything else that is asked of him here.
            let reply = super::control::command(&self.db, &request, CommandOrigin::Local).await;
            match reply["message"].as_str() {
                Some(why) if reply["type"] == "error" => Err(why.to_owned()),
                _ => Ok(()),
            }
        })
    }
}

/// What the computer says about itself. `None` is what it does not say.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Around {
    pub(super) on_battery: Option<bool>,
    pub(super) metered: Option<bool>,
    pub(super) free: Option<u64>,
}

type Look = Arc<dyn Fn(&Path) -> Around + Send + Sync>;

impl Around {
    fn now(folder: &Path) -> Self {
        Self {
            on_battery: noyce_platform::power::power().on_battery,
            metered: noyce_platform::network::metered(),
            free: noyce_platform::disk_free_bytes(folder),
        }
    }

    /// Why nothing is copied now.
    fn waits(self) -> Option<&'static str> {
        if self.on_battery == Some(true) {
            Some("Waits until this computer is plugged in.")
        } else if self.metered == Some(true) {
            Some("Waits for a connection that is not metered.")
        } else if self.free.is_none_or(|it| it < FREE_BYTES) {
            Some("Waits for disk space: 10 GB have to stay free.")
        } else {
            None
        }
    }
}

/// A clone that Noyce made for him.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Copied {
    name: String,
    remote: String,
    folder: PathBuf,
    #[serde(default)]
    bytes: u64,
    fetched_at: DateTime<Utc>,
    /// Why it is still here, or not up to date.
    #[serde(default)]
    note: Option<String>,
}

/// A project that could not be copied.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Missing {
    name: String,
    remote: String,
    why: String,
    /// Trying again soon does not help.
    #[serde(default)]
    large: bool,
    fails: u32,
    again_at: DateTime<Utc>,
}

/// What is remembered on this computer, in a file of its own: it is about this disk.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    /// The person turned it off here.
    off: bool,
    copies: Vec<Copied>,
    missing: Vec<Missing>,
    /// What is cloned at the moment. Still there after a restart, its half clone is removed.
    begun: Option<String>,
}

/// What happens now, for the settings page and between the ones that work here.
#[derive(Default)]
pub(super) struct Board {
    doing: StdMutex<Option<String>>,
    waits: StdMutex<Option<String>>,
    /// The list that was told last to the computer that has him.
    told: StdMutex<Vec<SharedProject>>,
    /// One clone, fetch or removal at a time.
    one: Mutex<()>,
    writing: Mutex<()>,
    file: StdMutex<()>,
    wake: Notify,
    /// The project a task waits for, by its key.
    asked: StdMutex<Option<String>>,
}

static BOARD: LazyLock<Arc<Board>> = LazyLock::new(Arc::default);

fn open<T>(slot: &StdMutex<T>) -> MutexGuard<'_, T> {
    slot.lock().unwrap_or_else(PoisonError::into_inner)
}

fn set(slot: &StdMutex<Option<String>>, to: Option<String>) {
    let changed = {
        let mut slot = open(slot);
        let changed = *slot != to;
        *slot = to;
        changed
    };
    if changed {
        crate::changes::notify(&["jake"], Vec::new());
    }
}

#[derive(Clone)]
pub(super) struct Ready {
    pub(super) db: Arc<Mutex<Database>>,
    pub(super) shared: Arc<dyn Shared>,
    pub(super) env: PrepEnv,
    pub(super) file: PathBuf,
    pub(super) look: Look,
    pub(super) most_bytes: u64,
    pub(super) board: Arc<Board>,
}

/// Whether the list goes on after a project.
#[derive(PartialEq, Eq)]
enum Next {
    Go,
    Stop,
}

impl Ready {
    fn live(db: &Arc<Mutex<Database>>) -> Self {
        Self {
            db: db.clone(),
            shared: Arc::new(Account { db: db.clone() }),
            env: repo_prep::live_env(db),
            file: noyce_platform::noyce_home().join("jake-projects.json"),
            look: Arc::new(Around::now),
            most_bytes: MOST_BYTES,
            board: BOARD.clone(),
        }
    }

    fn kept(&self) -> Kept {
        let _one = open(&self.board.file);
        read(&self.file)
    }

    fn change<T>(&self, change: impl FnOnce(&mut Kept) -> T) -> T {
        let _one = open(&self.board.file);
        let mut kept = read(&self.file);
        let answer = change(&mut kept);
        let saved = serde_json::to_vec_pretty(&kept).map_err(|error| error.to_string());
        let saved = saved.and_then(|it| {
            noyce_platform::write_private_file(&self.file, &it).map_err(|error| error.to_string())
        });
        if let Err(error) = saved {
            tracing::warn!("the list of projects kept ready could not be saved: {error}");
        }
        answer
    }

    /// One look: the list, then what is missing here.
    pub(super) async fn pass(&self) {
        let _one = self.board.one.lock().await;
        self.sweep().await;
        if self.kept().off || !self.shared.several() {
            set(&self.board.waits, None);
            return;
        }
        let (used, here) = match self.known().await {
            Ok(known) => known,
            Err(error) => {
                tracing::debug!("the projects used last could not be read: {error}");
                return;
            }
        };
        let all = if self.shared.is_holder() {
            self.share(&used).await
        } else {
            self.tell(&used).await
        };
        let mut all = all;
        // What a task waits for comes before what may be needed.
        let asked = open(&self.board.asked).clone();
        if let Some(at) = all.iter().position(|it| Some(it.key()) == asked) {
            all[..=at].rotate_right(1);
        }
        let wanted = &all[..all.len().min(MOST_COPIES)];
        self.change(|kept| {
            kept.copies.retain(|it| it.folder.is_dir());
            let asked = |it: &Missing| wanted.iter().any(|one| one.key() == repo_key(&it.remote));
            kept.missing.retain(asked);
        });
        set(&self.board.waits, None);
        for project in wanted {
            let mine = self.shared.is_holder() || self.shared.next_in_line();
            if !mine || self.kept().off {
                break;
            }
            if self.ready(project, wanted, &here).await == Next::Stop {
                break;
            }
        }
        set(&self.board.doing, None);
    }

    /// Removes what a clone left that was cut off with Noyce.
    async fn sweep(&self) {
        if let Some(remote) = self.kept().begun {
            if let Ok(spec) = self.spec(&remote) {
                repo_prep::sweep(&self.env.local_root, &spec.folder).await;
            }
            self.change(|kept| kept.begun = None);
        }
    }

    /// The list as the account has it.
    fn list(&self) -> Vec<SharedProject> {
        self.projects(&self.shared.read().unwrap_or_default())
    }

    /// Reads a list. What is no address another computer can use is left out.
    fn projects(&self, list: &Value) -> Vec<SharedProject> {
        let one = |it: &Value| {
            let it: SharedProject = serde_json::from_value(it.clone()).ok()?;
            // Tests have their servers in a folder.
            if self.env.allow_local_urls && it.remote.starts_with("file://") {
                return Some(it);
            }
            SharedProject::new(&it.name, &it.remote, it.used_at)
        };
        let all = list.as_array().into_iter().flatten().filter_map(one);
        newest(&all.collect::<Vec<_>>(), &[], Utc::now())
    }

    /// Puts `more` on the list, on the computer that has him.
    async fn share(&self, more: &[SharedProject]) -> Vec<SharedProject> {
        let _one = self.board.writing.lock().await;
        let list = self.list();
        let mut all = newest(&list, more, Utc::now());
        let hidden = crate::automation::store(&self.db, |db| {
            let hidden = db.archived_projects()?;
            let mut all = db.list_projects()?;
            all.retain(|it| hidden.contains(&it.id));
            Ok(all.iter().flat_map(keys).collect::<HashSet<_>>())
        });
        let hidden = hidden.await.unwrap_or_default();
        all.retain(|it| !hidden.contains(&it.key()));
        if all != list
            && let Err(error) = self.shared.write(json!(all)).await
        {
            tracing::debug!("the list of projects was not written: {error}");
        }
        all
    }

    /// Tells the computer that has him what is new here. He is often not where the person works.
    async fn tell(&self, used: &[SharedProject]) -> Vec<SharedProject> {
        let list = self.list();
        let all = newest(&list, used, Utc::now());
        if all != list && *open(&self.board.told) != used {
            match self.shared.tell(json!(used)).await {
                Ok(()) => *open(&self.board.told) = used.to_vec(),
                Err(error) => tracing::debug!("the projects used here were not told: {error}"),
            }
        }
        list
    }

    /// The projects used on this computer that have a remote, newest first, and the keys of all
    /// that have a folder here.
    async fn known(&self) -> Result<(Vec<SharedProject>, HashSet<String>), String> {
        crate::automation::store(&self.db, |db| {
            let hidden = db.archived_projects()?;
            let all = crate::folders::projects(db)?;
            let recent = db.recent_projects(RECENT)?;
            let used = recent.into_iter().filter_map(|(id, at)| {
                let project = all.iter().find(|it| it.id == id)?;
                if hidden.contains(&id) {
                    return None;
                }
                SharedProject::new(&project.name, &address(project)?, at)
            });
            let used = used.collect();
            let here = all.iter().filter(|it| {
                Path::new(&it.repo_root).is_absolute() && crate::folders::is_there(&it.repo_root)
            });
            Ok((used, here.flat_map(keys).collect()))
        })
        .await
    }

    fn spec(&self, remote: &str) -> Result<PrepSpec, String> {
        let provider = match repo_key(remote).split('/').next() {
            Some("github.com") => Some("github"),
            Some("gitlab.com") => Some("gitlab"),
            Some("bitbucket.org") => Some("bitbucket"),
            _ => None,
        };
        let asked =
            json!({"clone_url": remote, "provider": provider, "agent": repo_prep::NO_AGENT});
        let local = self.env.allow_local_urls;
        repo_prep::spec_from_request(&asked, DEFAULT_PROFILE_ID, false, local)
    }

    /// Sees to it that the project `id`, which is only on another computer, is copied here for a
    /// task: what the person hears while it waits, or why it cannot be. `None` when no computer
    /// has it on the list.
    async fn want(&self, id: &str) -> Option<Result<String, String>> {
        let mut list = self.list().into_iter();
        let project = list.find(|it| of(it).id == id)?;
        let (name, key) = (&project.name, project.key());
        let kept = self.kept();
        if kept.off {
            return Some(Err(format!(
                "{name} is only on another computer, and I may not copy projects to this one. Turn that on in Settings > Jake, then say again."
            )));
        }
        let first = open(&self.board.asked).replace(key.clone()) != Some(key.clone());
        if !first && let Some(it) = kept.missing.iter().find(|it| repo_key(&it.remote) == key) {
            // Said again, it is tried again.
            *open(&self.board.asked) = None;
            return Some(Err(format!(
                "{name} is only on another computer, and I could not copy it here: {}",
                it.why
            )));
        }
        if first {
            self.change(|kept| kept.missing.retain(|it| repo_key(&it.remote) != key));
            self.board.wake.notify_one();
        }
        let waits = self.waits().await;
        let waits = waits.map_or_else(String::new, |why| format!(" {why}"));
        Some(Ok(format!(
            "{name} is only on another computer. I copy it here first, then I begin.{waits}"
        )))
    }

    /// Clones one project, or fetches what is new in its copy.
    async fn ready(
        &self,
        project: &SharedProject,
        wanted: &[SharedProject],
        here: &HashSet<String>,
    ) -> Next {
        let key = project.key();
        let kept = self.kept();
        let now = Utc::now();
        let copied = kept.copies.iter().find(|it| repo_key(&it.remote) == key);
        if let Some(copied) = copied {
            let since = now - copied.fetched_at;
            // A clock that was put back does not stop it.
            if (chrono::Duration::zero()..chrono::Duration::hours(FETCH_HOURS)).contains(&since) {
                return Next::Go;
            }
        } else {
            if here.contains(&key) {
                self.change(|kept| kept.missing.retain(|it| repo_key(&it.remote) != key));
                return Next::Go;
            }
            let missing = kept.missing.iter().find(|it| repo_key(&it.remote) == key);
            if missing.is_some_and(|it| it.again_at > now) {
                return Next::Go;
            }
        }
        if let Some(why) = self.waits().await {
            set(&self.board.waits, Some(why.to_owned()));
            return Next::Stop;
        }
        if copied.is_none() && !self.room(wanted).await {
            let why = format!("Noyce keeps {MOST_COPIES} copies here, and there is work in each.");
            self.miss(project, why, false);
            return Next::Go;
        }
        self.prepare(project, copied).await
    }

    async fn waits(&self) -> Option<&'static str> {
        let (look, root) = (self.look.clone(), self.env.local_root.clone());
        let around = tokio::task::spawn_blocking(move || look(&root));
        around.await.unwrap_or_default().waits()
    }

    async fn prepare(&self, project: &SharedProject, copied: Option<&Copied>) -> Next {
        let spec = match self.spec(&project.remote) {
            Ok(spec) => spec,
            Err(why) => {
                self.miss(project, why, false);
                return Next::Go;
            }
        };
        let host = Arc::new(Quiet {
            ready: self.clone(),
            ended: StdMutex::default(),
        });
        let mut env = self.env.clone();
        env.host = host.clone();
        if copied.is_none() {
            set(&self.board.doing, Some(project.name.clone()));
            self.change(|kept| kept.begun = Some(project.remote.clone()));
        }
        let done = repo_prep::quietly(&env, spec).await;
        self.change(|kept| kept.begun = None);
        set(&self.board.doing, None);
        let ended = *open(&host.ended);
        let failed = done.phase != Phase::Done;
        let why = done.error.unwrap_or_default();
        if failed {
            tracing::info!("a project could not be made ready: {why}");
        }
        // A clone whose fetch failed is there all the same.
        let made = done.clone_path.filter(|_| done.made).map(PathBuf::from);
        let folder = copied.map(|it| it.folder.clone()).or(made);
        if let Some(folder) = folder {
            let bytes = measure(folder.clone()).await;
            let note = (failed && !matches!(ended, Some(Ended::Off | Ended::Waits))).then_some(why);
            let copied = Copied {
                name: project.name.clone(),
                remote: project.remote.clone(),
                folder,
                bytes,
                fetched_at: Utc::now(),
                note,
            };
            let key = project.key();
            self.change(|kept| {
                kept.missing.retain(|it| repo_key(&it.remote) != key);
                match kept.copies.iter_mut().find(|it| it.folder == copied.folder) {
                    Some(old) => *old = copied,
                    None => kept.copies.push(copied),
                }
            });
            crate::changes::notify(&["jake"], Vec::new());
        } else if failed && ended.is_none_or(|it| it == Ended::Large) {
            self.miss(project, why, ended == Some(Ended::Large));
        }
        match ended {
            Some(Ended::Off | Ended::Waits) => Next::Stop,
            _ => Next::Go,
        }
    }

    fn miss(&self, project: &SharedProject, why: String, large: bool) {
        let key = project.key();
        self.change(|kept| {
            let before = kept.missing.iter().find(|it| repo_key(&it.remote) == key);
            let fails = before.map_or(0, |it| it.fails).saturating_add(1);
            kept.missing.retain(|it| repo_key(&it.remote) != key);
            let wait = if large {
                LARGE_AGAIN
            } else {
                copy_again_after(fails)
            };
            kept.missing.push(Missing {
                name: project.name.clone(),
                remote: project.remote.clone(),
                why,
                large,
                fails,
                again_at: Utc::now() + wait,
            });
        });
        crate::changes::notify(&["jake"], Vec::new());
    }

    /// Makes room for one more copy: one that is not among `wanted` goes, when nothing is in it.
    async fn room(&self, wanted: &[SharedProject]) -> bool {
        let copies = self.kept().copies;
        if copies.len() < MOST_COPIES {
            return true;
        }
        for old in &copies {
            let key = repo_key(&old.remote);
            if !wanted.iter().any(|it| it.key() == key) && self.remove(old).await.is_ok() {
                return true;
            }
        }
        false
    }

    /// Deletes one copy, unless something is in it that is nowhere else.
    async fn remove(&self, old: &Copied) -> Result<(), String> {
        let root = &self.env.local_root;
        let removed = match self.spec(&old.remote) {
            // The list is a file, and nothing outside Noyce's own folder is ever deleted for it.
            Ok(spec) if old.folder.starts_with(root) && plain(&old.folder) => {
                let keeps = keeps(&old.folder, &old.remote);
                repo_prep::remove_clone(root, &spec.folder, &old.folder, keeps).await
            }
            Ok(_) => Err("It is not where Noyce put it.".to_owned()),
            Err(why) => Err(why),
        };
        if removed.is_ok() {
            self.change(|kept| kept.copies.retain(|it| it.folder != old.folder));
        }
        removed
    }

    async fn command(&self, request: &Value) -> Result<Value, String> {
        match request["do"].as_str() {
            None => {}
            Some("on") => {
                self.change(|kept| {
                    kept.off = false;
                    kept.copies.iter_mut().for_each(|it| it.note = None);
                });
                self.board.wake.notify_one();
            }
            // What is cloned at the moment notices.
            Some("off") => self.change(|kept| kept.off = true),
            Some("remove") => {
                self.change(|kept| kept.off = true);
                let _one = self.board.one.lock().await;
                self.sweep().await;
                self.change(|kept| kept.missing.clear());
                for old in self.kept().copies {
                    let Err(why) = self.remove(&old).await else {
                        continue;
                    };
                    self.change(|kept| {
                        let mut all = kept.copies.iter_mut();
                        if let Some(same) = all.find(|it| it.folder == old.folder) {
                            same.note = Some(why);
                        }
                    });
                }
                crate::changes::notify(&["projects"], Vec::new());
            }
            Some("again") => {
                let key = repo_key(request["remote"].as_str().ok_or("Say which project.")?);
                self.change(|kept| {
                    let mut all = kept.missing.iter_mut();
                    if let Some(one) = all.find(|it| repo_key(&it.remote) == key) {
                        (one.fails, one.again_at) = (0, Utc::now());
                    }
                    let mut all = kept.copies.iter_mut();
                    if let Some(one) = all.find(|it| repo_key(&it.remote) == key) {
                        (one.note, one.fetched_at) = (None, DateTime::UNIX_EPOCH);
                    }
                });
                self.board.wake.notify_one();
            }
            Some(_) => return Err("Jake does not know that request.".to_owned()),
        }
        let name = crate::automation::store(&self.db, |db| Ok(super::spot::own_name(db))).await?;
        Ok(self.shown(&name))
    }

    /// What Settings > Jake shows of this computer.
    fn shown(&self, computer: &str) -> Value {
        let kept = self.kept();
        let copy = |it: &Copied| {
            let folder = noyce_platform::workspaces::display_path(&it.folder);
            json!({"name": it.name, "remote": it.remote, "folder": folder, "note": it.note})
        };
        let missing = |it: &Missing| json!({"name": it.name, "remote": it.remote, "why": it.why, "large": it.large});
        json!({
            "type": "jake_projects",
            "computer": computer,
            "several": self.shared.several(),
            "on": !kept.off,
            "here": self.shared.is_holder() || self.shared.next_in_line(),
            "bytes": kept.copies.iter().map(|it| it.bytes).sum::<u64>(),
            "copies": kept.copies.iter().map(copy).collect::<Vec<_>>(),
            "missing": kept.missing.iter().filter(|_| !kept.off).map(missing).collect::<Vec<_>>(),
            "doing": *open(&self.board.doing),
            "waits": *open(&self.board.waits),
        })
    }
}

/// A project of the list, as it is known here once it is copied.
fn of(project: &SharedProject) -> Project {
    let mut known = Project::from_origin(Some(&project.remote), "", None);
    known.name.clone_from(&project.name);
    known
}

/// Those of `list` that have no folder `here`.
fn only_there(list: &[SharedProject], here: &[Project]) -> Vec<Project> {
    let there = |it: &&Project| crate::folders::is_there(&it.repo_root);
    let here: HashSet<&str> = here.iter().filter(there).map(|it| it.id.as_str()).collect();
    let all = list.iter().map(of);
    all.filter(|it| !here.contains(it.id.as_str())).collect()
}

/// The projects that are only on another computer of the person's.
pub(super) fn elsewhere(here: &[Project]) -> Vec<Project> {
    let list = super::account::read("projects").unwrap_or_default();
    let one = |it: &Value| {
        let it: SharedProject = serde_json::from_value(it.clone()).ok()?;
        SharedProject::new(&it.name, &it.remote, it.used_at)
    };
    let list: Vec<_> = list
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(one)
        .collect();
    only_there(&list, here)
}

/// See [`Ready::want`].
pub(super) async fn want(db: &Arc<Mutex<Database>>, id: &str) -> Option<Result<String, String>> {
    Ready::live(db).want(id).await
}

fn read(file: &Path) -> Kept {
    let bytes = std::fs::read(file).ok();
    let kept = bytes.and_then(|it| serde_json::from_slice(&it).ok());
    kept.unwrap_or_default()
}

/// Where another computer finds the project. Its own folder knows best; one inside a WSL that
/// does not run or on a machine reached over SSH is not asked.
fn address(project: &Project) -> Option<String> {
    let folder = Path::new(&project.repo_root);
    // To look into a distro that does not run would start it.
    let asleep = noyce_core::wsl::distro_of(&project.repo_root).is_some_and(|distro| {
        let runs = noyce_platform::wsl::running_distros_recent();
        !runs.iter().any(|it| it.eq_ignore_ascii_case(distro))
    });
    if !asleep && folder.is_absolute() && folder.is_dir() {
        return noyce_platform::resolve_git_repo_and_remote(folder).1;
    }
    if folder.is_absolute() && !crate::folders::is_there(&project.repo_root) {
        // The person deleted it.
        return None;
    }
    // Only these do not mind that the key is in small letters.
    let host = project.address().split('/').next()?;
    ["github.com", "gitlab.com", "bitbucket.org"]
        .contains(&host)
        .then(|| format!("https://{}", project.address()))
}

/// What a project is called in the list. The folder can have another address by now than the one
/// it is known by here, so both count.
fn keys(project: &Project) -> impl Iterator<Item = String> + use<> {
    let both = [Some(project.address().to_owned()), address(project)];
    both.into_iter().flatten().map(|it| repo_key(&it))
}

/// A folder, no link to another place, and no way back up in its path.
fn plain(folder: &Path) -> bool {
    let up = folder.components().any(|it| it == Component::ParentDir);
    !up && std::fs::symlink_metadata(folder).map_or(true, |it| it.is_dir())
}

/// Why the clone in `folder` is not deleted. Anything Git does not answer counts.
async fn keeps(folder: &Path, remote: &str) -> Option<String> {
    let git = async |args: &[&str]| super::work::git(folder, args).await.ok();
    let why = async {
        if worktrees::used_now(folder) {
            return Some("An agent works in it.");
        }
        let origin = git(&["config", "--get", "remote.origin.url"]).await?;
        if !repo_prep::same_remote(&origin, remote) {
            return Some("It belongs to another repository now.");
        }
        // Also what Git ignores: keys and settings are often in there.
        let files = ["status", "--porcelain", "--ignored"];
        if !git(&files).await?.is_empty() {
            return Some("It has files or changes that are nowhere else.");
        }
        let trees = git(&["worktree", "list", "--porcelain"]).await?;
        let mut trees = trees.lines().filter_map(|it| it.strip_prefix("worktree "));
        if trees.any(|it| Path::new(it).is_dir() && !same_folder(Path::new(it), folder)) {
            return Some("Tasks or chats still work in branches of it.");
        }
        // Without the brackets Git looks below refs/stash, not at it.
        let work = ["rev-list", "-1", "HEAD", "--branches", "--glob=refs/noyce"];
        let work = [&work[..], &["--glob=refs/stas[h]", "--not", "--remotes"]].concat();
        if !git(&work).await?.is_empty() {
            return Some("It has commits that were not pushed.");
        }
        Some("")
    };
    match why.await {
        Some("") => None,
        Some(why) => Some(why.to_owned()),
        None => Some("Git could not say whether there is work in it.".to_owned()),
    }
}

fn same_folder(a: &Path, b: &Path) -> bool {
    a == b
        || a.canonicalize()
            .is_ok_and(|a| b.canonicalize().is_ok_and(|b| a == b))
}

/// The size of a folder. Links are not followed.
fn size(folder: &Path) -> u64 {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let one = |it: std::fs::DirEntry| match it.metadata() {
        Ok(about) if about.is_dir() => size(&it.path()),
        Ok(about) => about.len(),
        Err(_) => 0,
    };
    entries.map(one).sum()
}

async fn measure(folder: PathBuf) -> u64 {
    let size = tokio::task::spawn_blocking(move || size(&folder));
    size.await.unwrap_or_default()
}

/// Why a clone or fetch ended early.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ended {
    Off,
    Waits,
    Large,
}

/// Answers a preparation that nobody waits for.
struct Quiet {
    ready: Ready,
    ended: StdMutex<Option<Ended>>,
}

impl Quiet {
    fn to(&self) -> &dyn PrepHost {
        &*self.ready.env.host
    }

    fn end(&self, why: Ended, text: String) -> String {
        *open(&self.ended) = Some(why);
        text
    }

    async fn large(&self, folder: &Path) -> Option<String> {
        let most = self.ready.most_bytes;
        let large = measure(folder.to_path_buf()).await > most;
        large.then(|| {
            let text = "It is larger than 2 GB, so Noyce does not copy it. Clone it on that computer if Jake should work on it there.";
            self.end(Ended::Large, text.to_owned())
        })
    }
}

impl PrepHost for Quiet {
    fn credential<'a>(
        &'a self,
        spec: &'a PrepSpec,
    ) -> BoxFuture<'a, Result<Option<GitCred>, String>> {
        Box::pin(async move {
            if spec.provider.is_none() {
                // The one server of somebody's own that Noyce can be signed in to.
                let mut own = spec.clone();
                own.provider = Some("gitlab".to_owned());
                return Ok(self.to().credential(&own).await.unwrap_or_default());
            }
            match self.to().credential(spec).await {
                Ok(cred) => Ok(cred),
                Err(why) => {
                    let root = &self.ready.env.local_root;
                    let alone = repo_prep::opens_alone(root, &spec.clone_url).await;
                    if alone { Ok(None) } else { Err(why) }
                }
            }
        })
    }

    fn agent_ready<'a>(
        &'a self,
        spec: &'a PrepSpec,
        root: &'a Path,
    ) -> BoxFuture<'a, Result<String, String>> {
        self.to().agent_ready(spec, root)
    }

    fn launch<'a>(
        &'a self,
        spec: &'a PrepSpec,
        record: &'a WorktreeRecord,
    ) -> BoxFuture<'a, Result<Value, String>> {
        self.to().launch(spec, record)
    }

    fn cloned<'a>(&'a self, folder: &'a Path) -> BoxFuture<'a, ()> {
        self.to().cloned(folder)
    }

    /// Only when Git gets the rest without Noyce's sign-in: an agent that looks at an old version
    /// does not have that one.
    fn light<'a>(&'a self, spec: &'a PrepSpec) -> BoxFuture<'a, bool> {
        Box::pin(repo_prep::opens_alone(
            &self.ready.env.local_root,
            &spec.clone_url,
        ))
    }

    fn ends<'a>(&'a self, folder: &'a Path) -> BoxFuture<'a, String> {
        Box::pin(async move {
            for count in 1_u32.. {
                tokio::time::sleep(MEASURE).await;
                if self.ready.kept().off {
                    return self.end(Ended::Off, "Turned off.".to_owned());
                }
                if let Some(why) = self.large(folder).await {
                    return why;
                }
                if count.is_multiple_of(ASK_AGAIN)
                    && let Some(why) = self.ready.waits().await
                {
                    set(&self.ready.board.waits, Some(why.to_owned()));
                    return self.end(Ended::Waits, why.to_owned());
                }
            }
            std::future::pending().await
        })
    }

    fn refuses<'a>(&'a self, folder: &'a Path) -> BoxFuture<'a, Option<String>> {
        Box::pin(self.large(folder))
    }
}

/// Keeps projects ready for as long as Noyce runs.
pub(super) async fn serve(db: Arc<Mutex<Database>>) {
    let ready = Ready::live(&db);
    let mut wait = FIRST;
    loop {
        tokio::select! {
            () = tokio::time::sleep(wait) => {}
            () = ready.board.wake.notified() => {}
        }
        // One that joins him says soon what is used there.
        wait = if ready.shared.several() { LOOK } else { FIRST };
        ready.pass().await;
    }
}

/// Answers `projects` and `projects_set`, about the computer the person looks at.
pub(super) async fn command(db: &Arc<Mutex<Database>>, request: &Value) -> Result<Value, String> {
    Ready::live(db).command(request).await
}

/// Answers `projects_used`: another computer of the person says what is used there.
pub(super) async fn used_elsewhere(
    db: &Arc<Mutex<Database>>,
    request: &Value,
) -> Result<Value, String> {
    let ready = Ready::live(db);
    let used = ready.projects(&request["projects"]);
    ready.share(&used).await;
    ready.board.wake.notify_one();
    Ok(json!({"type": "jake"}))
}

#[cfg(test)]
#[path = "projects_ready_tests.rs"]
mod tests;

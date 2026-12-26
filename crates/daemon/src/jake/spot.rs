//! Where work goes when the person names a computer: a folder of the project on this computer,
//! inside WSL, or on one of their machines.

use super::across::Where;
use super::tools::project_anywhere;
use crate::automation::store;
use crate::ssh::SshTarget;
use noyce_core::Project;
use noyce_core::jake::JakeMachine;
use noyce_core::place::Place;
use noyce_store::Database;
use std::path::Path;
use std::sync::Arc;
use tokio::sync::Mutex;

/// What a person calls the computer Noyce runs on.
const HERE: [&str; 9] = [
    "windows", "mac", "macos", "linux", "laptop", "desktop", "pc", "computer", "here",
];

/// Words of [`HERE`] that with several computers can mean another one.
const OF_ONE: [&str; 5] = ["laptop", "desktop", "pc", "computer", "windows"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Spot {
    /// The folder the project was seen in last.
    Usual,
    /// A folder on this computer, also one inside WSL.
    Folder(String),
    /// A folder on a machine reached over SSH.
    Machine {
        id: String,
        name: String,
        folder: String,
    },
    /// Another computer of Jake's. Where the project is there, it knows itself.
    Peer(JakeMachine),
}

impl Spot {
    /// The other computer a step goes to.
    pub(super) fn machine(&self) -> Option<JakeMachine> {
        match self {
            Self::Usual | Self::Folder(_) => None,
            Self::Machine { id, name, .. } => Some(JakeMachine {
                id: id.clone(),
                name: name.clone(),
            }),
            Self::Peer(machine) => Some(machine.clone()),
        }
    }
}

/// The name of this computer: the one Jake's list has, also when it was renamed since.
pub(super) fn own_name(db: &Database) -> String {
    let me = super::hop::own_id();
    let known = db.jake_settings().unwrap_or_default().machines;
    let own = known.into_iter().find(|it| it.id == me);
    own.map_or_else(crate::bot_lease::machine_name, |it| it.name)
}

/// The computer of `spot` by its own name, which stays right when Jake moves. None for WSL,
/// which keeps the word they used.
pub(super) fn computer(db: &Database, spot: &Spot) -> Option<String> {
    match spot {
        Spot::Folder(it) if !matches!(Place::of_folder(it), Place::Wsl { .. }) => {
            Some(own_name(db))
        }
        spot => spot.machine().map(|it| it.name),
    }
}

/// Finds the project called `name`, and where it is on the computer called `place`.
pub(super) async fn spot(
    db: &Arc<Mutex<Database>>,
    name: Option<&str>,
    place: Option<&str>,
) -> Result<(Project, Spot), String> {
    let project = project_anywhere(&*db.lock().await, name)?;
    let Some(place) = place else {
        return Ok((project, Spot::Usual));
    };
    let spot = at(db, project.clone(), place).await?;
    Ok((project, spot))
}

/// Where `project` is on the computer called `place`.
pub(super) async fn at(
    db: &Arc<Mutex<Database>>,
    project: Project,
    place: &str,
) -> Result<Spot, String> {
    match super::across::which(db, place).await? {
        Where::Peer(machine) => return Ok(Spot::Peer(machine)),
        // "My laptop" is this computer only when it is one.
        Where::Unknown(why) if OF_ONE.iter().any(|it| place.to_lowercase().contains(it)) => {
            return Err(why);
        }
        Where::Here | Where::Unknown(_) => {}
    }
    let me = super::hop::own_id();
    let (folders, targets, mut peers) = store(db, |db| {
        let mut folders = db.known_workspace_folders()?;
        let sessions = crate::ssh_remote::load_sessions(db);
        let targets = crate::ssh::load_targets(db);
        for target in &targets {
            let of = sessions.iter().filter(|it| it.target_id == target.id);
            let seen = of.map(|it| {
                let repo = it.worktree.as_ref().map(|tree| &tree.repo);
                repo.unwrap_or(&it.folder).clone()
            });
            let seen = seen.chain([target.cwd.clone()]);
            folders.extend(seen.map(|it| crate::ssh_remote::workspace_label(target, &it)));
        }
        folders.extend(crate::ssh_remote::clone_folders(db));
        Ok((folders, targets, db.jake_settings()?.machines))
    })
    .await?;
    // By the name his list has, also when this computer was renamed since.
    let own = peers.iter().position(|it| it.id == me);
    let own = own.map(|at| peers.remove(at).name);
    let own = own.unwrap_or_else(crate::bot_lease::machine_name);
    let place = place.to_owned();
    tokio::task::spawn_blocking(move || {
        // Noyce for Linux can itself run inside WSL.
        let inside = std::env::var_os("WSL_DISTRO_NAME").is_some();
        choose(&project, &place, &folders, (&targets, &peers), &own, inside)
    })
    .await
    .map_err(|_| "Noyce could not look for that folder.")?
}

/// The folder of a project on an SSH machine.
pub(super) async fn folder_on(
    db: &Arc<Mutex<Database>>,
    project: &str,
    target: &SshTarget,
) -> Result<String, String> {
    let all = super::tools::projects(&*db.lock().await).map_err(|error| error.to_string())?;
    let project = all.into_iter().find(|it| it.id == project);
    let project = project.ok_or("The project of this task is no longer in Noyce.")?;
    let name = crate::ssh::machine_name(target);
    match at(db, project, &name).await? {
        Spot::Machine { id, folder, .. } if id == target.id => Ok(folder),
        _ => Err(format!(
            "More than one computer is called {name}. Rename one."
        )),
    }
}

fn choose(
    project: &Project,
    place: &str,
    folders: &[String],
    (targets, peers): (&[SshTarget], &[JakeMachine]),
    own: &str,
    inside_wsl: bool,
) -> Result<Spot, String> {
    let asked = place.trim().to_lowercase();
    let words: Vec<&str> = asked
        .split(|it: char| !it.is_alphanumeric())
        .filter(|it| !it.is_empty())
        .collect();
    let named = |it: &str| last(it).eq_ignore_ascii_case(&project.name);
    let missing = |place: &str| {
        format!(
            "Noyce knows no folder of {} {place}. The person opens a chat there once, then it does.",
            project.name
        )
    };
    let distro = |it: &str| match Place::of_folder(it) {
        Place::Wsl { distro } => Some(distro.to_lowercase()),
        _ => None,
    };
    let distros: Vec<String> = folders.iter().filter_map(|it| distro(it)).collect();
    let in_wsl = distros.iter().find(|it| asked.contains(it.as_str()));
    if !inside_wsl && words.contains(&"wsl") || in_wsl.is_some() {
        let is =
            |it: &&String| distro(it).is_some_and(|it| in_wsl.is_none_or(|asked| *asked == it));
        let found = same(project, folders.iter().filter(is), named);
        return found.map(Spot::Folder).ok_or_else(|| missing("in WSL"));
    }
    let own = own.to_lowercase();
    let calls = |it: &&JakeMachine| asked.contains(&it.name.to_lowercase());
    // The longest name: "Mac mini 2" is not "Mac mini".
    let peer = peers.iter().filter(calls).max_by_key(|it| it.name.len());
    if let Some(peer) = peer.filter(|it| asked != own && !it.name.is_empty()) {
        return Ok(Spot::Peer(peer.clone()));
    }
    let machine = targets.iter().find(|it| {
        let name = crate::ssh::machine_name(it).to_lowercase();
        asked == name || asked.contains(&name) || asked == it.host.to_lowercase()
    });
    if let Some(target) = machine {
        let name = crate::ssh::machine_name(target);
        let root = crate::ssh_remote::workspace_label(target, "/");
        let mut there = folders.iter().filter_map(|it| it.strip_prefix(&root));
        let folder = there.find(|it| named(it));
        let folder = folder.ok_or_else(|| missing(&format!("on {name}")))?;
        return Ok(Spot::Machine {
            id: target.id.clone(),
            folder: format!("/{folder}"),
            name,
        });
    }
    // With several computers, "my Mac" can be another one.
    let system = |it: &str| ["windows", "mac", "macos", "linux"].contains(&it);
    let other = !peers.is_empty() && words.iter().any(|it| system(it) && !is_this_system(it));
    if asked == own
        || inside_wsl && words.contains(&"wsl")
        || !other && words.iter().any(|it| HERE.contains(it))
    {
        let is = |it: &&String| distro(it).is_none() && !it.contains("://");
        let found = same(project, folders.iter().filter(is), named);
        return found
            .map(Spot::Folder)
            .ok_or_else(|| missing("on this computer outside WSL"));
    }
    let mut all = vec![own];
    all.extend(peers.iter().map(|it| it.name.clone()));
    all.extend(distros.iter().map(|it| format!("WSL ({it})")));
    all.extend(targets.iter().map(crate::ssh::machine_name));
    all.dedup();
    Err(format!(
        "There is no computer called {place}. There is: {}",
        all.join(", ")
    ))
}

fn is_this_system(word: &str) -> bool {
    match std::env::consts::OS {
        "macos" => word.starts_with("mac"),
        system => word == system,
    }
}

fn last(folder: &str) -> &str {
    let parts = folder.trim_end_matches(['/', '\\']);
    parts.rsplit(['/', '\\']).next().unwrap_or_default()
}

/// The first folder that is the project itself, else one with its name.
fn same<'a>(
    project: &Project,
    folders: impl Iterator<Item = &'a String>,
    named: impl Fn(&str) -> bool,
) -> Option<String> {
    // A chat's own copy belongs to the folder it was made from.
    let main = |it: &String| {
        let main = noyce_pty::mcp_servers::main_checkout(Path::new(it));
        main.map_or_else(|| it.clone(), |it| it.to_string_lossy().into_owned())
    };
    let there = folders.map(main).filter(|it| Path::new(it).is_dir());
    let there: Vec<String> = there.collect();
    let is =
        |it: &&String| **it == project.repo_root || super::memory::project_of(it) == project.id;
    let found = there.iter().find(is);
    found.or_else(|| there.iter().find(|it| named(it))).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_named_computer_is_a_folder_of_the_project_there() {
        let dir = tempfile::tempdir().unwrap();
        let here = dir.path().join("shop");
        std::fs::create_dir_all(&here).unwrap();
        let here = here.to_string_lossy().into_owned();
        let project = Project {
            id: "p".into(),
            canonical_key: "github.com/acme/shop".into(),
            repo_root: here.clone(),
            name: "shop".into(),
            git_branch: None,
        };
        let target: SshTarget = serde_json::from_value(serde_json::json!({
            "id": "vm", "name": "oracle-vm", "host": "10.0.0.7", "user": "me", "cwd": "/home/me"
        }))
        .unwrap();
        let folders = [
            here.clone(),
            crate::ssh_remote::workspace_label(&target, "/home/me"),
            crate::ssh_remote::workspace_label(&target, "/home/me/shop"),
        ];
        let at = |place: &str, inside| {
            choose(
                &project,
                place,
                &folders,
                (std::slice::from_ref(&target), &[]),
                "laptop",
                inside,
            )
        };
        for place in ["my laptop", "Windows", "this computer"] {
            assert_eq!(at(place, false), Ok(Spot::Folder(here.clone())), "{place}");
        }
        assert_eq!(at("laptop wsl", true), Ok(Spot::Folder(here.clone())));
        let why = at("laptop wsl", false).unwrap_err();
        assert!(why.contains("no folder of shop in WSL"), "{why}");
        let machine = Spot::Machine {
            id: "vm".into(),
            name: "oracle-vm".into(),
            folder: "/home/me/shop".into(),
        };
        assert_eq!(at("the oracle-vm", false), Ok(machine));
        let why = at("the fridge", false).unwrap_err();
        assert!(why.contains("oracle-vm"), "{why}");

        // His other computers with Noyce know their folders themselves.
        let peer = |id: &str, name: &str| JakeMachine {
            id: id.into(),
            name: name.into(),
        };
        let peers = [peer("1", "Mac mini"), peer("2", "Mac mini 2")];
        let at = |place: &str| {
            let targets = std::slice::from_ref(&target);
            choose(&project, place, &folders, (targets, &peers), "Desk", false)
        };
        assert_eq!(at("the Mac mini"), Ok(Spot::Peer(peers[0].clone())));
        assert_eq!(at("mac mini 2"), Ok(Spot::Peer(peers[1].clone())));
        assert_eq!(at("desk"), Ok(Spot::Folder(here.clone())));
        if !cfg!(target_os = "macos") {
            let why = at("my mac").unwrap_err();
            assert!(why.contains("Mac mini"), "never this one quietly: {why}");
        }
    }
}

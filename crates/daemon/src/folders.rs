//! New folders for new projects, and folders Noyce knows before a chat ran there.

use noyce_core::place::Place;
use noyce_store::Database;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use tokio::sync::Mutex;

/// Answers `folder_create`: `path` (whole, or from the home folder), `distro` for one inside WSL
/// and `git` to make it a repository. A folder that is there already is kept as it is.
pub(crate) async fn create(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let path = request["path"].as_str().unwrap_or_default();
    match made(db, path, request["distro"].as_str(), request["git"] == true).await {
        Ok((folder, new)) => json!({"type": "folder_create", "path": folder, "new": new}),
        Err(message) => json!({"type": "error", "message": message}),
    }
}

async fn made(
    db: &Arc<Mutex<Database>>,
    path: &str,
    distro: Option<&str>,
    git: bool,
) -> Result<(String, bool), String> {
    let folder = whole(path, distro, &noyce_platform::user_home_dir())?;
    let new = !folder.exists();
    let shown = noyce_platform::workspaces::display_path(&folder);
    let at = folder.clone();
    tokio::task::spawn_blocking(move || std::fs::create_dir_all(at))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("Noyce could not create {shown} ({e})."))?;
    if git && !folder.join(".git").exists() {
        crate::worktree_session::git(&folder, &["init"])
            .await
            .map_err(|e| e.to_string())?;
    }
    remember(db, &folder).await;
    Ok((shown, new))
}

/// The folder meant by `path`. The hidden folders in the home folder, where programs keep
/// settings and sign-ins, are no place for a project.
fn whole(path: &str, distro: Option<&str>, home: &Path) -> Result<PathBuf, String> {
    let path = path.trim();
    if path.is_empty() || path.len() > 1024 || path.chars().any(char::is_control) {
        return Err("Pass path: the folder, whole or from the home folder.".to_owned());
    }
    let folder = if let Some(distro) = distro {
        let (folder, place) = Place::of_picked(path, Some(distro));
        if place == Place::Local {
            return Err("Pass the whole path in WSL, starting with /.".to_owned());
        }
        PathBuf::from(folder)
    } else {
        home.join(path.strip_prefix("~/").unwrap_or(path))
    };
    if !folder.is_absolute() || folder.components().any(|it| it == Component::ParentDir) {
        return Err("Pass the whole path of the folder.".to_owned());
    }
    let first = folder
        .strip_prefix(home)
        .ok()
        .and_then(|it| it.iter().next());
    if first.is_some_and(|it| it.to_string_lossy().starts_with('.')) {
        return Err("That is a hidden folder for settings. Choose another one.".to_owned());
    }
    Ok(folder)
}

/// Folders listed as projects before a chat ran there: id, name and folder of each.
const KEY: &str = "folders.added";
/// Most of them kept; the oldest go first.
const MOST: usize = 100;
type Added = (String, String, String);

/// Lists `folder` among the projects.
pub(crate) async fn remember(db: &Arc<Mutex<Database>>, folder: &Path) {
    let folder = folder.to_string_lossy().into_owned();
    let at = folder.clone();
    let Ok(project) = tokio::task::spawn_blocking(move || project_at(&at)).await else {
        return;
    };
    if let Err(error) = add(&*db.lock().await, &project, &folder) {
        tracing::warn!(%error, "could not list a new folder as a project");
    }
    crate::changes::notify(&["projects"], Vec::new());
}

/// [`remember`] for a folder whose project is known.
pub(crate) fn add(
    db: &Database,
    project: &noyce_core::Project,
    folder: &str,
) -> Result<(), noyce_store::Error> {
    if !project.is_scratch() {
        db.remember_project(project)?;
    }
    let mut all = added(db);
    all.retain(|it| it.2 != folder);
    let name = folder.trim_end_matches(['/', '\\']);
    let name = name.rsplit(['/', '\\']).next().unwrap_or(folder);
    all.push((project.id.clone(), name.to_owned(), folder.to_owned()));
    let old = all.len().saturating_sub(MOST);
    db.conn_execute_pref(KEY, &json!(all[old..]).to_string())
}

fn added(db: &Database) -> Vec<Added> {
    let saved = db.conn_query_pref(KEY).ok().flatten();
    saved
        .and_then(|it| serde_json::from_str(&it).ok())
        .unwrap_or_default()
}

/// Those folders for the project list; one with usage of its own is in that list already.
pub(crate) fn rows(db: &Database) -> Vec<noyce_store::ProjectUsage> {
    let archived = db.archived_projects().unwrap_or_default();
    let there =
        |it: &Added| noyce_core::wsl::distro_of(&it.2).is_some() || Path::new(&it.2).is_dir();
    let row = |(id, name, repo_root): Added| noyce_store::ProjectUsage {
        priced_turns: 0,
        unpriced_turns: 0,
        archived: archived.contains(&id),
        id,
        name,
        total_tokens: 0,
        cost_usd: 0.0,
        cost_basis: noyce_core::TrustLevel::Unknown,
        sessions: 0,
        place: Some(Place::of_folder(&repo_root)),
        repo_root,
        last_active: None,
        agents: Vec::new(),
    };
    added(db).into_iter().filter(there).map(row).collect()
}

/// Whether a folder is still there. One in a distro that does not run counts as there: to look
/// would start it.
pub(crate) fn is_there(folder: &str) -> bool {
    match noyce_core::wsl::distro_of(folder) {
        Some(distro) => {
            let runs = noyce_platform::wsl::running_distros_recent();
            !runs.iter().any(|it| it.eq_ignore_ascii_case(distro)) || Path::new(folder).is_dir()
        }
        None => !Path::new(folder).is_absolute() || Path::new(folder).is_dir(),
    }
}

/// The projects, each with a folder that is there when Noyce knows one. A project is where an
/// agent worked last, which can be a copy that was deleted since.
pub(crate) fn projects(db: &Database) -> Result<Vec<noyce_core::Project>, noyce_store::Error> {
    let mut all = db.list_projects()?;
    let gone = |it: &&mut noyce_core::Project| {
        !it.is_unassigned() && !it.is_scratch() && !is_there(&it.repo_root)
    };
    if all.iter_mut().any(|it| gone(&it)) {
        let mut others = HashMap::new();
        let listed = added(db).into_iter().map(|it| it.2);
        for folder in db.known_workspace_folders()?.into_iter().chain(listed) {
            if Path::new(&folder).is_absolute() && is_there(&folder) {
                let found = project_at(&folder);
                let main = noyce_pty::mcp_servers::main_checkout(Path::new(&found.repo_root));
                let main = main.map_or(found.repo_root, |it| it.to_string_lossy().into_owned());
                others.entry(found.id).or_insert(main);
            }
        }
        for it in all.iter_mut().filter(gone) {
            if let Some(folder) = others.get(&it.id) {
                it.repo_root.clone_from(folder);
            }
        }
    }
    Ok(all)
}

/// The project a folder is, seen or not.
pub(crate) fn project_at(folder: &str) -> noyce_core::Project {
    let seen = noyce_core::Project::from_origin(None, folder, None);
    noyce_ingest::resolve_project(&seen)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_never_made_among_settings() {
        let home = std::env::temp_dir().join("person");
        let at = |path: &str| whole(path, None, &home);
        assert_eq!(at("code/shop"), Ok(home.join("code/shop")));
        assert_eq!(at("~/shop"), Ok(home.join("shop")));
        let inside = home.join("shop");
        assert_eq!(at(&inside.to_string_lossy()), Ok(inside));
        for path in ["", ".ssh/x", "~/.claude", "../other", "a/../../b", "a\nb"] {
            assert!(at(path).is_err(), "{path}");
        }
        assert!(whole("shop", Some("Ubuntu"), &home).is_err());
    }

    #[tokio::test]
    async fn a_new_folder_is_a_project_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let db = Arc::new(Mutex::new(Database::open_in_memory().unwrap()));
        let path = dir.path().join("code").join("shop");
        let request = json!({"type": "folder_create", "path": path, "git": true});
        let reply = crate::remote::dispatch(&db, request.clone()).await;
        assert_eq!(reply["new"], true, "{reply}");
        assert!(path.join(".git").exists());
        let known = crate::remote::dispatch(&db, json!({"type": "projects"})).await;
        assert_eq!(known["projects"][0]["name"], "shop", "{known}");
        assert_eq!(known["projects"][0]["repo_root"], json!(path));
        std::fs::write(path.join("a.txt"), "kept").unwrap();
        assert_eq!(crate::remote::dispatch(&db, request).await["new"], false);
        assert!(path.join("a.txt").exists());
    }

    /// Agents work in copies of a project that are deleted afterwards.
    #[test]
    fn a_project_whose_last_folder_is_gone_is_where_it_still_is() {
        // Everything in the temp folder of the system is one project, so not there.
        let beside = std::env::current_exe().unwrap();
        let dir = tempfile::Builder::new()
            .prefix("noyce-projects")
            .tempdir_in(beside.parent().unwrap())
            .unwrap();
        let (main, copy) = (dir.path().join("shop"), dir.path().join("shop-fix"));
        for folder in [&main, &copy] {
            std::fs::create_dir_all(folder.join(".git")).unwrap();
            let origin = "[remote \"origin\"]\n\turl = https://github.com/acme/shop.git\n";
            std::fs::write(folder.join(".git/config"), origin).unwrap();
        }
        let mut db = Database::open_in_memory().unwrap();
        let at = |folder: &Path| folder.to_string_lossy().into_owned();
        db.save_conversation_launch("a", "codex", &at(&main), None)
            .unwrap();
        let mut project = project_at(&at(&copy));
        project.repo_root = at(&copy);
        let log = noyce_store::SourceCheckpoint {
            file_path: "shop".into(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: String::new(),
            last_ingested_at: chrono::Utc::now(),
        };
        db.commit_batch(&[project], &[], &[], &[], &[], &log)
            .unwrap();
        let now = |db: &Database| {
            let folder = projects(db).unwrap()[0].repo_root.clone();
            PathBuf::from(folder).file_name().unwrap().to_owned()
        };
        assert_eq!(now(&db), "shop-fix");
        std::fs::remove_dir_all(&copy).unwrap();
        assert_eq!(now(&db), "shop");
        // With no other folder it says where it was.
        std::fs::remove_dir_all(&main).unwrap();
        assert_eq!(now(&db), "shop-fix");
        // Cloned again, and no chat ran there yet.
        let new = dir.path().join("shop-new");
        std::fs::create_dir_all(new.join(".git")).unwrap();
        let origin = "[remote \"origin\"]\n\turl = https://github.com/acme/shop.git\n";
        std::fs::write(new.join(".git/config"), origin).unwrap();
        add(&db, &project_at(&at(&new)), &at(&new)).unwrap();
        assert_eq!(now(&db), "shop-new");
    }
}

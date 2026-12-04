//! Keeps Noyce's own `.noyce/` folder out of a project's Git status. Whenever Noyce
//! writes under `<workspace>/.noyce/`, the repository's local `.git/info/exclude` (never
//! committed) gets a `.noyce/` line if it has none.

use std::io::Write;
use std::path::{Path, PathBuf};

const LINE: &str = ".noyce/";
const NOTE: &str = "# Noyce's local files (added by Noyce; never part of the project)";

/// The Git folder holding `info/exclude` for the repository containing `workspace`: the common
/// folder for a linked worktree. `None` outside a Git repository.
fn exclude_file(workspace: &Path) -> Option<PathBuf> {
    let mut dir = Some(workspace);
    while let Some(current) = dir {
        let dot_git = current.join(".git");
        let meta = std::fs::symlink_metadata(&dot_git).ok();
        if meta.as_ref().is_some_and(std::fs::Metadata::is_dir) {
            return Some(dot_git.join("info").join("exclude"));
        }
        if meta.as_ref().is_some_and(std::fs::Metadata::is_file) {
            let text = std::fs::read_to_string(&dot_git).ok()?;
            let git_dir = text.lines().find_map(|line| line.strip_prefix("gitdir:"))?;
            let git_dir = current.join(git_dir.trim());
            let common = std::fs::read_to_string(git_dir.join("commondir"))
                .ok()
                .map_or_else(|| git_dir.clone(), |rel| git_dir.join(rel.trim()));
            return Some(common.join("info").join("exclude"));
        }
        dir = current.parent();
    }
    None
}

/// Whether `existing` exclude text already ignores the top-level folder `name`.
fn is_excluded(existing: &str, name: &str) -> bool {
    existing.lines().map(str::trim).any(|line| {
        let line = line.strip_prefix('/').unwrap_or(line);
        line.strip_suffix('/').unwrap_or(line) == name
    })
}

/// Whether the project's Git already ignores Noyce's folder under either name
/// (`.noyce/`, or Gnomcode's `.gnomcode/`).
#[cfg(test)]
pub(crate) fn excludes_either_name(existing: &str) -> (bool, bool) {
    (
        is_excluded(existing, crate::project_dir::DIR),
        is_excluded(existing, crate::project_dir::LEGACY_DIR),
    )
}

/// Adds `.noyce/` to the local exclude file of the repository containing `workspace`, once.
/// Returns `Ok(true)` when the line was added, `Ok(false)` when it was already there or the
/// workspace is not in a Git repository.
///
/// # Errors
/// Returns the I/O error when the exclude file cannot be read or written.
pub(crate) fn ensure_noyce_excluded(workspace: &Path) -> std::io::Result<bool> {
    let Some(path) = exclude_file(workspace) else {
        return Ok(false);
    };
    let existing = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(err) => return Err(err),
    };
    if is_excluded(&existing, crate::project_dir::DIR) {
        return Ok(false);
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)?;
    let lead = if existing.is_empty() || existing.ends_with('\n') {
        ""
    } else {
        "\n"
    };
    write!(file, "{lead}{NOTE}\n{LINE}\n")?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_both_folder_names() {
        assert_eq!(excludes_either_name("/.gnomcode\n"), (false, true));
        assert_eq!(excludes_either_name(".noyce/\n.gnomcode/\n"), (true, true));
        assert_eq!(excludes_either_name("noyce\n"), (false, false));
    }

    #[test]
    fn adds_new_name_when_only_old_name_is_excluded() {
        let repo = tempfile::tempdir().unwrap();
        let info = repo.path().join(".git").join("info");
        std::fs::create_dir_all(&info).unwrap();
        std::fs::write(info.join("exclude"), ".gnomcode/\n").unwrap();
        assert!(ensure_noyce_excluded(repo.path()).unwrap());
        let text = std::fs::read_to_string(info.join("exclude")).unwrap();
        assert!(text.starts_with(".gnomcode/\n"));
        assert!(text.ends_with(".noyce/\n"));
    }

    #[test]
    fn appends_once_and_keeps_existing_lines() {
        let repo = tempfile::tempdir().unwrap();
        let info = repo.path().join(".git").join("info");
        std::fs::create_dir_all(&info).unwrap();
        std::fs::write(info.join("exclude"), "# git ls-files --others\n*.log").unwrap();
        assert!(ensure_noyce_excluded(repo.path()).unwrap());
        assert!(!ensure_noyce_excluded(repo.path()).unwrap());
        let text = std::fs::read_to_string(info.join("exclude")).unwrap();
        assert!(text.starts_with("# git ls-files --others\n*.log\n"));
        assert_eq!(text.lines().filter(|line| *line == LINE).count(), 1);
    }

    #[test]
    fn creates_info_exclude_and_finds_the_repo_from_a_subfolder() {
        let repo = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(repo.path().join(".git")).unwrap();
        let sub = repo.path().join("packages").join("app");
        std::fs::create_dir_all(&sub).unwrap();
        assert!(ensure_noyce_excluded(&sub).unwrap());
        let text = std::fs::read_to_string(repo.path().join(".git/info/exclude")).unwrap();
        assert!(text.lines().any(|line| line == LINE));
    }

    #[test]
    fn respects_an_existing_entry_and_ignores_plain_folders() {
        let repo = tempfile::tempdir().unwrap();
        let info = repo.path().join(".git").join("info");
        std::fs::create_dir_all(&info).unwrap();
        std::fs::write(info.join("exclude"), "/.noyce\n").unwrap();
        assert!(!ensure_noyce_excluded(repo.path()).unwrap());
        assert_eq!(
            std::fs::read_to_string(info.join("exclude")).unwrap(),
            "/.noyce\n"
        );
        let plain = tempfile::tempdir().unwrap();
        assert!(!ensure_noyce_excluded(plain.path()).unwrap());
        assert!(!plain.path().join(".git").exists());
    }

    #[test]
    fn a_linked_worktree_uses_the_common_git_folder() {
        let main = tempfile::tempdir().unwrap();
        let wt_git = main.path().join(".git").join("worktrees").join("wt");
        std::fs::create_dir_all(&wt_git).unwrap();
        std::fs::write(wt_git.join("commondir"), "../..\n").unwrap();
        let wt = tempfile::tempdir().unwrap();
        std::fs::write(
            wt.path().join(".git"),
            format!("gitdir: {}\n", wt_git.display()),
        )
        .unwrap();
        assert!(ensure_noyce_excluded(wt.path()).unwrap());
        let text =
            std::fs::read_to_string(main.path().join(".git").join("info").join("exclude")).unwrap();
        assert!(text.lines().any(|line| line == LINE));
    }
}

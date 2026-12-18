//! Noyce's per-project folder: `<project>/.noyce/`, formerly Gnomcode's `.gnomcode/`.
//!
//! New files are written under `.noyce/`. Reads fall back to `.gnomcode/` for anything not
//! there yet. [`migrate`] renames an old `.gnomcode/` folder once, but only when the new folder
//! does not exist and Git tracks nothing inside the old one (moving tracked files would change
//! the user's working tree). If the move is skipped or fails, the old folder stays readable,
//! so nothing is lost.

use std::path::{Path, PathBuf};

/// Per-project folder name.
pub(crate) const DIR: &str = ".noyce";
/// Per-project folder name used by Gnomcode 1.x.
pub(crate) const LEGACY_DIR: &str = ".gnomcode";

/// `<workspace>/.noyce/<relative>` when it exists, else the `.gnomcode` copy when that
/// exists, else the `.noyce` path.
pub(crate) fn read_path(workspace: &Path, relative: &str) -> PathBuf {
    let current = workspace.join(DIR).join(relative);
    if current.exists() {
        return current;
    }
    let legacy = workspace.join(LEGACY_DIR).join(relative);
    if legacy.exists() { legacy } else { current }
}

/// Whether Git tracks any file under `<workspace>/.gnomcode`. Unknown counts as tracked so a
/// broken Git never leads to moving files the user may have committed.
fn legacy_is_tracked(workspace: &Path) -> bool {
    // The workspace may be a subfolder of the repository, or a linked worktree (`.git` file).
    if !workspace.ancestors().any(|dir| dir.join(".git").exists()) {
        return false;
    }
    let mut command = std::process::Command::new("git");
    command
        .args(noyce_platform::executables::GIT_NO_BACKGROUND)
        .arg("-C")
        .arg(workspace)
        .args(["ls-files", "-z", "--", LEGACY_DIR])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(0x0800_0000);
    }
    command
        .output()
        .map_or(true, |out| !out.status.success() || !out.stdout.is_empty())
}

/// Renames `<workspace>/.gnomcode` to `.noyce` when that is safe, and keeps the renamed folder
/// out of Git status the way the old one was. Returns whether it moved.
pub(crate) fn migrate(workspace: &Path) -> bool {
    let from = workspace.join(LEGACY_DIR);
    let to = workspace.join(DIR);
    if to.exists() || !from.is_dir() || legacy_is_tracked(workspace) {
        return false;
    }
    match std::fs::rename(&from, &to) {
        Ok(()) => {
            if let Err(error) = crate::git_exclude::ensure_noyce_excluded(workspace) {
                tracing::warn!(%error, "moved .gnomcode to .noyce but could not add .noyce/ to .git/info/exclude");
            }
            true
        }
        Err(error) => {
            tracing::warn!(%error, "could not rename the project's .gnomcode folder to .noyce; its files stay readable where they are");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_fall_back_to_legacy_folder() {
        let repo = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(repo.path().join(".gnomcode")).unwrap();
        std::fs::write(repo.path().join(".gnomcode/worktree.yaml"), "x").unwrap();
        assert_eq!(
            read_path(repo.path(), "worktree.yaml"),
            repo.path().join(".gnomcode/worktree.yaml")
        );
        std::fs::create_dir_all(repo.path().join(".noyce")).unwrap();
        std::fs::write(repo.path().join(".noyce/worktree.yaml"), "y").unwrap();
        assert_eq!(
            read_path(repo.path(), "worktree.yaml"),
            repo.path().join(".noyce/worktree.yaml")
        );
        assert_eq!(
            read_path(repo.path(), "missing.md"),
            repo.path().join(".noyce/missing.md")
        );
    }

    #[test]
    fn migrates_untracked_legacy_folder_once() {
        let repo = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(repo.path().join(".gnomcode")).unwrap();
        std::fs::write(repo.path().join(".gnomcode/HANDOFF.md"), "h").unwrap();
        assert!(migrate(repo.path()));
        assert!(!repo.path().join(".gnomcode").exists());
        assert!(repo.path().join(".noyce/HANDOFF.md").exists());
        assert!(!migrate(repo.path()));
    }

    #[test]
    fn leaves_both_folders_alone_when_new_exists() {
        let repo = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(repo.path().join(".gnomcode")).unwrap();
        std::fs::create_dir_all(repo.path().join(".noyce")).unwrap();
        assert!(!migrate(repo.path()));
        assert!(repo.path().join(".gnomcode").exists());
    }

    #[test]
    fn never_moves_folder_git_tracks() {
        let repo = tempfile::tempdir().unwrap();
        let git = |args: &[&str]| {
            std::process::Command::new("git")
                .arg("-C")
                .arg(repo.path())
                .args(args)
                .output()
                .unwrap()
        };
        git(&["init", "-q"]);
        std::fs::create_dir_all(repo.path().join(".gnomcode")).unwrap();
        std::fs::write(repo.path().join(".gnomcode/worktree.yaml"), "setup: []\n").unwrap();
        git(&["add", "-f", ".gnomcode/worktree.yaml"]);
        assert!(!migrate(repo.path()));
        assert!(repo.path().join(".gnomcode/worktree.yaml").exists());
        assert_eq!(
            read_path(repo.path(), "worktree.yaml"),
            repo.path().join(".gnomcode/worktree.yaml")
        );
    }

    #[test]
    fn moved_folder_is_excluded_and_tracked_check_works_from_a_subfolder() {
        let repo = tempfile::tempdir().unwrap();
        let git = |args: &[&str]| {
            std::process::Command::new("git")
                .arg("-C")
                .arg(repo.path())
                .args(args)
                .output()
                .unwrap()
        };
        git(&["init", "-q"]);
        let sub = repo.path().join("app");
        std::fs::create_dir_all(sub.join(".gnomcode")).unwrap();
        std::fs::write(sub.join(".gnomcode/worktree.yaml"), "setup: []\n").unwrap();
        git(&["add", "-f", "app/.gnomcode/worktree.yaml"]);
        assert!(!migrate(&sub), "tracked under a subfolder workspace");

        std::fs::create_dir_all(repo.path().join(".gnomcode")).unwrap();
        std::fs::write(repo.path().join(".gnomcode/HANDOFF.md"), "h").unwrap();
        assert!(migrate(repo.path()));
        let exclude = std::fs::read_to_string(repo.path().join(".git/info/exclude")).unwrap();
        assert!(exclude.lines().any(|line| line == ".noyce/"), "{exclude}");
    }
}

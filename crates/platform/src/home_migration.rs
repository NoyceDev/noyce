//! Moves the pre-rename `~/.gnomcode` data folder to `~/.noyce`.
//!
//! Rules: never lose data. When only the old folder exists it is renamed in place (same parent,
//! so this is atomic). If the rename cannot work because the folder is a link to another volume,
//! the contents are copied and a note is left in the old folder. If both folders exist the new
//! one wins and the old one is left alone. On any failure the old folder stays in use.
//!
//! Worktrees never move. Git (`.git/worktrees/*/gitdir` in the user's repositories), Noyce's
//! worktree records and the agents' own session lists all hold their absolute paths, so
//! `~/.gnomcode/worktrees` stays where it is and remains the worktree root ([`worktrees_root_in`]).
//! The move is two renames: the whole folder, then `worktrees` straight back. A marker that travels
//! with the folder lets the next start finish the second rename if the process stopped in between.
//!
//! While a Gnomcode 1.x daemon still holds `daemon.lock` in the old folder the move waits: on Linux
//! and macOS the rename would succeed underneath it, and it would keep writing to the old path.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Data folder name used since the Noyce rename.
pub const DIR_NAME: &str = ".noyce";
/// Data folder name used by Gnomcode 1.x.
pub const LEGACY_DIR_NAME: &str = ".gnomcode";
/// Data folder name used before Gnomcode.
const SPAWNT_DIR_NAME: &str = ".spawnt";
/// Note left in the old folder when its contents had to be copied instead of moved.
pub const MOVED_NOTE: &str = "MOVED-TO-NOYCE.txt";
/// Folder of managed worktrees inside a data folder.
pub const WORKTREES: &str = "worktrees";
/// Marker inside the data folder while `worktrees` still has to return to the old folder.
const WORKTREES_PENDING: &str = ".worktrees-return-to-gnomcode";

/// What [`migrate_home_in`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HomeMigration {
    /// Nothing to move: no old folder, or the new folder already exists.
    NotNeeded,
    /// A Gnomcode 1.x daemon is still running from the old folder; the move waits for a later start.
    Deferred {
        /// Old folder, still in use.
        from: PathBuf,
    },
    /// The old folder was renamed to the new one.
    Moved {
        /// Old folder.
        from: PathBuf,
        /// New folder.
        to: PathBuf,
    },
    /// The old folder was copied to the new one (rename crossed volumes); the old one is kept.
    Copied {
        /// Old folder, now holding [`MOVED_NOTE`].
        from: PathBuf,
        /// New folder.
        to: PathBuf,
    },
}

/// The old data folder could not be moved; Noyce keeps using it.
#[derive(Debug, thiserror::Error)]
#[error(
    "Noyce could not move its data from {from} to {to} ({source}). Nothing was lost: Noyce keeps using {from} for now. To finish the move, close every Noyce or Gnomcode window, tray icon and terminal session, then start Noyce again. You can also rename the folder to {to} yourself while Noyce is closed."
)]
pub struct HomeMigrationError {
    /// Old folder that stays in use.
    pub from: PathBuf,
    /// New folder that could not be created.
    pub to: PathBuf,
    /// Underlying I/O error.
    #[source]
    pub source: io::Error,
}

/// Default data folder inside `home`: the new folder when present, otherwise an existing
/// legacy folder (so a failed or pending move never hides data), otherwise the new folder.
#[must_use]
pub fn default_home_in(home: &Path) -> PathBuf {
    let current = home.join(DIR_NAME);
    if current.is_dir() {
        return current;
    }
    [SPAWNT_DIR_NAME, LEGACY_DIR_NAME]
        .iter()
        .map(|name| home.join(name))
        .find(|dir| dir.is_dir())
        .unwrap_or(current)
}

/// Root of managed worktrees for `home`: `~/.gnomcode/worktrees` when it exists (worktrees made
/// before the rename never move), otherwise `worktrees` in the data folder.
#[must_use]
pub fn worktrees_root_in(home: &Path) -> PathBuf {
    let legacy = home.join(LEGACY_DIR_NAME).join(WORKTREES);
    if legacy.is_dir() {
        return legacy;
    }
    default_home_in(home).join(WORKTREES)
}

/// Moves `home/.gnomcode` to `home/.noyce` when only the old folder exists.
///
/// # Errors
/// Returns [`HomeMigrationError`] when neither rename nor copy succeeded; the old folder is
/// then untouched and remains the data folder.
pub fn migrate_home_in(home: &Path) -> Result<HomeMigration, HomeMigrationError> {
    migrate_with(home, |from, to| fs::rename(from, to), old_daemon_running)
}

/// Whether a Gnomcode 1.x daemon holds the lock in `legacy`. The probe lock is released at once:
/// Windows cannot rename a folder while a handle inside it is open.
fn old_daemon_running(legacy: &Path) -> bool {
    let lock = legacy.join("daemon.lock");
    lock.is_file() && crate::open_exclusive_lock(&lock).is_err()
}

/// Second half of the move: puts `to/worktrees` back at `from/worktrees` and drops the marker.
fn return_worktrees(
    from: &Path,
    to: &Path,
    rename: &impl Fn(&Path, &Path) -> io::Result<()>,
) -> io::Result<()> {
    if to.join(WORKTREES).is_dir() && !from.join(WORKTREES).exists() {
        fs::create_dir_all(from)?;
        rename(&to.join(WORKTREES), &from.join(WORKTREES))?;
        let note = format!(
            "Gnomcode is now Noyce, and its data moved to {}.\nWorktrees made before the rename stay in this folder's worktrees/ so git and your agents keep finding them. Do not delete this folder while you use those worktrees.\n",
            to.display()
        );
        let _ = fs::write(from.join(MOVED_NOTE), note);
    }
    match fs::remove_file(to.join(WORKTREES_PENDING)) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

fn migrate_with(
    home: &Path,
    rename: impl Fn(&Path, &Path) -> io::Result<()>,
    old_daemon_running: impl Fn(&Path) -> bool,
) -> Result<HomeMigration, HomeMigrationError> {
    let from = home.join(LEGACY_DIR_NAME);
    let to = home.join(DIR_NAME);
    let fail = |source| HomeMigrationError {
        from: from.clone(),
        to: to.clone(),
        source,
    };
    // Finish a move that stopped between its two renames.
    if to.join(WORKTREES_PENDING).exists() {
        return_worktrees(&from, &to, &rename).map_err(fail)?;
        return Ok(HomeMigration::Moved { from, to });
    }
    if to.exists() || !from.is_dir() {
        return Ok(HomeMigration::NotNeeded);
    }
    if old_daemon_running(&from) {
        return Ok(HomeMigration::Deferred { from });
    }
    let has_worktrees = from.join(WORKTREES).is_dir();
    if has_worktrees {
        fs::write(from.join(WORKTREES_PENDING), "").map_err(fail)?;
    }
    match rename(&from, &to) {
        Ok(()) => {
            if let Err(error) = return_worktrees(&from, &to, &rename) {
                // Never leave a half-moved folder: put everything back where it was.
                let _ = fs::remove_dir(&from);
                if rename(&to, &from).is_ok() {
                    let _ = fs::remove_file(from.join(WORKTREES_PENDING));
                }
                return Err(fail(error));
            }
            Ok(HomeMigration::Moved { from, to })
        }
        Err(error) if error.kind() == io::ErrorKind::CrossesDevices => {
            let _ = fs::remove_file(from.join(WORKTREES_PENDING));
            let partial = home.join(".noyce.partial");
            // Worktrees stay in the old folder, which is kept, so they are not copied.
            let copied =
                copy_dir(&from, &partial, Some(WORKTREES)).and_then(|()| rename(&partial, &to));
            if let Err(error) = copied {
                let _ = fs::remove_dir_all(&partial);
                return Err(fail(error));
            }
            let note = format!(
                "Gnomcode is now Noyce. Your data was copied to {}.\nWorktrees made before the rename stay in this folder's worktrees/; keep this folder while you use them. Everything else here is no longer used.\n",
                to.display()
            );
            let _ = fs::write(from.join(MOVED_NOTE), note);
            Ok(HomeMigration::Copied { from, to })
        }
        Err(error) => {
            let _ = fs::remove_file(from.join(WORKTREES_PENDING));
            Err(fail(error))
        }
    }
}

fn copy_dir(from: &Path, to: &Path, skip: Option<&str>) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        if skip.is_some_and(|name| entry.file_name() == name) {
            continue;
        }
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target, None)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn old_home() -> tempfile::TempDir {
        let home = tempfile::tempdir().unwrap();
        fs::create_dir_all(home.path().join(".gnomcode/proof")).unwrap();
        fs::write(home.path().join(".gnomcode/state.db"), "db").unwrap();
        fs::write(home.path().join(".gnomcode/proof/a.txt"), "a").unwrap();
        home
    }

    #[test]
    fn moves_old_folder_when_only_old_exists() {
        let home = old_home();
        let result = migrate_home_in(home.path()).unwrap();
        assert!(matches!(result, HomeMigration::Moved { .. }));
        assert!(!home.path().join(".gnomcode").exists());
        assert_eq!(
            fs::read_to_string(home.path().join(".noyce/state.db")).unwrap(),
            "db"
        );
        assert_eq!(default_home_in(home.path()), home.path().join(".noyce"));
        assert_eq!(
            migrate_home_in(home.path()).unwrap(),
            HomeMigration::NotNeeded
        );
    }

    #[test]
    fn new_only_needs_nothing() {
        let home = tempfile::tempdir().unwrap();
        fs::create_dir(home.path().join(".noyce")).unwrap();
        assert_eq!(
            migrate_home_in(home.path()).unwrap(),
            HomeMigration::NotNeeded
        );
        assert_eq!(default_home_in(home.path()), home.path().join(".noyce"));
    }

    #[test]
    fn neither_defaults_to_new_folder() {
        let home = tempfile::tempdir().unwrap();
        assert_eq!(
            migrate_home_in(home.path()).unwrap(),
            HomeMigration::NotNeeded
        );
        assert_eq!(default_home_in(home.path()), home.path().join(".noyce"));
    }

    #[test]
    fn both_existing_uses_new_and_leaves_old_alone() {
        let home = old_home();
        fs::create_dir(home.path().join(".noyce")).unwrap();
        assert_eq!(
            migrate_home_in(home.path()).unwrap(),
            HomeMigration::NotNeeded
        );
        assert!(home.path().join(".gnomcode/state.db").exists());
        assert_eq!(default_home_in(home.path()), home.path().join(".noyce"));
    }

    #[test]
    fn failed_rename_keeps_old_folder_in_use() {
        let home = old_home();
        let error = migrate_with(
            home.path(),
            |_, _| Err(io::Error::new(io::ErrorKind::PermissionDenied, "locked")),
            |_| false,
        )
        .unwrap_err();
        let message = error.to_string();
        assert!(message.contains("Nothing was lost"), "{message}");
        assert!(message.contains("start Noyce again"), "{message}");
        assert!(home.path().join(".gnomcode/state.db").exists());
        assert!(!home.path().join(".noyce").exists());
        assert_eq!(default_home_in(home.path()), home.path().join(".gnomcode"));
    }

    #[test]
    fn cross_volume_rename_copies_and_leaves_note() {
        let home = old_home();
        let first = std::cell::Cell::new(true);
        let result = migrate_with(
            home.path(),
            |from, to| {
                if first.replace(false) {
                    Err(io::Error::new(
                        io::ErrorKind::CrossesDevices,
                        "other volume",
                    ))
                } else {
                    fs::rename(from, to)
                }
            },
            |_| false,
        )
        .unwrap();
        assert!(matches!(result, HomeMigration::Copied { .. }));
        assert_eq!(
            fs::read_to_string(home.path().join(".noyce/proof/a.txt")).unwrap(),
            "a"
        );
        assert!(home.path().join(".gnomcode/state.db").exists());
        assert!(home.path().join(".gnomcode").join(MOVED_NOTE).exists());
        assert!(!home.path().join(".noyce.partial").exists());
    }

    fn with_worktree(home: &Path) {
        fs::create_dir_all(home.join(".gnomcode/worktrees/records")).unwrap();
        fs::write(home.join(".gnomcode/worktrees/records/s1.json"), "{}").unwrap();
    }

    #[test]
    fn worktrees_stay_in_old_folder_and_remain_the_root() {
        let home = old_home();
        with_worktree(home.path());
        let result = migrate_home_in(home.path()).unwrap();
        assert!(matches!(result, HomeMigration::Moved { .. }));
        assert!(home.path().join(".noyce/state.db").exists());
        assert!(
            home.path()
                .join(".gnomcode/worktrees/records/s1.json")
                .exists()
        );
        assert!(!home.path().join(".noyce/worktrees").exists());
        assert!(!home.path().join(".noyce").join(WORKTREES_PENDING).exists());
        assert!(home.path().join(".gnomcode").join(MOVED_NOTE).exists());
        assert_eq!(default_home_in(home.path()), home.path().join(".noyce"));
        assert_eq!(
            worktrees_root_in(home.path()),
            home.path().join(".gnomcode/worktrees")
        );
    }

    #[test]
    fn fresh_install_keeps_worktrees_in_new_folder() {
        let home = tempfile::tempdir().unwrap();
        assert_eq!(
            worktrees_root_in(home.path()),
            home.path().join(".noyce/worktrees")
        );
    }

    #[test]
    fn interrupted_move_is_finished_on_next_start() {
        let home = old_home();
        with_worktree(home.path());
        // State after the first rename only: everything, worktrees and marker included, is in .noyce.
        fs::write(home.path().join(".gnomcode").join(WORKTREES_PENDING), "").unwrap();
        fs::rename(home.path().join(".gnomcode"), home.path().join(".noyce")).unwrap();
        migrate_home_in(home.path()).unwrap();
        assert!(
            home.path()
                .join(".gnomcode/worktrees/records/s1.json")
                .exists()
        );
        assert!(!home.path().join(".noyce/worktrees").exists());
        assert!(!home.path().join(".noyce").join(WORKTREES_PENDING).exists());
    }

    #[test]
    fn failed_worktree_return_puts_everything_back() {
        let home = old_home();
        with_worktree(home.path());
        let calls = std::cell::Cell::new(0);
        let error = migrate_with(
            home.path(),
            |from, to| {
                calls.set(calls.get() + 1);
                if calls.get() == 2 {
                    Err(io::Error::new(io::ErrorKind::PermissionDenied, "in use"))
                } else {
                    fs::rename(from, to)
                }
            },
            |_| false,
        )
        .unwrap_err();
        assert!(error.to_string().contains("Nothing was lost"));
        assert!(home.path().join(".gnomcode/state.db").exists());
        assert!(
            home.path()
                .join(".gnomcode/worktrees/records/s1.json")
                .exists()
        );
        assert!(
            !home
                .path()
                .join(".gnomcode")
                .join(WORKTREES_PENDING)
                .exists()
        );
        assert!(!home.path().join(".noyce").exists());
    }

    #[test]
    fn running_old_daemon_defers_the_move() {
        let home = old_home();
        let result = migrate_with(home.path(), |from, to| fs::rename(from, to), |_| true).unwrap();
        assert!(matches!(result, HomeMigration::Deferred { .. }));
        assert!(home.path().join(".gnomcode/state.db").exists());
        assert!(!home.path().join(".noyce").exists());
    }
}

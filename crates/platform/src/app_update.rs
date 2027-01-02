//! Replaces an installed copy of Noyce with a newer one, and puts the old one back.
//!
//! Everything here is a plain file or process step. Which version to install, and whether it is
//! genuine, is decided by the caller.

use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};

use crate::executables::background_command;
use noyce_core::update::UpdateNeeds;

/// The folder an update is unpacked in, beside what it replaces so that moving is one rename.
const WORK: &str = ".noyce-update";

/// How a copy of Noyce is installed, which decides how it is replaced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallKind {
    /// Windows desktop app: the setup replaces it.
    Setup,
    /// A macOS app bundle.
    MacApp,
    /// The Linux desktop app unpacked from its zip.
    Folder,
    /// The Linux desktop app from the deb package, which only the system may change.
    Deb,
    /// The `noyce` command on its own.
    Cli,
}

/// One installed copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Install {
    /// How it is installed.
    pub kind: InstallKind,
    /// The app bundle, the app's folder, or for the command alone the binary itself.
    pub root: PathBuf,
}

/// A new copy unpacked beside the old one, not yet in its place.
#[derive(Debug)]
pub struct Unpacked {
    work: PathBuf,
    /// What goes where: the place in the installed copy, and the new file or folder for it.
    parts: Vec<(PathBuf, PathBuf)>,
    /// The new `noyce` binary.
    pub binary: PathBuf,
}

/// A new copy in place, with the old one kept until [`Swapped::finish`].
#[derive(Debug)]
pub struct Swapped {
    work: PathBuf,
    done: Vec<(PathBuf, Option<PathBuf>)>,
}

impl Install {
    /// The copy whose `noyce` binary is `exe` (its real path) on `os`.
    #[must_use]
    pub fn of(os: &str, exe: &Path) -> Self {
        let up = |n: usize| exe.ancestors().nth(n).map(Path::to_path_buf);
        let name = |n: usize| exe.ancestors().nth(n).and_then(Path::file_name);
        let is = |n: usize, want: &str| name(n).is_some_and(|it| it.eq_ignore_ascii_case(want));
        let bundled = is(1, "bin") && is(2, "resources");
        let (kind, root) = match os {
            "windows" if bundled => (InstallKind::Setup, up(3)),
            "macos"
                if bundled
                    && is(3, "Contents")
                    && up(4).is_some_and(|it| it.extension() == Some(OsStr::new("app"))) =>
            {
                (InstallKind::MacApp, up(4))
            }
            "linux" if bundled && exe.starts_with("/usr/lib/noyce-desktop") => {
                (InstallKind::Deb, up(3))
            }
            "linux" if bundled => (InstallKind::Folder, up(3)),
            _ => (InstallKind::Cli, None),
        };
        root.map_or_else(
            || Self {
                kind: InstallKind::Cli,
                root: exe.to_path_buf(),
            },
            |root| Self { kind, root },
        )
    }

    /// The folder an update is unpacked in.
    fn holder(&self) -> &Path {
        match self.kind {
            InstallKind::Folder => &self.root,
            _ => self.root.parent().unwrap_or(&self.root),
        }
    }

    /// What the person has to do before or while this copy is updated.
    #[must_use]
    pub fn needs(&self) -> Option<UpdateNeeds> {
        match self.kind {
            InstallKind::Setup => None,
            InstallKind::Deb => Some(UpdateNeeds::Password),
            // Opened from the disk image or from Downloads, macOS runs the app from a read-only place.
            InstallKind::MacApp
                if self.root.starts_with("/Volumes")
                    || self
                        .root
                        .components()
                        .any(|part| part.as_os_str() == "AppTranslocation") =>
            {
                Some(UpdateNeeds::Move)
            }
            InstallKind::MacApp | InstallKind::Folder | InstallKind::Cli => {
                let probe = self
                    .holder()
                    .join(format!(".noyce-write-{}", std::process::id()));
                if std::fs::create_dir(&probe).is_ok() {
                    let _ = std::fs::remove_dir(&probe);
                    None
                } else {
                    Some(UpdateNeeds::Access)
                }
            }
        }
    }

    /// The program that opens the desktop app; none for the command alone.
    #[must_use]
    pub fn program(&self) -> Option<PathBuf> {
        match self.kind {
            InstallKind::Setup => Some(self.root.join("noyce-desktop.exe")),
            InstallKind::MacApp => Some(self.root.join("Contents/MacOS/noyce-desktop")),
            InstallKind::Folder | InstallKind::Deb => Some(self.root.join("noyce-desktop")),
            InstallKind::Cli => None,
        }
    }

    /// Unpacks `package` beside this copy, changing nothing that is in use.
    ///
    /// # Errors
    /// Returns an error when the package cannot be unpacked or is not the expected one.
    pub fn unpack(&self, package: &Path) -> io::Result<Unpacked> {
        let work = self.holder().join(WORK);
        if work.exists() {
            std::fs::remove_dir_all(&work)?;
        }
        let new = work.join("new");
        std::fs::create_dir_all(&new)?;
        let unpacked = extract(self.kind, package, &new).and_then(|()| self.parts(&new));
        match unpacked {
            Ok((parts, binary)) => Ok(Unpacked {
                work,
                parts,
                binary,
            }),
            Err(error) => {
                let _ = std::fs::remove_dir_all(&work);
                Err(error)
            }
        }
    }

    fn parts(&self, new: &Path) -> io::Result<(Vec<(PathBuf, PathBuf)>, PathBuf)> {
        let missing =
            || io::Error::new(io::ErrorKind::InvalidData, "the package holds no Noyce app");
        let (parts, binary) = match self.kind {
            InstallKind::MacApp => {
                let app = new.join("Noyce.app");
                let binary = app.join("Contents/Resources/bin/noyce");
                (vec![(self.root.clone(), app)], binary)
            }
            InstallKind::Folder => {
                // One folder holds the app. Only what the new version brings is replaced: the
                // person may keep files of their own beside it.
                let top = std::fs::read_dir(new)?.next().ok_or_else(missing)??.path();
                let mut parts = Vec::new();
                for entry in std::fs::read_dir(&top)? {
                    let entry = entry?;
                    parts.push((self.root.join(entry.file_name()), entry.path()));
                }
                (parts, top.join("resources/bin/noyce"))
            }
            InstallKind::Cli => {
                let name = if cfg!(windows) { "noyce.exe" } else { "noyce" };
                let binary = new.join(name);
                let mut parts = vec![(self.root.clone(), binary.clone())];
                let hook = new.join("noyce-hook.exe");
                let old = self.root.with_file_name("noyce-hook.exe");
                if hook.is_file() && old.is_file() {
                    parts.push((old, hook));
                }
                (parts, binary)
            }
            InstallKind::Setup | InstallKind::Deb => return Err(missing()),
        };
        if binary.is_file() {
            Ok((parts, binary))
        } else {
            Err(missing())
        }
    }

    /// Opens the desktop app. With `check` it only shows that it starts, then closes again.
    ///
    /// # Errors
    /// Returns an error when the program cannot be started.
    pub fn open(&self, check: bool) -> io::Result<Child> {
        let program = self
            .program()
            .ok_or_else(|| io::Error::new(io::ErrorKind::Unsupported, "there is no app to open"))?;
        let mut command = if self.kind == InstallKind::MacApp {
            // Through `open`, so macOS treats the app as opened by the person and not as a part
            // of this helper. -W keeps the child alive for as long as the app is.
            let mut command = background_command("/usr/bin/open");
            command.args(["-n", "-W"]);
            for key in [
                "NOYCE_HOME",
                "NOYCE_UPDATE_MANIFEST_URL",
                "NOYCE_AUTO_UPDATE",
            ] {
                if let Ok(value) = std::env::var(key) {
                    command.arg("--env").arg(format!("{key}={value}"));
                }
            }
            command.arg(&self.root).arg("--args");
            command
        } else {
            background_command(program)
        };
        if check {
            command.arg("--update-check");
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt as _;
            command.process_group(0);
        }
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
    }

    /// Stops the desktop app and its daemon. Agent sessions keep running: they are hosted by
    /// processes of their own.
    pub fn stop(&self) {
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, Signal, System, UpdateKind};
        let Some(program) = self.program() else {
            return;
        };
        let binary = match self.kind {
            InstallKind::MacApp => self.root.join("Contents/Resources/bin/noyce"),
            _ => self
                .root
                .join("resources")
                .join("bin")
                .join(if cfg!(windows) { "noyce.exe" } else { "noyce" }),
        };
        for signal in [Signal::Term, Signal::Kill] {
            let mut system = System::new();
            system.refresh_processes_specifics(
                ProcessesToUpdate::All,
                true,
                ProcessRefreshKind::nothing()
                    .with_exe(UpdateKind::Always)
                    .with_cmd(UpdateKind::Always)
                    .without_tasks(),
            );
            let mut found = false;
            for process in system.processes().values() {
                let app = runs_from(process.exe(), &program);
                let daemon = runs_from(process.exe(), &binary)
                    && process.cmd().get(1).is_some_and(|arg| arg == "daemon");
                if app || daemon {
                    found = true;
                    if process.kill_with(signal).is_none() {
                        process.kill();
                    }
                }
            }
            if !found {
                return;
            }
            std::thread::sleep(std::time::Duration::from_secs(3));
        }
    }
}

impl Unpacked {
    /// Puts the new copy in place and keeps the old one. A step that fails is undone.
    ///
    /// # Errors
    /// Returns an error when a file could not be moved; the old copy is then in place.
    pub fn swap(self) -> io::Result<Swapped> {
        let old = self.work.join("old");
        std::fs::create_dir_all(&old)?;
        let mut swapped = Swapped {
            work: self.work,
            done: Vec::new(),
        };
        for (at, (place, new)) in self.parts.iter().enumerate() {
            let kept = old.join(at.to_string());
            let step = (|| {
                let had = place.symlink_metadata().is_ok();
                if had {
                    std::fs::rename(place, &kept)?;
                }
                swapped.done.push((place.clone(), had.then_some(kept)));
                std::fs::rename(new, place)
            })();
            if let Err(error) = step {
                swapped.undo()?;
                return Err(error);
            }
        }
        Ok(swapped)
    }

    /// Removes the unpacked copy without using it.
    pub fn discard(self) {
        let _ = std::fs::remove_dir_all(&self.work);
    }
}

impl Swapped {
    /// Puts the old copy back.
    ///
    /// # Errors
    /// Returns an error when a file could not be moved back.
    pub fn undo(self) -> io::Result<()> {
        let failed = self.work.join("failed");
        std::fs::create_dir_all(&failed)?;
        for (at, (place, kept)) in self.done.iter().enumerate().rev() {
            if place.symlink_metadata().is_ok() {
                std::fs::rename(place, failed.join(at.to_string()))?;
            }
            if let Some(kept) = kept {
                std::fs::rename(kept, place)?;
            }
        }
        let _ = std::fs::remove_dir_all(&self.work);
        Ok(())
    }

    /// The new copy works: removes the old one. On Windows a binary still running stays until
    /// the next update.
    pub fn finish(self) {
        let _ = std::fs::remove_dir_all(&self.work);
    }
}

/// Whether a process was started from `program`. Linux marks a file replaced since as deleted.
fn runs_from(exe: Option<&Path>, program: &Path) -> bool {
    exe.and_then(Path::to_str)
        .is_some_and(|exe| Path::new(exe.strip_suffix(" (deleted)").unwrap_or(exe)) == program)
}

fn extract(kind: InstallKind, package: &Path, to: &Path) -> io::Result<()> {
    let tool = |program: &str, args: &[&OsStr]| {
        let ran = background_command(program)
            .args(args)
            .stdin(Stdio::null())
            .output()?;
        if ran.status.success() {
            Ok(())
        } else {
            let said = String::from_utf8_lossy(&ran.stderr);
            Err(io::Error::other(
                said.trim()
                    .lines()
                    .last()
                    .unwrap_or("it could not be unpacked")
                    .to_owned(),
            ))
        }
    };
    if kind == InstallKind::MacApp {
        // ditto keeps the links inside the frameworks and the signature valid.
        return tool(
            "/usr/bin/ditto",
            &["-x".as_ref(), "-k".as_ref(), package.as_ref(), to.as_ref()],
        );
    }
    if package.extension() == Some(OsStr::new("zip")) {
        return zip::ZipArchive::new(std::fs::File::open(package)?)
            .and_then(|mut archive| archive.extract(to))
            .map_err(io::Error::other);
    }
    tool(
        "tar",
        &[
            "-xzf".as_ref(),
            package.as_ref(),
            "-C".as_ref(),
            to.as_ref(),
        ],
    )
}

/// What the system's password box and the package manager answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DebAnswer {
    /// The package is installed.
    Installed,
    /// The person closed the box or the password was not accepted.
    Refused,
    /// This system has no password box (`pkexec`).
    NoPrompt,
    /// The package manager stopped, with what it said.
    Failed(String),
}

/// Installs a deb package, after the system asked the person for their password.
#[must_use]
pub fn install_deb(package: &Path) -> DebAnswer {
    let ran = background_command("pkexec")
        .args(["dpkg", "-i"])
        .arg(package)
        .stdin(Stdio::null())
        .output();
    match ran {
        Err(error) if error.kind() == io::ErrorKind::NotFound => DebAnswer::NoPrompt,
        Err(error) => DebAnswer::Failed(error.to_string()),
        Ok(ran) if ran.status.success() => DebAnswer::Installed,
        // 126: closed by the person. 127: not authorized, or no agent to show the box.
        Ok(ran) if ran.status.code() == Some(126) => DebAnswer::Refused,
        Ok(ran) if ran.status.code() == Some(127) => {
            if String::from_utf8_lossy(&ran.stderr).contains("No authentication agent") {
                DebAnswer::NoPrompt
            } else {
                DebAnswer::Refused
            }
        }
        Ok(ran) => DebAnswer::Failed(
            String::from_utf8_lossy(&ran.stderr)
                .trim()
                .lines()
                .last()
                .unwrap_or("dpkg gave no reason")
                .to_owned(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_way_to_install_is_told_apart() {
        let of = |os: &str, exe: &str| {
            let it = Install::of(os, Path::new(exe));
            (it.kind, it.root)
        };
        assert_eq!(
            of(
                "macos",
                "/Applications/Noyce.app/Contents/Resources/bin/noyce"
            ),
            (InstallKind::MacApp, "/Applications/Noyce.app".into())
        );
        assert_eq!(
            of("linux", "/usr/lib/noyce-desktop/resources/bin/noyce"),
            (InstallKind::Deb, "/usr/lib/noyce-desktop".into())
        );
        assert_eq!(
            of("linux", "/home/a/Noyce-linux-x64/resources/bin/noyce"),
            (InstallKind::Folder, "/home/a/Noyce-linux-x64".into())
        );
        assert_eq!(
            of("linux", "/home/a/.local/bin/noyce"),
            (InstallKind::Cli, "/home/a/.local/bin/noyce".into())
        );
    }

    #[test]
    fn an_app_opened_from_its_disk_image_has_to_be_moved_first() {
        for exe in [
            "/Volumes/Noyce 2.5.2/Noyce.app/Contents/Resources/bin/noyce",
            "/private/var/folders/x/AppTranslocation/1/d/Noyce.app/Contents/Resources/bin/noyce",
        ] {
            assert_eq!(
                Install::of("macos", Path::new(exe)).needs(),
                Some(UpdateNeeds::Move)
            );
        }
    }

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().expect("parent")).expect("dir");
        std::fs::write(path, text).expect("file");
    }

    /// An installed folder and a new version unpacked beside it.
    fn folder(dir: &Path) -> (Install, Unpacked) {
        let root = dir.join("Noyce-linux-x64");
        write(&root.join("noyce-desktop"), "old");
        write(&root.join("resources/bin/noyce"), "old");
        write(&root.join("mine.txt"), "mine");
        let new = root.join(WORK).join("new");
        let top = new.join("Noyce-linux-x64");
        write(&top.join("noyce-desktop"), "new");
        write(&top.join("added.pak"), "new");
        write(&top.join("resources/bin/noyce"), "new");
        let install = Install {
            kind: InstallKind::Folder,
            root: root.clone(),
        };
        let (parts, binary) = install.parts(&new).expect("parts");
        (
            install,
            Unpacked {
                work: root.join(WORK),
                parts,
                binary,
            },
        )
    }

    // A copy of a system program does not run on macOS.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_background_service_left_running_is_stopped_and_agents_are_not() {
        let dir = tempfile::tempdir().expect("dir");
        let (install, _) = folder(dir.path());
        let binary = install.root.join("resources/bin/noyce");
        // By a child process: a program this process wrote can be "Text file busy" when another
        // test thread starts one at the same time.
        let copied = std::process::Command::new("cp")
            .args(["-p", "/bin/sh"])
            .arg(&binary)
            .status();
        assert!(copied.expect("cp").success());
        let start = |role: &str| {
            write(&dir.path().join(role), "read line");
            background_command(&binary)
                .arg(role)
                .current_dir(dir.path())
                .stdin(Stdio::piped())
                .spawn()
                .expect("start")
        };
        let (mut daemon, mut agent) = (start("daemon"), start("pty-host"));
        install.stop();
        assert!(daemon.try_wait().expect("daemon").is_some());
        assert!(agent.try_wait().expect("agent").is_none());
        agent.kill().expect("kill");
        agent.wait().expect("wait");
    }

    #[test]
    fn a_swap_replaces_the_app_and_keeps_the_persons_own_files() {
        let dir = tempfile::tempdir().expect("dir");
        let (install, unpacked) = folder(dir.path());
        let read =
            |name: &str| std::fs::read_to_string(install.root.join(name)).unwrap_or_default();
        unpacked.swap().expect("swap").finish();
        assert_eq!(read("noyce-desktop"), "new");
        assert_eq!(read("resources/bin/noyce"), "new");
        assert_eq!(read("mine.txt"), "mine");
        assert!(!install.root.join(WORK).exists());
    }

    #[test]
    fn undoing_a_swap_leaves_exactly_what_was_there() {
        let dir = tempfile::tempdir().expect("dir");
        let (install, unpacked) = folder(dir.path());
        let read =
            |name: &str| std::fs::read_to_string(install.root.join(name)).unwrap_or_default();
        unpacked.swap().expect("swap").undo().expect("undo");
        assert_eq!(read("noyce-desktop"), "old");
        assert_eq!(read("resources/bin/noyce"), "old");
        assert!(!install.root.join("added.pak").exists());
        assert!(!install.root.join(WORK).exists());
    }

    #[test]
    fn a_swap_that_stops_half_way_puts_everything_back() {
        let dir = tempfile::tempdir().expect("dir");
        let (install, mut unpacked) = folder(dir.path());
        unpacked
            .parts
            .push((install.root.join("mine.txt"), dir.path().join("not-there")));
        assert!(unpacked.swap().is_err());
        let read =
            |name: &str| std::fs::read_to_string(install.root.join(name)).unwrap_or_default();
        assert_eq!(read("noyce-desktop"), "old");
        assert_eq!(read("mine.txt"), "mine");
    }

    #[test]
    fn a_package_that_is_not_noyce_changes_nothing() {
        let dir = tempfile::tempdir().expect("dir");
        let root = dir.path().join("app");
        write(&root.join("resources/bin/noyce"), "old");
        let package = dir.path().join("bad.zip");
        write(&package, "not a zip");
        let install = Install {
            kind: InstallKind::Folder,
            root: root.clone(),
        };
        assert!(install.unpack(&package).is_err());
        assert!(!root.join(WORK).exists());
    }
}

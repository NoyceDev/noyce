//! Installs a staged version of the desktop app and makes sure that it starts (ADR 0073).
//!
//! The desktop app starts a copy of `noyce` from the updates folder with `update-install`, waits
//! for its first line and then quits. The helper outlives the app: it replaces the app, opens it,
//! and waits for the new version to say that it started. When it does not, the helper puts the old
//! version back, opens that, and Noyce holds the new version until the person asks for it.
//!
//! First line on stdout: `ready`, or the reason why nothing was changed.

use std::path::{Path, PathBuf};
use std::time::Duration;

use noyce_core::always_on::SYSTEMD_UNIT_NAME;
use noyce_core::update::{HeldUpdate, UpdateMethod, verify_sha256_hex};
use noyce_platform::app_update::{DebAnswer, Install, InstallKind, Swapped, Unpacked, install_deb};
use noyce_store::{Copies, DatabaseCopy, DatabaseNow};

use super::{current_method, fetch_release, plain, remember, updates_dir};

/// How long a new version may take to open its window. Antivirus reads every file first.
const START_LIMIT: Duration = Duration::from_secs(180);
/// How long the app may take to quit.
const QUIT_LIMIT: Duration = Duration::from_secs(120);
/// How long `noyce update` watches a running Noyce start again. It stops what it has open first,
/// and a new version may change the database.
const RESTART_LIMIT: Duration = Duration::from_secs(90);

/// One installation, as the desktop app asks for it.
#[derive(Debug, Clone)]
pub struct Job {
    /// The downloaded package, already verified by the daemon.
    pub package: PathBuf,
    /// Its SHA-256, checked again right before use.
    pub sha256: String,
    /// The version in the package.
    pub version: String,
    /// The version that runs now.
    pub from: String,
    /// The `noyce` binary of the installed app.
    pub exe: PathBuf,
    /// The person quits: only try whether the new version starts, and close it again.
    pub quitting: bool,
}

/// What stands ready before the app quits.
enum Prepared {
    Setup,
    Folder(Unpacked),
    /// The system's package manager has already replaced the files.
    Installed,
}

/// Runs one installation. `false` when the version that was asked for is not in place.
pub async fn run(job: Job) -> bool {
    let install = Install::of(std::env::consts::OS, &plain(job.exe.clone()));
    let prepared = {
        let (install, job) = (install.clone(), job.clone());
        tokio::task::spawn_blocking(move || prepare(&install, &job))
            .await
            .unwrap_or_else(|_| Err("the update helper stopped".into()))
    };
    let prepared = match prepared {
        Ok(prepared) => prepared,
        Err(why) => {
            say(&why);
            return false;
        }
    };
    say("ready");
    if !app_has_quit().await {
        if let Prepared::Folder(unpacked) = prepared {
            unpacked.discard();
        }
        tracing::warn!("Noyce did not quit, so the update was not installed");
        return false;
    }
    let going_back = noyce_core::update::is_newer_version(&job.version, &job.from);
    let _ = std::fs::remove_file(started_file());
    // Before the old version opens: the first thing it does is look for a newer one.
    if going_back {
        hold(&job.from, None).await;
    }
    // Someone who has quit Noyce learns it the next time they open it.
    let reopen = || {
        if !job.quitting {
            let _ = install.open(false);
        }
    };
    let swapped = match put_in_place(&install, &job, prepared).await {
        Ok(swapped) => swapped,
        Err(why) => {
            hold(&job.version, Some(why)).await;
            reopen();
            return false;
        }
    };
    let copies = Copies::of(&noyce_platform::default_db_path());
    copies.forget_now();
    // Now, because the older version may not know about copies.
    let had = if going_back {
        let (copies, version) = (copies.clone(), job.version.clone());
        with_database(move || copies.go_back_if_asked(&version)).await
    } else {
        None
    };
    let why = match started(&install, &job, &copies).await {
        Ok(()) => {
            if let Some(swapped) = swapped {
                swapped.finish();
            }
            return true;
        }
        Err(why) => why,
    };
    tracing::error!(version = %job.version, %why, "the new version did not start; putting the old one back");
    let stopping = install.clone();
    let _ = tokio::task::spawn_blocking(move || stopping.stop()).await;
    if let Some(had) = had {
        with_database(move || copies.go_back(&had).map(Some)).await;
    }
    hold(&job.version, Some(why)).await;
    if let Err(error) = put_back(&install, &job, swapped).await {
        tracing::error!(%error, "could not put the old version back");
    }
    reopen();
    false
}

/// Goes back to a copy of the chats, and answers what holds the ones until then. When it does not
/// work the chats stay as they are, and Noyce says so in Settings.
async fn with_database(
    work: impl FnOnce() -> Result<Option<String>, noyce_store::Error> + Send + 'static,
) -> Option<String> {
    match tokio::task::spawn_blocking(work).await {
        Ok(Ok(had)) => had,
        Ok(Err(error)) => {
            tracing::error!(%error, "could not go back to the copy of the database");
            None
        }
        Err(_) => None,
    }
}

fn say(line: &str) {
    use std::io::Write as _;
    let mut out = std::io::stdout();
    let _ = writeln!(out, "{}", line.replace(['\r', '\n'], " "));
    let _ = out.flush();
}

fn prepare(install: &Install, job: &Job) -> Result<Prepared, String> {
    let bytes = std::fs::read(&job.package)
        .map_err(|error| format!("the downloaded update could not be read: {error}"))?;
    if !verify_sha256_hex(&bytes, &job.sha256) {
        return Err("the downloaded update was changed after it was checked".into());
    }
    drop(bytes);
    match install.kind {
        InstallKind::Setup => Ok(Prepared::Setup),
        InstallKind::Deb => deb(&job.package).map(|()| Prepared::Installed),
        InstallKind::MacApp | InstallKind::Folder | InstallKind::Cli => {
            unpack(install, &job.package, &job.version).map(Prepared::Folder)
        }
    }
}

fn deb(package: &Path) -> Result<(), String> {
    match install_deb(package) {
        DebAnswer::Installed => Ok(()),
        DebAnswer::Refused => Err("the password was not given, so nothing was changed".into()),
        DebAnswer::NoPrompt => Err(format!(
            "this system cannot ask for your password. Run this in a terminal instead: sudo dpkg -i '{}'",
            package.display()
        )),
        DebAnswer::Failed(said) => Err(format!("the package manager stopped: {said}")),
    }
}

/// Unpacks a package beside the installed copy and checks that its binary runs here.
fn unpack(install: &Install, package: &Path, version: &str) -> Result<Unpacked, String> {
    let unpacked = install
        .unpack(package)
        .map_err(|error| match error.kind() {
            std::io::ErrorKind::StorageFull => "there is not enough free disk space".to_owned(),
            std::io::ErrorKind::PermissionDenied => format!(
                "your account may not change {}",
                install.root.parent().unwrap_or(&install.root).display()
            ),
            _ => format!("the update could not be unpacked: {error}"),
        })?;
    let ran = noyce_platform::executables::background_command(&unpacked.binary)
        .arg("--version")
        .stdin(std::process::Stdio::null())
        .output();
    let runs = ran.is_ok_and(|ran| {
        ran.status.success()
            && String::from_utf8_lossy(&ran.stdout).trim() == format!("noyce {version}")
    });
    if runs {
        Ok(unpacked)
    } else {
        unpacked.discard();
        Err("the new version does not run on this computer".into())
    }
}

/// The app holds the other end of this process's input open for as long as it runs.
async fn app_has_quit() -> bool {
    let (quit, has_quit) = tokio::sync::oneshot::channel();
    // A thread of its own: a read that never ends must not keep the helper from ending.
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
        let _ = quit.send(());
    });
    tokio::time::timeout(QUIT_LIMIT, has_quit).await.is_ok()
}

async fn put_in_place(
    install: &Install,
    job: &Job,
    prepared: Prepared,
) -> Result<Option<Swapped>, String> {
    match prepared {
        Prepared::Installed => {
            let install = install.clone();
            let _ = tokio::task::spawn_blocking(move || install.stop()).await;
            Ok(None)
        }
        Prepared::Setup => setup(&job.package).await.map(|()| None),
        Prepared::Folder(unpacked) => {
            // What still runs from the app would keep the old files open.
            let install = install.clone();
            tokio::task::spawn_blocking(move || {
                install.stop();
                unpacked.swap()
            })
            .await
            .map_err(|error| error.to_string())?
            .map(Some)
            .map_err(|error| format!("the files could not be replaced: {error}"))
        }
    }
}

/// Runs the Windows setup without questions; it shows its progress. The helper opens Noyce afterwards.
async fn setup(package: &Path) -> Result<(), String> {
    let ran =
        tokio::process::Command::from(noyce_platform::executables::background_command(package))
            .args(["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART"])
            .status()
            .await
            .map_err(|error| match error.raw_os_error() {
                Some(740) => "Windows asks for an administrator to run the setup".to_owned(),
                _ => format!("the setup could not be started: {error}"),
            })?;
    if ran.success() {
        Ok(())
    } else {
        Err(format!(
            "the setup stopped with code {}",
            ran.code().unwrap_or(-1)
        ))
    }
}

/// The file in which the desktop app says that this version opened its window.
fn started_file() -> PathBuf {
    updates_dir().join("started.json")
}

fn has_started(version: &str) -> bool {
    std::fs::read(started_file())
        .ok()
        .and_then(|raw| serde_json::from_slice::<serde_json::Value>(&raw).ok())
        .is_some_and(|it| it["version"] == version)
}

/// Waits until the new version says that it started, or answers why it did not.
async fn started(install: &Install, job: &Job, copies: &Copies) -> Result<(), String> {
    const SILENT: &str = "it did not start";
    let mut child = install.open(job.quitting).map_err(|_| SILENT)?;
    let mut deadline = tokio::time::Instant::now() + START_LIMIT;
    while tokio::time::Instant::now() < deadline {
        if has_started(&job.version) {
            return Ok(());
        }
        match copies.now() {
            // It copies the chats or changes how they are stored. That takes longer the more
            // there are, and must not be mistaken for a version that does not start.
            Some(DatabaseNow::Working(pid))
                if noyce_platform::process_start_time(pid).is_some() =>
            {
                deadline = tokio::time::Instant::now() + START_LIMIT;
            }
            Some(DatabaseNow::Stopped(why)) => return Err(why),
            _ => {}
        }
        if child.try_wait().ok().flatten().is_some() {
            // It may have said so just before it closed.
            return if has_started(&job.version) {
                Ok(())
            } else {
                Err(SILENT.into())
            };
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    Err(SILENT.into())
}

async fn put_back(install: &Install, job: &Job, swapped: Option<Swapped>) -> Result<(), String> {
    if let Some(swapped) = swapped {
        return tokio::task::spawn_blocking(move || swapped.undo())
            .await
            .map_err(|error| error.to_string())?
            .map_err(|error| error.to_string());
    }
    let (package, _) = fetch_release(&job.from, install.kind).await?;
    if install.kind == InstallKind::Setup {
        setup(&package).await
    } else {
        tokio::task::spawn_blocking(move || deb(&package))
            .await
            .map_err(|error| error.to_string())?
    }
}

async fn hold(version: &str, failed: Option<String>) {
    let held = HeldUpdate {
        version: version.to_owned(),
        failed,
    };
    remember(|memory| memory.held = Some(held)).await;
}

/// Updates this copy with the package manager that installed it, and answers what to do next.
/// `true` when Noyce can now start again as the new version by itself.
pub(crate) async fn run_manager() -> Result<(String, bool), String> {
    let status = super::shared_state().read().await.clone();
    let command = status
        .update_command
        .as_deref()
        .filter(|_| status.can_run)
        .ok_or("This copy is not updated from here.")?;
    let mut parts = command.split(' ');
    let program = parts.next().unwrap_or_default();
    let ran = tokio::time::timeout(
        Duration::from_secs(15 * 60),
        tokio::process::Command::from(noyce_platform::executables::background_command(program))
            .args(parts)
            .stdin(std::process::Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await
    .map_err(|_| format!("It took longer than 15 minutes. Run it in a terminal: {command}"))?
    .map_err(|_| format!("{program} was not found. Run it in a terminal: {command}"))?;
    if ran.status.success() {
        // Homebrew on Linux keeps each version in a folder of its own, so the place this one ran
        // from is gone.
        let restarts = noyce_platform::executables::own_program().is_ok();
        let said = if restarts {
            "Noyce is updated and starts again now."
        } else {
            "Noyce is updated. Restart Noyce to use the new version."
        };
        return Ok((said.into(), restarts));
    }
    let said = String::from_utf8_lossy(&ran.stderr);
    Err(if said.contains("EACCES") {
        format!(
            "Your account may not change the folder npm installs to. Run it in a terminal: sudo {command}"
        )
    } else {
        let last = said
            .trim()
            .lines()
            .last()
            .unwrap_or("it gave no reason")
            .to_owned();
        format!("{program} stopped: {last}. Run it in a terminal to see more: {command}")
    })
}

/// `noyce update`: replaces the command itself. With `back` the version before returns, and
/// `with_copy` answers whether the chats go back to the copy that fits it as well.
///
/// # Errors
/// Returns what went wrong, in words for the person; the installed version is then unchanged.
pub async fn update_command(
    back: bool,
    with_copy: impl FnOnce(&DatabaseCopy) -> bool,
) -> Result<String, String> {
    let current = env!("CARGO_PKG_VERSION");
    let method = current_method();
    match method {
        UpdateMethod::Cli => {}
        UpdateMethod::InApp => {
            return Err("This command belongs to the Noyce app, which updates itself. Open Noyce, then Settings > About.".into());
        }
        _ => {
            return Err(method.update_command().map_or_else(
                || "Download the new version from https://noyce.dev/downloads.".to_owned(),
                |command| format!("This copy was installed by a package manager. Run: {command}"),
            ));
        }
    }
    let install = super::current_install().ok_or("Noyce could not find its own file.")?;
    if install.needs().is_some() {
        return Err(format!(
            "Your account may not change {}. Run this command as the user who installed Noyce, or with sudo.",
            install.root.display()
        ));
    }
    let memory = remember(|memory| memory.runs(current)).await;
    let copies = Copies::of(&noyce_platform::default_db_path());
    let mut chosen = None;
    let (version, package) = if back {
        let version = memory
            .back_from(current)
            .ok_or("There is no earlier version to go back to.")?
            .to_owned();
        if let Some(copy) = copies.fitting(&version).filter(with_copy) {
            // Held until the end: Noyce must not start in the middle.
            let alone = crate::DaemonLock::hold(0)
                .map_err(|_| "Noyce is running. Quit it, then run this again.")?;
            chosen = Some((copy, alone));
        }
        let (package, _) = fetch_release(&version, install.kind).await?;
        (version, package)
    } else {
        let client = super::client().ok_or("Noyce could not open a connection.")?;
        let manifest_override = super::manifest_override_from_env();
        let url = manifest_override
            .clone()
            .or_else(super::default_manifest_url)
            .ok_or("The update address is unknown.")?;
        let manifest = super::fetch_manifest(&client, &url).await?;
        if !noyce_core::update::is_newer_version(current, &manifest.version) {
            return Ok(format!("You have the latest version, {current}."));
        }
        let target =
            super::update_target(install.kind).ok_or("There is no Noyce for this system.")?;
        let asset = manifest
            .platforms
            .get(&target)
            .ok_or("There is no update for this system yet. See https://noyce.dev/downloads.")?;
        let package = super::stage(
            &client,
            &manifest.version,
            &target,
            asset,
            manifest_override.as_deref(),
            &updates_dir(),
        )
        .await?;
        (manifest.version, package)
    };
    unpack(&install, &package, &version)?
        .swap()
        .map_err(|error| format!("The files could not be replaced: {error}. Nothing was changed."))?
        .finish();
    super::remove_old_downloads(&updates_dir(), &[]).await;
    remember(|memory| memory.runs(&version)).await;
    let chats = match &chosen {
        None => "",
        Some((copy, _)) => match copies.go_back(&copy.name) {
            Ok(_) => {
                " Your chats are back at the copy from before the update; what you had until now is kept beside it."
            }
            Err(error) => {
                return Err(format!(
                    "Noyce is now {version}, but your chats stayed as they are. {error}"
                ));
            }
        },
    };
    // Going back, the person chooses when: the older version may not know the database.
    let restart = if back {
        "If Noyce is running, stop it and start it again.".to_owned()
    } else {
        restart(&install.root, &version).await
    };
    Ok(format!(
        "Noyce is now {version} (was {current}).{chats} {restart} To return: noyce update --back"
    ))
}

/// Has the Noyce that runs from `program` start again as `version`, and answers how that went.
/// Agents that work go on.
async fn restart(program: &Path, version: &str) -> String {
    let by_hand = || async {
        let service = tokio::task::spawn_blocking(runs_as_service).await;
        restart_words(service.is_ok_and(|runs| runs))
    };
    let Some(running) = crate::read_daemon_info() else {
        return "It was not running.".into();
    };
    let Some(client) = super::client() else {
        return by_hand().await;
    };
    let asked = client
        .post(format!(
            "http://127.0.0.1:{}/api/v1/update/restart",
            running.port
        ))
        .bearer_auth(&running.token)
        .json(&serde_json::json!({ "program": program }))
        .timeout(Duration::from_secs(10))
        .send()
        .await;
    match asked {
        Ok(answer) if answer.status().is_success() => {}
        Ok(answer) if answer.status() == reqwest::StatusCode::CONFLICT => {
            return "Another copy of Noyce runs here and was left alone.".into();
        }
        // It ended without removing its address.
        Err(error) if error.is_connect() => return "It was not running.".into(),
        // A version from before this request.
        _ => return by_hand().await,
    }
    let deadline = tokio::time::Instant::now() + RESTART_LIMIT;
    while tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(300)).await;
        let Some(now) = crate::read_daemon_info().filter(|now| now.token != running.token) else {
            continue;
        };
        let health = client
            .get(format!("http://127.0.0.1:{}/health", now.port))
            .bearer_auth(&now.token)
            .timeout(Duration::from_secs(5))
            .send()
            .await;
        if let Ok(health) = health
            && let Ok(health) = health.json::<serde_json::Value>().await
            && health["version"] == version
        {
            return "It was running and has started again; agents that were working go on.".into();
        }
    }
    "It is still starting again. See how it goes with: noyce status.".into()
}

/// Whether Noyce runs in the background here as the systemd service that "always on" sets up.
fn runs_as_service() -> bool {
    noyce_platform::executables::background_command("systemctl")
        .args(["--user", "is-active", "--quiet", SYSTEMD_UNIT_NAME])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// What is left to do after the program was replaced. A restart of the service ends the agents it
/// started, so the person chooses when.
fn restart_words(service: bool) -> String {
    if service {
        format!(
            "The old version still runs in the background until you restart it, which stops the agents it runs: systemctl --user restart {SYSTEMD_UNIT_NAME}."
        )
    } else {
        "If Noyce is running, stop it and start it again.".to_owned()
    }
}

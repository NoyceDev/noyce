//! Background desktop update-manifest polling, verification, and staging (`SPEC §6.4`, ADR 0033).
//!
//! Checks `{baseUrl}/downloads/latest.json` on daemon start and every 6 hours unless opted out,
//! downloads verified installers in the background, and fails open on any error. Never executes
//! an installer automatically; Electron installs only on explicit user click or quit.
//!
//! Every desktop app downloads its new version and installs it on restart; the command on its own
//! does with `noyce update`. A copy installed by a package manager (npm, Homebrew, AUR) compares
//! versions and says how to update. [`install`] replaces the app, watches the new version start
//! and puts the old one back when it does not.

pub mod install;

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use chrono::Utc;
use noyce_core::update::{
    HeldUpdate, UPDATE_CHECK_INTERVAL_SECS, UpdateManifest, UpdateMemory, UpdateMethod,
    UpdatePlatformAsset, UpdateStateKind, UpdateStatus, VersionSignatureStatus,
    is_allowed_release_url, is_newer_version, platform_target, safe_asset_filename,
    verify_ed25519_hex, verify_manifest_asset_signature, verify_manifest_version_signature,
    verify_sha256_hex,
};
use noyce_platform::app_update::{Install, InstallKind};
use noyce_platform::noyce_home;
use noyce_store::Database;
use tokio::sync::{Mutex, RwLock};
use tokio::task::JoinHandle;

const MAX_MANIFEST_BYTES: usize = 256 * 1024;
const MAX_INSTALLER_BYTES: usize = 256 * 1024 * 1024;

static UPDATE_STATE: OnceLock<Arc<RwLock<UpdateStatus>>> = OnceLock::new();

/// Shared daemon-wide desktop update status state.
#[must_use]
pub(crate) fn shared_state() -> &'static Arc<RwLock<UpdateStatus>> {
    UPDATE_STATE.get_or_init(|| {
        Arc::new(RwLock::new(with_method(
            UpdateStatus::initial(env!("CARGO_PKG_VERSION"), true),
            current_method(),
        )))
    })
}

/// How a copy whose executable is at `exe` on `os` updates. Package managers come first: the
/// npm launcher runs the binary from its platform package under `node_modules`, Homebrew keeps
/// it in `<prefix>/Cellar/noyce/<version>/`, and the AUR package `noyce-bin` in
/// `/usr/lib/noyce-bin/`. Every desktop app updates in the app, and the command on its own with
/// `noyce update`.
///
/// `exe` should be the real path (symlinks resolved): Homebrew links `bin/noyce` and
/// `opt/noyce` into the Cellar.
pub(crate) fn update_method_for(os: &str, exe: Option<&Path>) -> UpdateMethod {
    let Some(exe) = exe else {
        return UpdateMethod::Download;
    };
    let parts: Vec<&std::ffi::OsStr> = exe.components().map(|part| part.as_os_str()).collect();
    if parts.iter().any(|part| *part == "node_modules") {
        return UpdateMethod::Npm;
    }
    if parts
        .windows(2)
        .any(|pair| pair[0] == "Cellar" && pair[1] == "noyce")
    {
        return UpdateMethod::Homebrew;
    }
    if os == "linux" && exe.starts_with("/usr/lib/noyce-bin") {
        return UpdateMethod::Aur;
    }
    match Install::of(os, exe).kind {
        InstallKind::Cli => UpdateMethod::Cli,
        _ => UpdateMethod::InApp,
    }
}

/// `update_method_for` on the real path of `exe`: macOS reports the `bin/noyce` link Homebrew
/// made, not the Cellar file it points at.
fn update_method_for_exe(os: &str, exe: Option<&Path>) -> UpdateMethod {
    let real = exe.and_then(|path| std::fs::canonicalize(path).ok());
    update_method_for(os, real.as_deref().or(exe))
}

fn current_method() -> UpdateMethod {
    update_method_for_exe(
        std::env::consts::OS,
        noyce_platform::executables::own_program().ok().as_deref(),
    )
}

/// This copy of Noyce, by the real path of its binary.
fn current_install() -> Option<Install> {
    let exe = noyce_platform::executables::own_program().ok()?;
    let real = std::fs::canonicalize(&exe).unwrap_or(exe);
    Some(Install::of(std::env::consts::OS, &plain(real)))
}

/// Without the `\\?\` Windows puts before a resolved path, which setup and cmd do not take.
pub(crate) fn plain(path: PathBuf) -> PathBuf {
    path.to_str()
        .and_then(|text| text.strip_prefix(r"\\?\"))
        .filter(|text| text.as_bytes().get(1) == Some(&b':'))
        .map(PathBuf::from)
        .unwrap_or(path)
}

/// The manifest entry for a copy installed as `kind` on this computer.
pub(crate) fn update_target(kind: InstallKind) -> Option<String> {
    let base = platform_target(std::env::consts::OS, std::env::consts::ARCH)?;
    Some(match kind {
        InstallKind::Setup | InstallKind::MacApp | InstallKind::Folder => base.to_owned(),
        InstallKind::Deb => format!("{base}-deb"),
        InstallKind::Cli if cfg!(target_env = "musl") => format!("cli-{base}-musl"),
        InstallKind::Cli => format!("cli-{base}"),
    })
}

fn downloads_page() -> String {
    noyce_core::branding::branding().map_or_else(
        || "https://noyce.dev/downloads".to_owned(),
        |b| format!("{}/downloads", b.base_url.trim_end_matches('/')),
    )
}

/// Records how this copy updates, with the page or command that does it.
fn with_method(mut status: UpdateStatus, method: UpdateMethod) -> UpdateStatus {
    status.method = method;
    status.update_url = (method == UpdateMethod::Download).then(downloads_page);
    status.update_command = method.update_command().map(str::to_owned);
    // npm on Windows cannot replace a program that runs, and the AUR helper asks questions.
    status.can_run = match method {
        UpdateMethod::Npm => !cfg!(windows),
        UpdateMethod::Homebrew => true,
        _ => false,
    };
    status
}

/// A newer version exists but nothing is downloaded: the person updates by `method`.
fn available_status(
    current_version: &str,
    available_version: &str,
    checked_at: &str,
    method: UpdateMethod,
) -> UpdateStatus {
    with_method(
        UpdateStatus {
            state: UpdateStateKind::Available,
            current_version: current_version.to_owned(),
            available_version: Some(available_version.to_owned()),
            last_checked_at: Some(checked_at.to_owned()),
            ..UpdateStatus::initial(current_version, true)
        },
        method,
    )
}

/// Waits 30 s for an answer or for the next piece of a download, never for the whole of one: a
/// slow line needs minutes for an installer.
fn client() -> Option<reqwest::Client> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(30))
        .read_timeout(Duration::from_secs(30))
        .build()
        .ok()
}

pub(crate) fn updates_dir() -> PathBuf {
    noyce_home().join("updates")
}

/// Changes what this computer remembers about its updates, and answers it.
pub(crate) async fn remember(change: impl FnOnce(&mut UpdateMemory)) -> UpdateMemory {
    let path = updates_dir().join("state.json");
    let before = tokio::fs::read(&path)
        .await
        .ok()
        .and_then(|raw| serde_json::from_slice::<UpdateMemory>(&raw).ok())
        .unwrap_or_default();
    let mut memory = before.clone();
    change(&mut memory);
    if memory != before {
        let saved = async {
            tokio::fs::create_dir_all(updates_dir()).await?;
            let part = path.with_extension("part");
            tokio::fs::write(
                &part,
                serde_json::to_vec_pretty(&memory).unwrap_or_default(),
            )
            .await?;
            tokio::fs::rename(&part, &path).await
        };
        if let Err(error) = saved.await {
            tracing::warn!(%error, "could not save the update state");
        }
    }
    memory
}

/// Starts the fail-open startup + 6-hour background update checker.
#[must_use]
pub fn spawn(db: Arc<Mutex<Database>>) -> JoinHandle<()> {
    tokio::spawn(async move {
        let Some(client) = client() else {
            return;
        };
        remember(|memory| memory.runs(env!("CARGO_PKG_VERSION"))).await;
        let state = Arc::clone(shared_state());
        let mut ticker = tokio::time::interval(Duration::from_secs(UPDATE_CHECK_INTERVAL_SECS));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticker.tick().await;
            let enabled = is_update_enabled(&db).await;
            let updates_dir = updates_dir();
            let manifest_override = manifest_override_from_env();
            let mut next = check_and_stage_update(
                &client,
                &state,
                Check::now(enabled, false).await,
                manifest_override.as_deref(),
                &updates_dir,
                env!("CARGO_PKG_VERSION"),
            )
            .await;
            next.auto_update_enabled = enabled;
            next = describe(next).await;
            // A version the person asked to go back to waits for the restart.
            let mut now = state.write().await;
            if !is_going_back(&now) {
                *now = next;
            }
        }
    })
}

/// Checks now because the person asked. With automatic updates off it still checks the
/// version, but downloads nothing.
pub(crate) async fn check_now(db: &Arc<Mutex<Database>>) -> UpdateStatus {
    let enabled = is_update_enabled(db).await;
    let state = Arc::clone(shared_state());
    let Some(client) = client() else {
        return state.read().await.clone();
    };
    let updates_dir = updates_dir();
    let manifest_override = manifest_override_from_env();
    let mut next = check_and_stage_update(
        &client,
        &state,
        Check::now(enabled, true).await,
        manifest_override.as_deref(),
        &updates_dir,
        env!("CARGO_PKG_VERSION"),
    )
    .await;
    next.auto_update_enabled = enabled;
    let next = describe(next).await;
    *state.write().await = next.clone();
    next
}

/// Adds what only this computer knows: what the person has to do, and what it can go back to.
async fn describe(mut status: UpdateStatus) -> UpdateStatus {
    let memory = remember(|_| ()).await;
    if status.method == UpdateMethod::InApp {
        status.needs = current_install().and_then(|install| install.needs());
        status.back_to = memory.back_from(&status.current_version).map(str::to_owned);
    }
    status.held = memory
        .held
        .filter(|held| status.available_version.as_deref() == Some(held.version.as_str()));
    status
}

/// Whether the staged version is older than the running one: the person chose to go back.
pub(crate) fn is_going_back(status: &UpdateStatus) -> bool {
    status.state == UpdateStateKind::Ready
        && status
            .available_version
            .as_deref()
            .is_some_and(|next| is_newer_version(next, &status.current_version))
}

/// Installs a held version after all: the person asked for it.
pub(crate) async fn allow_held(db: &Arc<Mutex<Database>>) -> UpdateStatus {
    remember(|memory| memory.held = None).await;
    check_now(db).await
}

/// Downloads the version that ran before this one, to be installed on restart.
pub(crate) async fn go_back() -> Result<UpdateStatus, String> {
    let current = env!("CARGO_PKG_VERSION");
    let memory = remember(|_| ()).await;
    let before = memory
        .back_from(current)
        .ok_or("Noyce does not know an earlier version on this computer.")?;
    let install = current_install().ok_or("Noyce could not find its own app folder.")?;
    let (path, sha256) = fetch_release(before, install.kind).await?;
    let mut status = ready_status(current, before, &path, &sha256, &Utc::now().to_rfc3339());
    status = describe(status).await;
    *shared_state().write().await = status.clone();
    Ok(status)
}

/// Downloads and verifies one earlier release from its own signed manifest.
pub(crate) async fn fetch_release(
    version: &str,
    kind: InstallKind,
) -> Result<(PathBuf, String), String> {
    let client = client().ok_or("Noyce could not open a connection.")?;
    let manifest_override = manifest_override_from_env();
    let url = match &manifest_override {
        Some(url) => {
            let base = url.rsplit_once('/').map_or(url.as_str(), |(base, _)| base);
            format!("{base}/v{version}/latest.json")
        }
        None => {
            let brand = noyce_core::branding::branding().ok_or("The release page is unknown.")?;
            format!(
                "{}/releases/download/v{version}/latest.json",
                brand.releases_repository.trim_end_matches('/')
            )
        }
    };
    let manifest = fetch_manifest(&client, &url).await?;
    if manifest.version != version {
        return Err("The release page answered with another version.".into());
    }
    let (target, asset) = update_target(kind)
        .and_then(|target| {
            let asset = manifest.platforms.get(&target)?.clone();
            Some((target, asset))
        })
        .ok_or_else(|| {
            format!("Noyce {version} cannot be installed by the app here. Get it from the downloads page.")
        })?;
    let path = stage(
        &client,
        version,
        &target,
        &asset,
        manifest_override.as_deref(),
        &updates_dir(),
    )
    .await?;
    Ok((path, asset.sha256))
}

/// Reads the test-only manifest override, honouring it only for loopback hosts so the
/// release flow can never be redirected to an arbitrary origin (AGENTS.md invariant 4).
/// The update address on this computer that `NOYCE_UPDATE_MANIFEST_URL` names, for tests.
pub(crate) fn manifest_override_from_env() -> Option<String> {
    let raw = noyce_core::env::var("UPDATE_MANIFEST_URL").ok()?;
    loopback_url(&raw).map(str::to_owned)
}

/// `raw` when it is an address on this computer.
pub(crate) fn loopback_url(raw: &str) -> Option<&str> {
    let raw = raw.trim();
    let rest = raw
        .strip_prefix("http://")
        .or_else(|| raw.strip_prefix("https://"))?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    // With a name and password in front, what looks like the host is not the host.
    if authority.contains('@') {
        return None;
    }
    let host = if authority.starts_with('[') {
        authority.split_once(']').map_or("", |(name, _)| name)
    } else {
        authority.split(':').next().unwrap_or_default()
    };
    matches!(host, "127.0.0.1" | "localhost" | "[::1").then_some(raw)
}

pub(crate) async fn is_update_enabled(db: &Arc<Mutex<Database>>) -> bool {
    if !crate::prices::allowed() {
        return false;
    }
    let db = Arc::clone(db);
    tokio::task::spawn_blocking(move || {
        db.blocking_lock().get_auto_update_enabled().unwrap_or(true)
    })
    .await
    .unwrap_or(true)
}

fn default_manifest_url() -> Option<String> {
    noyce_core::branding::branding().map(|b| format!("{}/downloads/latest.json", b.base_url))
}

fn verify_asset_signature_with_key(
    version: &str,
    target: &str,
    asset: &UpdatePlatformAsset,
    key_hex: Option<&str>,
) -> Result<(), &'static str> {
    let Some(key_hex) = key_hex else {
        return Ok(());
    };
    match verify_manifest_asset_signature(version, target, asset, key_hex) {
        VersionSignatureStatus::Valid => Ok(()),
        VersionSignatureStatus::Missing => {
            tracing::warn!(
                version = %version,
                platform = target,
                "update asset is missing asset_signature; allowing for backward compatibility"
            );
            Ok(())
        }
        VersionSignatureStatus::Invalid => Err("Update asset signature invalid."),
    }
}

/// One update check: whether automatic updates are on, whether the person asked for it, how this
/// copy updates, its manifest entry, and a version not to install by itself.
#[derive(Debug, Clone)]
struct Check {
    enabled: bool,
    manual: bool,
    method: UpdateMethod,
    target: Option<String>,
    held: Option<HeldUpdate>,
}

impl Check {
    async fn now(enabled: bool, manual: bool) -> Self {
        Self {
            enabled,
            manual,
            method: current_method(),
            target: current_install().and_then(|install| update_target(install.kind)),
            held: remember(|_| ()).await.held,
        }
    }
}

/// Reads an update manifest and checks the signature of its version.
async fn fetch_manifest(client: &reqwest::Client, url: &str) -> Result<UpdateManifest, String> {
    let answer = client
        .get(url)
        .send()
        .await
        .map_err(|_| "Update server unreachable.")?;
    if !answer.status().is_success() {
        return Err(format!(
            "Manifest request returned HTTP {}",
            answer.status().as_u16()
        ));
    }
    let bytes = match answer.bytes().await {
        Ok(bytes) if bytes.len() <= MAX_MANIFEST_BYTES => bytes,
        _ => return Err("Invalid update manifest size.".into()),
    };
    let manifest: UpdateManifest =
        serde_json::from_slice(&bytes).map_err(|_| "Malformed update manifest.")?;
    if let Some(key_hex) = configured_update_public_key() {
        match verify_manifest_version_signature(&manifest, &key_hex) {
            VersionSignatureStatus::Valid => {}
            VersionSignatureStatus::Missing => {
                tracing::warn!(
                    version = %manifest.version,
                    "update manifest is missing version_signature; allowing for backward compatibility"
                );
            }
            VersionSignatureStatus::Invalid => {
                return Err("Update manifest version signature invalid.".into());
            }
        }
    }
    Ok(manifest)
}

/// Downloads `asset` into the updates folder and verifies it; one already there is used again.
async fn stage(
    client: &reqwest::Client,
    version: &str,
    target: &str,
    asset: &UpdatePlatformAsset,
    manifest_override: Option<&str>,
    updates_dir: &Path,
) -> Result<PathBuf, String> {
    verify_asset_signature_with_key(
        version,
        target,
        asset,
        configured_update_public_key().as_deref(),
    )?;
    if !url_is_trusted(&asset.url, manifest_override) {
        return Err("Update asset URL rejected.".into());
    }
    let filename = safe_asset_filename(&asset.url, asset.file_name.as_deref())
        .ok_or("Unsafe installer file name.")?;
    let dest_dir = updates_dir.join(format!("v{version}"));
    let dest_path = dest_dir.join(&filename);
    if let Ok(existing) = tokio::fs::read(&dest_path).await
        && verify_downloaded_bytes(&existing, &asset.sha256, asset.signature.as_deref())
    {
        return Ok(dest_path);
    }
    let answer = match client.get(&asset.url).send().await {
        Ok(answer) if answer.status().is_success() => answer,
        _ => return Err("Failed to download update package.".into()),
    };
    let bytes = match answer.bytes().await {
        Ok(bytes) if !bytes.is_empty() && bytes.len() <= MAX_INSTALLER_BYTES => bytes,
        _ => return Err("Downloaded package size invalid.".into()),
    };
    if !verify_downloaded_bytes(&bytes, &asset.sha256, asset.signature.as_deref()) {
        return Err("Update signature or checksum verification failed.".into());
    }
    if tokio::fs::create_dir_all(&dest_dir).await.is_err() {
        return Err("Could not prepare update directory.".into());
    }
    let part_path = dest_dir.join(format!("{filename}.part"));
    if let Err(error) = async {
        tokio::fs::write(&part_path, &bytes).await?;
        tokio::fs::rename(&part_path, &dest_path).await
    }
    .await
    {
        let _ = tokio::fs::remove_file(&part_path).await;
        return Err(if error.kind() == std::io::ErrorKind::StorageFull {
            "There is not enough free disk space for the update.".into()
        } else {
            "Could not save verified installer.".into()
        });
    }
    Ok(dest_path)
}

/// Removes the downloads of versions other than `keep`: each holds a whole installer.
async fn remove_old_downloads(updates_dir: &Path, keep: &[&str]) {
    let Ok(mut entries) = tokio::fs::read_dir(updates_dir).await else {
        return;
    };
    while let Ok(Some(entry)) = entries.next_entry().await {
        let name = entry.file_name();
        if name
            .to_str()
            .and_then(|name| name.strip_prefix('v'))
            .is_some_and(|version| {
                noyce_core::update::parse_stable_semver(version).is_some()
                    && !keep.contains(&version)
            })
        {
            let _ = tokio::fs::remove_dir_all(entry.path()).await;
        }
    }
}

async fn check_and_stage_update(
    client: &reqwest::Client,
    state: &Arc<RwLock<UpdateStatus>>,
    check: Check,
    manifest_override: Option<&str>,
    updates_dir: &Path,
    current_version: &str,
) -> UpdateStatus {
    if !check.enabled && !check.manual {
        return with_method(UpdateStatus::initial(current_version, false), check.method);
    }
    let now = Utc::now().to_rfc3339();
    // Every failure keeps saying how this copy updates.
    let fail_open = |current: &str, at: &str, message: &str| {
        with_method(fail_open(current, at, message), check.method)
    };
    let Some(manifest_url) = manifest_override
        .map(str::to_owned)
        .or_else(default_manifest_url)
    else {
        return fail_open(current_version, &now, "Update manifest URL is unavailable.");
    };

    let manifest = match fetch_manifest(client, &manifest_url).await {
        Ok(manifest) => manifest,
        Err(message) => return fail_open(current_version, &now, &message),
    };

    // Adopt a republished relay URL on every successful fetch, even when this desktop is
    // already up to date, so a relay migration doesn't need a new release to reach it. A
    // manifest older than this build (the site not yet redeployed for this release) still
    // names the relay of an earlier release, so it never overrides the one bundled here.
    crate::remote::set_manifest_relay_url(
        manifest
            .remote_relay_url
            .clone()
            .filter(|_| manifest_relay_applies(current_version, &manifest.version)),
    );

    if !is_newer_version(current_version, &manifest.version) {
        return with_method(
            UpdateStatus {
                last_checked_at: Some(now),
                ..UpdateStatus::initial(current_version, true)
            },
            check.method,
        );
    }

    // Only an in-app install downloads an installer; npm and download-page installs are told
    // the version and how to get it.
    if check.method != UpdateMethod::InApp {
        return available_status(current_version, &manifest.version, &now, check.method);
    }
    // No installer for this platform in the manifest: the newer version is still real, so
    // point at the downloads page rather than reporting this copy as current.
    let Some((target, asset)) = check
        .target
        .as_deref()
        .and_then(|target| manifest.platforms.get(target).map(|asset| (target, asset)))
    else {
        return available_status(
            current_version,
            &manifest.version,
            &now,
            UpdateMethod::Download,
        );
    };
    let available = available_status(current_version, &manifest.version, &now, check.method);
    // Asked by hand with automatic updates off, or a version the person went back from or that
    // did not start: report it, download nothing.
    if !check.enabled
        || check
            .held
            .as_ref()
            .is_some_and(|held| held.version == manifest.version)
    {
        return available;
    }
    let mut downloading = available;
    downloading.state = UpdateStateKind::Downloading;
    *state.write().await = downloading;
    match stage(
        client,
        &manifest.version,
        target,
        asset,
        manifest_override,
        updates_dir,
    )
    .await
    {
        Ok(path) => {
            remove_old_downloads(updates_dir, &[&manifest.version, current_version]).await;
            ready_status(
                current_version,
                &manifest.version,
                &path,
                &asset.sha256,
                &now,
            )
        }
        Err(message) => fail_open(current_version, &now, &message),
    }
}

fn configured_update_public_key() -> Option<String> {
    // An embedded key cannot be removed or replaced by the runtime environment.
    // Preserve malformed embedded values so verification fails closed for installation.
    // black_box keeps the key as one string in the binary, which the release check searches for:
    // without it the x86_64 macOS build copied it as 8-byte instruction immediates and dropped the text.
    std::hint::black_box(
        option_env!("NOYCE_UPDATE_PUBLIC_KEY").or(option_env!("GNOMCODE_UPDATE_PUBLIC_KEY")),
    )
    .map(str::to_owned)
    .or_else(|| {
        noyce_core::env::var("UPDATE_PUBLIC_KEY")
            .ok()
            .filter(|k| !k.trim().is_empty())
    })
}

fn verify_downloaded_bytes(bytes: &[u8], sha256: &str, signature: Option<&str>) -> bool {
    if !verify_sha256_hex(bytes, sha256) {
        return false;
    }
    if let Some(key_hex) = configured_update_public_key() {
        let Some(sig_hex) = signature else {
            return false;
        };
        if !verify_ed25519_hex(bytes, sig_hex, &key_hex) {
            return false;
        }
    }
    true
}

fn url_is_trusted(url: &str, manifest_override: Option<&str>) -> bool {
    if let Some(over) = manifest_override
        && let Some((scheme, rest)) = over.split_once("://")
        && let Some(host) = rest.split('/').next()
        && url.starts_with(&format!("{scheme}://{host}/"))
    {
        return !url.contains('@') && !url.contains("..");
    }
    let Some(brand) = noyce_core::branding::branding() else {
        return false;
    };
    let downloads = format!("{}/downloads", brand.base_url);
    let releases = format!("{}/releases", brand.releases_repository);
    let allowed = [
        downloads.as_str(),
        releases.as_str(),
        "https://objects.githubusercontent.com",
        "https://release-assets.githubusercontent.com",
    ];
    is_allowed_release_url(url, &allowed)
}

fn ready_status(
    current_version: &str,
    available_version: &str,
    path: &Path,
    sha256: &str,
    checked_at: &str,
) -> UpdateStatus {
    UpdateStatus {
        state: UpdateStateKind::Ready,
        downloaded_path: Some(path.to_string_lossy().into_owned()),
        sha256: Some(sha256.to_ascii_lowercase()),
        ..available_status(
            current_version,
            available_version,
            checked_at,
            UpdateMethod::InApp,
        )
    }
}

fn fail_open(current_version: &str, checked_at: &str, message: &str) -> UpdateStatus {
    tracing::warn!("update check failed open: {message}");
    UpdateStatus {
        state: UpdateStateKind::Error,
        last_checked_at: Some(checked_at.to_owned()),
        last_error: Some(message.to_owned()),
        ..UpdateStatus::initial(current_version, true)
    }
}

/// Whether a manifest's relay URL may replace the bundled one: only when the manifest is
/// for this version or a newer one.
fn manifest_relay_applies(current_version: &str, manifest_version: &str) -> bool {
    !is_newer_version(manifest_version, current_version)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Router, routing::get};
    use noyce_core::update::{AUR_UPDATE_COMMAND, HOMEBREW_UPDATE_COMMAND, NPM_UPDATE_COMMAND};
    use serde_json::json;
    use sha2::{Digest, Sha256};

    fn background(enabled: bool, method: UpdateMethod) -> Check {
        Check {
            enabled,
            manual: false,
            method,
            target: platform_target(std::env::consts::OS, std::env::consts::ARCH)
                .map(str::to_owned),
            held: None,
        }
    }

    #[test]
    fn install_method_comes_from_where_the_binary_lives() {
        let method = |os: &str, path: &str| update_method_for(os, Some(Path::new(path)));
        assert_eq!(
            method(
                "linux",
                "/usr/lib/node_modules/@noycedev/cli-linux-x64/bin/noyce"
            ),
            UpdateMethod::Npm
        );
        // Homebrew on Apple silicon, Intel macOS and Linux, and a custom prefix. The real
        // path is what counts; the `bin/noyce` and `opt/noyce` links resolve into the Cellar.
        for cellar in [
            "/opt/homebrew/Cellar/noyce/2.3.2/libexec/noyce",
            "/usr/local/Cellar/noyce/2.3.2/libexec/noyce",
            "/home/linuxbrew/.linuxbrew/Cellar/noyce/2.3.2/libexec/noyce",
            "/home/a/.linuxbrew/Cellar/noyce/2.3.2/libexec/noyce",
        ] {
            let os = if cellar.starts_with("/home") {
                "linux"
            } else {
                "macos"
            };
            assert_eq!(method(os, cellar), UpdateMethod::Homebrew, "{cellar}");
        }
        // npm under Homebrew's node is still npm; a Cellar of another formula is not Homebrew.
        assert_eq!(
            method(
                "macos",
                "/opt/homebrew/lib/node_modules/@noycedev/cli-darwin-arm64/bin/noyce"
            ),
            UpdateMethod::Npm
        );
        assert_eq!(
            method("macos", "/opt/homebrew/Cellar/other/1.0/bin/noyce"),
            UpdateMethod::Cli
        );
        // A link that was not resolved reads as what it is: a plain copy on PATH.
        assert_eq!(
            method("macos", "/opt/homebrew/bin/noyce"),
            UpdateMethod::Cli
        );
        assert_eq!(
            method("linux", "/usr/lib/noyce-bin/noyce"),
            UpdateMethod::Aur
        );
        // Only the folder the package installs to: a checkout named noyce-bin is a plain copy.
        assert_eq!(
            method("linux", "/home/a/src/noyce-bin/target/release/noyce"),
            UpdateMethod::Cli
        );
        assert_eq!(
            method(
                "macos",
                "/Applications/Noyce.app/Contents/Resources/bin/noyce"
            ),
            UpdateMethod::InApp
        );
        assert_eq!(
            method("linux", "/usr/lib/noyce-desktop/resources/bin/noyce"),
            UpdateMethod::InApp
        );
        assert_eq!(
            method("linux", "/home/a/.local/bin/noyce"),
            UpdateMethod::Cli
        );
        assert_eq!(update_method_for("linux", None), UpdateMethod::Download);
        assert_eq!(update_method_for("windows", None), UpdateMethod::Download);
        // Path parsing follows the host OS, so Windows paths are checked on Windows.
        if cfg!(windows) {
            assert_eq!(
                method(
                    "windows",
                    r"C:\Users\a\AppData\Roaming\npm\node_modules\@noycedev\cli-win32-x64\bin\noyce.exe"
                ),
                UpdateMethod::Npm
            );
            // Setup, Scoop and winget all install here and update in the app.
            for desktop in [
                r"C:\Users\a\AppData\Local\Programs\Noyce\resources\bin\noyce.exe",
                r"\\?\C:\Users\a\AppData\Local\Programs\Noyce\resources\bin\noyce.exe",
            ] {
                assert_eq!(method("windows", desktop), UpdateMethod::InApp, "{desktop}");
            }
            // A standalone CLI has no app to run the installer, so it replaces itself.
            assert_eq!(
                method("windows", r"C:\Tools\noyce\noyce.exe"),
                UpdateMethod::Cli
            );
        } else {
            assert_eq!(
                method("windows", "/c/Noyce/resources/bin/noyce.exe"),
                UpdateMethod::InApp
            );
            assert_eq!(
                method("windows", "/c/Tools/noyce/noyce.exe"),
                UpdateMethod::Cli
            );
        }
    }

    #[test]
    fn package_manager_installs_carry_their_update_command() {
        let command = |method| with_method(UpdateStatus::initial("1.0.0", true), method);
        for (method, expected) in [
            (UpdateMethod::Npm, NPM_UPDATE_COMMAND),
            (UpdateMethod::Homebrew, HOMEBREW_UPDATE_COMMAND),
            (UpdateMethod::Aur, AUR_UPDATE_COMMAND),
        ] {
            let status = command(method);
            assert_eq!(status.update_command.as_deref(), Some(expected));
            assert!(status.update_url.is_none());
        }
        assert_eq!(HOMEBREW_UPDATE_COMMAND, "brew upgrade noyce");
        let page = command(UpdateMethod::Download);
        assert!(page.update_command.is_none());
        assert!(page.update_url.is_some());
        let app = command(UpdateMethod::InApp);
        assert!(app.update_command.is_none() && app.update_url.is_none());
    }

    #[cfg(unix)]
    #[test]
    fn current_method_reads_the_real_path_behind_a_homebrew_link() {
        let dir = tempfile::tempdir().expect("temp dir");
        let cellar = dir
            .path()
            .join("Cellar")
            .join("noyce")
            .join("2.3.2")
            .join("libexec");
        std::fs::create_dir_all(&cellar).expect("cellar");
        std::fs::write(cellar.join("noyce"), b"").expect("binary");
        let bin = dir.path().join("bin");
        std::fs::create_dir_all(&bin).expect("bin");
        std::os::unix::fs::symlink(cellar.join("noyce"), bin.join("noyce")).expect("link");
        assert_eq!(
            update_method_for_exe("macos", Some(&bin.join("noyce"))),
            UpdateMethod::Homebrew
        );
        assert_eq!(
            update_method_for_exe("macos", Some(&dir.path().join("missing"))),
            UpdateMethod::Cli
        );
    }

    /// Serves `/latest.json` naming `version` with an installer for this machine's platform,
    /// and counts installer downloads.
    async fn manifest_server(
        version: &'static str,
        with_this_platform: bool,
    ) -> (
        String,
        Arc<std::sync::atomic::AtomicUsize>,
        tokio::task::JoinHandle<()>,
    ) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let base = format!(
            "http://127.0.0.1:{}",
            listener.local_addr().expect("addr").port()
        );
        let installer = b"MZ-installer";
        let sha: String = Sha256::digest(installer)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let target =
            platform_target(std::env::consts::OS, std::env::consts::ARCH).unwrap_or("linux-x64");
        let key = if with_this_platform {
            target
        } else {
            "none-such"
        };
        let manifest = json!({
            "version": version,
            "platforms": { key: { "url": format!("{base}/Noyce-Setup.exe"), "sha256": sha } }
        });
        let downloads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = Arc::clone(&downloads);
        let app = Router::new()
            .route(
                "/latest.json",
                get(move || {
                    let manifest = manifest.clone();
                    async move { axum::Json(manifest) }
                }),
            )
            .route(
                "/Noyce-Setup.exe",
                get(move || {
                    counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    async move { installer.as_slice() }
                }),
            );
        let server = tokio::spawn(async move { axum::serve(listener, app).await.expect("serve") });
        (format!("{base}/latest.json"), downloads, server)
    }

    #[tokio::test]
    async fn npm_and_download_page_installs_hear_of_a_newer_version_without_downloading() {
        let (url, downloads, server) = manifest_server("9.9.9", true).await;
        let client = reqwest::Client::new();
        let temp = tempfile::tempdir().expect("tempdir");
        let state = Arc::new(RwLock::new(UpdateStatus::initial("2.0.0", true)));

        let npm = check_and_stage_update(
            &client,
            &state,
            background(true, UpdateMethod::Npm),
            Some(&url),
            temp.path(),
            "2.0.0",
        )
        .await;
        assert_eq!(npm.state, UpdateStateKind::Available);
        assert_eq!(npm.available_version.as_deref(), Some("9.9.9"));
        assert_eq!(npm.method, UpdateMethod::Npm);
        assert_eq!(npm.update_command.as_deref(), Some(NPM_UPDATE_COMMAND));
        assert!(npm.downloaded_path.is_none());

        let page = check_and_stage_update(
            &client,
            &state,
            background(true, UpdateMethod::Download),
            Some(&url),
            temp.path(),
            "2.0.0",
        )
        .await;
        assert_eq!(page.state, UpdateStateKind::Available);
        assert_eq!(page.method, UpdateMethod::Download);
        assert!(
            page.update_url
                .as_deref()
                .is_some_and(|u| u.ends_with("/downloads"))
        );
        assert!(page.downloaded_path.is_none());

        assert_eq!(downloads.load(std::sync::atomic::Ordering::SeqCst), 0);
        assert!(
            std::fs::read_dir(temp.path())
                .expect("dir")
                .next()
                .is_none(),
            "nothing is staged"
        );
        server.abort();
    }

    #[tokio::test]
    async fn up_to_date_only_after_the_manifest_says_so() {
        let (url, _, server) = manifest_server("2.0.0", false).await;
        let client = reqwest::Client::new();
        let temp = tempfile::tempdir().expect("tempdir");
        let state = Arc::new(RwLock::new(UpdateStatus::initial("2.0.0", true)));
        for method in [
            UpdateMethod::InApp,
            UpdateMethod::Npm,
            UpdateMethod::Download,
        ] {
            let status = check_and_stage_update(
                &client,
                &state,
                background(true, method),
                Some(&url),
                temp.path(),
                "2.0.0",
            )
            .await;
            assert_eq!(status.state, UpdateStateKind::UpToDate);
            assert!(status.last_checked_at.is_some());
            assert_eq!(status.method, method);
        }
        // An unreachable server is an error, never "up to date".
        let offline = check_and_stage_update(
            &client,
            &state,
            background(true, UpdateMethod::Npm),
            Some("http://127.0.0.1:9/latest.json"),
            temp.path(),
            "2.0.0",
        )
        .await;
        assert_eq!(offline.state, UpdateStateKind::Error);
        assert_eq!(offline.method, UpdateMethod::Npm);
        server.abort();
    }

    #[tokio::test]
    async fn an_in_app_install_with_no_installer_for_its_platform_is_sent_to_the_downloads_page() {
        let (url, downloads, server) = manifest_server("9.9.9", false).await;
        let client = reqwest::Client::new();
        let temp = tempfile::tempdir().expect("tempdir");
        let state = Arc::new(RwLock::new(UpdateStatus::initial("2.0.0", true)));
        let status = check_and_stage_update(
            &client,
            &state,
            background(true, UpdateMethod::InApp),
            Some(&url),
            temp.path(),
            "2.0.0",
        )
        .await;
        assert_eq!(status.state, UpdateStateKind::Available);
        assert_eq!(status.available_version.as_deref(), Some("9.9.9"));
        assert_eq!(status.method, UpdateMethod::Download);
        assert!(status.update_url.is_some());
        assert_eq!(downloads.load(std::sync::atomic::Ordering::SeqCst), 0);
        server.abort();
    }

    #[tokio::test]
    async fn a_manual_check_with_automatic_updates_off_reports_but_never_downloads() {
        let (url, downloads, server) = manifest_server("9.9.9", true).await;
        let client = reqwest::Client::new();
        let temp = tempfile::tempdir().expect("tempdir");
        let state = Arc::new(RwLock::new(UpdateStatus::initial("2.0.0", false)));
        let manual = Check {
            manual: true,
            ..background(false, UpdateMethod::InApp)
        };
        let status =
            check_and_stage_update(&client, &state, manual, Some(&url), temp.path(), "2.0.0").await;
        assert_eq!(status.state, UpdateStateKind::Available);
        assert_eq!(status.method, UpdateMethod::InApp);
        assert!(status.downloaded_path.is_none());
        assert_eq!(downloads.load(std::sync::atomic::Ordering::SeqCst), 0);
        server.abort();
    }

    #[test]
    fn an_older_manifest_never_replaces_the_bundled_relay() {
        assert!(!manifest_relay_applies("2.0.0", "1.5.0"));
        assert!(manifest_relay_applies("2.0.0", "2.0.0"));
        assert!(manifest_relay_applies("2.0.0", "2.1.0"));
    }

    // RFC 8032 test vector 1: public key and signature only, no private key.
    #[test]
    #[ignore = "requires NOYCE_UPDATE_PUBLIC_KEY at build time; see docs/release-signing.md"]
    fn embedded_key_requires_signature_despite_runtime_override() {
        let public_key = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a";
        assert_eq!(option_env!("NOYCE_UPDATE_PUBLIC_KEY"), Some(public_key));
        let sha = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        let signature = concat!(
            "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e06522490155",
            "5fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b"
        );
        assert!(!verify_downloaded_bytes(b"", sha, None));
        assert!(verify_downloaded_bytes(b"", sha, Some(signature)));
        assert!(!verify_downloaded_bytes(b"", sha, Some(&"0".repeat(128))));
        assert!(!verify_downloaded_bytes(b"tampered", sha, Some(signature)));
    }

    #[test]
    fn verify_asset_signature_with_key_rejects_invalid_and_allows_missing() {
        let public_key = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a";
        let mut asset = UpdatePlatformAsset {
            url: "https://noyce.dev/downloads/Noyce-Setup.exe".into(),
            sha256: "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855".into(),
            signature: None,
            asset_signature: None,
            file_name: Some("Noyce-Setup.exe".into()),
        };
        assert!(
            verify_asset_signature_with_key("2.1.2", "win32-x64", &asset, Some(public_key)).is_ok()
        );
        asset.asset_signature = Some("0".repeat(128));
        assert_eq!(
            verify_asset_signature_with_key("2.1.2", "win32-x64", &asset, Some(public_key)),
            Err("Update asset signature invalid.")
        );
    }

    #[test]
    fn manifest_override_accepts_only_loopback_hosts() {
        assert!(loopback_url("http://127.0.0.1:8080/latest.json").is_some());
        assert!(loopback_url("http://localhost/latest.json").is_some());
        assert!(loopback_url("http://[::1]:9/latest.json").is_some());
        assert!(loopback_url("https://evil.example/latest.json").is_none());
        assert!(loopback_url("http://127.0.0.1.evil.example/latest.json").is_none());
        assert!(loopback_url("http://127.0.0.1:80@evil.example/latest.json").is_none());
        assert!(loopback_url("http://127.0.0.1?@evil.example/latest.json").is_some());
        assert!(loopback_url("file:///etc/passwd").is_none());
    }

    #[tokio::test]
    async fn downloads_verifies_sha256_stages_installer_and_fails_open_on_tamper() {
        let installer_bytes = b"MZ-verified-setup-binary";
        let digest = Sha256::digest(installer_bytes);
        let valid_sha: String = digest.iter().map(|b| format!("{b:02x}")).collect();
        let target =
            platform_target(std::env::consts::OS, std::env::consts::ARCH).expect("supported OS");

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let base = format!("http://127.0.0.1:{port}");

        let valid_sha_clone = valid_sha.clone();
        let base_clone = base.clone();
        let app = Router::new()
            .route(
                "/good.json",
                get(move || {
                    let sha = valid_sha_clone.clone();
                    let url = format!("{base_clone}/Noyce-Setup.exe");
                    async move {
                        axum::Json(json!({
                            "version": "9.9.9",
                            "platforms": {
                                target: { "url": url, "sha256": sha }
                            }
                        }))
                    }
                }),
            )
            .route(
                "/bad.json",
                get({
                    let url = format!("{base}/Noyce-Setup.exe");
                    move || async move {
                        axum::Json(json!({
                            "version": "9.9.9",
                            "platforms": {
                                target: { "url": url, "sha256": "0".repeat(64) }
                            }
                        }))
                    }
                }),
            )
            .route(
                "/Noyce-Setup.exe",
                get(|| async { installer_bytes.as_slice() }),
            );

        let server = tokio::spawn(async move { axum::serve(listener, app).await.expect("serve") });
        let client = reqwest::Client::new();
        let temp = tempfile::tempdir().expect("tempdir");
        let state = Arc::new(RwLock::new(UpdateStatus::initial("0.9.4", true)));

        // Opted-out returns Disabled without downloading.
        let disabled = check_and_stage_update(
            &client,
            &state,
            background(false, UpdateMethod::InApp),
            Some(&format!("{base}/good.json")),
            temp.path(),
            "0.9.4",
        )
        .await;
        assert_eq!(disabled.state, UpdateStateKind::Disabled);

        // Tampered hash fails open without leaving staged binary.
        let tampered = check_and_stage_update(
            &client,
            &state,
            background(true, UpdateMethod::InApp),
            Some(&format!("{base}/bad.json")),
            temp.path(),
            "0.9.4",
        )
        .await;
        assert_eq!(tampered.state, UpdateStateKind::Error);
        assert!(tampered.downloaded_path.is_none());

        // Valid manifest stages verified file cleanly.
        let ready = check_and_stage_update(
            &client,
            &state,
            background(true, UpdateMethod::InApp),
            Some(&format!("{base}/good.json")),
            temp.path(),
            "0.9.4",
        )
        .await;
        if option_env!("NOYCE_UPDATE_PUBLIC_KEY").is_some()
            || option_env!("GNOMCODE_UPDATE_PUBLIC_KEY").is_some()
            || noyce_core::env::var("UPDATE_PUBLIC_KEY").is_ok_and(|key| !key.trim().is_empty())
        {
            // A release key embedded at build time requires a signature this unsigned
            // fixture cannot carry; the embedded-key regression covers that path.
            assert_eq!(ready.state, UpdateStateKind::Error);
            assert!(ready.downloaded_path.is_none());
            server.abort();
            return;
        }
        assert_eq!(ready.state, UpdateStateKind::Ready, "{ready:?}");
        assert_eq!(ready.available_version.as_deref(), Some("9.9.9"));
        let staged = std::path::PathBuf::from(ready.downloaded_path.expect("staged path"));
        assert!(staged.exists());
        assert_eq!(
            tokio::fs::read(&staged).await.expect("read"),
            installer_bytes
        );

        server.abort();
    }
}

//! Pure domain logic for one-button always-on headless Remote setup over SSH (#765).
//!
//! Pure sync module: no I/O, no async, no network calls. Covers host probe parsing,
//! release checksum verification, OS service selection (Linux systemd user service + linger,
//! macOS launchd, Windows scheduled task, and tmux fallback), step planning, script
//! generation, teardown, and status parsing.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::update::parse_stable_semver;

/// Default downloads base URL for release archives and `SHA256SUMS-v<version>.txt`.
pub const DEFAULT_DOWNLOADS_BASE_URL: &str = "https://noyce.dev/downloads";

/// Marker separating structured probe output from remote shell login banners.
pub const PROBE_MARKER: &str = "\u{1e}NOYCE-ALWAYS-ON-PROBE\u{1e}";

/// Marker separating structured status output from remote shell login banners.
pub const STATUS_MARKER: &str = "\u{1e}NOYCE-ALWAYS-ON-STATUS\u{1e}";

/// Marker separating structured OAuth start output from remote shell login banners.
pub const OAUTH_MARKER: &str = "\u{1e}NOYCE-ALWAYS-ON-OAUTH\u{1e}";

/// Marker separating structured OAuth finish output from remote shell login banners.
pub const FINISH_MARKER: &str = "\u{1e}NOYCE-ALWAYS-ON-FINISH\u{1e}";

/// Linux systemd user unit filename installed under `~/.config/systemd/user/`.
pub const SYSTEMD_UNIT_NAME: &str = "noyce.service";

/// macOS launchd agent label installed under `~/Library/LaunchAgents/`.
pub const LAUNCHD_LABEL: &str = "dev.noyce.headless";

/// Windows Scheduled Task name created for the headless daemon.
pub const WINDOWS_TASK_NAME: &str = "NoyceHeadlessDaemon";

/// Detached tmux session name used when no OS service manager is available.
pub const TMUX_SESSION_NAME: &str = "noyce-headless";

/// Target operating system detected on an SSH machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemotePlatform {
    /// Linux host.
    Linux,
    /// macOS (Darwin) host.
    Macos,
    /// Windows host.
    Windows,
}

impl RemotePlatform {
    /// Stable lowercase identifier.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Linux => "linux",
            Self::Macos => "macos",
            Self::Windows => "windows",
        }
    }

    /// Parses a platform string from `uname -s` or Windows probes.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        let lower = raw.trim().to_ascii_lowercase();
        if lower.starts_with("linux") {
            Some(Self::Linux)
        } else if lower.starts_with("darwin") || lower == "macos" {
            Some(Self::Macos)
        } else if lower.starts_with("windows")
            || lower.starts_with("mingw")
            || lower.starts_with("msys")
            || lower.starts_with("cygwin")
        {
            Some(Self::Windows)
        } else {
            None
        }
    }
}

/// CPU architecture detected on an SSH machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteArch {
    /// 64-bit x86 (`x86_64` / `amd64`).
    X86_64,
    /// 64-bit ARM (`aarch64` / `arm64`).
    Aarch64,
}

impl RemoteArch {
    /// Release-artifact architecture tag.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::X86_64 => "x86_64",
            Self::Aarch64 => "aarch64",
        }
    }

    /// Parses an architecture string from `uname -m` or Windows `PROCESSOR_ARCHITECTURE`.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "x86_64" | "amd64" | "x64" => Some(Self::X86_64),
            "aarch64" | "arm64" => Some(Self::Aarch64),
            _ => None,
        }
    }
}

/// Service mechanism selected to keep `noyce daemon --headless` alive on the remote machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceKind {
    /// Linux `systemd --user` service (with `loginctl enable-linger` when available).
    SystemdUser,
    /// macOS `launchd` LaunchAgent (`~/Library/LaunchAgents/dev.noyce.headless.plist`).
    Launchd,
    /// Windows Scheduled Task (`NoyceHeadlessDaemon`).
    WindowsScheduledTask,
    /// Detached `tmux` session fallback (survives logouts, not reboots).
    TmuxFallback,
}

impl ServiceKind {
    /// Stable wire identifier.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SystemdUser => "systemd",
            Self::Launchd => "launchd",
            Self::WindowsScheduledTask => "scheduled_task",
            Self::TmuxFallback => "tmux",
        }
    }

    /// Parses a stored or probed service kind.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "systemd" | "systemd_user" => Some(Self::SystemdUser),
            "launchd" => Some(Self::Launchd),
            "scheduled_task" | "windows_scheduled_task" => Some(Self::WindowsScheduledTask),
            "tmux" | "tmux_fallback" => Some(Self::TmuxFallback),
            _ => None,
        }
    }

    /// Human-readable label for UI and plans.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::SystemdUser => "systemd user service",
            Self::Launchd => "launchd agent",
            Self::WindowsScheduledTask => "Windows scheduled task",
            Self::TmuxFallback => "tmux session",
        }
    }

    /// Whether this service survives a full reboot of the machine.
    #[must_use]
    pub const fn survives_reboot(self) -> bool {
        !matches!(self, Self::TmuxFallback)
    }
}

/// How the matching Noyce binary is installed on the remote machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallMethod {
    /// Download official release archive and verify against `SHA256SUMS-v<version>.txt`.
    ReleaseArchive,
    /// Install matching version via `npm install -g @noycedev/cli@<version>`.
    Npm,
}

impl InstallMethod {
    /// Stable wire identifier.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ReleaseArchive => "release_archive",
            Self::Npm => "npm",
        }
    }

    /// Parses a stored install method.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "release_archive" => Some(Self::ReleaseArchive),
            "npm" => Some(Self::Npm),
            _ => None,
        }
    }
}

/// Lifecycle state shown on an SSH machine card for always-on Remote.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlwaysOnRunState {
    /// Not set up on this machine.
    #[default]
    NotConfigured,
    /// Daemon is installed and running; waiting for the one-time OAuth code to complete sign-in.
    AwaitingSignIn,
    /// Headless daemon is running and enrolled for Remote.
    Running,
    /// Installed/managed by Noyce, but service or daemon is currently stopped or unenrolled.
    Stopped,
    /// Last check or setup step hit an error.
    Error,
}

/// Capabilities probed from the remote SSH machine before planning always-on setup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostProbe {
    /// Detected OS.
    pub platform: RemotePlatform,
    /// Detected CPU architecture.
    pub arch: RemoteArch,
    /// Whether `systemctl --user` is reachable on this host.
    pub has_systemctl_user: bool,
    /// Whether `loginctl` is installed on this host.
    pub has_loginctl: bool,
    /// Whether `launchctl` is available on macOS.
    pub has_launchctl: bool,
    /// Whether `schtasks` is available on Windows.
    pub has_schtasks: bool,
    /// Whether `tmux` is installed.
    pub has_tmux: bool,
    /// Whether `curl` is installed (or `Invoke-WebRequest` on Windows).
    pub has_curl: bool,
    /// Whether `sha256sum` / `shasum` (or `Get-FileHash` on Windows) is available.
    pub has_sha256: bool,
    /// Whether `npm` is installed.
    pub has_npm: bool,
    /// Path to an existing `noyce` binary if already present on the host.
    pub existing_noyce_path: Option<String>,
    /// Version reported by the existing `noyce --version` (semver only, e.g. `2.4.1`).
    pub existing_noyce_version: Option<String>,
    /// Whether the remote daemon already has an active signed-in session.
    pub already_signed_in: bool,
}

/// One transparent step displayed in the confirmation dialog before setup runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlwaysOnStep {
    /// Stable step key (`install`, `service`, `sign_in`, `enroll`, `sign_in_sync`).
    pub id: String,
    /// Short imperative title shown in the confirmation list.
    pub title: String,
    /// Plain-English explanation of what this step touches on the machine.
    pub detail: String,
}

/// Complete setup plan produced from a [`HostProbe`] and the desktop's version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlwaysOnPlan {
    /// Target Noyce version matching this desktop.
    pub version: String,
    /// Detected remote OS.
    pub platform: RemotePlatform,
    /// Detected remote CPU architecture.
    pub arch: RemoteArch,
    /// How the matching binary will be installed (or reused when already matching).
    pub install_method: InstallMethod,
    /// Whether the exact matching version is already installed on the host.
    pub already_installed: bool,
    /// Service manager chosen for the host.
    pub service_kind: ServiceKind,
    /// Optional caveat (for example, tmux fallback not surviving reboots or missing loginctl).
    pub service_note: Option<String>,
    /// Whether the remote machine is already signed in to a Noyce account.
    pub already_signed_in: bool,
    /// Whether agent sign-in sync will also be enabled for this machine.
    pub include_sign_in_sync: bool,
    /// Ordered steps listed in the single confirmation dialog.
    pub steps: Vec<AlwaysOnStep>,
}

/// Parsed live status from running [`status_script`] over SSH.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteAlwaysOnStatus {
    /// Computed overall state.
    pub state: AlwaysOnRunState,
    /// Installed Noyce version if found.
    pub version: Option<String>,
    /// Remote host's 32-char hex desktop ID in the Noyce account, if enrolled.
    pub desktop_id: Option<String>,
    /// Service mechanism detected or managed.
    pub service_kind: Option<ServiceKind>,
    /// Whether the configured service unit/task/tmux session is active.
    pub service_active: bool,
    /// Whether `noyce daemon` answered on its loopback port.
    pub daemon_running: bool,
    /// Whether the remote machine has an active Noyce account session.
    pub signed_in: bool,
    /// Whether Remote enrollment (`account_access` / `remote_enabled`) is active.
    pub enrolled: bool,
    /// Whether `loginctl` linger is enabled (Linux only).
    pub linger_enabled: bool,
    /// Whether Noyce installed the binary (so Turn off can remove it safely).
    pub installed_by_noyce: bool,
    /// How Noyce installed the binary, if managed.
    pub install_method: Option<InstallMethod>,
    /// Installed binary path, if known.
    pub install_path: Option<String>,
    /// Last seen RFC 3339 timestamp (verified check or account heartbeat).
    pub last_seen: Option<String>,
    /// When this status snapshot was gathered (RFC 3339).
    pub checked_at: Option<String>,
}

/// Outcome parsed from [`oauth_start_script`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OAuthStartOutcome {
    /// The remote daemon is already signed in to a Noyce account.
    AlreadySignedIn,
    /// Open this authorize URL in a browser; the page shows a one-time code to paste back.
    AuthorizeUrl(String),
}

/// Validates a stable semantic version string (`X.Y.Z`) before interpolating into scripts or URLs.
///
/// # Errors
/// Returns a plain-English error if `version` is not a clean `major.minor.patch` version.
pub fn validate_version(version: &str) -> Result<String, String> {
    let trimmed = version.trim().strip_prefix('v').unwrap_or(version.trim());
    if trimmed.len() > 32
        || !trimmed.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        || parse_stable_semver(trimmed).is_none()
    {
        return Err(format!(
            "Unsupported Noyce version '{version}'. Expected a stable release version like 2.4.1."
        ));
    }
    Ok(trimmed.to_owned())
}

/// Validates a downloads base URL (`https://...`) before embedding in an install script.
///
/// # Errors
/// Returns an error if the URL is not HTTPS or contains unsafe characters.
pub fn validate_base_url(url: &str) -> Result<String, String> {
    let trimmed = url.trim().trim_end_matches('/');
    if !trimmed.starts_with("https://")
        || trimmed.len() > 256
        || trimmed.chars().any(|c| {
            c.is_control()
                || c.is_whitespace()
                || matches!(
                    c,
                    '\'' | '"' | '`' | '$' | ';' | '|' | '&' | '<' | '>' | '\\'
                )
        })
    {
        return Err("Download base URL must be a clean HTTPS address.".to_owned());
    }
    Ok(trimmed.to_owned())
}

/// Validates an OAuth provider name accepted by `POST /api/v1/auth/oauth/start`.
///
/// # Errors
/// Returns an error for unsupported providers.
pub fn validate_oauth_provider(provider: &str) -> Result<&'static str, String> {
    match provider.trim().to_ascii_lowercase().as_str() {
        "github" => Ok("github"),
        "google" => Ok("google"),
        other => Err(format!(
            "Unsupported sign-in provider '{other}'. Use github or google."
        )),
    }
}

/// Validates the one-time OAuth authorization code pasted from `noyce.dev/auth/cli`.
///
/// # Errors
/// Returns a plain-English error if empty, too long, or contains unexpected characters.
pub fn validate_oauth_code(code: &str) -> Result<String, String> {
    let trimmed = code.trim();
    let ok = !trimmed.is_empty()
        && trimmed.len() <= 512
        && trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if !ok {
        return Err(
            "That is not a valid sign-in code. Copy the whole code from the sign-in page and try again."
                .to_owned(),
        );
    }
    Ok(trimmed.to_owned())
}

/// Returns the exact release archive filename matching `scripts/package-artifacts.py`.
///
/// # Errors
/// Returns an error if `version` is not a valid stable semantic version.
pub fn release_asset_name(
    version: &str,
    platform: RemotePlatform,
    arch: RemoteArch,
) -> Result<String, String> {
    let ver = validate_version(version)?;
    let name = match (platform, arch) {
        (RemotePlatform::Linux, RemoteArch::X86_64) => format!("noyce-v{ver}-linux-x86_64.tar.gz"),
        (RemotePlatform::Linux, RemoteArch::Aarch64) => {
            format!("noyce-v{ver}-linux-aarch64.tar.gz")
        }
        (RemotePlatform::Macos, RemoteArch::X86_64) => format!("noyce-v{ver}-darwin-x86_64.tar.gz"),
        (RemotePlatform::Macos, RemoteArch::Aarch64) => {
            format!("noyce-v{ver}-darwin-aarch64.tar.gz")
        }
        (RemotePlatform::Windows, RemoteArch::X86_64) => format!("Noyce-v{ver}-windows-x64.zip"),
        (RemotePlatform::Windows, RemoteArch::Aarch64) => {
            format!("Noyce-v{ver}-windows-arm64-cli.zip")
        }
    };
    Ok(name)
}

/// Builds the URL for a release's `SHA256SUMS-v<version>.txt` manifest.
///
/// # Errors
/// Returns an error if `base_url` or `version` fails validation.
pub fn checksums_manifest_url(base_url: &str, version: &str) -> Result<String, String> {
    let base = validate_base_url(base_url)?;
    let ver = validate_version(version)?;
    Ok(format!("{base}/SHA256SUMS-v{ver}.txt"))
}

fn is_sha256_hex(raw: &str) -> bool {
    raw.len() == 64 && raw.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Extracts and validates the unique SHA-256 hex digest for `asset_name` from a `SHA256SUMS` file.
///
/// Accepts both LF (`\n`) and CRLF (`\r\n`) line endings, and both `sha256sum` (`  file`, ` *file`)
/// and single-space (` file`) formats. Rejects missing, malformed, or duplicate entries.
///
/// # Errors
/// Returns an error if `asset_name` is missing, ambiguous, or has an invalid digest.
pub fn parse_sha256sums(manifest: &str, asset_name: &str) -> Result<String, String> {
    let target = asset_name.trim();
    if target.is_empty() {
        return Err("Asset name cannot be empty.".to_owned());
    }
    let mut matches = Vec::new();
    for raw_line in manifest.lines() {
        let line = raw_line.trim_end_matches('\r').trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(hash) = parts.next() else {
            continue;
        };
        let Some(file_raw) = parts.next() else {
            continue;
        };
        if parts.next().is_some() {
            continue;
        }
        let file = file_raw.strip_prefix('*').unwrap_or(file_raw);
        let file = file.strip_prefix("./").unwrap_or(file);
        if file == target {
            if !is_sha256_hex(hash) {
                return Err(format!("Malformed SHA-256 checksum for {target}."));
            }
            matches.push(hash.to_ascii_lowercase());
        }
    }
    match matches.len() {
        0 => Err(format!(
            "No SHA-256 checksum found for {target} in the release manifest."
        )),
        1 => Ok(matches.remove(0)),
        _ => Err(format!(
            "Ambiguous duplicate SHA-256 checksum entries for {target}."
        )),
    }
}

/// Compares two 64-character SHA-256 hex digests case-insensitively in constant time.
///
/// # Errors
/// Returns an error if either digest is malformed or the digests do not match.
pub fn verify_sha256_hex(expected_hex: &str, actual_hex: &str) -> Result<(), String> {
    let expected = expected_hex.trim().to_ascii_lowercase();
    let actual = actual_hex.trim().to_ascii_lowercase();
    if !is_sha256_hex(&expected) || !is_sha256_hex(&actual) {
        return Err("Invalid SHA-256 checksum format.".to_owned());
    }
    let mut diff = 0u8;
    for (a, b) in expected.bytes().zip(actual.bytes()) {
        diff |= a ^ b;
    }
    if diff != 0 {
        return Err(
            "Release archive SHA-256 checksum verification failed. Existing install preserved."
                .to_owned(),
        );
    }
    Ok(())
}

/// Chooses the best service mechanism available on the probed host.
///
/// Selection order:
/// - Linux: `systemd --user` (with `loginctl enable-linger` when available), else `tmux`.
/// - macOS: `launchd`, else `tmux`.
/// - Windows: `schtasks` (Scheduled Task), else `tmux`.
///
/// # Errors
/// Returns a plain-English error if neither a native service manager nor `tmux` is available.
pub fn select_service_kind(probe: &HostProbe) -> Result<ServiceKind, String> {
    match probe.platform {
        RemotePlatform::Linux => {
            if probe.has_systemctl_user {
                Ok(ServiceKind::SystemdUser)
            } else if probe.has_tmux {
                Ok(ServiceKind::TmuxFallback)
            } else {
                Err("Neither a systemd user session nor tmux is available on this Linux machine. Install tmux or enable systemd user services, then try again.".to_owned())
            }
        }
        RemotePlatform::Macos => {
            if probe.has_launchctl {
                Ok(ServiceKind::Launchd)
            } else if probe.has_tmux {
                Ok(ServiceKind::TmuxFallback)
            } else {
                Err("Neither launchctl nor tmux is available on this Mac.".to_owned())
            }
        }
        RemotePlatform::Windows => {
            if probe.has_schtasks {
                Ok(ServiceKind::WindowsScheduledTask)
            } else if probe.has_tmux {
                Ok(ServiceKind::TmuxFallback)
            } else {
                Err("Neither Windows Task Scheduler (schtasks) nor tmux is available on this Windows machine.".to_owned())
            }
        }
    }
}

/// Chooses how to install the matching Noyce binary on the probed host.
///
/// Prefers the official release archive verified against `SHA256SUMS-v<version>.txt`.
/// Falls back to `npm install -g @noycedev/cli@<version>` when archive download/hash tools are missing.
///
/// # Errors
/// Returns a plain-English error when neither release archive prerequisites nor `npm` exist.
pub fn select_install_method(probe: &HostProbe) -> Result<InstallMethod, String> {
    if probe.has_curl && probe.has_sha256 {
        return Ok(InstallMethod::ReleaseArchive);
    }
    if probe.has_npm {
        return Ok(InstallMethod::Npm);
    }
    Err(match probe.platform {
        RemotePlatform::Windows => {
            "PowerShell download or SHA-256 hashing is unavailable and npm was not found on this machine."
                .to_owned()
        }
        RemotePlatform::Linux | RemotePlatform::Macos => {
            "Install curl and sha256sum (or shasum), or install npm on this machine so Noyce can install the verified binary."
                .to_owned()
        }
    })
}

/// Builds the complete setup plan and ordered confirmation steps for a probed SSH machine.
///
/// # Errors
/// Returns a plain-English error if the version, service manager, or install prerequisites fail.
pub fn build_plan(
    probe: &HostProbe,
    target_version: &str,
    include_sign_in_sync: bool,
) -> Result<AlwaysOnPlan, String> {
    let version = validate_version(target_version)?;
    let service_kind = select_service_kind(probe)?;
    let already_installed = probe
        .existing_noyce_version
        .as_deref()
        .is_some_and(|v| v.trim() == version);
    let install_method = if already_installed {
        InstallMethod::ReleaseArchive
    } else {
        select_install_method(probe)?
    };

    let service_note = match service_kind {
        ServiceKind::TmuxFallback => Some(
            "No native service manager was found, so Noyce will run inside a detached tmux session. It survives SSH disconnects and logouts, but not a machine reboot."
                .to_owned(),
        ),
        ServiceKind::SystemdUser if !probe.has_loginctl => Some(
            "loginctl was not found. The systemd user service will start on login, but may stop when you log out unless lingering is enabled for your user."
                .to_owned(),
        ),
        _ => None,
    };

    let mut steps = Vec::new();
    let install_detail = if already_installed {
        let where_str = probe
            .existing_noyce_path
            .as_deref()
            .unwrap_or("the machine");
        format!(
            "Noyce v{version} is already installed at {where_str}; keeping the existing binary."
        )
    } else {
        match install_method {
            InstallMethod::ReleaseArchive => {
                let asset = release_asset_name(&version, probe.platform, probe.arch)?;
                format!(
                    "Download {asset} matching this desktop (v{version}), verify its SHA-256 against SHA256SUMS-v{version}.txt, and install the binary."
                )
            }
            InstallMethod::Npm => format!(
                "Install @noycedev/cli@{version} globally with npm (fallback because curl or sha256sum was not found) and verify the installed version."
            ),
        }
    };
    steps.push(AlwaysOnStep {
        id: "install".to_owned(),
        title: if already_installed {
            format!("Use installed Noyce v{version}")
        } else {
            format!("Install Noyce v{version}")
        },
        detail: install_detail,
    });

    let service_detail = match service_kind {
        ServiceKind::SystemdUser => {
            if probe.has_loginctl {
                "Create ~/.config/systemd/user/noyce.service running `noyce daemon --headless` on 127.0.0.1 only, enable it, and run `loginctl enable-linger` so it survives logouts and reboots. No network port is opened.".to_owned()
            } else {
                "Create ~/.config/systemd/user/noyce.service running `noyce daemon --headless` on 127.0.0.1 only and enable it. No network port is opened.".to_owned()
            }
        }
        ServiceKind::Launchd => "Create ~/Library/LaunchAgents/dev.noyce.headless.plist running `noyce daemon --headless` on 127.0.0.1 only and load it with launchctl so it survives logouts and reboots. No network port is opened.".to_owned(),
        ServiceKind::WindowsScheduledTask => "Create the NoyceHeadlessDaemon scheduled task running `noyce daemon --headless` on 127.0.0.1 only at logon and start it now. No network port is opened.".to_owned(),
        ServiceKind::TmuxFallback => "Start `noyce daemon --headless` on 127.0.0.1 only inside a detached tmux session (`noyce-headless`). Survives disconnects and logouts, not reboots. No network port is opened.".to_owned(),
    };
    steps.push(AlwaysOnStep {
        id: "service".to_owned(),
        title: format!("Start headless daemon ({})", service_kind.label()),
        detail: service_detail,
    });

    let sign_in_detail = if probe.already_signed_in {
        "This machine is already signed in to a Noyce account; reusing its existing session."
            .to_owned()
    } else {
        "Request a one-time GitHub or Google sign-in link from that machine's daemon. You open it in your browser and paste the one-time code back; this computer's session token is never copied.".to_owned()
    };
    steps.push(AlwaysOnStep {
        id: "sign_in".to_owned(),
        title: if probe.already_signed_in {
            "Use existing Noyce sign-in".to_owned()
        } else {
            "Sign this machine in with a one-time code".to_owned()
        },
        detail: sign_in_detail,
    });

    steps.push(AlwaysOnStep {
        id: "enroll".to_owned(),
        title: "Enroll for Remote access".to_owned(),
        detail: "Run `noyce host enroll --confirm` on that machine so your phone connects to it directly through the end-to-end encrypted relay while this computer is off.".to_owned(),
    });

    if include_sign_in_sync {
        steps.push(AlwaysOnStep {
            id: "sign_in_sync".to_owned(),
            title: "Turn on agent sign-in sync".to_owned(),
            detail: "Enable sign-in sync for this SSH machine so your chosen coding agents stay signed in there (writes backup copies before replacing any sign-in file).".to_owned(),
        });
    }

    Ok(AlwaysOnPlan {
        version,
        platform: probe.platform,
        arch: probe.arch,
        install_method,
        already_installed,
        service_kind,
        service_note,
        already_signed_in: probe.already_signed_in,
        include_sign_in_sync,
        steps,
    })
}

/// POSIX single-quote helper for safe shell interpolation.
#[must_use]
pub fn posix_quote(value: &str) -> String {
    if !value.is_empty()
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_./=:@,+".contains(&b))
    {
        return value.to_owned();
    }
    let mut out = String::with_capacity(value.len() + 2);
    out.push('\'');
    for ch in value.chars() {
        if ch == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
    out
}

/// PowerShell single-quote helper (`'` doubled).
#[must_use]
pub fn powershell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// Parses a `noyce --version` output line (e.g. `"noyce 2.4.1"`) into `"2.4.1"`.
#[must_use]
pub fn parse_noyce_version_line(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let candidate = trimmed
        .strip_prefix("noyce ")
        .or_else(|| trimmed.strip_prefix("noyce.exe "))
        .unwrap_or(trimmed)
        .trim();
    validate_version(candidate).ok()
}

/// POSIX `sh` script that probes OS, arch, service manager, checksum tools, npm, and existing Noyce.
#[must_use]
pub const fn probe_unix_script() -> &'static str {
    r#"printf '\036NOYCE-ALWAYS-ON-PROBE\036\n'
printf 'os=%s\n' "$(uname -s 2>/dev/null || echo unknown)"
printf 'arch=%s\n' "$(uname -m 2>/dev/null || echo unknown)"
if command -v systemctl >/dev/null 2>&1 && systemctl --user list-unit-files >/dev/null 2>&1; then
  echo systemctl_user=yes
else
  echo systemctl_user=no
fi
if command -v loginctl >/dev/null 2>&1; then echo loginctl=yes; else echo loginctl=no; fi
if command -v launchctl >/dev/null 2>&1; then echo launchctl=yes; else echo launchctl=no; fi
echo schtasks=no
if command -v tmux >/dev/null 2>&1; then echo tmux=yes; else echo tmux=no; fi
if command -v curl >/dev/null 2>&1; then echo curl=yes; else echo curl=no; fi
if command -v sha256sum >/dev/null 2>&1 || command -v shasum >/dev/null 2>&1; then echo sha256=yes; else echo sha256=no; fi
if command -v npm >/dev/null 2>&1; then echo npm=yes; else echo npm=no; fi
noyce_bin=""
for candidate in "${NOYCE_INSTALL_DIR:-$HOME/.local/bin}/noyce" "$(command -v noyce 2>/dev/null)"; do
  if [ -n "$candidate" ] && [ -x "$candidate" ]; then
    noyce_bin="$candidate"
    break
  fi
done
if [ -n "$noyce_bin" ]; then
  printf 'noyce_path=%s\n' "$noyce_bin"
  printf 'noyce_version=%s\n' "$("$noyce_bin" --version 2>/dev/null | head -n 1)"
fi
home_dir="${NOYCE_HOME:-$HOME/.noyce}"
if [ -f "$home_dir/session.json" ] && grep -q '"refresh_token"' "$home_dir/session.json" 2>/dev/null; then
  echo signed_in=yes
else
  echo signed_in=no
fi
exit 0"#
}

/// PowerShell probe script for Windows OpenSSH targets.
#[must_use]
pub const fn probe_windows_script() -> &'static str {
    r#"$ErrorActionPreference = 'SilentlyContinue'
Write-Output ([char]0x1e + 'NOYCE-ALWAYS-ON-PROBE' + [char]0x1e)
Write-Output 'os=windows'
$arch = $env:PROCESSOR_ARCHITECTURE
if (-not $arch) { $arch = 'AMD64' }
Write-Output ('arch=' + $arch)
Write-Output 'systemctl_user=no'
Write-Output 'loginctl=no'
Write-Output 'launchctl=no'
if (Get-Command schtasks.exe -ErrorAction SilentlyContinue) { Write-Output 'schtasks=yes' } else { Write-Output 'schtasks=no' }
if (Get-Command tmux -ErrorAction SilentlyContinue) { Write-Output 'tmux=yes' } else { Write-Output 'tmux=no' }
Write-Output 'curl=yes'
Write-Output 'sha256=yes'
if (Get-Command npm -ErrorAction SilentlyContinue) { Write-Output 'npm=yes' } else { Write-Output 'npm=no' }
$bin = Join-Path $env:LOCALAPPDATA 'Noyce\bin\noyce.exe'
if (-not (Test-Path $bin)) {
  $cmd = Get-Command noyce -ErrorAction SilentlyContinue
  if ($cmd) { $bin = $cmd.Source } else { $bin = '' }
}
if ($bin -and (Test-Path $bin)) {
  Write-Output ('noyce_path=' + $bin)
  $ver = & $bin --version 2>$null | Select-Object -First 1
  Write-Output ('noyce_version=' + $ver)
}
$nh = if ($env:NOYCE_HOME) { $env:NOYCE_HOME } else { Join-Path $env:USERPROFILE '.noyce' }
$sf = Join-Path $nh 'session.json'
if ((Test-Path $sf) -and (Select-String -Path $sf -Pattern '"refresh_token"' -Quiet)) {
  Write-Output 'signed_in=yes'
} else {
  Write-Output 'signed_in=no'
}
exit 0"#
}

/// Parses output from [`probe_unix_script`] or [`probe_windows_script`].
///
/// # Errors
/// Returns an error if the marker is missing or OS/architecture are unsupported.
pub fn parse_probe_output(stdout: &str) -> Result<HostProbe, String> {
    let start = stdout
        .find(PROBE_MARKER)
        .ok_or_else(|| "Remote machine did not return a probe response.".to_owned())?;
    let mut os_raw = None;
    let mut arch_raw = None;
    let mut has_systemctl_user = false;
    let mut has_loginctl = false;
    let mut has_launchctl = false;
    let mut has_schtasks = false;
    let mut has_tmux = false;
    let mut has_curl = false;
    let mut has_sha256 = false;
    let mut has_npm = false;
    let mut existing_noyce_path = None;
    let mut existing_noyce_version = None;
    let mut already_signed_in = false;

    for raw_line in stdout[start..].lines().skip(1) {
        let line = raw_line.trim_end_matches('\r');
        let Some((key, val)) = line.split_once('=') else {
            continue;
        };
        let val = val.trim();
        match key {
            "os" => os_raw = Some(val.to_owned()),
            "arch" => arch_raw = Some(val.to_owned()),
            "systemctl_user" => has_systemctl_user = val == "yes",
            "loginctl" => has_loginctl = val == "yes",
            "launchctl" => has_launchctl = val == "yes",
            "schtasks" => has_schtasks = val == "yes",
            "tmux" => has_tmux = val == "yes",
            "curl" => has_curl = val == "yes",
            "sha256" => has_sha256 = val == "yes",
            "npm" => has_npm = val == "yes",
            "noyce_path" if !val.is_empty() => existing_noyce_path = Some(val.to_owned()),
            "noyce_version" => existing_noyce_version = parse_noyce_version_line(val),
            "signed_in" => already_signed_in = val == "yes",
            _ => {}
        }
    }

    let platform = os_raw
        .as_deref()
        .and_then(RemotePlatform::parse)
        .ok_or_else(|| {
            format!(
                "Unsupported remote operating system: {}.",
                os_raw.as_deref().unwrap_or("unknown")
            )
        })?;
    let arch = arch_raw
        .as_deref()
        .and_then(RemoteArch::parse)
        .ok_or_else(|| {
            format!(
                "Unsupported remote CPU architecture: {}.",
                arch_raw.as_deref().unwrap_or("unknown")
            )
        })?;

    Ok(HostProbe {
        platform,
        arch,
        has_systemctl_user,
        has_loginctl,
        has_launchctl,
        has_schtasks,
        has_tmux,
        has_curl,
        has_sha256,
        has_npm,
        existing_noyce_path,
        existing_noyce_version,
        already_signed_in,
    })
}

/// Generates the Unix (`sh`) install script for Linux or macOS matching the desktop version.
///
/// When `method` is [`InstallMethod::ReleaseArchive`], downloads the matching release tarball
/// and `SHA256SUMS-v<version>.txt`, verifies the SHA-256 digest (and `expected_sha256` if pinned),
/// checks `noyce --version`, and installs atomically to `~/.local/bin/noyce`.
///
/// # Errors
/// Returns an error if `platform` is Windows or inputs fail validation.
pub fn install_unix_script(
    version: &str,
    platform: RemotePlatform,
    arch: RemoteArch,
    base_url: &str,
    expected_sha256: Option<&str>,
    method: InstallMethod,
) -> Result<String, String> {
    if platform == RemotePlatform::Windows {
        return Err("Use install_windows_script for Windows machines.".to_owned());
    }
    let ver = validate_version(version)?;
    let base = validate_base_url(base_url)?;
    let pinned = match expected_sha256 {
        Some(raw) => {
            let trimmed = raw.trim().to_ascii_lowercase();
            if !is_sha256_hex(&trimmed) {
                return Err("Pinned SHA-256 digest must be 64 hex characters.".to_owned());
            }
            Some(trimmed)
        }
        None => None,
    };

    match method {
        InstallMethod::ReleaseArchive => {
            let asset = release_asset_name(&ver, platform, arch)?;
            let pinned_check = match pinned {
                Some(ref hash) => format!(
                    r#"[ "$expected" = "{hash}" ] || {{ echo 'Release manifest checksum did not match pinned checksum.' >&2; exit 1; }}"#
                ),
                None => String::new(),
            };
            Ok(format!(
                r#"set -eu
VERSION={ver_q}
BASE_URL={base_q}
ASSET={asset_q}
INSTALL_DIR="${{NOYCE_INSTALL_DIR:-$HOME/.local/bin}}"
command -v curl >/dev/null 2>&1 || {{ echo 'curl is required.' >&2; exit 1; }}
if command -v sha256sum >/dev/null 2>&1; then
  HASH_TOOL=sha256sum
elif command -v shasum >/dev/null 2>&1; then
  HASH_TOOL=shasum
else
  echo 'A SHA-256 tool (sha256sum or shasum) is required.' >&2; exit 1
fi
stage="$(mktemp -d)"
replacement=""
trap 'rm -rf "$stage"; if [ -n "$replacement" ]; then rm -f "$replacement"; fi' EXIT
curl --fail --show-error --silent --location "$BASE_URL/$ASSET" -o "$stage/$ASSET"
curl --fail --show-error --silent --location "$BASE_URL/SHA256SUMS-v$VERSION.txt" -o "$stage/SHA256SUMS"
expected="$(tr -d '\r' < "$stage/SHA256SUMS" | awk -v asset="$ASSET" '$2 == asset || $2 == ("*" asset) || $2 == ("./" asset) {{ print tolower($1) }}')"
[ "${{#expected}}" -eq 64 ] || {{ echo 'Missing or invalid release checksum.' >&2; exit 1; }}
{pinned_check}
if [ "$HASH_TOOL" = sha256sum ]; then
  actual="$(sha256sum "$stage/$ASSET" | awk '{{ print tolower($1) }}')"
else
  actual="$(shasum -a 256 "$stage/$ASSET" | awk '{{ print tolower($1) }}')"
fi
[ "$actual" = "$expected" ] || {{ echo 'Package checksum verification failed. Existing install preserved.' >&2; exit 1; }}
mkdir "$stage/unpacked"
tar -xzf "$stage/$ASSET" -C "$stage/unpacked" noyce LICENSE THIRD_PARTY_NOTICES.html
chmod 755 "$stage/unpacked/noyce"
[ "$("$stage/unpacked/noyce" --version)" = "noyce $VERSION" ] || {{ echo 'Downloaded binary version did not match expected release.' >&2; exit 1; }}
mkdir -p "$INSTALL_DIR" "$INSTALL_DIR/noyce-licenses"
cp "$stage/unpacked/LICENSE" "$stage/unpacked/THIRD_PARTY_NOTICES.html" "$INSTALL_DIR/noyce-licenses/"
replacement="$(mktemp "$INSTALL_DIR/.noyce-install.XXXXXX")"
cp "$stage/unpacked/noyce" "$replacement"
chmod 755 "$replacement"
mv -f "$replacement" "$INSTALL_DIR/noyce"
replacement=""
printf 'installed_path=%s\n' "$INSTALL_DIR/noyce"
"#,
                ver_q = posix_quote(&ver),
                base_q = posix_quote(&base),
                asset_q = posix_quote(&asset),
            ))
        }
        InstallMethod::Npm => Ok(format!(
            r#"set -eu
command -v npm >/dev/null 2>&1 || {{ echo 'npm is required.' >&2; exit 1; }}
npm install -g {pkg}
bin="$(command -v noyce)"
[ -n "$bin" ] || {{ echo 'noyce was not found on PATH after npm install.' >&2; exit 1; }}
[ "$("$bin" --version)" = {expected_ver} ] || {{ echo 'Installed noyce version did not match expected release.' >&2; exit 1; }}
printf 'installed_path=%s\n' "$bin"
"#,
            pkg = posix_quote(&format!("@noycedev/cli@{ver}")),
            expected_ver = posix_quote(&format!("noyce {ver}")),
        )),
    }
}

/// Generates the Windows PowerShell install script matching the desktop version.
///
/// # Errors
/// Returns an error if inputs fail validation.
pub fn install_windows_script(
    version: &str,
    arch: RemoteArch,
    base_url: &str,
    expected_sha256: Option<&str>,
    method: InstallMethod,
) -> Result<String, String> {
    let ver = validate_version(version)?;
    let base = validate_base_url(base_url)?;
    let pinned = match expected_sha256 {
        Some(raw) => {
            let trimmed = raw.trim().to_ascii_lowercase();
            if !is_sha256_hex(&trimmed) {
                return Err("Pinned SHA-256 digest must be 64 hex characters.".to_owned());
            }
            Some(trimmed)
        }
        None => None,
    };

    match method {
        InstallMethod::ReleaseArchive => {
            let asset = release_asset_name(&ver, RemotePlatform::Windows, arch)?;
            let pinned_check = match pinned {
                Some(ref hash) => format!(
                    "if ($Expected -ine '{hash}') {{ throw 'Release manifest checksum did not match pinned checksum.' }}"
                ),
                None => String::new(),
            };
            Ok(format!(
                r#"$ErrorActionPreference = 'Stop'
$Version = {ver_q}
$BaseUrl = {base_q}
$Asset = {asset_q}
$InstallDir = Join-Path $env:LOCALAPPDATA 'Noyce\bin'
$Stage = Join-Path ([IO.Path]::GetTempPath()) ('noyce-always-on-' + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $Stage | Out-Null
try {{
  $Archive = Join-Path $Stage $Asset
  Invoke-WebRequest -Uri "$BaseUrl/$Asset" -OutFile $Archive -UseBasicParsing
  $Manifest = (Invoke-WebRequest -Uri "$BaseUrl/SHA256SUMS-v$Version.txt" -UseBasicParsing).Content
  $Entries = @($Manifest -split "`n" | ForEach-Object {{ $_.Trim() }} | Where-Object {{ $_ -match ('^[a-fA-F0-9]{{64}}\s+\*?(\./)?' + [regex]::Escape($Asset) + '$') }})
  if ($Entries.Count -ne 1) {{ throw 'Missing or ambiguous release checksum.' }}
  $Expected = ($Entries[0] -split '\s+')[0].ToLowerInvariant()
  {pinned_check}
  $Actual = (Get-FileHash -Path $Archive -Algorithm SHA256).Hash.ToLowerInvariant()
  if ($Actual -ne $Expected) {{ throw 'Package checksum verification failed. Existing install preserved.' }}
  $Unpacked = Join-Path $Stage 'unpacked'
  Expand-Archive -Path $Archive -DestinationPath $Unpacked -Force
  $Bin = Join-Path $Unpacked 'noyce.exe'
  if (-not (Test-Path $Bin)) {{ throw 'Release archive has no noyce.exe binary.' }}
  $OutVer = (& $Bin --version | Select-Object -First 1).Trim()
  if ($OutVer -ne "noyce $Version") {{ throw "Downloaded binary version ($OutVer) did not match expected release." }}
  New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
  Copy-Item -Path $Bin -Destination (Join-Path $InstallDir 'noyce.exe') -Force
  foreach ($notice in @('LICENSE', 'THIRD_PARTY_NOTICES.html')) {{
    $src = Join-Path $Unpacked $notice
    if (Test-Path $src) {{ Copy-Item -Path $src -Destination (Join-Path $InstallDir $notice) -Force }}
  }}
  Write-Output ('installed_path=' + (Join-Path $InstallDir 'noyce.exe'))
}} finally {{
  Remove-Item -Path $Stage -Recurse -Force -ErrorAction SilentlyContinue
}}
"#,
                ver_q = powershell_quote(&ver),
                base_q = powershell_quote(&base),
                asset_q = powershell_quote(&asset),
            ))
        }
        InstallMethod::Npm => Ok(format!(
            r#"$ErrorActionPreference = 'Stop'
npm install -g {pkg}
$cmd = Get-Command noyce -ErrorAction Stop
$OutVer = (& $cmd.Source --version | Select-Object -First 1).Trim()
if ($OutVer -ne {expected_ver}) {{ throw "Installed noyce version ($OutVer) did not match expected release." }}
Write-Output ('installed_path=' + $cmd.Source)
"#,
            pkg = powershell_quote(&format!("@noycedev/cli@{ver}")),
            expected_ver = powershell_quote(&format!("noyce {ver}")),
        )),
    }
}

/// Validates a binary path before writing it into a unit file, plist, or scheduled task.
///
/// # Errors
/// Returns an error if empty, contains control characters, or contains `..` path segments.
pub fn validate_binary_path(path: &str) -> Result<String, String> {
    let trimmed = path.trim();
    if trimmed.is_empty()
        || trimmed.len() > 512
        || trimmed.chars().any(char::is_control)
        || trimmed.split(['/', '\\']).any(|segment| segment == "..")
    {
        return Err("Invalid Noyce binary path.".to_owned());
    }
    Ok(trimmed.to_owned())
}

/// Renders the Linux `systemd --user` service unit file for `noyce daemon --headless`.
///
/// # Errors
/// Returns an error if `noyce_bin` is invalid.
pub fn systemd_unit_contents(noyce_bin: &str) -> Result<String, String> {
    let bin = validate_binary_path(noyce_bin)?;
    let quoted_bin = if bin.contains(' ') {
        format!("\"{}\"", bin.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        bin
    };
    Ok(format!(
        "[Unit]\n\
Description=Noyce headless daemon\n\
After=network-online.target\n\
Wants=network-online.target\n\
\n\
[Service]\n\
Type=simple\n\
Environment=NOYCE_HEADLESS=1\n\
ExecStart={quoted_bin} daemon --headless\n\
Restart=on-failure\n\
RestartSec=5\n\
\n\
[Install]\n\
WantedBy=default.target\n"
    ))
}

/// Renders the macOS `launchd` LaunchAgent plist for `noyce daemon --headless`.
///
/// # Errors
/// Returns an error if `noyce_bin` or `log_path` is invalid.
pub fn launchd_plist_contents(noyce_bin: &str, log_path: &str) -> Result<String, String> {
    let bin = validate_binary_path(noyce_bin)?;
    let log = validate_binary_path(log_path)?;
    Ok(format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{LAUNCHD_LABEL}</string>
  <key>ProgramArguments</key>
  <array>
    <string>{bin_xml}</string>
    <string>daemon</string>
    <string>--headless</string>
  </array>
  <key>EnvironmentVariables</key>
  <dict>
    <key>NOYCE_HEADLESS</key>
    <string>1</string>
  </dict>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <true/>
  <key>StandardOutPath</key>
  <string>{log_xml}</string>
  <key>StandardErrorPath</key>
  <string>{log_xml}</string>
</dict>
</plist>
"#,
        bin_xml = xml_escape(&bin),
        log_xml = xml_escape(&log),
    ))
}

/// Generates the script that configures and starts the chosen OS service and writes
/// `~/.noyce/always-on-managed.json` so teardown knows exactly what Noyce installed.
///
/// # Errors
/// Returns an error if `noyce_bin` or `version` fails validation or service/platform mismatch.
pub fn service_setup_script(
    service_kind: ServiceKind,
    platform: RemotePlatform,
    noyce_bin: &str,
    version: &str,
    installed_by_noyce: bool,
    install_method: InstallMethod,
) -> Result<String, String> {
    let bin = validate_binary_path(noyce_bin)?;
    let ver = validate_version(version)?;
    let managed_json = serde_json::json!({
        "version": ver,
        "service_kind": service_kind.as_str(),
        "installed_by_noyce": installed_by_noyce,
        "install_method": install_method.as_str(),
        "install_path": bin,
    })
    .to_string();

    match (platform, service_kind) {
        (RemotePlatform::Linux, ServiceKind::SystemdUser) => {
            let unit = systemd_unit_contents(&bin)?;
            Ok(format!(
                r#"set -eu
mkdir -p "$HOME/.config/systemd/user" "${{NOYCE_HOME:-$HOME/.noyce}}"
cat > "$HOME/.config/systemd/user/{SYSTEMD_UNIT_NAME}" <<'NOYCE_UNIT_EOF'
{unit}NOYCE_UNIT_EOF
printf '%s\n' {managed_q} > "${{NOYCE_HOME:-$HOME/.noyce}}/always-on-managed.json"
chmod 600 "${{NOYCE_HOME:-$HOME/.noyce}}/always-on-managed.json"
systemctl --user daemon-reload
systemctl --user enable --now {SYSTEMD_UNIT_NAME}
if command -v loginctl >/dev/null 2>&1; then
  if loginctl enable-linger "${{USER:-$(id -un)}}" >/dev/null 2>&1; then
    echo linger=yes
  else
    echo linger=no
  fi
else
  echo linger=no
fi
echo service=systemd
"#,
                managed_q = posix_quote(&managed_json),
            ))
        }
        (RemotePlatform::Macos, ServiceKind::Launchd) => {
            let plist_template = launchd_plist_contents(&bin, "__NOYCE_LOG_PATH__")?;
            Ok(format!(
                r#"set -eu
mkdir -p "$HOME/Library/LaunchAgents" "$HOME/Library/Logs" "${{NOYCE_HOME:-$HOME/.noyce}}"
plist="$HOME/Library/LaunchAgents/{LAUNCHD_LABEL}.plist"
log_path="$HOME/Library/Logs/noyce-headless.log"
cat <<'NOYCE_PLIST_EOF' | sed "s|__NOYCE_LOG_PATH__|$log_path|g" > "$plist"
{plist_template}NOYCE_PLIST_EOF
printf '%s\n' {managed_q} > "${{NOYCE_HOME:-$HOME/.noyce}}/always-on-managed.json"
chmod 600 "${{NOYCE_HOME:-$HOME/.noyce}}/always-on-managed.json"
uid="$(id -u)"
launchctl bootout "gui/$uid" "$plist" >/dev/null 2>&1 || true
if ! launchctl bootstrap "gui/$uid" "$plist" >/dev/null 2>&1; then
  launchctl load -w "$plist"
fi
echo service=launchd
"#,
                managed_q = posix_quote(&managed_json),
            ))
        }
        (RemotePlatform::Windows, ServiceKind::WindowsScheduledTask) => Ok(format!(
            r#"$ErrorActionPreference = 'Stop'
$nh = if ($env:NOYCE_HOME) {{ $env:NOYCE_HOME }} else {{ Join-Path $env:USERPROFILE '.noyce' }}
New-Item -ItemType Directory -Path $nh -Force | Out-Null
Set-Content -Path (Join-Path $nh 'always-on-managed.json') -Value {managed_q} -Encoding UTF8
$tr = '"{bin_ps}" daemon --headless'
schtasks.exe /Create /TN {task_q} /TR $tr /SC ONLOGON /RL LIMITED /F | Out-Null
schtasks.exe /Run /TN {task_q} | Out-Null
Write-Output 'service=scheduled_task'
"#,
            managed_q = powershell_quote(&managed_json),
            bin_ps = bin.replace('\'', "''").replace('"', ""),
            task_q = powershell_quote(WINDOWS_TASK_NAME),
        )),
        (RemotePlatform::Linux | RemotePlatform::Macos, ServiceKind::TmuxFallback) => {
            let cmd = format!("NOYCE_HEADLESS=1 {} daemon --headless", posix_quote(&bin));
            Ok(format!(
                r#"set -eu
mkdir -p "${{NOYCE_HOME:-$HOME/.noyce}}"
printf '%s\n' {managed_q} > "${{NOYCE_HOME:-$HOME/.noyce}}/always-on-managed.json"
chmod 600 "${{NOYCE_HOME:-$HOME/.noyce}}/always-on-managed.json"
if ! tmux has-session -t "={TMUX_SESSION_NAME}" 2>/dev/null; then
  tmux new-session -d -s {TMUX_SESSION_NAME} {cmd_q}
fi
echo service=tmux
"#,
                managed_q = posix_quote(&managed_json),
                cmd_q = posix_quote(&cmd),
            ))
        }
        (RemotePlatform::Windows, ServiceKind::TmuxFallback) => Ok(format!(
            r#"$ErrorActionPreference = 'Stop'
$nh = if ($env:NOYCE_HOME) {{ $env:NOYCE_HOME }} else {{ Join-Path $env:USERPROFILE '.noyce' }}
New-Item -ItemType Directory -Path $nh -Force | Out-Null
Set-Content -Path (Join-Path $nh 'always-on-managed.json') -Value {managed_q} -Encoding UTF8
tmux has-session -t '={TMUX_SESSION_NAME}' 2>$null
if ($LASTEXITCODE -ne 0) {{
  tmux new-session -d -s {TMUX_SESSION_NAME} {cmd_q}
}}
Write-Output 'service=tmux'
"#,
            managed_q = powershell_quote(&managed_json),
            cmd_q = powershell_quote(&format!("\"{bin}\" daemon --headless")),
        )),
        _ => Err(format!(
            "Service {} is not supported on {}.",
            service_kind.label(),
            platform.as_str()
        )),
    }
}

/// Generates the script that initiates out-of-band OAuth sign-in on the remote daemon's own
/// loopback API (`POST http://127.0.0.1:<port>/api/v1/auth/oauth/start`), reusing the #736 CLI
/// sign-in flow without ever touching or copying the desktop's session token.
///
/// # Errors
/// Returns an error if `provider` is unsupported.
pub fn oauth_start_script(platform: RemotePlatform, provider: &str) -> Result<String, String> {
    let provider = validate_oauth_provider(provider)?;
    if platform == RemotePlatform::Windows {
        return Ok(format!(
            r#"$ErrorActionPreference = 'Stop'
$nh = if ($env:NOYCE_HOME) {{ $env:NOYCE_HOME }} else {{ Join-Path $env:USERPROFILE '.noyce' }}
$infoPath = Join-Path $nh 'daemon.json'
for ($i = 0; $i -lt 20; $i++) {{
  if (Test-Path $infoPath) {{ break }}
  Start-Sleep -Milliseconds 500
}}
if (-not (Test-Path $infoPath)) {{ throw 'Remote Noyce daemon did not write daemon.json.' }}
$info = Get-Content -Path $infoPath -Raw | ConvertFrom-Json
$headers = @{{ Authorization = ('Bearer ' + $info.token) }}
$base = 'http://127.0.0.1:' + $info.port
Write-Output ([char]0x1e + 'NOYCE-ALWAYS-ON-OAUTH' + [char]0x1e)
$sess = Invoke-RestMethod -Uri "$base/api/v1/auth/session" -Headers $headers -Method Get
if ($sess.paired -eq $true) {{
  Write-Output 'already_signed_in=yes'
  exit 0
}}
$body = '{{"provider":"{provider}","out_of_band":true}}'
$reply = Invoke-RestMethod -Uri "$base/api/v1/auth/oauth/start" -Headers $headers -Method Post -ContentType 'application/json' -Body $body
Write-Output ('url=' + $reply.url)
exit 0"#
        ));
    }

    Ok(format!(
        r#"set -eu
home_dir="${{NOYCE_HOME:-$HOME/.noyce}}"
info="$home_dir/daemon.json"
i=0
while [ ! -f "$info" ] && [ "$i" -lt 20 ]; do
  sleep 0.5
  i=$((i + 1))
done
[ -f "$info" ] || {{ echo 'Remote Noyce daemon did not start within 10 seconds.' >&2; exit 1; }}
port="$(sed -n 's/.*"port"[[:space:]]*:[[:space:]]*\([0-9][0-9]*\).*/\1/p' "$info" | head -n 1)"
token="$(sed -n 's/.*"token"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' "$info" | head -n 1)"
[ -n "$port" ] && [ -n "$token" ] || {{ echo 'Remote daemon.json is incomplete.' >&2; exit 1; }}
cfg="$(mktemp)"
trap 'rm -f "$cfg"' EXIT
chmod 600 "$cfg"
printf 'header = "Authorization: Bearer %s"\n' "$token" > "$cfg"
base="http://127.0.0.1:$port"
printf '\036NOYCE-ALWAYS-ON-OAUTH\036\n'
sess="$(curl --fail --silent --show-error -K "$cfg" "$base/api/v1/auth/session")"
if printf '%s' "$sess" | grep -q '"paired"[[:space:]]*:[[:space:]]*true'; then
  echo already_signed_in=yes
  exit 0
fi
reply="$(curl --fail --silent --show-error -K "$cfg" -H 'Content-Type: application/json' -d '{{"provider":"{provider}","out_of_band":true}}' "$base/api/v1/auth/oauth/start")"
url="$(printf '%s' "$reply" | sed -n 's/.*"url"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' | head -n 1)"
[ -n "$url" ] || {{ echo 'Remote daemon did not return a sign-in link. Update Noyce on that machine.' >&2; exit 1; }}
printf 'url=%s\n' "$url"
exit 0"#
    ))
}

/// Parses output from [`oauth_start_script`], verifying the authorize URL returns to `/auth/cli`.
///
/// # Errors
/// Returns a plain-English error if the marker is missing or the URL is invalid/non-OOB.
pub fn parse_oauth_start_output(stdout: &str) -> Result<OAuthStartOutcome, String> {
    let start = stdout
        .find(OAUTH_MARKER)
        .ok_or_else(|| "Remote machine did not return sign-in details.".to_owned())?;
    for raw_line in stdout[start..].lines().skip(1) {
        let line = raw_line.trim_end_matches('\r');
        if let Some((key, val)) = line.split_once('=') {
            let val = val.trim();
            if key == "already_signed_in" && val == "yes" {
                return Ok(OAuthStartOutcome::AlreadySignedIn);
            }
            if key == "url" {
                let unescaped = val.replace("\\u0026", "&").replace("\\/", "/");
                if !unescaped.starts_with("https://")
                    || !unescaped.contains("/auth/v1/authorize")
                    || !unescaped.contains("%2Fauth%2Fcli") && !unescaped.contains("/auth/cli")
                {
                    return Err(
                        "Remote daemon returned an unexpected sign-in URL. Update Noyce on that machine and try again."
                            .to_owned(),
                    );
                }
                return Ok(OAuthStartOutcome::AuthorizeUrl(unescaped));
            }
        }
    }
    Err("Remote machine did not provide a sign-in URL.".to_owned())
}

/// Generates the script that finishes out-of-band OAuth sign-in by reading the one-time code
/// from **stdin** (never process argv) and passing it to the remote daemon's loopback
/// `POST /api/v1/auth/oauth/finish`, then enrolling the host with `noyce host enroll --confirm`.
#[must_use]
pub fn oauth_finish_script(platform: RemotePlatform) -> String {
    if platform == RemotePlatform::Windows {
        return r#"$ErrorActionPreference = 'Stop'
$code = [Console]::In.ReadLine()
if ($null -eq $code) { $code = '' }
$code = $code.Trim()
if ($code -notmatch '^[A-Za-z0-9_-]{1,512}$') { throw 'Invalid sign-in code.' }
$nh = if ($env:NOYCE_HOME) { $env:NOYCE_HOME } else { Join-Path $env:USERPROFILE '.noyce' }
$info = Get-Content -Path (Join-Path $nh 'daemon.json') -Raw | ConvertFrom-Json
$headers = @{ Authorization = ('Bearer ' + $info.token) }
$base = 'http://127.0.0.1:' + $info.port
$finishBody = (@{ code = $code } | ConvertTo-Json -Compress)
Invoke-RestMethod -Uri "$base/api/v1/auth/oauth/finish" -Headers $headers -Method Post -ContentType 'application/json' -Body $finishBody | Out-Null
$enrollBody = '{"type":"enable_account_access","remote_access_confirmed":true}'
$enrolled = Invoke-RestMethod -Uri "$base/api/v1/remote/devices" -Headers $headers -Method Post -ContentType 'application/json' -Body $enrollBody
Write-Output ([char]0x1e + 'NOYCE-ALWAYS-ON-FINISH' + [char]0x1e)
Write-Output 'ok=yes'
Write-Output ('desktop_id=' + $enrolled.desktop_id)
exit 0"#
            .to_owned();
    }

    r#"set -eu
IFS= read -r code || code=""
code="$(printf '%s' "$code" | tr -d '\r\n')"
case "$code" in
  ''|*[!A-Za-z0-9_-]*) echo 'Invalid sign-in code.' >&2; exit 1 ;;
esac
home_dir="${NOYCE_HOME:-$HOME/.noyce}"
info="$home_dir/daemon.json"
[ -f "$info" ] || { echo 'Remote Noyce daemon is not running.' >&2; exit 1; }
port="$(sed -n 's/.*"port"[[:space:]]*:[[:space:]]*\([0-9][0-9]*\).*/\1/p' "$info" | head -n 1)"
token="$(sed -n 's/.*"token"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' "$info" | head -n 1)"
[ -n "$port" ] && [ -n "$token" ] || { echo 'Remote daemon.json is incomplete.' >&2; exit 1; }
cfg="$(mktemp)"
body="$(mktemp)"
trap 'rm -f "$cfg" "$body"' EXIT
chmod 600 "$cfg" "$body"
printf 'header = "Authorization: Bearer %s"\n' "$token" > "$cfg"
printf '{"code":"%s"}' "$code" > "$body"
base="http://127.0.0.1:$port"
status="$(curl --silent --show-error -o "$body.out" -w '%{http_code}' -K "$cfg" -H 'Content-Type: application/json' --data-binary "@$body" "$base/api/v1/auth/oauth/finish")"
if [ "$status" -lt 200 ] || [ "$status" -ge 300 ]; then
  cat "$body.out" >&2
  rm -f "$body.out"
  exit 1
fi
rm -f "$body.out"
enrolled="$(curl --fail --silent --show-error -K "$cfg" -H 'Content-Type: application/json' -d '{"type":"enable_account_access","remote_access_confirmed":true}' "$base/api/v1/remote/devices")"
desktop_id="$(printf '%s' "$enrolled" | sed -n 's/.*"desktop_id"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' | head -n 1)"
printf '\036NOYCE-ALWAYS-ON-FINISH\036\n'
echo ok=yes
printf 'desktop_id=%s\n' "$desktop_id"
exit 0"#
        .to_owned()
}

/// Generates the script that explicitly enrolls an already-signed-in remote daemon for Remote.
#[must_use]
pub fn enroll_script(platform: RemotePlatform) -> String {
    if platform == RemotePlatform::Windows {
        return r#"$ErrorActionPreference = 'Stop'
$nh = if ($env:NOYCE_HOME) { $env:NOYCE_HOME } else { Join-Path $env:USERPROFILE '.noyce' }
$info = Get-Content -Path (Join-Path $nh 'daemon.json') -Raw | ConvertFrom-Json
$headers = @{ Authorization = ('Bearer ' + $info.token) }
$base = 'http://127.0.0.1:' + $info.port
$enrollBody = '{"type":"enable_account_access","remote_access_confirmed":true}'
$enrolled = Invoke-RestMethod -Uri "$base/api/v1/remote/devices" -Headers $headers -Method Post -ContentType 'application/json' -Body $enrollBody
Write-Output ([char]0x1e + 'NOYCE-ALWAYS-ON-FINISH' + [char]0x1e)
Write-Output 'ok=yes'
Write-Output ('desktop_id=' + $enrolled.desktop_id)
exit 0"#
            .to_owned();
    }

    r#"set -eu
home_dir="${NOYCE_HOME:-$HOME/.noyce}"
info="$home_dir/daemon.json"
[ -f "$info" ] || { echo 'Remote Noyce daemon is not running.' >&2; exit 1; }
port="$(sed -n 's/.*"port"[[:space:]]*:[[:space:]]*\([0-9][0-9]*\).*/\1/p' "$info" | head -n 1)"
token="$(sed -n 's/.*"token"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' "$info" | head -n 1)"
[ -n "$port" ] && [ -n "$token" ] || { echo 'Remote daemon.json is incomplete.' >&2; exit 1; }
cfg="$(mktemp)"
trap 'rm -f "$cfg"' EXIT
chmod 600 "$cfg"
printf 'header = "Authorization: Bearer %s"\n' "$token" > "$cfg"
base="http://127.0.0.1:$port"
enrolled="$(curl --fail --silent --show-error -K "$cfg" -H 'Content-Type: application/json' -d '{"type":"enable_account_access","remote_access_confirmed":true}' "$base/api/v1/remote/devices")"
desktop_id="$(printf '%s' "$enrolled" | sed -n 's/.*"desktop_id"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' | head -n 1)"
printf '\036NOYCE-ALWAYS-ON-FINISH\036\n'
echo ok=yes
printf 'desktop_id=%s\n' "$desktop_id"
exit 0"#
        .to_owned()
}

/// Generates the status probe script that checks service health, loopback daemon, version,
/// enrollment, desktop ID, linger, and managed install metadata.
#[must_use]
pub fn status_script(platform: RemotePlatform) -> String {
    if platform == RemotePlatform::Windows {
        return format!(
            r#"$ErrorActionPreference = 'SilentlyContinue'
Write-Output ([char]0x1e + 'NOYCE-ALWAYS-ON-STATUS' + [char]0x1e)
$nh = if ($env:NOYCE_HOME) {{ $env:NOYCE_HOME }} else {{ Join-Path $env:USERPROFILE '.noyce' }}
$managedPath = Join-Path $nh 'always-on-managed.json'
if (Test-Path $managedPath) {{
  $m = (Get-Content -Path $managedPath -Raw) -replace '\r?\n', ''
  Write-Output ('managed=' + $m)
}}
$bin = Join-Path $env:LOCALAPPDATA 'Noyce\bin\noyce.exe'
if (-not (Test-Path $bin)) {{
  $cmd = Get-Command noyce -ErrorAction SilentlyContinue
  if ($cmd) {{ $bin = $cmd.Source }} else {{ $bin = '' }}
}}
if ($bin -and (Test-Path $bin)) {{
  Write-Output ('install_path=' + $bin)
  Write-Output ('version=' + (& $bin --version 2>$null | Select-Object -First 1))
}}
$task = schtasks.exe /Query /TN {task_q} /FO LIST 2>$null
if ($LASTEXITCODE -eq 0) {{
  Write-Output 'service_kind=scheduled_task'
  if ($task -match 'Running') {{ Write-Output 'service_active=yes' }} else {{ Write-Output 'service_active=no' }}
}}
$infoPath = Join-Path $nh 'daemon.json'
if (Test-Path $infoPath) {{
  $info = Get-Content -Path $infoPath -Raw | ConvertFrom-Json
  $headers = @{{ Authorization = ('Bearer ' + $info.token) }}
  $base = 'http://127.0.0.1:' + $info.port
  try {{
    $sess = Invoke-RestMethod -Uri "$base/api/v1/auth/session" -Headers $headers -Method Get -TimeoutSec 5
    Write-Output 'daemon_running=yes'
    if ($sess.paired -eq $true) {{ Write-Output 'signed_in=yes' }} else {{ Write-Output 'signed_in=no' }}
    $devs = Invoke-RestMethod -Uri "$base/api/v1/remote/devices" -Headers $headers -Method Get -TimeoutSec 5
    Write-Output ('desktop_id=' + $devs.desktop_id)
    if ($devs.account_access -eq $true -or $devs.remote_enabled -eq $true) {{ Write-Output 'enrolled=yes' }} else {{ Write-Output 'enrolled=no' }}
  }} catch {{
    Write-Output 'daemon_running=no'
  }}
}} else {{
  Write-Output 'daemon_running=no'
}}
exit 0"#,
            task_q = powershell_quote(WINDOWS_TASK_NAME),
        );
    }

    format!(
        r#"printf '\036NOYCE-ALWAYS-ON-STATUS\036\n'
home_dir="${{NOYCE_HOME:-$HOME/.noyce}}"
if [ -f "$home_dir/always-on-managed.json" ]; then
  printf 'managed=%s\n' "$(tr -d '\r\n' < "$home_dir/always-on-managed.json")"
fi
noyce_bin=""
for candidate in "${{NOYCE_INSTALL_DIR:-$HOME/.local/bin}}/noyce" "$(command -v noyce 2>/dev/null)"; do
  if [ -n "$candidate" ] && [ -x "$candidate" ]; then
    noyce_bin="$candidate"
    break
  fi
done
if [ -n "$noyce_bin" ]; then
  printf 'install_path=%s\n' "$noyce_bin"
  printf 'version=%s\n' "$("$noyce_bin" --version 2>/dev/null | head -n 1)"
fi
if [ -f "$HOME/.config/systemd/user/{SYSTEMD_UNIT_NAME}" ]; then
  echo service_kind=systemd
  if systemctl --user is-active --quiet {SYSTEMD_UNIT_NAME} 2>/dev/null; then
    echo service_active=yes
  else
    echo service_active=no
  fi
  if command -v loginctl >/dev/null 2>&1 && loginctl show-user "${{USER:-$(id -un)}}" -p Linger 2>/dev/null | grep -qi 'Linger=yes'; then
    echo linger=yes
  else
    echo linger=no
  fi
elif [ -f "$HOME/Library/LaunchAgents/{LAUNCHD_LABEL}.plist" ]; then
  echo service_kind=launchd
  if launchctl print "gui/$(id -u)/{LAUNCHD_LABEL}" >/dev/null 2>&1 || launchctl list 2>/dev/null | grep -q "{LAUNCHD_LABEL}"; then
    echo service_active=yes
  else
    echo service_active=no
  fi
elif command -v tmux >/dev/null 2>&1 && tmux has-session -t "={TMUX_SESSION_NAME}" 2>/dev/null; then
  echo service_kind=tmux
  echo service_active=yes
fi
info="$home_dir/daemon.json"
if [ -f "$info" ] && command -v curl >/dev/null 2>&1; then
  port="$(sed -n 's/.*"port"[[:space:]]*:[[:space:]]*\([0-9][0-9]*\).*/\1/p' "$info" | head -n 1)"
  token="$(sed -n 's/.*"token"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' "$info" | head -n 1)"
  if [ -n "$port" ] && [ -n "$token" ]; then
    cfg="$(mktemp)"
    chmod 600 "$cfg"
    printf 'header = "Authorization: Bearer %s"\n' "$token" > "$cfg"
    base="http://127.0.0.1:$port"
    if sess="$(curl --fail --silent --max-time 5 -K "$cfg" "$base/api/v1/auth/session" 2>/dev/null)"; then
      echo daemon_running=yes
      if printf '%s' "$sess" | grep -q '"paired"[[:space:]]*:[[:space:]]*true'; then
        echo signed_in=yes
      else
        echo signed_in=no
      fi
      if devs="$(curl --fail --silent --max-time 5 -K "$cfg" "$base/api/v1/remote/devices" 2>/dev/null)"; then
        did="$(printf '%s' "$devs" | sed -n 's/.*"desktop_id"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' | head -n 1)"
        [ -n "$did" ] && printf 'desktop_id=%s\n' "$did"
        if printf '%s' "$devs" | grep -Eq '"(account_access|remote_enabled)"[[:space:]]*:[[:space:]]*true'; then
          echo enrolled=yes
        else
          echo enrolled=no
        fi
      fi
    else
      echo daemon_running=no
    fi
    rm -f "$cfg"
  else
    echo daemon_running=no
  fi
else
  echo daemon_running=no
fi
exit 0"#
    )
}

/// Parses output from [`status_script`] into a structured [`RemoteAlwaysOnStatus`].
///
/// # Errors
/// Returns an error if the status marker is missing.
pub fn parse_status_output(stdout: &str, checked_at: &str) -> Result<RemoteAlwaysOnStatus, String> {
    let start = stdout
        .find(STATUS_MARKER)
        .ok_or_else(|| "Remote machine did not return always-on status.".to_owned())?;
    let mut status = RemoteAlwaysOnStatus {
        checked_at: Some(checked_at.to_owned()),
        ..RemoteAlwaysOnStatus::default()
    };
    let mut has_managed = false;

    for raw_line in stdout[start..].lines().skip(1) {
        let line = raw_line.trim_end_matches('\r');
        let Some((key, val)) = line.split_once('=') else {
            continue;
        };
        let val = val.trim();
        match key {
            "managed" => {
                if let Ok(v) = serde_json::from_str::<Value>(val) {
                    has_managed = true;
                    status.installed_by_noyce = v["installed_by_noyce"].as_bool().unwrap_or(false);
                    if let Some(sk) = v["service_kind"].as_str().and_then(ServiceKind::parse) {
                        status.service_kind.get_or_insert(sk);
                    }
                    if let Some(im) = v["install_method"].as_str().and_then(InstallMethod::parse) {
                        status.install_method = Some(im);
                    }
                    if let Some(p) = v["install_path"].as_str().filter(|s| !s.is_empty()) {
                        status.install_path.get_or_insert_with(|| p.to_owned());
                    }
                    if let Some(ver) = v["version"].as_str().and_then(parse_noyce_version_line) {
                        status.version.get_or_insert(ver);
                    }
                }
            }
            "install_path" if !val.is_empty() => status.install_path = Some(val.to_owned()),
            "version" => {
                if let Some(ver) = parse_noyce_version_line(val) {
                    status.version = Some(ver);
                }
            }
            "service_kind" => status.service_kind = ServiceKind::parse(val),
            "service_active" => status.service_active = val == "yes",
            "linger" => status.linger_enabled = val == "yes",
            "daemon_running" => status.daemon_running = val == "yes",
            "signed_in" => status.signed_in = val == "yes",
            "desktop_id" if val.len() == 32 && val.bytes().all(|b| b.is_ascii_hexdigit()) => {
                status.desktop_id = Some(val.to_ascii_lowercase());
            }
            "enrolled" => status.enrolled = val == "yes",
            _ => {}
        }
    }

    status.state = if status.daemon_running && status.signed_in && status.enrolled {
        status.last_seen = Some(checked_at.to_owned());
        AlwaysOnRunState::Running
    } else if status.daemon_running && !status.signed_in && (has_managed || status.service_active) {
        AlwaysOnRunState::AwaitingSignIn
    } else if has_managed || status.service_kind.is_some() {
        AlwaysOnRunState::Stopped
    } else {
        AlwaysOnRunState::NotConfigured
    };

    Ok(status)
}

/// Generates the teardown script ("Turn off") that revokes Remote access, signs out the remote
/// daemon, stops and removes the service, and removes the Noyce binary ONLY when Noyce installed
/// it (tracked via `remove_binary` and `~/.noyce/always-on-managed.json`).
#[must_use]
pub fn teardown_script(
    platform: RemotePlatform,
    service_kind: Option<ServiceKind>,
    remove_binary: bool,
    install_method: Option<InstallMethod>,
    install_path: Option<&str>,
) -> String {
    if platform == RemotePlatform::Windows {
        let remove_bin_block = if remove_binary {
            match install_method {
                Some(InstallMethod::Npm) => "npm uninstall -g @noycedev/cli 2>$null\n".to_owned(),
                _ => {
                    let dir_expr = install_path
                        .filter(|p| !p.trim().is_empty())
                        .map(|p| format!("Split-Path -Parent {}", powershell_quote(p.trim())))
                        .unwrap_or_else(|| "Join-Path $env:LOCALAPPDATA 'Noyce\\bin'".to_owned());
                    format!(
                        "$binDir = {dir_expr}\n\
Remove-Item -Path (Join-Path $binDir 'noyce.exe') -Force -ErrorAction SilentlyContinue\n\
Remove-Item -Path (Join-Path $binDir 'LICENSE') -Force -ErrorAction SilentlyContinue\n\
Remove-Item -Path (Join-Path $binDir 'THIRD_PARTY_NOTICES.html') -Force -ErrorAction SilentlyContinue\n"
                    )
                }
            }
        } else {
            String::new()
        };
        return format!(
            r#"$ErrorActionPreference = 'SilentlyContinue'
$nh = if ($env:NOYCE_HOME) {{ $env:NOYCE_HOME }} else {{ Join-Path $env:USERPROFILE '.noyce' }}
$infoPath = Join-Path $nh 'daemon.json'
if (Test-Path $infoPath) {{
  $info = Get-Content -Path $infoPath -Raw | ConvertFrom-Json
  $headers = @{{ Authorization = ('Bearer ' + $info.token) }}
  $base = 'http://127.0.0.1:' + $info.port
  Invoke-RestMethod -Uri "$base/api/v1/remote/revoke" -Headers $headers -Method Post -TimeoutSec 5 | Out-Null
  Invoke-RestMethod -Uri "$base/api/v1/auth/session" -Headers $headers -Method Delete -TimeoutSec 5 | Out-Null
}}
schtasks.exe /End /TN {task_q} 2>$null | Out-Null
schtasks.exe /Delete /TN {task_q} /F 2>$null | Out-Null
if (Get-Command tmux -ErrorAction SilentlyContinue) {{ tmux kill-session -t '={TMUX_SESSION_NAME}' 2>$null }}
{remove_bin_block}Remove-Item -Path (Join-Path $nh 'always-on-managed.json') -Force -ErrorAction SilentlyContinue
Write-Output 'teardown=ok'
exit 0"#,
            task_q = powershell_quote(WINDOWS_TASK_NAME),
        );
    }

    let stop_service = match service_kind {
        Some(ServiceKind::SystemdUser) => format!(
            r#"if command -v systemctl >/dev/null 2>&1; then
  systemctl --user disable --now {SYSTEMD_UNIT_NAME} >/dev/null 2>&1 || true
fi
rm -f "$HOME/.config/systemd/user/{SYSTEMD_UNIT_NAME}"
if command -v systemctl >/dev/null 2>&1; then
  systemctl --user daemon-reload >/dev/null 2>&1 || true
fi"#
        ),
        Some(ServiceKind::Launchd) => format!(
            r#"plist="$HOME/Library/LaunchAgents/{LAUNCHD_LABEL}.plist"
if command -v launchctl >/dev/null 2>&1; then
  launchctl bootout "gui/$(id -u)" "$plist" >/dev/null 2>&1 || launchctl unload -w "$plist" >/dev/null 2>&1 || true
fi
rm -f "$plist""#
        ),
        Some(ServiceKind::TmuxFallback) => format!(
            r#"if command -v tmux >/dev/null 2>&1; then
  tmux kill-session -t "={TMUX_SESSION_NAME}" >/dev/null 2>&1 || true
fi"#
        ),
        _ => format!(
            r#"if [ -f "$HOME/.config/systemd/user/{SYSTEMD_UNIT_NAME}" ]; then
  systemctl --user disable --now {SYSTEMD_UNIT_NAME} >/dev/null 2>&1 || true
  rm -f "$HOME/.config/systemd/user/{SYSTEMD_UNIT_NAME}"
  systemctl --user daemon-reload >/dev/null 2>&1 || true
fi
if [ -f "$HOME/Library/LaunchAgents/{LAUNCHD_LABEL}.plist" ]; then
  launchctl bootout "gui/$(id -u)" "$HOME/Library/LaunchAgents/{LAUNCHD_LABEL}.plist" >/dev/null 2>&1 || true
  rm -f "$HOME/Library/LaunchAgents/{LAUNCHD_LABEL}.plist"
fi
if command -v tmux >/dev/null 2>&1; then
  tmux kill-session -t "={TMUX_SESSION_NAME}" >/dev/null 2>&1 || true
fi"#
        ),
    };

    let remove_bin_block = if remove_binary {
        match install_method {
            Some(InstallMethod::Npm) => {
                "if command -v npm >/dev/null 2>&1; then npm uninstall -g @noycedev/cli >/dev/null 2>&1 || true; fi\n".to_owned()
            }
            _ => {
                let path_val = install_path
                    .and_then(|p| validate_binary_path(p).ok())
                    .map(|p| posix_quote(&p))
                    .unwrap_or_else(|| "\"${NOYCE_INSTALL_DIR:-$HOME/.local/bin}/noyce\"".to_owned());
                format!(
                    r#"target_bin={path_val}
case "$target_bin" in
  */noyce)
    rm -f "$target_bin"
    rm -rf "$(dirname "$target_bin")/noyce-licenses"
    ;;
esac
"#
                )
            }
        }
    } else {
        String::new()
    };

    format!(
        r#"home_dir="${{NOYCE_HOME:-$HOME/.noyce}}"
info="$home_dir/daemon.json"
if [ -f "$info" ] && command -v curl >/dev/null 2>&1; then
  port="$(sed -n 's/.*"port"[[:space:]]*:[[:space:]]*\([0-9][0-9]*\).*/\1/p' "$info" | head -n 1)"
  token="$(sed -n 's/.*"token"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' "$info" | head -n 1)"
  if [ -n "$port" ] && [ -n "$token" ]; then
    cfg="$(mktemp)"
    chmod 600 "$cfg"
    printf 'header = "Authorization: Bearer %s"\n' "$token" > "$cfg"
    base="http://127.0.0.1:$port"
    curl --silent --max-time 5 -K "$cfg" -X POST "$base/api/v1/remote/revoke" >/dev/null 2>&1 || true
    curl --silent --max-time 5 -K "$cfg" -X DELETE "$base/api/v1/auth/session" >/dev/null 2>&1 || true
    rm -f "$cfg"
  fi
fi
{stop_service}
{remove_bin_block}rm -f "$home_dir/always-on-managed.json"
echo teardown=ok
exit 0"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn linux_probe() -> HostProbe {
        HostProbe {
            platform: RemotePlatform::Linux,
            arch: RemoteArch::X86_64,
            has_systemctl_user: true,
            has_loginctl: true,
            has_launchctl: false,
            has_schtasks: false,
            has_tmux: true,
            has_curl: true,
            has_sha256: true,
            has_npm: true,
            existing_noyce_path: None,
            existing_noyce_version: None,
            already_signed_in: false,
        }
    }

    #[test]
    fn checksum_manifest_parses_lf_crlf_and_rejects_missing_or_ambiguous() {
        let digest_a = "a".repeat(64);
        let digest_b = "b".repeat(64);
        let manifest = format!(
            "# release checksums\r\n\
             {digest_a}  noyce-v2.4.1-linux-x86_64.tar.gz\r\n\
             {digest_b} *Noyce-v2.4.1-windows-x64.zip\n"
        );
        assert_eq!(
            parse_sha256sums(&manifest, "noyce-v2.4.1-linux-x86_64.tar.gz").expect("linux"),
            digest_a
        );
        assert_eq!(
            parse_sha256sums(&manifest, "Noyce-v2.4.1-windows-x64.zip").expect("win"),
            digest_b
        );
        assert!(parse_sha256sums(&manifest, "noyce-v2.4.1-darwin-aarch64.tar.gz").is_err());

        let dup = format!(
            "{digest_a}  noyce-v2.4.1-linux-x86_64.tar.gz\n\
             {digest_b}  noyce-v2.4.1-linux-x86_64.tar.gz\n"
        );
        assert!(parse_sha256sums(&dup, "noyce-v2.4.1-linux-x86_64.tar.gz").is_err());

        assert!(verify_sha256_hex(&digest_a, &digest_a.to_ascii_uppercase()).is_ok());
        assert!(verify_sha256_hex(&digest_a, &digest_b).is_err());
        assert!(verify_sha256_hex("short", &digest_a).is_err());
    }

    #[test]
    fn selects_service_for_linux_macos_windows_and_tmux_fallback() {
        let mut p = linux_probe();
        assert_eq!(
            select_service_kind(&p).expect("linux systemd"),
            ServiceKind::SystemdUser
        );

        p.has_systemctl_user = false;
        assert_eq!(
            select_service_kind(&p).expect("linux tmux"),
            ServiceKind::TmuxFallback
        );

        p.has_tmux = false;
        assert!(select_service_kind(&p).is_err());

        let mac = HostProbe {
            platform: RemotePlatform::Macos,
            arch: RemoteArch::Aarch64,
            has_systemctl_user: false,
            has_loginctl: false,
            has_launchctl: true,
            has_schtasks: false,
            has_tmux: true,
            has_curl: true,
            has_sha256: true,
            has_npm: false,
            existing_noyce_path: None,
            existing_noyce_version: None,
            already_signed_in: false,
        };
        assert_eq!(
            select_service_kind(&mac).expect("mac launchd"),
            ServiceKind::Launchd
        );

        let mut win = linux_probe();
        win.platform = RemotePlatform::Windows;
        win.has_systemctl_user = false;
        win.has_schtasks = true;
        assert_eq!(
            select_service_kind(&win).expect("win task"),
            ServiceKind::WindowsScheduledTask
        );
        win.has_schtasks = false;
        assert_eq!(
            select_service_kind(&win).expect("win tmux fallback"),
            ServiceKind::TmuxFallback
        );
    }

    #[test]
    fn builds_transparent_step_plan_for_confirmation_with_optional_sign_in_sync() {
        let probe = linux_probe();
        let plan = build_plan(&probe, "2.4.1", false).expect("plan");
        assert_eq!(plan.version, "2.4.1");
        assert_eq!(plan.service_kind, ServiceKind::SystemdUser);
        assert_eq!(plan.install_method, InstallMethod::ReleaseArchive);
        assert_eq!(plan.steps.len(), 4);
        assert_eq!(plan.steps[0].id, "install");
        assert!(plan.steps[0].detail.contains("SHA256SUMS-v2.4.1.txt"));
        assert!(plan.steps[1].detail.contains("127.0.0.1"));
        assert!(plan.steps[2].detail.contains("never copied"));
        assert!(plan.steps[3].detail.contains("noyce host enroll --confirm"));

        let with_sync = build_plan(&probe, "2.4.1", true).expect("plan with sync");
        assert_eq!(with_sync.steps.len(), 5);
        assert_eq!(with_sync.steps[4].id, "sign_in_sync");

        let mut fallback = probe;
        fallback.has_systemctl_user = false;
        fallback.has_curl = false;
        let fb_plan = build_plan(&fallback, "2.4.1", false).expect("fallback plan");
        assert_eq!(fb_plan.service_kind, ServiceKind::TmuxFallback);
        assert_eq!(fb_plan.install_method, InstallMethod::Npm);
        assert!(
            fb_plan
                .service_note
                .as_deref()
                .is_some_and(|n| n.contains("reboot"))
        );
    }

    #[test]
    fn parses_probe_output_for_unix_and_windows() {
        let unix_out = format!(
            "Welcome banner\n{PROBE_MARKER}\nos=Linux\narch=aarch64\nsystemctl_user=yes\nloginctl=yes\nlaunchctl=no\nschtasks=no\ntmux=yes\ncurl=yes\nsha256=yes\nnpm=no\nnoyce_path=/home/dev/.local/bin/noyce\nnoyce_version=noyce 2.4.1\nsigned_in=no\n"
        );
        let parsed = parse_probe_output(&unix_out).expect("unix probe");
        assert_eq!(parsed.platform, RemotePlatform::Linux);
        assert_eq!(parsed.arch, RemoteArch::Aarch64);
        assert!(parsed.has_systemctl_user);
        assert_eq!(parsed.existing_noyce_version.as_deref(), Some("2.4.1"));

        let win_out = format!(
            "{PROBE_MARKER}\r\nos=windows\r\narch=AMD64\r\nschtasks=yes\r\ntmux=no\r\ncurl=yes\r\nsha256=yes\r\nnpm=yes\r\nsigned_in=yes\r\n"
        );
        let win = parse_probe_output(&win_out).expect("win probe");
        assert_eq!(win.platform, RemotePlatform::Windows);
        assert_eq!(win.arch, RemoteArch::X86_64);
        assert!(win.has_schtasks);
        assert!(win.already_signed_in);
    }

    #[test]
    fn generates_install_service_oauth_and_teardown_scripts_safely() {
        let digest = "c".repeat(64);
        let install_sh = install_unix_script(
            "2.4.1",
            RemotePlatform::Linux,
            RemoteArch::X86_64,
            DEFAULT_DOWNLOADS_BASE_URL,
            Some(&digest),
            InstallMethod::ReleaseArchive,
        )
        .expect("install sh");
        assert!(install_sh.contains("noyce-v2.4.1-linux-x86_64.tar.gz"));
        assert!(install_sh.contains("SHA256SUMS-v$VERSION.txt"));
        assert!(install_sh.contains(&digest));

        let install_ps = install_windows_script(
            "2.4.1",
            RemoteArch::X86_64,
            DEFAULT_DOWNLOADS_BASE_URL,
            Some(&digest),
            InstallMethod::ReleaseArchive,
        )
        .expect("install ps");
        assert!(install_ps.contains("Noyce-v2.4.1-windows-x64.zip"));
        assert!(install_ps.contains("Get-FileHash"));

        let systemd = service_setup_script(
            ServiceKind::SystemdUser,
            RemotePlatform::Linux,
            "/home/dev/.local/bin/noyce",
            "2.4.1",
            true,
            InstallMethod::ReleaseArchive,
        )
        .expect("systemd");
        assert!(systemd.contains("ExecStart=/home/dev/.local/bin/noyce daemon --headless"));
        assert!(systemd.contains("loginctl enable-linger"));
        assert!(systemd.contains("always-on-managed.json"));

        let launchd = service_setup_script(
            ServiceKind::Launchd,
            RemotePlatform::Macos,
            "/Users/dev/.local/bin/noyce",
            "2.4.1",
            true,
            InstallMethod::ReleaseArchive,
        )
        .expect("launchd");
        assert!(launchd.contains("dev.noyce.headless"));
        assert!(launchd.contains("<string>--headless</string>"));
        assert!(launchd.contains("launchctl bootstrap"));

        let win_task = service_setup_script(
            ServiceKind::WindowsScheduledTask,
            RemotePlatform::Windows,
            r"C:\Users\dev\AppData\Local\Noyce\bin\noyce.exe",
            "2.4.1",
            true,
            InstallMethod::ReleaseArchive,
        )
        .expect("win task");
        assert!(win_task.contains("schtasks.exe /Create"));
        assert!(win_task.contains("NoyceHeadlessDaemon"));

        let finish_sh = oauth_finish_script(RemotePlatform::Linux);
        assert!(finish_sh.contains("read -r code"));
        assert!(finish_sh.contains("/api/v1/auth/oauth/finish"));
        assert!(finish_sh.contains("enable_account_access"));

        let teardown_keep = teardown_script(
            RemotePlatform::Linux,
            Some(ServiceKind::SystemdUser),
            false,
            Some(InstallMethod::ReleaseArchive),
            Some("/home/dev/.local/bin/noyce"),
        );
        assert!(teardown_keep.contains("/api/v1/remote/revoke"));
        assert!(teardown_keep.contains("systemctl --user disable --now noyce.service"));
        assert!(!teardown_keep.contains("rm -f \"$target_bin\""));

        let teardown_rm = teardown_script(
            RemotePlatform::Linux,
            Some(ServiceKind::SystemdUser),
            true,
            Some(InstallMethod::ReleaseArchive),
            Some("/home/dev/.local/bin/noyce"),
        );
        assert!(teardown_rm.contains("rm -f \"$target_bin\""));
    }

    #[test]
    fn parses_status_and_oauth_outputs() {
        let running_out = format!(
            "motd\n{STATUS_MARKER}\n\
             managed={{\"version\":\"2.4.1\",\"service_kind\":\"systemd\",\"installed_by_noyce\":true,\"install_method\":\"release_archive\",\"install_path\":\"/home/dev/.local/bin/noyce\"}}\n\
             install_path=/home/dev/.local/bin/noyce\n\
             version=noyce 2.4.1\n\
             service_kind=systemd\n\
             service_active=yes\n\
             linger=yes\n\
             daemon_running=yes\n\
             signed_in=yes\n\
             desktop_id=0123456789abcdef0123456789abcdef\n\
             enrolled=yes\n"
        );
        let parsed = parse_status_output(&running_out, "2026-12-20T12:00:00Z").expect("running");
        assert_eq!(parsed.state, AlwaysOnRunState::Running);
        assert_eq!(parsed.version.as_deref(), Some("2.4.1"));
        assert_eq!(parsed.service_kind, Some(ServiceKind::SystemdUser));
        assert!(parsed.linger_enabled);
        assert!(parsed.installed_by_noyce);
        assert_eq!(
            parsed.desktop_id.as_deref(),
            Some("0123456789abcdef0123456789abcdef")
        );
        assert_eq!(parsed.last_seen.as_deref(), Some("2026-12-20T12:00:00Z"));

        let awaiting_out = format!(
            "{STATUS_MARKER}\n\
             managed={{\"service_kind\":\"tmux\",\"installed_by_noyce\":true}}\n\
             service_kind=tmux\n\
             service_active=yes\n\
             daemon_running=yes\n\
             signed_in=no\n\
             enrolled=no\n"
        );
        let awaiting =
            parse_status_output(&awaiting_out, "2026-12-20T12:00:00Z").expect("awaiting");
        assert_eq!(awaiting.state, AlwaysOnRunState::AwaitingSignIn);

        let stopped_out = format!(
            "{STATUS_MARKER}\n\
             managed={{\"service_kind\":\"launchd\",\"installed_by_noyce\":false}}\n\
             service_kind=launchd\n\
             service_active=no\n\
             daemon_running=no\n"
        );
        let stopped = parse_status_output(&stopped_out, "2026-12-20T12:00:00Z").expect("stopped");
        assert_eq!(stopped.state, AlwaysOnRunState::Stopped);
        assert!(!stopped.installed_by_noyce);

        let oauth_url = format!(
            "{OAUTH_MARKER}\nurl=https://example.supabase.co/auth/v1/authorize?provider=github&redirect_to=https%3A%2F%2Fnoyce.dev%2Fauth%2Fcli&code_challenge=abc\n"
        );
        assert!(matches!(
            parse_oauth_start_output(&oauth_url).expect("url"),
            OAuthStartOutcome::AuthorizeUrl(u) if u.contains("provider=github")
        ));
        let bad_oauth = format!("{OAUTH_MARKER}\nurl=http://evil.example/steal\n");
        assert!(parse_oauth_start_output(&bad_oauth).is_err());
    }
}

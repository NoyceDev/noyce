//! Pure update manifest parsing, SemVer comparison, URL validation, and
//! checksum/signature verification (`SPEC §6.4`, ADR 0033).

use std::collections::BTreeMap;

use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Check interval for background update manifest polling (6 hours).
pub const UPDATE_CHECK_INTERVAL_SECS: u64 = 6 * 3600;

/// Platform entry in `latest.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdatePlatformAsset {
    /// HTTPS download URL for this platform installer or archive.
    pub url: String,
    /// Required lowercase/uppercase 64-char SHA-256 hex digest.
    pub sha256: String,
    /// Optional 64-byte Ed25519 signature encoded as 128-char hex or base64.
    #[serde(default)]
    pub signature: Option<String>,
    /// Ed25519 signature over `asset_signature_payload(version, platform, &sha256)` (128-char hex).
    /// Optional for backward compatibility with older manifests.
    #[serde(default)]
    pub asset_signature: Option<String>,
    /// Optional explicit asset file name.
    #[serde(default)]
    pub file_name: Option<String>,
}

/// Signed/hash-verified update manifest JSON (`latest.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateManifest {
    /// Release SemVer string (e.g. `"0.9.5"`).
    pub version: String,
    /// Ed25519 signature over `version_signature_payload(&version)` (128-char hex).
    /// Optional for backward compatibility with older manifests.
    #[serde(default)]
    pub version_signature: Option<String>,
    /// Optional RFC 3339 publication timestamp.
    #[serde(default)]
    pub pub_date: Option<String>,
    /// Optional release notes URL.
    #[serde(default)]
    pub notes_url: Option<String>,
    /// Per-target packages (`win32-x64`, `darwin-arm64`, `linux-x64`, etc.).
    #[serde(default)]
    pub platforms: BTreeMap<String, UpdatePlatformAsset>,
    /// Optional current Remote relay WebSocket URL, published alongside releases so the
    /// relay backend can move (e.g. after a provider outage) without shipping a new build.
    /// Desktops only adopt this when [`is_valid_wss_relay_url`] accepts it; the connection
    /// itself is re-validated before use regardless (`SPEC` Remote relay notes).
    #[serde(default)]
    pub remote_relay_url: Option<String>,
}

/// Returns `true` when `url` is a clean, single-segment `wss://.../relay` endpoint: the
/// shape required of a Remote relay URL published in the update manifest. Stricter than
/// what a desktop accepts locally for development (plain `ws://127.0.0.1:*`/`localhost:*`
/// is never valid here), since this value arrives over the network.
#[must_use]
pub fn is_valid_wss_relay_url(url: &str) -> bool {
    url.starts_with("wss://")
        && url.len() <= 512
        && url.ends_with("/relay")
        && !url.contains(['?', '#', '&'])
}

/// Lifecycle state of in-app desktop auto-update.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateStateKind {
    /// Running the latest known release.
    UpToDate,
    /// Newer release found in manifest (pending download).
    Available,
    /// Downloading and verifying installer in the background.
    Downloading,
    /// Verified installer is staged on disk; waits for user click or quit.
    Ready,
    /// Automatic update checks opted out by user or env.
    Disabled,
    /// Last check or download failed open.
    Error,
}

/// How this copy of Noyce moves to a newer version.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateMethod {
    /// The desktop app downloads and verifies the installer itself, then installs on restart.
    #[default]
    InApp,
    /// The person downloads the new version from the downloads page (`update_url`); nothing
    /// is downloaded for them, since the release has no installer this copy can run.
    Download,
    /// Installed from npm: the person runs `update_command`; no installer is downloaded.
    Npm,
    /// Installed by Homebrew (`noycedev/noyce` tap): the person runs `update_command`.
    Homebrew,
    /// Installed from the AUR package `noyce-bin`: the person runs `update_command`.
    Aur,
    /// The `noyce` command on its own, which replaces itself when the person runs `noyce update`.
    Cli,
}

/// What a person has to do so that this copy can update itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateNeeds {
    /// Give the system their password once per update (Linux packages).
    Password,
    /// Move the macOS app to Applications: it runs from its disk image or from Downloads.
    Move,
    /// Someone who may change the folder Noyce is in has to install it.
    Access,
}

/// What this computer remembers about its own updates (`updates/state.json`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateMemory {
    /// The version that ran last.
    pub last: Option<String>,
    /// The version that ran before it, which the person can go back to.
    pub before: Option<String>,
    /// A version not to install by itself again.
    pub held: Option<HeldUpdate>,
}

/// A version Noyce does not install by itself, until the person asks or a newer one is out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldUpdate {
    /// The version.
    pub version: String,
    /// Why it did not work; none when the person went back from it.
    pub failed: Option<String>,
}

impl UpdateMemory {
    /// Notes that `version` is running now.
    pub fn runs(&mut self, version: &str) {
        if self.last.as_deref() != Some(version) {
            self.before = self.last.replace(version.to_owned());
        }
        if self
            .held
            .as_ref()
            .is_some_and(|held| !is_newer_version(version, &held.version))
        {
            self.held = None;
        }
    }

    /// The version to go back to from `current`: an older one that ran before it.
    #[must_use]
    pub fn back_from(&self, current: &str) -> Option<&str> {
        self.before
            .as_deref()
            .filter(|before| is_newer_version(before, current))
    }
}

impl UpdateMethod {
    /// The command that updates a copy installed by a package manager, `None` for copies
    /// that update in the app or from the downloads page.
    #[must_use]
    pub const fn update_command(self) -> Option<&'static str> {
        match self {
            Self::Npm => Some(NPM_UPDATE_COMMAND),
            Self::Homebrew => Some(HOMEBREW_UPDATE_COMMAND),
            Self::Aur => Some(AUR_UPDATE_COMMAND),
            Self::Cli => Some(CLI_UPDATE_COMMAND),
            Self::InApp | Self::Download => None,
        }
    }
}

/// Command that updates the `noyce` command installed on its own.
pub const CLI_UPDATE_COMMAND: &str = "noyce update";

/// npm command that updates a CLI installed from npm.
pub const NPM_UPDATE_COMMAND: &str = "npm install -g @noycedev/cli@latest";

/// Homebrew command that updates a CLI installed from the `noycedev/noyce` tap.
pub const HOMEBREW_UPDATE_COMMAND: &str = "brew upgrade noyce";

/// AUR helper command that updates the `noyce-bin` package (pacman alone cannot).
pub const AUR_UPDATE_COMMAND: &str = "yay -S noyce-bin";

/// Snapshot exposed to Electron and local console Settings via `/api/v1/update/status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateStatus {
    /// Current lifecycle state.
    pub state: UpdateStateKind,
    /// Running version (`CARGO_PKG_VERSION`).
    pub current_version: String,
    /// Manifest target version when newer.
    pub available_version: Option<String>,
    /// Verified local installer path inside `NOYCE_HOME/updates/`.
    pub downloaded_path: Option<String>,
    /// Expected/verified SHA-256 hex digest of `downloaded_path`.
    pub sha256: Option<String>,
    /// Opt-out preference persisted locally (default `true`).
    pub auto_update_enabled: bool,
    /// RFC 3339 timestamp of the last check attempt.
    pub last_checked_at: Option<String>,
    /// Short non-fatal error summary when in `Error` state.
    pub last_error: Option<String>,
    /// How this copy updates: in the app, from the downloads page, or with a package manager.
    #[serde(default)]
    pub method: UpdateMethod,
    /// What the person has to do so that this copy can update itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needs: Option<UpdateNeeds>,
    /// An older version this copy can go back to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub back_to: Option<String>,
    /// The available version is not installed by itself, and why.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<HeldUpdate>,
    /// Whether Noyce can run `update_command` itself.
    #[serde(default)]
    pub can_run: bool,
    /// Downloads page to open when `method` is `download`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_url: Option<String>,
    /// Command to run when `method` is a package manager (`npm`, `homebrew`, `aur`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_command: Option<String>,
}

impl UpdateStatus {
    /// Builds an initial up-to-date status snapshot.
    #[must_use]
    pub fn initial(current_version: &str, auto_update_enabled: bool) -> Self {
        Self {
            state: if auto_update_enabled {
                UpdateStateKind::UpToDate
            } else {
                UpdateStateKind::Disabled
            },
            current_version: current_version.to_owned(),
            available_version: None,
            downloaded_path: None,
            sha256: None,
            auto_update_enabled,
            last_checked_at: None,
            last_error: None,
            method: UpdateMethod::InApp,
            needs: None,
            back_to: None,
            held: None,
            can_run: false,
            update_url: None,
            update_command: None,
        }
    }
}

/// Canonical `(major, minor, patch)` SemVer comparison; ignores invalid/prerelease versions.
#[must_use]
pub fn parse_stable_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw.trim().strip_prefix('v').unwrap_or(raw.trim());
    let mut parts = trimmed.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next()?.parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

/// Returns `true` when `candidate` is strictly newer than `current` (both stable SemVer).
#[must_use]
pub fn is_newer_version(current: &str, candidate: &str) -> bool {
    match (parse_stable_semver(current), parse_stable_semver(candidate)) {
        (Some(cur), Some(cand)) => cand > cur,
        _ => false,
    }
}

/// Maps OS + arch constants into manifest platform target keys.
#[must_use]
pub fn platform_target(os: &str, arch: &str) -> Option<&'static str> {
    match (os, arch) {
        ("windows", "x86_64") => Some("win32-x64"),
        ("windows", "aarch64") => Some("win32-arm64"),
        ("macos", "aarch64") => Some("darwin-arm64"),
        ("macos", "x86_64") => Some("darwin-x64"),
        ("linux", "x86_64") => Some("linux-x64"),
        ("linux", "aarch64") => Some("linux-arm64"),
        _ => None,
    }
}

/// Returns `true` when `url` is a clean HTTPS URL on an approved release origin.
#[must_use]
pub fn is_allowed_release_url(url: &str, allowed_prefixes: &[&str]) -> bool {
    if !url.starts_with("https://")
        || url.contains('@')
        || url.contains('?')
        || url.contains('#')
        || url.len() > 1024
    {
        return false;
    }
    allowed_prefixes.iter().any(|prefix| {
        !prefix.is_empty()
            && url
                .strip_prefix(prefix)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    })
}

/// Verifies `bytes` SHA-256 against a 64-character hex digest.
#[must_use]
pub fn verify_sha256_hex(bytes: &[u8], expected_hex: &str) -> bool {
    let expected = expected_hex.trim();
    if expected.len() != 64 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
        return false;
    }
    let digest = Sha256::digest(bytes);
    let actual_hex = digest
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    actual_hex.eq_ignore_ascii_case(expected)
}

/// Result of verifying `UpdateManifest::version_signature`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VersionSignatureStatus {
    /// Signature matches `version_signature_payload(&manifest.version)`.
    Valid,
    /// Manifest predates `version_signature` (backward-compatible, caller should warn).
    Missing,
    /// `version_signature` is present but invalid or signed for another version.
    Invalid,
}

/// Canonical message signed by `UpdateManifest::version_signature`.
#[must_use]
pub fn version_signature_payload(version: &str) -> String {
    format!("noyce-update-version:{version}")
}

/// Verifies `manifest.version_signature` against `public_key_hex`.
#[must_use]
pub fn verify_manifest_version_signature(
    manifest: &UpdateManifest,
    public_key_hex: &str,
) -> VersionSignatureStatus {
    let Some(sig_hex) = manifest.version_signature.as_deref() else {
        return VersionSignatureStatus::Missing;
    };
    let payload = version_signature_payload(&manifest.version);
    if verify_ed25519_hex(payload.as_bytes(), sig_hex, public_key_hex) {
        VersionSignatureStatus::Valid
    } else {
        VersionSignatureStatus::Invalid
    }
}

/// Canonical message signed by `UpdatePlatformAsset::asset_signature`.
#[must_use]
pub fn asset_signature_payload(version: &str, platform: &str, sha256_hex: &str) -> String {
    format!(
        "noyce-update-asset:v1\n{version}\n{platform}\n{}",
        sha256_hex.trim().to_ascii_lowercase()
    )
}

/// Verifies `asset.asset_signature` against `public_key_hex` for `(version, platform, asset.sha256)`.
#[must_use]
pub fn verify_manifest_asset_signature(
    version: &str,
    platform: &str,
    asset: &UpdatePlatformAsset,
    public_key_hex: &str,
) -> VersionSignatureStatus {
    let Some(sig_hex) = asset.asset_signature.as_deref() else {
        return VersionSignatureStatus::Missing;
    };
    let payload = asset_signature_payload(version, platform, &asset.sha256);
    if verify_ed25519_hex(payload.as_bytes(), sig_hex, public_key_hex) {
        VersionSignatureStatus::Valid
    } else {
        VersionSignatureStatus::Invalid
    }
}

/// Verifies an Ed25519 signature (128-char hex) over `bytes`.
#[must_use]
pub fn verify_ed25519_hex(bytes: &[u8], signature_hex: &str, public_key_hex: &str) -> bool {
    let Some(sig_bytes) = decode_fixed_hex::<64>(signature_hex.trim()) else {
        return false;
    };
    let Some(key_bytes) = decode_fixed_hex::<32>(public_key_hex.trim()) else {
        return false;
    };
    let Ok(key) = VerifyingKey::from_bytes(&key_bytes) else {
        return false;
    };
    let sig = Signature::from_bytes(&sig_bytes);
    key.verify(bytes, &sig).is_ok()
}

fn decode_fixed_hex<const N: usize>(hex: &str) -> Option<[u8; N]> {
    if hex.len() != N * 2 || !hex.is_ascii() {
        return None;
    }
    let mut out = [0_u8; N];
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

/// Validates and returns a safe single-segment installer file name.
#[must_use]
pub fn safe_asset_filename(url: &str, explicit_name: Option<&str>) -> Option<String> {
    let raw = explicit_name
        .filter(|s| !s.trim().is_empty())
        .or_else(|| url.rsplit('/').next())?;
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 128
        || trimmed.contains("..")
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
    {
        return None;
    }
    let allowed_ext = [
        ".exe",
        ".msi",
        ".zip",
        ".dmg",
        ".deb",
        ".rpm",
        ".AppImage",
        ".tar.gz",
    ]
    .iter()
    .any(|ext| trimmed.ends_with(ext));
    allowed_ext.then(|| trimmed.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    #[test]
    fn semver_comparison_rejects_downgrades_equal_and_prereleases() {
        assert!(is_newer_version("0.9.4", "0.9.5"));
        assert!(is_newer_version("0.9.4", "v1.0.0"));
        assert!(!is_newer_version("0.9.4", "0.9.4"));
        assert!(!is_newer_version("0.9.5", "0.9.4"));
        assert!(!is_newer_version("0.9.4", "0.9.5-rc.1"));
        assert!(!is_newer_version("0.9.4", "invalid"));
    }

    #[test]
    fn allowed_release_url_blocks_untrusted_origins_http_and_credentials() {
        let allowed = [
            "https://noyce.dev/downloads",
            "https://github.com/mwahaj36/gnomcode-releases/releases",
        ];
        assert!(is_allowed_release_url(
            "https://noyce.dev/downloads/Noyce-Setup.exe",
            &allowed
        ));
        assert!(is_allowed_release_url(
            "https://github.com/mwahaj36/gnomcode-releases/releases/download/v0.9.5/Noyce-Setup.exe",
            &allowed
        ));
        assert!(!is_allowed_release_url(
            "http://noyce.dev/downloads/Noyce-Setup.exe",
            &allowed
        ));
        assert!(!is_allowed_release_url(
            "https://evil.example/downloads/Noyce-Setup.exe",
            &allowed
        ));
        assert!(!is_allowed_release_url(
            "https://user@noyce.dev/downloads/Noyce-Setup.exe",
            &allowed
        ));
        assert!(!is_allowed_release_url(
            "https://noyce.dev/downloads/Noyce-Setup.exe?redirect=bad",
            &allowed
        ));
    }

    #[test]
    fn verifies_sha256_and_ed25519_signatures_strictly() {
        let payload = b"noyce verified installer bytes";
        let digest = Sha256::digest(payload);
        let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
        assert!(verify_sha256_hex(payload, &hex));
        assert!(!verify_sha256_hex(b"tampered bytes", &hex));
        assert!(!verify_sha256_hex(payload, "short"));

        let signing = SigningKey::from_bytes(&[7_u8; 32]);
        let verifying_hex: String = signing
            .verifying_key()
            .to_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let sig = signing.sign(payload);
        let sig_hex: String = sig.to_bytes().iter().map(|b| format!("{b:02x}")).collect();

        assert!(verify_ed25519_hex(payload, &sig_hex, &verifying_hex));
        assert!(!verify_ed25519_hex(
            b"tampered bytes",
            &sig_hex,
            &verifying_hex
        ));
    }

    #[test]
    fn rejects_path_traversal_and_unsafe_asset_filenames() {
        assert_eq!(
            safe_asset_filename("https://example.com/Noyce-Setup.exe", None).as_deref(),
            Some("Noyce-Setup.exe")
        );
        assert!(
            safe_asset_filename("https://example.com/../evil.exe", Some("../evil.exe")).is_none()
        );
        assert!(safe_asset_filename("https://example.com/script.ps1", None).is_none());
    }

    #[test]
    fn manifest_version_signature_verifies_and_allows_missing_for_compat() {
        let signing = SigningKey::from_bytes(&[9_u8; 32]);
        let pub_hex: String = signing
            .verifying_key()
            .to_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let sig = signing.sign(version_signature_payload("2.1.2").as_bytes());
        let sig_hex: String = sig.to_bytes().iter().map(|b| format!("{b:02x}")).collect();

        let mut manifest = UpdateManifest {
            version: "2.1.2".into(),
            version_signature: Some(sig_hex),
            pub_date: None,
            notes_url: None,
            platforms: BTreeMap::new(),
            remote_relay_url: None,
        };
        assert_eq!(
            verify_manifest_version_signature(&manifest, &pub_hex),
            VersionSignatureStatus::Valid
        );

        // Downgrading or tampering manifest.version fails verification.
        manifest.version = "2.1.1".into();
        assert_eq!(
            verify_manifest_version_signature(&manifest, &pub_hex),
            VersionSignatureStatus::Invalid
        );

        // Older manifests without version_signature remain backward-compatible.
        manifest.version_signature = None;
        assert_eq!(
            verify_manifest_version_signature(&manifest, &pub_hex),
            VersionSignatureStatus::Missing
        );
    }

    #[test]
    fn manifest_asset_signature_binds_version_platform_hash_and_allows_missing() {
        let signing = SigningKey::from_bytes(&[11_u8; 32]);
        let pub_hex: String = signing
            .verifying_key()
            .to_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let sha256 = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let payload = asset_signature_payload("2.1.2", "win32-x64", sha256);
        assert_eq!(
            payload,
            format!("noyce-update-asset:v1\n2.1.2\nwin32-x64\n{sha256}")
        );
        let sig = signing.sign(payload.as_bytes());
        let sig_hex: String = sig.to_bytes().iter().map(|b| format!("{b:02x}")).collect();

        let mut asset = UpdatePlatformAsset {
            url: "https://noyce.dev/downloads/Noyce-Setup.exe".into(),
            sha256: sha256.to_uppercase(),
            signature: None,
            asset_signature: Some(sig_hex),
            file_name: Some("Noyce-Setup.exe".into()),
        };

        assert_eq!(
            verify_manifest_asset_signature("2.1.2", "win32-x64", &asset, &pub_hex),
            VersionSignatureStatus::Valid
        );
        assert_eq!(
            verify_manifest_asset_signature("2.1.1", "win32-x64", &asset, &pub_hex),
            VersionSignatureStatus::Invalid
        );
        assert_eq!(
            verify_manifest_asset_signature("2.1.2", "darwin-arm64", &asset, &pub_hex),
            VersionSignatureStatus::Invalid
        );
        asset.sha256 = "f".repeat(64);
        assert_eq!(
            verify_manifest_asset_signature("2.1.2", "win32-x64", &asset, &pub_hex),
            VersionSignatureStatus::Invalid
        );
        asset.asset_signature = None;
        assert_eq!(
            verify_manifest_asset_signature("2.1.2", "win32-x64", &asset, &pub_hex),
            VersionSignatureStatus::Missing
        );
    }
}

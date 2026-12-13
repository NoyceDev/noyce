//! Pure BYOVM (Bring-Your-Own-VM) domain logic: disk guardrails, canonical `repo_id`
//! normalization, host affinity evaluation, encrypted profile bundles, and terminal QR rendering.
//!
//! Pure sync module: no I/O, no async, no random generation inside this crate.

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::collections::BTreeMap;
use zeroize::Zeroize;

use crate::profiles::Profile;
use crate::remote_crypto::{decode_hex, encode_hex};

/// Minimum free disk space (2 GiB) required before cloning repositories or creating worktrees.
pub const MIN_FREE_DISK_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// Supported bundle format version for passphrase-encrypted profile transfers.
pub const PROFILE_BUNDLE_VERSION: u32 = 1;

/// Fixed PBKDF2-HMAC-SHA256 iteration count for profile export bundles.
pub const PROFILE_BUNDLE_KDF_ITERATIONS: u32 = 100_000;

/// Minimum allowed passphrase length when sealing or opening an exported profile bundle.
pub const MIN_BUNDLE_PASSPHRASE_LEN: usize = 8;

const PROFILE_BUNDLE_AAD: &[u8] = b"noyce-profile-bundle-v1";

/// Enforces at least 2 GiB of free disk space before performing a disk-heavy `operation`.
///
/// Unknown disk capacity (`None`) fails open so restricted filesystems are not blocked.
///
/// # Errors
/// Returns a plain-English error if `free_bytes` is known and below [`MIN_FREE_DISK_BYTES`].
pub fn check_min_disk_space(free_bytes: Option<u64>, operation: &str) -> Result<(), String> {
    if let Some(bytes) = free_bytes
        && bytes < MIN_FREE_DISK_BYTES
    {
        let free_mb = bytes / (1024 * 1024);
        return Err(format!(
            "Refusing to {operation}: only {free_mb} MiB free disk space available (at least 2048 MiB required)."
        ));
    }
    Ok(())
}

fn clean_repo_segments(raw_host: &str, raw_path: &str) -> Option<String> {
    let host = raw_host
        .trim()
        .rsplit('@')
        .next()?
        .trim_end_matches('/')
        .to_ascii_lowercase();
    let host_no_port = match host.rsplit_once(':') {
        Some((h, port))
            if !h.is_empty() && !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) =>
        {
            h
        }
        _ => host.as_str(),
    };
    if host_no_port.is_empty()
        || (!host_no_port.contains('.') && host_no_port != "localhost")
        || host_no_port.chars().any(char::is_control)
        || host_no_port.contains(['?', '#', '/', '\\', ' ', '(', ')', ';'])
        || host_no_port == "."
        || host_no_port == ".."
    {
        return None;
    }
    let normalized_path = raw_path.trim().replace('\\', "/");
    if normalized_path.chars().any(char::is_control)
        || normalized_path.contains(['?', '#', '(', ')', ';'])
    {
        return None;
    }
    let trimmed = normalized_path.trim_matches('/');
    let trimmed = trimmed
        .strip_suffix(".git")
        .unwrap_or(trimmed)
        .trim_end_matches('/');
    if trimmed.is_empty() {
        return None;
    }
    let mut segments = Vec::new();
    for seg in trimmed.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." || seg.chars().any(char::is_whitespace) {
            return None;
        }
        segments.push(seg.to_ascii_lowercase());
    }
    Some(format!("{host_no_port}/{}", segments.join("/")))
}

/// Normalizes SCP, SSH, or HTTP(S) git remote URLs into a credential-free lowercase
/// `host/owner/repo` canonical `repo_id`, returning `None` for malformed or unsafe inputs.
#[must_use]
pub fn normalize_repo_id(remote_url: &str) -> Option<String> {
    let raw = remote_url.trim();
    if raw.is_empty() || raw.len() > 1024 || raw.chars().any(char::is_control) {
        return None;
    }
    if let Some((scheme, rest)) = raw.split_once("://") {
        let lower_scheme = scheme.to_ascii_lowercase();
        if !matches!(lower_scheme.as_str(), "https" | "http" | "ssh") {
            return None;
        }
        let (authority, path) = rest.split_once('/')?;
        return clean_repo_segments(authority, path);
    }
    // SCP-like syntax: git@github.com:org/repo.git
    if let Some((left, path)) = raw.split_once(':')
        && !left.contains('/')
        && !left.contains('\\')
        && (left.contains('.') || left.contains('@'))
    {
        return clean_repo_segments(left, path);
    }
    // Already canonical host/path form (e.g. github.com/acme/repo).
    if let Some((host, path)) = raw.split_once('/')
        && host.contains('.')
    {
        return clean_repo_segments(host, path);
    }
    None
}

/// Resolves the local checkout path for `repo_id` from per-host mappings using canonical comparison.
#[must_use]
pub fn resolve_repo_local_path(
    repo_id: &str,
    mappings: &BTreeMap<String, String>,
) -> Option<String> {
    let target = normalize_repo_id(repo_id).unwrap_or_else(|| repo_id.trim().to_ascii_lowercase());
    mappings.iter().find_map(|(k, v)| {
        let key_norm = normalize_repo_id(k).unwrap_or_else(|| k.trim().to_ascii_lowercase());
        (key_norm == target && !v.trim().is_empty()).then(|| v.trim().to_owned())
    })
}

/// Runtime capabilities advertised by a Noyce daemon host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostCapabilities {
    /// Operating system identifier (`windows`, `linux`, `macos`).
    pub os: String,
    /// CPU architecture (`x86_64`, `aarch64`).
    pub arch: String,
    /// Whether an interactive desktop display is available on this host.
    pub has_gui: bool,
    /// Whether the Docker CLI appears installed on this host.
    pub has_docker: bool,
    /// Whether the daemon runs in headless / server mode (`noyce daemon --headless`).
    pub headless: bool,
    /// Canonical names of detected local coding agent CLIs (`claude-code`, `codex`, etc.).
    pub available_agents: Vec<String>,
}

/// Execution host preference for a repository or automation rule.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", content = "host_id", rename_all = "snake_case")]
pub enum HostAffinity {
    /// Run on whichever online host receives or triggers the work.
    #[default]
    Any,
    /// Run only on a headless / always-on VM host.
    VmOnly,
    /// Run only on a GUI desktop / laptop host.
    DesktopOnly,
    /// Pin execution to one specific host ID.
    HostId(String),
}

/// What to do when a pinned [`HostAffinity`] target is currently offline.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AffinityOfflinePolicy {
    /// Hold the work until a matching host comes online.
    #[default]
    Queue,
    /// Reject immediately with an explicit offline error.
    FailFast,
}

/// Availability state of a peer host synced across the user's Noyce account or relay.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerHostSummary {
    /// Unique host identifier.
    pub host_id: String,
    /// Human-readable host label.
    pub name: String,
    /// Whether the host currently holds an active relay connection.
    pub online: bool,
    /// Whether the peer host runs in headless mode.
    pub headless: bool,
    /// Optional advertised capabilities for this host.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capabilities: Option<HostCapabilities>,
}

/// Outcome of evaluating [`HostAffinity`] on the current host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "decision", rename_all = "snake_case")]
pub enum AffinityDecision {
    /// Current host satisfies the affinity rule and should run locally.
    RunLocal,
    /// Forward execution to a matching online peer host.
    RouteTo {
        /// Target online peer host ID.
        host_id: String,
    },
    /// Matching host is offline and policy requests queueing.
    Queued {
        /// Human-readable queue reason.
        reason: String,
    },
    /// Matching host is offline and policy requests failing fast.
    FailFast {
        /// Human-readable failure reason.
        reason: String,
    },
}

fn offline_decision(policy: AffinityOfflinePolicy, reason: String) -> AffinityDecision {
    match policy {
        AffinityOfflinePolicy::Queue => AffinityDecision::Queued { reason },
        AffinityOfflinePolicy::FailFast => AffinityDecision::FailFast { reason },
    }
}

/// Evaluates whether work on `local_host_id` should run locally, route to a peer, queue, or fail fast.
#[must_use]
pub fn evaluate_host_affinity(
    affinity: &HostAffinity,
    policy: AffinityOfflinePolicy,
    local_host_id: &str,
    local_headless: bool,
    peers: &[PeerHostSummary],
) -> AffinityDecision {
    match affinity {
        HostAffinity::Any => AffinityDecision::RunLocal,
        HostAffinity::VmOnly => {
            if local_headless {
                return AffinityDecision::RunLocal;
            }
            if let Some(peer) = peers.iter().find(|p| p.online && p.headless) {
                return AffinityDecision::RouteTo {
                    host_id: peer.host_id.clone(),
                };
            }
            offline_decision(
                policy,
                "No online headless VM host is available.".to_owned(),
            )
        }
        HostAffinity::DesktopOnly => {
            if !local_headless {
                return AffinityDecision::RunLocal;
            }
            if let Some(peer) = peers.iter().find(|p| p.online && !p.headless) {
                return AffinityDecision::RouteTo {
                    host_id: peer.host_id.clone(),
                };
            }
            offline_decision(policy, "No online desktop host is available.".to_owned())
        }
        HostAffinity::HostId(target) => {
            if target == local_host_id {
                return AffinityDecision::RunLocal;
            }
            if let Some(peer) = peers.iter().find(|p| p.host_id == *target) {
                if peer.online {
                    return AffinityDecision::RouteTo {
                        host_id: peer.host_id.clone(),
                    };
                }
                return offline_decision(
                    policy,
                    format!("Pinned host '{}' is currently offline.", peer.name),
                );
            }
            offline_decision(
                policy,
                format!("Pinned host '{target}' is currently offline or unavailable."),
            )
        }
    }
}

/// Plaintext payload sealed inside an exported profile transfer bundle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileBundlePayload {
    /// Unified profile metadata, folder/repo rules, and per-agent config.
    pub profile: Profile,
    /// Non-empty profile-scoped secret entries keyed by canonical secret name (e.g. `linear_api_key`).
    pub secrets: BTreeMap<String, String>,
    /// Profile-scoped SQLite configuration preferences keyed by preference scope name.
    pub prefs: BTreeMap<String, String>,
    /// UTC RFC 3339 export timestamp.
    pub exported_at: String,
}

/// Passphrase-encrypted JSON envelope produced by `noyce profile export`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EncryptedProfileBundle {
    /// Format version ([`PROFILE_BUNDLE_VERSION`]).
    pub version: u32,
    /// Key derivation algorithm identifier (`pbkdf2-hmac-sha256`).
    pub kdf: String,
    /// PBKDF2 iteration count.
    pub iterations: u32,
    /// Random 16-byte KDF salt encoded as lowercase hex.
    pub salt_hex: String,
    /// Random 12-byte AES-256-GCM nonce encoded as lowercase hex.
    pub nonce_hex: String,
    /// AES-256-GCM ciphertext + tag encoded as lowercase hex.
    pub ciphertext_hex: String,
}

fn pbkdf2_hmac_sha256(passphrase: &[u8], salt: &[u8], iterations: u32) -> Result<[u8; 32], String> {
    if iterations == 0 {
        return Err("Invalid PBKDF2 iteration count.".to_owned());
    }
    let mut prf = <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(passphrase)
        .map_err(|_| "Could not initialize key derivation.".to_owned())?;
    prf.update(salt);
    prf.update(&1u32.to_be_bytes());
    let mut u: [u8; 32] = prf.finalize().into_bytes().into();
    let mut dk = u;
    for _ in 1..iterations {
        let mut next = <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(passphrase)
            .map_err(|_| "Could not initialize key derivation.".to_owned())?;
        next.update(&u);
        u = next.finalize().into_bytes().into();
        for (dst, src) in dk.iter_mut().zip(u.iter()) {
            *dst ^= *src;
        }
    }
    u.zeroize();
    Ok(dk)
}

fn check_passphrase(passphrase: &str) -> Result<(), String> {
    if passphrase.chars().count() < MIN_BUNDLE_PASSPHRASE_LEN {
        return Err(format!(
            "Passphrase must be at least {MIN_BUNDLE_PASSPHRASE_LEN} characters long."
        ));
    }
    Ok(())
}

/// Encrypts `payload` with `passphrase`, caller-supplied 16-byte `salt`, and 12-byte `nonce`.
///
/// # Errors
/// Returns an error if `passphrase` is too short or encryption/serialization fails.
pub fn seal_profile_bundle(
    payload: &ProfileBundlePayload,
    passphrase: &str,
    salt: [u8; 16],
    nonce: [u8; 12],
) -> Result<EncryptedProfileBundle, String> {
    check_passphrase(passphrase)?;
    let mut key = pbkdf2_hmac_sha256(passphrase.as_bytes(), &salt, PROFILE_BUNDLE_KDF_ITERATIONS)?;
    let plaintext =
        serde_json::to_vec(payload).map_err(|e| format!("Could not encode profile bundle: {e}"))?;
    let cipher = Aes256Gcm::new_from_slice(&key)
        .map_err(|_| "Could not initialize bundle encryption cipher.".to_owned())?;
    let ciphertext = cipher
        .encrypt(
            &Nonce::from(nonce),
            Payload {
                msg: &plaintext,
                aad: PROFILE_BUNDLE_AAD,
            },
        )
        .map_err(|_| "Could not encrypt profile bundle.".to_owned());
    key.zeroize();
    let ciphertext = ciphertext?;
    Ok(EncryptedProfileBundle {
        version: PROFILE_BUNDLE_VERSION,
        kdf: "pbkdf2-hmac-sha256".to_owned(),
        iterations: PROFILE_BUNDLE_KDF_ITERATIONS,
        salt_hex: encode_hex(&salt),
        nonce_hex: encode_hex(&nonce),
        ciphertext_hex: encode_hex(&ciphertext),
    })
}

/// Decrypts and authenticates an exported [`EncryptedProfileBundle`] with `passphrase`.
///
/// # Errors
/// Returns an error if format metadata is unsupported, the passphrase is wrong, or data is tampered.
pub fn open_profile_bundle(
    bundle: &EncryptedProfileBundle,
    passphrase: &str,
) -> Result<ProfileBundlePayload, String> {
    check_passphrase(passphrase)?;
    if bundle.version != PROFILE_BUNDLE_VERSION || bundle.kdf != "pbkdf2-hmac-sha256" {
        return Err("Unsupported encrypted profile bundle format.".to_owned());
    }
    if !(10_000..=5_000_000).contains(&bundle.iterations) {
        return Err("Encrypted profile bundle has invalid KDF parameters.".to_owned());
    }
    let salt: [u8; 16] = decode_hex(&bundle.salt_hex)
        .map_err(|_| "Encrypted profile bundle contains an invalid salt.".to_owned())?
        .try_into()
        .map_err(|_| "Encrypted profile bundle salt must be 16 bytes.".to_owned())?;
    let nonce: [u8; 12] = decode_hex(&bundle.nonce_hex)
        .map_err(|_| "Encrypted profile bundle contains an invalid nonce.".to_owned())?
        .try_into()
        .map_err(|_| "Encrypted profile bundle nonce must be 12 bytes.".to_owned())?;
    let ciphertext = decode_hex(&bundle.ciphertext_hex)
        .map_err(|_| "Encrypted profile bundle ciphertext is malformed.".to_owned())?;
    let mut key = pbkdf2_hmac_sha256(passphrase.as_bytes(), &salt, bundle.iterations)?;
    let cipher = Aes256Gcm::new_from_slice(&key)
        .map_err(|_| "Could not initialize bundle decryption cipher.".to_owned())?;
    let plaintext = cipher
        .decrypt(
            &Nonce::from(nonce),
            Payload {
                msg: &ciphertext,
                aad: PROFILE_BUNDLE_AAD,
            },
        )
        .map_err(|_| {
            "Could not decrypt profile bundle: wrong passphrase or damaged file.".to_owned()
        });
    key.zeroize();
    let mut plaintext = plaintext?;
    let parsed = serde_json::from_slice::<ProfileBundlePayload>(&plaintext)
        .map_err(|_| "Decrypted profile bundle is malformed.".to_owned());
    plaintext.zeroize();
    parsed
}

/// Renders `text` as a scannable terminal QR code using compact Unicode half-blocks or pure ASCII.
///
/// # Errors
/// Returns an error if `text` exceeds QR capacity or contains control characters.
pub fn render_qr_terminal(text: &str, ascii_only: bool) -> Result<String, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return Err("QR content cannot be empty or contain control characters.".to_owned());
    }
    let qr = qrcodegen::QrCode::encode_text(trimmed, qrcodegen::QrCodeEcc::Low)
        .map_err(|e| format!("Could not encode QR code: {e}"))?;
    let border: i32 = 2;
    let size = qr.size();
    let mut out = String::new();
    if ascii_only {
        for y in -border..(size + border) {
            for x in -border..(size + border) {
                let dark = x >= 0 && y >= 0 && x < size && y < size && qr.get_module(x, y);
                out.push_str(if dark { "##" } else { "  " });
            }
            out.push('\n');
        }
        return Ok(out);
    }
    let is_dark = |x: i32, y: i32| x >= 0 && y >= 0 && x < size && y < size && qr.get_module(x, y);
    let mut y = -border;
    while y < size + border {
        for x in -border..(size + border) {
            let top = is_dark(x, y);
            let bottom = y + 1 < size + border && is_dark(x, y + 1);
            let ch = match (top, bottom) {
                (true, true) => '\u{2588}',
                (true, false) => '\u{2580}',
                (false, true) => '\u{2584}',
                (false, false) => ' ',
            };
            out.push(ch);
        }
        out.push('\n');
        y += 2;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pbkdf2_matches_rfc6070_sha256_test_vector() {
        let dk = pbkdf2_hmac_sha256(b"password", b"salt", 4096).expect("pbkdf2");
        assert_eq!(
            encode_hex(&dk),
            "c5e478d59288c841aa530db6845c4c8d962893a001ce4e11a4963873aa98134a"
        );
    }

    #[test]
    fn profile_bundle_seals_opens_and_rejects_wrong_passphrase_or_tampering() {
        let mut profile = Profile::default_personal("2026-12-13T00:00:00Z");
        profile.id = "work".to_owned();
        profile.name = "Work".to_owned();
        profile.is_default = false;
        let payload = ProfileBundlePayload {
            profile,
            secrets: BTreeMap::from([("linear_api_key".to_owned(), "lin_api_secret".to_owned())]),
            prefs: BTreeMap::from([("jira_config".to_owned(), r#"{"site":"acme"}"#.to_owned())]),
            exported_at: "2026-12-13T00:00:00Z".to_owned(),
        };

        assert!(seal_profile_bundle(&payload, "short", [1; 16], [2; 12]).is_err());

        let mut sealed =
            seal_profile_bundle(&payload, "correct-horse-battery", [1; 16], [2; 12]).expect("seal");
        assert!(!sealed.ciphertext_hex.contains("lin_api_secret"));

        let opened = open_profile_bundle(&sealed, "correct-horse-battery").expect("open");
        assert_eq!(opened, payload);

        assert!(open_profile_bundle(&sealed, "wrong-passphrase").is_err());

        // Flip one hex character cleanly.
        let flipped = if sealed.ciphertext_hex.starts_with('0') {
            "1"
        } else {
            "0"
        };
        sealed.ciphertext_hex.replace_range(0..1, flipped);
        assert!(open_profile_bundle(&sealed, "correct-horse-battery").is_err());
    }

    #[test]
    fn normalizes_scp_ssh_and_http_repo_ids_and_rejects_unsafe_inputs() {
        assert_eq!(
            normalize_repo_id("git@github.com:Org/Repo.git"),
            Some("github.com/org/repo".to_owned())
        );
        assert_eq!(
            normalize_repo_id("ssh://git@github.com:2222/Org/Repo.git"),
            Some("github.com/org/repo".to_owned())
        );
        assert_eq!(
            normalize_repo_id("https://user:token@GitLab.COM/Team/Sub/App.git/"),
            Some("gitlab.com/team/sub/app".to_owned())
        );
        assert_eq!(normalize_repo_id("javascript:alert(1)"), None);
        assert_eq!(normalize_repo_id("https://github.com/org/../evil"), None);
        assert_eq!(
            normalize_repo_id("https://github.com/org/repo?secret=1"),
            None
        );

        let mappings = BTreeMap::from([(
            "git@github.com:Acme/App.git".to_owned(),
            "/srv/repos/work/app".to_owned(),
        )]);
        assert_eq!(
            resolve_repo_local_path("https://github.com/acme/app", &mappings),
            Some("/srv/repos/work/app".to_owned())
        );
    }

    #[test]
    fn disk_guardrail_enforces_2_gib_boundary() {
        assert!(check_min_disk_space(Some(MIN_FREE_DISK_BYTES - 1), "clone repo").is_err());
        assert!(check_min_disk_space(Some(MIN_FREE_DISK_BYTES), "clone repo").is_ok());
        assert!(check_min_disk_space(None, "clone repo").is_ok());
    }

    #[test]
    fn evaluates_host_affinity_and_offline_policies() {
        let vm_online = PeerHostSummary {
            host_id: "vm-1".into(),
            name: "Oracle VM".into(),
            online: true,
            headless: true,
            capabilities: None,
        };
        let desktop_offline = PeerHostSummary {
            host_id: "pc-1".into(),
            name: "Home PC".into(),
            online: false,
            headless: false,
            capabilities: None,
        };

        assert_eq!(
            evaluate_host_affinity(
                &HostAffinity::Any,
                AffinityOfflinePolicy::FailFast,
                "pc-1",
                false,
                &[],
            ),
            AffinityDecision::RunLocal
        );
        assert_eq!(
            evaluate_host_affinity(
                &HostAffinity::VmOnly,
                AffinityOfflinePolicy::FailFast,
                "pc-1",
                false,
                std::slice::from_ref(&vm_online),
            ),
            AffinityDecision::RouteTo {
                host_id: "vm-1".into()
            }
        );
        assert!(matches!(
            evaluate_host_affinity(
                &HostAffinity::DesktopOnly,
                AffinityOfflinePolicy::Queue,
                "vm-1",
                true,
                std::slice::from_ref(&desktop_offline),
            ),
            AffinityDecision::Queued { .. }
        ));
        assert!(matches!(
            evaluate_host_affinity(
                &HostAffinity::HostId("missing".into()),
                AffinityOfflinePolicy::FailFast,
                "vm-1",
                true,
                &[],
            ),
            AffinityDecision::FailFast { .. }
        ));
    }

    #[test]
    fn renders_terminal_qr_in_unicode_and_ascii_without_emojis() {
        let uni = render_qr_terminal("https://noyce.dev/remote?host=abc", false).expect("uni qr");
        assert!(uni.contains('\u{2588}') || uni.contains('\u{2580}') || uni.contains('\u{2584}'));
        let ascii =
            render_qr_terminal("https://noyce.dev/remote?host=abc", true).expect("ascii qr");
        assert!(ascii.contains("##"));
        assert!(ascii.is_ascii());
    }
}

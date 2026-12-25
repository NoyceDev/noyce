//! Sign-in sync between the user's own Noyce hosts: sealing, key fingerprints and the sync decision.
//!
//! Every host that turns sign-in sync on keeps a static X25519 key. A sign-in is sealed for one
//! recipient with [`RemoteChannel`] keyed by the sender's and the recipient's static keys, so only
//! that pair can open it and the recipient knows which approved host sealed it. The transcript
//! binds the account, item, version, both host ids and a fresh random salt, so every envelope has
//! its own key and an old envelope cannot be replayed under a newer version. The server stores
//! ciphertext only. Pure: callers supply the random bytes and do all I/O.

use thiserror::Error;

use crate::EncryptedRemoteFrame;
use crate::remote_crypto::{PeerRole, RemoteChannel, RemoteKeyPair, decode_hex, encode_hex};

/// Sign-ins that can be synced, one per agent: `claude-code`, `codex`, `antigravity`, `opencode`.
pub const ITEMS: [&str; 4] = ["claude-code", "codex", "antigravity", "opencode"];
/// Largest sign-in file synced.
pub const MAX_PLAINTEXT: usize = 64 * 1024;
/// Most hosts one sign-in is sealed for (the server enforces the same limit).
pub const MAX_RECIPIENTS: usize = 16;

/// Why a sign-in could not be sealed or opened.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum CredentialSyncError {
    /// A key or host id is malformed.
    #[error("invalid sign-in sync key")]
    InvalidKey,
    /// The sign-in is larger than [`MAX_PLAINTEXT`].
    #[error("sign-in is too large to sync")]
    TooLarge,
    /// The envelope is malformed, tampered with, or was not sealed for this host by that sender.
    #[error("sign-in envelope could not be opened")]
    Unauthenticated,
}

/// One sign-in sealed for one recipient host.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Sealed {
    /// Random 16-byte salt, lowercase hex.
    pub salt: String,
    /// AES-256-GCM ciphertext and tag, lowercase hex.
    pub ciphertext: String,
}

/// What an envelope is bound to: opening it under any other value fails.
#[derive(Debug, Clone, Copy)]
pub struct Context<'a> {
    /// Account (Supabase user id).
    pub user_id: &'a str,
    /// One of [`ITEMS`].
    pub item: &'a str,
    /// Version the envelope is published at.
    pub version: i64,
    /// Host that sealed it.
    pub source_id: &'a str,
    /// Host it is sealed for.
    pub recipient_id: &'a str,
}

/// Lowercase hex public key for a static private key.
#[must_use]
pub fn public_key_hex(private: [u8; 32]) -> String {
    RemoteKeyPair::from_private(private).public_key_hex()
}

/// Parses a 64-character hex public key.
///
/// # Errors
/// [`CredentialSyncError::InvalidKey`] when it is not 32 bytes of hex.
pub fn parse_key(hex: &str) -> Result<[u8; 32], CredentialSyncError> {
    RemoteKeyPair::parse_public_hex(hex).map_err(|_| CredentialSyncError::InvalidKey)
}

/// Whether `value` is a 32-character lowercase hex host id.
#[must_use]
pub fn valid_host_id(value: &str) -> bool {
    value.len() == 32
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn room(ctx: &Context<'_>, salt: &str) -> Result<String, CredentialSyncError> {
    if !ITEMS.contains(&ctx.item)
        || !valid_host_id(ctx.source_id)
        || !valid_host_id(ctx.recipient_id)
        || ctx.version < 1
    {
        return Err(CredentialSyncError::InvalidKey);
    }
    Ok(format!(
        "noyce-credential-sync-v1|{}|{}|{}|{}|{}|{salt}",
        ctx.user_id, ctx.item, ctx.version, ctx.source_id, ctx.recipient_id
    ))
}

/// The only frame each envelope key ever encrypts: sequence 1.
fn first_nonce() -> String {
    let mut nonce = [0u8; 12];
    nonce[11] = 1;
    encode_hex(&nonce)
}

/// Seals `plaintext` for `recipient_public` with the sender's static key.
///
/// # Errors
/// [`CredentialSyncError`] for a bad key or id, or a sign-in over [`MAX_PLAINTEXT`].
pub fn seal(
    source_private: [u8; 32],
    recipient_public: [u8; 32],
    ctx: &Context<'_>,
    salt: [u8; 16],
    plaintext: &[u8],
) -> Result<Sealed, CredentialSyncError> {
    if plaintext.len() > MAX_PLAINTEXT {
        return Err(CredentialSyncError::TooLarge);
    }
    let salt = encode_hex(&salt);
    let ciphertext = seal_in(
        &room(ctx, &salt)?,
        source_private,
        recipient_public,
        plaintext,
    )?;
    Ok(Sealed { salt, ciphertext })
}

/// Seals one message from the holder of `source_private` to that of `recipient_public`, with a key
/// that is only used in `room`. The room has to be another one each time. Answers in hex.
pub(crate) fn seal_in(
    room: &str,
    source_private: [u8; 32],
    recipient_public: [u8; 32],
    plaintext: &[u8],
) -> Result<String, CredentialSyncError> {
    let source = RemoteKeyPair::from_private(source_private);
    let mut channel = RemoteChannel::new(&source, recipient_public, room, PeerRole::Desktop)
        .map_err(|_| CredentialSyncError::InvalidKey)?;
    let frame = channel
        .seal(plaintext)
        .map_err(|_| CredentialSyncError::Unauthenticated)?;
    Ok(frame.ciphertext)
}

/// Opens an envelope sealed for this host by the holder of `source_public`.
///
/// # Errors
/// [`CredentialSyncError::Unauthenticated`] when it was tampered with, bound to another context,
/// or sealed by a different key; [`CredentialSyncError::InvalidKey`] for malformed input.
pub fn open(
    recipient_private: [u8; 32],
    source_public: [u8; 32],
    ctx: &Context<'_>,
    sealed: &Sealed,
) -> Result<Vec<u8>, CredentialSyncError> {
    let salt_ok = sealed.salt.len() == 32 && decode_hex(&sealed.salt).is_ok();
    if !salt_ok || sealed.ciphertext.len() > 2 * (MAX_PLAINTEXT + 16) {
        return Err(CredentialSyncError::Unauthenticated);
    }
    open_in(
        &room(ctx, &sealed.salt)?,
        recipient_private,
        source_public,
        sealed.ciphertext.clone(),
    )
}

/// Opens what [`seal_in`] sealed in `room` with the key of `source_public`.
pub(crate) fn open_in(
    room: &str,
    recipient_private: [u8; 32],
    source_public: [u8; 32],
    ciphertext: String,
) -> Result<Vec<u8>, CredentialSyncError> {
    let recipient = RemoteKeyPair::from_private(recipient_private);
    let mut channel = RemoteChannel::new(&recipient, source_public, room, PeerRole::Phone)
        .map_err(|_| CredentialSyncError::InvalidKey)?;
    channel
        .open(&EncryptedRemoteFrame {
            sequence_num: 1,
            nonce: first_nonce(),
            ciphertext,
        })
        .map_err(|_| CredentialSyncError::Unauthenticated)
}

/// A host's key fingerprint: 20 hex digits (80 bits) over the account, host id and public key.
///
/// Each host shows its own and the one it holds for every other host; the person approves a host
/// only when the two match. A server that swapped a key would have to find another key with the
/// same 80 bits, which it cannot (a short code both hosts derive could be forced to match).
#[must_use]
pub fn fingerprint(user_id: &str, host_id: &str, public_key: &str) -> String {
    use sha2::Digest as _;
    let digest = sha2::Sha256::digest(format!(
        "noyce-credential-key-v1|{user_id}|{host_id}|{public_key}"
    ));
    let hex = encode_hex(&digest[..10]);
    hex.as_bytes()
        .chunks(4)
        .map(|group| String::from_utf8_lossy(group).into_owned())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The latest published version of one sign-in, as this host sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Published {
    /// Version on the server.
    pub version: i64,
    /// This host published it.
    pub mine: bool,
    /// An envelope for this host from a host it approved is there.
    pub for_me: bool,
    /// An approved host that wants this sign-in has no envelope at this version.
    pub missing_recipient: bool,
}

/// What to do with one sign-in this round.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Nothing changed.
    Idle,
    /// A newer version is sealed for this host: write it here.
    Pull,
    /// A newer version exists but nothing is sealed for this host yet, and nothing was renewed here.
    Wait,
    /// Publish this host's sign-in, replacing `expected` (0 when none is published yet).
    Push {
        /// Version the server must still hold for the write to land.
        expected: i64,
    },
    /// The agent was signed out here after a sync: Noyce does not sign it back in.
    SignedOutHere,
}

/// Decides one round for one sign-in.
///
/// `local` is the hash of the sign-in on this host, `synced` the `(version, hash)` it last sent or
/// received. A newer published version wins over a local change (compare-and-swap: the first
/// renewal to land is the one every host keeps), unless it is not sealed for this host: a renewal
/// made here still goes out then. Only the host that published a version seals it again for a
/// newly approved host, so two hosts never take turns re-publishing the same sign-in.
#[must_use]
pub fn plan(
    local: Option<&str>,
    synced: Option<(i64, &str)>,
    published: Option<Published>,
) -> Step {
    let Some(published) = published else {
        return if local.is_some() {
            Step::Push { expected: 0 }
        } else {
            Step::Idle
        };
    };
    if published.version > synced.map_or(0, |(version, _)| version) {
        return match (local, synced) {
            (None, Some(_)) => Step::SignedOutHere,
            // Published here, but the record of it was lost (a crash before saving): publish the
            // current sign-in again rather than wait for an envelope this host never seals.
            (Some(_), _) if published.mine => Step::Push {
                expected: published.version,
            },
            (None, None) if published.mine => Step::Idle,
            _ if published.for_me => Step::Pull,
            // Nothing sealed here (its sender is not approved on this host, or this host not on
            // it): a renewal made here still goes out to the hosts that approved this one.
            (Some(hash), Some((_, last))) if hash != last => Step::Push {
                expected: published.version,
            },
            _ => Step::Wait,
        };
    }
    match (local, synced) {
        (None, Some(_)) => Step::SignedOutHere,
        (Some(hash), Some((_, last)))
            if hash != last || (published.mine && published.missing_recipient) =>
        {
            Step::Push {
                expected: published.version,
            }
        }
        _ => Step::Idle,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const USER: &str = "6f1c0d6e-1111-4222-8333-944455556666";
    const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    fn ctx(version: i64) -> Context<'static> {
        Context {
            user_id: USER,
            item: "codex",
            version,
            source_id: A,
            recipient_id: B,
        }
    }

    fn key(private: [u8; 32]) -> [u8; 32] {
        parse_key(&public_key_hex(private)).expect("key")
    }

    #[test]
    fn sealed_sign_in_opens_only_for_the_recipient_from_that_sender() {
        let (a, b, c) = ([1; 32], [2; 32], [3; 32]);
        let secret = br#"{"tokens":{"refresh_token":"rt-secret"}}"#;
        let sealed = seal(a, key(b), &ctx(4), [9; 16], secret).expect("seal");
        assert!(!sealed.ciphertext.contains("rt-secret"));
        assert_eq!(open(b, key(a), &ctx(4), &sealed).expect("open"), secret);
        // Another host's key, or a sender the recipient did not approve, cannot open it.
        assert_eq!(
            open(c, key(a), &ctx(4), &sealed),
            Err(CredentialSyncError::Unauthenticated)
        );
        assert_eq!(
            open(b, key(c), &ctx(4), &sealed),
            Err(CredentialSyncError::Unauthenticated)
        );
        // Replayed under a newer version, for another item, or tampered with: refused.
        assert!(open(b, key(a), &ctx(5), &sealed).is_err());
        let other_item = Context {
            item: "claude-code",
            ..ctx(4)
        };
        assert!(open(b, key(a), &other_item, &sealed).is_err());
        let mut tampered = sealed.clone();
        tampered.ciphertext.replace_range(0..2, "00");
        if tampered.ciphertext != sealed.ciphertext {
            assert!(open(b, key(a), &ctx(4), &tampered).is_err());
        }
        // Each salt gives its own key.
        let again = seal(a, key(b), &ctx(4), [8; 16], secret).expect("seal");
        assert_ne!(again.ciphertext, sealed.ciphertext);
    }

    #[test]
    fn sealing_refuses_bad_input() {
        assert_eq!(
            seal(
                [1; 32],
                key([2; 32]),
                &ctx(1),
                [0; 16],
                &vec![0; MAX_PLAINTEXT + 1]
            ),
            Err(CredentialSyncError::TooLarge)
        );
        assert!(seal([1; 32], key([2; 32]), &ctx(0), [0; 16], b"x").is_err());
        let bad = Context {
            item: "aider",
            ..ctx(1)
        };
        assert!(seal([1; 32], key([2; 32]), &bad, [0; 16], b"x").is_err());
        assert!(seal([1; 32], [0; 32], &ctx(1), [0; 16], b"x").is_err());
        assert!(parse_key("zz").is_err());
    }

    #[test]
    fn a_fingerprint_is_80_bits_and_changes_with_the_key_host_or_account() {
        let b = public_key_hex([2; 32]);
        let shown = fingerprint(USER, B, &b);
        assert_eq!(shown.len(), 24);
        assert_eq!(shown.replace(' ', "").len(), 20);
        assert_eq!(fingerprint(USER, B, &b), shown);
        assert_ne!(fingerprint(USER, B, &public_key_hex([7; 32])), shown);
        assert_ne!(fingerprint(USER, A, &b), shown);
        assert_ne!(fingerprint("another-account", B, &b), shown);
    }

    #[test]
    fn plan_pushes_renewals_pulls_newer_versions_and_never_signs_back_in() {
        let p = |version, for_me, missing_recipient| {
            Some(Published {
                version,
                mine: false,
                for_me,
                missing_recipient,
            })
        };
        let mine = |version, missing_recipient| {
            Some(Published {
                version,
                mine: true,
                for_me: false,
                missing_recipient,
            })
        };
        assert_eq!(plan(None, None, None), Step::Idle);
        assert_eq!(plan(Some("h1"), None, None), Step::Push { expected: 0 });
        // Joining a sign-in another host published: wait for it, then take it.
        assert_eq!(plan(Some("h1"), None, p(3, false, false)), Step::Wait);
        assert_eq!(plan(Some("h1"), None, p(3, true, false)), Step::Pull);
        assert_eq!(plan(None, None, p(3, true, false)), Step::Pull);
        // In step: idle; renewed here: push replacing the version it holds.
        assert_eq!(
            plan(Some("h1"), Some((3, "h1")), p(3, true, false)),
            Step::Idle
        );
        assert_eq!(
            plan(Some("h2"), Some((3, "h1")), p(3, true, false)),
            Step::Push { expected: 3 }
        );
        // A newly approved host has no envelope yet: the host that published it seals again.
        assert_eq!(
            plan(Some("h1"), Some((3, "h1")), mine(3, true)),
            Step::Push { expected: 3 }
        );
        assert_eq!(
            plan(Some("h1"), Some((3, "h1")), mine(3, false)),
            Step::Idle
        );
        // A host that received it never re-publishes it for a host it is missing, so two hosts
        // with different approvals do not take turns publishing.
        assert_eq!(
            plan(Some("h1"), Some((3, "h1")), p(3, true, true)),
            Step::Idle
        );
        // Published here but the record was lost: publish again instead of waiting forever.
        assert_eq!(
            plan(Some("h1"), Some((2, "h0")), mine(3, false)),
            Step::Push { expected: 3 }
        );
        assert_eq!(plan(None, None, mine(3, false)), Step::Idle);
        // Renewed here and elsewhere: the version that landed first wins.
        assert_eq!(
            plan(Some("h2"), Some((3, "h1")), p(4, true, false)),
            Step::Pull
        );
        // Signed out here after a sync: left signed out.
        assert_eq!(
            plan(None, Some((3, "h1")), p(4, true, false)),
            Step::SignedOutHere
        );
        assert_eq!(
            plan(None, Some((3, "h1")), p(3, true, false)),
            Step::SignedOutHere
        );
        // The server went back to an older version (a rollback or a reset): never pulled.
        assert_eq!(
            plan(Some("h1"), Some((5, "h1")), p(2, true, false)),
            Step::Idle
        );
    }

    #[test]
    fn a_newer_version_not_sealed_here_does_not_hold_back_a_renewal_here() {
        // A host approved on some machines only published v4; nothing is sealed for this one.
        let other = Some(Published {
            version: 4,
            mine: false,
            for_me: false,
            missing_recipient: false,
        });
        // Renewed here since the last sync: it still goes out, replacing v4.
        assert_eq!(
            plan(Some("h2"), Some((3, "h1")), other),
            Step::Push { expected: 4 }
        );
        // Not renewed here, or never synced here: wait as before.
        assert_eq!(plan(Some("h1"), Some((3, "h1")), other), Step::Wait);
        assert_eq!(plan(Some("h1"), None, other), Step::Wait);
        // Signed out here after a sync: still left signed out.
        assert_eq!(plan(None, Some((3, "h1")), other), Step::SignedOutHere);
    }
}

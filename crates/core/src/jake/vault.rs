//! What is Jake's, sealed for the account: the key that only the person's devices have, and the
//! items and messages locked with it. The server stores what these functions return and can
//! open none of it.
//!
//! - The Jake key is sealed once for each device with that device's X25519 key and the sender's,
//!   the way `credential_sync` seals a sign-in.
//! - Everything else is AES-256-GCM. Each write derives its own key from the Jake key, a random
//!   salt and the place the content belongs to (account, name, version and so on). That place is
//!   authenticated too, so content opens nowhere else.
//!
//! Files are not among it. They stay on the device they were sent from, and what is sealed says at
//! most which device that is.
//!
//! A sealed value is a 16-byte salt followed by the ciphertext and its 16-byte tag. Phones and
//! browsers open the same bytes with `WebCrypto`; `fixtures/jake/vault-v1.json` has examples.
//! Pure: callers supply the random bytes and do all I/O.

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use thiserror::Error;
use zeroize::{Zeroize, Zeroizing};

use crate::credential_sync::{open_in, seal_in, valid_host_id};
use crate::remote_crypto::{PeerRole, RemoteChannel, RemoteKeyPair, decode_hex, encode_hex, mac};

/// What is sealed in a mark: a word in JSON, as the browser's side of Remote seals it.
const MARK: &[u8] = b"\"yes\"";
/// Largest item: a message, a list, a task, the settings.
pub const MAX_ITEM: usize = 256 * 1024;
/// Largest message waiting for him.
pub const MAX_MESSAGE: usize = 64 * 1024;
/// Largest note from one device to another: what it knows of 32 devices.
pub const MAX_NOTE: usize = 24 * 1024;
/// What sealing adds: the salt and the tag.
pub const OVERHEAD: usize = SALT + 16;
const SALT: usize = 16;
/// Phones and browsers count exactly up to here.
const MOST: i64 = (1 << 53) - 1;

/// Why something could not be sealed or opened.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum VaultError {
    /// An account, id, name, number or key is malformed.
    #[error("invalid value for Jake's storage")]
    Invalid,
    /// The content is over its limit.
    #[error("too large for Jake's storage")]
    TooLarge,
    /// The Jake key comes from a device this one does not trust.
    #[error("Jake's key was sent by a device that is not trusted here")]
    UntrustedSender,
    /// It needs the Jake key of another generation.
    #[error("sealed with Jake's key of generation {0}")]
    OtherGeneration(i64),
    /// Tampered with, or sealed for another place, account or device.
    #[error("could not be opened with Jake's key")]
    Unauthenticated,
    /// The server gave an older copy than this device has seen, another one with its version, or
    /// something sealed with an older key than this device accepts there.
    #[error("the server returned an older copy")]
    Rollback,
    /// Written by a newer Noyce: it stays as it is.
    #[error("written by a newer version of Noyce")]
    NewerFormat,
}

/// Jake's key: 32 random bytes with a generation number. Whoever has it can read him.
///
/// Names of items have their own random key that stays the same in every generation, because the
/// server finds an item by its name.
pub struct JakeKey {
    generation: i64,
    secret: [u8; 32],
    names: [u8; 32],
}

impl Drop for JakeKey {
    fn drop(&mut self) {
        self.secret.zeroize();
        self.names.zeroize();
    }
}

impl std::fmt::Debug for JakeKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "JakeKey(generation {})", self.generation)
    }
}

/// A device whose public key the person approved here, or that this device wrote down after such an
/// approval. It cannot be read from what the server sends, on purpose: a key that arrives together
/// with something sealed proves nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustedDevice {
    id: String,
    public: [u8; 32],
}

/// This device, as it sends and receives Jake's key.
pub struct Device {
    account: String,
    id: String,
    private: Zeroizing<[u8; 32]>,
}

/// Jake's key, sealed for one device. It names its sender but carries no key of the sender's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SealedKey {
    /// Generation of the key inside.
    pub generation: i64,
    /// Device that sealed it.
    pub sender: String,
    /// Device it is for.
    pub recipient: String,
    /// Salt and ciphertext.
    pub sealed: Vec<u8>,
}

/// One item as the server keeps it. A write replaces the version before it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// What the server calls it: [`JakeKey::item_name`].
    pub name: String,
    /// Counts up by one with each write.
    pub version: i64,
    /// Generation of the key it is sealed with.
    pub generation: i64,
    /// How the content is written, so an older Noyce knows what it cannot read.
    pub format: u32,
    /// Deleted; there is no content.
    pub deleted: bool,
    /// Salt and ciphertext.
    pub sealed: Vec<u8>,
}

/// What a device remembers of an item it wrote or read. It has to survive a restart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seen {
    /// Newest version seen.
    pub version: i64,
    /// Generation of the key that version was sealed with. A newer version never has a lower one:
    /// a device that was removed still has the older keys.
    pub generation: i64,
    /// SHA-256 of that version's sealed bytes, lowercase hex.
    pub digest: String,
    /// Whether this device could read it. If not, it must not write over it.
    pub understood: bool,
}

/// What reading an item gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Read {
    /// A new version.
    New {
        /// The content, or `None` when the item was deleted.
        content: Option<Vec<u8>>,
        /// To remember.
        seen: Seen,
    },
    /// The version this device has already.
    Same,
    /// Real, but written by a newer Noyce: remember it, keep the item as it is and say to update.
    Newer {
        /// To remember.
        seen: Seen,
    },
}

/// A message to Jake that waits for the computer he runs on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    /// Random id, 32 hex digits. A message counts once by it.
    pub id: String,
    /// Device that wrote it.
    pub from: String,
    /// Generation of the key it is sealed with.
    pub generation: i64,
    /// How the content is written.
    pub format: u32,
    /// Salt and ciphertext.
    pub sealed: Vec<u8>,
}

/// Counters start at 1 and stay where phones and browsers count exactly.
fn counter(value: i64) -> Result<i64, VaultError> {
    if (1..=MOST).contains(&value) {
        Ok(value)
    } else {
        Err(VaultError::Invalid)
    }
}

/// A lowercase uuid: the account's id as the server writes it.
pub(super) fn account_id(value: &str) -> Result<&str, VaultError> {
    let fits = value.len() == 36
        && value.bytes().enumerate().all(|(at, it)| match at {
            8 | 13 | 18 | 23 => it == b'-',
            _ => matches!(it, b'0'..=b'9' | b'a'..=b'f'),
        });
    fits.then_some(value).ok_or(VaultError::Invalid)
}

pub(super) fn random_id(value: &str) -> Result<&str, VaultError> {
    valid_host_id(value)
        .then_some(value)
        .ok_or(VaultError::Invalid)
}

fn derive(secret: &[u8], place: &str) -> Result<Zeroizing<[u8; 32]>, VaultError> {
    mac(secret, place.as_bytes())
        .map(Zeroizing::new)
        .map_err(|_| VaultError::Invalid)
}

/// Seals `content` for `place`: the kind of thing it is and every value it belongs to. The key is
/// new for each salt and place, so it encrypts once and the nonce can be zero.
pub(super) fn lock(
    secret: &[u8],
    place: &str,
    salt: [u8; SALT],
    content: &[u8],
) -> Result<Vec<u8>, VaultError> {
    let place = format!("{place}|{}", encode_hex(&salt));
    let cipher = Aes256Gcm::new_from_slice(derive(secret, &place)?.as_slice())
        .map_err(|_| VaultError::Invalid)?;
    let content = Payload {
        msg: content,
        aad: place.as_bytes(),
    };
    let sealed = cipher
        .encrypt(&Nonce::from([0; 12]), content)
        .map_err(|_| VaultError::TooLarge)?;
    Ok([salt.as_slice(), &sealed].concat())
}

/// Opens what [`lock`] sealed for the same place.
pub(super) fn unlock(secret: &[u8], place: &str, sealed: &[u8]) -> Result<Vec<u8>, VaultError> {
    let (salt, content) = sealed
        .split_at_checked(SALT)
        .ok_or(VaultError::Unauthenticated)?;
    let place = format!("{place}|{}", encode_hex(salt));
    let cipher = Aes256Gcm::new_from_slice(derive(secret, &place)?.as_slice())
        .map_err(|_| VaultError::Invalid)?;
    let content = Payload {
        msg: content,
        aad: place.as_bytes(),
    };
    cipher
        .decrypt(&Nonce::from([0; 12]), content)
        .map_err(|_| VaultError::Unauthenticated)
}

/// The id of the device with this public key. It is made from the key, so no other key can ever
/// stand under an id: a device that makes a new key is a new device.
#[must_use]
pub fn device_id(public: [u8; 32]) -> String {
    let place = format!("noyce-jake-device-v1|{}", encode_hex(&public));
    let mut id = encode_hex(&Sha256::digest(place));
    id.truncate(32);
    id
}

impl TrustedDevice {
    /// A device the person approved here, or one from this device's own record of such approvals.
    /// Never call it with a key that was only read from the server.
    ///
    /// # Errors
    /// [`VaultError::Invalid`] for a malformed id or a key that is none.
    pub fn approved(id: &str, public: [u8; 32]) -> Result<Self, VaultError> {
        // A key of small order gives everybody the same secret.
        RemoteChannel::new(
            &RemoteKeyPair::from_private([1; 32]),
            public,
            "",
            PeerRole::Desktop,
        )
        .map_err(|_| VaultError::Invalid)?;
        Ok(Self {
            id: random_id(id)?.to_owned(),
            public,
        })
    }

    /// Its id in the account.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Its public key, lowercase hex.
    #[must_use]
    pub fn key(&self) -> String {
        encode_hex(&self.public)
    }
}

impl Device {
    /// This device, by its id in the account and its X25519 private key.
    ///
    /// # Errors
    /// [`VaultError::Invalid`] for a malformed account or id.
    pub fn new(account: &str, id: &str, private: [u8; 32]) -> Result<Self, VaultError> {
        Ok(Self {
            account: account_id(account)?.to_owned(),
            id: random_id(id)?.to_owned(),
            private: Zeroizing::new(private),
        })
    }

    /// This device as others know it. It trusts itself, so it can seal the key for itself.
    #[must_use]
    pub fn as_trusted(&self) -> TrustedDevice {
        TrustedDevice {
            id: self.id.clone(),
            public: RemoteKeyPair::from_private(*self.private).public_key(),
        }
    }

    /// The room of one note from device to device.
    fn note_room(&self, sender: &str, recipient: &str, salt: &[u8]) -> String {
        let place = format!("{}|{sender}|{recipient}|{}", self.account, encode_hex(salt));
        format!("noyce-jake-note-v1|{}", encode_hex(&Sha256::digest(place)))
    }

    /// Seals a note for one device with this device's own key: what it knows of the others, for
    /// the device it lets in. Only that device opens it, and it knows who wrote it.
    ///
    /// # Errors
    /// [`VaultError::TooLarge`] over [`MAX_NOTE`] bytes, [`VaultError::Invalid`] when the keys
    /// cannot be used.
    pub fn seal_note(
        &self,
        to: &TrustedDevice,
        salt: [u8; SALT],
        content: &[u8],
    ) -> Result<Vec<u8>, VaultError> {
        if content.len() > MAX_NOTE {
            return Err(VaultError::TooLarge);
        }
        let room = self.note_room(&self.id, &to.id, &salt);
        let sealed = seal_in(&room, *self.private, to.public, content)
            .ok()
            .and_then(|it| decode_hex(&it).ok())
            .ok_or(VaultError::Invalid)?;
        Ok([salt.as_slice(), &sealed].concat())
    }

    /// Opens a note that `from` sealed for this device.
    ///
    /// # Errors
    /// [`VaultError::Unauthenticated`] when that device did not seal exactly this for this one.
    pub fn open_note(&self, from: &TrustedDevice, sealed: &[u8]) -> Result<Vec<u8>, VaultError> {
        let (salt, content) = sealed
            .split_at_checked(SALT)
            .ok_or(VaultError::Unauthenticated)?;
        let room = self.note_room(&from.id, &self.id, salt);
        open_in(&room, *self.private, from.public, encode_hex(content))
            .map_err(|_| VaultError::Unauthenticated)
    }

    /// The room of one mark. Everything it says is in the name, so nothing has to be sent but the
    /// tag, and the same mark is always the same bytes.
    fn mark_room(&self, sender: &str, recipient: &str, said: &str) -> String {
        let place = format!("{}|{sender}|{recipient}|{said}", self.account);
        format!("noyce-jake-mark-v1|{}", encode_hex(&Sha256::digest(place)))
    }

    /// Says `said` to one device, so that it alone can tell who said it. Jake's key cannot do that:
    /// every device has the same one.
    ///
    /// # Errors
    /// [`VaultError::Invalid`] when the keys cannot be used.
    pub fn mark(&self, to: &TrustedDevice, said: &str) -> Result<String, VaultError> {
        let room = self.mark_room(&self.id, &to.id, said);
        seal_in(&room, *self.private, to.public, MARK).map_err(|_| VaultError::Invalid)
    }

    /// Whether `from` said exactly `said` to this device.
    #[must_use]
    pub fn marked(&self, from: &TrustedDevice, said: &str, mark: &str) -> bool {
        let room = self.mark_room(&from.id, &self.id, said);
        open_in(&room, *self.private, from.public, mark.to_owned()).is_ok_and(|it| it == MARK)
    }

    /// The room of one envelope. Hashed, because the browser's side of Remote takes names of up to
    /// 128 characters.
    fn room(&self, generation: i64, sender: &str, recipient: &str, salt: &[u8]) -> String {
        let place = format!(
            "{}|{generation}|{sender}|{recipient}|{}",
            self.account,
            encode_hex(salt)
        );
        format!("noyce-jake-key-v1|{}", encode_hex(&Sha256::digest(place)))
    }

    /// Seals Jake's key for one device the person approved.
    ///
    /// # Errors
    /// [`VaultError::Invalid`] when the keys cannot be used.
    pub fn seal_key(
        &self,
        key: &JakeKey,
        to: &TrustedDevice,
        salt: [u8; SALT],
    ) -> Result<SealedKey, VaultError> {
        let room = self.room(key.generation, &self.id, &to.id, &salt);
        let sealed = seal_in(&room, *self.private, to.public, key.text().as_bytes())
            .ok()
            .and_then(|it| decode_hex(&it).ok())
            .ok_or(VaultError::Invalid)?;
        Ok(SealedKey {
            generation: key.generation,
            sender: self.id.clone(),
            recipient: to.id.clone(),
            sealed: [salt.as_slice(), &sealed].concat(),
        })
    }

    /// Opens Jake's key. The sender has to be one of `trusted`; what arrived says only which.
    ///
    /// # Errors
    /// [`VaultError::UntrustedSender`] when it is not, [`VaultError::Unauthenticated`] when that
    /// device did not seal exactly this for this one.
    pub fn open_key(
        &self,
        trusted: &[TrustedDevice],
        sealed: &SealedKey,
    ) -> Result<JakeKey, VaultError> {
        let sender = trusted
            .iter()
            .find(|it| it.id == sealed.sender)
            .ok_or(VaultError::UntrustedSender)?;
        let (salt, content) = sealed
            .sealed
            .split_at_checked(SALT)
            .ok_or(VaultError::Unauthenticated)?;
        if sealed.recipient != self.id {
            return Err(VaultError::Unauthenticated);
        }
        let room = self.room(sealed.generation, &sender.id, &self.id, salt);
        let text = open_in(&room, *self.private, sender.public, encode_hex(content))
            .map_err(|_| VaultError::Unauthenticated)?;
        JakeKey::from_text(sealed.generation, &Zeroizing::new(text))
    }
}

/// Jake's key as it is written before it is sealed. JSON, so the browser's side of Remote opens it
/// as it opens everything else.
#[derive(Deserialize)]
struct KeyText<'a> {
    secret: &'a str,
    names: &'a str,
}

impl JakeKey {
    /// The key of the first generation, from 32 random bytes each.
    #[must_use]
    pub fn first(secret: [u8; 32], names: [u8; 32]) -> Self {
        Self {
            generation: 1,
            secret,
            names,
        }
    }

    /// The first key of an account whose keys were all given up (the person started over) after
    /// generation `last`: new in both parts, with the next number, so nothing written before can
    /// pass for something written with it.
    ///
    /// # Errors
    /// [`VaultError::Invalid`] when `last` is no generation.
    pub fn after(last: i64, secret: [u8; 32], names: [u8; 32]) -> Result<Self, VaultError> {
        if last < 0 {
            return Err(VaultError::Invalid);
        }
        // `last` is what the account says: a number with nothing after it is no generation.
        let next = last.checked_add(1).ok_or(VaultError::Invalid)?;
        Ok(Self {
            generation: counter(next)?,
            secret,
            names,
        })
    }

    /// Whether `other` is this very key. Not for comparing with something a stranger chose.
    pub(super) fn same(&self, other: &Self) -> bool {
        self.generation == other.generation
            && self.secret == other.secret
            && self.names == other.names
    }

    /// Seals `content` with this key for `place`: one message between two devices that have it.
    pub(super) fn seal_for(
        &self,
        place: &str,
        salt: [u8; SALT],
        content: &[u8],
    ) -> Result<Vec<u8>, VaultError> {
        let place = format!("{place}|{}", self.generation);
        lock(&self.secret, &place, salt, content)
    }

    /// Opens what [`JakeKey::seal_for`] sealed for `place` with this very key.
    pub(super) fn open_for(&self, place: &str, sealed: &[u8]) -> Result<Vec<u8>, VaultError> {
        unlock(
            &self.secret,
            &format!("{place}|{}", self.generation),
            sealed,
        )
    }

    /// The key of the generation after this one, for the devices that stay.
    ///
    /// # Errors
    /// [`VaultError::Invalid`] when `secret` is not new.
    pub fn next(&self, secret: [u8; 32]) -> Result<Self, VaultError> {
        self.later(self.generation.saturating_add(1), secret)
    }

    /// The key of a later generation, for when the account's counter went on without this device:
    /// somebody announced a generation and sealed nothing that anybody can open.
    ///
    /// # Errors
    /// [`VaultError::Invalid`] when `generation` is not later or `secret` is not new.
    pub fn later(&self, generation: i64, secret: [u8; 32]) -> Result<Self, VaultError> {
        if secret == self.secret || generation <= self.generation {
            return Err(VaultError::Invalid);
        }
        Ok(Self {
            generation: counter(generation)?,
            secret,
            names: self.names,
        })
    }

    /// Which generation this is, counted from 1.
    #[must_use]
    pub fn generation(&self) -> i64 {
        self.generation
    }

    /// What a device with this key shows the account before it changes anything of Jake's. It is
    /// made from the secret of this generation, the account and the generation, so a device that
    /// was removed cannot make the one after, and it says nothing about the key. It goes only into
    /// the body of a request: never into a log, an address or an error.
    ///
    /// # Errors
    /// [`VaultError::Invalid`] for a malformed account.
    pub fn proof(&self, account: &str) -> Result<Zeroizing<[u8; 32]>, VaultError> {
        let account = account_id(account)?;
        derive(
            &self.secret,
            &format!("noyce-jake-proof-v1|{account}|{}", self.generation),
        )
    }

    /// What the account keeps of [`JakeKey::proof`]: its SHA-256. Whoever starts a generation
    /// hands it over with the first keys.
    ///
    /// # Errors
    /// [`VaultError::Invalid`] for a malformed account.
    pub fn proof_kept(&self, account: &str) -> Result<[u8; 32], VaultError> {
        Ok(Sha256::digest(self.proof(account)?.as_slice()).into())
    }

    /// What the person's computers show each other before they talk directly. Only a device with
    /// this key can make it, and the account never gets it, unlike [`JakeKey::proof`].
    ///
    /// # Errors
    /// [`VaultError::Invalid`] for a malformed account.
    pub fn between(&self, account: &str) -> Result<Zeroizing<[u8; 32]>, VaultError> {
        let account = account_id(account)?;
        derive(
            &self.secret,
            &format!("noyce-jake-link-v1|{account}|{}", self.generation),
        )
    }

    pub(super) fn text(&self) -> Zeroizing<String> {
        let secret = Zeroizing::new(encode_hex(&self.secret));
        let names = Zeroizing::new(encode_hex(&self.names));
        Zeroizing::new(format!(
            r#"{{"secret":"{}","names":"{}"}}"#,
            *secret, *names
        ))
    }

    pub(super) fn from_text(generation: i64, text: &[u8]) -> Result<Self, VaultError> {
        let text: KeyText<'_> =
            serde_json::from_slice(text).map_err(|_| VaultError::Unauthenticated)?;
        let bytes = |hex: &str| {
            let bytes = Zeroizing::new(decode_hex(hex).unwrap_or_default());
            <[u8; 32]>::try_from(bytes.as_slice()).map_err(|_| VaultError::Unauthenticated)
        };
        Ok(Self {
            generation: counter(generation)?,
            secret: bytes(text.secret)?,
            names: bytes(text.names)?,
        })
    }

    /// What the server calls the item `name`, such as `list/<id>`. The content has to say its own
    /// name, because nobody can get it back from this one.
    ///
    /// # Errors
    /// [`VaultError::Invalid`] for a name that is empty or over 200 bytes.
    pub fn item_name(&self, name: &str) -> Result<String, VaultError> {
        if !(1..=200).contains(&name.len()) {
            return Err(VaultError::Invalid);
        }
        let hash = derive(&self.names, &format!("noyce-jake-name-v1|{name}"))?;
        Ok(encode_hex(hash.as_slice()))
    }

    /// Where a sealed value belongs: its kind, then everything about it the server could change.
    /// No part can contain the `|` between them.
    fn place(
        &self,
        kind: &str,
        account: &str,
        generation: i64,
        format: u32,
        rest: &str,
    ) -> Result<String, VaultError> {
        if generation != self.generation {
            return Err(VaultError::OtherGeneration(generation));
        }
        if format == 0 {
            return Err(VaultError::Invalid);
        }
        let account = account_id(account)?;
        Ok(format!(
            "noyce-jake-{kind}-v1|{account}|{generation}|{format}|{rest}"
        ))
    }

    fn item_place(&self, account: &str, item: &Item) -> Result<String, VaultError> {
        let named = item.name.len() == 64 && item.name.bytes().all(|it| it.is_ascii_hexdigit());
        if !named {
            return Err(VaultError::Invalid);
        }
        let rest = format!(
            "{}|{}|{}",
            item.name,
            counter(item.version)?,
            u8::from(item.deleted)
        );
        self.place("item", account, item.generation, item.format, &rest)
    }

    /// Seals the next version of the item `name`, or its deletion when there is no `content`.
    /// `seen` is what this device remembers of it, `None` for a new one.
    ///
    /// # Errors
    /// [`VaultError::NewerFormat`] when a newer Noyce wrote the version before, which then has to
    /// stay; [`VaultError::TooLarge`] and [`VaultError::Invalid`] for the values given.
    pub fn write_item(
        &self,
        account: &str,
        name: &str,
        seen: Option<&Seen>,
        format: u32,
        salt: [u8; SALT],
        content: Option<&[u8]>,
    ) -> Result<(Item, Seen), VaultError> {
        if seen.is_some_and(|it| !it.understood) {
            return Err(VaultError::NewerFormat);
        }
        let bytes = content.unwrap_or_default();
        if bytes.len() > MAX_ITEM {
            return Err(VaultError::TooLarge);
        }
        let mut item = Item {
            name: self.item_name(name)?,
            version: seen.map_or(1, |it| it.version + 1),
            generation: self.generation,
            format,
            deleted: content.is_none(),
            sealed: Vec::new(),
        };
        item.sealed = lock(&self.secret, &self.item_place(account, &item)?, salt, bytes)?;
        let seen = Seen::of(&item, true);
        Ok((item, seen))
    }

    /// Reads an item the server returned. `seen` is what this device remembers of it and `format`
    /// the newest format it can read.
    ///
    /// # Errors
    /// [`VaultError::Rollback`] for an older copy than the one seen, or a newer one sealed with an
    /// older key than the one seen, [`VaultError::OtherGeneration`] when it needs another key and
    /// [`VaultError::Unauthenticated`] when it is not what was written.
    pub fn read_item(
        &self,
        account: &str,
        item: &Item,
        seen: Option<&Seen>,
        format: u32,
    ) -> Result<Read, VaultError> {
        let now = Seen::of(item, item.format <= format);
        if let Some(seen) = seen {
            if item.version < seen.version
                || (item.version == seen.version && now.digest != seen.digest)
                // Written later with an older key: only a device that was removed does that.
                || item.generation < seen.generation
            {
                return Err(VaultError::Rollback);
            }
            if item.version == seen.version && seen.understood {
                return Ok(Read::Same);
            }
        }
        // Opened also when its format is too new: otherwise the server could say so of any item.
        let content = unlock(&self.secret, &self.item_place(account, item)?, &item.sealed)?;
        Ok(if now.understood {
            Read::New {
                content: (!item.deleted).then_some(content),
                seen: now,
            }
        } else {
            Read::Newer { seen: now }
        })
    }

    /// Seals a message for the computer that runs him.
    ///
    /// # Errors
    /// [`VaultError::TooLarge`] or [`VaultError::Invalid`] for the values given.
    pub fn seal_message(
        &self,
        account: &str,
        id: &str,
        from: &str,
        format: u32,
        salt: [u8; SALT],
        content: &[u8],
    ) -> Result<Message, VaultError> {
        if content.len() > MAX_MESSAGE {
            return Err(VaultError::TooLarge);
        }
        let mut message = Message {
            id: id.to_owned(),
            from: from.to_owned(),
            generation: self.generation,
            format,
            sealed: Vec::new(),
        };
        let place = self.message_place(account, &message)?;
        message.sealed = lock(&self.secret, &place, salt, content)?;
        Ok(message)
    }

    fn message_place(&self, account: &str, message: &Message) -> Result<String, VaultError> {
        let rest = format!("{}|{}", random_id(&message.id)?, random_id(&message.from)?);
        self.place(
            "message",
            account,
            message.generation,
            message.format,
            &rest,
        )
    }

    /// Opens a message. `format` is the newest one this Noyce can read.
    ///
    /// # Errors
    /// [`VaultError::NewerFormat`] when it has to wait for an update, [`VaultError::Unauthenticated`]
    /// when no device with Jake's key wrote it.
    pub fn open_message(
        &self,
        account: &str,
        message: &Message,
        format: u32,
    ) -> Result<Vec<u8>, VaultError> {
        let place = self.message_place(account, message)?;
        let content = unlock(&self.secret, &place, &message.sealed)?;
        if message.format > format {
            return Err(VaultError::NewerFormat);
        }
        Ok(content)
    }
}

/// Whether a reader may have missed deletions. The server clears old ones away and says up to which
/// position (`swept`); one that has read up to `position` only has to read everything again. What is
/// no longer there was deleted only if one of the person's devices says so, sealed: the server alone
/// could leave out anything. To ask again after the last page: with the position it started from, or,
/// when it read everything, the newest position there was when it began.
#[must_use]
pub fn missed(position: i64, swept: i64) -> bool {
    swept > position
}

impl Seen {
    /// What to remember of an item as the account has it, whether or not it can be opened.
    #[must_use]
    pub fn of(item: &Item, understood: bool) -> Self {
        Self {
            version: item.version,
            generation: item.generation,
            digest: encode_hex(&Sha256::digest(&item.sealed)),
            understood,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    const ACCOUNT: &str = "6f1c0d6e-1111-4222-8333-944455556666";
    const OTHER: &str = "7f1c0d6e-1111-4222-8333-944455556666";
    const LAPTOP: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const PHONE: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    const ID: &str = "0123456789abcdef0123456789abcdef";

    fn key() -> JakeKey {
        JakeKey::first([7; 32], [8; 32])
    }

    fn device(id: &str, private: u8) -> Device {
        Device::new(ACCOUNT, id, [private; 32]).unwrap()
    }

    /// Every copy of `sealed` with one bit of one byte changed, and the ones cut short or longer.
    fn damaged(sealed: &[u8]) -> Vec<Vec<u8>> {
        let mut all: Vec<Vec<u8>> = (0..sealed.len())
            .map(|at| {
                let mut copy = sealed.to_vec();
                copy[at] ^= 1;
                copy
            })
            .collect();
        all.push(sealed[..sealed.len() - 1].to_vec());
        all.push([sealed, &[0]].concat());
        all.push(Vec::new());
        all
    }

    #[test]
    fn the_key_opens_for_one_device_from_a_sender_it_trusts() {
        let (laptop, phone) = (device(LAPTOP, 1), device(PHONE, 2));
        let sealed = laptop
            .seal_key(&key(), &phone.as_trusted(), [9; 16])
            .unwrap();
        let opened = phone.open_key(&[laptop.as_trusted()], &sealed).unwrap();
        assert_eq!(opened.generation(), 1);
        assert_eq!((opened.secret, opened.names), ([7; 32], [8; 32]));
        assert!(!format!("{opened:?}").contains('7'));

        // A sender nobody approved here, though the server says it is one of the person's.
        let trusts = |all: &[TrustedDevice], sealed: &SealedKey| phone.open_key(all, sealed).err();
        assert_eq!(trusts(&[], &sealed), Some(VaultError::UntrustedSender));
        assert_eq!(
            trusts(&[phone.as_trusted()], &sealed),
            Some(VaultError::UntrustedSender)
        );
        // Somebody else's key under the name of a trusted device.
        let thief = device(LAPTOP, 3)
            .seal_key(&key(), &phone.as_trusted(), [9; 16])
            .unwrap();
        assert_eq!(
            trusts(&[laptop.as_trusted()], &thief),
            Some(VaultError::Unauthenticated)
        );
    }

    #[test]
    fn a_sealed_key_is_bound_to_account_generation_sender_and_recipient() {
        let (laptop, phone) = (device(LAPTOP, 1), device(PHONE, 2));
        let sealed = laptop
            .seal_key(&key(), &phone.as_trusted(), [9; 16])
            .unwrap();
        let trusted = [
            laptop.as_trusted(),
            // The same key under another id: only the id differs.
            TrustedDevice::approved(ID, laptop.as_trusted().public).unwrap(),
        ];
        let fails = |device: &Device, sealed: &SealedKey| {
            assert_eq!(
                device.open_key(&trusted, sealed).err(),
                Some(VaultError::Unauthenticated)
            );
        };
        for sealed in damaged(&sealed.sealed).into_iter().map(|bytes| SealedKey {
            sealed: bytes,
            ..sealed.clone()
        }) {
            fails(&phone, &sealed);
        }
        let generation = SealedKey {
            generation: 2,
            ..sealed.clone()
        };
        fails(&phone, &generation);
        let sender = SealedKey {
            sender: ID.into(),
            ..sealed.clone()
        };
        fails(&phone, &sender);
        fails(&Device::new(OTHER, PHONE, [2; 32]).unwrap(), &sealed);
        fails(&device(PHONE, 4), &sealed);
        // The same device key under another id, with the recipient as sent and changed to match.
        fails(&device(ID, 2), &sealed);
        let recipient = SealedKey {
            recipient: ID.into(),
            ..sealed.clone()
        };
        fails(&device(ID, 2), &recipient);
        fails(&phone, &recipient);
    }

    #[test]
    fn a_new_generation_has_a_new_secret_and_the_same_names() {
        let old = key();
        let new = old.next([5; 32]).unwrap();
        assert_eq!(new.generation(), 2);
        assert_eq!(
            new.item_name("list/shopping").unwrap(),
            old.item_name("list/shopping").unwrap()
        );
        // The same secret again is no new generation.
        assert_eq!(old.next([7; 32]).err(), Some(VaultError::Invalid));

        let (item, seen) = new
            .write_item(ACCOUNT, "list/shopping", None, 1, [1; 16], Some(b"milk"))
            .unwrap();
        // A device that was removed has only the old one.
        assert_eq!(
            old.read_item(ACCOUNT, &item, None, 1).err(),
            Some(VaultError::OtherGeneration(2))
        );
        let lied = Item {
            generation: 1,
            ..item.clone()
        };
        assert_eq!(
            old.read_item(ACCOUNT, &lied, None, 1).err(),
            Some(VaultError::Unauthenticated)
        );
        // Sealing an item again under a new generation is a version like any other.
        let (again, _) = new
            .next([4; 32])
            .unwrap()
            .write_item(
                ACCOUNT,
                "list/shopping",
                Some(&seen),
                1,
                [2; 16],
                Some(b"milk"),
            )
            .unwrap();
        assert_eq!((again.version, again.generation), (2, 3));
        assert_eq!(again.name, item.name);
    }

    #[test]
    fn names_say_nothing_and_depend_on_the_key() {
        let name = key().item_name("list/shopping").unwrap();
        assert!(name.len() == 64 && !name.contains("list"));
        assert_ne!(name, key().item_name("list/work").unwrap());
        let other = JakeKey::first([7; 32], [9; 32]);
        assert_ne!(name, other.item_name("list/shopping").unwrap());
        assert!(key().item_name("").is_err());
        assert!(key().item_name(&"x".repeat(201)).is_err());
    }

    fn item() -> (Item, Seen) {
        key()
            .write_item(
                ACCOUNT,
                "memory/tea",
                None,
                3,
                [1; 16],
                Some(b"likes green tea"),
            )
            .unwrap()
    }

    #[test]
    fn an_item_opens_only_as_what_it_was_written() {
        let (item, seen) = item();
        assert_eq!((item.version, item.generation, item.format), (1, 1, 3));
        assert_eq!(item.sealed.len(), b"likes green tea".len() + OVERHEAD);
        let content = Some(b"likes green tea".to_vec());
        assert_eq!(
            key().read_item(ACCOUNT, &item, None, 3),
            Ok(Read::New {
                content,
                seen: seen.clone()
            })
        );
        let fails = |account: &str, item: &Item| {
            assert_eq!(
                key().read_item(account, item, None, 9),
                Err(VaultError::Unauthenticated)
            );
        };
        for bytes in damaged(&item.sealed) {
            fails(
                ACCOUNT,
                &Item {
                    sealed: bytes,
                    ..item.clone()
                },
            );
        }
        fails(OTHER, &item);
        let name = key().item_name("memory/coffee").unwrap();
        fails(
            ACCOUNT,
            &Item {
                name,
                ..item.clone()
            },
        );
        fails(
            ACCOUNT,
            &Item {
                version: 2,
                ..item.clone()
            },
        );
        fails(
            ACCOUNT,
            &Item {
                format: 4,
                ..item.clone()
            },
        );
        fails(
            ACCOUNT,
            &Item {
                deleted: true,
                ..item.clone()
            },
        );
        // Only the number of the generation differs, not the key.
        let later = JakeKey::from_text(2, key().text().as_bytes()).unwrap();
        let moved = Item {
            generation: 2,
            ..item.clone()
        };
        assert_eq!(
            later.read_item(ACCOUNT, &moved, None, 9),
            Err(VaultError::Unauthenticated)
        );
        let wrong = JakeKey::first([6; 32], [8; 32]);
        assert_eq!(
            wrong.read_item(ACCOUNT, &item, None, 3),
            Err(VaultError::Unauthenticated)
        );
    }

    #[test]
    fn a_deleted_item_cannot_be_brought_back() {
        let (_, seen) = item();
        let (gone, after) = key()
            .write_item(ACCOUNT, "memory/tea", Some(&seen), 3, [2; 16], None)
            .unwrap();
        assert!(gone.deleted && gone.version == 2 && gone.sealed.len() == OVERHEAD);
        assert_eq!(
            key().read_item(ACCOUNT, &gone, Some(&seen), 3),
            Ok(Read::New {
                content: None,
                seen: after
            })
        );
        let alive = Item {
            deleted: false,
            ..gone
        };
        assert_eq!(
            key().read_item(ACCOUNT, &alive, Some(&seen), 3),
            Err(VaultError::Unauthenticated)
        );
    }

    #[test]
    fn an_older_copy_is_refused() {
        let (first, seen) = item();
        let write = |seen: &Seen, salt: u8, text: &[u8]| {
            key()
                .write_item(ACCOUNT, "memory/tea", Some(seen), 3, [salt; 16], Some(text))
                .unwrap()
        };
        let (second, newest) = write(&seen, 2, b"likes black tea");
        assert_eq!(
            key().read_item(ACCOUNT, &second, Some(&newest), 3),
            Ok(Read::Same)
        );
        assert_eq!(
            key().read_item(ACCOUNT, &first, Some(&newest), 3),
            Err(VaultError::Rollback)
        );
        // A server set back to the first version, where another second one was written.
        let (other, _) = write(&seen, 3, b"hates tea");
        assert_eq!(
            key().read_item(ACCOUNT, &other, Some(&newest), 3),
            Err(VaultError::Rollback)
        );
    }

    #[test]
    fn an_item_from_a_newer_noyce_stays_as_it_is() {
        let (newer, _) = item();
        let seen = match key().read_item(ACCOUNT, &newer, None, 2) {
            Ok(Read::Newer { seen }) => Some(seen),
            _ => None,
        }
        .unwrap();
        assert!(!seen.understood && seen.version == 1);
        // Not written over, not deleted, and still the same answer next time.
        for content in [Some(&b"x"[..]), None] {
            assert_eq!(
                key()
                    .write_item(ACCOUNT, "memory/tea", Some(&seen), 2, [2; 16], content)
                    .err(),
                Some(VaultError::NewerFormat)
            );
        }
        assert_eq!(
            key().read_item(ACCOUNT, &newer, Some(&seen), 2),
            Ok(Read::Newer { seen: seen.clone() })
        );
        // Once Noyce was updated it is read, though the version was seen before.
        assert!(matches!(
            key().read_item(ACCOUNT, &newer, Some(&seen), 3),
            Ok(Read::New { .. })
        ));
        // The server cannot make a device leave an item alone by saying that it is newer.
        let lied = Item {
            format: 9,
            ..newer.clone()
        };
        assert_eq!(
            key().read_item(ACCOUNT, &lied, None, 3),
            Err(VaultError::Unauthenticated)
        );
    }

    #[test]
    fn messages_open_only_as_what_they_are() {
        let key = key();
        let message = key
            .seal_message(ACCOUNT, ID, PHONE, 1, [1; 16], b"hello")
            .unwrap();
        assert_eq!(
            key.open_message(ACCOUNT, &message, 1),
            Ok(b"hello".to_vec())
        );

        let not = |result: Result<Vec<u8>, VaultError>| {
            assert_eq!(result, Err(VaultError::Unauthenticated));
        };
        for bytes in damaged(&message.sealed) {
            let message = Message {
                sealed: bytes,
                ..message.clone()
            };
            not(key.open_message(ACCOUNT, &message, 1));
        }
        // Another account, id, sender or format.
        not(key.open_message(OTHER, &message, 1));
        for changed in [
            Message {
                id: LAPTOP.into(),
                ..message.clone()
            },
            Message {
                from: LAPTOP.into(),
                ..message.clone()
            },
            Message {
                format: 2,
                ..message.clone()
            },
        ] {
            not(key.open_message(ACCOUNT, &changed, 9));
        }
        // One kind as the other, with everything that can be the same being the same.
        let (item, _) = key
            .write_item(ACCOUNT, "a", None, 1, [1; 16], Some(b"hello"))
            .unwrap();
        not(key.open_message(
            ACCOUNT,
            &Message {
                sealed: item.sealed.clone(),
                ..message.clone()
            },
            1,
        ));
        let lied = Item {
            sealed: message.sealed.clone(),
            ..item
        };
        assert_eq!(
            key.read_item(ACCOUNT, &lied, None, 1),
            Err(VaultError::Unauthenticated)
        );
        // Another generation, also when only its number differs, and a newer format.
        let later = JakeKey::from_text(2, key.text().as_bytes()).unwrap();
        let moved = Message {
            generation: 2,
            ..message.clone()
        };
        not(later.open_message(ACCOUNT, &moved, 1));
        let new = key.next([5; 32]).unwrap();
        assert_eq!(
            new.open_message(ACCOUNT, &message, 1),
            Err(VaultError::OtherGeneration(1))
        );
        let newer = key
            .seal_message(ACCOUNT, ID, PHONE, 2, [1; 16], b"hello")
            .unwrap();
        assert_eq!(
            key.open_message(ACCOUNT, &newer, 1),
            Err(VaultError::NewerFormat)
        );
    }

    #[test]
    fn a_new_salt_gives_a_new_key() {
        let seal = |salt| {
            let (item, _) = key()
                .write_item(ACCOUNT, "a", None, 1, salt, Some(&[0; 64]))
                .unwrap();
            item.sealed[SALT..].to_vec()
        };
        assert_ne!(seal([1; 16]), seal([2; 16]));
    }

    #[test]
    fn sizes_and_values_have_limits() {
        let key = key();
        let content = vec![0; MAX_ITEM + 1];
        let item = |size: usize| {
            key.write_item(ACCOUNT, "a", None, 1, [1; 16], Some(&content[..size]))
                .map(|(item, _)| item.sealed.len())
        };
        assert_eq!(item(MAX_ITEM), Ok(MAX_ITEM + OVERHEAD));
        assert_eq!(item(MAX_ITEM + 1), Err(VaultError::TooLarge));
        let message = |size: usize| {
            key.seal_message(ACCOUNT, ID, PHONE, 1, [1; 16], &content[..size])
                .map(|it| it.sealed.len())
        };
        assert_eq!(message(MAX_MESSAGE), Ok(MAX_MESSAGE + OVERHEAD));
        assert_eq!(message(MAX_MESSAGE + 1), Err(VaultError::TooLarge));

        // Nothing that could be read as another field gets into what is authenticated.
        let bad = |account: &str, id: &str, from: &str, format| {
            key.seal_message(account, id, from, format, [1; 16], b"x")
                .err()
        };
        assert_eq!(bad(ACCOUNT, ID, PHONE, 1), None);
        for (account, id, from, format) in [
            ("a|b", ID, PHONE, 1),
            ("", ID, PHONE, 1),
            (ACCOUNT.to_uppercase().as_str(), ID, PHONE, 1),
            (ACCOUNT, "1", PHONE, 1),
            (ACCOUNT, ID, "phone|1", 1),
            (ACCOUNT, ID, PHONE, 0),
        ] {
            assert_eq!(bad(account, id, from, format), Some(VaultError::Invalid));
        }
        assert!(Device::new("a|b", PHONE, [1; 32]).is_err());
        assert!(Device::new(ACCOUNT, "phone", [1; 32]).is_err());
        assert!(TrustedDevice::approved("phone", [1; 32]).is_err());
        // Keys that would give everybody the same secret.
        assert_eq!(
            TrustedDevice::approved(PHONE, [0; 32]).err(),
            Some(VaultError::Invalid)
        );
        let last = Seen {
            version: MOST,
            generation: 1,
            digest: String::new(),
            understood: true,
        };
        assert_eq!(
            key.write_item(ACCOUNT, "a", Some(&last), 1, [1; 16], None)
                .err(),
            Some(VaultError::Invalid)
        );
    }

    #[test]
    fn a_newer_version_sealed_with_an_older_key_is_refused() {
        // The laptop was removed after version 1. Everybody else has the key of generation 2 and
        // keeps the first one for what was written with it.
        let (old, new) = (key(), key().next([5; 32]).unwrap());
        let write = |key: &JakeKey, seen: Option<&Seen>, text: &[u8]| {
            key.write_item(ACCOUNT, "memory/tea", seen, 3, [4; 16], Some(text))
                .unwrap()
        };
        let (_, seen_first) = write(&old, None, b"likes green tea");
        let (second, seen_second) = write(&new, Some(&seen_first), b"likes black tea");
        assert_eq!((seen_first.generation, seen_second.generation), (1, 2));
        assert!(matches!(
            new.read_item(ACCOUNT, &second, Some(&seen_first), 3),
            Ok(Read::New { .. })
        ));
        // The removed laptop and a dishonest server: version 3, sealed with the key it still has.
        let (forged, _) = write(&old, Some(&seen_second), b"hates tea");
        assert_eq!((forged.version, forged.generation), (3, 1));
        assert_eq!(
            old.read_item(ACCOUNT, &forged, Some(&seen_second), 3),
            Err(VaultError::Rollback)
        );
        // Saying that it is of the new generation does not help: the key does not fit.
        let lied = Item {
            generation: 2,
            ..forged.clone()
        };
        assert_eq!(
            new.read_item(ACCOUNT, &lied, Some(&seen_second), 3),
            Err(VaultError::Unauthenticated)
        );
        // What a device has only seen in the first generation may still go on in it: that is an
        // item nobody sealed again yet. [`Keyring`](super::super::keyring::Keyring) ends that.
        let (next, _) = write(&old, Some(&seen_first), b"likes white tea");
        assert!(matches!(
            old.read_item(ACCOUNT, &next, Some(&seen_first), 3),
            Ok(Read::New { .. })
        ));
        // The version it knows, read again. Said to be of an older generation, it is refused too.
        assert_eq!(
            new.read_item(ACCOUNT, &second, Some(&seen_second), 3),
            Ok(Read::Same)
        );
        let older = Item {
            generation: 1,
            ..second.clone()
        };
        assert_eq!(
            old.read_item(ACCOUNT, &older, Some(&seen_second), 3),
            Err(VaultError::Rollback)
        );
        let kept = serde_json::to_string(&seen_second).unwrap();
        assert_eq!(serde_json::from_str::<Seen>(&kept).unwrap(), seen_second);
    }

    #[test]
    fn a_start_over_begins_with_a_new_key_and_the_next_number() {
        let fresh = JakeKey::after(4, [1; 32], [2; 32]).unwrap();
        assert_eq!(fresh.generation(), 5);
        assert!(JakeKey::after(0, [7; 32], [8; 32]).unwrap().same(&key()));
        assert!(!fresh.same(&key()));
        assert_eq!(
            JakeKey::after(-1, [1; 32], [2; 32]).err(),
            Some(VaultError::Invalid)
        );
        // The last number comes from the account, which may say the largest there is.
        for last in [MOST, i64::MAX] {
            assert_eq!(
                JakeKey::after(last, [1; 32], [2; 32]).err(),
                Some(VaultError::Invalid)
            );
        }
        // Names are new too, so the server cannot tell which item is which from before.
        assert_ne!(fresh.item_name("a").unwrap(), key().item_name("a").unwrap());
        // A generation that somebody announced without a key is passed over.
        let later = key().later(4, [5; 32]).unwrap();
        assert_eq!(later.generation(), 4);
        assert_eq!(later.item_name("a").unwrap(), key().item_name("a").unwrap());
        assert_eq!(key().later(1, [5; 32]).err(), Some(VaultError::Invalid));
        assert_eq!(key().later(2, [7; 32]).err(), Some(VaultError::Invalid));
    }

    /// Everything that is sealed, once, from fixed bytes. The file is what other languages test
    /// against, so a change here is a change of format for data people already have.
    fn vectors() -> Value {
        let hex = |bytes: &[u8]| encode_hex(bytes);
        let (laptop, phone) = (device(LAPTOP, 1), device(PHONE, 2));
        let key = JakeKey::first([7; 32], [8; 32]).next([5; 32]).unwrap();
        let sealed = laptop.seal_key(&key, &phone.as_trusted(), [9; 16]).unwrap();
        let text = "Grüße, \u{1d11e} \"Jake\"\n";
        let (first, seen) = key
            .write_item(
                ACCOUNT,
                "memory/tea",
                None,
                3,
                [1; 16],
                Some(text.as_bytes()),
            )
            .unwrap();
        let (gone, _) = key
            .write_item(ACCOUNT, "memory/tea", Some(&seen), 3, [2; 16], None)
            .unwrap();
        let item = |item: &Item, content: Option<&str>| {
            json!({
                "of": "memory/tea", "name": item.name, "version": item.version,
                "generation": item.generation, "format": item.format, "deleted": item.deleted,
                "sealed": hex(&item.sealed), "content": content,
            })
        };
        let message = key
            .seal_message(ACCOUNT, ID, PHONE, 1, [3; 16], text.as_bytes())
            .unwrap();
        let code = crate::jake::recovery::RecoveryCode::new(std::array::from_fn(|at| at as u8 * 7));
        json!({
            "about": "Made by crates/core/src/jake/vault.rs. Byte strings are lowercase hex. A sealed value is a 16-byte salt, the ciphertext and a 16-byte tag.",
            "account": ACCOUNT,
            "devices": [
                { "id": LAPTOP, "private": hex(&[1; 32]), "public": hex(&laptop.as_trusted().public) },
                { "id": PHONE, "private": hex(&[2; 32]), "public": hex(&phone.as_trusted().public) },
            ],
            "key": { "generation": 2, "secret": hex(&[5; 32]), "names": hex(&[8; 32]) },
            "sealed_key": {
                "generation": 2, "sender": sealed.sender, "recipient": sealed.recipient,
                "sealed": hex(&sealed.sealed),
            },
            "recovery": {
                "code": *code.shown(), "generation": 2,
                "sealed": hex(&code.seal_key(ACCOUNT, &key, [6; 16]).unwrap()),
            },
            "items": [item(&first, Some(text)), item(&gone, None)],
            "message": {
                "id": message.id, "from": message.from, "generation": 2, "format": 1,
                "sealed": hex(&message.sealed), "content": text,
            },
        })
    }

    #[test]
    fn the_checked_in_examples_are_what_is_sealed_today() {
        let file: Value =
            serde_json::from_str(include_str!("../../../../fixtures/jake/vault-v1.json")).unwrap();
        let now = vectors();
        assert_eq!(
            file,
            now,
            "sealed differently:\n{}",
            serde_json::to_string_pretty(&now).unwrap()
        );
    }

    #[test]
    fn a_device_s_id_is_made_from_its_key_and_from_nothing_else() {
        let public = |private: u8| device(LAPTOP, private).as_trusted().public;
        let id = device_id(public(1));
        assert_eq!(id.len(), 32);
        assert!(
            id.bytes()
                .all(|it| it.is_ascii_digit() || (b'a'..=b'f').contains(&it))
        );
        assert_eq!(id, device_id(public(1)));
        assert_ne!(id, device_id(public(2)));
        // It is an id the account takes.
        assert!(Device::new(ACCOUNT, &id, [1; 32]).is_ok());
    }

    #[test]
    fn a_note_opens_for_the_device_it_was_sealed_for_and_from_nobody_else() {
        let (laptop, phone, other) = (device(LAPTOP, 1), device(PHONE, 2), device(ID, 3));
        let to = phone.as_trusted();
        let sealed = laptop.seal_note(&to, [9; 16], b"what I know").unwrap();
        assert_eq!(
            phone.open_note(&laptop.as_trusted(), &sealed).unwrap(),
            b"what I know"
        );
        assert!(!sealed.windows(4).any(|it| it == b"know"));
        let refused: Result<Vec<u8>, VaultError> = Err(VaultError::Unauthenticated);
        // Another reader, another sender, the reader as its own sender, another account.
        assert_eq!(other.open_note(&laptop.as_trusted(), &sealed), refused);
        assert_eq!(phone.open_note(&other.as_trusted(), &sealed), refused);
        assert_eq!(phone.open_note(&to, &sealed), refused);
        // The same key under another id did not write it.
        let renamed = device(ID, 1).as_trusted();
        assert_eq!(phone.open_note(&renamed, &sealed), refused);
        let elsewhere = Device::new(OTHER, PHONE, [2; 32]).unwrap();
        assert_eq!(elsewhere.open_note(&laptop.as_trusted(), &sealed), refused);
        // Jake's key sealed for the same device is no note, and a note is no key.
        let as_key = laptop.seal_key(&key(), &to, [9; 16]).unwrap();
        assert_eq!(
            phone.open_note(&laptop.as_trusted(), &as_key.sealed),
            refused
        );
        let as_note = SealedKey {
            sealed: sealed.clone(),
            ..as_key
        };
        assert!(phone.open_key(&[laptop.as_trusted()], &as_note).is_err());
        for broken in damaged(&sealed) {
            assert_eq!(phone.open_note(&laptop.as_trusted(), &broken), refused);
        }
        // As much as a device knows of 32 others, and not more.
        assert!(laptop.seal_note(&to, [9; 16], &vec![0; MAX_NOTE]).is_ok());
        assert_eq!(
            laptop.seal_note(&to, [9; 16], &vec![0; MAX_NOTE + 1]),
            Err(VaultError::TooLarge)
        );
    }

    #[test]
    fn the_proof_of_a_key_is_made_from_its_secret_the_account_and_the_generation() {
        let first = key();
        let proof = first.proof(ACCOUNT).unwrap();
        assert_eq!(*proof, *first.proof(ACCOUNT).unwrap());
        // Another account, the next generation, another secret: another proof each time.
        assert_ne!(*proof, *first.proof(OTHER).unwrap());
        // The same secret under the next number, as after the person started over.
        let second = JakeKey::after(1, [7; 32], [8; 32]).unwrap();
        assert_ne!(*proof, *second.proof(ACCOUNT).unwrap());
        assert_ne!(
            *proof,
            *JakeKey::first([6; 32], [8; 32]).proof(ACCOUNT).unwrap()
        );
        // The names key never changes with a removal, so nothing of the proof comes from it.
        assert_eq!(
            *proof,
            *JakeKey::first([7; 32], [9; 32]).proof(ACCOUNT).unwrap()
        );
        // The account keeps a hash of it, which is neither the proof nor the secret.
        let kept = first.proof_kept(ACCOUNT).unwrap();
        assert_eq!(kept, <[u8; 32]>::from(Sha256::digest(proof.as_slice())));
        assert!(kept != *proof && kept != [7; 32] && *proof != [7; 32]);
        assert!(first.proof("no account").is_err());
    }

    /// The browser's code and the database make and check the same values
    /// (`web/test/jake-device.test.mjs`, `supabase/tests/jake_account.test.mjs`).
    #[test]
    fn the_checked_in_ids_proof_and_note_are_what_is_made_today() {
        let read = |text: &str| serde_json::from_str::<Value>(text).unwrap();
        let file = read(include_str!("../../../../fixtures/jake/join-v1.json"));
        let word = |value: &Value| value.as_str().unwrap().to_owned();
        let pair = |private: u8| {
            let public = device(ID, private).as_trusted().public;
            Device::new(ACCOUNT, &device_id(public), [private; 32]).unwrap()
        };
        let (laptop, phone) = (pair(1), pair(2));
        assert_eq!(laptop.as_trusted().id(), word(&file["ids"][0]));
        assert_eq!(phone.as_trusted().id(), word(&file["ids"][1]));
        let key = JakeKey::first([7; 32], [8; 32]).next([5; 32]).unwrap();
        assert_eq!(
            encode_hex(key.proof(ACCOUNT).unwrap().as_slice()),
            word(&file["write_proof"]["proof"])
        );
        assert_eq!(
            encode_hex(&key.proof_kept(ACCOUNT).unwrap()),
            word(&file["write_proof"]["kept"])
        );
        // The note was sealed by the browser's code: this side opens it, and seals the same bytes.
        let content = word(&file["note"]["content"]);
        let sealed = decode_hex(&word(&file["note"]["sealed"])).unwrap();
        assert_eq!(
            phone.open_note(&laptop.as_trusted(), &sealed).unwrap(),
            content.as_bytes()
        );
        assert_eq!(
            laptop.seal_note(&phone.as_trusted(), [14; 16], content.as_bytes()),
            Ok(sealed)
        );
        // It is what a device hands the one it lets in, and that one takes it.
        let mut known = crate::jake::roster::Memory::default();
        assert_eq!(known.inherit(content.as_bytes()), Ok(()));
        let desk = known.get(&word(&file["ids"][0])).unwrap();
        assert_eq!(
            (desk.name.as_str(), desk.first_seen),
            ("Desk", 1_800_000_000)
        );
    }

    #[test]
    fn a_device_that_was_off_for_long_reads_everything_again() {
        // Deletions up to 40 were cleared away. Who read up to there has seen them all.
        assert!(!missed(40, 40) && !missed(41, 40) && !missed(0, 0));
        assert!(missed(39, 40) && missed(0, 40));
    }
}

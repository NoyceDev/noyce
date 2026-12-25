//! The list of devices that may read Jake, with their keys. It is sealed with Jake's key like an
//! item, so a new device learns the others from the one that let it in, and the server cannot add
//! a device, swap a key or bring back one that was removed.
//!
//! Whoever has Jake's key can change the list. Such a device can read everything anyway.
//!
//! The server's own list of devices is only where a waiting device puts its key and where the
//! sealed keys hang. Who is approved is decided here.
//!
//! Known limit. A device that was off while another one was removed still has that one in the
//! last list it took, and takes the next key from any device of that list. The remover leaves the
//! last list of the old key in the account, without the removed device, and a device that reads
//! it is safe. A dishonest server can hold that list back, and together with the removed device,
//! which still has the old key, hand the device that was off a "next" key of the removed device's
//! making. Nothing one device seals with a key the removed device has can end this. It ends for a
//! device when it reads the real list once, or when the person adds it again with a code; it ends
//! for good only with a second signer for a removal, which this step does not have.

use serde::{Deserialize, Serialize};

use super::recovery::RecoveryCopy;
use super::vault::{TrustedDevice, VaultError};
use crate::credential_sync::parse_key;

/// What the list is called as an item. Never used for anything else.
pub const NAME: &str = "devices";
/// How the list is written today.
pub const FORMAT: u32 = 1;
/// Most devices of one account, as in the database.
pub const MOST: usize = 32;

/// One approved device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    /// Its id in the account.
    pub id: String,
    /// `computer`, `phone` or `browser`.
    pub kind: String,
    /// What the person calls it.
    pub name: String,
    /// Its X25519 public key, lowercase hex.
    pub key: String,
}

/// The approved devices, and what all of them have to agree on.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Roster {
    /// The devices that may read Jake.
    pub devices: Vec<Member>,
    /// The oldest key generation still read: everything was sealed again with this one or a newer
    /// one. See [`super::keyring::Keyring::raise_floor`].
    pub floor: i64,
    /// The copies of Jake's key that the recovery code seals, one for each generation still read,
    /// as the device that made the code wrote them. Any signed-in device could replace them on the
    /// server; with this the others notice.
    #[serde(default)]
    pub recovery: Vec<RecoveryCopy>,
}

impl Roster {
    /// The list as it is sealed.
    #[must_use]
    pub fn written(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }

    /// Reads a list that was opened with Jake's key.
    ///
    /// # Errors
    /// [`VaultError::Invalid`] when it is no list, has a device twice, too many of them, or a key
    /// or id that is none. A device with Jake's key wrote it, so this is a mistake, not an attack.
    pub fn read(content: &[u8]) -> Result<Self, VaultError> {
        let roster: Self = serde_json::from_slice(content).map_err(|_| VaultError::Invalid)?;
        roster.trusted()?;
        let mut ids: Vec<&str> = roster.devices.iter().map(|it| it.id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        if ids.len() != roster.devices.len() || ids.len() > MOST || roster.floor < 1 {
            return Err(VaultError::Invalid);
        }
        Ok(roster)
    }

    /// The devices a key may come from.
    ///
    /// # Errors
    /// [`VaultError::Invalid`] for a key or id that is none.
    pub fn trusted(&self) -> Result<Vec<TrustedDevice>, VaultError> {
        self.devices.iter().map(Member::trusted).collect()
    }

    /// The device with this id, if it is approved.
    #[must_use]
    pub fn member(&self, id: &str) -> Option<&Member> {
        self.devices.iter().find(|it| it.id == id)
    }

    /// The list with one more device, or with that device as it is now.
    ///
    /// # Errors
    /// [`VaultError::TooLarge`] when the account has its 32 devices.
    pub fn with(&self, member: Member) -> Result<Self, VaultError> {
        let mut next = self.without(&member.id);
        if next.devices.len() >= MOST {
            return Err(VaultError::TooLarge);
        }
        member.trusted()?;
        next.devices.push(member);
        Ok(next)
    }

    /// The list without a device.
    #[must_use]
    pub fn without(&self, id: &str) -> Self {
        let mut next = self.clone();
        next.devices.retain(|it| it.id != id);
        next
    }
}

impl Member {
    /// This device as one a key may come from.
    ///
    /// # Errors
    /// [`VaultError::Invalid`] for a key or id that is none.
    pub fn trusted(&self) -> Result<TrustedDevice, VaultError> {
        let named = (1..=80).contains(&self.name.chars().count())
            && !self.name.chars().any(char::is_control)
            && matches!(self.kind.as_str(), "computer" | "phone" | "browser");
        if !named {
            return Err(VaultError::Invalid);
        }
        let key = parse_key(&self.key).map_err(|_| VaultError::Invalid)?;
        TrustedDevice::approved(&self.id, key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::credential_sync::public_key_hex;

    const LAPTOP: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const PHONE: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    fn member(id: &str, kind: &str, private: u8) -> Member {
        Member {
            id: id.into(),
            kind: kind.into(),
            name: format!("{kind} {private}"),
            key: public_key_hex([private; 32]),
        }
    }

    fn roster() -> Roster {
        Roster {
            devices: vec![member(LAPTOP, "computer", 1)],
            floor: 1,
            recovery: vec![RecoveryCopy::of(1, b"sealed")],
        }
    }

    #[test]
    fn the_list_is_read_as_it_was_written() {
        let both = roster().with(member(PHONE, "phone", 2)).unwrap();
        let read = Roster::read(&both.written()).unwrap();
        assert_eq!(read, both);
        assert_eq!(read.trusted().unwrap().len(), 2);
        assert_eq!(read.member(PHONE).map(|it| it.kind.as_str()), Some("phone"));
        assert!(read.member("cccccccccccccccccccccccccccccccc").is_none());
        // The same device again replaces what was there, for a new name.
        let renamed = Member {
            name: "Pixel".into(),
            ..member(PHONE, "phone", 2)
        };
        let again = both.with(renamed).unwrap();
        assert_eq!(again.devices.len(), 2);
        assert_eq!(
            again.member(PHONE).map(|it| it.name.as_str()),
            Some("Pixel")
        );
        assert_eq!(both.without(PHONE), roster());
        // A list from before recovery copies were written in it.
        let old = br#"{"devices":[],"floor":2}"#;
        assert!(Roster::read(old).unwrap().recovery.is_empty());
    }

    #[test]
    fn a_list_that_makes_no_sense_is_refused() {
        let bad = |change: &dyn Fn(&mut Roster)| {
            let mut roster = roster().with(member(PHONE, "phone", 2)).unwrap();
            change(&mut roster);
            assert_eq!(
                Roster::read(&roster.written()).err(),
                Some(VaultError::Invalid)
            );
        };
        bad(&|it| it.devices[1].id = LAPTOP.into());
        bad(&|it| it.devices[1].id = "phone".into());
        bad(&|it| it.devices[1].key = "00".repeat(32));
        bad(&|it| it.devices[1].key = "zz".into());
        bad(&|it| it.devices[1].kind = "toaster".into());
        bad(&|it| it.devices[1].name = String::new());
        bad(&|it| it.devices[1].name = "a\nb".into());
        bad(&|it| it.devices[1].name = "x".repeat(81));
        bad(&|it| it.floor = 0);
        assert_eq!(Roster::read(b"[]").err(), Some(VaultError::Invalid));
        assert_eq!(Roster::read(b"").err(), Some(VaultError::Invalid));
        // The account has room for 32 devices and no more.
        let mut full = roster();
        for at in 2..=MOST as u8 {
            full = full
                .with(member(&format!("{at:032x}"), "computer", at))
                .unwrap();
        }
        assert_eq!(full.devices.len(), MOST);
        assert!(Roster::read(&full.written()).is_ok());
        let one_more = member(&format!("{:032x}", 99), "phone", 99);
        assert_eq!(full.with(one_more).err(), Some(VaultError::TooLarge));
        // A device that is in it already still fits.
        assert!(full.with(member(LAPTOP, "computer", 1)).is_ok());
    }
}

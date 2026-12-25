//! Jake's keys as one device has them: one for each generation it may still read, and what it
//! remembers of them across restarts.
//!
//! A device that was removed keeps the keys it had. Two things end what it can do with them, with
//! a dishonest server's help or without:
//!
//! - **The newest generation is remembered.** It is the newest key this device opened from a device
//!   it trusts, never a number the server says. A server that offers an older one as the current
//!   one is refused, and nothing is written with an older key.
//! - **The floor.** When everything has been sealed again with the newest key and no message waits
//!   under an older one, an approved device says so in the sealed list of devices
//!   ([`super::roster`]). From then on nothing of an older generation is read at all. The older
//!   keys are kept: they open nothing this device was not allowed to read, and what it sealed
//!   itself and still has here ([`Keyring::held`]).
//!
//! Between a removal and the new floor, an item this device has never seen could still be offered
//! under an old key, and so could a message. That limit is in the threat model; `Seen` closes it
//! for every item a device has seen.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, Zeroizing};

use super::vault::{Item, JakeKey, Read, Seen, VaultError, account_id};

/// Who seals a message of an exchange between a phone and a computer that both have Jake's key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// The phone or browser, which asks.
    Phone,
    /// The computer, which answers.
    Computer,
}

/// The two numbers of one exchange, 32 hex digits each: the one the computer gave out for it and
/// the one the phone made. Each side takes its own from what it made itself, so a message of
/// another exchange opens nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exchange {
    /// Given out by the computer, and taken once.
    pub computer: String,
    /// Made by the phone for this one question.
    pub phone: String,
}

/// What the server says the current generation is, next to what this device has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Offered {
    /// The one this device writes with.
    Current,
    /// A newer one. This device needs its key, from a device it trusts, before it writes again.
    Newer,
}

/// The keys of every generation this device has.
pub struct Keyring {
    newest: JakeKey,
    older: BTreeMap<i64, JakeKey>,
    floor: i64,
}

impl std::fmt::Debug for Keyring {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Keyring(generation {}, floor {})",
            self.generation(),
            self.floor
        )
    }
}

/// How a keyring is kept on the device. It holds the keys themselves: owner-only storage.
#[derive(Serialize, Deserialize)]
struct Stored {
    floor: i64,
    keys: BTreeMap<i64, String>,
}

impl Drop for Stored {
    fn drop(&mut self) {
        self.keys.values_mut().for_each(Zeroize::zeroize);
    }
}

impl Keyring {
    /// A device's first key: the one it made, or the oldest one it was given. Nothing older is
    /// read: the device that lets a new one in seals every generation still in use for it.
    #[must_use]
    pub fn new(key: JakeKey) -> Self {
        Self {
            floor: key.generation(),
            newest: key,
            older: BTreeMap::new(),
        }
    }

    /// Keeps a key this device made or opened from a device it trusts.
    ///
    /// # Errors
    /// [`VaultError::Rollback`] when it already has another key for that generation: only one
    /// device can start a generation, so one of the two was never the account's.
    pub fn add(&mut self, key: JakeKey) -> Result<(), VaultError> {
        match self.held(key.generation()) {
            Some(held) if held.same(&key) => Ok(()),
            Some(_) => Err(VaultError::Rollback),
            None if key.generation() > self.generation() => {
                let before = std::mem::replace(&mut self.newest, key);
                self.older.insert(before.generation(), before);
                Ok(())
            }
            // Older than the floor: nothing is read with it, so it is not kept.
            None if key.generation() < self.floor => Ok(()),
            None => {
                self.older.insert(key.generation(), key);
                Ok(())
            }
        }
    }

    /// The key of one generation, also below the floor. Only for what this device sealed itself
    /// and kept on its own disk, where no removed device can put anything. For everything that
    /// comes from the account it is [`Keyring::key`].
    #[must_use]
    pub fn held(&self, generation: i64) -> Option<&JakeKey> {
        if generation == self.generation() {
            Some(&self.newest)
        } else {
            self.older.get(&generation)
        }
    }

    /// The key new things are sealed with.
    #[must_use]
    pub fn newest(&self) -> &JakeKey {
        &self.newest
    }

    /// The newest generation this device has a key for. It never goes down.
    #[must_use]
    pub fn generation(&self) -> i64 {
        self.newest.generation()
    }

    /// The oldest generation still read.
    #[must_use]
    pub fn floor(&self) -> i64 {
        self.floor
    }

    /// The generations a device that is approved now has to get: the ones still read.
    pub fn in_use(&self) -> impl Iterator<Item = &JakeKey> {
        let older = self.older.range(self.floor..).map(|(_, key)| key);
        older.chain(std::iter::once(&self.newest))
    }

    /// Takes the floor an approved device wrote into the sealed list of devices. It only goes up,
    /// and never above the newest key this device has.
    pub fn raise_floor(&mut self, floor: i64) {
        self.floor = self.floor.max(floor.min(self.generation()));
    }

    /// Compares the generation the server calls current with the one remembered here.
    ///
    /// # Errors
    /// [`VaultError::Rollback`] when the server offers an older one.
    pub fn offered(&self, generation: i64) -> Result<Offered, VaultError> {
        match generation.cmp(&self.generation()) {
            std::cmp::Ordering::Less => Err(VaultError::Rollback),
            std::cmp::Ordering::Equal => Ok(Offered::Current),
            std::cmp::Ordering::Greater => Ok(Offered::Newer),
        }
    }

    /// The key of one generation, for reading.
    ///
    /// # Errors
    /// [`VaultError::Rollback`] below the floor, [`VaultError::OtherGeneration`] when this device
    /// does not have that key (yet).
    pub fn key(&self, generation: i64) -> Result<&JakeKey, VaultError> {
        if generation < self.floor {
            return Err(VaultError::Rollback);
        }
        self.held(generation)
            .ok_or(VaultError::OtherGeneration(generation))
    }

    /// Seals the next version of an item with the newest key. See [`JakeKey::write_item`].
    ///
    /// # Errors
    /// As [`JakeKey::write_item`].
    pub fn write_item(
        &self,
        account: &str,
        name: &str,
        seen: Option<&Seen>,
        format: u32,
        salt: [u8; 16],
        content: Option<&[u8]>,
    ) -> Result<(Item, Seen), VaultError> {
        self.newest()
            .write_item(account, name, seen, format, salt, content)
    }

    /// Reads an item with the key of its generation. See [`JakeKey::read_item`].
    ///
    /// # Errors
    /// As [`JakeKey::read_item`], and [`VaultError::Rollback`] for a generation below the floor.
    pub fn read_item(
        &self,
        account: &str,
        item: &Item,
        seen: Option<&Seen>,
        format: u32,
    ) -> Result<Read, VaultError> {
        self.key(item.generation)?
            .read_item(account, item, seen, format)
    }

    /// Where one message of an exchange is sealed. The numbers have a fixed shape, so no part
    /// can run into the next one.
    fn exchange_place(account: &str, side: Side, with: &Exchange) -> Result<String, VaultError> {
        let hex =
            |it: &str| it.len() == 32 && it.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        if !hex(&with.computer) || !hex(&with.phone) {
            return Err(VaultError::Invalid);
        }
        let side = match side {
            Side::Phone => "ask",
            Side::Computer => "reply",
        };
        Ok(format!(
            "noyce-jake-{side}-v1|{}|{}|{}",
            account_id(account)?,
            with.computer,
            with.phone
        ))
    }

    /// Seals what a phone asks a computer, or what the computer answers, with Jake's newest key.
    /// The connection between the two may be read and changed on the way by whoever runs the
    /// account: it then reads neither, cannot ask or answer in their place, and cannot use a
    /// message again, because each one belongs to the numbers both sides made for it.
    ///
    /// # Errors
    /// [`VaultError::Invalid`] for a malformed account or number, [`VaultError::TooLarge`] for
    /// content that does not fit.
    pub fn seal_exchange(
        &self,
        account: &str,
        side: Side,
        with: &Exchange,
        salt: [u8; 16],
        content: &[u8],
    ) -> Result<Vec<u8>, VaultError> {
        let place = Self::exchange_place(account, side, with)?;
        self.newest().seal_for(&place, salt, content)
    }

    /// Opens what the other side sealed with [`Keyring::seal_exchange`] and the generation it
    /// names. Only the newest key counts: a device that was removed has the older ones.
    ///
    /// # Errors
    /// [`VaultError::OtherGeneration`] when it was not sealed with the newest key,
    /// [`VaultError::Unauthenticated`] when it was sealed with another key, by the other side's
    /// own side, or for other numbers, and [`VaultError::Invalid`] for a malformed account or
    /// number.
    pub fn open_exchange(
        &self,
        account: &str,
        generation: i64,
        side: Side,
        with: &Exchange,
        sealed: &[u8],
    ) -> Result<Vec<u8>, VaultError> {
        if generation != self.generation() {
            return Err(VaultError::OtherGeneration(generation));
        }
        let place = Self::exchange_place(account, side, with)?;
        self.newest().open_for(&place, sealed)
    }

    /// The keyring as text, to keep in owner-only storage on this device.
    #[must_use]
    pub fn stored(&self) -> Zeroizing<String> {
        let stored = Stored {
            floor: self.floor,
            keys: self
                .in_all()
                .map(|key| (key.generation(), key.text().to_string()))
                .collect(),
        };
        Zeroizing::new(serde_json::to_string(&stored).unwrap_or_default())
    }

    /// Reads what [`Keyring::stored`] wrote.
    ///
    /// # Errors
    /// [`VaultError::Invalid`] when it is not a keyring.
    pub fn from_stored(text: &str) -> Result<Self, VaultError> {
        let stored: Stored = serde_json::from_str(text).map_err(|_| VaultError::Invalid)?;
        let mut keys = BTreeMap::new();
        for (generation, text) in &stored.keys {
            let key = JakeKey::from_text(*generation, text.as_bytes())
                .map_err(|_| VaultError::Invalid)?;
            keys.insert(*generation, key);
        }
        let (_, newest) = keys.pop_last().ok_or(VaultError::Invalid)?;
        if !(1..=newest.generation()).contains(&stored.floor) {
            return Err(VaultError::Invalid);
        }
        Ok(Self {
            newest,
            older: keys,
            floor: stored.floor,
        })
    }

    fn in_all(&self) -> impl Iterator<Item = &JakeKey> {
        self.older.values().chain(std::iter::once(&self.newest))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACCOUNT: &str = "6f1c0d6e-1111-4222-8333-944455556666";

    fn first() -> JakeKey {
        JakeKey::first([7; 32], [8; 32])
    }

    /// Generations 1 to 3, as a device has them after two others were removed.
    fn ring() -> Keyring {
        let mut ring = Keyring::new(first());
        let second = first().next([5; 32]).unwrap();
        let third = second.next([4; 32]).unwrap();
        ring.add(second).unwrap();
        ring.add(third).unwrap();
        ring
    }

    fn write(key: &JakeKey, seen: Option<&Seen>, text: &[u8]) -> (Item, Seen) {
        key.write_item(ACCOUNT, "memory/tea", seen, 1, [1; 16], Some(text))
            .unwrap()
    }

    #[test]
    fn the_newest_generation_is_remembered_and_an_older_one_refused() {
        let ring = ring();
        assert_eq!((ring.generation(), ring.floor()), (3, 1));
        assert_eq!(ring.offered(3), Ok(Offered::Current));
        // The server says a generation began that this device has no key for: it waits for one.
        assert_eq!(ring.offered(4), Ok(Offered::Newer));
        // A server that sets the account back to before a device was removed.
        assert_eq!(ring.offered(2), Err(VaultError::Rollback));
        assert_eq!(ring.offered(0), Err(VaultError::Rollback));
        // Across a restart too.
        let again = Keyring::from_stored(&ring.stored()).unwrap();
        assert_eq!((again.generation(), again.floor()), (3, 1));
        assert_eq!(again.offered(2), Err(VaultError::Rollback));
        // New things are sealed with the newest key only.
        let (item, _) = ring
            .write_item(ACCOUNT, "a", None, 1, [1; 16], Some(b"x"))
            .unwrap();
        assert_eq!(item.generation, 3);
        assert!(!format!("{ring:?}").contains("05"));
    }

    #[test]
    fn older_generations_are_read_until_everything_was_sealed_again() {
        let mut ring = ring();
        let (old, _) = write(&first(), None, b"from before");
        assert!(matches!(
            ring.read_item(ACCOUNT, &old, None, 1),
            Ok(Read::New { .. })
        ));
        // A newer Noyce said, in the sealed list of devices, that generation 2 is the oldest left.
        ring.raise_floor(2);
        assert_eq!(
            ring.read_item(ACCOUNT, &old, None, 1),
            Err(VaultError::Rollback)
        );
        assert_eq!(ring.key(1).err(), Some(VaultError::Rollback));
        assert!(ring.key(2).is_ok() && ring.key(3).is_ok());
        // What it sealed itself and still has here it can open, also after a start.
        let after = Keyring::from_stored(&ring.stored()).unwrap();
        assert!(ring.held(1).is_some() && after.held(1).is_some());
        assert_eq!(
            ring.in_use().map(JakeKey::generation).collect::<Vec<_>>(),
            [2, 3]
        );
        // The floor never goes down again, and never above what this device can read.
        ring.raise_floor(1);
        assert_eq!(ring.floor(), 2);
        ring.raise_floor(9);
        assert_eq!(ring.floor(), 3);
        let again = Keyring::from_stored(&ring.stored()).unwrap();
        assert_eq!(again.floor(), 3);
        assert_eq!(
            again.read_item(ACCOUNT, &old, None, 1),
            Err(VaultError::Rollback)
        );
        // A generation this device has no key for is said to be that, not an attack.
        let fourth = ring.newest().next([3; 32]).unwrap();
        let (new, _) = write(&fourth, None, b"from later");
        assert_eq!(
            ring.read_item(ACCOUNT, &new, None, 1),
            Err(VaultError::OtherGeneration(4))
        );
    }

    #[test]
    fn a_new_device_reads_from_the_oldest_key_it_was_given() {
        // It was let in when generations 2 and 3 were in use.
        let second = first().next([5; 32]).unwrap();
        let third = second.next([4; 32]).unwrap();
        let mut ring = Keyring::new(second);
        ring.add(third).unwrap();
        assert_eq!((ring.generation(), ring.floor()), (3, 2));
        // The first key, offered later by whoever: nothing is read with it.
        ring.add(first()).unwrap();
        assert_eq!(ring.key(1).err(), Some(VaultError::Rollback));
        assert!(!ring.stored().contains(&"07".repeat(32)));
        // A generation may be missing in between: one that was announced without a key.
        let fifth = ring.newest().later(5, [3; 32]).unwrap();
        ring.add(fifth).unwrap();
        assert_eq!((ring.generation(), ring.floor()), (5, 2));
        assert_eq!(ring.key(4).err(), Some(VaultError::OtherGeneration(4)));
        assert_eq!(
            ring.in_use().map(JakeKey::generation).collect::<Vec<_>>(),
            [2, 3, 5]
        );
    }

    #[test]
    fn a_second_key_for_a_generation_is_refused() {
        let mut ring = ring();
        // The same one again, as after a lost answer.
        ring.add(first().next([5; 32]).unwrap()).unwrap();
        // Another device says it started generation 2 as well.
        let other = first().next([6; 32]).unwrap();
        assert_eq!(ring.add(other).err(), Some(VaultError::Rollback));
        assert_eq!(ring.generation(), 3);
    }

    #[test]
    fn what_is_kept_has_to_be_a_keyring() {
        let stored = ring().stored();
        assert!(stored.contains(&"05".repeat(32)));
        for bad in [
            "",
            "{}",
            r#"{"floor":1,"keys":{}}"#,
            r#"{"floor":0,"keys":{"1":"{\"secret\":\"00\",\"names\":\"00\"}"}}"#,
            &stored.replace("\"floor\":1", "\"floor\":4"),
            &stored.replace("\"floor\":1", "\"floor\":0"),
        ] {
            assert_eq!(
                Keyring::from_stored(bad).err(),
                Some(VaultError::Invalid),
                "{bad}"
            );
        }
    }

    fn exchange() -> Exchange {
        Exchange {
            computer: "0123456789abcdef0123456789abcdef".to_owned(),
            phone: "fedcba9876543210fedcba9876543210".to_owned(),
        }
    }

    fn bytes(hex: &str) -> Vec<u8> {
        crate::remote_crypto::decode_hex(hex).unwrap()
    }

    /// The browser's code seals and opens the same bytes in `web/test/jake-device.test.mjs`. The
    /// values were made by a third program from the written description.
    #[test]
    fn the_checked_in_exchange_is_what_is_sealed_today() {
        let file: serde_json::Value =
            serde_json::from_str(include_str!("../../../../fixtures/jake/join-v1.json")).unwrap();
        let ring = Keyring::new(first().next([5; 32]).unwrap());
        for (name, side, salt) in [
            ("ask", Side::Phone, [10; 16]),
            ("reply", Side::Computer, [11; 16]),
        ] {
            let word = |key: &str| file["exchange"][name][key].as_str().unwrap().to_owned();
            let (content, sealed) = (word("content"), bytes(&word("sealed")));
            assert_eq!(
                ring.seal_exchange(ACCOUNT, side, &exchange(), salt, content.as_bytes()),
                Ok(sealed.clone()),
                "{name}"
            );
            assert_eq!(
                ring.open_exchange(ACCOUNT, 2, side, &exchange(), &sealed),
                Ok(content.into_bytes())
            );
        }
    }

    /// The browser's code opens the same list and the same closing list in
    /// `web/test/jake-device.test.mjs`: the closing list says which devices the next key may come
    /// from.
    #[test]
    fn the_checked_in_list_is_what_is_sealed_today() {
        use crate::jake::roster::{self, Member, Roster};
        let read = |text: &str| serde_json::from_str::<serde_json::Value>(text).unwrap();
        let file = read(include_str!("../../../../fixtures/jake/join-v1.json"));
        let vault = read(include_str!("../../../../fixtures/jake/vault-v1.json"));
        let member = |at: usize, kind: &str, name: &str| Member {
            id: file["ids"][at].as_str().unwrap().to_owned(),
            kind: kind.to_owned(),
            name: name.to_owned(),
            key: vault["devices"][at]["public"].as_str().unwrap().to_owned(),
        };
        let list = Roster {
            devices: vec![member(0, "computer", "Desk"), member(1, "phone", "Phone")],
            floor: 2,
            recovery: Vec::new(),
            ..Roster::default()
        };
        let written = list.written();
        assert_eq!(Roster::read(&written), Ok(list));
        let key = first().next([5; 32]).unwrap();
        // The list and the closing list are two items: neither passes for the other.
        for (of, name, salt) in [
            ("list", roster::NAME, [12; 16]),
            ("closed", roster::CLOSED, [13; 16]),
        ] {
            let word = |key: &str| file[of][key].as_str().unwrap().to_owned();
            assert_eq!(String::from_utf8(written.clone()).unwrap(), word("content"));
            let (item, _) = key
                .write_item(
                    ACCOUNT,
                    name,
                    None,
                    roster::FORMAT,
                    salt,
                    Some(written.as_slice()),
                )
                .unwrap();
            assert_eq!((item.name, item.version), (word("name"), 1), "{of}");
            assert_eq!(
                crate::remote_crypto::encode_hex(&item.sealed),
                word("sealed"),
                "{of}"
            );
        }
        assert_ne!(file["list"]["name"], file["closed"]["name"]);
        assert_ne!(file["list"]["sealed"], file["closed"]["sealed"]);
    }

    #[test]
    fn an_exchange_opens_only_with_the_newest_key_for_its_side_and_its_numbers() {
        let ring = ring();
        let with = exchange();
        let asked = ring
            .seal_exchange(ACCOUNT, Side::Phone, &with, [1; 16], b"approve")
            .unwrap();
        let open = |ring: &Keyring, generation, side, with: &Exchange| {
            ring.open_exchange(ACCOUNT, generation, side, with, &asked)
        };
        assert_eq!(open(&ring, 3, Side::Phone, &with), Ok(b"approve".to_vec()));
        // What is sealed says nothing of what was asked.
        assert!(!asked.windows(7).any(|it| it == b"approve"));
        // A question is no answer: what a phone sent cannot be sent back to it as the reply.
        let refused = Err(VaultError::Unauthenticated);
        assert_eq!(open(&ring, 3, Side::Computer, &with), refused);
        // Another exchange: either number changed.
        for (computer, phone) in [("1", "0"), ("0", "1")] {
            let other = Exchange {
                computer: with.computer.replacen('0', computer, 1),
                phone: with.phone.replacen('0', phone, 1),
            };
            assert_eq!(open(&ring, 3, Side::Phone, &other), refused);
        }
        // Another account, and one changed byte.
        let other = "7f1c0d6e-1111-4222-8333-944455556666";
        assert_eq!(
            ring.open_exchange(other, 3, Side::Phone, &with, &asked),
            refused
        );
        let mut changed = asked.clone();
        *changed.last_mut().unwrap() ^= 1;
        assert_eq!(
            ring.open_exchange(ACCOUNT, 3, Side::Phone, &with, &changed),
            refused
        );
        // A device that was removed has the keys up to generation 2: what it seals is not taken,
        // whichever generation it says, and it opens nothing sealed with the newest key.
        let mut removed = Keyring::new(first());
        removed.add(first().next([5; 32]).unwrap()).unwrap();
        let theirs = removed
            .seal_exchange(ACCOUNT, Side::Phone, &with, [1; 16], b"approve")
            .unwrap();
        let taken =
            |generation| ring.open_exchange(ACCOUNT, generation, Side::Phone, &with, &theirs);
        assert_eq!(taken(2), Err(VaultError::OtherGeneration(2)));
        assert_eq!(taken(3), refused);
        assert_eq!(open(&removed, 2, Side::Phone, &with), refused);
        assert_eq!(
            open(&removed, 3, Side::Phone, &with),
            Err(VaultError::OtherGeneration(3))
        );
        // Numbers of another shape could run into each other: none is taken.
        for bad in [
            "",
            "0123",
            "0123456789ABCDEF0123456789abcdef",
            "0123456789abcdef0123456789abcde|",
        ] {
            let odd = Exchange {
                computer: bad.to_owned(),
                ..with.clone()
            };
            assert_eq!(
                open(&ring, 3, Side::Phone, &odd),
                Err(VaultError::Invalid),
                "{bad}"
            );
            let odd = Exchange {
                phone: bad.to_owned(),
                ..with.clone()
            };
            assert_eq!(
                ring.seal_exchange(ACCOUNT, Side::Phone, &odd, [1; 16], b"x"),
                Err(VaultError::Invalid)
            );
        }
    }
}

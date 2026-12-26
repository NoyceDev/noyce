//! The list of devices that may read Jake, with their keys, and what each device remembers of the
//! others. The list is sealed with Jake's key like an item, so the server cannot add a device,
//! swap a key or bring back one that was removed.
//!
//! Who can do what, in plain words.
//!
//! - **A device that is approved** has Jake's key and can do what an approved device can until it
//!   is removed: read everything, let other devices in, write the list, remove others and start
//!   the next key itself. So a stolen device that is still approved can plant a device of its own
//!   before the person removes it. That is why a removal asks the person about every device that
//!   stays, shows each as this device first saw it, and seals the next key only for the ones the
//!   person confirmed.
//! - **A device that was removed** keeps the keys it had and its sign-in. It cannot read what is
//!   written after its removal, and it cannot give anybody a key: the next key is taken only from
//!   a device on the closing list of the key before ([`CLOSED`]), which the removal wrote once and
//!   which the account keeps for good. It cannot write anything of Jake's either, because the
//!   account asks for a proof made with the current key
//!   ([`super::vault::JakeKey::proof`]).
//! - **After a lost device** a device with Jake's key is not enough: the lost one has it too. From
//!   then on a computer takes a next key, a yes ([`super::lost`]) and its own removal only from a
//!   device it knew before that, or that the person let in or confirmed there
//!   ([`Memory::trust`]), for as long as every list names that device. Who sealed a key and who
//!   said a yes is proven from device to device; what a list says is not, because every device
//!   with the key can write one.
//! - **A device that removes itself** made the next key, so it could keep it. Remove a device you
//!   do not trust from another one.
//! - **Somebody who is only signed in** (a stolen password) reads nothing and changes nothing of
//!   Jake's. They can list waiting devices until the account's 32 rows are full, which keeps new
//!   devices out for a quarter of an hour at a time, and they can start over: that removes Jake
//!   from the account, and nothing from the computers.
//! - **A dishonest server together with a removed device** is the limit that stays. The server
//!   can hold back the closing list and the proof check is its own, and the removed device still
//!   has the old key: together they can hand a device that was away a "next" key of the removed
//!   device's making. Nothing one device seals with a key the removed device has can end this. It
//!   ends only with a chain of who let whom in, signed with the devices' own keys, which this step
//!   does not have.
//! - **The names key never changes**, so a removed device still knows which item is which and
//!   sees when each one changes. What is in them stays sealed.
//! - **Phones and browsers run the page the site serves**, so whoever controls that site could
//!   read Jake's key there. A computer runs the installed program, and this does not hold for it.
//!
//! A device's id is made from its key ([`super::vault::device_id`]), so no other key can ever
//! stand under an id. Names are not protected that way: an approved device could give two entries
//! each other's names. So every device keeps the name and kind it first saw under each id
//! ([`Memory`]), shows those, and a removal acts on an id and never on a name.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::recovery::RecoveryCopy;
use super::vault::{Device, TrustedDevice, VaultError, device_id};
use crate::credential_sync::parse_key;

/// What the list is called as an item. Never used for anything else.
pub const NAME: &str = "devices";
/// What the closing list of a key generation is called as an item: who stayed when that key
/// ended. It has one version, written with the removal that started the next key.
pub const CLOSED: &str = "devices-closed";
/// How the list is written today.
pub const FORMAT: u32 = 1;
/// Most devices of one account, as in the database.
pub const MOST: usize = 32;

/// One approved device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    /// Its id in the account, made from its key.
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
    /// as the device that made the code wrote them. With this the others notice another copy.
    #[serde(default)]
    pub recovery: Vec<RecoveryCopy>,
    /// The person said that they saved the recovery code these copies belong to. A new code
    /// starts as not saved on every device, whichever one showed it.
    #[serde(default)]
    pub saved: bool,
    /// Only in a closing list: for each device that was taken off, the mark of the device that did
    /// it ([`Roster::take_off`]). Every device with the key can write a list without another one;
    /// this says who did.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub gone: BTreeMap<String, String>,
}

fn taken_off(generation: i64) -> String {
    format!("taken-off|{generation}")
}

impl Roster {
    /// Writes into the closing list of the key `generation` that `by` took `device` off.
    ///
    /// # Errors
    /// [`VaultError::Invalid`] for a device whose key is none.
    pub fn take_off(
        &mut self,
        device: &Member,
        by: &Device,
        generation: i64,
    ) -> Result<(), VaultError> {
        let mark = by.mark(&device.trusted()?, &taken_off(generation))?;
        self.gone.insert(device.id.clone(), mark);
        Ok(())
    }

    /// Whether one of `sure` took this device off, as the closing list of `generation` says.
    #[must_use]
    pub fn took_off(&self, me: &Device, sure: &[TrustedDevice], generation: i64) -> bool {
        let mark = self.gone.get(me.as_trusted().id());
        mark.is_some_and(|mark| {
            sure.iter()
                .any(|by| me.marked(by, &taken_off(generation), mark))
        })
    }

    /// The list as it is sealed.
    #[must_use]
    pub fn written(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }

    /// Reads a list that was opened with Jake's key.
    ///
    /// # Errors
    /// [`VaultError::Invalid`] when it is no list, has a device twice, too many of them, or a key
    /// or id that is none or do not belong together.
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

    /// Whether a list that [`Roster::read`] refused names a device under an id that does not
    /// belong to its key. Only a device with Jake's key can have written that, so it is said in
    /// its own words.
    #[must_use]
    pub fn other_key(content: &[u8]) -> bool {
        serde_json::from_slice::<Self>(content).is_ok_and(|list| {
            list.devices
                .iter()
                .any(|it| parse_key(&it.key).is_ok_and(|key| device_id(key) != it.id))
        })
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

    /// The list with one more device.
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
    /// [`VaultError::Invalid`] for a key or id that is none, or an id that was not made from the
    /// key.
    pub fn trusted(&self) -> Result<TrustedDevice, VaultError> {
        let named = (1..=80).contains(&self.name.chars().count())
            && !self.name.chars().any(char::is_control)
            && matches!(self.kind.as_str(), "computer" | "phone" | "browser");
        if !named {
            return Err(VaultError::Invalid);
        }
        let key = parse_key(&self.key).map_err(|_| VaultError::Invalid)?;
        if device_id(key) != self.id {
            return Err(VaultError::Invalid);
        }
        TrustedDevice::approved(&self.id, key)
    }
}

/// Another name or kind that the account's list gave a device this one knows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Renamed {
    /// What the list calls it.
    pub name: String,
    /// The kind the list gives it.
    pub kind: String,
    /// When this device first saw that, in seconds since 1970.
    pub since: i64,
}

/// What a device knows of one device, from the first time it saw it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Known {
    /// Its X25519 public key, lowercase hex.
    pub key: String,
    /// `computer`, `phone` or `browser`, as first seen.
    pub kind: String,
    /// Its name, as first seen.
    pub name: String,
    /// When it was first seen, in seconds since 1970: by this device, or by the one that let
    /// this device in and handed its memory over.
    pub first_seen: i64,
    /// What the list calls it now, when that is something else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub renamed: Option<Renamed>,
    /// After a lost device: whether a key or a yes of this one counts here without a question.
    /// Nothing the account says sets it. See [`Memory::trust`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sure: bool,
}

/// One device the person is asked about before a removal, as this device knows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Staying {
    /// Its id.
    pub id: String,
    /// Its key. The next key is sealed for exactly this one.
    pub key: String,
    /// Its kind, as this device first saw it.
    pub kind: String,
    /// Its name, as this device first saw it.
    pub name: String,
    /// When this device first saw it.
    pub first_seen: Option<i64>,
    /// The device that goes could have added it: this device does not know it from before that
    /// one, or cannot tell.
    pub since: bool,
    /// What the account's list calls it now, when that is something else.
    pub renamed: Option<Renamed>,
}

/// The devices a device has seen, by id. It is kept on the device itself and never read from the
/// list: an approved device can write any name into the list, and nothing into this.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Memory(BTreeMap<String, Known>);

impl Memory {
    /// What is remembered of the device with this id.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&Known> {
        self.0.get(id)
    }

    /// Whether nothing is remembered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Remembers one device, if it is not known yet.
    pub fn meet(&mut self, device: &Member, now: i64) {
        self.0.entry(device.id.clone()).or_insert_with(|| Known {
            key: device.key.clone(),
            kind: device.kind.clone(),
            name: device.name.clone(),
            first_seen: now,
            renamed: None,
            sure: false,
        });
    }

    /// From now on a key or a yes of this device counts here: it was among Jake's before a device
    /// was lost, or the person said so. Nothing for a device that is not known.
    pub fn trust(&mut self, id: &str) {
        if let Some(known) = self.0.get_mut(id) {
            known.sure = true;
        }
    }

    /// The opposite, for one device, or for every one when it is not known which was lost.
    pub fn doubt(&mut self, id: Option<&str>) {
        for (it, known) in &mut self.0 {
            known.sure &= id.is_some_and(|id| id != it);
        }
    }

    /// Every device that is not on `list` was taken off, so none of them counts here any more: not
    /// when somebody writes it onto a later list either.
    pub fn only(&mut self, list: &Roster) {
        for (id, known) in &mut self.0 {
            known.sure &= list.member(id).is_some();
        }
    }

    /// Whether a key or a yes of this device counts here after a lost device.
    #[must_use]
    pub fn trusts(&self, id: &str) -> bool {
        self.0.get(id).is_some_and(|it| it.sure)
    }

    /// Takes a list this device opened. Devices it sees for the first time are remembered as the
    /// list names them. For the others the list is answered with the name and kind this device
    /// knows, and `true` when the list called one of them something else. Who is not on it does
    /// not count here any more ([`Memory::only`]).
    pub fn take(&mut self, list: &Roster, now: i64) -> (Roster, bool) {
        self.only(list);
        let mut mine = list.clone();
        let mut differs = false;
        for device in &mut mine.devices {
            let Some(known) = self.0.get_mut(&device.id) else {
                self.meet(device, now);
                continue;
            };
            if known.name == device.name && known.kind == device.kind {
                known.renamed = None;
                continue;
            }
            differs = true;
            let noted = known
                .renamed
                .as_ref()
                .is_some_and(|it| it.name == device.name && it.kind == device.kind);
            if !noted {
                known.renamed = Some(Renamed {
                    name: device.name.clone(),
                    kind: device.kind.clone(),
                    since: now,
                });
            }
            device.name.clone_from(&known.name);
            device.kind.clone_from(&known.kind);
        }
        (mine, differs)
    }

    /// What a device hands the one it lets in: what it knows of the devices on `list`. It travels
    /// sealed from device to device ([`super::vault::Device::seal_note`]), not in the list. What
    /// the list calls a device now is left out: the new device reads the list itself.
    #[must_use]
    pub fn handed(&self, list: &Roster) -> Vec<u8> {
        let known: BTreeMap<&String, Known> = list
            .devices
            .iter()
            .filter_map(|it| self.0.get_key_value(&it.id))
            .map(|(id, known)| {
                let known = Known {
                    renamed: None,
                    ..known.clone()
                };
                (id, known)
            })
            .collect();
        serde_json::to_vec(&known).unwrap_or_default()
    }

    /// Takes what the device that let this one in knows. What this device knows itself stays.
    ///
    /// # Errors
    /// [`VaultError::Invalid`] when it is not what [`Memory::handed`] writes.
    pub fn inherit(&mut self, content: &[u8]) -> Result<(), VaultError> {
        let handed: BTreeMap<String, Known> =
            serde_json::from_slice(content).map_err(|_| VaultError::Invalid)?;
        if handed.len() > MOST {
            return Err(VaultError::Invalid);
        }
        for (id, known) in &handed {
            let device = Member {
                id: id.clone(),
                kind: known.kind.clone(),
                name: known.name.clone(),
                key: known.key.clone(),
            };
            device.trusted()?;
        }
        for (id, known) in handed {
            let sure = known.sure;
            self.0.entry(id).or_insert(known).sure |= sure;
        }
        Ok(())
    }

    /// The devices that stay when `removed` goes, for the person to confirm, as this device knows
    /// them. First the ones the removed device could have added: those this device does not know
    /// from before it. Seen at the same moment counts as that, because a device that came late
    /// saw all of them at once, and so does every device when this one cannot tell. The newest
    /// come first. `me` is this device, which is never in doubt.
    #[must_use]
    pub fn staying(&self, list: &Roster, removed: &str, me: &str) -> Vec<Staying> {
        let from = self.0.get(removed).map(|it| it.first_seen);
        let mut all: Vec<Staying> = list
            .devices
            .iter()
            .filter(|it| it.id != removed)
            .map(|it| {
                let known = self.0.get(&it.id);
                let first_seen = known.map(|known| known.first_seen);
                let before = matches!((from, first_seen), (Some(from), Some(seen)) if seen < from);
                Staying {
                    id: it.id.clone(),
                    key: it.key.clone(),
                    kind: known.map_or(&it.kind, |known| &known.kind).clone(),
                    name: known.map_or(&it.name, |known| &known.name).clone(),
                    first_seen,
                    since: it.id != me && !before,
                    renamed: known.and_then(|known| known.renamed.clone()),
                }
            })
            .collect();
        all.sort_by(|a, b| (b.since, b.first_seen, &a.id).cmp(&(a.since, a.first_seen, &b.id)));
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::credential_sync::public_key_hex;

    fn member(kind: &str, private: u8) -> Member {
        let key = public_key_hex([private; 32]);
        Member {
            id: device_id(parse_key(&key).unwrap()),
            kind: kind.into(),
            name: format!("{kind} {private}"),
            key,
        }
    }

    fn laptop() -> Member {
        member("computer", 1)
    }

    fn phone() -> Member {
        member("phone", 2)
    }

    fn roster() -> Roster {
        Roster {
            devices: vec![laptop()],
            floor: 1,
            recovery: vec![RecoveryCopy::of(1, b"sealed")],
            saved: false,
            gone: BTreeMap::new(),
        }
    }

    #[test]
    fn the_list_is_read_as_it_was_written() {
        let both = roster().with(phone()).unwrap();
        let read = Roster::read(&both.written()).unwrap();
        assert_eq!(read, both);
        assert_eq!(read.trusted().unwrap().len(), 2);
        assert_eq!(
            read.member(&phone().id).map(|it| it.kind.as_str()),
            Some("phone")
        );
        assert!(read.member("cccccccccccccccccccccccccccccccc").is_none());
        assert_eq!(both.without(&phone().id), roster());
        // A list from before recovery copies and the saved mark were written in it.
        let old = br#"{"devices":[],"floor":2}"#;
        let read = Roster::read(old).unwrap();
        assert!(read.recovery.is_empty() && !read.saved);
    }

    #[test]
    fn a_list_that_makes_no_sense_is_refused() {
        let bad = |change: &dyn Fn(&mut Roster)| {
            let mut roster = roster().with(phone()).unwrap();
            change(&mut roster);
            assert_eq!(
                Roster::read(&roster.written()).err(),
                Some(VaultError::Invalid)
            );
        };
        bad(&|it| it.devices[1].id = laptop().id);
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
            full = full.with(member("computer", at)).unwrap();
        }
        assert_eq!(full.devices.len(), MOST);
        assert!(Roster::read(&full.written()).is_ok());
        assert_eq!(
            full.with(member("phone", 99)).err(),
            Some(VaultError::TooLarge)
        );
        // A device that is in it already still fits.
        assert!(full.with(laptop()).is_ok());
    }

    #[test]
    fn no_other_key_stands_under_a_device_s_id() {
        // The id is made from the key, the same way for everybody.
        assert_eq!(laptop().id.len(), 32);
        assert_ne!(laptop().id, phone().id);
        assert_eq!(laptop().id, member("phone", 1).id);
        // An approved device writes the phone's key under the laptop's id.
        let mut swapped = roster();
        swapped.devices[0].key = phone().key;
        let written = swapped.written();
        assert_eq!(Roster::read(&written).err(), Some(VaultError::Invalid));
        assert!(Roster::other_key(&written));
        assert!(roster().with(swapped.devices[0].clone()).is_err());
        // Other mistakes are not called that.
        let mut unnamed = roster();
        unnamed.devices[0].name = String::new();
        assert!(!Roster::other_key(&unnamed.written()));
        assert!(!Roster::other_key(b"{}"));
    }

    #[test]
    fn a_device_keeps_the_names_it_saw_first() {
        let mut memory = Memory::default();
        let list = roster().with(phone()).unwrap();
        let (mine, differs) = memory.take(&list, 100);
        assert_eq!((mine, differs), (list.clone(), false));
        assert_eq!(memory.get(&phone().id).unwrap().first_seen, 100);
        // An approved device gives the two entries each other's names.
        let mut swapped = list.clone();
        swapped.devices[0].name = phone().name;
        swapped.devices[1].name = laptop().name;
        swapped.devices[1].kind = "computer".into();
        let (mine, differs) = memory.take(&swapped, 200);
        assert!(differs);
        assert_eq!(mine, list, "the names this device knows");
        let noted = memory.get(&phone().id).unwrap().renamed.clone().unwrap();
        assert_eq!(
            (noted.name.as_str(), noted.kind.as_str(), noted.since),
            ("computer 1", "computer", 200)
        );
        // Seen again, it is the same note from the same day.
        memory.take(&swapped, 300);
        assert_eq!(
            memory
                .get(&phone().id)
                .unwrap()
                .renamed
                .as_ref()
                .unwrap()
                .since,
            200
        );
        // The list as it was takes the note away, and first seen stays.
        assert!(!memory.take(&list, 400).1);
        let known = memory.get(&phone().id).unwrap();
        assert_eq!((known.renamed.as_ref(), known.first_seen), (None, 100));
    }

    #[test]
    fn what_a_device_knows_is_handed_to_the_one_it_lets_in() {
        let mut old = Memory::default();
        old.take(&roster(), 100);
        let list = roster().with(phone()).unwrap();
        old.take(&list, 200);
        let other = member("computer", 7);
        old.meet(&other, 300);
        // Only the devices of the list travel.
        let handed = old.handed(&list);
        let mut new = Memory::default();
        new.meet(&phone(), 999);
        new.inherit(&handed).unwrap();
        assert_eq!(new.get(&laptop().id).unwrap().first_seen, 100);
        assert_eq!(
            new.get(&phone().id).unwrap().first_seen,
            999,
            "what it knows itself stays"
        );
        assert!(new.get(&other.id).is_none());
        // What is no memory, or names a key under another id, is not taken.
        assert_eq!(new.inherit(b"[]").err(), Some(VaultError::Invalid));
        let forged = format!(
            r#"{{"{}":{{"key":"{}","kind":"phone","name":"x","first_seen":1}}}}"#,
            other.id,
            phone().key
        );
        assert_eq!(
            new.inherit(forged.as_bytes()).err(),
            Some(VaultError::Invalid)
        );
        assert!(new.get(&other.id).is_none());
    }

    #[test]
    fn what_a_device_is_sure_of_comes_from_it_or_the_one_that_let_it_in_and_from_no_list() {
        let mut memory = Memory::default();
        let list = roster().with(phone()).unwrap();
        memory.take(&list, 100);
        assert!(!memory.trusts(&laptop().id) && !memory.trusts(&phone().id));
        memory.trust(&laptop().id);
        memory.trust("somebody else");
        assert!(memory.trusts(&laptop().id) && !memory.trusts("somebody else"));
        // A list that says it does nothing.
        let mut said = serde_json::to_value(&list).unwrap();
        said["devices"][1]["sure"] = true.into();
        let said = Roster::read(said.to_string().as_bytes()).unwrap();
        memory.take(&said, 200);
        assert!(!memory.trusts(&phone().id));
        // Handed from device to device it counts, also for one that was known before.
        let mut new = Memory::default();
        new.meet(&laptop(), 1);
        new.inherit(&memory.handed(&list)).unwrap();
        assert!(new.trusts(&laptop().id) && !new.trusts(&phone().id));
        assert_eq!(new.get(&laptop().id).unwrap().first_seen, 1);
        // Taken off, it does not count any more, and a list that has it again changes nothing.
        new.trust(&phone().id);
        new.take(&roster(), 300);
        new.take(&list, 400);
        assert!(new.trusts(&laptop().id) && !new.trusts(&phone().id));
        // One was lost, and then one nobody can name.
        new.trust(&phone().id);
        new.doubt(Some(&laptop().id));
        assert!(!new.trusts(&laptop().id) && new.trusts(&phone().id));
        new.doubt(None);
        assert!(!new.trusts(&phone().id));
        // Written as it was before: the word is there only when it says something.
        assert!(!serde_json::to_string(&new).unwrap().contains("sure"));
    }

    #[test]
    fn a_device_knows_who_took_it_off() {
        let device = |private: u8| {
            let id = member("computer", private).id;
            Device::new("6f1c0d6e-1111-4222-8333-944455556666", &id, [private; 32]).unwrap()
        };
        let (desk, lost, me) = (device(1), device(2), device(3));
        let mine = member("computer", 3);
        let sure = [desk.as_trusted()];
        let mut list = roster();
        list.take_off(&mine, &desk, 4).unwrap();
        let list = Roster::read(&list.written()).unwrap();
        assert!(list.took_off(&me, &sure, 4));
        // Not under another key, not to another device, and not by one this device is not sure of.
        assert!(!list.took_off(&me, &sure, 5));
        assert!(!list.took_off(&lost, &sure, 4));
        assert!(!list.took_off(&me, &[], 4));
        let mut forged = roster();
        forged.take_off(&mine, &lost, 4).unwrap();
        assert!(!forged.took_off(&me, &sure, 4));
        assert!(
            !roster().took_off(&me, &sure, 4),
            "a list that does not say"
        );
    }

    #[test]
    fn a_removal_asks_about_the_devices_the_removed_one_could_have_added_first() {
        let (old, lost, late, plant) = (
            member("computer", 1),
            member("phone", 2),
            member("computer", 3),
            member("browser", 4),
        );
        let mut memory = Memory::default();
        let mut list = Roster {
            devices: vec![old.clone()],
            floor: 1,
            ..Roster::default()
        };
        memory.take(&list, 100);
        list = list.with(lost.clone()).unwrap();
        memory.take(&list, 200);
        // Two more appear in one list, at the moment the lost one could still write it.
        list = list
            .with(late.clone())
            .unwrap()
            .with(plant.clone())
            .unwrap();
        memory.take(&list, 300);
        let asked = memory.staying(&list, &lost.id, &old.id);
        let shown: Vec<(&str, bool)> = asked.iter().map(|it| (it.id.as_str(), it.since)).collect();
        let mut marked = [late.id.as_str(), plant.id.as_str()];
        marked.sort_unstable();
        assert_eq!(
            shown,
            [
                (marked[0], true),
                (marked[1], true),
                (old.id.as_str(), false)
            ]
        );
        // A device that came late saw all of them at once: it marks every other one.
        let mut young = Memory::default();
        young.take(&list, 500);
        let asked = young.staying(&list, &lost.id, &late.id);
        assert!(
            asked
                .iter()
                .all(|it| it.since == (it.id != late.id) && it.first_seen == Some(500))
        );
        // One that does not know the removed device cannot tell, and says so by marking all.
        let asked = Memory::default().staying(&list, &lost.id, &old.id);
        assert!(asked.iter().all(|it| it.since == (it.id != old.id)));
        assert!(asked.iter().all(|it| it.first_seen.is_none()));
    }
}

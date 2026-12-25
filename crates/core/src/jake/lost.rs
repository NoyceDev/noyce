//! I lost a device. From then on a computer lets a device in over Remote only after a yes: at that
//! computer, where the person compares [`device_code`] with what the device shows, or from one of
//! Jake's devices, which writes a [`Vouch`] next to the request.
//!
//! The account stores requests and vouches and can make neither count: a vouch is made for one
//! request, one device key, one computer and one lost-device step. Jake's key does not make it.
//! The lost device has that key, and it can make the next one itself. A vouch is a mark from
//! device to device ([`Device::mark`]), so the computer knows which one said yes, and it takes it
//! only from a device it is sure of ([`super::roster::Memory::trust`]).
//!
//! Phones and browsers make the same values (`web/lib/lost-device.mjs`);
//! `fixtures/jake/vouch-v1.json` has examples. Pure.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use super::recovery::letters;
use super::vault::{Device, TrustedDevice, VaultError, account_id, random_id};
use crate::remote_crypto::RemoteKeyPair;

/// How long a computer goes on with the devices it let in when it cannot ask the account whether
/// one of them was lost since. `step` is how many times a device was reported lost: before the
/// first time an outage of the account must not take Remote away, so it is as long as a sign-in
/// lasts without being renewed.
#[must_use]
pub const fn unchecked_limit_seconds(step: i64) -> i64 {
    if step > 0 { 15 * 60 } else { 60 * 60 }
}

/// A device that asks a computer to let it in, after the lost-device step number `step`.
#[derive(Debug, Clone, Copy)]
pub struct Asking<'a> {
    /// The account's id.
    pub account: &'a str,
    /// How many times a device was reported lost.
    pub step: i64,
    /// The computer, as the account lists it.
    pub computer: &'a str,
    /// The request in the account's list.
    pub request: &'a str,
    /// The public key the device asks with, hex.
    pub key: &'a str,
}

/// The yes of one of Jake's devices.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Vouch {
    /// The device that said it, by its id among Jake's.
    pub by: String,
    /// Its mark for each of Jake's computers, by their ids among Jake's: which of them is the one
    /// that decides, only that one knows.
    pub marks: BTreeMap<String, String>,
}

impl Asking<'_> {
    fn place(&self) -> Result<String, VaultError> {
        RemoteKeyPair::parse_public_hex(self.key).map_err(|_| VaultError::Invalid)?;
        if self.step < 1 {
            return Err(VaultError::Invalid);
        }
        Ok(format!(
            "noyce-remote-vouch-v1|{}|{}|{}|{}|{}",
            account_id(self.account)?,
            self.step,
            random_id(self.computer)?,
            random_id(self.request)?,
            self.key
        ))
    }

    /// Says yes to this device, as `me`, to `computers`.
    ///
    /// # Errors
    /// [`VaultError::Invalid`] for a malformed account, id, step or key.
    pub fn vouch(&self, me: &Device, computers: &[TrustedDevice]) -> Result<Vouch, VaultError> {
        let place = self.place()?;
        let marks = computers
            .iter()
            .map(|it| Ok((it.id().to_owned(), me.mark(it, &place)?)))
            .collect::<Result<_, VaultError>>()?;
        Ok(Vouch {
            by: me.as_trusted().id().to_owned(),
            marks,
        })
    }

    /// Whether one of `sure` said yes to exactly this device, to this computer (`me`).
    #[must_use]
    pub fn vouched(&self, me: &Device, sure: &[TrustedDevice], vouch: &Vouch) -> bool {
        let by = sure.iter().find(|it| it.id() == vouch.by);
        let mark = vouch.marks.get(me.as_trusted().id());
        match (by, mark, self.place()) {
            (Some(by), Some(mark), Ok(place)) => me.marked(by, &place, mark),
            _ => false,
        }
    }
}

/// Ten characters made from the key a device asks with. The device and the computer show the same
/// ones, so the person lets in the device in their hand and not another one with its name.
#[must_use]
pub fn device_code(public_key: &str) -> String {
    let hash = Sha256::digest(format!("noyce-remote-code-v1|{public_key}"));
    let all = letters(&hash[..10]);
    format!("{}-{}", &all[..5], &all[5..])
}

/// Whether the person typed that code, in capitals or not, with or without the dash.
#[must_use]
pub fn is_code_of(typed: &str, public_key: &str) -> bool {
    let plain = |text: &str| -> String {
        text.chars()
            .filter(|it| it.is_alphanumeric())
            .map(|it| match it.to_ascii_uppercase() {
                'O' => '0',
                'I' | 'L' => '1',
                it => it,
            })
            .collect()
    };
    plain(typed) == plain(&device_code(public_key))
}

/// What a sign-in's user agent says about its device: "Chrome on Windows". Browsers name
/// themselves after each other, so the more particular name is looked for first.
#[must_use]
pub fn agent_words(agent: Option<&str>) -> String {
    let agent = agent.unwrap_or_default();
    let browsers = [
        ("Edg", "Edge"),
        ("OPR/", "Opera"),
        ("Firefox/", "Firefox"),
        ("FxiOS/", "Firefox"),
        ("CriOS/", "Chrome"),
        ("Chrome/", "Chrome"),
        ("Safari/", "Safari"),
    ];
    let systems = [
        ("Windows", "Windows"),
        ("Android", "Android"),
        ("iPhone", "an iPhone"),
        ("iPad", "an iPad"),
        ("CrOS", "a Chromebook"),
        ("Mac OS X", "a Mac"),
        ("Linux", "Linux"),
    ];
    let named = |names: &[(&str, &'static str)]| {
        let found = names.iter().find(|(mark, _)| agent.contains(mark));
        found.map(|(_, name)| *name)
    };
    match (named(&browsers), named(&systems)) {
        (Some(browser), Some(system)) => format!("{browser} on {system}"),
        (Some(browser), None) => browser.to_owned(),
        (None, Some(system)) => format!("an app on {system}"),
        // The desktop app and the command line sign in without a browser's name.
        (None, None) => "the Noyce app on a computer".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jake::vault::device_id;
    use crate::remote_crypto::encode_hex;
    use serde_json::{Value, json};

    const ACCOUNT: &str = "6f1c0d6e-1111-4222-8333-944455556666";
    const DESK: &str = "0123456789abcdef0123456789abcdef";
    const REQUEST: &str = "fedcba9876543210fedcba9876543210";

    fn public(private: u8) -> String {
        RemoteKeyPair::from_private([private; 32]).public_key_hex()
    }

    fn asking(key: &str) -> Asking<'_> {
        Asking {
            account: ACCOUNT,
            step: 3,
            computer: DESK,
            request: REQUEST,
            key,
        }
    }

    #[test]
    fn an_outage_closes_remote_after_an_hour_and_sooner_once_a_device_was_lost() {
        assert_eq!(unchecked_limit_seconds(0), 3600);
        assert_eq!(unchecked_limit_seconds(1), 900);
        assert_eq!(unchecked_limit_seconds(7), 900);
    }

    /// One of Jake's devices.
    fn jakes(private: u8) -> Device {
        let key = RemoteKeyPair::from_private([private; 32]).public_key();
        Device::new(ACCOUNT, &device_id(key), [private; 32]).unwrap()
    }

    #[test]
    fn a_vouch_counts_for_one_device_at_one_computer_after_one_step() {
        let (phone, desk, my_phone) = (public(1), jakes(21), jakes(22));
        let (to, sure) = ([desk.as_trusted()], [my_phone.as_trusted()]);
        let ask = asking(&phone);
        let yes = ask.vouch(&my_phone, &to).unwrap();
        assert!(ask.vouched(&desk, &sure, &yes));
        // For nothing else that differs in one value.
        let (thief, other) = (public(2), DESK.replace('0', "1"));
        for not in [
            Asking { key: &thief, ..ask },
            Asking { step: 4, ..ask },
            Asking {
                computer: &other,
                ..ask
            },
            Asking {
                request: &other,
                ..ask
            },
            Asking {
                account: "6f1c0d6e-1111-4222-8333-944455556667",
                ..ask
            },
        ] {
            assert!(!not.vouched(&desk, &sure, &yes), "{not:?}");
        }
        // Another computer reads its own mark and no other one.
        let tower = jakes(23);
        assert!(!ask.vouched(&tower, &sure, &yes));
        let moved = Vouch {
            marks: BTreeMap::from([(
                tower.as_trusted().id().to_owned(),
                yes.marks[desk.as_trusted().id()].clone(),
            )]),
            ..yes.clone()
        };
        assert!(!ask.vouched(&tower, &sure, &moved));
    }

    #[test]
    fn the_lost_device_cannot_say_yes_in_another_one_s_name() {
        let (thief, desk) = (public(2), jakes(21));
        let (my_phone, lost, planted) = (jakes(22), jakes(31), jakes(32));
        let sure = [my_phone.as_trusted()];
        let to = [desk.as_trusted(), my_phone.as_trusted()];
        let ask = asking(&thief);
        // It has every key of Jake's there is, and that is not asked about.
        for by in [&lost, &planted] {
            let its = ask.vouch(by, &to).unwrap();
            assert!(!ask.vouched(&desk, &sure, &its));
            let dressed = Vouch {
                by: my_phone.as_trusted().id().to_owned(),
                ..its
            };
            assert!(!ask.vouched(&desk, &sure, &dressed));
        }
        // Nor can it send the computer's own yes, or one for the phone, back to it.
        for by in [&desk, &my_phone] {
            let mut turned = ask.vouch(by, &to).unwrap();
            turned.by = my_phone.as_trusted().id().to_owned();
            turned.marks = to
                .iter()
                .map(|it| {
                    let mark = turned.marks[my_phone.as_trusted().id()].clone();
                    (it.id().to_owned(), mark)
                })
                .collect();
            assert!(!ask.vouched(&desk, &sure, &turned));
        }
    }

    #[test]
    fn a_vouch_is_made_only_for_real_values() {
        let (me, phone) = (jakes(22), public(1));
        let ask = asking(&phone);
        for not in [
            Asking { step: 0, ..ask },
            Asking { key: "ab", ..ask },
            Asking {
                computer: "x|y",
                ..ask
            },
            Asking { request: "", ..ask },
            Asking {
                account: "me",
                ..ask
            },
        ] {
            assert_eq!(not.vouch(&me, &[]), Err(VaultError::Invalid), "{not:?}");
        }
    }

    #[test]
    fn a_device_s_code_is_made_from_its_key_and_read_the_way_people_type() {
        let code = device_code(&public(1));
        assert_eq!(code.len(), 11);
        assert_ne!(code, device_code(&public(2)));
        for typed in [code.clone(), code.to_lowercase(), code.replace('-', " ")] {
            assert!(is_code_of(&typed, &public(1)), "{typed}");
        }
        assert!(!is_code_of(&code, &public(2)));
        assert!(!is_code_of("", &public(1)));
        assert!(!is_code_of(&code[..10], &public(1)));
    }

    /// `web/test/lost-device.test.mjs` makes the same values in the browser's code.
    #[test]
    fn the_checked_in_examples_are_what_is_made_today() {
        let (phone, me, desk) = (public(1), jakes(22), jakes(21));
        let yes = asking(&phone).vouch(&me, &[desk.as_trusted()]).unwrap();
        let now = json!({
            "about": "Made by crates/core/src/jake/lost.rs: the yes of one of Jake's devices, and the code a waiting device shows.",
            "account": ACCOUNT, "step": 3, "computer": DESK, "request": REQUEST,
            "public_key": phone, "code": device_code(&phone),
            "from": { "id": me.as_trusted().id(), "private": encode_hex(&[22; 32]) },
            "to": { "id": desk.as_trusted().id(), "key": desk.as_trusted().key() },
            "vouch": yes,
        });
        let file: Value =
            serde_json::from_str(include_str!("../../../../fixtures/jake/vouch-v1.json")).unwrap();
        assert_eq!(
            file,
            now,
            "made differently:\n{}",
            serde_json::to_string_pretty(&now).unwrap()
        );
    }

    #[test]
    fn a_sign_in_is_named_after_its_browser_and_system() {
        for (agent, words) in [
            (
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0 Safari/537.36 Edg/140.0",
                "Edge on Windows",
            ),
            (
                "Mozilla/5.0 (Linux; Android 16; wv) AppleWebKit/537.36 (KHTML, like Gecko) Version/4.0 Chrome/140.0 Mobile Safari/537.36",
                "Chrome on Android",
            ),
            (
                "Mozilla/5.0 (iPhone; CPU iPhone OS 19_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/19.0 Mobile Safari/604.1",
                "Safari on an iPhone",
            ),
            (
                "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/19.0 Safari/605.1.15",
                "Safari on a Mac",
            ),
            ("Something (Linux)", "an app on Linux"),
            ("Something (iPad)", "an app on an iPad"),
            ("curl/8", "the Noyce app on a computer"),
        ] {
            assert_eq!(agent_words(Some(agent)), words);
        }
        assert_eq!(agent_words(None), "the Noyce app on a computer");
    }
}

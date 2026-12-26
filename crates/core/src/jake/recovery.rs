//! The recovery code: the way back to Jake when every device is gone. It is shown once, on paper it
//! is six groups of five characters, and it seals Jake's key as one more device would.

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use thiserror::Error;
use zeroize::Zeroizing;

use super::vault::{JakeKey, VaultError, account_id, lock, unlock};
use crate::remote_crypto::encode_hex;

/// Digits and capitals without I, L, O and U, so nothing looks like something else.
const LETTERS: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
/// Characters that are random, 5 bits each: 130 bits.
const RANDOM: usize = 26;
/// Characters that say whether the others were typed right.
const CHECK: usize = 4;
/// Characters in a group.
const GROUP: usize = 5;
/// What the check characters of a recovery code are made with.
const LABEL: &str = "noyce-jake-recovery-check-v1";

/// What was typed is not a recovery code: one or more characters are wrong or missing.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("this recovery code has a typing mistake")]
pub struct Mistyped;

/// A recovery code. Whoever has it and can sign in to the account can read Jake.
pub struct RecoveryCode(Zeroizing<String>);

/// What this device remembers of the copy of Jake's key it sealed with a recovery code, or that
/// another approved device told it of in a sealed item. Any device that is signed in can replace
/// that copy on the server, and nobody would know before the day the code is needed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecoveryCopy {
    /// Generation of the key inside.
    pub generation: i64,
    /// SHA-256 of the sealed bytes, lowercase hex.
    pub digest: String,
}

impl RecoveryCopy {
    /// To remember after sealing.
    #[must_use]
    pub fn of(generation: i64, sealed: &[u8]) -> Self {
        Self {
            generation,
            digest: encode_hex(&Sha256::digest(sealed)),
        }
    }

    /// Whether the server still has this copy as the one for `generation`, the current one. If not,
    /// the code on paper no longer opens Jake and the person needs a new one.
    #[must_use]
    pub fn still_there(&self, generation: i64, sealed: Option<&[u8]>) -> bool {
        sealed.is_some_and(|it| *self == Self::of(generation, it))
    }
}

impl RecoveryCode {
    /// A new code from random bytes. Each gives one character.
    #[must_use]
    pub fn new(random: [u8; RANDOM]) -> Self {
        Self(Zeroizing::new(letters(&random)))
    }

    /// The code a person typed, in capitals or not, with or without dashes and spaces.
    ///
    /// # Errors
    /// [`Mistyped`] when a character is wrong, missing or in the wrong place. One mistake in a
    /// million is not noticed here; the key does not open then.
    pub fn parse(typed: &str) -> Result<Self, Mistyped> {
        read(typed, RANDOM, LABEL).map(Self).ok_or(Mistyped)
    }

    /// The code as it is shown and written down.
    #[must_use]
    pub fn shown(&self) -> Zeroizing<String> {
        grouped(&self.0, LABEL)
    }

    /// Seals Jake's key with the code. Only somebody who has the code can do this, so a new
    /// generation needs the code typed again, or a new one.
    ///
    /// # Errors
    /// [`VaultError::Invalid`] for a malformed account.
    pub fn seal_key(
        &self,
        account: &str,
        key: &JakeKey,
        salt: [u8; 16],
    ) -> Result<Vec<u8>, VaultError> {
        let place = place(account, key.generation())?;
        lock(self.0.as_bytes(), &place, salt, key.text().as_bytes())
    }

    /// Gives Jake's key back.
    ///
    /// # Errors
    /// [`VaultError::Unauthenticated`] when it was sealed with another code, or for another
    /// account or generation.
    pub fn open_key(
        &self,
        account: &str,
        generation: i64,
        sealed: &[u8],
    ) -> Result<JakeKey, VaultError> {
        let place = place(account, generation)?;
        let text = Zeroizing::new(unlock(self.0.as_bytes(), &place, sealed)?);
        JakeKey::from_text(generation, &text)
    }
}

fn place(account: &str, generation: i64) -> Result<String, VaultError> {
    Ok(format!(
        "noyce-jake-recovery-v1|{}|{generation}",
        account_id(account)?
    ))
}

pub(super) fn letters(bytes: &[u8]) -> String {
    let letter = |it: &u8| char::from(LETTERS[usize::from(it % 32)]);
    bytes.iter().map(letter).collect()
}

/// The characters after the random ones. They say nothing about a code to who does not have it.
/// `label` says which kind of code it is, so one kind is never taken for another.
fn checked(random: &str, label: &str) -> String {
    let hash = Sha256::digest(format!("{label}|{random}"));
    letters(&hash[..CHECK])
}

/// A code as it is shown and written down: its random characters, then the check characters, in
/// groups of five.
pub(super) fn grouped(random: &str, label: &str) -> Zeroizing<String> {
    let all = Zeroizing::new(format!("{random}{}", checked(random, label)));
    let mut shown = Zeroizing::new(String::with_capacity(2 * all.len()));
    for (at, letter) in all.chars().enumerate() {
        if at > 0 && at % GROUP == 0 {
            shown.push('-');
        }
        shown.push(letter);
    }
    shown
}

/// The random characters of a code a person typed, in capitals or not, with or without dashes and
/// spaces, when it has `random` of them and the check characters that belong to them.
pub(super) fn read(typed: &str, random: usize, label: &str) -> Option<Zeroizing<String>> {
    let typed: Zeroizing<String> = Zeroizing::new(
        typed
            .chars()
            .filter(|it| it.is_alphanumeric())
            .map(|it| match it.to_ascii_uppercase() {
                'O' => '0',
                'I' | 'L' => '1',
                it => it,
            })
            .collect(),
    );
    let (code, check) = typed.split_at_checked(random)?;
    let known = code.bytes().all(|it| LETTERS.contains(&it));
    (known && check == checked(code, label)).then(|| Zeroizing::new(code.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACCOUNT: &str = "6f1c0d6e-1111-4222-8333-944455556666";

    fn code() -> RecoveryCode {
        RecoveryCode::new(std::array::from_fn(|at| (at * 37 + 11) as u8))
    }

    fn shown(code: &RecoveryCode) -> String {
        code.shown().to_string()
    }

    #[test]
    fn a_code_is_six_groups_and_can_be_typed_the_way_people_type() {
        let written = shown(&code());
        assert_eq!(written.len(), 35);
        assert!(written.split('-').count() == 6 && written.split('-').all(|it| it.len() == 5));
        const { assert!(RANDOM * 5 >= 128) };
        let zeros = shown(&RecoveryCode::new([0; 26]));
        let ones = shown(&RecoveryCode::new([1; 26]));
        for typed in [
            written.clone(),
            written.to_lowercase(),
            written.replace('-', " "),
            written.replace('-', ""),
            format!("  {}\n", written.replace('-', " \u{2013} ")),
        ] {
            assert_eq!(shown(&RecoveryCode::parse(&typed).unwrap()), written);
        }
        // What looks the same on paper.
        for (typed, meant) in [
            (zeros.replace('0', "O"), &zeros),
            (zeros.replace('0', "o"), &zeros),
            (ones.replace('1', "l"), &ones),
            (ones.replace('1', "I"), &ones),
        ] {
            assert_eq!(shown(&RecoveryCode::parse(&typed).unwrap()), *meant);
        }
    }

    #[test]
    fn every_random_character_counts() {
        let all: std::collections::BTreeSet<String> = (0..26)
            .flat_map(|at| (1..32).map(move |by| (at, by)))
            .map(|(at, by)| {
                let mut random = [0; 26];
                random[at] = by;
                shown(&RecoveryCode::new(random))
            })
            .collect();
        assert_eq!(all.len(), 26 * 31);
    }

    #[test]
    fn a_typing_mistake_is_noticed() {
        let right: Vec<char> = code().shown().replace('-', "").chars().collect();
        let typed = |all: &[char]| RecoveryCode::parse(&all.iter().collect::<String>()).is_ok();
        assert!(typed(&right));
        for at in 0..right.len() {
            // Another character, one too few, one twice, two swapped.
            for letter in LETTERS.iter().map(|it| char::from(*it)) {
                let mut wrong = right.clone();
                wrong[at] = letter;
                assert_eq!(typed(&wrong), letter == right[at], "{at} {letter}");
            }
            let mut wrong = right.clone();
            wrong.remove(at);
            assert!(!typed(&wrong));
            wrong.insert(at, right[at]);
            wrong.insert(at, right[at]);
            assert!(!typed(&wrong));
            if at > 0 && right[at] != right[at - 1] {
                let mut wrong = right.clone();
                wrong.swap(at, at - 1);
                assert!(!typed(&wrong));
            }
        }
        let mut wrong = right.clone();
        wrong[3] = 'U';
        assert!(!typed(&wrong));
        assert!(
            RecoveryCode::parse("").is_err()
                && RecoveryCode::parse("ß".repeat(30).as_str()).is_err()
        );
    }

    #[test]
    fn the_code_gives_jakes_key_back_and_no_other_code_does() {
        let key = JakeKey::first([7; 32], [8; 32]);
        let sealed = code().seal_key(ACCOUNT, &key, [1; 16]).unwrap();
        let typed = RecoveryCode::parse(&code().shown().to_lowercase()).unwrap();
        let back = typed.open_key(ACCOUNT, 1, &sealed).unwrap();
        assert_eq!(back.generation(), 1);
        let write = |key: &JakeKey| {
            key.write_item(ACCOUNT, "a", None, 1, [2; 16], Some(b"x"))
                .unwrap()
        };
        assert_eq!(write(&back), write(&key));

        let fails = |code: &RecoveryCode, account: &str, generation, sealed: &[u8]| {
            assert_eq!(
                code.open_key(account, generation, sealed).err(),
                Some(VaultError::Unauthenticated)
            );
        };
        fails(&RecoveryCode::new([3; 26]), ACCOUNT, 1, &sealed);
        fails(&code(), "7f1c0d6e-1111-4222-8333-944455556666", 1, &sealed);
        fails(&code(), ACCOUNT, 2, &sealed);
        for at in 0..sealed.len() {
            let mut wrong = sealed.clone();
            wrong[at] ^= 1;
            fails(&code(), ACCOUNT, 1, &wrong);
        }
        fails(&code(), ACCOUNT, 1, &[]);
    }

    #[test]
    fn a_replaced_recovery_copy_is_noticed_before_it_is_needed() {
        let key = JakeKey::first([7; 32], [8; 32]);
        let sealed = code().seal_key(ACCOUNT, &key, [1; 16]).unwrap();
        let ours = RecoveryCopy::of(1, &sealed);
        assert!(ours.still_there(1, Some(&sealed)));
        // Rubbish, a copy made with another code, none at all.
        assert!(!ours.still_there(1, Some(&[0; 200])));
        let other = RecoveryCode::new([3; 26])
            .seal_key(ACCOUNT, &key, [1; 16])
            .unwrap();
        assert!(!ours.still_there(1, Some(&other)));
        assert!(!ours.still_there(1, None));
        // A generation that began since is not opened by the old copy.
        assert!(!ours.still_there(2, Some(&sealed)));
        let kept = serde_json::to_string(&ours).unwrap();
        assert_eq!(serde_json::from_str::<RecoveryCopy>(&kept).unwrap(), ours);
    }
}

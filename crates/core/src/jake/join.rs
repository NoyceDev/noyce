//! How a new device gets Jake's key: one code, typed or scanned once, that proves both sides.
//!
//! The new device makes the code and shows it. It never leaves that device except through the
//! person. Whoever has it can do two things, and the server, which never sees it, neither:
//!
//! - **The tag** says which waiting device the code belongs to, with the key that device listed.
//!   An approved device finds the waiting one by it, so nobody picks a device from a list, and a
//!   key the server swapped in has no tag that fits.
//! - **The answer** says which approved device let the new one in, with its key and the newest
//!   generation. The new device checks it before it trusts that key, so a server cannot answer in
//!   an approved device's place and hand over a key of its own making.
//!
//! The code has 80 random bits and holds for ten minutes and one approval. The server sees tags and
//! could try codes against them; 80 bits in ten minutes is out of reach, and the new device accepts
//! nothing afterwards.

use zeroize::Zeroizing;

use super::recovery::{Mistyped, grouped, letters, read};
use super::vault::{TrustedDevice, VaultError, account_id};
use crate::remote_crypto::{encode_hex, mac};
use crate::spotify::constant_time_eq;

/// How long a code holds, in seconds.
pub const HOLDS: i64 = 600;
/// Characters that are random, 5 bits each: 80 bits.
const RANDOM: usize = 16;
/// What the check characters of a join code are made with, so it is never taken for a recovery
/// code.
const LABEL: &str = "noyce-jake-join-check-v1";

/// The code a new device shows. Whoever has it within ten minutes decides who reads Jake.
pub struct JoinCode(Zeroizing<String>);

impl JoinCode {
    /// A new code from random bytes. Each gives one character.
    #[must_use]
    pub fn new(random: [u8; RANDOM]) -> Self {
        Self(Zeroizing::new(letters(&random)))
    }

    /// The code a person typed or scanned, in capitals or not, with or without dashes and spaces.
    ///
    /// # Errors
    /// [`Mistyped`] when a character is wrong, missing or in the wrong place.
    pub fn parse(typed: &str) -> Result<Self, Mistyped> {
        read(typed, RANDOM, LABEL).map(Self).ok_or(Mistyped)
    }

    /// The code as it is shown: four groups of five characters, the last four of them a check.
    #[must_use]
    pub fn shown(&self) -> Zeroizing<String> {
        grouped(&self.0, LABEL)
    }

    fn mac(&self, text: &str) -> Result<String, VaultError> {
        mac(self.0.as_bytes(), text.as_bytes())
            .map(|it| encode_hex(&it))
            .map_err(|_| VaultError::Invalid)
    }

    /// What the new device lists next to its key, so the device the code is typed on finds it.
    ///
    /// # Errors
    /// [`VaultError::Invalid`] for a malformed account.
    pub fn tag(&self, account: &str, new: &TrustedDevice) -> Result<String, VaultError> {
        self.mac(&format!(
            "noyce-jake-join-v1|{}|{}|{}",
            account_id(account)?,
            new.id(),
            new.key()
        ))
    }

    /// Whether `tag` is the one of the waiting device `new`, with exactly the key it is listed
    /// with.
    #[must_use]
    pub fn finds(&self, account: &str, new: &TrustedDevice, tag: &str) -> bool {
        self.tag(account, new)
            .is_ok_and(|ours| constant_time_eq(ours.as_bytes(), tag.as_bytes()))
    }

    /// What the approving device leaves for the new one after it sealed the keys: that `approver`,
    /// with this key, let `new` in, and that `generation` is the newest there is.
    ///
    /// # Errors
    /// [`VaultError::Invalid`] for a malformed account or a generation that is none.
    pub fn answer(
        &self,
        account: &str,
        new: &TrustedDevice,
        approver: &TrustedDevice,
        generation: i64,
    ) -> Result<String, VaultError> {
        if generation < 1 {
            return Err(VaultError::Invalid);
        }
        self.mac(&format!(
            "noyce-jake-answer-v1|{}|{}|{}|{}|{}|{generation}",
            account_id(account)?,
            new.id(),
            new.key(),
            approver.id(),
            approver.key()
        ))
    }

    /// Whether `answer` was made with this code, for exactly these two devices, their keys and
    /// this generation. Only then may the new device trust `approver`.
    #[must_use]
    pub fn answered(
        &self,
        account: &str,
        new: &TrustedDevice,
        approver: &TrustedDevice,
        generation: i64,
        answer: &str,
    ) -> bool {
        self.answer(account, new, approver, generation)
            .is_ok_and(|ours| constant_time_eq(ours.as_bytes(), answer.as_bytes()))
    }
}

const MARKS: (&str, &str) = ("\u{1e}NOYCE-JAKE\u{1e}", "\u{1e}NOYCE-END\u{1e}");

/// The script a computer runs over SSH on one it set Noyce up on, to hand over its own id, key
/// and key generation and learn how the other one lists itself. It reads those three lines from
/// standard input, asks the Noyce that runs there (`jake_devices`, `expect`) and prints the
/// answer between two marks, so whatever else a shell prints around it does not matter.
#[must_use]
pub fn expect_script(windows: bool) -> &'static str {
    if windows {
        return r#"$ErrorActionPreference = 'Stop'
$id = ([Console]::In.ReadLine() + '').Trim()
$key = ([Console]::In.ReadLine() + '').Trim()
$generation = ([Console]::In.ReadLine() + '').Trim()
if ($id -notmatch '^[a-f0-9]{32}$' -or $key -notmatch '^[a-f0-9]{64}$' -or $generation -notmatch '^[0-9]{1,15}$') { throw 'Invalid device.' }
$nh = if ($env:NOYCE_HOME) { $env:NOYCE_HOME } else { Join-Path $env:USERPROFILE '.noyce' }
$info = Get-Content -Path (Join-Path $nh 'daemon.json') -Raw | ConvertFrom-Json
$headers = @{ Authorization = ('Bearer ' + $info.token) }
$body = '{"type":"jake_devices","op":"expect","id":"' + $id + '","key":"' + $key + '","generation":' + $generation + '}'
$reply = Invoke-RestMethod -Uri ('http://127.0.0.1:' + $info.port + '/api/v1/command') -Headers $headers -Method Post -ContentType 'application/json' -Body $body
Write-Output ([char]0x1e + 'NOYCE-JAKE' + [char]0x1e + ($reply | ConvertTo-Json -Compress -Depth 6) + [char]0x1e + 'NOYCE-END' + [char]0x1e)
exit 0"#;
    }
    r#"set -eu
IFS= read -r id || id=""
IFS= read -r key || key=""
IFS= read -r generation || generation=""
id="$(printf '%s' "$id" | tr -d '\r\n')"
key="$(printf '%s' "$key" | tr -d '\r\n')"
generation="$(printf '%s' "$generation" | tr -d '\r\n')"
case "$id$key" in
  ''|*[!a-f0-9]*) echo 'Invalid device.' >&2; exit 1 ;;
esac
case "$generation" in
  ''|*[!0-9]*) echo 'Invalid device.' >&2; exit 1 ;;
esac
[ "${#id}" -eq 32 ] && [ "${#key}" -eq 64 ] && [ "${#generation}" -le 15 ] || { echo 'Invalid device.' >&2; exit 1; }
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
reply="$(curl --fail --silent --show-error -K "$cfg" -H 'Content-Type: application/json' -d "{\"type\":\"jake_devices\",\"op\":\"expect\",\"id\":\"$id\",\"key\":\"$key\",\"generation\":$generation}" "http://127.0.0.1:$port/api/v1/command")"
printf '\036NOYCE-JAKE\036%s\036NOYCE-END\036\n' "$reply"
exit 0"#
}

/// What [`expect_script`] printed between its marks.
#[must_use]
pub fn expect_reply(output: &str) -> Option<&str> {
    let (_, rest) = output.split_once(MARKS.0)?;
    Some(rest.split_once(MARKS.1)?.0)
}

#[cfg(test)]
mod tests {
    use super::super::recovery::RecoveryCode;
    use super::*;
    use crate::remote_crypto::RemoteKeyPair;

    const ACCOUNT: &str = "6f1c0d6e-1111-4222-8333-944455556666";
    const OTHER: &str = "7f1c0d6e-1111-4222-8333-944455556666";
    const NEW: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    const OLD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    fn code() -> JoinCode {
        JoinCode::new(std::array::from_fn(|at| (at * 37 + 11) as u8))
    }

    fn device(id: &str, private: u8) -> TrustedDevice {
        let public = RemoteKeyPair::from_private([private; 32]).public_key();
        TrustedDevice::approved(id, public).unwrap()
    }

    #[test]
    fn a_code_is_four_groups_and_can_be_typed_the_way_people_type() {
        let written = code().shown().to_string();
        assert_eq!(written.len(), 23);
        assert!(written.split('-').count() == 4 && written.split('-').all(|it| it.len() == 5));
        const { assert!(RANDOM * 5 == 80) };
        for typed in [
            written.clone(),
            written.to_lowercase(),
            written.replace('-', " "),
            written.replace('-', ""),
            format!("  {written}\n"),
        ] {
            assert_eq!(*JoinCode::parse(&typed).unwrap().shown(), written);
        }
        // One wrong, missing or doubled character is a typing mistake, not another device's code.
        let right: Vec<char> = written.replace('-', "").chars().collect();
        for at in 0..right.len() {
            let mut wrong = right.clone();
            wrong[at] = if right[at] == 'Z' { 'Y' } else { 'Z' };
            assert!(JoinCode::parse(&wrong.iter().collect::<String>()).is_err());
            let mut short = right.clone();
            short.remove(at);
            assert!(JoinCode::parse(&short.iter().collect::<String>()).is_err());
        }
        assert!(JoinCode::parse("").is_err());
        // Neither kind of code is taken for the other.
        let recovery = RecoveryCode::new([3; 26]).shown().to_string();
        assert!(JoinCode::parse(&recovery).is_err());
        assert!(JoinCode::parse(&recovery[..23]).is_err());
        assert!(RecoveryCode::parse(&written).is_err());
        let as_recovery = RecoveryCode::new(std::array::from_fn(|at| (at * 37 + 11) as u8));
        assert_ne!(as_recovery.shown()[..23], written[..]);
    }

    /// The browser's code makes the same values in `web/test/jake-device.test.mjs`. A change here
    /// is a change of what devices that are already out there expect.
    #[test]
    fn the_checked_in_example_is_what_is_made_today() {
        let file: serde_json::Value =
            serde_json::from_str(include_str!("../../../../fixtures/jake/join-v1.json")).unwrap();
        let word = |key: &str| file[key].as_str().unwrap().to_owned();
        let random: [u8; 16] = crate::remote_crypto::decode_hex(&word("random"))
            .unwrap()
            .try_into()
            .unwrap();
        let code = JoinCode::new(random);
        assert_eq!(*code.shown(), word("code"));
        let (new, old) = (device(NEW, 2), device(OLD, 1));
        let generation = file["generation"].as_i64().unwrap();
        assert_eq!(code.tag(ACCOUNT, &new).unwrap(), word("tag"));
        assert_eq!(
            code.answer(ACCOUNT, &new, &old, generation).unwrap(),
            word("answer")
        );
    }

    #[test]
    fn the_tag_finds_one_device_with_one_key() {
        let new = device(NEW, 2);
        let tag = code().tag(ACCOUNT, &new).unwrap();
        assert_eq!(tag.len(), 64);
        assert!(code().finds(ACCOUNT, &new, &tag));
        // The same code typed in again, as the person does.
        let typed = JoinCode::parse(&code().shown().to_lowercase()).unwrap();
        assert!(typed.finds(ACCOUNT, &new, &tag));
        // Another code, account or id, and a key the server put in the new device's place.
        assert!(!JoinCode::new([3; 16]).finds(ACCOUNT, &new, &tag));
        assert!(!code().finds(OTHER, &new, &tag));
        assert!(!code().finds(ACCOUNT, &device(OLD, 2), &tag));
        assert!(!code().finds(ACCOUNT, &device(NEW, 9), &tag));
        assert!(!code().finds(ACCOUNT, &new, ""));
        assert!(!code().finds(ACCOUNT, &new, &tag[..62]));
        assert!(code().tag("no account", &new).is_err());
    }

    #[test]
    fn the_answer_binds_both_devices_their_keys_and_the_generation() {
        let (new, old) = (device(NEW, 2), device(OLD, 1));
        let answer = code().answer(ACCOUNT, &new, &old, 3).unwrap();
        assert!(code().answered(ACCOUNT, &new, &old, 3, &answer));
        let wrong = |code: &JoinCode, account, new: &TrustedDevice, old: &TrustedDevice, at| {
            assert!(!code.answered(account, new, old, at, &answer));
        };
        // Somebody who does not know the code.
        wrong(&JoinCode::new([3; 16]), ACCOUNT, &new, &old, 3);
        // The server names another approver, or gives the right one another key.
        wrong(&code(), ACCOUNT, &new, &device(NEW, 1), 3);
        wrong(&code(), ACCOUNT, &new, &device(OLD, 9), 3);
        // It was meant for another new device, or for this one with another key.
        wrong(&code(), ACCOUNT, &device(OLD, 2), &old, 3);
        wrong(&code(), ACCOUNT, &device(NEW, 9), &old, 3);
        // An older or a later generation than the approver said, and another account.
        wrong(&code(), ACCOUNT, &new, &old, 2);
        wrong(&code(), ACCOUNT, &new, &old, 4);
        wrong(&code(), OTHER, &new, &old, 3);
        // The two devices the other way round.
        wrong(&code(), ACCOUNT, &old, &new, 3);
        // A tag is no answer and an answer no tag.
        let tag = code().tag(ACCOUNT, &new).unwrap();
        assert!(!code().answered(ACCOUNT, &new, &old, 3, &tag));
        assert!(!code().finds(ACCOUNT, &new, &answer));
        assert!(code().answer(ACCOUNT, &new, &old, 0).is_err());
        assert!(!code().answered(ACCOUNT, &new, &old, 3, ""));
    }

    #[test]
    fn what_the_other_computer_prints_is_read_between_the_marks() {
        let printed = "motd\n\u{1e}NOYCE-JAKE\u{1e}{\"listed\":1}\u{1e}NOYCE-END\u{1e}\nbye";
        assert_eq!(expect_reply(printed), Some("{\"listed\":1}"));
        assert_eq!(expect_reply("motd only"), None);
        assert_eq!(expect_reply("\u{1e}NOYCE-JAKE\u{1e}cut off"), None);
        // Both scripts ask the same thing and print the same marks, and take nothing from the
        // command line, where other users of that computer could read it.
        for script in [expect_script(false), expect_script(true)] {
            assert!(script.contains("jake_devices") && script.contains("expect"));
            assert!(script.contains("NOYCE-JAKE") && script.contains("NOYCE-END"));
            assert!(script.contains("/api/v1/command") && !script.contains("$1"));
        }
    }
}

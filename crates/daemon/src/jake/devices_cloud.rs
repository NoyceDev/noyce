//! Jake's devices in the account: the rows `devices.rs` reads and the functions it calls
//! (`supabase/migrations/20261225180000_jake_in_the_account.sql` and `20261225210000_jake_devices.sql`).
//! Nothing that comes back from here is trusted. It says where to look; the keys decide.
//!
//! Everything that changes something is one function of the account and one call here, so no
//! change can be left half done. Each asks for the proof of Jake's current key, except listing a
//! device that waits, the first key of an account, and start over. The proof travels only in the
//! body of such a call.

use crate::sync::CloudAuth;
use noyce_core::jake::roster;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::Duration;

/// Who a recovery code's copy of the key is sealed for, in place of a device id.
pub(super) const RECOVERY: &str = "recovery";

/// A device as the account lists it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub(crate) struct DeviceRow {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub public_key: String,
    #[serde(default)]
    pub tag: Option<String>,
    #[serde(default)]
    pub answer: Option<String>,
    #[serde(default)]
    pub answered_by: Option<String>,
    #[serde(default)]
    pub answered_generation: Option<i64>,
    /// When the account listed it, as the account says.
    #[serde(default)]
    pub created_at: String,
}

/// Jake's key, sealed for one device or for the recovery code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct KeyRow {
    pub generation: i64,
    pub recipient: String,
    pub sender: Option<String>,
    pub sealed: Vec<u8>,
}

/// The sealed list of approved devices as the account keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RosterRow {
    pub version: i64,
    pub generation: i64,
    pub format: u32,
    pub sealed: Vec<u8>,
}

/// The closing list of a key generation: who stayed, sealed with the key that ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ClosedRow {
    pub format: u32,
    pub sealed: Vec<u8>,
}

/// The account's own row for Jake.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AccountRow {
    /// The key generation the account calls current.
    pub generation: i64,
    pub roster: Option<RosterRow>,
}

/// A sealed list to write, in hex: the version after the one before it, or a closing list.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Listing {
    pub version: i64,
    pub format: u32,
    pub sealed: String,
}

/// The first key of an account that has none (`noyce_jake_first`). Sealed values are hex.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct First {
    pub sender: String,
    pub generation: i64,
    /// Who the key is sealed for: this device and the recovery code.
    pub sealed: BTreeMap<String, String>,
    /// SHA-256 of the proof of this key.
    pub next: String,
    pub roster: Listing,
}

/// One step that changes who has a key of generations in use (`noyce_jake_seal`): the keys, the
/// list that names them, and for a new device its answer and what this device knows of the
/// others. Sealed values are hex.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Sealing {
    pub sender: String,
    /// Generation, then who it is for.
    pub keys: BTreeMap<i64, BTreeMap<String, String>>,
    pub roster: Listing,
    /// The device that is let in.
    pub device: Option<String>,
    pub answer: Option<String>,
    pub memory: Option<String>,
}

/// A removal (`noyce_jake_remove`): the next key for those who stay, every other device gone,
/// the closing list of the key that ends and the first list of the new one. Sealed values are hex.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Removal {
    pub sender: String,
    pub generation: i64,
    /// Who stays, and the recovery code.
    pub sealed: BTreeMap<String, String>,
    /// The keys of generations before it that are still read, for the new recovery code.
    pub older: BTreeMap<i64, String>,
    /// SHA-256 of the proof of the new key.
    pub next: String,
    pub closed: Listing,
    pub roster: Listing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CloudError {
    /// The account has no storage for Jake (the migration is not applied), or no row yet.
    NotSetUp,
    /// The account did not take the proof: this device does not have the current key. Another
    /// device started the next one, or Jake was started over.
    Unproven,
    /// The database said no, with its one word: `wrong_version`, `old_generation`,
    /// `already_sealed`, `unknown_device` and so on.
    Refused(String),
    /// The account has its 32 devices or its 4,096 sealed keys.
    Full,
    Failed,
}

/// Jake's storage in the account, as far as devices and keys go. `proof` is the hex of what a
/// device with the current key shows the account.
/// What the account says about lost devices (`noyce_lost_state`), as far as Jake's devices need it.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LostDevices {
    /// How many times a device was reported lost.
    pub step: i64,
    /// Which of Jake's devices those were, by their ids. [`UNNAMED`] stands for one that may have
    /// been among them, and nobody could say which.
    #[serde(default)]
    pub jake_devices: Vec<String>,
}

/// As `MAY_READ_JAKE` in `web/app-ui/data/lost-device.ts`.
pub(crate) const UNNAMED: &str = "00000000000000000000000000000000";

pub(crate) trait Cloud {
    /// What the account says about lost devices. An account that does not know the step yet says
    /// that none was.
    async fn lost(&self) -> Result<LostDevices, CloudError>;
    /// The account's row, or `None` before any device was listed.
    async fn account(&self) -> Result<Option<AccountRow>, CloudError>;
    async fn devices(&self) -> Result<Vec<DeviceRow>, CloudError>;
    /// The closing list of a key generation, once the next one was started.
    async fn closed(&self, generation: i64) -> Result<Option<ClosedRow>, CloudError>;
    /// What the device that let `id` in handed it, sealed for it.
    async fn memory(&self, id: &str) -> Result<Option<Vec<u8>>, CloudError>;
    /// Lists a device that waits. `tag` is set for one that waits with a code. A row that is
    /// there stays as it is, and that is refused with `23505`.
    async fn list(&self, row: &DeviceRow) -> Result<(), CloudError>;
    /// The sealed keys for one device, or for [`RECOVERY`].
    async fn keys(&self, recipient: &str) -> Result<Vec<KeyRow>, CloudError>;
    /// Whether any key was ever sealed in this account and is still there.
    async fn has_keys(&self) -> Result<bool, CloudError>;
    async fn first(&self, call: &First) -> Result<(), CloudError>;
    async fn seal(&self, proof: &str, call: &Sealing) -> Result<(), CloudError>;
    /// Writes the list as the version after the one before it. With `leave` that device's row
    /// goes in the same step.
    async fn put_roster(
        &self,
        proof: &str,
        list: &Listing,
        leave: Option<&str>,
    ) -> Result<(), CloudError>;
    async fn remove(&self, proof: &str, call: &Removal) -> Result<(), CloudError>;
    async fn start_over(&self) -> Result<(), CloudError>;
    /// Whether an item, or a message that waits for him, is still sealed with a key older than
    /// `generation`.
    async fn stale_items(&self, generation: i64) -> Result<bool, CloudError>;
}

pub(super) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Bytes as the Data API writes a `bytea`: `\x` and hex.
pub(super) fn unhex(text: &str) -> Option<Vec<u8>> {
    let text = text.strip_prefix("\\x").unwrap_or(text);
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(text.get(at..at + 2)?, 16).ok())
        .collect()
}

/// Hex as the Data API reads a `bytea`.
pub(super) fn bytea(hex: &str) -> String {
    format!("\\x{hex}")
}

/// The account's Data API, with the signed-in person's token. Row-level security limits every row
/// to their own.
pub(super) struct Rest<'a> {
    pub client: &'a reqwest::Client,
    pub auth: &'a CloudAuth,
}

impl Rest<'_> {
    fn call(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        self.client
            .request(method, format!("{}/rest/v1/{path}", self.auth.base_url))
            .header("apikey", &self.auth.public_key)
            .bearer_auth(&self.auth.access_token)
            .timeout(Duration::from_secs(20))
    }

    pub(super) fn table(&self, table: &str, query: &str) -> String {
        format!("{table}?user_id=eq.{}{query}", self.auth.user_id)
    }

    /// Sends it. The functions answer with one word and PT403, PT404, PT409 or PT413, which the
    /// Data API turns into that status. Nothing of what was sent is kept or logged.
    async fn send(request: reqwest::RequestBuilder) -> Result<reqwest::Response, CloudError> {
        let response = request.send().await.map_err(|_| CloudError::Failed)?;
        let status = response.status();
        if status.is_success() {
            return Ok(response);
        }
        let said: Value = response.json().await.unwrap_or_default();
        let word = |key: &str| said[key].as_str().unwrap_or_default().to_owned();
        Err(match (status.as_u16(), word("code").as_str()) {
            (_, "PT404") if word("message") == "not_set_up" => CloudError::NotSetUp,
            (_, "PT403") => CloudError::Unproven,
            (_, "PT404" | "PT409") => CloudError::Refused(word("message")),
            (_, "PT413") | (413, _) => CloudError::Full,
            // A table, function or column the account does not have yet, or does not let be
            // called: an account from before this step, or from after it.
            (404, _) | (_, "42703" | "42501" | "PGRST204") => CloudError::NotSetUp,
            // A key for a device that is not listed, or a device that is listed already.
            (409, code) => CloudError::Refused(code.to_owned()),
            _ => CloudError::Failed,
        })
    }

    pub(super) async fn rows(&self, path: &str) -> Result<Vec<Value>, CloudError> {
        Self::send(self.call(reqwest::Method::GET, path))
            .await?
            .json()
            .await
            .map_err(|_| CloudError::Failed)
    }

    async fn rpc(&self, name: &str, with: Value) -> Result<(), CloudError> {
        self.ask(name, with, Duration::from_secs(20))
            .await
            .map(drop)
    }

    /// Calls a function of the account and reads its answer, `null` when it has none.
    pub(super) async fn ask(
        &self,
        name: &str,
        with: Value,
        within: Duration,
    ) -> Result<Value, CloudError> {
        let call = self.call(reqwest::Method::POST, &format!("rpc/{name}"));
        let reply = Self::send(call.json(&with).timeout(within)).await?;
        let bytes = reply.bytes().await.map_err(|_| CloudError::Failed)?;
        if bytes.is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_slice(&bytes).map_err(|_| CloudError::Failed)
    }
}

impl Cloud for Rest<'_> {
    async fn lost(&self) -> Result<LostDevices, CloudError> {
        let within = Duration::from_secs(20);
        match self.ask("noyce_lost_state", json!({}), within).await {
            Ok(said) => serde_json::from_value(said).map_err(|_| CloudError::Failed),
            Err(CloudError::NotSetUp) => Ok(LostDevices::default()),
            Err(error) => Err(error),
        }
    }

    async fn account(&self) -> Result<Option<AccountRow>, CloudError> {
        let rows = self
            .rows(&self.table(
                "noyce_jake_holder",
                "&select=generation,roster,roster_version,roster_generation,roster_format",
            ))
            .await?;
        let Some(row) = rows.first() else {
            return Ok(None);
        };
        let number = |key: &str| row[key].as_i64().ok_or(CloudError::Failed);
        let roster = match row["roster"].as_str() {
            None => None,
            Some(sealed) => Some(RosterRow {
                version: number("roster_version")?,
                generation: number("roster_generation")?,
                format: u32::try_from(number("roster_format")?).map_err(|_| CloudError::Failed)?,
                sealed: unhex(sealed).ok_or(CloudError::Failed)?,
            }),
        };
        Ok(Some(AccountRow {
            generation: number("generation")?,
            roster,
        }))
    }

    async fn devices(&self) -> Result<Vec<DeviceRow>, CloudError> {
        let select =
            "&select=id,kind,name,public_key,tag,answer,answered_by,answered_generation,created_at";
        let limit = roster::MOST + 8;
        let rows = self
            .rows(&self.table("noyce_jake_devices", &format!("{select}&limit={limit}")))
            .await?;
        Ok(rows
            .into_iter()
            .filter_map(|row| serde_json::from_value(row).ok())
            .collect())
    }

    async fn closed(&self, generation: i64) -> Result<Option<ClosedRow>, CloudError> {
        let query = format!("&generation=eq.{generation}&select=format,sealed");
        let rows = self.rows(&self.table("noyce_jake_closed", &query)).await?;
        let Some(row) = rows.first() else {
            return Ok(None);
        };
        let format = row["format"].as_i64().and_then(|it| u32::try_from(it).ok());
        let sealed = row["sealed"].as_str().and_then(unhex);
        match (format, sealed) {
            (Some(format), Some(sealed)) => Ok(Some(ClosedRow { format, sealed })),
            _ => Err(CloudError::Failed),
        }
    }

    async fn memory(&self, id: &str) -> Result<Option<Vec<u8>>, CloudError> {
        let query = format!("&id=eq.{id}&select=memory");
        let rows = self.rows(&self.table("noyce_jake_devices", &query)).await?;
        Ok(rows
            .first()
            .and_then(|row| row["memory"].as_str())
            .and_then(unhex))
    }

    async fn list(&self, row: &DeviceRow) -> Result<(), CloudError> {
        self.rpc(
            "noyce_jake_list",
            json!({"p_id": row.id, "p_kind": row.kind, "p_name": row.name, "p_public_key": row.public_key, "p_tag": row.tag}),
        )
        .await
    }

    async fn keys(&self, recipient: &str) -> Result<Vec<KeyRow>, CloudError> {
        let query = format!(
            "&recipient=eq.{recipient}&select=generation,recipient,sender,sealed&order=generation"
        );
        let rows = self.rows(&self.table("noyce_jake_keys", &query)).await?;
        Ok(rows
            .iter()
            .filter_map(|row| {
                Some(KeyRow {
                    generation: row["generation"].as_i64()?,
                    recipient: row["recipient"].as_str()?.to_owned(),
                    sender: row["sender"].as_str().map(str::to_owned),
                    sealed: unhex(row["sealed"].as_str()?)?,
                })
            })
            .collect())
    }

    async fn has_keys(&self) -> Result<bool, CloudError> {
        let path = self.table("noyce_jake_keys", "&select=generation&limit=1");
        Ok(!self.rows(&path).await?.is_empty())
    }

    async fn first(&self, call: &First) -> Result<(), CloudError> {
        self.rpc(
            "noyce_jake_first",
            json!({
                "p_sender": call.sender, "p_generation": call.generation, "p_sealed": call.sealed,
                "p_next": bytea(&call.next), "p_format": call.roster.format,
                "p_roster": bytea(&call.roster.sealed),
            }),
        )
        .await
    }

    async fn seal(&self, proof: &str, call: &Sealing) -> Result<(), CloudError> {
        let keys: serde_json::Map<String, Value> = call
            .keys
            .iter()
            .map(|(generation, sealed)| (generation.to_string(), json!(sealed)))
            .collect();
        self.rpc(
            "noyce_jake_seal",
            json!({
                "p_proof": bytea(proof), "p_sender": call.sender, "p_sealed": keys,
                "p_previous": call.roster.version - 1, "p_format": call.roster.format,
                "p_roster": bytea(&call.roster.sealed), "p_device": call.device,
                "p_answer": call.answer, "p_memory": call.memory.as_deref().map(bytea),
            }),
        )
        .await
    }

    async fn put_roster(
        &self,
        proof: &str,
        list: &Listing,
        leave: Option<&str>,
    ) -> Result<(), CloudError> {
        self.rpc(
            "noyce_jake_put_roster",
            json!({
                "p_proof": bytea(proof), "p_previous": list.version - 1, "p_format": list.format,
                "p_sealed": bytea(&list.sealed), "p_leave": leave,
            }),
        )
        .await
    }

    async fn remove(&self, proof: &str, call: &Removal) -> Result<(), CloudError> {
        let older: serde_json::Map<String, Value> = call
            .older
            .iter()
            .map(|(generation, sealed)| (generation.to_string(), json!(sealed)))
            .collect();
        self.rpc(
            "noyce_jake_remove",
            json!({
                "p_proof": bytea(proof), "p_sender": call.sender, "p_generation": call.generation,
                "p_sealed": call.sealed, "p_recovery": older, "p_next": bytea(&call.next),
                "p_format": call.roster.format, "p_closed": bytea(&call.closed.sealed),
                "p_roster": bytea(&call.roster.sealed),
            }),
        )
        .await
    }

    async fn start_over(&self) -> Result<(), CloudError> {
        self.rpc("noyce_jake_start_over", json!({})).await
    }

    async fn stale_items(&self, generation: i64) -> Result<bool, CloudError> {
        // Nobody could open such a message any more once nothing older is read.
        for (table, which) in [
            ("noyce_jake_items", "select=name"),
            ("noyce_jake_inbox", "taken_at=is.null&select=id"),
        ] {
            let query = format!("&generation=lt.{generation}&{which}&limit=1");
            if !self.rows(&self.table(table, &query)).await?.is_empty() {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_are_read_as_the_data_api_writes_them() {
        assert_eq!(unhex("\\x00ff10"), Some(vec![0, 255, 16]));
        assert_eq!(unhex("00ff10"), Some(vec![0, 255, 16]));
        assert_eq!(unhex("\\x"), Some(Vec::new()));
        assert_eq!(unhex("\\x0"), None);
        assert_eq!(unhex("\\xzz"), None);
        assert_eq!(hex(&[0, 255, 16]), "00ff10");
        assert_eq!(bytea("00ff"), "\\x00ff");
    }

    #[test]
    fn what_is_still_owed_is_kept_as_it_is_sent() {
        let call = Removal {
            sender: "a".repeat(32),
            generation: 2,
            sealed: BTreeMap::from([(RECOVERY.to_owned(), "0102".to_owned())]),
            older: BTreeMap::from([(1, "03".to_owned())]),
            next: "00".repeat(32),
            closed: Listing {
                version: 1,
                format: 1,
                sealed: "04".to_owned(),
            },
            roster: Listing {
                version: 1,
                format: 1,
                sealed: "05".to_owned(),
            },
        };
        let kept = serde_json::to_string(&call).unwrap();
        assert_eq!(serde_json::from_str::<Removal>(&kept).unwrap(), call);
    }
}

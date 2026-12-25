//! Jake's devices in the account: the rows `devices.rs` reads and the functions it calls
//! (`supabase/migrations/20261225180000_jake_in_the_account.sql` and `20261225210000_jake_devices.sql`).
//! Nothing that comes back from here is trusted. It says where to look; the keys decide.

use crate::sync::CloudAuth;
use noyce_core::jake::roster;
use serde::Deserialize;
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

/// The account's own row for Jake.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AccountRow {
    /// The key generation the account calls current.
    pub generation: i64,
    pub roster: Option<RosterRow>,
    /// The last list of the generation before the current one.
    pub farewell: Option<RosterRow>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CloudError {
    /// The account has no storage for Jake (the migration is not applied), or no row yet.
    NotSetUp,
    /// The database said no, with its one word: `wrong_version`, `old_generation`,
    /// `already_sealed`, `unknown_device` and so on.
    Refused(String),
    /// The account has its 32 devices or its 4,096 sealed keys.
    Full,
    Failed,
}

/// Jake's storage in the account, as far as devices and keys go.
pub(crate) trait Cloud {
    /// The account's row, or `None` before any device was listed.
    async fn account(&self) -> Result<Option<AccountRow>, CloudError>;
    async fn devices(&self) -> Result<Vec<DeviceRow>, CloudError>;
    /// Lists a device. `tag` is set for one that waits with a code.
    async fn list(&self, row: &DeviceRow) -> Result<(), CloudError>;
    /// Removes a device's row and, with it, the keys sealed for it. No new key is started.
    async fn unlist(&self, id: &str) -> Result<(), CloudError>;
    /// Leaves the answer for a waiting device.
    async fn answer(
        &self,
        id: &str,
        answer: &str,
        by: &str,
        generation: i64,
    ) -> Result<(), CloudError>;
    /// The sealed keys for one device, or for [`RECOVERY`].
    async fn keys(&self, recipient: &str) -> Result<Vec<KeyRow>, CloudError>;
    /// Whether any key was ever sealed in this account and is still there.
    async fn has_keys(&self) -> Result<bool, CloudError>;
    async fn put_keys(
        &self,
        sender: &str,
        generation: i64,
        start: bool,
        sealed: &BTreeMap<String, Vec<u8>>,
    ) -> Result<(), CloudError>;
    /// Writes the list as the version after `previous`.
    async fn put_roster(&self, previous: i64, row: &RosterRow) -> Result<(), CloudError>;
    /// Starts `generation` with `sealed` for those who stay, removes `device` and writes `roster`
    /// as the next version of the list, in one step. `older` are the keys of generations before
    /// it, sealed for the new recovery code.
    async fn remove(
        &self,
        sender: &str,
        device: &str,
        generation: i64,
        sealed: &BTreeMap<String, Vec<u8>>,
        older: &BTreeMap<i64, Vec<u8>>,
        roster: &RosterRow,
    ) -> Result<(), CloudError>;
    async fn start_over(&self) -> Result<(), CloudError>;
    /// Whether an item is still sealed with a key older than `generation`.
    async fn stale_items(&self, generation: i64) -> Result<bool, CloudError>;
}

fn hex(bytes: &[u8]) -> String {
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

    fn table(&self, table: &str, query: &str) -> String {
        format!("{table}?user_id=eq.{}{query}", self.auth.user_id)
    }

    /// Sends it. The functions answer with one word and PT404, PT409 or PT413, which the Data API
    /// turns into that status.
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
            (_, "PT404" | "PT409") => CloudError::Refused(word("message")),
            (_, "PT413") | (413, _) => CloudError::Full,
            // A table, function or column the account does not have yet.
            (404, _) | (_, "42703" | "PGRST204") => CloudError::NotSetUp,
            // A key for a device that is not listed, or a device that is listed already.
            (409, code) => CloudError::Refused(code.to_owned()),
            _ => CloudError::Failed,
        })
    }

    async fn rows(&self, path: &str) -> Result<Vec<Value>, CloudError> {
        Self::send(self.call(reqwest::Method::GET, path))
            .await?
            .json()
            .await
            .map_err(|_| CloudError::Failed)
    }

    async fn rpc(&self, name: &str, with: Value) -> Result<(), CloudError> {
        Self::send(
            self.call(reqwest::Method::POST, &format!("rpc/{name}"))
                .json(&with),
        )
        .await
        .map(drop)
    }
}

fn sealed_map(sealed: &BTreeMap<String, Vec<u8>>) -> Value {
    sealed
        .iter()
        .map(|(to, bytes)| (to.clone(), Value::String(hex(bytes))))
        .collect::<serde_json::Map<_, _>>()
        .into()
}

impl Cloud for Rest<'_> {
    async fn account(&self) -> Result<Option<AccountRow>, CloudError> {
        let rows = self
            .rows(&self.table(
                "noyce_jake_holder",
                "&select=generation,roster,roster_version,roster_generation,roster_format,farewell,farewell_version,farewell_generation,farewell_format",
            ))
            .await?;
        let Some(row) = rows.first() else {
            return Ok(None);
        };
        let number = |key: &str| row[key].as_i64().ok_or(CloudError::Failed);
        let list = |name: &str| -> Result<Option<RosterRow>, CloudError> {
            let Some(sealed) = row[name].as_str() else {
                return Ok(None);
            };
            Ok(Some(RosterRow {
                version: number(&format!("{name}_version"))?,
                generation: number(&format!("{name}_generation"))?,
                format: u32::try_from(number(&format!("{name}_format"))?)
                    .map_err(|_| CloudError::Failed)?,
                sealed: unhex(sealed).ok_or(CloudError::Failed)?,
            }))
        };
        Ok(Some(AccountRow {
            generation: number("generation")?,
            roster: list("roster")?,
            farewell: list("farewell")?,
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

    async fn list(&self, row: &DeviceRow) -> Result<(), CloudError> {
        let mut body = json!({"user_id": self.auth.user_id, "id": row.id, "kind": row.kind, "name": row.name, "public_key": row.public_key});
        if let Some(tag) = &row.tag {
            body["tag"] = json!(tag);
        }
        Self::send(
            self.call(reqwest::Method::POST, "noyce_jake_devices")
                .header("Prefer", "return=minimal")
                .json(&body),
        )
        .await
        .map(drop)
    }

    async fn unlist(&self, id: &str) -> Result<(), CloudError> {
        let path = self.table("noyce_jake_devices", &format!("&id=eq.{id}"));
        Self::send(self.call(reqwest::Method::DELETE, &path))
            .await
            .map(drop)
    }

    async fn answer(
        &self,
        id: &str,
        answer: &str,
        by: &str,
        generation: i64,
    ) -> Result<(), CloudError> {
        let path = self.table("noyce_jake_devices", &format!("&id=eq.{id}"));
        let body = json!({"answer": answer, "answered_by": by, "answered_generation": generation, "state": "approved"});
        Self::send(
            self.call(reqwest::Method::PATCH, &path)
                .header("Prefer", "return=minimal")
                .json(&body),
        )
        .await
        .map(drop)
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

    async fn put_keys(
        &self,
        sender: &str,
        generation: i64,
        start: bool,
        sealed: &BTreeMap<String, Vec<u8>>,
    ) -> Result<(), CloudError> {
        self.rpc(
            "noyce_jake_put_keys",
            json!({"p_sender": sender, "p_generation": generation, "p_start": start, "p_sealed": sealed_map(sealed)}),
        )
        .await
    }

    async fn put_roster(&self, previous: i64, row: &RosterRow) -> Result<(), CloudError> {
        self.rpc(
            "noyce_jake_put_roster",
            json!({"p_previous": previous, "p_generation": row.generation, "p_format": row.format, "p_sealed": format!("\\x{}", hex(&row.sealed))}),
        )
        .await
    }

    async fn remove(
        &self,
        sender: &str,
        device: &str,
        generation: i64,
        sealed: &BTreeMap<String, Vec<u8>>,
        older: &BTreeMap<i64, Vec<u8>>,
        roster: &RosterRow,
    ) -> Result<(), CloudError> {
        let older: serde_json::Map<String, Value> = older
            .iter()
            .map(|(generation, bytes)| (generation.to_string(), Value::String(hex(bytes))))
            .collect();
        self.rpc(
            "noyce_jake_remove",
            json!({
                "p_sender": sender, "p_device": device, "p_generation": generation,
                "p_sealed": sealed_map(sealed), "p_recovery": older,
                "p_previous": roster.version - 1, "p_format": roster.format,
                "p_roster": format!("\\x{}", hex(&roster.sealed)),
            }),
        )
        .await
    }

    async fn start_over(&self) -> Result<(), CloudError> {
        self.rpc("noyce_jake_start_over", json!({})).await
    }

    async fn stale_items(&self, generation: i64) -> Result<bool, CloudError> {
        let query = format!("&generation=lt.{generation}&select=name&limit=1");
        Ok(!self
            .rows(&self.table("noyce_jake_items", &query))
            .await?
            .is_empty())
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
        let sealed = BTreeMap::from([("recovery".to_owned(), vec![1, 2])]);
        assert_eq!(sealed_map(&sealed), json!({"recovery": "0102"}));
    }
}

//! Unified profile SQLite storage, schema v19 migration, and fail-closed preference scoping.

use super::*;
use noyce_core::profiles::{
    AccountMode, AgentAccountConfig, DEFAULT_PROFILE_ID, PROFILE_ALL_PREF_SCOPES, Profile,
    browser_partition_for, pref_key, slugify_profile_id, validate_profile_color,
    validate_profile_id,
};
use std::collections::{BTreeMap, HashMap, HashSet};

const ACTIVE_PROFILE_PREF_KEY: &str = "active_profile_id";

/// Applies schema v19: creates `profiles`, adds `profile_id` columns to `conversation_member`
/// and `session`, seeds the built-in `Personal` profile, copies legacy global integration prefs
/// to `profile:default:*`, and migrates legacy `provider_profiles`.
pub(crate) fn migrate_v19(conn: &mut Connection) -> Result<(), Error> {
    let v19_exists: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE version=19)",
        [],
        |row| row.get(0),
    )?;
    if v19_exists {
        return Ok(());
    }

    let has_member_profile: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('conversation_member') WHERE name='profile_id')",
        [],
        |row| row.get(0),
    )?;
    let has_session_profile: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('session') WHERE name='profile_id')",
        [],
        |row| row.get(0),
    )?;

    let tx = conn.transaction()?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS profiles (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            color TEXT NOT NULL,
            is_default INTEGER NOT NULL DEFAULT 0,
            repo_rules_json TEXT NOT NULL DEFAULT '[]',
            folder_rules_json TEXT NOT NULL DEFAULT '[]',
            agents_json TEXT NOT NULL DEFAULT '{}',
            browser_partition TEXT NOT NULL,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );",
    )?;
    if !has_member_profile {
        tx.execute_batch(
            "ALTER TABLE conversation_member ADD COLUMN profile_id TEXT NOT NULL DEFAULT 'default';",
        )?;
    }
    if !has_session_profile {
        tx.execute_batch(
            "ALTER TABLE session ADD COLUMN profile_id TEXT NOT NULL DEFAULT 'default';",
        )?;
    }
    tx.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_conversation_member_profile ON conversation_member(profile_id);
         CREATE INDEX IF NOT EXISTS idx_session_profile ON session(profile_id);",
    )?;

    let now = Utc::now().to_rfc3339();
    let default = Profile::default_personal(&now);
    tx.execute(
        "INSERT OR IGNORE INTO profiles
            (id, name, color, is_default, repo_rules_json, folder_rules_json, agents_json, browser_partition, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            default.id,
            default.name,
            default.color,
            1_i64,
            serde_json::to_string(&default.repo_rules)?,
            serde_json::to_string(&default.folder_rules)?,
            serde_json::to_string(&default.agents)?,
            default.browser_partition,
            default.created_at,
            default.updated_at,
        ],
    )?;

    // Seed profile:default:<scope> from any existing global integration prefs without deleting legacy keys.
    for scope in PROFILE_ALL_PREF_SCOPES {
        let namespaced = pref_key(DEFAULT_PROFILE_ID, scope);
        tx.execute(
            "INSERT OR IGNORE INTO desktop_preferences(key, value)
             SELECT ?1, value FROM desktop_preferences WHERE key = ?2",
            params![namespaced, *scope],
        )?;
    }

    // Migrate legacy single-agent provider_profiles JSON if present.
    let legacy_raw: Option<String> = tx
        .query_row(
            "SELECT value FROM desktop_preferences WHERE key = 'provider_profiles'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    let mut remapped_ids: HashMap<String, String> = HashMap::new();
    if let Some(raw) = legacy_raw
        && let Ok(legacy_list) = serde_json::from_str::<Vec<noyce_core::ProviderProfile>>(&raw)
    {
        let mut used_ids: HashSet<String> = {
            let mut stmt = tx.prepare("SELECT id FROM profiles")?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
            rows.collect::<Result<HashSet<_>, _>>()?
        };
        for legacy in legacy_list {
            let new_id = if legacy.id != DEFAULT_PROFILE_ID
                && validate_profile_id(&legacy.id).is_ok()
                && !used_ids.contains(&legacy.id)
            {
                legacy.id.clone()
            } else {
                unique_slug(&legacy.label, &used_ids)
            };
            if new_id != legacy.id {
                remapped_ids.insert(legacy.id.clone(), new_id.clone());
            }
            used_ids.insert(new_id.clone());

            let canonical_agent = noyce_core::canonical_profile_agent(&legacy.agent)
                .unwrap_or(&legacy.agent)
                .to_owned();
            let mut agents = BTreeMap::new();
            agents.insert(
                canonical_agent,
                AgentAccountConfig {
                    enabled: true,
                    account_mode: AccountMode::CustomPath {
                        path: legacy.config_root,
                    },
                    default_model: None,
                },
            );
            let name = if legacy.label.trim().is_empty() {
                new_id.clone()
            } else {
                legacy.label.trim().to_owned()
            };
            tx.execute(
                "INSERT OR IGNORE INTO profiles
                    (id, name, color, is_default, repo_rules_json, folder_rules_json, agents_json, browser_partition, created_at, updated_at)
                 VALUES (?1, ?2, ?3, 0, '[]', '[]', ?4, ?5, ?6, ?6)",
                params![
                    new_id,
                    name,
                    noyce_core::profiles::DEFAULT_PROFILE_COLOR,
                    serde_json::to_string(&agents)?,
                    browser_partition_for(&new_id),
                    now,
                ],
            )?;
        }
    }

    // Backfill conversation_member.profile_id and session.profile_id from conversation_profile:* prefs.
    let bindings: Vec<(String, String)> = {
        let mut stmt = tx.prepare(
            "SELECT key, value FROM desktop_preferences WHERE key LIKE 'conversation_profile:%'",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        rows.collect::<Result<Vec<_>, _>>()?
    };
    for (pref_k, raw_pid) in bindings {
        let Some(root) = pref_k.strip_prefix("conversation_profile:") else {
            continue;
        };
        let pid = remapped_ids.get(&raw_pid).unwrap_or(&raw_pid);
        if pid != &raw_pid {
            tx.execute(
                "UPDATE desktop_preferences SET value = ?1 WHERE key = ?2",
                params![pid, pref_k],
            )?;
        }
        tx.execute(
            "UPDATE conversation_member SET profile_id = ?1 WHERE conversation_id = ?2",
            params![pid, root],
        )?;
        tx.execute(
            "UPDATE session SET profile_id = ?1
             WHERE id = ?2 OR id IN (
                 SELECT native_id FROM conversation_member
                 WHERE conversation_id = ?2 AND native_id IS NOT NULL
             )",
            params![pid, root],
        )?;
    }

    tx.execute(
        "INSERT INTO schema_migrations(version, applied_at) VALUES (19, datetime('now'))",
        [],
    )?;
    tx.commit()?;
    Ok(())
}

/// Applies schema v20: adds `primary_bot_host_id` and monotonic `bot_lease_epoch` to `profiles`.
pub(crate) fn migrate_v20(conn: &mut Connection) -> Result<(), Error> {
    let v20_exists: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE version=20)",
        [],
        |row| row.get(0),
    )?;
    if v20_exists {
        return Ok(());
    }
    let has_primary: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('profiles') WHERE name='primary_bot_host_id')",
        [],
        |row| row.get(0),
    )?;
    let has_epoch: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('profiles') WHERE name='bot_lease_epoch')",
        [],
        |row| row.get(0),
    )?;

    let tx = conn.transaction()?;
    if !has_primary {
        tx.execute_batch("ALTER TABLE profiles ADD COLUMN primary_bot_host_id TEXT;")?;
    }
    if !has_epoch {
        tx.execute_batch(
            "ALTER TABLE profiles ADD COLUMN bot_lease_epoch INTEGER NOT NULL DEFAULT 0;",
        )?;
    }
    tx.execute(
        "INSERT INTO schema_migrations(version, applied_at) VALUES (20, datetime('now'))",
        [],
    )?;
    tx.commit()?;
    Ok(())
}

fn unique_slug(name: &str, used: &HashSet<String>) -> String {
    let base = slugify_profile_id(name);
    if base != DEFAULT_PROFILE_ID && !used.contains(&base) {
        return base;
    }
    for n in 2..=9999_u32 {
        let candidate = format!("{base}-{n}");
        if validate_profile_id(&candidate).is_ok() && !used.contains(&candidate) {
            return candidate;
        }
    }
    format!("p{}", Utc::now().timestamp_millis())
}

fn decode_profile_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Profile> {
    let id: String = row.get(0)?;
    let name: String = row.get(1)?;
    let color: String = row.get(2)?;
    let is_default: i64 = row.get(3)?;
    let repo_rules_json: String = row.get(4)?;
    let folder_rules_json: String = row.get(5)?;
    let agents_json: String = row.get(6)?;
    let browser_partition: String = row.get(7)?;
    let created_at: String = row.get(8)?;
    let updated_at: String = row.get(9)?;
    let primary_bot_host_id: Option<String> = row.get(10)?;
    let raw_epoch: i64 = row.get(11)?;
    Ok(Profile {
        repo_rules: serde_json::from_str(&repo_rules_json).unwrap_or_default(),
        folder_rules: serde_json::from_str(&folder_rules_json).unwrap_or_default(),
        agents: serde_json::from_str(&agents_json).unwrap_or_default(),
        browser_partition: if browser_partition.is_empty() {
            browser_partition_for(&id)
        } else {
            browser_partition
        },
        primary_bot_host_id: primary_bot_host_id.filter(|s| !s.trim().is_empty()),
        bot_lease_epoch: u64::try_from(raw_epoch).unwrap_or(0),
        id,
        name,
        color,
        is_default: is_default != 0,
        created_at,
        updated_at,
    })
}

impl Database {
    /// Lists all unified profiles ordered with the default profile first, then by name.
    ///
    /// # Errors
    /// Returns [`Error`] if querying fails.
    pub fn list_profiles(&self) -> Result<Vec<Profile>, Error> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, color, is_default, repo_rules_json, folder_rules_json, agents_json, browser_partition, created_at, updated_at, primary_bot_host_id, bot_lease_epoch
             FROM profiles
             ORDER BY is_default DESC, name COLLATE NOCASE ASC, id ASC",
        )?;
        let rows = stmt.query_map([], decode_profile_row)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Error::from)
    }

    /// Looks up a unified profile by ID.
    ///
    /// # Errors
    /// Returns [`Error`] if querying fails.
    pub fn get_profile(&self, id: &str) -> Result<Option<Profile>, Error> {
        self.conn
            .query_row(
                "SELECT id, name, color, is_default, repo_rules_json, folder_rules_json, agents_json, browser_partition, created_at, updated_at, primary_bot_host_id, bot_lease_epoch
                 FROM profiles WHERE id = ?1",
                [id],
                decode_profile_row,
            )
            .optional()
            .map_err(Error::from)
    }

    /// Returns the built-in default (`Personal`) profile.
    ///
    /// # Errors
    /// Returns [`Error`] if querying fails or no default profile exists.
    pub fn default_profile(&self) -> Result<Profile, Error> {
        if let Some(p) = self
            .conn
            .query_row(
                "SELECT id, name, color, is_default, repo_rules_json, folder_rules_json, agents_json, browser_partition, created_at, updated_at, primary_bot_host_id, bot_lease_epoch
                 FROM profiles WHERE is_default = 1 OR id = ?1 ORDER BY is_default DESC LIMIT 1",
                [DEFAULT_PROFILE_ID],
                decode_profile_row,
            )
            .optional()?
        {
            return Ok(p);
        }
        Err(Error::InvalidInput(
            "Default profile is missing.".to_owned(),
        ))
    }

    /// Creates or updates a unified profile.
    ///
    /// # Errors
    /// Returns [`Error`] on invalid profile ID, color, empty name, invalid default flag, or SQLite failure.
    pub fn save_profile(&self, profile: &Profile) -> Result<Profile, Error> {
        validate_profile_id(&profile.id).map_err(Error::InvalidInput)?;
        let name = profile.name.trim();
        if name.is_empty() {
            return Err(Error::InvalidInput(
                "Profile name cannot be empty.".to_owned(),
            ));
        }
        let color = validate_profile_color(&profile.color).map_err(Error::InvalidInput)?;
        if profile.id == DEFAULT_PROFILE_ID && !profile.is_default {
            return Err(Error::InvalidInput(
                "The built-in default profile cannot be unmarked as default.".to_owned(),
            ));
        }
        if profile.id != DEFAULT_PROFILE_ID && profile.is_default {
            return Err(Error::InvalidInput(
                "Only the built-in Personal profile can be marked default.".to_owned(),
            ));
        }

        let existing = self.get_profile(&profile.id)?;
        let now = Utc::now().to_rfc3339();
        let created_at = existing
            .as_ref()
            .map(|p| p.created_at.clone())
            .filter(|ts| !ts.trim().is_empty())
            .or_else(|| (!profile.created_at.trim().is_empty()).then(|| profile.created_at.clone()))
            .unwrap_or_else(|| now.clone());
        let primary_bot_host_id = profile
            .primary_bot_host_id
            .clone()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                existing
                    .as_ref()
                    .and_then(|p| p.primary_bot_host_id.clone())
            });
        let bot_lease_epoch = profile
            .bot_lease_epoch
            .max(existing.as_ref().map_or(0, |p| p.bot_lease_epoch));
        let saved = Profile {
            id: profile.id.clone(),
            name: name.to_owned(),
            color,
            is_default: profile.id == DEFAULT_PROFILE_ID,
            repo_rules: profile
                .repo_rules
                .iter()
                .map(|r| r.trim().to_owned())
                .filter(|r| !r.is_empty())
                .collect(),
            folder_rules: profile
                .folder_rules
                .iter()
                .map(|r| r.trim().to_owned())
                .filter(|r| !r.is_empty())
                .collect(),
            agents: profile.agents.clone(),
            browser_partition: browser_partition_for(&profile.id),
            primary_bot_host_id,
            bot_lease_epoch,
            created_at,
            updated_at: now,
        };
        let epoch_i64 = i64::try_from(saved.bot_lease_epoch).unwrap_or(i64::MAX);
        self.conn.execute(
            "INSERT INTO profiles
                (id, name, color, is_default, repo_rules_json, folder_rules_json, agents_json, browser_partition, created_at, updated_at, primary_bot_host_id, bot_lease_epoch)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                color = excluded.color,
                is_default = excluded.is_default,
                repo_rules_json = excluded.repo_rules_json,
                folder_rules_json = excluded.folder_rules_json,
                agents_json = excluded.agents_json,
                browser_partition = excluded.browser_partition,
                updated_at = excluded.updated_at,
                primary_bot_host_id = excluded.primary_bot_host_id,
                bot_lease_epoch = MAX(profiles.bot_lease_epoch, excluded.bot_lease_epoch)",
            params![
                saved.id,
                saved.name,
                saved.color,
                if saved.is_default { 1_i64 } else { 0_i64 },
                serde_json::to_string(&saved.repo_rules)?,
                serde_json::to_string(&saved.folder_rules)?,
                serde_json::to_string(&saved.agents)?,
                saved.browser_partition,
                saved.created_at,
                saved.updated_at,
                saved.primary_bot_host_id,
                epoch_i64,
            ],
        )?;
        Ok(saved)
    }

    /// Updates a profile's bot lease holder and monotonic epoch unless a newer epoch is stored.
    ///
    /// Returns `true` when a row was updated (`bot_lease_epoch` is strictly or equally monotonic).
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite failure.
    pub fn update_profile_bot_lease(
        &self,
        profile_id: &str,
        primary_bot_host_id: Option<&str>,
        bot_lease_epoch: u64,
    ) -> Result<bool, Error> {
        let epoch_i64 = i64::try_from(bot_lease_epoch).unwrap_or(i64::MAX);
        let now = Utc::now().to_rfc3339();
        let host = primary_bot_host_id.map(str::trim).filter(|s| !s.is_empty());
        let changed = self.conn.execute(
            "UPDATE profiles
             SET primary_bot_host_id = ?2,
                 bot_lease_epoch = ?3,
                 updated_at = ?4
             WHERE id = ?1 AND bot_lease_epoch <= ?3",
            params![profile_id, host, epoch_i64, now],
        )?;
        Ok(changed > 0)
    }

    /// Deletes a non-default profile, removes its profile-scoped preferences, and reassigns its
    /// conversations back to `default`.
    ///
    /// # Errors
    /// Returns [`Error::InvalidInput`] if attempting to delete the default profile, or [`Error`] on DB failure.
    pub fn delete_profile(&mut self, id: &str) -> Result<bool, Error> {
        if id == DEFAULT_PROFILE_ID {
            return Err(Error::InvalidInput(
                "Cannot delete the built-in default Personal profile.".to_owned(),
            ));
        }
        let tx = self.conn.transaction()?;
        let is_default: Option<i64> = tx
            .query_row(
                "SELECT is_default FROM profiles WHERE id = ?1",
                [id],
                |row| row.get(0),
            )
            .optional()?;
        let Some(flag) = is_default else {
            return Ok(false);
        };
        if flag != 0 {
            return Err(Error::InvalidInput(
                "Cannot delete the default profile.".to_owned(),
            ));
        }

        tx.execute(
            "DELETE FROM desktop_preferences WHERE key LIKE ?1",
            [format!("profile:{id}:%")],
        )?;
        tx.execute(
            "DELETE FROM desktop_preferences WHERE key LIKE 'conversation_profile:%' AND value = ?1",
            [id],
        )?;
        tx.execute(
            "UPDATE conversation_member SET profile_id = ?1 WHERE profile_id = ?2",
            params![DEFAULT_PROFILE_ID, id],
        )?;
        tx.execute(
            "UPDATE session SET profile_id = ?1 WHERE profile_id = ?2",
            params![DEFAULT_PROFILE_ID, id],
        )?;
        tx.execute(
            "UPDATE desktop_preferences SET value = ?1 WHERE key = ?2 AND value = ?3",
            params![DEFAULT_PROFILE_ID, ACTIVE_PROFILE_PREF_KEY, id],
        )?;
        tx.execute("DELETE FROM profiles WHERE id = ?1", [id])?;
        tx.commit()?;
        Ok(true)
    }

    /// Generates a unique valid slug identifier for a display name not yet present in `profiles`.
    ///
    /// # Errors
    /// Returns [`Error`] if querying fails.
    pub fn allocate_profile_id(&self, name: &str) -> Result<String, Error> {
        let used: HashSet<String> = self.list_profiles()?.into_iter().map(|p| p.id).collect();
        Ok(unique_slug(name, &used))
    }

    /// Returns the currently selected UI profile ID, falling back to `default` if absent.
    ///
    /// # Errors
    /// Returns [`Error`] if querying fails.
    pub fn active_profile_id(&self) -> Result<String, Error> {
        if let Some(id) = self.conn_query_pref(ACTIVE_PROFILE_PREF_KEY)?
            && self.get_profile(&id)?.is_some()
        {
            return Ok(id);
        }
        Ok(DEFAULT_PROFILE_ID.to_owned())
    }

    /// Sets the currently active UI profile ID (must reference an existing profile).
    ///
    /// # Errors
    /// Returns [`Error::InvalidInput`] if the profile does not exist.
    pub fn set_active_profile_id(&self, id: &str) -> Result<(), Error> {
        if self.get_profile(id)?.is_none() {
            return Err(Error::InvalidInput(format!(
                "Profile '{id}' does not exist."
            )));
        }
        self.conn_execute_pref(ACTIVE_PROFILE_PREF_KEY, id)
    }

    /// Reads a preference scoped to `profile_id`, failing closed for non-default profiles.
    ///
    /// Only when `profile_id == "default"` does this check the legacy global `scope` key if the
    /// namespaced key is missing.
    ///
    /// # Errors
    /// Returns [`Error`] if querying fails.
    pub fn get_profile_pref(&self, profile_id: &str, scope: &str) -> Result<Option<String>, Error> {
        if let Some(val) = self.conn_query_pref(&pref_key(profile_id, scope))? {
            return Ok(Some(val));
        }
        if profile_id == DEFAULT_PROFILE_ID {
            return self.conn_query_pref(scope);
        }
        Ok(None)
    }

    /// Writes a preference scoped to `profile_id`, mirroring legacy global key for `"default"`.
    ///
    /// # Errors
    /// Returns [`Error`] if persistence fails.
    pub fn set_profile_pref(
        &self,
        profile_id: &str,
        scope: &str,
        value: &str,
    ) -> Result<(), Error> {
        self.conn_execute_pref(&pref_key(profile_id, scope), value)?;
        if profile_id == DEFAULT_PROFILE_ID {
            self.conn_execute_pref(scope, value)?;
        }
        Ok(())
    }

    /// Deletes a preference scoped to `profile_id`, clearing legacy global key for `"default"`.
    ///
    /// # Errors
    /// Returns [`Error`] if deletion fails.
    pub fn delete_profile_pref(&self, profile_id: &str, scope: &str) -> Result<(), Error> {
        self.conn_delete_pref(&pref_key(profile_id, scope))?;
        if profile_id == DEFAULT_PROFILE_ID {
            self.conn_delete_pref(scope)?;
        }
        Ok(())
    }

    /// Copies the listed preference scopes from `from_id` into `to_id`.
    ///
    /// # Errors
    /// Returns [`Error`] on read or write failure.
    pub fn copy_profile_prefs(
        &self,
        from_id: &str,
        to_id: &str,
        scopes: &[&str],
    ) -> Result<(), Error> {
        for scope in scopes {
            if let Some(value) = self.get_profile_pref(from_id, scope)? {
                self.set_profile_pref(to_id, scope, &value)?;
            }
        }
        Ok(())
    }

    /// Reads non-secret Slack notification settings for `profile_id` (fail closed).
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite query failure.
    pub fn get_slack_settings_for_profile(&self, profile_id: &str) -> Result<SlackSettings, Error> {
        let raw = self.get_profile_pref(profile_id, "slack_settings")?;
        Ok(raw
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default())
    }

    /// Saves non-secret Slack notification settings for `profile_id`.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite write or serialization failure.
    pub fn save_slack_settings_for_profile(
        &self,
        profile_id: &str,
        settings: &SlackSettings,
    ) -> Result<(), Error> {
        let encoded = serde_json::to_string(settings)?;
        self.set_profile_pref(profile_id, "slack_settings", &encoded)
    }

    /// Clears saved Slack notification settings for `profile_id`.
    ///
    /// # Errors
    /// Returns [`Error`] if deletion fails.
    pub fn clear_slack_settings_for_profile(&self, profile_id: &str) -> Result<(), Error> {
        self.delete_profile_pref(profile_id, "slack_settings")
    }

    /// Returns the effective profile ID bound to a conversation or session, falling back to `default`.
    ///
    /// # Errors
    /// Returns [`Error`] if querying fails.
    pub fn resolved_conversation_profile_id(&self, id: &str) -> Result<String, Error> {
        if let Some(explicit) = self.conversation_profile(id)? {
            return Ok(explicit);
        }
        let root = self.conversation_id(id)?;
        if let Some(pid) = self
            .conn
            .query_row(
                "SELECT profile_id FROM conversation_member WHERE conversation_id = ?1 LIMIT 1",
                [&root],
                |row| row.get::<_, String>(0),
            )
            .optional()?
            && !pid.trim().is_empty()
        {
            return Ok(pid);
        }
        if let Some(pid) = self
            .conn
            .query_row(
                "SELECT profile_id FROM session WHERE id = ?1",
                [id],
                |row| row.get::<_, String>(0),
            )
            .optional()?
            && !pid.trim().is_empty()
        {
            return Ok(pid);
        }
        Ok(DEFAULT_PROFILE_ID.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use noyce_core::ProviderProfile;
    use std::collections::BTreeMap;

    #[test]
    fn empty_database_starts_at_v19_with_default_personal_profile() {
        let db = Database::open_in_memory().expect("db");
        let profiles = db.list_profiles().expect("list");
        assert_eq!(profiles.len(), 1);
        assert_eq!(profiles[0].id, DEFAULT_PROFILE_ID);
        assert_eq!(profiles[0].name, "Personal");
        assert!(profiles[0].is_default);
        assert_eq!(db.active_profile_id().expect("active"), DEFAULT_PROFILE_ID);
    }

    #[test]
    fn migrates_from_pre_v19_schema_preserving_legacy_configs_and_bindings() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("legacy.db");

        // Build a pre-v19 DB without calling Database::open (so v19 isn't applied yet).
        {
            let conn = Connection::open(&path).expect("open raw");
            conn.execute_batch(
                r#"
                CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, applied_at TEXT NOT NULL);
                CREATE TABLE project (id TEXT PRIMARY KEY, canonical_key TEXT NOT NULL UNIQUE, repo_root TEXT NOT NULL, name TEXT NOT NULL, git_branch TEXT);
                CREATE TABLE session (id TEXT PRIMARY KEY, agent TEXT NOT NULL, surface TEXT NOT NULL, project_id TEXT NOT NULL, parent_session_id TEXT, model TEXT, title TEXT, state TEXT NOT NULL, pid INTEGER, started_at TEXT NOT NULL, last_event_at TEXT NOT NULL, cwd TEXT);
                CREATE TABLE usage_record (dedup_key TEXT PRIMARY KEY, session_id TEXT NOT NULL, timestamp TEXT NOT NULL, model TEXT NOT NULL, input_tokens INTEGER NOT NULL, output_tokens INTEGER NOT NULL, reasoning_tokens INTEGER NOT NULL, cache_read_tokens INTEGER NOT NULL, cache_write_5m_tokens INTEGER NOT NULL, cache_write_1h_tokens INTEGER NOT NULL, context_tokens INTEGER NOT NULL, context_window INTEGER, cost_usd REAL NOT NULL, cache_savings_usd REAL NOT NULL, cost_basis TEXT NOT NULL, pricing_version TEXT NOT NULL);
                CREATE TABLE activity_event (id INTEGER PRIMARY KEY AUTOINCREMENT, session_id TEXT NOT NULL, timestamp TEXT NOT NULL, kind TEXT NOT NULL, tool_name TEXT, summary_redacted TEXT, duration_ms INTEGER);
                CREATE TABLE quota_snapshot (id INTEGER PRIMARY KEY AUTOINCREMENT, provider TEXT NOT NULL, limit_id TEXT NOT NULL, window TEXT NOT NULL, used_pct REAL NOT NULL, resets_at TEXT, plan TEXT, basis TEXT NOT NULL, observed_at TEXT NOT NULL, origin TEXT NOT NULL DEFAULT '');
                CREATE TABLE quota_pool_member (provider TEXT NOT NULL, limit_id TEXT NOT NULL, member TEXT NOT NULL, PRIMARY KEY (provider, limit_id, member));
                CREATE TABLE source_file (file_path TEXT PRIMARY KEY, last_read_offset INTEGER NOT NULL, file_size INTEGER NOT NULL, fingerprint TEXT NOT NULL, last_ingested_at TEXT NOT NULL);
                CREATE TABLE user_profile (id TEXT PRIMARY KEY, username TEXT NOT NULL, display_name TEXT NOT NULL, openai_plan_usd REAL NOT NULL DEFAULT 20.0, claude_plan_usd REAL NOT NULL DEFAULT 20.0, google_plan_usd REAL NOT NULL DEFAULT 0.0, other_plan_usd REAL NOT NULL DEFAULT 0.0, updated_at TEXT NOT NULL);
                CREATE TABLE custom_model_pricing (model_pattern TEXT PRIMARY KEY, input_per_mtok_usd REAL NOT NULL, output_per_mtok_usd REAL NOT NULL, cache_read_per_mtok_usd REAL NOT NULL, updated_at TEXT NOT NULL);
                CREATE TABLE chat_event (event_id TEXT PRIMARY KEY, session_id TEXT NOT NULL, turn_index INTEGER NOT NULL, role TEXT NOT NULL, content TEXT NOT NULL, tool_name TEXT, status TEXT, created_at TEXT NOT NULL);
                CREATE TABLE conversation_member (host_id TEXT PRIMARY KEY, conversation_id TEXT NOT NULL, native_id TEXT UNIQUE, position INTEGER NOT NULL, needs_context INTEGER NOT NULL DEFAULT 0, agent TEXT, repo TEXT, requested_model TEXT);
                CREATE TABLE desktop_preferences (key TEXT PRIMARY KEY, value TEXT NOT NULL);
                CREATE TABLE automation_notice (id TEXT PRIMARY KEY, conversation_id TEXT NOT NULL, message TEXT NOT NULL, created_at INTEGER NOT NULL, notified INTEGER NOT NULL DEFAULT 0, pushed INTEGER NOT NULL DEFAULT 0, push_payload TEXT);
                INSERT INTO schema_migrations(version, applied_at) VALUES
                    (5, datetime('now')), (6, datetime('now')), (7, datetime('now')), (8, datetime('now')),
                    (9, datetime('now')), (10, datetime('now')), (12, datetime('now')), (14, datetime('now')),
                    (15, datetime('now')), (16, datetime('now')), (17, datetime('now')), (18, datetime('now'));
                INSERT INTO project VALUES ('p1', 'k1', '/repo/work', 'work', 'main');
                INSERT INTO session VALUES ('s-work', 'codex', 'cli', 'p1', NULL, NULL, NULL, 'idle', NULL, '2026-12-01T00:00:00Z', '2026-12-01T00:00:00Z', NULL);
                INSERT INTO conversation_member VALUES ('s-work', 'conv-work', 's-work', 0, 0, 'codex', '/repo/work', NULL);
                INSERT INTO desktop_preferences VALUES ('jira_config', '{"site_url":"https://personal.atlassian.net"}');
                INSERT INTO desktop_preferences VALUES ('conversation_profile:conv-work', 'work-codex');
                "#,
            )
            .expect("seed legacy");
            let legacy_profiles = serde_json::to_string(&vec![ProviderProfile {
                id: "work-codex".to_owned(),
                label: "Work Codex".to_owned(),
                agent: "codex".to_owned(),
                config_root: "/home/dev/.codex-work".to_owned(),
            }])
            .expect("json");
            conn.execute(
                "INSERT INTO desktop_preferences VALUES ('provider_profiles', ?1)",
                [legacy_profiles],
            )
            .expect("insert provider_profiles");
        }

        let mut db = Database::open(&path).expect("migrate to v19");
        let profiles = db.list_profiles().expect("list");
        assert_eq!(profiles.len(), 2);

        let migrated_work = db.get_profile("work-codex").expect("get").expect("present");
        assert_eq!(migrated_work.name, "Work Codex");
        assert_eq!(
            migrated_work.agent_config("codex").account_mode,
            AccountMode::CustomPath {
                path: "/home/dev/.codex-work".to_owned()
            }
        );

        // Legacy jira_config was copied into profile:default:jira_config.
        assert_eq!(
            db.get_profile_pref(DEFAULT_PROFILE_ID, "jira_config")
                .expect("default jira")
                .as_deref(),
            Some(r#"{"site_url":"https://personal.atlassian.net"}"#)
        );
        // Strictly fail closed on non-default profile.
        assert_eq!(
            db.get_profile_pref("work-codex", "jira_config")
                .expect("work jira"),
            None
        );

        // Conversation profile column was backfilled on conversation_member and session.
        assert_eq!(
            db.resolved_conversation_profile_id("conv-work")
                .expect("conv profile"),
            "work-codex"
        );
        let session_pid: String = db
            .conn
            .query_row(
                "SELECT profile_id FROM session WHERE id = 's-work'",
                [],
                |r| r.get(0),
            )
            .expect("session pid");
        assert_eq!(session_pid, "work-codex");

        // Re-running migration is idempotent.
        db.migrate().expect("idempotent migrate");
        assert_eq!(db.list_profiles().expect("list again").len(), 2);
    }

    #[test]
    fn enforces_fail_closed_prefs_delete_guard_and_reassignment() {
        let mut db = Database::open_in_memory().expect("db");
        assert!(db.delete_profile(DEFAULT_PROFILE_ID).is_err());

        let work = Profile {
            id: "work".to_owned(),
            name: "Work".to_owned(),
            color: "#10b981".to_owned(),
            is_default: false,
            repo_rules: vec!["github.com/acme/*".to_owned()],
            folder_rules: vec![],
            agents: BTreeMap::new(),
            browser_partition: browser_partition_for("work"),
            primary_bot_host_id: None,
            bot_lease_epoch: 0,
            created_at: String::new(),
            updated_at: String::new(),
        };
        db.save_profile(&work).expect("save work");
        db.set_profile_pref(
            DEFAULT_PROFILE_ID,
            "jira_config",
            r#"{"site_url":"https://p.atlassian.net"}"#,
        )
        .expect("set default");
        assert_eq!(
            db.get_profile_pref("work", "jira_config").expect("work"),
            None
        );

        db.save_conversation_launch("h1", "claude-code", "/repo", None)
            .expect("launch");
        db.save_conversation_profile("h1", "work").expect("bind");
        db.set_active_profile_id("work").expect("activate");
        assert_eq!(
            db.resolved_conversation_profile_id("h1").expect("resolved"),
            "work"
        );

        assert!(db.delete_profile("work").expect("delete work"));
        assert_eq!(
            db.active_profile_id().expect("reset active"),
            DEFAULT_PROFILE_ID
        );
        assert_eq!(
            db.resolved_conversation_profile_id("h1")
                .expect("reassigned"),
            DEFAULT_PROFILE_ID
        );
    }

    #[test]
    fn v20_migration_and_monotonic_bot_lease_update() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("v19.db");
        {
            let legacy = Database::open(&path).expect("open");
            // Simulate a v19 database before v20 was applied by stripping v20 columns into a copy table.
            legacy
                .conn
                .execute_batch(
                    "BEGIN;
                     CREATE TABLE profiles_v19 (
                         id TEXT PRIMARY KEY, name TEXT NOT NULL, color TEXT NOT NULL,
                         is_default INTEGER NOT NULL DEFAULT 0, repo_rules_json TEXT NOT NULL DEFAULT '[]',
                         folder_rules_json TEXT NOT NULL DEFAULT '[]', agents_json TEXT NOT NULL DEFAULT '{}',
                         browser_partition TEXT NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL
                     );
                     INSERT INTO profiles_v19 SELECT id, name, color, is_default, repo_rules_json, folder_rules_json, agents_json, browser_partition, created_at, updated_at FROM profiles;
                     DROP TABLE profiles;
                     ALTER TABLE profiles_v19 RENAME TO profiles;
                     DELETE FROM schema_migrations WHERE version = 20;
                     COMMIT;",
                )
                .expect("downgrade to v19");
            legacy
                .conn
                .execute(
                    "INSERT INTO profiles (id, name, color, is_default, repo_rules_json, folder_rules_json, agents_json, browser_partition, created_at, updated_at)
                     VALUES ('work', 'Work', '#10b981', 0, '[]', '[]', '{}', 'persist:noyce-profile-work', '2026-12-01T00:00:00Z', '2026-12-01T00:00:00Z')",
                    [],
                )
                .expect("insert v19 row");
        }

        let db = Database::open(&path).expect("upgrade to v20");
        let work = db.get_profile("work").expect("get").expect("present");
        assert_eq!(work.primary_bot_host_id, None);
        assert_eq!(work.bot_lease_epoch, 0);

        // Monotonic lease update succeeds and ignores stale epochs.
        assert!(
            db.update_profile_bot_lease("work", Some("m-vm-1"), 2)
                .expect("bump 2")
        );
        assert!(
            !db.update_profile_bot_lease("work", Some("m-old"), 1)
                .expect("stale 1 ignored")
        );
        let refreshed = db.get_profile("work").expect("get").expect("present");
        assert_eq!(refreshed.primary_bot_host_id.as_deref(), Some("m-vm-1"));
        assert_eq!(refreshed.bot_lease_epoch, 2);

        // save_profile with default/empty lease fields preserves existing lease epoch and host.
        let mut edited = refreshed.clone();
        edited.name = "Work Updated".to_owned();
        edited.primary_bot_host_id = None;
        edited.bot_lease_epoch = 0;
        let saved = db.save_profile(&edited).expect("save_profile");
        assert_eq!(saved.primary_bot_host_id.as_deref(), Some("m-vm-1"));
        assert_eq!(saved.bot_lease_epoch, 2);
    }
}

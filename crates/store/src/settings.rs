//! User profile, routing policy, update and feature settings.

use super::*;

/// User profile with per-provider active subscription plans.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct UserProfile {
    /// Unique user identifier.
    pub id: String,
    /// User handle.
    pub username: String,
    /// Display name shown in UI.
    pub display_name: String,
    /// Monthly plan price for OpenAI tools (Codex).
    pub openai_plan_usd: f64,
    /// Monthly plan price for Anthropic tools (Claude Code).
    pub claude_plan_usd: f64,
    /// Monthly plan price for Google tools (Antigravity).
    pub google_plan_usd: f64,
    /// Monthly plan price for other tools.
    pub other_plan_usd: f64,
    /// ISO timestamp of last update.
    pub updated_at: String,
}

impl Default for UserProfile {
    fn default() -> Self {
        Self {
            id: "local_user".to_owned(),
            username: "developer".to_owned(),
            display_name: "Local Developer".to_owned(),
            openai_plan_usd: 20.0,
            claude_plan_usd: 20.0,
            google_plan_usd: 0.0,
            other_plan_usd: 0.0,
            updated_at: Utc::now().to_rfc3339(),
        }
    }
}

/// What a person prepared for the agent a chat goes to next. The fields are named as the console
/// sends them.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(default)]
pub struct PendingHandoff {
    /// A summary they wrote or an agent wrote for them.
    pub handoff_summary: Option<String>,
    /// What they want done next.
    pub handoff_goal: Option<String>,
    /// The brief as they edited it, sent instead of Noyce's own.
    pub handoff_brief: Option<String>,
}

impl PendingHandoff {
    /// Whether there is nothing to save.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self == &Self::default()
    }
}

impl Database {
    /// Loads locally stored, unsent review comments for a session.
    ///
    /// # Errors
    /// Returns an error if SQLite or the stored JSON cannot be read.
    pub fn review_drafts(&self, session: &str) -> Result<serde_json::Value, Error> {
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM desktop_preferences WHERE key=?1",
                [format!("review_drafts:{session}")],
                |row| row.get(0),
            )
            .optional()?;
        raw.map_or_else(
            || Ok(serde_json::json!([])),
            |value| Ok(serde_json::from_str(&value)?),
        )
    }

    /// Replaces drafts only if the caller still holds the current snapshot.
    ///
    /// # Errors
    /// Returns an error if the transaction or JSON serialization fails.
    pub fn replace_review_drafts(
        &self,
        session: &str,
        expected: &serde_json::Value,
        comments: &serde_json::Value,
    ) -> Result<bool, Error> {
        let tx = self.conn.unchecked_transaction()?;
        if &self.review_drafts(session)? != expected {
            return Ok(false);
        }
        let key = format!("review_drafts:{session}");
        if comments.as_array().is_some_and(Vec::is_empty) {
            tx.execute("DELETE FROM desktop_preferences WHERE key=?1", [key])?;
        } else {
            tx.execute(
                "INSERT INTO desktop_preferences(key,value) VALUES (?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                [key, serde_json::to_string(comments)?],
            )?;
        }
        tx.commit()?;
        Ok(true)
    }

    /// Loads local generic CLI profiles.
    ///
    /// # Errors
    /// Returns a storage or JSON error.
    pub fn generic_cli_profiles(&self) -> Result<Vec<serde_json::Value>, Error> {
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM desktop_preferences WHERE key='generic_cli_profiles'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        raw.map_or_else(|| Ok(Vec::new()), |raw| Ok(serde_json::from_str(&raw)?))
    }

    /// Saves local generic CLI profiles.
    ///
    /// # Errors
    /// Returns a storage or JSON error.
    pub fn save_generic_cli_profiles(&self, profiles: &[serde_json::Value]) -> Result<(), Error> {
        self.conn.execute(
            "INSERT INTO desktop_preferences(key,value) VALUES ('generic_cli_profiles',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            [serde_json::to_string(profiles)?],
        )?;
        Ok(())
    }

    /// First-run setup progress (which step, which agents and project were picked), or `None`
    /// when setup never ran on this desktop.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite query failure or unreadable JSON.
    pub fn onboarding_state(&self) -> Result<Option<serde_json::Value>, Error> {
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM desktop_preferences WHERE key='onboarding_state'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        raw.map(|text| serde_json::from_str(&text).map_err(Error::from))
            .transpose()
    }

    /// Saves first-run setup progress.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite write or serialization failure.
    pub fn save_onboarding_state(&self, value: &serde_json::Value) -> Result<(), Error> {
        self.conn.execute(
            "INSERT INTO desktop_preferences(key,value) VALUES ('onboarding_state',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            [serde_json::to_string(value)?],
        )?;
        Ok(())
    }

    /// True when Noyce itself has been used here: a chat started from Noyce, a project saved,
    /// archived or given a trust level, or a chat renamed, hidden or queued. History read from the
    /// agents' own logs does not count, so a new user with Claude Code or Codex history still
    /// gets first-run setup.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite query failure.
    pub fn has_noyce_history(&self) -> Result<bool, Error> {
        const TABLES: [&str; 6] = [
            "conversation_member",
            "archived_project",
            "hidden_conversation",
            "conversation_presentation",
            "queued_message",
            "scheduled_message",
        ];
        for table in TABLES {
            let exists: bool = self.conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
                [table],
                |row| row.get(0),
            )?;
            if exists
                && self.conn.query_row(
                    &format!("SELECT EXISTS(SELECT 1 FROM {table})"),
                    [],
                    |row| row.get::<_, bool>(0),
                )?
            {
                return Ok(true);
            }
        }
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM desktop_preferences WHERE key IN ('project_trust','trusted_projects') AND value NOT IN ('','[]','{}','null'))",
            [],
            |row| row.get::<_, bool>(0),
        )?)
    }

    /// Reads metadata-only quota notification episodes.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite query failure.
    pub fn quota_notification_checkpoint(&self) -> Result<serde_json::Value, Error> {
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM desktop_preferences WHERE key='quota_notification_checkpoint'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        Ok(raw
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default())
    }

    /// Saves quota warning episodes without conversation or terminal content.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite write or serialization failure.
    pub fn save_quota_notification_checkpoint(
        &self,
        value: &serde_json::Value,
    ) -> Result<(), Error> {
        self.conn.execute("INSERT INTO desktop_preferences(key,value) VALUES ('quota_notification_checkpoint',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value", [serde_json::to_string(value)?])?;
        Ok(())
    }

    /// Lists explicitly trusted canonical workspace paths, stored locally only.
    ///
    /// # Errors
    /// Returns [`Error`] on storage or invalid preference data.
    pub fn trusted_projects(&self) -> Result<Vec<String>, Error> {
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM desktop_preferences WHERE key = 'trusted_projects'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        raw.map_or_else(|| Ok(Vec::new()), |value| Ok(serde_json::from_str(&value)?))
    }

    /// Remembers or revokes one exact canonical workspace path.
    ///
    /// # Errors
    /// Returns [`Error`] on storage or invalid preference data.
    pub fn set_project_trusted(&self, path: &str, trusted: bool) -> Result<(), Error> {
        let mut paths = self.trusted_projects()?;
        paths.retain(|held| held != path);
        if trusted {
            paths.push(path.to_owned());
        }
        self.conn.execute(
            "INSERT INTO desktop_preferences(key,value) VALUES ('trusted_projects',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            [serde_json::to_string(&paths)?],
        )?;
        Ok(())
    }

    /// The shell a project's new workspace terminals start, by workspace path. Local only.
    ///
    /// # Errors
    /// Returns [`Error`] on storage or invalid preference data.
    pub fn terminal_shell_default(&self, path: &str) -> Result<Option<String>, Error> {
        Ok(self.terminal_shell_defaults()?.remove(path))
    }

    fn terminal_shell_defaults(&self) -> Result<std::collections::BTreeMap<String, String>, Error> {
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM desktop_preferences WHERE key = 'terminal_shell_defaults'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        raw.map_or_else(
            || Ok(std::collections::BTreeMap::new()),
            |value| Ok(serde_json::from_str(&value)?),
        )
    }

    /// Sets (or with `None` clears) the shell a project's new workspace terminals start.
    ///
    /// # Errors
    /// Returns [`Error`] on storage or invalid preference data.
    pub fn set_terminal_shell_default(&self, path: &str, shell: Option<&str>) -> Result<(), Error> {
        let mut defaults = self.terminal_shell_defaults()?;
        match shell {
            Some(shell) => defaults.insert(path.to_owned(), shell.to_owned()),
            None => defaults.remove(path),
        };
        self.conn.execute(
            "INSERT INTO desktop_preferences(key,value) VALUES ('terminal_shell_defaults',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            [serde_json::to_string(&defaults)?],
        )?;
        Ok(())
    }

    /// Returns the current global routing and failover policy.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite failure.
    pub fn get_routing_policy(&self) -> Result<RoutingPolicy, Error> {
        let cfg = self.get_context_relay_config()?;
        Ok(match cfg.policy.as_str() {
            "auto" | "automatic" => RoutingPolicy::Automatic,
            "deny_cross_provider" => RoutingPolicy::DenyCrossProvider,
            _ => RoutingPolicy::AskFirst,
        })
    }

    /// The user's fallback order of providers, most preferred first (empty when unset).
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite query failure.
    pub fn get_fallback_order(&self) -> Result<Vec<String>, Error> {
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM desktop_preferences WHERE key = 'fallback_order'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        Ok(raw
            .and_then(|v| serde_json::from_str(&v).ok())
            .unwrap_or_default())
    }

    /// Saves the fallback order of providers.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite write failure.
    pub fn save_fallback_order(&self, order: &[String]) -> Result<(), Error> {
        self.conn.execute(
            "INSERT INTO desktop_preferences(key,value) VALUES ('fallback_order',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            [serde_json::to_string(order)?],
        )?;
        Ok(())
    }

    /// The model to switch to for each agent (`claude-code`, `codex`, `antigravity`), when the
    /// user picked one; agents without an entry use their default.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite query failure.
    pub fn get_fallback_models(&self) -> Result<std::collections::BTreeMap<String, String>, Error> {
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM desktop_preferences WHERE key = 'fallback_models'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        Ok(raw
            .and_then(|v| serde_json::from_str(&v).ok())
            .unwrap_or_default())
    }

    /// Saves the model to switch to for each agent.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite write failure.
    pub fn save_fallback_models(
        &self,
        models: &std::collections::BTreeMap<String, String>,
    ) -> Result<(), Error> {
        self.conn.execute(
            "INSERT INTO desktop_preferences(key,value) VALUES ('fallback_models',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            [serde_json::to_string(models)?],
        )?;
        Ok(())
    }

    /// Sets and saves the global routing and failover policy.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite failure.
    pub fn save_routing_policy(&self, policy: RoutingPolicy) -> Result<(), Error> {
        let mut cfg = self.get_context_relay_config().unwrap_or_default();
        cfg.policy = policy.as_str().to_owned();
        cfg.updated_at = Utc::now().to_rfc3339();
        self.save_context_relay_config(&cfg)
    }

    /// Returns how Noyce summarizes the middle of long chats on cross-agent handoff.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite query failure.
    pub fn get_handoff_summary_mode(
        &self,
    ) -> Result<noyce_core::handoff::HandoffSummaryMode, Error> {
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM desktop_preferences WHERE key = 'handoff_summary_mode'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        Ok(raw
            .as_deref()
            .and_then(noyce_core::handoff::HandoffSummaryMode::parse_mode)
            .unwrap_or_default())
    }

    /// Saves how Noyce summarizes the middle of long chats on cross-agent handoff.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite write failure.
    pub fn save_handoff_summary_mode(
        &self,
        mode: noyce_core::handoff::HandoffSummaryMode,
    ) -> Result<(), Error> {
        self.conn.execute(
            "INSERT INTO desktop_preferences(key,value) VALUES ('handoff_summary_mode',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            [mode.as_str()],
        )?;
        Ok(())
    }

    /// The handoff brief's size in tokens, when the person chose one.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite query failure.
    pub fn handoff_brief_budget(&self) -> Result<Option<u32>, Error> {
        Ok(self
            .conn_query_pref("handoff_brief_budget_tokens")?
            .and_then(|raw| raw.parse().ok()))
    }

    /// Saves the handoff brief's size in tokens, within the range a brief can have. `None` goes
    /// back to the default.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite write failure.
    pub fn save_handoff_brief_budget(&self, tokens: Option<u32>) -> Result<(), Error> {
        let range = noyce_core::ledger::BRIEF_TOKENS;
        let raw = tokens.map(|t| t.clamp(*range.start(), *range.end()).to_string());
        self.conn_execute_pref(
            "handoff_brief_budget_tokens",
            raw.as_deref().unwrap_or_default(),
        )
    }

    /// What the person prepared for the agent this chat goes to next, until it is delivered.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite query failure.
    pub fn pending_handoff(&self, id: &str) -> Result<PendingHandoff, Error> {
        let root = self.conversation_id(id)?;
        let read = |part: &str| {
            Ok::<_, Error>(
                self.conn_query_pref(&format!("{part}:{root}"))?
                    .filter(|text| !text.is_empty()),
            )
        };
        Ok(PendingHandoff {
            handoff_summary: read("handoff_summary")?,
            handoff_goal: read("handoff_goal")?,
            handoff_brief: read("handoff_brief")?,
        })
    }

    /// Saves what the person prepared, redacted and bounded, in place of what waited before.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite write failure.
    pub fn save_pending_handoff(&self, id: &str, pending: &PendingHandoff) -> Result<(), Error> {
        let root = self.conversation_id(id)?;
        for (part, text, max) in [
            ("handoff_summary", &pending.handoff_summary, 20_000),
            ("handoff_goal", &pending.handoff_goal, 500),
            ("handoff_brief", &pending.handoff_brief, 64_000),
        ] {
            let text =
                noyce_core::redact::redact_chat_content(text.as_deref().unwrap_or("").trim());
            let text: String = text.chars().take(max).collect();
            self.conn_execute_pref(&format!("{part}:{root}"), &text)?;
        }
        Ok(())
    }

    /// The last handoff of this chat as it was delivered, as JSON.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite query failure.
    pub fn delivered_handoff(&self, id: &str) -> Result<Option<String>, Error> {
        let root = self.conversation_id(id)?;
        self.conn_query_pref(&format!("handoff_delivered:{root}"))
    }

    /// Saves the last handoff of this chat, in place of the one before.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite write failure.
    pub fn save_delivered_handoff(&self, id: &str, json: &str) -> Result<(), Error> {
        let root = self.conversation_id(id)?;
        self.conn_execute_pref(&format!("handoff_delivered:{root}"), json)
    }

    /// Forgets what the person prepared, once it is delivered.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite write failure.
    pub fn clear_pending_handoff(&self, id: &str) -> Result<(), Error> {
        let root = self.conversation_id(id)?;
        self.conn.execute(
            "DELETE FROM desktop_preferences
             WHERE key IN ('handoff_summary:' || ?1, 'handoff_goal:' || ?1, 'handoff_brief:' || ?1)",
            [root],
        )?;
        Ok(())
    }

    /// Returns whether automatic background desktop update checks are enabled (default `true`).
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite query failure.
    pub fn get_auto_update_enabled(&self) -> Result<bool, Error> {
        let val: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM desktop_preferences WHERE key = 'auto_update_enabled'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        Ok(val.as_deref() != Some("0"))
    }

    /// Persists the opt-out automatic desktop update check preference.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite write failure.
    pub fn set_auto_update_enabled(&self, enabled: bool) -> Result<(), Error> {
        self.conn.execute(
            "INSERT INTO desktop_preferences(key, value) VALUES ('auto_update_enabled', ?1)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [if enabled { "1" } else { "0" }],
        )?;
        Ok(())
    }

    /// Returns the E3 feature toggles, or their defaults (all on) when the person has not
    /// changed them.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite query failure.
    pub fn get_feature_toggles(&self) -> Result<noyce_core::FeatureToggles, Error> {
        let val: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM desktop_preferences WHERE key = 'feature_toggles'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        Ok(val
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default())
    }

    /// Returns the retention and backfill settings, or their defaults when none were saved.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite query failure.
    pub fn get_user_settings(&self) -> Result<noyce_core::UserSettings, Error> {
        Ok(self
            .conn_query_pref("user_settings")?
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default())
    }

    /// Persists the retention and backfill settings in `desktop_preferences`.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite write or JSON serialization failure.
    pub fn set_user_settings(&self, settings: &noyce_core::UserSettings) -> Result<(), Error> {
        self.conn_execute_pref("user_settings", &serde_json::to_string(settings)?)
    }

    /// Persists the E3 feature toggles in `desktop_preferences`.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite write or JSON serialization failure.
    pub fn set_feature_toggles(&self, toggles: &noyce_core::FeatureToggles) -> Result<(), Error> {
        let json = serde_json::to_string(toggles)?;
        self.conn.execute(
            "INSERT INTO desktop_preferences(key, value) VALUES ('feature_toggles', ?1)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [json],
        )?;
        Ok(())
    }

    /// Queries the local user profile and preferences.
    ///
    /// # Errors
    /// Returns [`Error`] if query execution fails.
    pub fn get_user_profile(&self) -> Result<UserProfile, Error> {
        let mut stmt = self.conn.prepare(
            r#"
            SELECT id, username, display_name, openai_plan_usd, claude_plan_usd, google_plan_usd, other_plan_usd, updated_at
            FROM user_profile
            WHERE id = 'local_user'
            LIMIT 1
            "#,
        )?;
        let res = stmt
            .query_row([], |row| {
                Ok(UserProfile {
                    id: row.get(0)?,
                    username: row.get(1)?,
                    display_name: row.get(2)?,
                    openai_plan_usd: row.get(3)?,
                    claude_plan_usd: row.get(4)?,
                    google_plan_usd: row.get(5)?,
                    other_plan_usd: row.get(6)?,
                    updated_at: row.get(7)?,
                })
            })
            .optional()?;

        Ok(res.unwrap_or_default())
    }

    /// Updates or inserts the local user profile and plan settings.
    ///
    /// # Errors
    /// Returns [`Error`] if database update fails.
    pub fn update_user_profile(&self, p: &UserProfile) -> Result<(), Error> {
        let mut stmt = self.conn.prepare(
            r#"
            INSERT INTO user_profile (id, username, display_name, openai_plan_usd, claude_plan_usd, google_plan_usd, other_plan_usd, updated_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
            ON CONFLICT(id) DO UPDATE SET
                username = excluded.username,
                display_name = excluded.display_name,
                openai_plan_usd = excluded.openai_plan_usd,
                claude_plan_usd = excluded.claude_plan_usd,
                google_plan_usd = excluded.google_plan_usd,
                other_plan_usd = excluded.other_plan_usd,
                updated_at = excluded.updated_at
            "#,
        )?;
        stmt.execute(params![
            "local_user",
            p.username,
            p.display_name,
            p.openai_plan_usd,
            p.claude_plan_usd,
            p.google_plan_usd,
            p.other_plan_usd,
            Utc::now().to_rfc3339()
        ])?;
        Ok(())
    }

    /// Lists all saved provider account profiles.
    ///
    /// # Errors
    /// Returns [`Error`] if querying or decoding fails.
    pub fn list_provider_profiles(&self) -> Result<Vec<noyce_core::ProviderProfile>, Error> {
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM desktop_preferences WHERE key = 'provider_profiles'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        match raw {
            Some(json) => Ok(serde_json::from_str(&json)?),
            None => Ok(Vec::new()),
        }
    }

    /// Looks up a single provider account profile by ID.
    ///
    /// # Errors
    /// Returns [`Error`] if querying fails.
    pub fn get_provider_profile(
        &self,
        id: &str,
    ) -> Result<Option<noyce_core::ProviderProfile>, Error> {
        Ok(self
            .list_provider_profiles()?
            .into_iter()
            .find(|p| p.id == id))
    }

    /// Creates or updates a provider account profile.
    ///
    /// # Errors
    /// Returns [`Error`] if saving fails.
    pub fn save_provider_profile(
        &self,
        profile: noyce_core::ProviderProfile,
    ) -> Result<noyce_core::ProviderProfile, Error> {
        let mut profiles = self.list_provider_profiles()?;
        if let Some(existing) = profiles.iter_mut().find(|p| p.id == profile.id) {
            *existing = profile.clone();
        } else {
            profiles.push(profile.clone());
        }
        let encoded = serde_json::to_string(&profiles)?;
        self.conn.execute(
            "INSERT INTO desktop_preferences(key, value) VALUES ('provider_profiles', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [encoded],
        )?;
        Ok(profile)
    }

    /// Deletes a provider account profile by ID. Returns `true` if a profile was removed.
    ///
    /// # Errors
    /// Returns [`Error`] if updating fails.
    pub fn delete_provider_profile(&self, id: &str) -> Result<bool, Error> {
        let mut profiles = self.list_provider_profiles()?;
        let before = profiles.len();
        profiles.retain(|p| p.id != id);
        if profiles.len() == before {
            return Ok(false);
        }
        let encoded = serde_json::to_string(&profiles)?;
        self.conn.execute(
            "INSERT INTO desktop_preferences(key, value) VALUES ('provider_profiles', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [encoded],
        )?;
        Ok(true)
    }

    /// Binds a conversation to a provider profile ID so resume preserves identity.
    ///
    /// # Errors
    /// Returns [`Error`] if persistence fails.
    pub fn save_conversation_profile(&self, id: &str, profile_id: &str) -> Result<(), Error> {
        let root = self.conversation_id(id)?;
        let key = format!("conversation_profile:{root}");
        self.conn.execute(
            "INSERT INTO desktop_preferences(key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [key, profile_id.to_owned()],
        )?;
        self.conn.execute(
            "UPDATE conversation_member SET profile_id = ?1 WHERE conversation_id = ?2",
            params![profile_id, &root],
        )?;
        self.conn.execute(
            "UPDATE session SET profile_id = ?1
             WHERE id = ?2 OR id = ?3 OR id IN (
                 SELECT native_id FROM conversation_member
                 WHERE conversation_id = ?3 AND native_id IS NOT NULL
             )",
            params![profile_id, id, &root],
        )?;
        Ok(())
    }

    /// Returns the provider profile ID bound to a conversation, if any.
    ///
    /// # Errors
    /// Returns [`Error`] if querying fails.
    pub fn conversation_profile(&self, id: &str) -> Result<Option<String>, Error> {
        let root = self.conversation_id(id)?;
        let key = format!("conversation_profile:{root}");
        self.conn
            .query_row(
                "SELECT value FROM desktop_preferences WHERE key = ?1",
                [key],
                |row| row.get(0),
            )
            .optional()
            .map_err(Error::from)
    }

    /// Reads a preference value by key.
    ///
    /// # Errors
    /// Returns [`Error`] if querying fails.
    pub fn conn_query_pref(&self, key: &str) -> Result<Option<String>, Error> {
        self.conn
            .query_row(
                "SELECT value FROM desktop_preferences WHERE key = ?1",
                [key],
                |row| row.get(0),
            )
            .optional()
            .map_err(Error::from)
    }

    /// Writes a preference value by key.
    ///
    /// # Errors
    /// Returns [`Error`] if persistence fails.
    pub fn conn_execute_pref(&self, key: &str, value: &str) -> Result<(), Error> {
        self.conn.execute(
            "INSERT INTO desktop_preferences(key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [key, value],
        )?;
        Ok(())
    }

    /// Deletes a preference value by key.
    ///
    /// # Errors
    /// Returns [`Error`] if deletion fails.
    pub fn conn_delete_pref(&self, key: &str) -> Result<(), Error> {
        self.conn
            .execute("DELETE FROM desktop_preferences WHERE key = ?1", [key])?;
        Ok(())
    }

    /// Reads non-secret Slack notification settings for the default profile.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite query failure.
    pub fn get_slack_settings(&self) -> Result<SlackSettings, Error> {
        self.get_slack_settings_for_profile(noyce_core::profiles::DEFAULT_PROFILE_ID)
    }

    /// Saves non-secret Slack notification settings for the default profile.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite write or serialization failure.
    pub fn save_slack_settings(&self, settings: &SlackSettings) -> Result<(), Error> {
        self.save_slack_settings_for_profile(noyce_core::profiles::DEFAULT_PROFILE_ID, settings)
    }

    /// Clears saved Slack notification settings for the default profile.
    ///
    /// # Errors
    /// Returns [`Error`] if deletion fails.
    pub fn clear_slack_settings(&self) -> Result<(), Error> {
        self.clear_slack_settings_for_profile(noyce_core::profiles::DEFAULT_PROFILE_ID)
    }
}

/// Connection mode for Slack notifications.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlackMode {
    /// Slack Bot User OAuth Token (`xoxb-...`).
    #[default]
    BotToken,
    /// Slack Incoming Webhook URL.
    Webhook,
}

/// Reference to a Slack channel chosen by the user.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SlackChannelRef {
    /// Slack channel ID (e.g. `C0123456789`).
    pub id: String,
    /// Human-readable channel name without `#`.
    pub name: String,
}

/// Per-event notification toggles for Slack.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct SlackEvents {
    /// Notify when an agent finishes a turn or task.
    pub agent_finished: bool,
    /// Notify when an agent waits for user input or approval.
    pub agent_needs_input: bool,
    /// Notify when an agent encounters an error.
    pub agent_errored: bool,
    /// Notify when an agent opens or merges a pull request.
    pub pr_activity: bool,
}

impl Default for SlackEvents {
    fn default() -> Self {
        Self {
            agent_finished: true,
            agent_needs_input: true,
            agent_errored: true,
            pr_activity: true,
        }
    }
}

/// Non-secret Slack integration settings persisted in SQLite.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct SlackSettings {
    /// Whether Slack notifications are enabled.
    pub enabled: bool,
    /// Connection mode (`bot_token` or `webhook`).
    pub mode: SlackMode,
    /// Connected Slack workspace/team name (when known).
    pub workspace_name: Option<String>,
    /// Connected bot username (when using bot token mode).
    pub bot_user: Option<String>,
    /// Default channel for notifications (bot token mode).
    pub default_channel: Option<SlackChannelRef>,
    /// Per-project channel overrides keyed by project path or name.
    pub project_channels: std::collections::BTreeMap<String, SlackChannelRef>,
    /// Per-event notification toggles.
    pub events: SlackEvents,
}

#[cfg(test)]
mod project_trust_tests {
    use super::*;

    #[test]
    fn quota_warning_checkpoint_survives_database_reopen() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("notifications.db");
        let checkpoint =
            serde_json::json!({"claude:weekly":{"last_low_cycle":"2026-11-16T10:00:00Z"}});
        {
            let db = Database::open(&path).expect("database");
            assert!(db.quota_notification_checkpoint().expect("empty").is_null());
            db.save_quota_notification_checkpoint(&checkpoint)
                .expect("save");
        }
        let db = Database::open(&path).expect("reopen");
        assert_eq!(
            db.quota_notification_checkpoint().expect("load"),
            checkpoint
        );
    }

    #[test]
    fn project_trust_survives_reopen_and_revokes_exact_path_only() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("trust.db");
        {
            let db = Database::open(&path).expect("database");
            assert!(db.trusted_projects().expect("list").is_empty());
            db.set_project_trusted("project-a", true).expect("trust");
        }
        let db = Database::open(&path).expect("reopen");
        assert_eq!(db.trusted_projects().expect("list"), vec!["project-a"]);
        db.set_project_trusted("project-a/child", false)
            .expect("unrelated revoke");
        assert_eq!(db.trusted_projects().expect("list"), vec!["project-a"]);
        db.set_project_trusted("project-a", false).expect("revoke");
        assert!(db.trusted_projects().expect("list").is_empty());
    }

    #[test]
    fn terminal_shell_default_is_kept_per_project_and_clears() {
        let db = Database::open_in_memory().expect("db");
        assert_eq!(db.terminal_shell_default("a").expect("read"), None);
        db.set_terminal_shell_default("a", Some("cmd"))
            .expect("set");
        db.set_terminal_shell_default("b", Some("wsl:Ubuntu"))
            .expect("set");
        assert_eq!(
            db.terminal_shell_default("a").expect("read").as_deref(),
            Some("cmd")
        );
        db.set_terminal_shell_default("a", None).expect("clear");
        assert_eq!(db.terminal_shell_default("a").expect("read"), None);
        assert_eq!(
            db.terminal_shell_default("b").expect("read").as_deref(),
            Some("wsl:Ubuntu")
        );
    }
}

#[cfg(test)]
#[test]
fn review_drafts_are_session_scoped_and_reject_stale_writes() {
    let db = Database::open_in_memory().expect("database");
    let empty = serde_json::json!([]);
    let draft = serde_json::json!([{"id": "one"}]);
    assert!(db.replace_review_drafts("a", &empty, &draft).expect("save"));
    assert_eq!(db.review_drafts("a").expect("read"), draft);
    assert_eq!(db.review_drafts("b").expect("read"), empty);
    assert!(
        !db.replace_review_drafts("a", &empty, &empty)
            .expect("conflict")
    );
    assert!(
        db.replace_review_drafts("a", &draft, &empty)
            .expect("clear")
    );
    assert!(
        db.replace_review_drafts("a", &empty, &draft)
            .expect("save again")
    );
    db.delete_session_chat("a").expect("delete chat");
    assert_eq!(db.review_drafts("a").expect("read after deletion"), empty);
}

#[cfg(test)]
#[test]
fn onboarding_state_round_trips_and_only_noyce_use_marks_an_existing_install() {
    let db = Database::open_in_memory().expect("database");
    assert_eq!(db.onboarding_state().expect("read"), None);
    assert!(!db.has_noyce_history().expect("empty"));
    let state = serde_json::json!({"version": 1, "step": "project", "selected": ["claude"]});
    db.save_onboarding_state(&state).expect("save");
    assert_eq!(db.onboarding_state().expect("read"), Some(state));
    // Chats read from an agent's own logs are not Noyce use.
    db.conn
        .execute_batch(
            "INSERT INTO project(id, canonical_key, repo_root, name) VALUES ('p', 'p', '/code/p', 'p');
             INSERT INTO session(id,agent,surface,project_id,state,started_at,last_event_at) VALUES ('claude:1','claude','cli','p','idle','2026-12-01T00:00:00Z','2026-12-01T00:00:00Z');",
        )
        .expect("outside history");
    assert!(!db.has_noyce_history().expect("outside history only"));
    // A saved trust level is a saved project.
    db.conn
        .execute(
            "INSERT INTO desktop_preferences(key,value) VALUES ('project_trust','[{\"folder\":\"/code/p\",\"level\":\"edits\"}]')",
            [],
        )
        .expect("trust");
    assert!(db.has_noyce_history().expect("saved project"));
    db.conn
        .execute(
            "DELETE FROM desktop_preferences WHERE key='project_trust'",
            [],
        )
        .expect("clear");
    // A chat started from Noyce.
    db.conn
        .execute(
            "INSERT INTO conversation_member(host_id,conversation_id,position) VALUES ('h','h',0)",
            [],
        )
        .expect("noyce chat");
    assert!(db.has_noyce_history().expect("noyce chat"));
}

#[cfg(test)]
mod turn_to_write_tests {
    use crate::Database;

    /// One that read before another connection wrote was refused at once.
    #[test]
    fn a_write_that_reads_first_waits_for_the_one_before_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.db");
        let mut one = Database::open(&path).unwrap();
        let mut two = Database::open_migrated(&path).unwrap();
        one.conn
            .execute_batch("CREATE TABLE turn (at TEXT)")
            .unwrap();
        let read = "SELECT count(*) FROM turn";
        let write = "INSERT INTO turn VALUES (?1)";
        let (begun, go) = std::sync::mpsc::channel();
        let first = std::thread::spawn(move || {
            let turn = one.conn.transaction().unwrap();
            let _: i64 = turn.query_row(read, [], |row| row.get(0)).unwrap();
            begun.send(()).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(200));
            turn.execute(write, ["one"])?;
            turn.commit()
        });
        go.recv().unwrap();
        let turn = two.conn.transaction().unwrap();
        turn.execute(write, ["two"]).unwrap();
        turn.commit().unwrap();
        first.join().unwrap().unwrap();
    }
}

use super::*;
use crate::chat_cut::SHOWN;

/// The root conversation of the session id in `{id}`, as [`crate::Database::conversation_id`]
/// finds it: a member or native alias resolves to its root.
pub(crate) const ROOT_SQL: &str = "COALESCE(\
    (SELECT cm.conversation_id FROM conversation_member cm \
     WHERE cm.host_id = {id} OR cm.native_id = {id} OR cm.conversation_id = {id} LIMIT 1), \
    (SELECT na.conversation_id FROM conversation_native_alias na WHERE na.native_id = {id}), \
    {id})";

/// The preference that shares every chat with Remote, and the one that lists the chats kept off it.
const SHARE_ALL: &str = "remote_share_all";
const KEPT_OFF: &str = "remote_kept_off";

/// The chats shared with Remote: either those listed, or all but those listed.
#[derive(Debug, Clone, Default)]
pub struct SharedChats {
    all: bool,
    listed: std::collections::HashSet<String>,
}

impl SharedChats {
    /// Whether the conversation `root` is shared.
    #[must_use]
    pub fn contains(&self, root: &str) -> bool {
        self.all != self.listed.contains(root)
    }

    /// The SQL condition that keeps the shared sessions `s` and their subagents, and its one value.
    pub(crate) fn condition(&self, idx: usize) -> (String, String) {
        let (within, join) = if self.all {
            ("NOT IN", "IS NULL OR")
        } else {
            ("IN", "IS NOT NULL AND")
        };
        let one = |id: &str| {
            let root = ROOT_SQL.replace("{id}", id);
            format!("{root} {within} (SELECT value FROM json_each(?{idx}))")
        };
        let both = if self.all { "AND" } else { "OR" };
        (
            format!(
                "({} {both} (s.parent_session_id {join} {}))",
                one("s.id"),
                one("s.parent_session_id")
            ),
            serde_json::to_string(&self.listed).unwrap_or_else(|_| "[]".to_owned()),
        )
    }
}

/// Saved launch metadata for a conversation's current official agent.
#[derive(Debug, Clone)]
pub struct ConversationLaunch {
    /// Official CLI identifier.
    pub agent: String,
    /// Original workspace directory.
    pub repo: String,
    /// Requested model, which is not proof of activation.
    pub model: Option<String>,
}

impl Database {
    /// Reads a saved effort for the same conversation, agent and model. A Claude alias and the full
    /// id it runs are one model ([`noyce_core::model_display::same_model`]): a chat launched on
    /// `opus` shows `claude-opus-5-6` once its transcript names it.
    ///
    /// # Errors
    /// Returns an error if the database cannot be read.
    pub fn chat_effort(&self, id: &str, agent: &str, model: &str) -> Result<Option<String>, Error> {
        let root = self.conversation_id(id)?;
        let saved: Option<(String, String)> = self
            .conn
            .query_row(
                "SELECT model, effort FROM conversation_effort WHERE id=?1 AND agent=?2",
                params![root, agent],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        // Transcripts do not say which context window a model ran with.
        let base = |model: &str| model.trim().trim_end_matches("[1m]").to_owned();
        Ok(saved
            .filter(|(picked, _)| {
                noyce_core::model_display::same_model(&base(picked), &base(model))
            })
            .map(|(_, effort)| effort))
    }

    /// Stores an explicit native effort for the next resume of this model.
    ///
    /// # Errors
    /// Returns an error if the database cannot be updated.
    pub fn save_chat_effort(
        &self,
        id: &str,
        agent: &str,
        model: &str,
        effort: &str,
    ) -> Result<(), Error> {
        let root = self.conversation_id(id)?;
        self.conn.execute(
            "INSERT INTO conversation_effort(id,agent,model,effort) VALUES (?1,?2,?3,?4)
             ON CONFLICT(id) DO UPDATE SET agent=excluded.agent, model=excluded.model, effort=excluded.effort",
            params![root, agent, model, effort],
        )?;
        Ok(())
    }

    /// Clears a saved explicit effort so the provider default applies on resume.
    ///
    /// # Errors
    /// Returns an error if the database cannot be updated.
    pub fn clear_chat_effort(&self, id: &str) -> Result<(), Error> {
        let root = self.conversation_id(id)?;
        self.conn
            .execute("DELETE FROM conversation_effort WHERE id=?1", [root])?;
        Ok(())
    }

    /// Gets user-owned chat metadata for the canonical conversation.
    ///
    /// # Errors
    /// Returns an error if the database cannot be read.
    pub fn chat_presentation(&self, id: &str) -> Result<(Option<String>, bool), Error> {
        let root = self.conversation_id(id)?;
        Ok(self
            .conn
            .prepare_cached("SELECT title, archived FROM conversation_presentation WHERE id = ?1")?
            .query_row([root], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?
            .unwrap_or_default())
    }

    /// Stores a chat title override without changing vendor history.
    ///
    /// # Errors
    /// Returns an error if the database cannot be updated.
    pub fn rename_chat(&self, id: &str, title: &str) -> Result<(), Error> {
        let root = self.conversation_id(id)?;
        self.conn.execute(
            "INSERT INTO conversation_presentation(id,title) VALUES (?1,?2)
             ON CONFLICT(id) DO UPDATE SET title=excluded.title",
            params![root, title],
        )?;
        Ok(())
    }

    /// Hides a chat in the default view while keeping its history. A chat put back counts as
    /// used now, so automatic archiving leaves it alone for as long as a used one.
    ///
    /// # Errors
    /// Returns an error if the database cannot be updated.
    pub fn archive_chat(&self, id: &str, archived: bool) -> Result<(), Error> {
        let root = self.conversation_id(id)?;
        self.conn.execute(
            "INSERT INTO conversation_presentation(id,archived,kept_at) VALUES (?1,?2,?3)
             ON CONFLICT(id) DO UPDATE SET archived=excluded.archived, tidied_at=NULL,
                kept_at=COALESCE(excluded.kept_at, kept_at)",
            params![
                root,
                archived,
                (!archived).then(|| chrono::Utc::now().to_rfc3339())
            ],
        )?;
        Ok(())
    }

    /// Marks whether a conversation on a desktop host is exposed to Remote / Phone access. A chat
    /// turned off by hand stays off when every chat is shared.
    ///
    /// # Errors
    /// Returns an error if the marker cannot be saved.
    pub fn set_conversation_remote_exposed(&self, id: &str, exposed: bool) -> Result<(), Error> {
        let root = self.conversation_id(id)?;
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO conversation_presentation(id, remote_exposed) VALUES (?1, ?2)
             ON CONFLICT(id) DO UPDATE SET remote_exposed = excluded.remote_exposed",
            params![root, exposed],
        )?;
        let mut off = self.kept_off()?;
        let changed = if exposed {
            off.remove(&root)
        } else {
            off.insert(root)
        };
        if changed {
            let off = serde_json::to_string(&off).unwrap_or_else(|_| "[]".to_owned());
            self.conn_execute_pref(KEPT_OFF, &off)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Whether every chat is shared with Remote, now and later, instead of only the picked ones.
    /// `None` until the person has chosen, which shares only the picked ones.
    ///
    /// # Errors
    /// Returns an error if the preference cannot be read.
    pub fn remote_shares_all(&self) -> Result<Option<bool>, Error> {
        Ok(self.conn_query_pref(SHARE_ALL)?.map(|it| it == "true"))
    }

    /// Shares every chat with Remote, or only the picked ones.
    ///
    /// # Errors
    /// Returns an error if the preference cannot be saved.
    pub fn set_remote_shares_all(&self, all: bool) -> Result<(), Error> {
        self.conn_execute_pref(SHARE_ALL, if all { "true" } else { "false" })
    }

    fn kept_off(&self) -> Result<std::collections::HashSet<String>, Error> {
        Ok(self
            .conn_query_pref(KEPT_OFF)?
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default())
    }

    /// Returns whether a conversation is marked exposed for Remote / Phone access (`false` by default).
    /// A subagent session follows the chat that started it.
    ///
    /// # Errors
    /// Returns an error if the marker cannot be queried.
    pub fn is_conversation_remote_exposed(&self, id: &str) -> Result<bool, Error> {
        let shared = self.remote_exposed_conversations()?;
        let own = shared.contains(&self.conversation_id(id)?);
        let parent: Option<String> = self
            .conn
            .query_row(
                "SELECT parent_session_id FROM session WHERE id = ?1",
                [id],
                |row| row.get(0),
            )
            .optional()?
            .flatten();
        match parent.filter(|parent| !parent.is_empty() && parent != id) {
            Some(parent) => {
                let chat = shared.contains(&self.conversation_id(&parent)?);
                Ok(if shared.all { own && chat } else { own || chat })
            }
            None => Ok(own),
        }
    }

    /// The conversations shared with Remote / Phone access. Jake's own are never among them.
    ///
    /// # Errors
    /// Returns an error if the list cannot be queried.
    pub fn remote_exposed_conversations(&self) -> Result<SharedChats, Error> {
        if self.remote_shares_all()? == Some(true) {
            let mut listed = self.kept_off()?;
            for his in self.jake_chats()? {
                listed.insert(self.conversation_id(&his)?);
                listed.insert(his);
            }
            return Ok(SharedChats { all: true, listed });
        }
        let mut statement = self
            .conn
            .prepare_cached("SELECT id FROM conversation_presentation WHERE remote_exposed = 1")?;
        let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
        Ok(SharedChats {
            all: false,
            listed: rows.collect::<Result<_, _>>()?,
        })
    }

    /// Lists saved conversation identities for disconnected history discovery.
    ///
    /// # Errors
    /// Returns an error if the local mapping cannot be read.
    pub fn conversation_ids(&self) -> Result<Vec<String>, Error> {
        let mut statement = self
            .conn
            .prepare("SELECT DISTINCT conversation_id FROM conversation_member")?;
        let rows = statement.query_map([], |row| row.get(0))?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Error::from)
    }

    /// Removes a conversation from Noyce's lists for good: every identity it has (the
    /// conversation, its hosts and its native sessions) is marked hidden. The agent's own
    /// history files are never touched.
    ///
    /// # Errors
    /// Returns an error if the markers cannot be saved.
    pub fn hide_conversation(&self, id: &str) -> Result<(), Error> {
        let root = self.conversation_id(id)?;
        let tx = self.conn.unchecked_transaction()?;
        let now = chrono::Utc::now().timestamp();
        tx.execute(
            "DELETE FROM effort_history WHERE conversation IN (?1,?2)",
            params![id, root],
        )?;
        tx.execute(
            "DELETE FROM conversation_effort WHERE id IN (?1,?2)",
            params![id, root],
        )?;
        tx.execute(
            "DELETE FROM conversation_presentation WHERE id IN (?1,?2)",
            params![id, root],
        )?;
        tx.execute(
            "INSERT OR IGNORE INTO hidden_conversation(id,hidden_at) VALUES (?1,?3),(?2,?3)",
            params![id, root, now],
        )?;
        tx.execute(
            "INSERT OR IGNORE INTO hidden_conversation(id,hidden_at)
             SELECT host_id,?2 FROM conversation_member WHERE conversation_id=?1
             UNION SELECT native_id,?2 FROM conversation_member WHERE conversation_id=?1 AND native_id IS NOT NULL
             UNION SELECT native_id,?2 FROM conversation_native_alias WHERE conversation_id=?1",
            params![root, now],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Identities of every conversation the person deleted from Noyce.
    ///
    /// # Errors
    /// Returns an error if the markers cannot be read.
    pub fn hidden_conversations(&self) -> Result<std::collections::HashSet<String>, Error> {
        let mut statement = self.conn.prepare("SELECT id FROM hidden_conversation")?;
        let rows = statement.query_map([], |row| row.get(0))?;
        rows.collect::<Result<_, _>>().map_err(Error::from)
    }

    /// Saves launch metadata locally for restart and model selection. A launch is not a pick:
    /// the pick time stays while the model is the same and is cleared when it differs, so the
    /// transcript's model shows (see [`Self::record_model_pick`]).
    ///
    /// # Errors
    /// Returns an error if the metadata cannot be saved.
    pub fn save_conversation_launch(
        &self,
        host: &str,
        agent: &str,
        repo: &str,
        model: Option<&str>,
    ) -> Result<(), Error> {
        self.conn.execute("INSERT OR IGNORE INTO conversation_member(host_id,conversation_id,position) VALUES (?1,?1,0)",[host])?;
        self.conn.execute(
            "UPDATE conversation_member SET agent=?2,repo=?3,
                requested_at=CASE WHEN requested_model IS ?4 THEN requested_at ELSE NULL END,
                requested_model=?4 WHERE host_id=?1",
            params![host, agent, repo, model],
        )?;
        Ok(())
    }

    /// Records that the person picked the model saved for `host` just now, so it shows until the
    /// transcript's model changes after it. Called after [`Self::save_conversation_launch`].
    ///
    /// # Errors
    /// Returns an error if the time cannot be saved.
    pub fn record_model_pick(&self, host: &str) -> Result<(), Error> {
        self.conn.execute(
            "UPDATE conversation_member SET requested_at=?2 WHERE host_id=?1",
            params![host, Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    /// Reads the current saved launch metadata, without credentials or chat.
    ///
    /// # Errors
    /// Returns an error if the metadata cannot be read.
    pub fn conversation_launch(&self, id: &str) -> Result<Option<ConversationLaunch>, Error> {
        let root = self.conversation_id(id)?;
        Ok(self.conn.query_row("SELECT agent,repo,requested_model FROM conversation_member WHERE conversation_id=?1 AND agent IS NOT NULL AND repo IS NOT NULL ORDER BY position DESC LIMIT 1",[root],|row| Ok(ConversationLaunch {agent:row.get(0)?,repo:row.get(1)?,model:row.get(2)?})).optional()?)
    }

    /// The model a chat shows ([`noyce_core::model_display::shown_model`]): its latest pick, or
    /// the model its transcript reports, whichever is newer. `native` is the agent session the
    /// chat runs on now when the caller knows it better than the saved binding.
    ///
    /// # Errors
    /// Returns an error if the database cannot be read.
    pub fn shown_model(&self, id: &str, native: Option<&str>) -> Result<Option<String>, Error> {
        let root = self.conversation_id(id)?;
        let member: Option<(Option<String>, Option<String>, Option<String>)> = self
            .conn
            .query_row(
                "SELECT requested_model, requested_at, native_id FROM conversation_member
                 WHERE conversation_id=?1 AND agent IS NOT NULL ORDER BY position DESC LIMIT 1",
                [&root],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        let (requested, requested_at, bound) = member.unwrap_or_default();
        let native = native.map(str::to_owned).or(bound).or_else(|| {
            // Never launched by Noyce: the chat is its own agent session.
            (root == id).then(|| id.to_owned())
        });
        let observed: Option<(Option<String>, Option<String>)> = match native {
            Some(native) => self
                .conn
                .query_row(
                    "SELECT model, model_changed_at FROM session WHERE id=?1",
                    [native],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?,
            None => None,
        };
        let (observed, changed_at) = observed.unwrap_or_default();
        let time = |at: Option<String>| {
            at.and_then(|at| DateTime::parse_from_rfc3339(&at).ok())
                .map(|at| at.to_utc())
        };
        Ok(noyce_core::model_display::shown_model(
            observed.as_deref().filter(|model| !model.trim().is_empty()),
            time(changed_at),
            requested.as_deref(),
            time(requested_at),
        )
        .map(str::to_owned))
    }

    /// Replaces a stopped host, preserving the conversation and native history.
    ///
    /// # Errors
    /// Returns an error if routing metadata cannot be saved.
    pub fn reattach_conversation(
        &self,
        id: &str,
        new_host: &str,
        native: Option<&str>,
    ) -> Result<(), Error> {
        let root = self.conversation_id(id)?;
        // The new host may already have a row of its own (its launch was recorded before it
        // joined this chat); that placeholder gives way so the host can join.
        if new_host != root {
            self.conn.execute(
                "DELETE FROM conversation_member WHERE host_id=?1 AND conversation_id=?1
                 AND NOT EXISTS (SELECT 1 FROM conversation_member other
                                 WHERE other.conversation_id=?1 AND other.host_id<>?1)",
                [new_host],
            )?;
        }
        if self.conversation_target(id)?.is_some() {
            self.conn.execute("UPDATE conversation_member SET host_id=?2 WHERE conversation_id=?1 AND position=(SELECT MAX(position) FROM conversation_member WHERE conversation_id=?1)",params![root,new_host])?;
        } else {
            self.conn.execute("INSERT INTO conversation_member(host_id,conversation_id,native_id,position) VALUES (?1,?2,?3,0)",params![new_host,root,native])?;
        }
        if let Some(native) = native {
            crate::ledger::attach(&self.conn, native)?;
        }
        Ok(())
    }

    /// Returns the first native session, for the original title and workspace.
    ///
    /// # Errors
    /// Returns an error if conversation metadata cannot be read.
    pub fn conversation_source(&self, id: &str) -> Result<String, Error> {
        let root = self.conversation_id(id)?;
        Ok(self.conn.prepare_cached("SELECT native_id FROM conversation_member WHERE conversation_id=?1 AND native_id IS NOT NULL ORDER BY position LIMIT 1")?.query_row([root],|row| row.get(0)).optional()?.unwrap_or_else(|| id.to_owned()))
    }

    /// Returns the durable conversation identity for a native session or host.
    ///
    /// # Errors
    /// Returns an error if the local mapping cannot be read.
    pub fn conversation_id(&self, id: &str) -> Result<String, Error> {
        let member: Option<String> = self.conn.prepare_cached("SELECT conversation_id FROM conversation_member WHERE host_id=?1 OR native_id=?1 OR conversation_id=?1 LIMIT 1")?.query_row([id], |row| row.get(0)).optional()?;
        if let Some(root) = member {
            return Ok(root);
        }
        Ok(self
            .conn
            .prepare_cached(
                "SELECT conversation_id FROM conversation_native_alias WHERE native_id=?1",
            )?
            .query_row([id], |row| row.get(0))
            .optional()?
            .unwrap_or_else(|| id.to_owned()))
    }

    /// The native session observed for one Noyce host, once the daemon has bound it.
    ///
    /// # Errors
    /// Returns an error if the mapping cannot be read.
    pub fn host_native_id(&self, host: &str) -> Result<Option<String>, Error> {
        Ok(self
            .conn
            .query_row(
                "SELECT native_id FROM conversation_member WHERE host_id=?1 AND native_id IS NOT NULL",
                [host],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Records a unique observed native-to-host binding without replacing history.
    ///
    /// # Errors
    /// Returns an error if the binding conflicts with an existing native identity.
    pub fn bind_conversation_host(&self, host: &str, native: &str) -> Result<(), Error> {
        self.conn.execute("INSERT INTO conversation_member(host_id,conversation_id,native_id,position) VALUES (?1,?1,?2,0) ON CONFLICT(host_id) DO UPDATE SET native_id=excluded.native_id WHERE conversation_member.native_id IS NULL OR conversation_member.native_id=excluded.native_id", params![host,native])?;
        // A session Noyce hosts runs as a terminal agent, whatever its transcript first claimed
        // (Codex tags app-server threads as an editor's): it is not an outside IDE chat.
        self.conn.execute(
            "UPDATE session SET surface='cli' WHERE id=?1 AND surface='ide'",
            [native],
        )?;
        // The host already has another native session (the agent started a new one on a later
        // turn): keep the first as the conversation's source and let this one resolve to it.
        let bound: Option<(String, Option<String>)> = self
            .conn
            .query_row(
                "SELECT conversation_id, native_id FROM conversation_member WHERE host_id=?1",
                [host],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        if let Some((root, Some(first))) = bound
            && first != native
        {
            let taken: bool = self.conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM conversation_member WHERE native_id=?1 OR host_id=?1)",
                [native],
                |row| row.get(0),
            )?;
            if !taken {
                self.conn.execute(
                    "INSERT OR IGNORE INTO conversation_native_alias(native_id,conversation_id) VALUES (?1,?2)",
                    params![native, root],
                )?;
            }
        }
        crate::ledger::attach(&self.conn, native)?;
        Ok(())
    }

    /// Adds a new agent session to the same conversation. Existing members stay intact.
    ///
    /// # Errors
    /// Returns an error if the new member cannot be saved.
    pub fn continue_conversation(&self, source: &str, target_host: &str) -> Result<(), Error> {
        let root = self.conversation_id(source)?;
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("INSERT OR IGNORE INTO conversation_member(host_id,conversation_id,native_id,position) VALUES (?1,?1,?1,0)", [&root])?;
        let existing: Option<(String, Option<String>, i64)> = tx
            .query_row(
                "SELECT conversation_id, native_id, position FROM conversation_member WHERE host_id=?1",
                [target_host],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        match existing {
            Some((conv_id, _, _)) if conv_id == root => {}
            Some((conv_id, None, 0)) if conv_id == target_host => {
                // Re-parent an unattached standalone host (e.g. pre-registered by concurrent sync).
                tx.execute(
                    "UPDATE conversation_member SET conversation_id=?2, position=(SELECT COALESCE(MAX(position),0)+1 FROM conversation_member WHERE conversation_id=?2), needs_context=1 WHERE host_id=?1",
                    params![target_host, root],
                )?;
                // Later native sessions the placeholder had picked up now belong to the root.
                tx.execute(
                    "UPDATE conversation_native_alias SET conversation_id=?2 WHERE conversation_id=?1",
                    params![target_host, root],
                )?;
            }
            _ => {
                tx.execute("INSERT INTO conversation_member(host_id,conversation_id,position,needs_context) SELECT ?1,?2,COALESCE(MAX(position),0)+1,1 FROM conversation_member WHERE conversation_id=?2",params![target_host,root])?;
            }
        }
        crate::ledger::attach(&tx, target_host)?;
        tx.commit()?;
        Ok(())
    }

    /// Resolves the current host and optional observed native session.
    ///
    /// # Errors
    /// Returns an error if the mapping cannot be read.
    pub fn conversation_target(
        &self,
        id: &str,
    ) -> Result<Option<(String, Option<String>, bool)>, Error> {
        let root = self.conversation_id(id)?;
        Ok(self.conn.query_row("SELECT host_id,native_id,needs_context FROM conversation_member WHERE conversation_id=?1 ORDER BY position DESC LIMIT 1",[root],|row| Ok((row.get(0)?,row.get(1)?,row.get(2)?))).optional()?)
    }

    /// Every ID a conversation goes by: its own, each current host and each native session.
    /// Sorted, once each.
    ///
    /// # Errors
    /// Returns an error if the lookup fails.
    pub fn conversation_member_ids(&self, id: &str) -> Result<Vec<String>, Error> {
        let root = self.conversation_id(id)?;
        let mut statement = self.conn.prepare(
            "SELECT ?1 UNION SELECT host_id FROM conversation_member WHERE conversation_id=?1
             UNION SELECT native_id FROM conversation_member WHERE conversation_id=?1 AND native_id IS NOT NULL
             UNION SELECT native_id FROM conversation_native_alias WHERE conversation_id=?1
             ORDER BY 1",
        )?;
        let ids = statement
            .query_map([&root], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(ids)
    }

    /// Hosts bound to a thinking, tool or approval session that are absent from `live_hosts`:
    /// the candidates [`Self::end_exited_hosted_sessions`] would end.
    ///
    /// # Errors
    /// Returns an error if the lookup fails.
    pub fn unlisted_bound_hosts(&self, live_hosts: &[String]) -> Result<Vec<String>, Error> {
        let mut statement = self.conn.prepare("SELECT DISTINCT m.host_id FROM conversation_member m JOIN session s ON s.id = m.native_id WHERE m.native_id <> m.host_id AND s.state IN ('thinking','tool','awaiting_approval')")?;
        let hosts = statement
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(hosts
            .into_iter()
            .filter(|host| !live_hosts.contains(host))
            .collect())
    }

    /// Returns distinct native session IDs bound in `conversation_member` to any of `live_hosts`.
    ///
    /// # Errors
    /// Returns an error if the lookup fails.
    pub fn native_ids_for_hosts(&self, live_hosts: &[String]) -> Result<Vec<String>, Error> {
        if live_hosts.is_empty() {
            return Ok(Vec::new());
        }
        let marks = vec!["?"; live_hosts.len()].join(",");
        let sql = format!(
            "{} ({marks})",
            "SELECT DISTINCT native_id FROM conversation_member WHERE native_id IS NOT NULL AND host_id IN"
        );
        let mut statement = self.conn.prepare(&sql)?;
        let ids = statement
            .query_map(
                rusqlite::params_from_iter(live_hosts.iter().map(String::as_str)),
                |row| row.get::<_, String>(0),
            )?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(ids)
    }

    /// Marks bound sessions ended when their Noyce host is not in `live_hosts`, so a killed
    /// host never leaves a thinking/tool/approval state behind. Returns the rows changed.
    ///
    /// `known_alive` holds hosts a fresh process check found running. Fail open: when any of
    /// them is missing from `live_hosts` the listing is incomplete (an unreadable record, a
    /// race with a starting host, or a wrongly empty list), so nothing is ended.
    ///
    /// # Errors
    /// Returns an error if the update fails.
    pub fn end_exited_hosted_sessions(
        &self,
        live_hosts: &[String],
        known_alive: &[String],
    ) -> Result<usize, Error> {
        if known_alive.iter().any(|host| !live_hosts.contains(host)) {
            return Ok(0);
        }
        let mut statement = self.conn.prepare("SELECT m.host_id, m.native_id FROM conversation_member m JOIN session s ON s.id = m.native_id WHERE m.native_id <> m.host_id AND s.state IN ('thinking','tool','awaiting_approval')")?;
        let rows = statement
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut ended = 0;
        for (host, native) in rows {
            if !live_hosts.contains(&host) {
                ended += self
                    .conn
                    .execute("UPDATE session SET state='ended' WHERE id=?1", [native])?;
            }
        }
        Ok(ended)
    }

    /// Marks the initial context as delivered after the host acknowledges the prompt.
    ///
    /// # Errors
    /// Returns an error if the delivery state cannot be saved.
    pub fn conversation_context_delivered(&self, host: &str) -> Result<(), Error> {
        self.conn.execute(
            "UPDATE conversation_member SET needs_context=0 WHERE host_id=?1",
            [host],
        )?;
        Ok(())
    }

    /// Reads one continuous page across all provider sessions alongside persistent `rowid`
    /// sequence numbers, preserving event cursors.
    ///
    /// # Errors
    /// Returns an error if history cannot be read.
    pub fn conversation_chat_with_seq(
        &self,
        id: &str,
        limit: Option<usize>,
        before: Option<&str>,
    ) -> Result<Vec<(i64, ChatEvent)>, Error> {
        let root = self.conversation_id(id)?;
        let mut stmt = self.conn.prepare(&format!(r#"
            WITH members AS (
                SELECT native_id, host_id, position FROM conversation_member WHERE conversation_id=?1
                UNION ALL SELECT ?1, ?1, 0 WHERE NOT EXISTS (SELECT 1 FROM conversation_member WHERE conversation_id=?1)
                UNION ALL SELECT a.native_id, a.native_id, COALESCE((SELECT MAX(position) FROM conversation_member WHERE conversation_id=?1),0) FROM conversation_native_alias a WHERE a.conversation_id=?1
            ), events AS (
                SELECT e.rowid AS seq, e.*, m.position AS segment FROM chat_event e JOIN members m ON e.session_id=m.native_id OR e.session_id=m.host_id
            )
            SELECT event_id,session_id,segment*1000000000+turn_index,role,content,tool_name,status,created_at,seq
            FROM events WHERE (?3 IS NULL OR (segment,turn_index,created_at,event_id) < (SELECT segment,turn_index,created_at,event_id FROM events WHERE event_id=?3))
              AND {SHOWN}
            ORDER BY segment DESC,turn_index DESC,created_at DESC,event_id DESC LIMIT ?2
        "#))?;
        let rows = stmt.query_map(
            params![root, limit.unwrap_or(1000).min(5000) as i64, before],
            crate::chat::chat_event_with_seq_from_row,
        )?;
        let mut events = rows.collect::<Result<Vec<_>, _>>()?;
        events.reverse();
        Ok(events)
    }

    /// Reads a conversation forward, in the order the chat shows it: from the event `from` on
    /// (that one included), or from its very first message. Without `limit` it reads to the end.
    ///
    /// # Errors
    /// Returns an error if history cannot be read.
    pub fn conversation_chat_forward(
        &self,
        id: &str,
        from: Option<&str>,
        limit: Option<usize>,
    ) -> Result<Vec<(i64, ChatEvent)>, Error> {
        let root = self.conversation_id(id)?;
        let mut stmt = self.conn.prepare(&format!(r#"
            WITH members AS (
                SELECT native_id, host_id, position FROM conversation_member WHERE conversation_id=?1
                UNION ALL SELECT ?1, ?1, 0 WHERE NOT EXISTS (SELECT 1 FROM conversation_member WHERE conversation_id=?1)
                UNION ALL SELECT a.native_id, a.native_id, COALESCE((SELECT MAX(position) FROM conversation_member WHERE conversation_id=?1),0) FROM conversation_native_alias a WHERE a.conversation_id=?1
            ), events AS (
                SELECT e.rowid AS seq, e.*, m.position AS segment FROM chat_event e JOIN members m ON e.session_id=m.native_id OR e.session_id=m.host_id
            )
            SELECT event_id,session_id,segment*1000000000+turn_index,role,content,tool_name,status,created_at,seq
            FROM events WHERE (?3 IS NULL OR (segment,turn_index,created_at,event_id) >= (SELECT segment,turn_index,created_at,event_id FROM events WHERE event_id=?3))
              AND {SHOWN}
            ORDER BY segment,turn_index,created_at,event_id LIMIT ?2
        "#))?;
        let limit = limit.map_or(-1, |limit| limit.min(5000) as i64);
        let rows = stmt.query_map(
            params![root, limit, from],
            crate::chat::chat_event_with_seq_from_row,
        )?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Error::from)
    }

    /// Sessions a conversation went on from: another agent or session has its place now.
    ///
    /// # Errors
    /// Returns an error if the lookup fails.
    pub fn left_members(&self) -> Result<std::collections::HashSet<String>, Error> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT native_id FROM conversation_member m WHERE native_id IS NOT NULL AND position <
                (SELECT MAX(position) FROM conversation_member WHERE conversation_id = m.conversation_id)",
        )?;
        let rows = stmt.query_map([], |row| row.get(0))?;
        rows.collect::<Result<_, _>>().map_err(Error::from)
    }

    /// The person's messages that name attached files, oldest first, from every agent of the
    /// conversation.
    ///
    /// # Errors
    /// Returns an error if history cannot be read.
    pub fn conversation_messages_with_files(&self, id: &str) -> Result<Vec<String>, Error> {
        let root = self.conversation_id(id)?;
        let mut stmt = self.conn.prepare_cached(
            "WITH members(id) AS (
                SELECT ?1
                UNION SELECT native_id FROM conversation_member WHERE conversation_id=?1
                UNION SELECT host_id FROM conversation_member WHERE conversation_id=?1
                UNION SELECT native_id FROM conversation_native_alias WHERE conversation_id=?1
            )
            SELECT content FROM chat_event
            WHERE session_id IN members AND role='user' AND instr(content, 'Attached files:') > 0
            ORDER BY julianday(created_at), rowid",
        )?;
        let rows = stmt.query_map([root], |row| row.get(0))?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Error::from)
    }

    /// Reads conversation events whose persistent `rowid` sequence is strictly greater than `after_seq`.
    ///
    /// # Errors
    /// Returns an error if history cannot be read.
    pub fn conversation_chat_after_seq(
        &self,
        id: &str,
        after_seq: i64,
        limit: usize,
    ) -> Result<Vec<(i64, ChatEvent)>, Error> {
        let root = self.conversation_id(id)?;
        let mut stmt = self.conn.prepare(&format!(r#"
            WITH members AS (
                SELECT native_id, host_id, position AS segment FROM conversation_member WHERE conversation_id=?1
                UNION ALL SELECT ?1, ?1, 0 WHERE NOT EXISTS (SELECT 1 FROM conversation_member WHERE conversation_id=?1)
                UNION ALL SELECT a.native_id, a.native_id, COALESCE((SELECT MAX(position) FROM conversation_member WHERE conversation_id=?1),0) FROM conversation_native_alias a WHERE a.conversation_id=?1
            )
            SELECT e.event_id, e.session_id, m.segment*1000000000+e.turn_index, e.role, e.content, e.tool_name, e.status, e.created_at, e.rowid
            FROM chat_event e
            JOIN members m ON e.session_id=m.native_id OR e.session_id=m.host_id
            WHERE e.rowid > ?2 AND {SHOWN}
            ORDER BY e.rowid ASC
            LIMIT ?3
        "#))?;
        let rows = stmt.query_map(
            params![root, after_seq, limit.min(5000) as i64],
            crate::chat::chat_event_with_seq_from_row,
        )?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Error::from)
    }

    /// Reads one continuous page across all provider sessions, preserving event cursors.
    ///
    /// # Errors
    /// Returns an error if history cannot be read.
    pub fn conversation_chat(
        &self,
        id: &str,
        limit: Option<usize>,
        before: Option<&str>,
    ) -> Result<Vec<ChatEvent>, Error> {
        Ok(self
            .conversation_chat_with_seq(id, limit, before)?
            .into_iter()
            .map(|(_, event)| event)
            .collect())
    }

    /// Reads the earliest available conversation title, independently of session-list pagination.
    ///
    /// # Errors
    /// Returns an error if conversation metadata cannot be read.
    pub fn conversation_title(&self, id: &str) -> Result<Option<String>, Error> {
        self.member_title(id, false)
    }

    /// The label the first agent of a conversation gave it, ignoring agents it was switched to.
    ///
    /// # Errors
    /// Returns an error if conversation metadata cannot be read.
    pub fn first_agent_title(&self, id: &str) -> Result<Option<String>, Error> {
        self.member_title(id, true)
    }

    fn member_title(&self, id: &str, first_only: bool) -> Result<Option<String>, Error> {
        let root = self.conversation_id(id)?;
        let mut statement = self.conn.prepare_cached(r#"
            WITH members AS (
                SELECT native_id,host_id,position FROM conversation_member WHERE conversation_id=?1
                UNION ALL SELECT ?1,?1,0 WHERE NOT EXISTS (SELECT 1 FROM conversation_member WHERE conversation_id=?1)
                UNION ALL SELECT a.native_id, a.native_id, COALESCE((SELECT MAX(position) FROM conversation_member WHERE conversation_id=?1),0) FROM conversation_native_alias a WHERE a.conversation_id=?1
            )
            SELECT s.title FROM session s JOIN members m ON s.id=m.native_id OR s.id=m.host_id
            WHERE s.title IS NOT NULL AND trim(s.title)<>''
              AND (NOT ?2 OR m.position=(SELECT MIN(position) FROM members))
            ORDER BY m.position,s.started_at,s.id
        "#)?;
        for title in
            statement.query_map(params![root, first_only], |row| row.get::<_, String>(0))?
        {
            if let Some(title) = noyce_core::chat_title::clean_title(Some(&title?))
                && !matches!(
                    title.to_ascii_lowercase().as_str(),
                    "unknown" | "untitled session"
                )
            {
                return Ok(Some(noyce_core::redact::redact_chat_content(&title)));
            }
        }
        Ok(None)
    }

    /// Reads the first retained user request across a continuous conversation, without a page cap.
    /// Deleted/expired history is never recovered or copied into separate storage.
    ///
    /// # Errors
    /// Returns an error if the conversation history cannot be read.
    pub fn conversation_first_user_event(&self, id: &str) -> Result<Option<ChatEvent>, Error> {
        let root = self.conversation_id(id)?;
        let mut stmt = self.conn.prepare(&format!(r#"
            WITH members AS (
                SELECT native_id, host_id, position FROM conversation_member WHERE conversation_id=?1
                UNION ALL SELECT ?1, ?1, 0 WHERE NOT EXISTS (SELECT 1 FROM conversation_member WHERE conversation_id=?1)
                UNION ALL SELECT a.native_id, a.native_id, COALESCE((SELECT MAX(position) FROM conversation_member WHERE conversation_id=?1),0) FROM conversation_native_alias a WHERE a.conversation_id=?1
            ), events AS (
                SELECT e.*, m.position AS segment FROM chat_event e JOIN members m ON e.session_id=m.native_id OR e.session_id=m.host_id
            )
            SELECT event_id,session_id,segment*1000000000+turn_index,role,content,tool_name,status,created_at
            FROM events WHERE role='user' AND {SHOWN}
            ORDER BY segment ASC,turn_index ASC,created_at ASC,event_id ASC
        "#))?;
        let rows = stmt.query_map([root], crate::chat::chat_event_from_row)?;
        for row in rows {
            let mut event = row?;
            event.content = noyce_core::redact::clean_user_message(&event.content);
            if !event.content.trim().is_empty() {
                return Ok(Some(event));
            }
        }
        Ok(None)
    }

    /// Deletes all Noyce-owned chat in a conversation, retaining routing metadata.
    ///
    /// # Errors
    /// Returns an error if deletion fails.
    pub fn delete_conversation_chat(&self, id: &str) -> Result<usize, Error> {
        self.cancel_conversation_schedules(id)?;
        let root = self.conversation_id(id)?;
        let tx = self.conn.unchecked_transaction()?;
        mark_deleted(
            &tx,
            "SELECT event_id FROM chat_event WHERE session_id=?1 OR session_id IN (SELECT native_id FROM conversation_member WHERE conversation_id=?1) OR session_id IN (SELECT host_id FROM conversation_member WHERE conversation_id=?1) OR session_id IN (SELECT native_id FROM conversation_native_alias WHERE conversation_id=?1)",
            [&root],
        )?;
        let deleted = tx.execute("DELETE FROM chat_event WHERE session_id=?1 OR session_id IN (SELECT native_id FROM conversation_member WHERE conversation_id=?1) OR session_id IN (SELECT host_id FROM conversation_member WHERE conversation_id=?1) OR session_id IN (SELECT native_id FROM conversation_native_alias WHERE conversation_id=?1)", [&root])?;
        tx.execute("DELETE FROM queued_message WHERE session_id=?1 OR session_id IN (SELECT native_id FROM conversation_member WHERE conversation_id=?1) OR session_id IN (SELECT host_id FROM conversation_member WHERE conversation_id=?1) OR session_id IN (SELECT native_id FROM conversation_native_alias WHERE conversation_id=?1)", [&root])?;
        tx.execute(
            "DELETE FROM desktop_preferences WHERE key = 'review_drafts:' || ?1
             OR key = 'handoff_summary:' || ?1
             OR key = 'handoff_goal:' || ?1
             OR key = 'handoff_brief:' || ?1
             OR key = 'handoff_delivered:' || ?1
             OR key IN (SELECT 'review_drafts:' || native_id FROM conversation_member WHERE conversation_id=?1)
             OR key IN (SELECT 'review_drafts:' || host_id FROM conversation_member WHERE conversation_id=?1)
             OR key IN (SELECT 'review_drafts:' || native_id FROM conversation_native_alias WHERE conversation_id=?1)",
            [&root],
        )?;
        crate::ledger::delete(&tx, &root)?;
        crate::turn_files::orphan(&tx, &root)?;
        crate::chat_cut::delete(&tx, &root)?;
        crate::guest::delete_chat(&tx, &root)?;
        tx.execute(
            "DELETE FROM conversation_native_alias WHERE conversation_id=?1",
            [&root],
        )?;
        tx.commit()?;
        Ok(deleted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn insert_message(db: &Database, session: &str, event: &str, turn: i64) {
        db.conn.execute("INSERT OR IGNORE INTO project(id,canonical_key,repo_root,name) VALUES ('p','p','fixture','p')",[]).expect("project");
        db.conn.execute("INSERT OR IGNORE INTO session(id,agent,surface,project_id,state,started_at,last_event_at) VALUES (?1,'codex','cli','p','idle','2026-10-30T00:00:00Z','2026-10-30T00:00:00Z')",[session]).expect("session");
        db.insert_chat_event(&ChatEvent {
            event_id: event.into(),
            session_id: session.into(),
            turn_index: turn,
            role: ChatRole::User,
            content: event.into(),
            created_at: Utc::now(),
            tool_name: None,
            status: None,
        })
        .expect("message");
    }

    /// Finding text in a chat reads all of it, whichever agent wrote a part, in the order shown.
    #[test]
    fn a_conversation_reads_forward_through_every_part() {
        let db = Database::open_in_memory().expect("database");
        for turn in 0..3 {
            insert_message(&db, "codex:one", &format!("one-{turn}"), turn);
            insert_message(&db, "codex:two", &format!("two-{turn}"), turn);
        }
        db.save_conversation_launch("host-one", "codex", "/w", None)
            .expect("launch");
        db.bind_conversation_host("host-one", "codex:one")
            .expect("bind");
        db.continue_conversation("host-one", "host-two")
            .expect("continue");
        db.bind_conversation_host("host-two", "codex:two")
            .expect("bind");
        let read = |from, limit| -> Vec<String> {
            db.conversation_chat_forward("host-two", from, limit)
                .expect("read")
                .into_iter()
                .map(|(_, event)| event.event_id)
                .collect()
        };
        let all = ["one-0", "one-1", "one-2", "two-0", "two-1", "two-2"];
        assert_eq!(read(None, None), all);
        assert_eq!(read(Some("one-2"), Some(3)), all[2..5]);
        assert_eq!(read(Some("two-2"), Some(3)), all[5..]);
        assert!(read(Some("gone"), None).is_empty());
        // The same order the pages of the chat are read in.
        let pages: Vec<_> = db.conversation_chat("host-two", None, None).expect("page");
        assert!(pages.iter().map(|event| &event.event_id).eq(all.iter()));
    }

    fn transcript(db: &mut Database, id: &str, model: &str, at: &str) {
        let at = DateTime::parse_from_rfc3339(at).expect("time").to_utc();
        let project = noyce_core::Project::from_origin(None, "/w", None);
        let session = noyce_core::Session {
            id: id.into(),
            agent: noyce_core::AgentId::ClaudeCode,
            surface: noyce_core::Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: Some(model.into()),
            title: None,
            state: noyce_core::SessionState::Idle,
            pid: None,
            started_at: at,
            last_event_at: at,
        };
        let checkpoint = crate::SourceCheckpoint {
            file_path: format!("/fixture/{id}.jsonl"),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: "fixture".into(),
            last_ingested_at: at,
        };
        db.commit_batch(&[project], &[session], &[], &[], &[], &checkpoint)
            .expect("transcript");
    }

    /// The person picks `model` for the chat on `host` (a switch). A short wait keeps this pick
    /// and the transcript's ingest times apart on coarse clocks.
    fn pick(db: &Database, host: &str, model: Option<&str>) {
        std::thread::sleep(std::time::Duration::from_millis(5));
        db.save_conversation_launch(host, "claude-code", "/w", model)
            .expect("launch");
        db.record_model_pick(host).expect("pick");
    }

    /// The agent's transcript reports `model`, ingested now; `at` is the agent's own clock.
    fn reports(db: &mut Database, id: &str, model: &str, at: &str) {
        std::thread::sleep(std::time::Duration::from_millis(5));
        transcript(db, id, model, at);
    }

    /// #703: a pick shows until the transcript's model changes after it; a reply on the same
    /// model does not count as a change.
    #[test]
    fn a_chat_shows_the_newer_of_its_pick_and_its_transcript() {
        let mut db = Database::open_in_memory().expect("database");
        transcript(
            &mut db,
            "claude-code:n",
            "claude-sonnet-4-5",
            "2026-12-18T10:00:00Z",
        );
        db.save_conversation_launch("host", "claude-code", "/w", Some("claude-sonnet-4-5"))
            .expect("launch");
        db.bind_conversation_host("host", "claude-code:n")
            .expect("bind");
        assert_eq!(
            db.shown_model("host", None).unwrap().as_deref(),
            Some("claude-sonnet-4-5")
        );
        // Switched while idle: shows at once, on every id the chat goes by.
        pick(&db, "host", Some("opus"));
        for id in ["host", "claude-code:n"] {
            assert_eq!(
                db.shown_model(id, None).unwrap().as_deref(),
                Some("opus"),
                "{id}"
            );
        }
        // A later reply still on the old model is not a change of model.
        reports(
            &mut db,
            "claude-code:n",
            "claude-sonnet-4-5",
            "2026-12-18T10:02:00Z",
        );
        assert_eq!(
            db.shown_model("host", None).unwrap().as_deref(),
            Some("opus")
        );
        // The agent reports the picked model: its full id shows.
        reports(
            &mut db,
            "claude-code:n",
            "claude-opus-4-5",
            "2026-12-18T10:03:00Z",
        );
        assert_eq!(
            db.shown_model("host", None).unwrap().as_deref(),
            Some("claude-opus-4-5")
        );
        // `/model haiku` typed in the agent's terminal later wins over the older pick.
        reports(
            &mut db,
            "claude-code:n",
            "claude-haiku-4-5",
            "2026-12-18T10:04:00Z",
        );
        assert_eq!(
            db.shown_model("host", None).unwrap().as_deref(),
            Some("claude-haiku-4-5")
        );
        // A chat Noyce never started shows its transcript's model.
        transcript(
            &mut db,
            "claude-code:outside",
            "claude-opus-4-5",
            "2026-12-18T10:00:00Z",
        );
        assert_eq!(
            db.shown_model("claude-code:outside", None)
                .unwrap()
                .as_deref(),
            Some("claude-opus-4-5")
        );
    }

    /// A launch that names no model (Continue here, a default-model chat, a resume) is not a
    /// pick of the agent's default: the transcript's model keeps showing. A relaunch that
    /// carries the picked model (a worktree move, a resume) keeps the pick.
    #[test]
    fn a_launch_without_a_pick_keeps_the_transcript_model() {
        let mut db = Database::open_in_memory().expect("database");
        transcript(
            &mut db,
            "claude-code:out",
            "claude-opus-4-5",
            "2026-12-18T10:00:00Z",
        );
        // Continue here adopts the outside chat in a new host, launched with no model.
        db.reattach_conversation("claude-code:out", "adopted", Some("claude-code:out"))
            .expect("adopt");
        db.save_conversation_launch("adopted", "claude-code", "/w", None)
            .expect("launch");
        for id in ["claude-code:out", "adopted"] {
            assert_eq!(
                db.shown_model(id, None).unwrap().as_deref(),
                Some("claude-opus-4-5"),
                "{id}"
            );
        }
        transcript(
            &mut db,
            "claude-code:n",
            "claude-sonnet-4-5",
            "2026-12-18T10:00:00Z",
        );
        db.save_conversation_launch("host", "claude-code", "/w", None)
            .expect("launch");
        db.bind_conversation_host("host", "claude-code:n")
            .expect("bind");
        pick(&db, "host", Some("opus"));
        // The chat moves into a worktree: same model, still the pick.
        db.save_conversation_launch("host", "claude-code", "/w/tree", Some("opus"))
            .expect("move");
        assert_eq!(
            db.shown_model("host", None).unwrap().as_deref(),
            Some("opus")
        );
        // A launch with another model and no pick: the transcript shows again.
        db.save_conversation_launch("host", "claude-code", "/w/tree", None)
            .expect("relaunch");
        assert_eq!(
            db.shown_model("host", None).unwrap().as_deref(),
            Some("claude-sonnet-4-5")
        );
    }

    /// A model change in the transcript is timed by the daemon, not the agent's machine: an SSH
    /// machine or WSL distribution whose clock is behind still wins over an older pick.
    #[test]
    fn a_transcript_change_is_timed_when_it_is_ingested() {
        let mut db = Database::open_in_memory().expect("database");
        transcript(&mut db, "codex:n", "gpt-5.1-codex", "2020-01-01T00:00:00Z");
        db.save_conversation_launch("host", "codex", "/w", None)
            .expect("launch");
        db.bind_conversation_host("host", "codex:n").expect("bind");
        pick(&db, "host", Some("gpt-5.1-codex-max"));
        assert_eq!(
            db.shown_model("host", None).unwrap().as_deref(),
            Some("gpt-5.1-codex-max")
        );
        // The agent's clock says 2020, years before the pick; it changed model after it.
        reports(
            &mut db,
            "codex:n",
            "gpt-5.1-codex-mini",
            "2020-01-01T00:01:00Z",
        );
        assert_eq!(
            db.shown_model("host", None).unwrap().as_deref(),
            Some("gpt-5.1-codex-mini")
        );
    }

    /// v23 adds the pick and change times to a database from v22, keeping its rows; a pick
    /// stored before then has no time, so its transcript still wins.
    #[test]
    fn v23_migration_upgrades_a_v22_database() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("v22.sqlite");
        {
            let mut db = Database::open(&path).unwrap();
            transcript(
                &mut db,
                "claude-code:n",
                "claude-sonnet-4-5",
                "2026-12-18T10:00:00Z",
            );
            db.save_conversation_launch("host", "claude-code", "/w", Some("opus"))
                .unwrap();
            db.bind_conversation_host("host", "claude-code:n").unwrap();
            db.conn
                .execute_batch(
                    "ALTER TABLE conversation_member DROP COLUMN requested_at;
                     ALTER TABLE session DROP COLUMN model_changed_at;
                     DELETE FROM schema_migrations WHERE version = 23;",
                )
                .unwrap();
        }
        let mut db = Database::open(&path).unwrap();
        assert_eq!(
            db.shown_model("host", None).unwrap().as_deref(),
            Some("claude-sonnet-4-5")
        );
        pick(&db, "host", Some("opus"));
        assert_eq!(
            db.shown_model("host", None).unwrap().as_deref(),
            Some("opus")
        );
        reports(
            &mut db,
            "claude-code:n",
            "claude-haiku-4-5",
            "2099-01-01T00:00:00Z",
        );
        assert_eq!(
            db.shown_model("host", None).unwrap().as_deref(),
            Some("claude-haiku-4-5")
        );
        // Migrating again changes nothing.
        drop(db);
        let db = Database::open(&path).unwrap();
        assert_eq!(
            db.shown_model("host", None).unwrap().as_deref(),
            Some("claude-haiku-4-5")
        );
    }

    #[test]
    fn a_resumed_host_already_recorded_on_its_own_joins_the_chat() {
        let db = Database::open_in_memory().expect("database");
        db.save_conversation_launch("run-1", "claude-code", "/w", None)
            .expect("first launch");
        db.bind_conversation_host("run-1", "claude-code:native-1")
            .expect("bind");
        // The resumed host's launch is recorded before it joins the earlier chat.
        db.save_conversation_launch("run-2", "claude-code", "/w", None)
            .expect("second launch");
        db.reattach_conversation("run-1", "run-2", Some("claude-code:native-1"))
            .expect("reattach");
        assert_eq!(db.conversation_id("run-2").expect("id"), "run-1");
        assert_eq!(
            db.conversation_target("run-1")
                .expect("target")
                .map(|t| t.0),
            Some("run-2".to_owned())
        );
        // A host that is the root of a chat with other members is never dropped.
        db.save_conversation_launch("root", "codex", "/w", None)
            .expect("root");
        db.continue_conversation("root", "next").expect("continue");
        db.reattach_conversation("run-1", "root", None)
            .expect_err("a chat's root is not moved");
        assert_eq!(db.conversation_id("next").expect("id"), "root");
    }

    #[test]
    fn a_session_noyce_hosts_is_never_an_outside_ide_chat() {
        let db = Database::open_in_memory().expect("database");
        db.conn
            .execute_batch(
                "INSERT INTO project(id,canonical_key,repo_root,name) VALUES ('p','p','/w','w');
                 INSERT INTO session(id,agent,surface,project_id,state,started_at,last_event_at)
                 VALUES ('codex:hosted','codex','ide','p','idle','2026-12-16T00:00:00Z','2026-12-16T00:00:00Z'),
                        ('codex:editor','codex','ide','p','idle','2026-12-16T00:00:00Z','2026-12-16T00:00:00Z');",
            )
            .expect("seed");
        let surface = |id: &str| -> String {
            db.conn
                .query_row("SELECT surface FROM session WHERE id=?1", [id], |row| {
                    row.get(0)
                })
                .expect("surface")
        };
        db.bind_conversation_host("host-a", "codex:hosted")
            .expect("bind");
        assert_eq!(surface("codex:hosted"), "cli");
        // A genuine editor chat Noyce never hosted keeps its label.
        assert_eq!(surface("codex:editor"), "ide");
    }

    #[test]
    fn a_deleted_conversation_is_hidden_under_every_identity_it_has() {
        let db = Database::open_in_memory().expect("database");
        db.bind_conversation_host("host-a", "codex:native-a")
            .expect("bind");
        db.continue_conversation("host-a", "host-b")
            .expect("continue");
        db.bind_conversation_host("other-host", "codex:other")
            .expect("bind other");
        assert!(db.hidden_conversations().expect("none").is_empty());
        // Deleting by the native id hides the whole conversation, including a later host.
        db.hide_conversation("codex:native-a").expect("hide");
        let hidden = db.hidden_conversations().expect("hidden");
        for id in ["host-a", "host-b", "codex:native-a"] {
            assert!(hidden.contains(id), "{id}");
        }
        assert!(!hidden.contains("other-host") && !hidden.contains("codex:other"));
        db.hide_conversation("codex:native-a")
            .expect("repeat is harmless");
    }

    #[test]
    fn original_request_survives_more_than_a_page_and_switches_but_not_deletion() {
        let db = Database::open_in_memory().expect("db");
        insert_message(&db, "codex:first", "original-goal", 1);
        db.conn
            .execute(
                "UPDATE chat_event SET content=?1 WHERE event_id='original-goal'",
                ["Preserve leap days. STAGING_API_KEY=sk-live-evalfixture0123456789"],
            )
            .expect("content");
        for turn in 2..=5002 {
            insert_message(&db, "codex:first", &format!("later-{turn}"), turn);
        }
        db.bind_conversation_host("first-host", "codex:first")
            .expect("source");
        insert_message(&db, "claude-code:second", "latest-request", 1);
        db.continue_conversation("first-host", "second-host")
            .expect("switch");
        db.bind_conversation_host("second-host", "claude-code:second")
            .expect("target");
        db.conn
            .execute(
                "UPDATE session SET title='Original calendar task' WHERE id='codex:first'",
                [],
            )
            .expect("title");
        assert_eq!(
            db.conversation_title("second-host")
                .expect("title")
                .as_deref(),
            Some("Original calendar task")
        );
        db.conn.execute("UPDATE session SET title=CASE id WHEN 'codex:first' THEN 'Read .noyce/worker/TASK.md and execute all items.' ELSE 'Calendar rollover fixes' END WHERE id IN ('codex:first','claude-code:second')", []).expect("native titles");
        assert_eq!(
            db.conversation_title("second-host")
                .expect("native title")
                .as_deref(),
            Some("Calendar rollover fixes")
        );
        assert_eq!(
            db.conversation_title_candidates("first-host")
                .expect("candidates")[0],
            "Calendar rollover fixes"
        );
        let recent = db
            .conversation_chat("second-host", Some(50), None)
            .expect("recent");
        assert!(!recent.iter().any(|event| event.event_id == "original-goal"));
        let first = db
            .conversation_first_user_event("second-host")
            .expect("query")
            .expect("first");
        assert_eq!(first.event_id, "original-goal");
        assert!(first.content.contains("Preserve leap days"));
        assert!(first.content.contains("sk-live-evalfixture0123456789"));
        let packet = db
            .prepare_handoff("codex:first", "target", vec![])
            .expect("packet")
            .expect("session");
        assert!(packet.prompt_summary.contains("Preserve leap days"));
        assert!(
            !packet
                .prompt_summary
                .contains("sk-live-evalfixture0123456789")
        );
        db.delete_conversation_chat("second-host").expect("delete");
        assert!(
            db.conversation_first_user_event("second-host")
                .expect("query")
                .is_none()
        );
    }

    #[test]
    fn retention_compares_rfc3339_timestamps_by_instant() {
        let db = Database::open_in_memory().expect("db");
        insert_message(&db, "codex:first", "expired", 1);
        insert_message(&db, "codex:first", "recent", 2);
        let mut cutoff = Utc::now() - chrono::Duration::days(1);
        let mut elapsed = cutoff.time().signed_duration_since(chrono::NaiveTime::MIN);
        if elapsed < chrono::Duration::seconds(2) {
            std::thread::sleep(std::time::Duration::from_secs(2));
            cutoff = Utc::now() - chrono::Duration::days(1);
            elapsed = cutoff.time().signed_duration_since(chrono::NaiveTime::MIN);
        }
        let expired = cutoff - elapsed / 2;
        db.conn
            .execute(
                "UPDATE chat_event SET created_at=?1 WHERE event_id='expired'",
                [expired.to_rfc3339()],
            )
            .expect("timestamp");
        assert_eq!(db.purge_chat_events_older_than(1).expect("purge"), 1);
        let remaining = db.get_session_chat("codex:first", None).expect("chat");
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].event_id, "recent");
        insert_message(&db, "codex:first", "expired", 1);
        assert_eq!(
            db.get_session_chat("codex:first", None)
                .expect("chat")
                .len(),
            1
        );
    }

    #[test]
    fn deleted_ids_survive_restart_without_blocking_new_events() {
        let dir = tempfile::tempdir().expect("temp");
        let path = dir.path().join("state.db");
        {
            let db = Database::open(&path).expect("db");
            insert_message(&db, "codex:first", "deleted", 1);
            db.bind_conversation_host("host", "codex:first")
                .expect("bind");
            assert_eq!(db.delete_conversation_chat("host").expect("delete"), 1);
        }
        let db = Database::open(&path).expect("reopen");
        insert_message(&db, "codex:first", "deleted", 1);
        insert_message(&db, "codex:first", "new", 2);
        let events = db.get_session_chat("codex:first", None).expect("chat");
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].event_id, "new");
    }

    #[test]
    fn deletion_marker_does_not_store_the_raw_identifier() {
        let db = Database::open_in_memory().expect("db");
        insert_message(&db, "codex:first", "sensitive-identifier", 1);
        db.delete_session_chat("codex:first").expect("delete");
        let marker: Vec<u8> = db
            .conn
            .query_row(
                "SELECT CAST(event_id AS BLOB) FROM deleted_chat_event",
                [],
                |row| row.get(0),
            )
            .expect("marker");
        assert_ne!(marker, b"sensitive-identifier");
    }

    #[test]
    fn failed_delete_rolls_back_deletion_markers() {
        let db = Database::open_in_memory().expect("db");
        insert_message(&db, "codex:first", "preserved", 1);
        db.conn.execute_batch("CREATE TRIGGER reject_chat_delete BEFORE DELETE ON chat_event BEGIN SELECT RAISE(ABORT, 'injected failure'); END;").expect("trigger");
        assert!(db.delete_session_chat("codex:first").is_err());
        assert_eq!(
            db.get_session_chat("codex:first", None)
                .expect("chat")
                .len(),
            1
        );
        let markers: i64 = db
            .conn
            .query_row("SELECT count(*) FROM deleted_chat_event", [], |row| {
                row.get(0)
            })
            .expect("markers");
        assert_eq!(markers, 0);
    }

    #[test]
    fn v9_upgrade_preserves_chat_and_creates_deletion_markers() {
        let mut db = Database::open_in_memory().expect("db");
        insert_message(&db, "codex:first", "preserved", 1);
        db.conn
            .execute_batch(
                "DROP TABLE deleted_chat_event; DELETE FROM schema_migrations WHERE version=10;",
            )
            .expect("v9 state");
        db.migrate().expect("upgrade");
        db.migrate().expect("repeat");
        assert_eq!(
            db.get_session_chat("codex:first", None)
                .expect("chat")
                .len(),
            1
        );
        db.delete_session_chat("codex:first").expect("delete");
        insert_message(&db, "codex:first", "preserved", 1);
        assert!(
            db.get_session_chat("codex:first", None)
                .expect("chat")
                .is_empty()
        );
    }

    #[test]
    fn switches_page_across_sessions_and_delete_all_owned_history() {
        let db = Database::open_in_memory().expect("db");
        insert_message(&db, "codex:first", "first", 1);
        insert_message(&db, "claude-code:second", "second", 1);
        insert_message(&db, "codex:third", "third", 1);
        db.bind_conversation_host("first-host", "codex:first")
            .expect("source");
        db.continue_conversation("first-host", "second-host")
            .expect("switch");
        db.bind_conversation_host("second-host", "claude-code:second")
            .expect("bind second");
        db.continue_conversation("claude-code:second", "third-host")
            .expect("second switch");
        db.bind_conversation_host("third-host", "codex:third")
            .expect("bind third");
        let recent = db
            .conversation_chat("first-host", Some(2), None)
            .expect("recent");
        assert_eq!(
            recent
                .iter()
                .map(|event| event.event_id.as_str())
                .collect::<Vec<_>>(),
            ["second", "third"]
        );
        assert!(recent[0].turn_index < recent[1].turn_index);
        let earlier = db
            .conversation_chat("codex:third", Some(2), Some("second"))
            .expect("page across switch");
        assert_eq!(earlier[0].event_id, "first");
        assert_eq!(
            db.conversation_id("claude-code:second").expect("root"),
            "first-host"
        );
        assert_eq!(
            db.delete_conversation_chat("second-host").expect("delete"),
            3
        );
        assert!(
            db.conversation_chat("first-host", None, None)
                .expect("empty")
                .is_empty()
        );
    }

    #[test]
    fn member_ids_name_the_conversation_its_hosts_and_native_sessions() {
        let db = Database::open_in_memory().expect("db");
        db.bind_conversation_host("host-a", "codex:first")
            .expect("bind");
        db.continue_conversation("host-a", "host-b")
            .expect("switch");
        db.bind_conversation_host("host-b", "claude-code:second")
            .expect("bind");
        assert_eq!(
            db.conversation_member_ids("claude-code:second")
                .expect("ids"),
            ["claude-code:second", "codex:first", "host-a", "host-b"]
        );
        assert_eq!(
            db.conversation_member_ids("lonely").expect("ids"),
            ["lonely"]
        );
    }

    #[test]
    fn routing_and_pending_context_survive_restart_and_host_replacement() {
        let dir = tempfile::tempdir().expect("temp");
        let path = dir.path().join("state.db");
        {
            let db = Database::open(&path).expect("db");
            insert_message(&db, "codex:first", "saved-message", 1);
            db.bind_conversation_host("original", "codex:first")
                .expect("source");
            db.continue_conversation("original", "target")
                .expect("switch");
            db.save_conversation_launch(
                "target",
                "claude-code",
                "workspace",
                Some("claude-sonnet-4"),
            )
            .expect("metadata");
        }
        let db = Database::open(&path).expect("reopen");
        assert_eq!(
            db.conversation_target("original").expect("target"),
            Some(("target".into(), None, true))
        );
        assert_eq!(
            db.conversation_launch("original")
                .expect("launch")
                .expect("metadata")
                .agent,
            "claude-code"
        );
        db.reattach_conversation("original", "restarted", None)
            .expect("reattach");
        db.bind_conversation_host("restarted", "claude-code:saved")
            .expect("native binding");
        db.conversation_context_delivered("restarted")
            .expect("delivery");
        assert_eq!(
            db.conversation_target("original").expect("target"),
            Some(("restarted".into(), Some("claude-code:saved".into()), false))
        );
        assert_eq!(
            db.conversation_chat("original", None, None)
                .expect("history")[0]
                .content,
            "saved-message"
        );
    }

    fn aliased_conversation() -> Database {
        let db = Database::open_in_memory().expect("db");
        insert_message(&db, "codex:first", "e1", 1);
        insert_message(&db, "codex:second", "e2", 1);
        db.bind_conversation_host("host-1", "codex:first")
            .expect("bind");
        db.bind_conversation_host("host-1", "codex:second")
            .expect("alias");
        db
    }

    #[test]
    fn chat_reads_include_alias_native_sessions() {
        let db = aliased_conversation();
        let ids: Vec<String> = db
            .conversation_chat("host-1", None, None)
            .expect("chat")
            .into_iter()
            .map(|e| e.event_id)
            .collect();
        assert!(
            ids.contains(&"e1".to_owned()) && ids.contains(&"e2".to_owned()),
            "{ids:?}"
        );
    }

    #[test]
    fn deleting_a_chat_covers_alias_natives_and_removes_the_alias_rows() {
        let db = aliased_conversation();
        db.conn
            .execute("INSERT INTO queued_message(id,session_id,text,created_at) VALUES ('q','codex:second','later','t')", [])
            .expect("queued");
        db.delete_conversation_chat("host-1").expect("delete");
        let left: i64 = db
            .conn
            .query_row("SELECT COUNT(*) FROM chat_event", [], |r| r.get(0))
            .expect("count");
        assert_eq!(left, 0);
        let queued: i64 = db
            .conn
            .query_row("SELECT COUNT(*) FROM queued_message", [], |r| r.get(0))
            .expect("count");
        assert_eq!(queued, 0);
        let aliases: i64 = db
            .conn
            .query_row("SELECT COUNT(*) FROM conversation_native_alias", [], |r| {
                r.get(0)
            })
            .expect("count");
        assert_eq!(aliases, 0);
    }

    #[test]
    fn continuing_into_a_placeholder_root_retargets_its_aliases() {
        let db = Database::open_in_memory().expect("db");
        db.conn
            .execute("INSERT INTO conversation_native_alias(native_id,conversation_id) VALUES ('n-late','standalone')", [])
            .expect("alias");
        db.conn.execute("INSERT INTO conversation_member(host_id,conversation_id,native_id,position) VALUES ('standalone','standalone',NULL,0)", []).expect("standalone");
        db.continue_conversation("root-a", "standalone")
            .expect("continue");
        assert_eq!(db.conversation_id("n-late").expect("id"), "root-a");
    }

    #[test]
    fn alias_table_exists_after_upgrading_from_a_file_without_it() {
        // Every released schema predates the table and carries all earlier migration markers
        // (re-running their ALTERs on a current file would fail), so the realistic old file is
        // the current one minus the table. The creation is unconditional and idempotent.
        let mut db = Database::open_in_memory().expect("db");
        db.conn
            .execute_batch("DROP TABLE conversation_native_alias;")
            .expect("older state");
        db.migrate().expect("upgrade");
        db.migrate().expect("repeat");
        db.conn
            .execute(
                "INSERT INTO conversation_native_alias(native_id,conversation_id) VALUES ('n','c')",
                [],
            )
            .expect("table usable");
    }

    #[test]
    fn upgrade_preserves_v8_chat_and_is_idempotent() {
        let mut db = Database::open_in_memory().expect("db");
        insert_message(&db, "codex:first", "preserved", 1);
        db.conn
            .execute_batch(
                "DROP TABLE conversation_member; DROP TABLE conversation_native_alias; DROP TABLE deleted_chat_event; DELETE FROM schema_migrations WHERE version IN (9, 10);",
            )
            .expect("v8 state");
        db.migrate().expect("upgrade");
        db.migrate().expect("repeat");
        assert_eq!(
            db.conversation_chat("codex:first", None, None)
                .expect("chat")[0]
                .content,
            "preserved"
        );
    }

    fn two_bound_sessions() -> Database {
        let db = Database::open_in_memory().expect("db");
        for (host, native) in [("h-dead", "antigravity:a"), ("h-live", "antigravity:b")] {
            db.conn
                .execute(
                    "INSERT OR IGNORE INTO project(id,canonical_key,repo_root,name) VALUES ('p','/w','/w','w')",
                    [],
                )
                .expect("project");
            db.conn
                .execute(
                    "INSERT INTO session(id,agent,surface,project_id,state,started_at,last_event_at) VALUES (?1,'antigravity','cli','p','tool','2026-01-01T00:00:00Z','2026-01-01T00:00:00Z')",
                    [native],
                )
                .expect("session");
            db.bind_conversation_host(host, native).expect("bind");
        }
        db
    }

    fn state_of(db: &Database, id: &str) -> String {
        db.conn
            .query_row("SELECT state FROM session WHERE id=?1", [id], |r| r.get(0))
            .expect("state")
    }

    #[test]
    fn sweep_ends_nothing_when_a_host_known_alive_is_missing_from_the_listing() {
        let db = two_bound_sessions();
        // Wrongly empty listing while a process check found h-dead running.
        assert_eq!(
            db.end_exited_hosted_sessions(&[], &["h-dead".into()])
                .expect("sweep"),
            0
        );
        // Partial listing that dropped a known-alive host.
        assert_eq!(
            db.end_exited_hosted_sessions(&["h-live".into()], &["h-dead".into()])
                .expect("sweep"),
            0
        );
        assert_eq!(state_of(&db, "antigravity:a"), "tool");
        assert_eq!(state_of(&db, "antigravity:b"), "tool");
        // A complete listing that agrees with the process check still ends the dead host.
        assert_eq!(
            db.end_exited_hosted_sessions(&["h-live".into()], &["h-live".into()])
                .expect("sweep"),
            1
        );
        assert_eq!(state_of(&db, "antigravity:a"), "ended");
        assert_eq!(state_of(&db, "antigravity:b"), "tool");
    }

    #[test]
    fn unlisted_bound_hosts_are_the_sweep_candidates() {
        let db = two_bound_sessions();
        let mut candidates = db.unlisted_bound_hosts(&[]).expect("candidates");
        candidates.sort();
        assert_eq!(candidates, ["h-dead", "h-live"]);
        assert_eq!(
            db.unlisted_bound_hosts(&["h-live".into()])
                .expect("candidates"),
            ["h-dead"]
        );
    }

    #[test]
    fn exited_host_ends_its_bound_session_but_not_a_live_one() {
        let db = Database::open_in_memory().expect("db");
        for (host, native) in [("h-dead", "antigravity:a"), ("h-live", "antigravity:b")] {
            db.conn
                .execute(
                    "INSERT OR IGNORE INTO project(id,canonical_key,repo_root,name) VALUES ('p','/w','/w','w')",
                    [],
                )
                .expect("project");
            db.conn
                .execute(
                    "INSERT INTO session(id,agent,surface,project_id,state,started_at,last_event_at) VALUES (?1,'antigravity','cli','p','tool','2026-01-01T00:00:00Z','2026-01-01T00:00:00Z')",
                    [native],
                )
                .expect("session");
            db.bind_conversation_host(host, native).expect("bind");
        }
        assert_eq!(
            db.end_exited_hosted_sessions(&["h-live".into()], &[])
                .expect("sweep"),
            1
        );
        let state = |id: &str| -> String {
            db.conn
                .query_row("SELECT state FROM session WHERE id=?1", [id], |r| r.get(0))
                .expect("state")
        };
        assert_eq!(state("antigravity:a"), "ended");
        assert_eq!(state("antigravity:b"), "tool");
    }

    #[test]
    fn continue_conversation_attaches_preregistered_unattached_host() {
        let db = Database::open_in_memory().expect("db");
        db.bind_conversation_host("source-host", "codex:first")
            .expect("source");
        db.save_conversation_launch(
            "switch-target",
            "antigravity",
            "workspace",
            Some("gemini-4-hydrogen-medium"),
        )
        .expect("pre-register unattached target");
        db.continue_conversation("source-host", "switch-target")
            .expect("attach pre-registered target");
        assert_eq!(
            db.conversation_id("switch-target").expect("root"),
            "source-host"
        );
        assert_eq!(
            db.conversation_target("source-host").expect("target"),
            Some(("switch-target".into(), None, true))
        );
    }

    #[test]
    fn conversation_chat_reclassifies_legacy_harness_wrappers() {
        let db = Database::open_in_memory().expect("db");
        db.conn
            .execute(
                "INSERT INTO project(id,canonical_key,repo_root,name) VALUES ('p','p','fixture','p')",
                [],
            )
            .expect("project");
        db.conn
            .execute(
                "INSERT INTO session(id,agent,surface,project_id,state,started_at,last_event_at) VALUES ('claude:1','claude-code','cli','p','idle','2026-10-30T00:00:00Z','2026-10-30T00:00:00Z')",
                [],
            )
            .expect("session");
        for (idx, (id, content)) in [
            (
                "e1",
                "<task-notification><summary>Build check</summary><result>ok</result></task-notification>",
            ),
            ("e2", "<agent-message from=\"worker\">Done</agent-message>"),
            (
                "e3",
                "<system-reminder>Internal</system-reminder>\nReal user question",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            db.insert_chat_event(&ChatEvent {
                event_id: id.into(),
                session_id: "claude:1".into(),
                turn_index: idx as i64,
                role: ChatRole::User,
                content: content.into(),
                created_at: Utc::now(),
                tool_name: None,
                status: None,
            })
            .expect("insert");
        }
        let events = db.conversation_chat("claude:1", None, None).expect("chat");
        assert_eq!(events.len(), 3);
        assert_eq!(events[0].role, ChatRole::System);
        assert_eq!(events[0].status.as_deref(), Some("task_notification"));
        assert!(events[0].content.contains("Build check"));
        assert_eq!(events[1].role, ChatRole::System);
        assert_eq!(events[1].status.as_deref(), Some("subagent_report"));
        assert!(events[1].content.contains("Subagent report"));
        assert_eq!(events[2].role, ChatRole::User);
        assert_eq!(events[2].content, "Real user question");
    }

    /// A title stored with pasted or IDE markup reads cleanly for handoffs without a repair step.
    #[test]
    fn stored_conversation_title_is_cleaned_on_read() {
        let db = Database::open_in_memory().expect("db");
        db.conn
            .execute(
                "INSERT INTO project(id,canonical_key,repo_root,name) VALUES ('p','p','fixture','p')",
                [],
            )
            .expect("project");
        db.conn
            .execute(
                "INSERT INTO session(id,agent,surface,project_id,state,started_at,last_event_at,title) VALUES ('claude:t','claude-code','cli','p','idle','2026-10-30T00:00:00Z','2026-10-30T00:00:00Z','<ide_opened_file>The user opened the file a.ts in the IDE.</ide_opened_file> Explain the retry loop')",
                [],
            )
            .expect("session");
        assert_eq!(
            db.conversation_title("claude:t").expect("title").as_deref(),
            Some("Explain the retry loop")
        );
    }
}

#[cfg(test)]
mod presentation_tests {
    use crate::Database;

    #[test]
    fn saved_effort_only_matches_the_same_agent_and_model() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("chat.sqlite");
        let db = Database::open(&path).unwrap();
        db.save_chat_effort("codex:test", "codex", "sol", "low")
            .unwrap();
        drop(db);
        let db = Database::open(&path).unwrap();
        assert_eq!(
            db.chat_effort("codex:test", "codex", "sol")
                .unwrap()
                .as_deref(),
            Some("low")
        );
        assert!(
            db.chat_effort("codex:test", "codex", "other")
                .unwrap()
                .is_none()
        );
        assert!(
            db.chat_effort("codex:test", "claude-code", "sol")
                .unwrap()
                .is_none()
        );
        db.hide_conversation("codex:test").unwrap();
        assert!(
            db.chat_effort("codex:test", "codex", "sol")
                .unwrap()
                .is_none()
        );
    }

    // The picker launches `opus`; the transcript then names `claude-opus-5-6` (#987).
    #[test]
    fn saved_effort_follows_a_claude_alias_to_its_full_id() {
        let db = Database::open_in_memory().unwrap();
        let effort = |model: &str| db.chat_effort("chat", "claude-code", model).unwrap();
        db.save_chat_effort("chat", "claude-code", "opus", "high")
            .unwrap();
        assert_eq!(effort("claude-opus-5-6").as_deref(), Some("high"));
        assert_eq!(effort("claude-sonnet-5-6"), None);
        db.save_chat_effort("chat", "claude-code", "opus[1m]", "max")
            .unwrap();
        assert_eq!(effort("claude-opus-5-6").as_deref(), Some("max"));
        db.save_chat_effort("chat", "claude-code", "claude-fable-5-2", "xhigh")
            .unwrap();
        assert_eq!(effort("fable").as_deref(), Some("xhigh"));
        assert_eq!(effort("claude-fable-5-1"), None);
    }

    #[test]
    fn chat_presentation_persists_and_archive_preserves_title() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("chat.sqlite");
        let db = Database::open(&path).unwrap();
        db.rename_chat("codex:test", "Review").unwrap();
        db.archive_chat("codex:test", true).unwrap();
        drop(db);
        let db = Database::open(&path).unwrap();
        assert_eq!(
            db.chat_presentation("codex:test").unwrap(),
            (Some("Review".into()), true)
        );
        db.archive_chat("codex:test", false).unwrap();
        assert_eq!(
            db.chat_presentation("codex:test").unwrap(),
            (Some("Review".into()), false)
        );
    }

    #[test]
    fn remote_exposed_and_after_seq_persist_across_reopen() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("chat.sqlite");
        let mut db = Database::open(&path).unwrap();
        assert!(!db.is_conversation_remote_exposed("codex:r1").unwrap());
        db.set_conversation_remote_exposed("codex:r1", true)
            .unwrap();
        db.rename_chat("codex:r1", "Remote chat").unwrap();
        assert!(db.is_conversation_remote_exposed("codex:r1").unwrap());
        assert_eq!(
            db.chat_presentation("codex:r1").unwrap(),
            (Some("Remote chat".into()), false)
        );

        let now = chrono::Utc::now();
        let project = noyce_core::Project::from_origin(None, "/repo/p1", None);
        let session = noyce_core::Session {
            id: "codex:r1".into(),
            agent: noyce_core::AgentId::Codex,
            surface: noyce_core::Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: None,
            title: Some("Remote chat".into()),
            state: noyce_core::SessionState::Idle,
            pid: None,
            started_at: now,
            last_event_at: now,
        };
        let checkpoint = crate::SourceCheckpoint {
            file_path: "fixture-r1".into(),
            last_read_offset: 10,
            file_size: 10,
            fingerprint: "fixture-r1".into(),
            last_ingested_at: now,
        };
        db.commit_batch(&[project], &[session], &[], &[], &[], &checkpoint)
            .unwrap();
        for idx in 1..=3 {
            db.insert_chat_event(&noyce_core::ChatEvent {
                event_id: format!("e-{idx}"),
                session_id: "codex:r1".into(),
                turn_index: idx,
                role: noyce_core::ChatRole::Assistant,
                content: format!("msg {idx}"),
                tool_name: None,
                status: None,
                created_at: now,
            })
            .unwrap();
        }
        drop(db);

        let db = Database::open(&path).unwrap();
        assert!(db.is_conversation_remote_exposed("codex:r1").unwrap());
        assert!(
            db.remote_exposed_conversations()
                .unwrap()
                .contains("codex:r1")
        );
        let page = db
            .conversation_chat_with_seq("codex:r1", Some(10), None)
            .unwrap();
        assert_eq!(page.len(), 3);
        assert!(page[0].0 < page[1].0 && page[1].0 < page[2].0);
        let delta = db
            .conversation_chat_after_seq("codex:r1", page[0].0, 10)
            .unwrap();
        assert_eq!(delta.len(), 2);
        assert_eq!(delta[0].1.event_id, "e-2");
        assert_eq!(delta[1].1.event_id, "e-3");
    }

    #[test]
    fn v21_migration_upgrades_v20_table_without_remote_exposed() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("v20.sqlite");
        {
            let db = Database::open(&path).unwrap();
            db.rename_chat("codex:pre", "Old title").unwrap();
            db.conn
                .execute_batch(
                    "ALTER TABLE conversation_presentation DROP COLUMN remote_exposed;
                     DELETE FROM schema_migrations WHERE version = 21;",
                )
                .unwrap();
        }
        let db = Database::open(&path).unwrap();
        assert!(!db.is_conversation_remote_exposed("codex:pre").unwrap());
        assert_eq!(
            db.chat_presentation("codex:pre").unwrap(),
            (Some("Old title".into()), false)
        );
        db.set_conversation_remote_exposed("codex:pre", true)
            .unwrap();
        assert!(db.is_conversation_remote_exposed("codex:pre").unwrap());
    }
}

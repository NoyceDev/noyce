use super::*;

/// A laptop-owned message; text is erased after a terminal outcome.
#[derive(serde::Serialize)]
pub struct ScheduledMessage {
    /// Client-generated idempotency key.
    pub id: String,
    /// Stable conversation identity.
    pub conversation_id: String,
    /// Redacted local message, never included in cloud snapshots.
    pub text: String,
    /// UTC Unix deadline in seconds.
    pub due_at: i64,
    /// Pending, delivering, delivered, failed, cancelled, or uncertain.
    pub status: String,
}

/// The words of queued messages whose stored copy had secrets removed, by message id. Kept in
/// this process only: the store never holds a secret, but the agent gets what was written.
static QUEUED_WORDS: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<String, String>>,
> = std::sync::LazyLock::new(Default::default);

fn queued_words() -> std::sync::MutexGuard<'static, std::collections::HashMap<String, String>> {
    QUEUED_WORDS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn remember_words(id: &str, raw: &str, redacted: &str) {
    if raw == redacted {
        queued_words().remove(id);
    } else {
        queued_words().insert(id.to_owned(), raw.to_owned());
    }
}

fn forget_words(id: &str) {
    queued_words().remove(id);
}

impl ScheduledMessage {
    /// The text to give the agent: the words as written while this process still holds them,
    /// else the stored text. `None` when the stored copy had a secret removed and the words
    /// are gone (Noyce restarted): sending it would give the agent `<REDACTED>` instead.
    #[must_use]
    pub fn deliverable_text(&self) -> Option<String> {
        if let Some(words) = queued_words().get(&self.id) {
            return Some(words.clone());
        }
        (!self.text.contains("<REDACTED>")).then(|| self.text.clone())
    }
}

/// Generic durable lifecycle feedback, without conversation content.
#[derive(serde::Serialize)]
pub struct AutomationNotice {
    /// Deduplication key.
    pub id: String,
    /// Conversation to open.
    pub conversation_id: String,
    /// Generic lifecycle description.
    pub message: String,
    /// UTC Unix timestamp in seconds.
    pub created_at: i64,
}

/// Pending push notice metadata queued for opt-in background phone delivery.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingPushNotice {
    /// Deduplication event ID.
    pub id: String,
    /// Optional opaque conversation/session ID for deep-linking (never repo/transcript content).
    pub conversation_id: String,
    /// Redacted notification metadata (`event`, `agent`, `session_title`), if recorded.
    pub payload: Option<noyce_core::notifications::RedactedNotificationPayload>,
}

impl Database {
    /// Persists a redacted message once, returning false for an existing key.
    pub fn schedule_message(
        &self,
        id: &str,
        conversation: &str,
        text: &str,
        due: i64,
    ) -> Result<bool, Error> {
        let root = self.conversation_id(conversation)?;
        let redacted = noyce_core::redact::redact_chat_content(text);
        let existing: Option<(String, String, i64, String)> = self
            .conn
            .query_row(
                "SELECT conversation_id,text,due_at,status FROM scheduled_message WHERE id=?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        if let Some((owner, previous, deadline, status)) = existing {
            if owner != root || deadline != due || (status == "pending" && previous != redacted) {
                return Err(Error::Migration(
                    "Schedule key belongs to a different message".into(),
                ));
            }
            return Ok(false);
        }
        let saved = self.conn.execute("INSERT INTO scheduled_message(id,conversation_id,text,due_at,status,created_at) VALUES (?1,?2,?3,?4,'pending',?5)", params![id,root,redacted,due,Utc::now().timestamp()])? == 1;
        if saved {
            remember_words(id, text, &redacted);
        }
        Ok(saved)
    }

    /// Reads local schedules, bounded to the most recent 200 entries.
    pub fn scheduled_messages(&self, conversation: &str) -> Result<Vec<ScheduledMessage>, Error> {
        let root = self.conversation_id(conversation)?;
        let mut query = self.conn.prepare("SELECT id,conversation_id,text,due_at,status FROM scheduled_message WHERE conversation_id=?1 ORDER BY due_at DESC,rowid DESC LIMIT 200")?;
        Ok(query
            .query_map([root], |r| {
                Ok(ScheduledMessage {
                    id: r.get(0)?,
                    conversation_id: r.get(1)?,
                    text: r.get(2)?,
                    due_at: r.get(3)?,
                    status: r.get(4)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?)
    }

    /// Returns due pending messages in deadline order.
    pub fn due_messages(&self, now: i64) -> Result<Vec<ScheduledMessage>, Error> {
        // Ties keep the order the messages were queued in; ids can be random.
        let mut query = self.conn.prepare("SELECT id,conversation_id,text,due_at,status FROM scheduled_message WHERE status='pending' AND due_at<=?1 ORDER BY due_at,rowid LIMIT 100")?;
        Ok(query
            .query_map([now], |r| {
                Ok(ScheduledMessage {
                    id: r.get(0)?,
                    conversation_id: r.get(1)?,
                    text: r.get(2)?,
                    due_at: r.get(3)?,
                    status: r.get(4)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?)
    }

    /// Atomically claims delivery; a second worker cannot deliver again.
    pub fn claim_message(&self, id: &str) -> Result<bool, Error> {
        Ok(self.conn.execute(
            "UPDATE scheduled_message SET status='delivering',attempted_at=?2 WHERE id=?1 AND status='pending'",
            params![id,Utc::now().timestamp_millis()],
        )? == 1)
    }

    /// Records delivery, failure, or uncertainty. Text is erased only once delivered (the
    /// agent's transcript holds it); a failed or uncertain message keeps its text so the
    /// person can read it and choose to send it again. It is never replayed on its own.
    pub fn finish_message(&self, id: &str, status: &str) -> Result<(), Error> {
        if status == "delivered" {
            forget_words(id);
        }
        self.conn.execute(
            "UPDATE scheduled_message SET status=?2,text=CASE WHEN ?2='delivered' THEN '' ELSE text END,finished_at=unixepoch() WHERE id=?1 AND status='delivering'",
            params![id, status],
        )?;
        Ok(())
    }

    /// Puts a failed or uncertain message back in its conversation's queue because the
    /// person asked to send it again. False when it is not in such a state there.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite failure.
    pub fn requeue_message(&self, conversation: &str, id: &str) -> Result<bool, Error> {
        let root = self.conversation_id(conversation)?;
        Ok(self.conn.execute(
            "UPDATE scheduled_message SET status='pending',due_at=?3,finished_at=NULL WHERE id=?1 AND conversation_id=?2 AND status IN ('failed','uncertain') AND text<>''",
            params![id, root, Utc::now().timestamp()],
        )? == 1)
    }

    /// Clears a failed or uncertain message the person has dealt with, erasing its text.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite failure.
    pub fn dismiss_message(&self, conversation: &str, id: &str) -> Result<bool, Error> {
        let root = self.conversation_id(conversation)?;
        let dismissed = self.conn.execute(
            "UPDATE scheduled_message SET status='dismissed',text='' WHERE id=?1 AND conversation_id=?2 AND status IN ('failed','uncertain')",
            params![id, root],
        )? == 1;
        if dismissed {
            forget_words(id);
        }
        Ok(dismissed)
    }

    /// Returns a claimed message to the queue after the agent refused to take it, so the
    /// next pass tries again. Only for refusals that happen before any text is sent (the
    /// agent is busy or not at its prompt); a claim whose delivery may have started is
    /// finished as uncertain instead and never replayed.
    ///
    /// # Errors
    /// Returns [`Error`] if the row cannot be updated.
    pub fn release_message(&self, id: &str) -> Result<(), Error> {
        self.conn.execute(
            "UPDATE scheduled_message SET status='pending' WHERE id=?1 AND status='delivering'",
            [id],
        )?;
        Ok(())
    }

    /// Cancels a pending message only within its owning conversation.
    pub fn cancel_message(&self, conversation: &str, id: &str) -> Result<bool, Error> {
        let root = self.conversation_id(conversation)?;
        let cancelled = self.conn.execute("UPDATE scheduled_message SET status='cancelled',text='',finished_at=unixepoch() WHERE id=?1 AND conversation_id=?2 AND status='pending'",params![id,root])? == 1;
        if cancelled {
            forget_words(id);
        }
        Ok(cancelled)
    }

    /// Moves a pending message ahead of everything else waiting in its conversation and makes
    /// it due now, so it is the next one delivered. False if it is not pending in that conversation.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite failure.
    pub fn send_message_now(&self, conversation: &str, id: &str) -> Result<bool, Error> {
        let root = self.conversation_id(conversation)?;
        Ok(self.conn.execute(
            "UPDATE scheduled_message SET due_at=MIN(?3,(SELECT MIN(due_at) FROM scheduled_message WHERE conversation_id=?2 AND status='pending'))-1 WHERE id=?1 AND conversation_id=?2 AND status='pending'",
            params![id, root, Utc::now().timestamp()],
        )? == 1)
    }

    /// Makes every pending message in a conversation due now, keeping their order: all deadlines
    /// move back by the same amount. Returns how many are waiting.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite failure.
    pub fn make_queue_due(&self, conversation: &str) -> Result<usize, Error> {
        let root = self.conversation_id(conversation)?;
        self.conn.execute(
            "UPDATE scheduled_message SET due_at=due_at-MAX(0,(SELECT MAX(due_at) FROM scheduled_message WHERE conversation_id=?1 AND status='pending')-?2) WHERE conversation_id=?1 AND status='pending'",
            params![root, Utc::now().timestamp()],
        )?;
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM scheduled_message WHERE conversation_id=?1 AND status='pending'",
            [root],
            |r| r.get::<_, i64>(0),
        )? as usize)
    }

    /// Moves a pending message to a new delivery time within its owning conversation. False if it
    /// is no longer waiting there.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite failure.
    pub fn reschedule_message(
        &self,
        conversation: &str,
        id: &str,
        due: i64,
    ) -> Result<bool, Error> {
        let root = self.conversation_id(conversation)?;
        Ok(self.conn.execute(
            "UPDATE scheduled_message SET due_at=?3 WHERE id=?1 AND conversation_id=?2 AND status='pending'",
            params![id, root, due],
        )? == 1)
    }

    /// Updates the text of a pending queued message within its owning conversation.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite failure.
    pub fn update_scheduled_message(
        &self,
        conversation: &str,
        id: &str,
        text: &str,
    ) -> Result<bool, Error> {
        let root = self.conversation_id(conversation)?;
        let redacted = noyce_core::redact::redact_chat_content(text);
        let updated = self.conn.execute(
            "UPDATE scheduled_message SET text=?3 WHERE id=?1 AND conversation_id=?2 AND status='pending'",
            params![id, root, redacted],
        )? == 1;
        if updated {
            remember_words(id, text, &redacted);
        }
        Ok(updated)
    }

    /// Looks up a single scheduled/queued message by id within its owning conversation.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite failure.
    pub fn get_scheduled_message(
        &self,
        conversation: &str,
        id: &str,
    ) -> Result<Option<ScheduledMessage>, Error> {
        let root = self.conversation_id(conversation)?;
        self.conn
            .query_row(
                "SELECT id,conversation_id,text,due_at,status FROM scheduled_message WHERE id=?1 AND conversation_id=?2",
                params![id, root],
                |r| {
                    Ok(ScheduledMessage {
                        id: r.get(0)?,
                        conversation_id: r.get(1)?,
                        text: r.get(2)?,
                        due_at: r.get(3)?,
                        status: r.get(4)?,
                    })
                },
            )
            .optional()
            .map_err(Into::into)
    }

    /// Finds the conversation that owns a scheduled message, so a caller that only knows the
    /// message ID (the CLI's `schedule cancel`) can still act on it.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite failure.
    pub fn scheduled_message_conversation(&self, id: &str) -> Result<Option<String>, Error> {
        self.conn
            .query_row(
                "SELECT conversation_id FROM scheduled_message WHERE id=?1",
                [id],
                |r| r.get(0),
            )
            .optional()
            .map_err(Into::into)
    }

    /// Cancels and erases pending messages when chat history is deleted.
    pub fn cancel_conversation_schedules(&self, conversation: &str) -> Result<(), Error> {
        let root = self.conversation_id(conversation)?;
        self.conn.execute("UPDATE scheduled_message SET status='cancelled',text='',finished_at=unixepoch() WHERE conversation_id=?1 AND status='pending'",[root])?;
        Ok(())
    }

    /// Recovers interrupted delivery without replay and expires terminal metadata.
    pub fn recover_scheduled_messages(&self) -> Result<(), Error> {
        self.conn.execute("INSERT OR IGNORE INTO automation_notice(id,conversation_id,message,created_at) SELECT 'interrupted:'||id,conversation_id,'Delivery of a queued message was interrupted. Its text is kept in the queue: check the chat, then send it again or dismiss it.',unixepoch() FROM scheduled_message WHERE status='delivering'",[])?;
        self.conn.execute(
            "UPDATE scheduled_message SET status='uncertain',finished_at=unixepoch() WHERE status='delivering'",
            [],
        )?;
        self.conn.execute("DELETE FROM scheduled_message WHERE status NOT IN ('pending','delivering') AND COALESCE(finished_at,created_at)<?1",[Utc::now().timestamp()-30*86400])?;
        Ok(())
    }

    /// Records generic lifecycle feedback once; returns whether it was new.
    pub fn automation_notice(
        &self,
        id: &str,
        conversation: &str,
        message: &str,
    ) -> Result<bool, Error> {
        Ok(self.conn.execute("INSERT OR IGNORE INTO automation_notice(id,conversation_id,message,created_at) VALUES (?1,?2,?3,?4)",params![id,self.conversation_id(conversation)?,message,Utc::now().timestamp()])? == 1)
    }

    /// Records a redacted notification once alongside structured push metadata.
    ///
    /// # Errors
    /// Returns [`Error`] if serialization or SQLite insert fails.
    pub fn automation_notice_with_push(
        &self,
        id: &str,
        conversation: &str,
        message: &str,
        payload: &noyce_core::notifications::RedactedNotificationPayload,
    ) -> Result<bool, Error> {
        let encoded = serde_json::to_string(payload)?;
        Ok(self.conn.execute("INSERT OR IGNORE INTO automation_notice(id,conversation_id,message,created_at,push_payload) VALUES (?1,?2,?3,?4,?5)",params![id,self.conversation_id(conversation)?,message,Utc::now().timestamp(),encoded])? == 1)
    }

    /// Returns recent generic lifecycle notifications for desktop and Remote.
    pub fn automation_notices(&self) -> Result<Vec<AutomationNotice>, Error> {
        let mut query = self.conn.prepare("SELECT id,conversation_id,message,created_at FROM automation_notice WHERE id NOT LIKE 'reset-ready:%' ORDER BY created_at DESC,rowid DESC LIMIT 100")?;
        Ok(query
            .query_map([], |r| {
                Ok(AutomationNotice {
                    id: r.get(0)?,
                    conversation_id: r.get(1)?,
                    message: r.get(2)?,
                    created_at: r.get(3)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?)
    }
}

impl Database {
    /// Returns persisted notification preferences or [`NotificationSettings::default`].
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite query failure.
    pub fn get_notification_settings(
        &self,
    ) -> Result<noyce_core::notifications::NotificationSettings, Error> {
        let mut query = self.conn.prepare("SELECT approval_waiting, turn_finished, turn_finished_min_minutes, limit_low, limit_reset FROM notification_settings WHERE id = 1 LIMIT 1")?;
        let row = query
            .query_row([], |row| {
                Ok(noyce_core::notifications::NotificationSettings {
                    approval_waiting: row.get::<_, i64>(0)? != 0,
                    turn_finished: row.get::<_, i64>(1)? != 0,
                    turn_finished_min_minutes: row
                        .get::<_, i64>(2)?
                        .clamp(0, 1440)
                        .try_into()
                        .unwrap_or(2),
                    limit_low: row.get::<_, i64>(3)? != 0,
                    limit_reset: row.get::<_, i64>(4)? != 0,
                    ..Default::default()
                })
            })
            .optional()?;
        let mut settings = row.unwrap_or_default();
        settings.session_stopped = settings.turn_finished;
        settings.needs_attention = settings.approval_waiting;
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM desktop_preferences WHERE key='notification_filters'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(value) =
            raw.and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        {
            settings.session_stopped = value["session_stopped"]
                .as_bool()
                .unwrap_or(settings.session_stopped);
            settings.needs_attention = value["needs_attention"]
                .as_bool()
                .unwrap_or(settings.needs_attention);
            settings.budget_alert = value["budget_alert"].as_bool().unwrap_or(true);
            settings.managed_only = value["managed_only"].as_bool().unwrap_or(false);
        }
        Ok(settings)
    }

    /// Saves notification preferences atomically.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite update failure.
    pub fn save_notification_settings(
        &self,
        settings: &noyce_core::notifications::NotificationSettings,
    ) -> Result<(), Error> {
        let s = settings.clone().sanitized();
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            r#"INSERT INTO notification_settings(id, approval_waiting, turn_finished, turn_finished_min_minutes, limit_low, limit_reset, updated_at)
                   VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6)
                   ON CONFLICT(id) DO UPDATE SET
                       approval_waiting = excluded.approval_waiting,
                       turn_finished = excluded.turn_finished,
                       turn_finished_min_minutes = excluded.turn_finished_min_minutes,
                       limit_low = excluded.limit_low,
                       limit_reset = excluded.limit_reset,
                       updated_at = excluded.updated_at"#,
            params![
                i64::from(s.approval_waiting),
                i64::from(s.turn_finished),
                i64::from(s.turn_finished_min_minutes),
                i64::from(s.limit_low),
                i64::from(s.limit_reset),
                Utc::now().to_rfc3339()
            ],
        )?;
        let filters = serde_json::json!({"session_stopped":s.session_stopped,"needs_attention":s.needs_attention,"budget_alert":s.budget_alert,"managed_only":s.managed_only});
        tx.execute("INSERT INTO desktop_preferences(key,value) VALUES ('notification_filters',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value", [filters.to_string()])?;
        tx.commit()?;
        Ok(())
    }

    /// Lists recent generic notices awaiting opt-in background delivery.
    ///
    /// # Errors
    /// Returns an error if pending notices cannot be read.
    pub fn pending_push_notices(&self) -> Result<Vec<String>, Error> {
        Ok(self
            .pending_push_notices_with_meta()?
            .into_iter()
            .map(|n| n.id)
            .collect())
    }

    /// Lists recent notices with redacted structured metadata awaiting Web Push delivery.
    ///
    /// # Errors
    /// Returns an error if pending notices cannot be read.
    pub fn pending_push_notices_with_meta(&self) -> Result<Vec<PendingPushNotice>, Error> {
        let mut query = self.conn.prepare("SELECT id, COALESCE(conversation_id, ''), push_payload FROM automation_notice WHERE pushed=0 AND id NOT LIKE 'reset-ready:%' AND created_at>=?1 ORDER BY rowid LIMIT 5")?;
        Ok(query
            .query_map([Utc::now().timestamp() - 120], |row| {
                let id: String = row.get(0)?;
                let conversation_id: String = row.get(1)?;
                let raw_payload: Option<String> = row.get(2)?;
                let payload = raw_payload.and_then(|json| {
                    serde_json::from_str::<noyce_core::notifications::RedactedNotificationPayload>(
                        &json,
                    )
                    .ok()
                });
                Ok(PendingPushNotice {
                    id,
                    conversation_id,
                    payload,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?)
    }

    /// Marks a background notice accepted after the authenticated server acknowledges it.
    ///
    /// # Errors
    /// Returns an error if delivery state cannot be saved.
    pub fn mark_notice_pushed(&self, id: &str) -> Result<(), Error> {
        self.conn
            .execute("UPDATE automation_notice SET pushed=1 WHERE id=?1", [id])?;
        Ok(())
    }

    /// Claims a bounded batch of recent OS notifications exactly once.
    pub fn claim_automation_notices(&self) -> Result<Vec<String>, Error> {
        let mut query=self.conn.prepare("UPDATE automation_notice SET notified=1 WHERE id IN (SELECT id FROM automation_notice WHERE notified=0 AND id NOT LIKE 'reset-ready:%' AND created_at>=?1 ORDER BY rowid LIMIT 5) RETURNING message")?;
        Ok(query
            .query_map([Utc::now().timestamp() - 120], |r| r.get(0))?
            .collect::<Result<Vec<_>, _>>()?)
    }

    /// Last claimed scheduled delivery, used to wait for fresh native idle evidence.
    pub fn last_scheduled_attempt(&self, conversation: &str) -> Result<Option<i64>, Error> {
        let root = self.conversation_id(conversation)?;
        Ok(self.conn.query_row(
            "SELECT MAX(attempted_at) FROM scheduled_message WHERE conversation_id=?1",
            [root],
            |r| r.get(0),
        )?)
    }

    /// Looks up a lifecycle key without a bounded UI list affecting deduplication.
    pub fn has_automation_notice(&self, id: &str) -> Result<bool, Error> {
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM automation_notice WHERE id=?1)",
            [id],
            |r| r.get(0),
        )?)
    }

    /// Expires terminal records and generic lifecycle feedback after 30 days.
    pub fn expire_automation_records(&self) -> Result<(), Error> {
        let cutoff = Utc::now().timestamp() - 30 * 86400;
        self.conn.execute("DELETE FROM scheduled_message WHERE status NOT IN ('pending','delivering') AND COALESCE(finished_at,created_at)<?1",[cutoff])?;
        self.conn.execute(
            "DELETE FROM automation_notice WHERE created_at<?1",
            [cutoff],
        )?;
        crate::jake::expire(&self.conn, Utc::now() - chrono::Duration::days(30))
    }

    /// Whether a confirmed reset permits retry after this exact observed error.
    pub fn quota_reset_ready(&self, native: &str, event_at: DateTime<Utc>) -> Result<bool, Error> {
        let key = format!("reset-ready:{native}:{}", event_at.to_rfc3339());
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM automation_notice WHERE id=?1)",
            [key],
            |r| r.get(0),
        )?)
    }

    /// Recent lifecycle events, excluding text and tool output.
    pub fn automation_events(&self) -> Result<Vec<(i64, String, String, String)>, Error> {
        let mut query=self.conn.prepare("SELECT id,session_id,kind,timestamp FROM activity_event WHERE kind IN ('rate_limited','approval_wait','error') AND julianday(timestamp)>=julianday('now','-30 minutes') ORDER BY id DESC LIMIT 100")?;
        Ok(query
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<Result<Vec<_>, _>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn background_delivery_is_independent_of_desktop_claim_and_can_retry() {
        let db = Database::open_in_memory().expect("db");
        db.automation_notice("completed:test", "", "Ready")
            .expect("notice");
        assert_eq!(db.claim_automation_notices().expect("desktop").len(), 1);
        assert_eq!(db.pending_push_notices().expect("push").len(), 1);
        assert_eq!(db.pending_push_notices().expect("retry").len(), 1);
        db.mark_notice_pushed("completed:test").expect("accepted");
        assert!(db.pending_push_notices().expect("once").is_empty());
    }
    #[test]
    fn notification_settings_persist_and_push_metadata_roundtrips() {
        let db = Database::open_in_memory().expect("db");
        let defaults = db.get_notification_settings().expect("defaults");
        assert!(defaults.approval_waiting);
        assert_eq!(defaults.turn_finished_min_minutes, 2);

        let updated = noyce_core::notifications::NotificationSettings {
            approval_waiting: false,
            turn_finished: true,
            turn_finished_min_minutes: 5,
            managed_only: true,
            needs_attention: false,
            session_stopped: false,
            budget_alert: false,
            limit_low: false,
            limit_reset: true,
        };
        db.save_notification_settings(&updated).expect("save");
        assert_eq!(db.get_notification_settings().expect("reload"), updated);

        let payload = noyce_core::notifications::RedactedNotificationPayload {
            event: noyce_core::notifications::NotificationEventKind::TurnFinished,
            agent: "Codex".into(),
            session_title: "Build suite".into(),
        };
        assert!(
            db.automation_notice_with_push(
                "completed:codex:s1",
                "conv-1",
                "[Codex] Build suite: Turn finished",
                &payload,
            )
            .expect("insert")
        );
        // Stale notice (>120s old, e.g. from offline host) is suppressed from push queue.
        db.conn
            .execute(
                "INSERT INTO automation_notice(id,conversation_id,message,created_at,pushed) VALUES ('stale:1','conv-1','Old',?1,0)",
                [Utc::now().timestamp() - 300],
            )
            .expect("stale insert");
        let pending = db.pending_push_notices_with_meta().expect("pending");
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].conversation_id, "conv-1");
        assert_eq!(pending[0].payload, Some(payload));
    }
    #[test]
    fn native_notices_are_claimed_once_and_internal_reset_markers_stay_hidden() {
        let db = Database::open_in_memory().expect("db");
        assert!(
            db.automation_notice("saved", "conversation", "Saved on laptop.")
                .expect("notice")
        );
        assert!(
            !db.automation_notice("saved", "conversation", "Duplicate.")
                .expect("duplicate")
        );
        db.automation_notice("reset-ready:fixture", "conversation", "Internal marker.")
            .expect("marker");
        assert_eq!(
            db.claim_automation_notices().expect("claim"),
            vec!["Saved on laptop."]
        );
        assert!(
            db.claim_automation_notices()
                .expect("claimed once")
                .is_empty()
        );
        assert_eq!(db.automation_notices().expect("visible").len(), 1);
    }
    #[test]
    fn queued_messages_go_in_the_order_sent_and_send_now_jumps_the_queue() {
        let db = Database::open_in_memory().expect("db");
        // Phone ids are random, so their order must not decide delivery.
        for (id, text) in [("zz", "first"), ("aa", "second"), ("mm", "third")] {
            db.schedule_message(id, "chat", text, 0).expect("queue");
        }
        let order = |db: &Database| -> Vec<String> {
            db.due_messages(Utc::now().timestamp())
                .expect("due")
                .into_iter()
                .map(|m| m.text)
                .collect()
        };
        assert_eq!(order(&db), ["first", "second", "third"]);
        assert!(db.send_message_now("chat", "mm").expect("jump"));
        assert_eq!(order(&db), ["third", "first", "second"]);
        // Only a pending message in its own chat can jump.
        assert!(!db.send_message_now("other", "aa").expect("wrong chat"));
        db.cancel_message("chat", "aa").expect("cancel");
        assert!(!db.send_message_now("chat", "aa").expect("cancelled"));
    }
    #[test]
    fn a_waiting_message_can_be_moved_to_a_new_time_until_it_goes() {
        let db = Database::open_in_memory().expect("db");
        let later = Utc::now().timestamp() + 3600;
        db.schedule_message("one", "chat", "hello", later)
            .expect("schedule");
        assert!(
            db.reschedule_message("chat", "one", later + 600)
                .expect("move")
        );
        assert_eq!(
            db.scheduled_messages("chat").expect("list")[0].due_at,
            later + 600
        );
        // Not from another chat, and not once it is no longer waiting.
        assert!(
            !db.reschedule_message("other", "one", later)
                .expect("wrong chat")
        );
        db.cancel_message("chat", "one").expect("cancel");
        assert!(
            !db.reschedule_message("chat", "one", later)
                .expect("cancelled")
        );
    }
    #[test]
    fn cancelled_future_schedule_expires_after_its_outcome_not_its_deadline() {
        let db = Database::open_in_memory().expect("db");
        db.schedule_message(
            "future",
            "conversation",
            "hello",
            Utc::now().timestamp() + 90 * 86400,
        )
        .expect("save");
        db.cancel_message("conversation", "future").expect("cancel");
        db.expire_automation_records().expect("recent outcome");
        assert_eq!(
            db.scheduled_messages("conversation").expect("recent").len(),
            1
        );
        db.conn
            .execute(
                "UPDATE scheduled_message SET finished_at=?1",
                [Utc::now().timestamp() - 31 * 86400],
            )
            .expect("advance retention age");
        db.expire_automation_records().expect("expire");
        assert!(
            db.scheduled_messages("conversation")
                .expect("expired")
                .is_empty()
        );
    }
    #[test]
    fn reused_schedule_key_cannot_acknowledge_a_different_message() {
        let db = Database::open_in_memory().expect("db");
        db.schedule_message("one", "first", "original", 1)
            .expect("save");
        assert!(
            db.schedule_message("one", "second", "different", 2)
                .is_err()
        );
        assert_eq!(
            db.scheduled_messages("first").expect("list")[0].text,
            "original"
        );
    }
    #[test]
    fn schedules_survive_restart_and_interrupted_delivery_is_not_replayed() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("state.db");
        let now = Utc::now().timestamp();
        {
            let db = Database::open(&path).expect("db");
            assert!(
                db.schedule_message("one", "conversation", "hello", now)
                    .expect("save")
            );
            assert!(
                !db.schedule_message("one", "conversation", "hello", now)
                    .expect("retry")
            );
        }
        let db = Database::open(&path).expect("reopen");
        assert_eq!(db.due_messages(now - 1).expect("future").len(), 0);
        let due = db.due_messages(now).expect("due");
        assert_eq!(due[0].text, "hello");
        assert!(db.claim_message("one").expect("claim"));
        db.recover_scheduled_messages().expect("recover");
        assert!(db.due_messages(now + 1).expect("no replay").is_empty());
        let messages = db.scheduled_messages("conversation").expect("list");
        assert_eq!(messages[0].status, "uncertain");
        // Kept so the person can recover it; only an explicit request queues it again.
        assert_eq!(messages[0].text, "hello");
        assert!(!db.requeue_message("other", "one").expect("wrong owner"));
        assert!(db.requeue_message("conversation", "one").expect("resend"));
        // Requeued for now: read the clock again, since a slow run can pass a second boundary.
        assert_eq!(
            db.due_messages(Utc::now().timestamp() + 1)
                .expect("due again")[0]
                .text,
            "hello"
        );
    }
    #[test]
    fn queued_words_with_a_secret_reach_the_agent_but_are_never_stored() {
        let db = Database::open_in_memory().expect("db");
        let now = Utc::now().timestamp();
        let words = "use OPENAI_API_KEY=sk-live-abcdefghijklmnopqrstuvwxyz0123456789 for the test";
        assert!(
            db.schedule_message("secret-1", "chat", words, now)
                .expect("save")
        );
        let stored = db
            .get_scheduled_message("chat", "secret-1")
            .expect("read")
            .expect("row");
        assert!(!stored.text.contains("sk-live"), "{}", stored.text);
        assert_eq!(stored.deliverable_text().as_deref(), Some(words));
        // After a restart the words are gone: the redacted copy is not offered as the message.
        forget_words("secret-1");
        assert_eq!(stored.deliverable_text(), None);
        // A message with nothing to remove is delivered from the store as before.
        assert!(
            db.schedule_message("plain-1", "chat", "hello", now)
                .expect("save")
        );
        let plain = db
            .get_scheduled_message("chat", "plain-1")
            .expect("read")
            .expect("row");
        assert_eq!(plain.deliverable_text().as_deref(), Some("hello"));
    }

    #[test]
    fn making_the_queue_due_keeps_its_order() {
        let db = Database::open_in_memory().expect("db");
        let now = Utc::now().timestamp();
        db.schedule_message("c", "chat", "third", now + 300)
            .expect("c");
        db.schedule_message("a", "chat", "first", now + 100)
            .expect("a");
        db.schedule_message("b", "chat", "second", now + 200)
            .expect("b");
        assert_eq!(db.make_queue_due("chat").expect("due"), 3);
        let order: Vec<String> = db
            .due_messages(now)
            .expect("due")
            .into_iter()
            .map(|m| m.text)
            .collect();
        assert_eq!(order, ["first", "second", "third"]);
    }
    #[test]
    fn delivered_text_is_erased_but_failed_text_is_kept_until_dismissed() {
        let db = Database::open_in_memory().expect("db");
        db.schedule_message("a", "c", "sent", 1).expect("a");
        db.schedule_message("b", "c", "lost", 1).expect("b");
        assert!(db.claim_message("a").expect("claim a"));
        assert!(db.claim_message("b").expect("claim b"));
        db.finish_message("a", "delivered").expect("finish a");
        db.finish_message("b", "uncertain").expect("finish b");
        let text = |id: &str| {
            db.scheduled_messages("c")
                .expect("list")
                .into_iter()
                .find(|m| m.id == id)
                .map(|m| m.text)
        };
        assert_eq!(text("a").as_deref(), Some(""));
        assert_eq!(text("b").as_deref(), Some("lost"));
        assert!(!db.requeue_message("c", "a").expect("delivered stays"));
        assert!(db.dismiss_message("c", "b").expect("dismiss"));
        assert_eq!(text("b").as_deref(), Some(""));
        assert!(!db.requeue_message("c", "b").expect("dismissed stays"));
    }
    #[test]
    fn cancellation_is_scoped_and_chat_deletion_erases_scheduled_text() {
        let db = Database::open_in_memory().expect("db");
        db.schedule_message("one", "conversation", "hello", 1)
            .expect("save");
        assert!(!db.cancel_message("other", "one").expect("wrong owner"));
        db.delete_conversation_chat("conversation").expect("delete");
        let messages = db.scheduled_messages("conversation").expect("list");
        assert_eq!(messages[0].status, "cancelled");
        assert!(messages[0].text.is_empty());
    }
}

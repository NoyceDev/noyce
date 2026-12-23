//! The model price list, custom model pricing and subscriptions.

use super::*;
use chrono::NaiveDate;
use noyce_core::pricing::{PriceList, TokenBreakdown};
use std::sync::Arc;

/// The model price list in use.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PriceListStatus {
    /// When a price in the list last changed.
    pub updated: DateTime<Utc>,
    /// When Noyce last looked for a newer list; none when it never has.
    pub checked_at: Option<DateTime<Utc>>,
}

/// User-configured custom model pricing rate override.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct CustomModelPricing {
    /// Pattern to match against model identifier (e.g. `claude-3-5-sonnet`, `gemini`).
    pub model_pattern: String,
    /// Uncached input tokens USD per 1M tokens.
    pub input_per_mtok_usd: f64,
    /// Output & reasoning tokens USD per 1M tokens.
    pub output_per_mtok_usd: f64,
    /// Cached input tokens USD per 1M tokens read.
    pub cache_read_per_mtok_usd: f64,
    /// Timestamp of last modification.
    pub updated_at: String,
}

/// Tokens a custom price bills as input: Codex counts cached tokens inside its input, the other
/// agents beside it. Custom prices have no cache write price, so writes cost the input price.
pub(crate) const CUSTOM_INPUT: &str = "CASE WHEN s.agent IN ('codex', 'gemini-cli') \
     THEN MAX(u.input_tokens - u.cache_read_tokens, 0) \
     ELSE u.input_tokens + u.cache_write_5m_tokens + u.cache_write_1h_tokens END";

impl CustomModelPricing {
    /// The price for `model`: the longest pattern in its name, so a price for `claude-opus-5-5`
    /// wins over one for `claude-opus-5`.
    pub(crate) fn find<'a>(prices: &'a [Self], model: &str) -> Option<&'a Self> {
        let model = model.to_lowercase();
        prices
            .iter()
            .filter(|price| model.contains(&price.model_pattern.to_lowercase()))
            .max_by_key(|price| price.model_pattern.len())
    }

    /// What these tokens cost, and what reading them from the cache saved.
    pub(crate) fn cost(&self, input: f64, output: f64, cache_read: f64) -> (f64, f64) {
        let usd = |tokens: f64, rate: f64| tokens / 1_000_000.0 * rate;
        let read = usd(cache_read, self.cache_read_per_mtok_usd);
        (
            usd(input, self.input_per_mtok_usd) + usd(output, self.output_per_mtok_usd) + read,
            (usd(cache_read, self.input_per_mtok_usd) - read).max(0.0),
        )
    }
}

const PRICE_UPDATES: &str = "price_updates_enabled";

/// Prices the stored turns from `since` on with `list`. A cost the agent or provider reported
/// is theirs and stays.
fn price_again(
    tx: &rusqlite::Transaction<'_>,
    list: &PriceList,
    since: NaiveDate,
) -> Result<(), Error> {
    let mut read = tx.prepare(
        "SELECT u.rowid, u.timestamp, u.model, s.agent, u.input_tokens, u.output_tokens,
                u.reasoning_tokens, u.cache_read_tokens, u.cache_write_5m_tokens,
                u.cache_write_1h_tokens, u.cost_usd, u.cache_savings_usd, u.cost_basis
         FROM usage_record u JOIN session s ON s.id = u.session_id
         WHERE u.cost_basis IN ('estimated', 'unknown')",
    )?;
    let mut write = tx.prepare(
        "UPDATE usage_record SET cost_usd = ?2, cache_savings_usd = ?3, cost_basis = ?4,
                pricing_version = ?5 WHERE rowid = ?1",
    )?;
    let mut rows = read.query([])?;
    let mut changes = Vec::new();
    while let Some(row) = rows.next()? {
        let Ok(at) = row
            .get_ref(1)?
            .as_str()
            .unwrap_or_default()
            .parse::<DateTime<Utc>>()
        else {
            continue;
        };
        if at.date_naive() < since {
            continue;
        }
        let tokens = |column| {
            row.get::<_, i64>(column)
                .map(|count| u64::try_from(count).unwrap_or(0))
        };
        let mut usage = TokenBreakdown {
            input_tokens: tokens(4)?,
            output_tokens: tokens(5)?,
            reasoning_tokens: tokens(6)?,
            cache_read_tokens: tokens(7)?,
            cache_write_5m_tokens: tokens(8)?,
            cache_write_1h_tokens: tokens(9)?,
        };
        // These agents' stored input includes the cached tokens.
        if matches!(row.get_ref(3)?.as_str(), Ok("codex" | "gemini-cli")) {
            usage = usage.without_cached_input();
        }
        let cost = list.cost(row.get_ref(2)?.as_str().unwrap_or_default(), &usage, at);
        let same = (row.get::<_, f64>(10)? - cost.cost_usd).abs() < 1e-12
            && (row.get::<_, f64>(11)? - cost.cache_savings_usd).abs() < 1e-12
            && row.get_ref(12)?.as_str() == Ok(cost.cost_basis.as_str());
        if !same {
            changes.push((row.get::<_, i64>(0)?, cost));
        }
    }
    drop(rows);
    for (id, cost) in changes {
        write.execute(params![
            id,
            cost.cost_usd,
            cost.cache_savings_usd,
            cost.cost_basis.as_str(),
            cost.pricing_version
        ])?;
    }
    Ok(())
}

impl Database {
    /// Puts the newest price list this computer has in use: the one it downloaded, or the copy
    /// in this build when that is newer. The first time, every stored turn is priced again,
    /// because older builds had one price per model and got many of them wrong.
    pub(crate) fn load_price_list(&mut self) -> Result<(), Error> {
        let bundled = PriceList::bundled();
        match self.stored_price_list()? {
            Some(stored) if stored.updated() >= bundled.updated() => {
                noyce_core::pricing::use_list(Arc::new(stored));
                Ok(())
            }
            _ => self.use_price_list(PriceList::bundled_json()).map(|_| ()),
        }
    }

    fn stored_price_list(&self) -> Result<Option<PriceList>, Error> {
        let json: Option<String> = self
            .conn
            .query_row("SELECT json FROM price_list WHERE id = 1", [], |row| {
                row.get(0)
            })
            .optional()?;
        // A list this build cannot read counts as none: the bundled copy takes its place.
        Ok(json.and_then(|json| PriceList::parse(&json).ok()))
    }

    /// Stores `json` as the price list, uses it from now on, and prices again the turns from the
    /// first day on which it disagrees with the list before it. Prices are dated, so a price
    /// that changes today leaves older turns alone. Returns whether any price differs.
    ///
    /// # Errors
    /// Returns [`Error::InvalidInput`] for a list that is malformed or older than the one in
    /// use, and [`Error`] on SQLite failure. Nothing changes then.
    pub fn use_price_list(&mut self, json: &str) -> Result<bool, Error> {
        let list = PriceList::parse(json).map_err(|e| Error::InvalidInput(e.to_string()))?;
        let stored = self.stored_price_list()?;
        if stored
            .as_ref()
            .is_some_and(|stored| stored.updated() > list.updated())
        {
            return Err(Error::InvalidInput(
                "the price list is older than the one in use".to_owned(),
            ));
        }
        let since = stored.map_or(Some(NaiveDate::MIN), |stored| list.differs_from(&stored));
        let tx = self.conn.transaction()?;
        if let Some(since) = since {
            price_again(&tx, &list, since)?;
        }
        tx.execute(
            "INSERT INTO price_list(id, json) VALUES (1, ?1)
             ON CONFLICT(id) DO UPDATE SET json = excluded.json WHERE json <> excluded.json",
            [json],
        )?;
        tx.commit()?;
        noyce_core::pricing::use_list(Arc::new(list));
        Ok(since.is_some())
    }

    /// Prices every stored turn with the list in use, for usage that came from elsewhere.
    pub(crate) fn price_all_again(&mut self) -> Result<(), Error> {
        if let Some(list) = self.stored_price_list()? {
            let tx = self.conn.transaction()?;
            price_again(&tx, &list, NaiveDate::MIN)?;
            tx.commit()?;
        }
        Ok(())
    }

    /// The price list in use and when Noyce last looked for a newer one.
    ///
    /// # Errors
    /// Returns [`Error`] if query execution fails.
    pub fn price_list_status(&self) -> Result<PriceListStatus, Error> {
        let checked: Option<String> = self
            .conn
            .query_row(
                "SELECT checked_at FROM price_list WHERE id = 1",
                [],
                |row| row.get(0),
            )
            .optional()?
            .flatten();
        Ok(PriceListStatus {
            updated: noyce_core::pricing::current().updated(),
            checked_at: checked.and_then(|at| at.parse().ok()),
        })
    }

    /// Records that Noyce looked for a newer price list at `at`.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite write failure.
    pub fn set_price_list_checked(&self, at: DateTime<Utc>) -> Result<(), Error> {
        self.conn.execute(
            "UPDATE price_list SET checked_at = ?1 WHERE id = 1",
            [at.to_rfc3339()],
        )?;
        Ok(())
    }

    /// Whether Noyce looks for new model prices once a day (default `true`).
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite query failure.
    pub fn get_price_updates_enabled(&self) -> Result<bool, Error> {
        Ok(self.conn_query_pref(PRICE_UPDATES)?.as_deref() != Some("0"))
    }

    /// Turns the daily look for new model prices on or off.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite write failure.
    pub fn set_price_updates_enabled(&self, enabled: bool) -> Result<(), Error> {
        self.conn_execute_pref(PRICE_UPDATES, if enabled { "1" } else { "0" })
    }

    /// Queries all custom model pricing overrides.
    ///
    /// # Errors
    /// Returns [`Error`] if query execution fails.
    pub fn get_custom_model_pricings(&self) -> Result<Vec<CustomModelPricing>, Error> {
        let mut stmt = self.conn.prepare(
            "SELECT model_pattern, input_per_mtok_usd, output_per_mtok_usd, cache_read_per_mtok_usd, updated_at FROM custom_model_pricing ORDER BY model_pattern",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(CustomModelPricing {
                model_pattern: r.get(0)?,
                input_per_mtok_usd: r.get(1)?,
                output_per_mtok_usd: r.get(2)?,
                cache_read_per_mtok_usd: r.get(3)?,
                updated_at: r.get(4)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Sets or updates a custom model pricing override.
    ///
    /// # Errors
    /// Returns [`Error`] if query execution fails.
    pub fn set_custom_model_pricing(&mut self, pricing: &CustomModelPricing) -> Result<(), Error> {
        self.conn.execute(
            r#"
            INSERT INTO custom_model_pricing (model_pattern, input_per_mtok_usd, output_per_mtok_usd, cache_read_per_mtok_usd, updated_at)
            VALUES (?1, ?2, ?3, ?4, ?5)
            ON CONFLICT(model_pattern) DO UPDATE SET
                input_per_mtok_usd = excluded.input_per_mtok_usd,
                output_per_mtok_usd = excluded.output_per_mtok_usd,
                cache_read_per_mtok_usd = excluded.cache_read_per_mtok_usd,
                updated_at = excluded.updated_at
            "#,
            params![
                pricing.model_pattern,
                pricing.input_per_mtok_usd,
                pricing.output_per_mtok_usd,
                pricing.cache_read_per_mtok_usd,
                pricing.updated_at,
            ],
        )?;
        Ok(())
    }

    /// Deletes a custom model pricing override.
    ///
    /// # Errors
    /// Returns [`Error`] if query execution fails.
    pub fn delete_custom_model_pricing(&mut self, model_pattern: &str) -> Result<(), Error> {
        self.conn.execute(
            "DELETE FROM custom_model_pricing WHERE model_pattern = ?1",
            params![model_pattern],
        )?;
        Ok(())
    }

    /// Automatically populates subscription plan prices from local agent tiers
    /// (`quota_snapshot.plan` for OpenAI, plus passed-in Anthropic/Google tiers)
    /// when not yet customized by the user.
    ///
    /// # Errors
    /// Returns [`Error`] if querying or updating `user_profile` fails.
    pub fn auto_populate_subscriptions(
        &mut self,
        anthropic_usd: Option<f64>,
        google_usd: Option<f64>,
    ) -> Result<(), Error> {
        let mut profile = self.get_user_profile()?;
        let mut changed = false;

        let codex_plan: Option<String> = self
            .conn
            .query_row(
                "SELECT plan FROM quota_snapshot WHERE provider = 'codex' AND plan IS NOT NULL ORDER BY observed_at DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .optional()?;

        if let Some(plan) = codex_plan {
            let detected_openai = match plan.to_ascii_lowercase().as_str() {
                "pro" => Some(200.0),
                "enterprise" => Some(60.0),
                "team" => Some(30.0),
                "plus" => Some(20.0),
                _ => None,
            };
            if let Some(price) = detected_openai
                && ((profile.openai_plan_usd - 0.0).abs() < f64::EPSILON
                    || ((profile.openai_plan_usd - 20.0).abs() < f64::EPSILON && price > 20.0))
            {
                profile.openai_plan_usd = price;
                changed = true;
            }
        }

        if let Some(price) = anthropic_usd
            && (profile.claude_plan_usd - 0.0).abs() < f64::EPSILON
        {
            profile.claude_plan_usd = price;
            changed = true;
        }

        if let Some(price) = google_usd
            && (profile.google_plan_usd - 0.0).abs() < f64::EPSILON
        {
            profile.google_plan_usd = price;
            changed = true;
        }

        if changed {
            self.update_user_profile(&profile)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::Database;
    use chrono::Utc;

    #[test]
    fn custom_pricing_overrides_and_recalculates_cost() {
        let mut db = Database::open_in_memory().expect("in-memory db");
        let initial = db.get_custom_model_pricings().expect("query custom prices");
        assert!(initial.is_empty());

        let cp = super::CustomModelPricing {
            model_pattern: "claude-opus".to_owned(),
            input_per_mtok_usd: 10.0,
            output_per_mtok_usd: 50.0,
            cache_read_per_mtok_usd: 1.0,
            updated_at: Utc::now().to_rfc3339(),
        };
        db.set_custom_model_pricing(&cp)
            .expect("set custom pricing");

        let loaded = db.get_custom_model_pricings().expect("query custom prices");
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].model_pattern, "claude-opus");
        assert_eq!(loaded[0].input_per_mtok_usd, 10.0);

        db.delete_custom_model_pricing("claude-opus")
            .expect("delete");
        let after_del = db.get_custom_model_pricings().expect("query custom prices");
        assert!(after_del.is_empty());
    }

    fn list(updated: &str, prices: &str) -> String {
        format!(
            r#"{{"format":1,"updated":"{updated}T00:00:00Z","suffixes":[],"aliases":{{}},"prices":[{prices}]}}"#
        )
    }

    fn database() -> Database {
        let db = Database::open_in_memory().expect("db");
        db.conn
            .execute_batch(
                "INSERT INTO project(id, name, canonical_key, repo_root) VALUES ('p', 'p', 'k', '/p');",
            )
            .expect("project");
        for agent in ["claude-code", "codex"] {
            db.conn
                .execute(
                    "INSERT INTO session(id, project_id, agent, surface, started_at, last_event_at, state) VALUES (?1, 'p', ?1, 'cli', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', 'idle')",
                    [agent],
                )
                .expect("session");
        }
        db
    }

    /// A turn with a million input tokens, half of them cached for Codex.
    fn turn(db: &Database, key: &str, agent: &str, day: &str, model: &str, basis: &str) {
        db.conn
            .execute(
                "INSERT INTO usage_record(dedup_key, session_id, timestamp, model, input_tokens, output_tokens, reasoning_tokens, cache_read_tokens, cache_write_5m_tokens, cache_write_1h_tokens, context_tokens, cost_usd, cache_savings_usd, cost_basis, pricing_version)
                 VALUES (?1, ?2, ?3, ?4, 1000000, 0, 0, ?5, 0, 0, 0, 99, 0, ?6, 'old')",
                rusqlite::params![key, agent, format!("{day}T12:00:00+00:00"), model, if agent == "codex" { 500_000 } else { 0 }, basis],
            )
            .expect("turn");
    }

    fn cost(db: &Database, key: &str) -> (f64, String) {
        db.conn
            .query_row(
                "SELECT cost_usd, cost_basis FROM usage_record WHERE dedup_key = ?1",
                [key],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("cost")
    }

    const ONE: &str =
        r#"{"model":"a","from":null,"to":null,"input":1,"output":2,"cache_read":0.5}"#;
    const CUT: &str = r#"{"model":"a","from":null,"to":"2030-05-09","input":1,"output":2,"cache_read":0.5},{"model":"a","from":"2030-05-10","to":null,"input":3,"output":4}"#;

    #[test]
    fn the_first_list_prices_all_history_and_later_ones_only_what_they_change() {
        let mut db = database();
        turn(&db, "old", "claude-code", "2030-05-01", "a", "estimated");
        turn(&db, "new", "claude-code", "2030-05-20", "a", "unknown");
        turn(&db, "codex", "codex", "2030-05-01", "a", "estimated");
        turn(&db, "billed", "claude-code", "2030-05-20", "a", "exact");
        turn(
            &db,
            "unlisted",
            "claude-code",
            "2030-05-20",
            "b",
            "estimated",
        );
        db.conn
            .execute("DELETE FROM price_list", [])
            .expect("no list yet");

        assert!(db.use_price_list(&list("2030-05-01", ONE)).expect("first"));
        assert_eq!(cost(&db, "old"), (1.0, "estimated".to_owned()));
        assert_eq!(cost(&db, "new"), (1.0, "estimated".to_owned()));
        // Half of its input was cached, and is billed once.
        assert_eq!(cost(&db, "codex"), (0.75, "estimated".to_owned()));
        assert_eq!(cost(&db, "billed"), (99.0, "exact".to_owned()));
        assert_eq!(cost(&db, "unlisted"), (0.0, "unknown".to_owned()));

        // Marked, to see that a turn before the change is not touched.
        db.conn
            .execute(
                "UPDATE usage_record SET cost_usd = 7 WHERE dedup_key = 'old'",
                [],
            )
            .expect("mark");
        assert!(db.use_price_list(&list("2030-05-10", CUT)).expect("cut"));
        assert_eq!(cost(&db, "old").0, 7.0);
        assert_eq!(cost(&db, "new").0, 3.0);
        assert!(
            !db.use_price_list(&list("2030-05-11", CUT))
                .expect("same prices")
        );

        // An older or broken list changes nothing.
        assert!(db.use_price_list(&list("2030-05-02", ONE)).is_err());
        assert!(db.use_price_list("<html>").is_err());
        assert_eq!(cost(&db, "new").0, 3.0);
        noyce_core::pricing::use_list(noyce_core::pricing::PriceList::bundled());
    }

    #[test]
    fn the_longest_custom_price_wins_and_codex_cache_reads_are_billed_once() {
        let mut db = database();
        turn(&db, "one", "codex", "2026-05-01", "model-5-5", "estimated");
        for (pattern, input) in [("model-5", 1.0), ("model-5-5", 10.0)] {
            db.set_custom_model_pricing(&super::CustomModelPricing {
                model_pattern: pattern.to_owned(),
                input_per_mtok_usd: input,
                output_per_mtok_usd: 0.0,
                cache_read_per_mtok_usd: 2.0,
                updated_at: Utc::now().to_rfc3339(),
            })
            .expect("custom");
        }
        // Half a million fresh tokens at 10, half a million cached at 2.
        let rows = db.generate_usage_report().expect("report");
        assert_eq!(rows[0].total_cost_usd, 6.0);
        let all = db
            .generate_usage_report_timeline("all", None, None)
            .expect("timeline");
        assert_eq!(all.total_cost_usd, 6.0);
    }
}

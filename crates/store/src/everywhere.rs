//! Usage of several computers as one: what each says about itself, added up. A computer that is off
//! counts with the days it had when it last answered.

use crate::report::{activity_level, heatmap_stats, report_range_start, unknown_cost_basis};
use crate::{
    ActivityHeatmap, CustomModelPricing, Database, Error, HeatmapDay, ProviderReport,
    TimelineReport,
};
use noyce_core::TrustLevel;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A project's share of a range, by its name alone.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ProjectShare {
    /// The project's name.
    pub name: String,
    /// Chats with usage in the range.
    pub sessions: u64,
    /// Tokens including cache exactly once.
    pub total_tokens: u64,
    /// Recorded API-equivalent cost.
    pub cost_usd: f64,
    /// Invocations with a known price.
    #[serde(default)]
    pub priced_turns: u64,
    /// Invocations whose price is unknown.
    #[serde(default)]
    pub unpriced_turns: u64,
}

/// One computer's usage in a range, or that of several together.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    /// Totals and agents.
    pub timeline: TimelineReport,
    /// Activity by day.
    pub activity_heatmap: ActivityHeatmap,
    /// Projects, by name.
    pub projects: Vec<ProjectShare>,
}

/// One agent's usage in one project on one UTC day.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DayShare {
    /// UTC date.
    pub date: String,
    /// The agent's name as reports show it.
    pub provider: String,
    /// The project's name; empty when it is not known.
    pub project: String,
    /// Tokens including cache exactly once.
    pub total_tokens: u64,
    /// Recorded API-equivalent cost.
    pub cost_usd: f64,
    /// What the cache saved.
    pub cache_savings_usd: f64,
    /// Invocations with a known price.
    pub priced_turns: u64,
    /// Invocations whose price is unknown.
    pub unpriced_turns: u64,
}

/// Everything a computer used, by day, so any range can be read from it later.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UsageDays {
    /// Usage by day, agent and project.
    pub days: Vec<DayShare>,
    /// Chats by the UTC day they were last used and their project. Those last used in a range up to
    /// now are the chats used in it.
    pub chats: Vec<(String, String, u64)>,
}

/// Tokens of a usage row, with cache counted once.
const TOKENS: &str = "u.input_tokens + u.output_tokens + CASE WHEN s.agent IN ('codex', 'gemini-cli') THEN 0 \
    ELSE u.cache_read_tokens + u.cache_write_5m_tokens + u.cache_write_1h_tokens END";

impl Database {
    /// All usage of this computer by day.
    ///
    /// # Errors
    /// Returns [`Error`] if a query fails.
    pub fn usage_days(&self) -> Result<UsageDays, Error> {
        let name = "CASE WHEN p.canonical_key = '/unknown' THEN '' ELSE p.name END";
        let mut statement = self.conn.prepare(&format!(
            "SELECT date(u.timestamp), s.agent, {name}, u.model, SUM({TOKENS}),
                SUM(CASE WHEN u.cost_basis = 'unknown' THEN 0 ELSE u.cost_usd END),
                SUM(CASE WHEN u.cost_basis = 'unknown' THEN 0 ELSE u.cache_savings_usd END),
                COUNT(*), SUM(CASE WHEN u.cost_basis = 'unknown' THEN 1 ELSE 0 END),
                SUM({}), SUM(u.output_tokens), SUM(u.cache_read_tokens)
             FROM usage_record u JOIN session s ON s.id = u.session_id JOIN project p ON p.id = s.project_id
             WHERE s.surface <> 'cloud' AND date(u.timestamp) IS NOT NULL
             GROUP BY 1, 2, 3, 4",
            crate::pricing::CUSTOM_INPUT
        ))?;
        let custom = self.get_custom_model_pricings().unwrap_or_default();
        let count = |n: i64| n.max(0) as u64;
        let mut days = BTreeMap::<(String, &'static str, String), DayShare>::new();
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let (date, agent, project): (String, String, String) =
                (row.get(0)?, row.get(1)?, row.get(2)?);
            let model: Option<String> = row.get(3)?;
            let (mut cost, mut savings): (f64, f64) = (row.get(5)?, row.get(6)?);
            let (turns, mut unpriced) = (count(row.get(7)?), count(row.get(8)?));
            if let Some(price) = CustomModelPricing::find(&custom, &model.unwrap_or_default()) {
                let of = |at| row.get::<_, i64>(at).map(|n| n.max(0) as f64);
                (cost, savings) = price.cost(of(9)?, of(10)?, of(11)?);
                unpriced = 0;
            }
            let provider = noyce_core::pricing::format_agent_display(&agent);
            let day = days
                .entry((date.clone(), provider, project.clone()))
                .or_insert_with(|| DayShare {
                    date,
                    provider: provider.to_owned(),
                    project,
                    total_tokens: 0,
                    cost_usd: 0.0,
                    cache_savings_usd: 0.0,
                    priced_turns: 0,
                    unpriced_turns: 0,
                });
            day.total_tokens += count(row.get(4)?);
            day.cost_usd += cost;
            day.cache_savings_usd += savings;
            day.priced_turns += turns.saturating_sub(unpriced);
            day.unpriced_turns += unpriced;
        }
        let mut statement = self.conn.prepare(
            "SELECT last, name, COUNT(*) FROM (
                SELECT date(MAX(u.timestamp)) AS last, p.name AS name
                FROM usage_record u JOIN session s ON s.id = u.session_id JOIN project p ON p.id = s.project_id
                WHERE s.surface <> 'cloud' AND p.canonical_key <> '/unknown' GROUP BY s.id)
             WHERE last IS NOT NULL GROUP BY 1, 2",
        )?;
        let chats = statement
            .query_map(params![], |row| {
                Ok((row.get(0)?, row.get(1)?, count(row.get(2)?)))
            })?
            .collect::<Result<_, _>>()?;
        Ok(UsageDays {
            days: days.into_values().collect(),
            chats,
        })
    }
}

fn no_usage(label: String, heat: ActivityHeatmap) -> Usage {
    Usage {
        timeline: TimelineReport {
            priced_turns: 0,
            unpriced_turns: 0,
            cost_basis: unknown_cost_basis(),
            cache_share_pct: None,
            daily: Vec::new(),
            activity_interval: String::new(),
            total_tokens: 0,
            range_label: label,
            earliest_at: None,
            latest_at: None,
            total_cost_usd: 0.0,
            total_cache_savings_usd: 0.0,
            total_input_tokens: 0,
            total_cache_read_tokens: 0,
            total_output_tokens: 0,
            total_turns: 0,
            providers: Vec::new(),
            items_count: 0,
        },
        activity_heatmap: heat,
        projects: Vec::new(),
    }
}

/// When `range` begins by this computer's clock and zone. `None`: it has no beginning.
#[must_use]
pub fn range_start(range: &str) -> Option<String> {
    report_range_start(range, None).0
}

/// What a computer that is off used in `range` up to now, from the days it last told. Whole days
/// count, and input and output are not told apart.
#[must_use]
pub fn usage_of_days(days: &UsageDays, heat: ActivityHeatmap, range: &str) -> Usage {
    let (start, label) = report_range_start(range, None);
    // The day the range begins on, or the next one where it begins in the second half of it: a
    // range counts whole UTC days here, and "today" must not take yesterday with it.
    let start = start
        .and_then(|at| chrono::DateTime::parse_from_rfc3339(&at).ok())
        .map(|at| {
            (at.to_utc() + chrono::Duration::hours(12))
                .date_naive()
                .to_string()
        });
    let within = |date: &str| start.as_deref().is_none_or(|start| date >= start);
    let mut out = no_usage(label, heat);
    let mut agents = BTreeMap::<&str, ProviderReport>::new();
    let mut projects = BTreeMap::<&str, ProjectShare>::new();
    for day in days.days.iter().filter(|day| within(&day.date)) {
        let total = &mut out.timeline;
        total.total_tokens += day.total_tokens;
        total.total_turns += day.priced_turns + day.unpriced_turns;
        let at = format!("{}T00:00:00+00:00", day.date);
        if total.earliest_at.as_ref().is_none_or(|first| at < *first) {
            total.earliest_at = Some(at.clone());
        }
        if total.latest_at.as_ref().is_none_or(|last| at > *last) {
            total.latest_at = Some(at);
        }
        let agent = agents
            .entry(&day.provider)
            .or_insert_with(|| ProviderReport {
                priced_turns: 0,
                unpriced_turns: 0,
                provider: day.provider.clone(),
                total_cost_usd: 0.0,
                total_cache_savings_usd: 0.0,
                pct_of_spend: 0.0,
                models: Vec::new(),
            });
        agent.total_cost_usd += day.cost_usd;
        agent.total_cache_savings_usd += day.cache_savings_usd;
        agent.priced_turns += day.priced_turns;
        agent.unpriced_turns += day.unpriced_turns;
        if !day.project.is_empty() {
            let project = projects.entry(&day.project).or_default();
            project.total_tokens += day.total_tokens;
            project.cost_usd += day.cost_usd;
            project.priced_turns += day.priced_turns;
            project.unpriced_turns += day.unpriced_turns;
        }
    }
    for (_, name, chats) in days.chats.iter().filter(|(last, ..)| within(last)) {
        projects.entry(name).or_default().sessions += chats;
    }
    out.projects = projects
        .into_iter()
        .map(|(name, share)| ProjectShare {
            name: name.to_owned(),
            ..share
        })
        .collect();
    out.timeline.providers = agents.into_values().collect();
    for agent in &out.timeline.providers {
        out.timeline.total_cost_usd += agent.total_cost_usd;
        out.timeline.total_cache_savings_usd += agent.total_cache_savings_usd;
        out.timeline.priced_turns += agent.priced_turns;
        out.timeline.unpriced_turns += agent.unpriced_turns;
    }
    out.timeline.cost_basis = if out.timeline.unpriced_turns > 0 {
        TrustLevel::Unknown
    } else {
        TrustLevel::Estimated
    };
    out
}

/// The usage of several computers added up. A day counts as active when any of them was used. The
/// daily chart and the models of each agent are left out: no screen shows them for several.
#[must_use]
pub fn together(parts: Vec<Usage>, today: chrono::NaiveDate) -> Option<Usage> {
    let mut parts = parts.into_iter();
    let mut all = parts.next()?;
    all.timeline.daily.clear();
    // What counted nothing says nothing about how sure the rest is.
    let mut bases = vec![(all.timeline.total_turns, all.timeline.cost_basis)];
    let mut days: BTreeMap<String, HeatmapDay> = all
        .activity_heatmap
        .days
        .drain(..)
        .map(|day| (day.date.clone(), day))
        .collect();
    for part in parts {
        let (sum, one) = (&mut all.timeline, part.timeline);
        bases.push((one.total_turns, one.cost_basis));
        sum.priced_turns += one.priced_turns;
        sum.unpriced_turns += one.unpriced_turns;
        sum.total_tokens += one.total_tokens;
        sum.total_cost_usd += one.total_cost_usd;
        sum.total_cache_savings_usd += one.total_cache_savings_usd;
        sum.total_input_tokens += one.total_input_tokens;
        sum.total_cache_read_tokens += one.total_cache_read_tokens;
        sum.total_output_tokens += one.total_output_tokens;
        sum.total_turns += one.total_turns;
        sum.earliest_at = first(sum.earliest_at.take(), one.earliest_at);
        sum.latest_at = sum.latest_at.take().max(one.latest_at);
        for agent in one.providers {
            match sum
                .providers
                .iter_mut()
                .find(|it| it.provider == agent.provider)
            {
                Some(it) => {
                    it.total_cost_usd += agent.total_cost_usd;
                    it.total_cache_savings_usd += agent.total_cache_savings_usd;
                    it.priced_turns += agent.priced_turns;
                    it.unpriced_turns += agent.unpriced_turns;
                }
                None => sum.providers.push(agent),
            }
        }
        for project in part.projects {
            match all.projects.iter_mut().find(|it| it.name == project.name) {
                Some(it) => {
                    it.sessions += project.sessions;
                    it.total_tokens += project.total_tokens;
                    it.cost_usd += project.cost_usd;
                    it.priced_turns += project.priced_turns;
                    it.unpriced_turns += project.unpriced_turns;
                }
                None => all.projects.push(project),
            }
        }
        let heat = part.activity_heatmap;
        all.activity_heatmap.first_recorded = first(
            all.activity_heatmap.first_recorded.take(),
            heat.first_recorded,
        );
        for day in heat.days {
            // One that was off is behind; the grid is this computer's.
            let Some(it) = days.get_mut(&day.date) else {
                continue;
            };
            if day.turns == 0 {
                continue;
            }
            it.cost_basis = match (it.turns, it.cost_basis) {
                (0, _) => day.cost_basis,
                (_, TrustLevel::Unknown) => TrustLevel::Unknown,
                (_, basis) if day.cost_basis == TrustLevel::Unknown || basis == day.cost_basis => {
                    day.cost_basis
                }
                _ => TrustLevel::Estimated,
            };
            it.total_tokens += day.total_tokens;
            it.cost_usd += day.cost_usd;
            it.turns += day.turns;
        }
    }
    let sum = &mut all.timeline;
    sum.cache_share_pct = None;
    sum.items_count = 0;
    sum.providers.sort_by(|a, b| a.provider.cmp(&b.provider));
    for agent in &mut sum.providers {
        agent.models.clear();
        agent.pct_of_spend = if sum.total_cost_usd > 0.0 {
            agent.total_cost_usd / sum.total_cost_usd * 100.0
        } else {
            0.0
        };
    }
    bases.retain(|(turns, _)| *turns > 0);
    sum.cost_basis = if sum.unpriced_turns > 0 {
        TrustLevel::Unknown
    } else if !bases.is_empty() && bases.iter().all(|(_, it)| *it == TrustLevel::Exact) {
        TrustLevel::Exact
    } else {
        TrustLevel::Estimated
    };
    all.projects.sort_by(|a, b| {
        b.cost_usd
            .total_cmp(&a.cost_usd)
            .then_with(|| a.name.cmp(&b.name))
    });
    let heat = &mut all.activity_heatmap;
    heat.days = days.into_values().collect();
    let most = heat.days.iter().map(|day| day.total_tokens).max();
    for day in &mut heat.days {
        day.level = activity_level(day.total_tokens, most.unwrap_or(0));
    }
    let begun = heat
        .first_recorded
        .as_deref()
        .and_then(|at| at.parse().ok());
    heat.stats = heatmap_stats(&heat.days, begun, today);
    Some(all)
}

/// The earlier of two times, where one that is not known is not the earlier one.
fn first(a: Option<String>, b: Option<String>) -> Option<String> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, Utc};

    /// A computer that used `agent` for `tokens` this many days ago, once each.
    fn computer(uses: &[(&str, i64, u64)]) -> Database {
        let db = Database::open_in_memory().expect("db");
        db.conn
            .execute(
                "INSERT INTO project(id,canonical_key,repo_root,name) VALUES ('p','k','/w/shop','shop')",
                [],
            )
            .expect("project");
        for (n, (agent, ago, tokens)) in uses.iter().enumerate() {
            let at = (Utc::now() - Duration::days(*ago)).to_rfc3339();
            db.conn
                .execute(
                    "INSERT INTO session(id,agent,surface,project_id,state,started_at,last_event_at) VALUES (?1,?2,'cli','p','idle',?3,?3)",
                    params![format!("s{n}"), agent, at],
                )
                .expect("session");
            db.conn
                .execute(
                    "INSERT INTO usage_record(dedup_key,session_id,timestamp,model,input_tokens,output_tokens,reasoning_tokens,cache_read_tokens,cache_write_5m_tokens,cache_write_1h_tokens,context_tokens,cost_usd,cache_savings_usd,cost_basis,pricing_version)
                     VALUES (?1,?2,?3,'m',?4,0,0,0,0,0,0,?5,0,'estimated','t')",
                    params![format!("u{n}"), format!("s{n}"), at, *tokens as i64, *tokens as f64 / 100.0],
                )
                .expect("usage");
        }
        db
    }

    fn told(db: &Database, range: &str) -> Usage {
        Usage {
            timeline: db
                .generate_usage_report_timeline(range, None, None)
                .expect("timeline"),
            activity_heatmap: db.activity_heatmap(Utc::now().date_naive()).expect("heat"),
            projects: db
                .generate_project_report(range, None, None)
                .expect("projects")
                .into_iter()
                .map(|it| ProjectShare {
                    name: it.name,
                    sessions: it.sessions,
                    total_tokens: it.total_tokens,
                    cost_usd: it.cost_usd,
                    priced_turns: it.priced_turns,
                    unpriced_turns: it.unpriced_turns,
                })
                .collect(),
        }
    }

    #[test]
    fn two_computers_add_up_and_a_day_on_either_keeps_the_streak() {
        let laptop = computer(&[
            ("claude-code", 0, 100),
            ("claude-code", 2, 300),
            ("codex", 20, 50),
        ]);
        let server = computer(&[("codex", 1, 200), ("claude-code", 2, 100)]);
        let today = Utc::now().date_naive();
        let all = together(vec![told(&laptop, "7d"), told(&server, "7d")], today).expect("usage");
        assert_eq!(all.timeline.total_tokens, 700);
        assert_eq!(all.timeline.total_turns, 4);
        assert!((all.timeline.total_cost_usd - 7.0).abs() < 1e-9);
        assert_eq!(all.timeline.cost_basis, TrustLevel::Estimated);
        let agents: Vec<_> = all
            .timeline
            .providers
            .iter()
            .map(|it| {
                (
                    it.provider.as_str(),
                    it.total_cost_usd.round(),
                    it.pct_of_spend.round(),
                )
            })
            .collect();
        assert_eq!(agents.iter().map(|it| it.1).sum::<f64>(), 7.0);
        assert_eq!(agents.iter().map(|it| it.2).sum::<f64>(), 100.0);
        assert_eq!(agents.len(), 2);
        assert_eq!(all.projects.len(), 1, "one project on two computers");
        assert_eq!(all.projects[0].sessions, 4);
        // Alone the laptop has a streak of 1 and the server of 2.
        assert_eq!(all.activity_heatmap.stats.current_streak, 3);
        assert_eq!(all.activity_heatmap.stats.active_days, 4);
        let busiest = all
            .activity_heatmap
            .days
            .iter()
            .max_by_key(|day| day.total_tokens);
        let busiest = busiest.expect("day");
        assert_eq!((busiest.total_tokens, busiest.level), (400, 4));
    }

    #[test]
    fn a_computer_that_is_off_counts_by_its_days_in_every_range() {
        let db = computer(&[
            ("claude-code", 0, 100),
            ("codex", 3, 200),
            ("claude-code", 20, 400),
            ("codex", 90, 800),
        ]);
        let days = db.usage_days().expect("days");
        let days: UsageDays =
            serde_json::from_value(serde_json::to_value(days).expect("json")).expect("read");
        for (range, tokens, chats) in [("7d", 300, 2), ("30d", 700, 3), ("all", 1500, 4)] {
            let there = told(&db, range);
            let off = usage_of_days(&days, there.activity_heatmap.clone(), range);
            assert_eq!(off.timeline.total_tokens, tokens, "{range}");
            assert_eq!(off.timeline.total_tokens, there.timeline.total_tokens);
            assert_eq!(off.timeline.total_turns, there.timeline.total_turns);
            assert!((off.timeline.total_cost_usd - there.timeline.total_cost_usd).abs() < 1e-9);
            let costs = |it: &Usage| -> Vec<(String, i64)> {
                let providers = it.timeline.providers.iter();
                providers
                    .map(|it| (it.provider.clone(), it.total_cost_usd.round() as i64))
                    .collect()
            };
            assert_eq!(costs(&off), costs(&there), "{range}");
            assert_eq!(off.projects[0].sessions, chats, "{range}");
            assert_eq!(off.projects[0].total_tokens, there.projects[0].total_tokens);
        }
    }

    #[test]
    fn a_price_nobody_knows_stays_not_known_in_the_sum() {
        let laptop = computer(&[("claude-code", 0, 100)]);
        let server = computer(&[("codex", 0, 100)]);
        server
            .conn
            .execute(
                "UPDATE usage_record SET cost_basis='unknown', cost_usd=0",
                [],
            )
            .expect("unknown");
        let today = Utc::now().date_naive();
        let all = together(vec![told(&laptop, "all"), told(&server, "all")], today).expect("usage");
        assert_eq!(all.timeline.cost_basis, TrustLevel::Unknown);
        assert_eq!(
            (all.timeline.priced_turns, all.timeline.unpriced_turns),
            (1, 1)
        );
        // One that did nothing does not make the rest less sure.
        let idle = computer(&[]);
        let all = together(vec![told(&idle, "all"), told(&laptop, "all")], today).expect("usage");
        assert_eq!(all.timeline.cost_basis, TrustLevel::Estimated);
        assert_eq!(all.activity_heatmap.stats.current_streak, 1);
        assert!(together(Vec::new(), today).is_none());
    }
}

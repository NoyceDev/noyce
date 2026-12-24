//! Which agent, and which of its models, has room. An agent can have a limit for each group of
//! models (Antigravity: Gemini, and Claude with GPT): one that is used up leaves the others.

use crate::automation::{provider, store};
use chrono::{DateTime, Utc};
use noyce_core::QuotaSnapshot;
use noyce_core::jake::{Pick, PickPolicy, pick_agent};
use noyce_store::Database;
use std::collections::BTreeSet;
use std::sync::Arc;
use tokio::sync::Mutex;

const DEFAULT: &str = "@default";

/// Who does it. No model means the agent's own default.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Choice {
    pub(super) agent: String,
    pub(super) model: Option<String>,
}

/// The limits of the accounts used where `origin` is: this computer (empty), or a WSL distro.
pub(super) fn of(mut quotas: Vec<QuotaSnapshot>, origin: &str) -> Vec<QuotaSnapshot> {
    quotas.retain(|it| it.origin == origin);
    quotas
}

/// A model an agent has. Its limit may know it by its name.
struct Model {
    agent: String,
    id: String,
    name: String,
}

/// As [`choose`], but down to the last of a limit when none has as much left as the person wants
/// kept: that is for the work he picks himself, not for an agent they named or for an answer.
pub(super) async fn choose_to_the_end(
    db: &Arc<Mutex<Database>>,
    agents: &[&str],
    model: Option<&str>,
    quotas: &[QuotaSnapshot],
    policy: &PickPolicy,
    now: DateTime<Utc>,
) -> Result<Choice, Option<DateTime<Utc>>> {
    if let Ok(it) = choose(db, agents, model, quotas, policy, now).await {
        return Ok(it);
    }
    let policy = PickPolicy {
        min_left_pct: 0.0,
        ..policy.clone()
    };
    choose(db, agents, model, quotas, &policy, now).await
}

/// Picks among `agents`, on `model` when one is named. Without one, an agent whose default may
/// be on a used up limit gets a model of a limit that has room. `Err` says when the first is back.
pub(super) async fn choose(
    db: &Arc<Mutex<Database>>,
    agents: &[&str],
    model: Option<&str>,
    quotas: &[QuotaSnapshot],
    policy: &PickPolicy,
    now: DateTime<Utc>,
) -> Result<Choice, Option<DateTime<Utc>>> {
    let split: Vec<&str> = agents
        .iter()
        .copied()
        .filter(|agent| {
            let limits = quotas.iter().filter(|it| it.provider == *agent);
            let limits: BTreeSet<&str> = limits.map(|it| it.limit_id.as_str()).collect();
            let full = || pick_agent(&[(*agent, DEFAULT)], quotas, policy, now);
            limits.len() > 1 && matches!(full(), Pick::Wait { .. })
        })
        .collect();
    let mut models: Vec<Model> = Vec::new();
    let origin = quotas.first().map(|it| it.origin.as_str());
    let origin = origin.filter(|it| !it.is_empty());
    if !split.is_empty() && model.is_none() {
        for it in crate::model_catalog::discover_for(origin).await {
            let agent = provider(&it.agent);
            if split.contains(&agent) {
                models.extend(it.models.into_iter().map(|it| Model {
                    agent: agent.to_owned(),
                    id: it.model,
                    name: it.display_name,
                }));
            }
        }
    }
    let agents: Vec<String> = agents.iter().map(|it| (*it).to_owned()).collect();
    let named = model.map(str::to_owned);
    let options = store(db, move |db| options(db, &agents, named.as_deref(), models)).await;
    let options = options.unwrap_or_default();
    pick(options, quotas, policy, now)
}

fn pick(
    mut options: Vec<(Choice, String)>,
    quotas: &[QuotaSnapshot],
    policy: &PickPolicy,
    now: DateTime<Utc>,
) -> Result<Choice, Option<DateTime<Utc>>> {
    let from: Vec<(&str, &str)> = options
        .iter()
        .map(|(it, limit)| (it.agent.as_str(), limit.as_str()))
        .collect();
    match pick_agent(&from, quotas, policy, now) {
        Pick::Agent { agent, model, .. } => options
            .iter()
            .position(|(it, limit)| it.agent == agent && *limit == model)
            .map(|at| options.swap_remove(at).0)
            .ok_or(None),
        Pick::Wait { resumes_at } => Err(resumes_at),
    }
}

/// Each way to do it, with the limit it counts against: every agent on the `named` model or its
/// default, and one model for each limit of the agents `models` lists.
fn options(
    db: &Database,
    agents: &[String],
    named: Option<&str>,
    mut models: Vec<Model>,
) -> Result<Vec<(Choice, String)>, noyce_store::Error> {
    let choice = |agent: &str, model: Option<&str>| Choice {
        agent: agent.to_owned(),
        model: model.map(str::to_owned),
    };
    let mut all = Vec::new();
    for agent in agents {
        let limit = match named {
            Some(model) => db.quota_pool_for_model(agent, model)?,
            None => None,
        };
        let limit = limit.or(named.map(str::to_owned));
        all.push((
            choice(agent, named),
            limit.unwrap_or_else(|| DEFAULT.into()),
        ));
    }
    // The model the person chose for switching comes first.
    let liked = db.get_fallback_models()?;
    models.sort_by_key(|it| liked.get(&it.agent) != Some(&it.id));
    for it in models.iter().filter(|it| it.id != DEFAULT) {
        let limit = match db.quota_pool_for_model(&it.agent, &it.name)? {
            Some(limit) => Some(limit),
            None => db.quota_pool_for_model(&it.agent, &it.id)?,
        };
        if let Some(limit) = limit
            && !all
                .iter()
                .any(|(at, of)| at.agent == it.agent && *of == limit)
        {
            all.push((choice(&it.agent, Some(&it.id)), limit));
        }
    }
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;
    use noyce_core::{QuotaWindow, TrustLevel};

    #[test]
    fn a_used_up_limit_leaves_the_agents_other_models() {
        let now = Utc::now();
        let mut db = Database::open_in_memory().unwrap();
        let (gemini, others) = ("Gemini Models", "Claude and GPT models");
        let member = |limit: &str, name: &str| (limit.to_owned(), name.to_owned());
        db.replace_quota_pool_members(
            "antigravity",
            &[
                member(gemini, "Gemini Neon"),
                member(gemini, "Gemini Carbon"),
                member(others, "Claude Opus 5.5"),
            ],
        )
        .unwrap();
        let limit = |id: &str, used_pct| QuotaSnapshot {
            provider: "antigravity".into(),
            limit_id: id.into(),
            window: QuotaWindow::Weekly,
            used_pct,
            resets_at: Some(now + chrono::Duration::days(1)),
            plan: None,
            basis: TrustLevel::Api,
            observed_at: now,
            origin: String::new(),
        };
        let model = |id: &str, name: &str| Model {
            agent: "antigravity".into(),
            id: id.into(),
            name: name.into(),
        };
        let listed = || {
            vec![
                model(DEFAULT, "Default"),
                model("claude-opus-5-5-high", "Claude Opus 5.5 (High)"),
                model("gemini-4-neon-high", "Gemini Neon (High)"),
                model("gemini-4-carbon-low", "Gemini Carbon (Low)"),
            ]
        };
        let agents = ["antigravity".to_owned()];
        let policy = PickPolicy {
            min_left_pct: 15.0,
            ..PickPolicy::default()
        };
        let choose = |named: Option<&str>, models, quotas: &[QuotaSnapshot]| {
            let options = options(&db, &agents, named, models).unwrap();
            pick(options, quotas, &policy, now).map(|it| it.model)
        };
        let quotas = [limit(gemini, 40.0), limit(others, 98.0)];
        // What the person saw: the fullest limit counted for all of it.
        assert!(choose(None, Vec::new(), &quotas).is_err());
        let gemini_neon = Ok(Some("gemini-4-neon-high".to_owned()));
        assert_eq!(choose(None, listed(), &quotas), gemini_neon);
        let mut liked = std::collections::BTreeMap::new();
        liked.insert("antigravity".into(), "gemini-4-carbon-low".into());
        db.save_fallback_models(&liked).unwrap();
        let carbon = Ok(Some("gemini-4-carbon-low".to_owned()));
        assert_eq!(choose(None, listed(), &quotas), carbon);
        // A named model has only its own limit.
        for (named, works) in [
            ("gemini-4-neon-high", true),
            ("claude-opus-5-5-high", false),
        ] {
            let chosen = choose(Some(named), Vec::new(), &quotas);
            assert_eq!(chosen.is_ok(), works, "{named}");
        }
        let full = [limit(gemini, 99.0), limit(others, 98.0)];
        assert_eq!(choose(None, listed(), &full), Err(full[0].resets_at));
        let free = [limit(gemini, 40.0), limit(others, 10.0)];
        assert_eq!(choose(None, Vec::new(), &free), Ok(None), "its default");
    }
}

//! Which agent does a step.

use crate::routing::fresh_reading;
use crate::{QuotaSnapshot, TrustLevel};
use chrono::{DateTime, Utc};

const CLAUDE: &str = "claude-code";

/// Agents whose limit Noyce can read. Without a reading their limit is unknown, not absent.
const REPORTS_LIMITS: &[&str] = &[CLAUDE, "codex", "antigravity"];

/// The person's choices for one step.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PickPolicy {
    /// Agents to try first, in order.
    pub order: Vec<String>,
    /// Least of its limit an agent must have left, in percent.
    pub min_left_pct: f64,
    /// The person let Jake use Claude Code for this step.
    pub claude_chosen: bool,
    /// Agent to avoid when another can do it: the one that wrote the change being checked.
    pub prefer_not: Option<String>,
}

/// The choice.
#[derive(Debug, Clone, PartialEq)]
pub enum Pick {
    /// Use this one.
    Agent {
        /// Agent slug.
        agent: String,
        /// Its model as given in the candidates.
        model: String,
        /// Percent of its limit left; `None` when the agent does not report one.
        left_pct: Option<f64>,
    },
    /// None can work now.
    Wait {
        /// When the first is expected back, if known.
        resumes_at: Option<DateTime<Utc>>,
    },
}

/// Picks the agent for a step from `(agent, model)` candidates that are installed and signed in.
/// `quotas` are the latest readings of the account each agent would run on. Only a fresh reading
/// the provider itself gave counts, never an estimate.
#[must_use]
pub fn pick_agent(
    candidates: &[(&str, &str)],
    quotas: &[QuotaSnapshot],
    policy: &PickPolicy,
    now: DateTime<Utc>,
) -> Pick {
    let mut ready: Vec<(&str, &str, Option<f64>)> = Vec::new();
    let mut back: Option<DateTime<Utc>> = None;
    for (agent, model) in candidates {
        if *agent == CLAUDE && !policy.claude_chosen {
            continue;
        }
        let readings = readings_for(agent, model, quotas);
        if readings.is_empty() {
            if !REPORTS_LIMITS.contains(agent) {
                ready.push((agent, model, None));
            }
            continue;
        }
        // A window that was full stays full until it resets, however old the reading is.
        let left = |q: &QuotaSnapshot| 100.0 - q.used_pct;
        let full = |q: &QuotaSnapshot| left(q) <= 0.0 || left(q) < policy.min_left_pct;
        let told = |q: &QuotaSnapshot| matches!(q.basis, TrustLevel::Exact | TrustLevel::Api);
        if readings.iter().any(|q| full(q)) {
            // Back when the last of its full windows resets, if the provider says when for each.
            let resets = readings
                .iter()
                .filter(|q| full(q))
                .map(|q| q.resets_at.filter(|_| told(q)))
                .try_fold(now, |last, at| at.map(|at| last.max(at)));
            back = [back, resets.filter(|at| *at > now)]
                .into_iter()
                .flatten()
                .min();
        } else if readings.iter().all(|q| told(q) && fresh_reading(q, now)) {
            let left = readings
                .iter()
                .fold(100.0_f64, |least, q| least.min(left(q)));
            ready.push((agent, model, Some(left)));
        }
    }
    if let Some(avoid) = &policy.prefer_not
        && ready.iter().any(|(agent, ..)| agent != avoid)
    {
        ready.retain(|(agent, ..)| agent != avoid);
    }
    let rank = |agent: &str| {
        let place = policy.order.iter().position(|it| it == agent);
        place.unwrap_or(usize::MAX)
    };
    let best = ready.into_iter().min_by(|a, b| {
        let known = a.2.is_none().cmp(&b.2.is_none());
        let most_left = || b.2.unwrap_or(0.0).total_cmp(&a.2.unwrap_or(0.0));
        known
            .then_with(|| rank(a.0).cmp(&rank(b.0)))
            .then_with(most_left)
    });
    match best {
        Some((agent, model, left_pct)) => Pick::Agent {
            agent: agent.to_owned(),
            model: model.to_owned(),
            left_pct,
        },
        None => Pick::Wait { resumes_at: back },
    }
}

/// The readings that apply to a model: its own pool and the agent's shared one, or every pool of
/// the agent when it is not known which one the model uses.
fn readings_for<'a>(
    agent: &str,
    model: &str,
    quotas: &'a [QuotaSnapshot],
) -> Vec<&'a QuotaSnapshot> {
    // Claude Code's shared pool is stored as `claude`; the others use the agent's own name.
    let shared = if agent == CLAUDE { "claude" } else { agent };
    let mut readings: Vec<_> = quotas.iter().filter(|q| q.provider == agent).collect();
    if readings.iter().any(|q| q.limit_id == model) {
        readings.retain(|q| [model, shared, agent].contains(&q.limit_id.as_str()));
    }
    readings
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::QuotaWindow;
    use chrono::{Duration, TimeZone};

    const ALL: &[(&str, &str)] = &[
        ("claude-code", "@default"),
        ("codex", "@default"),
        ("antigravity", "@default"),
    ];

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 22, 3, 0, 0).unwrap()
    }

    fn quota(provider: &str, used: f64) -> QuotaSnapshot {
        QuotaSnapshot {
            provider: provider.into(),
            limit_id: provider.into(),
            window: QuotaWindow::FiveHour,
            used_pct: used,
            resets_at: Some(now() + Duration::hours(2)),
            plan: None,
            basis: TrustLevel::Exact,
            observed_at: now(),
            origin: String::new(),
        }
    }

    fn policy() -> PickPolicy {
        PickPolicy {
            min_left_pct: 15.0,
            ..PickPolicy::default()
        }
    }

    fn picked(
        candidates: &[(&str, &str)],
        quotas: &[QuotaSnapshot],
        policy: &PickPolicy,
    ) -> String {
        match pick_agent(candidates, quotas, policy, now()) {
            Pick::Agent { agent, .. } => agent,
            Pick::Wait { .. } => "wait".into(),
        }
    }

    #[test]
    fn claude_works_only_where_the_person_chose_it() {
        let quotas = [quota("claude-code", 0.0), quota("codex", 50.0)];
        assert_eq!(picked(ALL, &quotas, &policy()), "codex");
        let first = PickPolicy {
            order: vec!["claude-code".into()],
            ..policy()
        };
        assert_eq!(
            picked(ALL, &quotas, &first),
            "codex",
            "being first in the order is not enough"
        );
        assert_eq!(picked(&ALL[..1], &quotas, &policy()), "wait");
        let chosen = PickPolicy {
            claude_chosen: true,
            ..policy()
        };
        assert_eq!(picked(ALL, &quotas, &chosen), "claude-code");
    }

    #[test]
    fn only_a_fresh_reading_from_the_provider_counts() {
        let base = quota("codex", 10.0);
        let old = QuotaSnapshot {
            observed_at: now() - Duration::minutes(6),
            ..base.clone()
        };
        let later = QuotaSnapshot {
            observed_at: now() + Duration::minutes(1),
            ..base.clone()
        };
        let guess = QuotaSnapshot {
            basis: TrustLevel::Estimated,
            ..base.clone()
        };
        let unknown = QuotaSnapshot {
            basis: TrustLevel::Unknown,
            ..base.clone()
        };
        for reading in [old, later, guess, unknown] {
            assert_eq!(picked(ALL, &[reading], &policy()), "wait");
        }
        let api = QuotaSnapshot {
            basis: TrustLevel::Api,
            ..base
        };
        assert_eq!(picked(ALL, &[api], &policy()), "codex");
    }

    #[test]
    fn an_agent_needs_enough_left_in_its_fullest_window() {
        assert_eq!(picked(ALL, &[quota("codex", 85.0)], &policy()), "codex");
        assert_eq!(picked(ALL, &[quota("codex", 86.0)], &policy()), "wait");
        let week = QuotaSnapshot {
            window: QuotaWindow::Weekly,
            ..quota("codex", 95.0)
        };
        assert_eq!(picked(ALL, &[quota("codex", 5.0), week], &policy()), "wait");
    }

    #[test]
    fn another_models_pool_does_not_hold_a_named_model_back() {
        let pool = |id: &str, used| QuotaSnapshot {
            limit_id: id.into(),
            ..quota("antigravity", used)
        };
        let quotas = [pool("gemini", 20.0), pool("premium", 99.0)];
        assert_eq!(
            picked(&[("antigravity", "gemini")], &quotas, &policy()),
            "antigravity"
        );
        assert_eq!(
            picked(&[("antigravity", "premium")], &quotas, &policy()),
            "wait"
        );
        for unsure in ["@default", "a-new-model"] {
            assert_eq!(
                picked(&[("antigravity", unsure)], &quotas, &policy()),
                "wait"
            );
        }
    }

    #[test]
    fn the_persons_order_comes_before_most_left() {
        let quotas = [quota("codex", 60.0), quota("antigravity", 10.0)];
        assert_eq!(picked(ALL, &quotas, &policy()), "antigravity");
        let order = PickPolicy {
            order: vec!["codex".into()],
            ..policy()
        };
        assert_eq!(picked(ALL, &quotas, &order), "codex");
    }

    #[test]
    fn a_check_goes_to_another_agent_when_there_is_one() {
        let policy = PickPolicy {
            prefer_not: Some("codex".into()),
            order: vec!["codex".into()],
            ..policy()
        };
        let both = [quota("codex", 10.0), quota("antigravity", 80.0)];
        assert_eq!(picked(ALL, &both, &policy), "antigravity");
        assert_eq!(picked(ALL, &both[..1], &policy), "codex");
    }

    #[test]
    fn an_agent_that_reports_no_limit_is_the_last_resort() {
        let candidates = [("opencode", "@default"), ("codex", "@default")];
        let order = PickPolicy {
            order: vec!["opencode".into()],
            ..policy()
        };
        assert_eq!(
            picked(&candidates, &[quota("codex", 80.0)], &order),
            "codex"
        );
        assert_eq!(
            pick_agent(&candidates, &[quota("codex", 99.0)], &order, now()),
            Pick::Agent {
                agent: "opencode".into(),
                model: "@default".into(),
                left_pct: None
            }
        );
    }

    #[test]
    fn an_agent_whose_reading_is_missing_is_not_one_without_a_limit() {
        assert_eq!(picked(ALL, &[], &policy()), "wait");
    }

    #[test]
    fn with_nothing_left_it_waits_for_the_first_agent_to_come_back() {
        let reset = |provider: &str, window, used, hours| QuotaSnapshot {
            window,
            resets_at: Some(now() + Duration::hours(hours)),
            ..quota(provider, used)
        };
        let quotas = [
            // Back when its week resets, not when its five hours do.
            reset("codex", QuotaWindow::FiveHour, 100.0, 1),
            reset("codex", QuotaWindow::Weekly, 100.0, 40),
            // Back in three hours; its week is fine.
            reset("antigravity", QuotaWindow::FiveHour, 100.0, 3),
            reset("antigravity", QuotaWindow::Weekly, 20.0, 90),
        ];
        assert_eq!(
            pick_agent(ALL, &quotas, &policy(), now()),
            Pick::Wait {
                resumes_at: Some(now() + Duration::hours(3))
            }
        );
        let unknown = QuotaSnapshot {
            resets_at: None,
            ..quota("codex", 100.0)
        };
        assert_eq!(
            pick_agent(ALL, &[unknown], &policy(), now()),
            Pick::Wait { resumes_at: None }
        );
        assert_eq!(
            pick_agent(&[], &[], &policy(), now()),
            Pick::Wait { resumes_at: None }
        );
    }

    #[test]
    fn claudes_shared_limit_counts_for_every_model() {
        let chosen = PickPolicy {
            claude_chosen: true,
            ..policy()
        };
        let pool = |id: &str, used| QuotaSnapshot {
            limit_id: id.into(),
            ..quota("claude-code", used)
        };
        let opus = [("claude-code", "opus")];
        assert_eq!(
            picked(&opus, &[pool("opus", 20.0), pool("claude", 100.0)], &chosen),
            "wait"
        );
        let spent_sonnet = [
            pool("opus", 20.0),
            pool("claude", 20.0),
            pool("sonnet", 100.0),
        ];
        assert_eq!(picked(&opus, &spent_sonnet, &chosen), "claude-code");
    }

    #[test]
    fn an_agent_with_nothing_left_is_never_picked() {
        let any = PickPolicy {
            min_left_pct: 0.0,
            ..policy()
        };
        assert_eq!(picked(ALL, &[quota("codex", 100.0)], &any), "wait");
        assert_eq!(picked(ALL, &[quota("codex", 99.0)], &any), "codex");
    }

    #[test]
    fn an_estimate_does_not_say_when_to_go_on() {
        let guess = QuotaSnapshot {
            basis: TrustLevel::Estimated,
            ..quota("codex", 100.0)
        };
        assert_eq!(
            pick_agent(ALL, &[guess], &policy(), now()),
            Pick::Wait { resumes_at: None }
        );
        // What was full an hour ago is full until it resets.
        let old = QuotaSnapshot {
            observed_at: now() - Duration::hours(1),
            ..quota("codex", 100.0)
        };
        assert_eq!(
            pick_agent(ALL, &[old], &policy(), now()),
            Pick::Wait {
                resumes_at: Some(now() + Duration::hours(2))
            }
        );
    }
}

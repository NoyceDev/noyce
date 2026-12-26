//! The spending limit of a worker plan. What its workers used is added up from the usage their
//! agents reported, so a worker whose agent reports none is named as not reported and never
//! counted as free. At 80 percent the person and the main chat are told once, at the limit once
//! more. Then nothing new starts, and the workers at work go on.

use crate::orchestration::OrchestrationPlan;
use noyce_core::TrustLevel;
use noyce_store::Database;
use serde::Serialize;

/// Share of the limit at which it is announced.
const NEAR: f64 = 0.8;

/// Why a worker of a plan at its limit is not set to work again.
pub(crate) const REACHED: &str =
    "Its plan has reached its spending limit. The person can raise it in the Workers pane.";

/// Where a plan stands against its limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Level {
    /// It has no limit.
    Unset,
    Below,
    Near,
    Reached,
}

/// What the workers of a plan have used so far.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct Spend {
    /// The part that has a price; `None` when nothing has.
    pub(crate) usd: Option<f64>,
    /// `unknown` as soon as a part is missing: `usd` is then the least it can be.
    pub(crate) trust: TrustLevel,
    /// Workers that started and whose cost is not, or not wholly, reported.
    pub(crate) unreported: usize,
    pub(crate) level: Level,
}

/// Adds up every try of every worker of `plan`.
pub(crate) fn of(db: &Database, plan: &OrchestrationPlan) -> Spend {
    let mut usd: Option<f64> = None;
    let mut unreported = 0;
    for worker in &plan.workers {
        let mut missing = false;
        for chat in worker.past_sessions.iter().chain(&worker.session_id) {
            let spend = db.chat_spend(chat).unwrap_or_default();
            missing |= !spend.complete;
            if let Some(more) = spend.usd {
                usd = Some(usd.unwrap_or(0.0) + more);
            }
        }
        unreported += usize::from(missing);
    }
    let level = match (plan.budget_usd.filter(|limit| *limit > 0.0), usd) {
        (None, _) => Level::Unset,
        (Some(limit), Some(usd)) if usd >= limit => Level::Reached,
        (Some(limit), Some(usd)) if usd >= limit * NEAR => Level::Near,
        _ => Level::Below,
    };
    Spend {
        trust: if usd.is_some() && unreported == 0 {
            TrustLevel::Estimated
        } else {
            TrustLevel::Unknown
        },
        usd,
        unreported,
        level,
    }
}

/// "~$4.10 of its $5.00 limit", and what is missing from it.
fn amount(spend: &Spend, limit: f64) -> String {
    let least = if spend.unreported > 0 {
        "at least "
    } else {
        ""
    };
    let missing = match spend.unreported {
        0 => String::new(),
        1 => " (the cost of 1 worker is not fully reported)".to_owned(),
        n => format!(" (the cost of {n} workers is not fully reported)"),
    };
    format!(
        "{least}~${:.2} of its ${limit:.2} spending limit{missing}",
        spend.usd.unwrap_or_default()
    )
}

/// Why nothing new starts in `plan`, once its limit is reached.
pub(crate) fn reached(db: &Database, plan: &OrchestrationPlan) -> Option<String> {
    let limit = plan.budget_usd?;
    let spend = of(db, plan);
    (spend.level == Level::Reached).then(|| {
        format!(
            "The plan has used {}. Workers at work go on, and nothing new starts until the person raises the limit in the Workers pane.",
            amount(&spend, limit)
        )
    })
}

/// Tells the person and the main chat once when `plan` comes near its limit, and once when it
/// reaches it. What was told is noted in the plan, for the caller to save.
pub(crate) fn tell(db: &Database, plan: &mut OrchestrationPlan) {
    use noyce_core::notifications::{NotificationEventKind, RedactedNotificationPayload};
    let Some(limit) = plan.budget_usd else {
        return;
    };
    let spend = of(db, plan);
    let (event, word, then) = match spend.level {
        Level::Near => (
            NotificationEventKind::BudgetWarning,
            "near",
            "At the limit nothing new starts.",
        ),
        Level::Reached => (
            NotificationEventKind::BudgetExceeded,
            "reached",
            "Workers at work go on, and nothing new starts until the person raises the limit in the Workers pane.",
        ),
        Level::Unset | Level::Below => return,
    };
    let key = format!("{word}-{limit:.2}");
    if plan.limit_told.as_deref() == Some(&key) {
        return;
    }
    let title = noyce_core::redact::redact_chat_content(&plan.title);
    let text = format!(
        "The plan \"{title}\" has used {}. {then}",
        amount(&spend, limit)
    );
    let lead = plan.lead_id.as_deref().unwrap_or_default();
    crate::lead::note(
        db,
        lead,
        &format!("{}-limit-{}", plan.id, key.replace('.', "-")),
        &text,
    );
    let settings = db.get_notification_settings().unwrap_or_default();
    if settings.budget_alert {
        let payload = RedactedNotificationPayload {
            event,
            agent: "Noyce".to_owned(),
            session_title: String::new(),
        };
        let id = format!("budget:{word}:{}:{limit:.2}", plan.id);
        let _ = db.automation_notice_with_push(&id, lead, None, &text, &payload);
    }
    plan.limit_told = Some(key);
}

/// Reads a limit a person or an agent named: a positive amount, or `null` for none.
pub(crate) fn parse_limit(raw: &serde_json::Value) -> Result<Option<f64>, String> {
    if raw.is_null() {
        return Ok(None);
    }
    raw.as_f64()
        .filter(|limit| limit.is_finite() && (0.01..=1_000_000.0).contains(limit))
        .map(Some)
        .ok_or_else(|| {
            "The spending limit is an amount in US dollars of at least 0.01, or left out for none."
                .to_owned()
        })
}

#[cfg(test)]
#[path = "plan_spend_tests.rs"]
pub(crate) mod tests;

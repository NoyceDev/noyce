//! Quota state and pace derived from a snapshot (SPEC 3.9).
//!
//! Pure: `now` is always a parameter, so results are deterministic and testable.

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use crate::{QuotaSnapshot, QuotaWindow, TrustLevel};

/// Remaining percentage below which a window is reported as low.
pub const LOW_REMAINING_PCT: f64 = 20.0;
/// Readings older than this are shown as last seen (SPEC 3.9).
pub const STALE_AFTER: Duration = Duration::minutes(2);
/// Pace is not reported before this fraction of a window has elapsed.
const MIN_PACE_ELAPSED: f64 = 0.05;
/// Usage within this many percentage points of even pace counts as on pace.
const ON_PACE_BAND_PCT: f64 = 5.0;

/// Why a provider's live quota source is unavailable due to expired subscription or revoked sign-in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderAuthState {
    /// Subscription, billing plan, or OAuth session expired.
    Expired,
    /// User sign-in was revoked or is missing and needs interactive re-authentication.
    AuthRequired,
}

/// Display state of one quota window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum QuotaState {
    /// Plenty of capacity left.
    Ok,
    /// Less than [`LOW_REMAINING_PCT`] left.
    Low,
    /// Nothing left until the window resets.
    Exhausted,
    /// Provider subscription or credential has expired or been revoked.
    Expired,
    /// The recorded reset time has passed and no newer reading exists yet.
    ResetUnconfirmed,
    /// The reading cannot describe capacity.
    Unknown,
}

impl QuotaState {
    /// Ordering used to pick the worst window: `Exhausted > Low > Unknown = Expired > ResetUnconfirmed > Ok`.
    #[must_use]
    pub const fn severity(self) -> u8 {
        match self {
            Self::Exhausted => 4,
            Self::Low => 3,
            Self::Unknown | Self::Expired => 2,
            Self::ResetUnconfirmed => 1,
            Self::Ok => 0,
        }
    }
}

/// Whether usage is ahead of, behind, or at even pace for the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PaceVerdict {
    /// Within the on-pace band of even use.
    OnPace,
    /// Using faster than even pace.
    Ahead,
    /// Using slower than even pace (capacity in reserve).
    Behind,
}

/// Pace of usage across a window.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct QuotaPace {
    /// Remaining percentage expected at `now` if usage were even across the window.
    pub pace_remaining_pct: f64,
    /// Actual remaining minus expected remaining; negative means using faster than pace.
    pub delta_pct: f64,
    /// Verdict derived from `delta_pct`.
    pub verdict: PaceVerdict,
    /// When the window would run out at the current rate, if before the reset and the observation is fresh.
    pub runs_out_at: Option<DateTime<Utc>>,
    /// Whether the underlying observation is older than [`STALE_AFTER`].
    pub stale: bool,
    /// Why `runs_out_at` was withheld when `stale` is true.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stale_reason: Option<String>,
}

/// Length of a quota window.
#[must_use]
pub fn window_length(window: QuotaWindow) -> Duration {
    match window {
        QuotaWindow::FiveHour => Duration::hours(5),
        QuotaWindow::Weekly => Duration::days(7),
        QuotaWindow::Monthly => Duration::days(30),
    }
}

/// Returns true when the recorded reset timestamp is at or before `now`.
#[must_use]
pub fn reset_passed(s: &QuotaSnapshot, now: DateTime<Utc>) -> bool {
    s.resets_at.is_some_and(|reset| reset <= now)
}

/// Effective trust basis for a snapshot; assumed resets are always [`TrustLevel::Estimated`].
#[must_use]
pub fn effective_basis(s: &QuotaSnapshot, now: DateTime<Utc>) -> TrustLevel {
    if reset_passed(s, now) && s.basis != TrustLevel::Unknown && s.used_pct.is_finite() {
        TrustLevel::Estimated
    } else {
        s.basis
    }
}

/// Effective used percentage for a snapshot; assumed resets report `0.0` until confirmed.
#[must_use]
pub fn effective_used_pct(s: &QuotaSnapshot, now: DateTime<Utc>) -> f64 {
    if reset_passed(s, now) && s.basis != TrustLevel::Unknown && s.used_pct.is_finite() {
        0.0
    } else {
        s.used_pct
    }
}

/// Remaining percentage, or `None` when the reading cannot describe capacity.
#[must_use]
pub fn remaining_pct(s: &QuotaSnapshot, now: DateTime<Utc>) -> Option<f64> {
    if s.basis == TrustLevel::Unknown || !s.used_pct.is_finite() {
        return None;
    }
    if reset_passed(s, now) {
        return Some(100.0);
    }
    Some((100.0 - s.used_pct).clamp(0.0, 100.0))
}

/// Display state for a snapshot.
#[must_use]
pub fn quota_state(s: &QuotaSnapshot, now: DateTime<Utc>) -> QuotaState {
    if reset_passed(s, now) && s.basis != TrustLevel::Unknown && s.used_pct.is_finite() {
        return QuotaState::ResetUnconfirmed;
    }
    match remaining_pct(s, now) {
        None => QuotaState::Unknown,
        Some(left) if left <= 0.0 => QuotaState::Exhausted,
        Some(left) if left < LOW_REMAINING_PCT => QuotaState::Low,
        Some(_) => QuotaState::Ok,
    }
}

/// Pace for a snapshot, when it can be computed honestly.
#[must_use]
pub fn quota_pace(s: &QuotaSnapshot, now: DateTime<Utc>) -> Option<QuotaPace> {
    quota_pace_with_history(s, &[], now)
}

/// Compares the whole-window pace with consumption over the last 15 minutes of the same window.
#[must_use]
pub fn quota_pace_with_history(
    s: &QuotaSnapshot,
    history: &[QuotaSnapshot],
    now: DateTime<Utc>,
) -> Option<QuotaPace> {
    if !matches!(quota_state(s, now), QuotaState::Ok | QuotaState::Low)
        || !matches!(s.basis, TrustLevel::Exact | TrustLevel::Api)
    {
        return None;
    }
    let resets_at = s.resets_at?;
    let remaining = remaining_pct(s, now)?;
    let len = window_length(s.window);
    let start = resets_at - len;
    let elapsed = ((now - start).num_seconds() as f64 / len.num_seconds() as f64).clamp(0.0, 1.0);
    if elapsed < MIN_PACE_ELAPSED {
        return None;
    }
    let pace_remaining_pct = 100.0 * (1.0 - elapsed);
    let delta_pct = remaining - pace_remaining_pct;
    let verdict = if delta_pct < -ON_PACE_BAND_PCT {
        PaceVerdict::Ahead
    } else if delta_pct > ON_PACE_BAND_PCT {
        PaceVerdict::Behind
    } else {
        PaceVerdict::OnPace
    };
    let stale = is_stale(s, now);
    let stale_reason = stale.then(|| "Observation is older than 2 minutes.".to_owned());
    let recent_rate = history
        .iter()
        .filter(|sample| {
            sample.provider == s.provider
                && sample.limit_id == s.limit_id
                && sample.window == s.window
                && sample.origin == s.origin
                && sample.resets_at == s.resets_at
                && sample.basis == s.basis
                && sample.used_pct.is_finite()
                && sample.observed_at >= s.observed_at - Duration::minutes(15)
                && sample.observed_at <= s.observed_at - Duration::minutes(2)
        })
        .min_by_key(|sample| sample.observed_at)
        .map_or(0.0, |sample| {
            (s.used_pct - sample.used_pct)
                / (s.observed_at - sample.observed_at).num_seconds() as f64
        });
    let rate = (s.used_pct / (now - start).num_seconds() as f64).max(recent_rate);
    let runs_out_at = (!stale && rate > 0.0)
        .then(|| (remaining / rate) as i64)
        .filter(|seconds| *seconds < (resets_at - now).num_seconds())
        .map(|seconds| now + Duration::seconds(seconds));
    Some(QuotaPace {
        pace_remaining_pct,
        delta_pct,
        verdict,
        runs_out_at,
        stale,
        stale_reason,
    })
}

/// Whether the reading is older than [`STALE_AFTER`].
#[must_use]
pub fn is_stale(s: &QuotaSnapshot, now: DateTime<Utc>) -> bool {
    now - s.observed_at > STALE_AFTER
}

/// Whether `model` (`Claude Opus 5.5 (High)`, `claude-opus-5-5`) belongs to the pool member `name`
/// (`Claude Opus`, `Gemini Pro`): every word of `name` appears in `model` in the same order, so
/// version numbers and effort suffixes between them are ignored. Pure and case-insensitive.
#[must_use]
pub fn model_matches_pool_name(model: &str, name: &str) -> bool {
    fn words(text: &str) -> Vec<String> {
        text.split(|c: char| !c.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .map(str::to_lowercase)
            .collect()
    }
    let wanted = words(name);
    if wanted.is_empty() {
        return false;
    }
    let mut have = words(model).into_iter();
    wanted.iter().all(|want| have.any(|word| word == *want))
}

/// Least share left that still makes an agent worth suggesting (SPEC 3.9).
pub const FALLBACK_MIN_LEFT_PCT: f64 = 20.0;

/// The agent to suggest when `current` is about to run out: the first in the user's
/// `order` (other than `current`) with at least [`FALLBACK_MIN_LEFT_PCT`] left; with no
/// order, the agent with the most left. `left` maps provider to its tightest remaining share.
#[must_use]
pub fn suggest_fallback(
    current: &str,
    order: &[String],
    left: &std::collections::HashMap<String, f64>,
) -> Option<String> {
    let eligible =
        |p: &str| p != current && left.get(p).is_some_and(|v| *v >= FALLBACK_MIN_LEFT_PCT);
    if let Some(p) = order.iter().find(|p| eligible(p)) {
        return Some(p.clone());
    }
    let mut rest: Vec<(&String, &f64)> = left.iter().filter(|(p, _)| eligible(p)).collect();
    rest.sort_by(|a, b| b.1.total_cmp(a.1).then(a.0.cmp(b.0)));
    rest.first().map(|(p, _)| (*p).clone())
}

#[cfg(test)]
mod tests {
    #[test]
    fn fallback_follows_order_then_most_left() {
        let left: std::collections::HashMap<String, f64> = [
            ("codex".to_owned(), 61.0),
            ("antigravity".to_owned(), 2.0),
            ("claude-code".to_owned(), 5.0),
        ]
        .into();
        let order = vec!["antigravity".to_owned(), "codex".to_owned()];
        assert_eq!(
            super::suggest_fallback("claude-code", &order, &left).as_deref(),
            Some("codex")
        );
        assert_eq!(
            super::suggest_fallback("claude-code", &[], &left).as_deref(),
            Some("codex")
        );
        assert_eq!(super::suggest_fallback("codex", &order, &left), None);
    }

    use super::*;
    use chrono::TimeZone;

    #[test]
    fn pool_names_match_models_by_ordered_words() {
        assert!(model_matches_pool_name(
            "Claude Opus 5.5 (High)",
            "Claude Opus"
        ));
        assert!(model_matches_pool_name("claude-opus-5-5", "Claude Opus"));
        assert!(model_matches_pool_name(
            "Gemini 3.1 Pro (High)",
            "Gemini Pro"
        ));
        assert!(model_matches_pool_name("GPT-OSS 120B (Medium)", "GPT-OSS"));
        assert!(!model_matches_pool_name("Claude Sonnet 5", "Claude Opus"));
        assert!(!model_matches_pool_name("Pro Gemini", "Gemini Pro"));
        assert!(!model_matches_pool_name("anything", " "));
    }

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 11, 12, 12, 0, 0)
            .single()
            .unwrap_or_default()
    }

    fn snap(
        window: QuotaWindow,
        used: f64,
        resets_in: Duration,
        basis: TrustLevel,
    ) -> QuotaSnapshot {
        QuotaSnapshot {
            provider: "codex".into(),
            limit_id: "codex".into(),
            window,
            used_pct: used,
            resets_at: Some(now() + resets_in),
            plan: None,
            basis,
            observed_at: now(),
            origin: String::new(),
        }
    }

    #[test]
    fn a_chat_on_an_ssh_machine_uses_that_machines_readings_only_there() {
        assert_eq!(
            workspace_origin("ssh://dev@box:2222/srv/app"),
            "ssh:dev@box:2222"
        );
        assert_eq!(workspace_origin("/srv/app"), "");
        let here: QuotaSnapshot = serde_json::from_value(serde_json::json!({
            "provider": "codex", "limit_id": "codex", "window": "weekly", "used_pct": 1.0,
            "resets_at": null, "plan": null, "basis": "api", "observed_at": "2026-12-22T00:00:00Z"
        }))
        .expect("reading");
        let mut there = here.clone();
        there.origin = "ssh:dev@box".into();
        let all = [here.clone(), there.clone()];
        assert_eq!(prefer_origin(&all, "ssh:dev@box"), [there.clone()]);
        assert_eq!(
            prefer_origin(&all, "ssh:dev@other"),
            std::slice::from_ref(&here)
        );
        assert_eq!(prefer_origin(&all, "wsl:Ubuntu"), [here]);
        assert!(prefer_origin(&[there], "").is_empty());
    }

    #[test]
    fn prefer_origin_keeps_the_matching_account_and_falls_back_per_provider() {
        let host = snap(
            QuotaWindow::FiveHour,
            10.0,
            Duration::hours(1),
            TrustLevel::Exact,
        );
        let mut wsl = host.clone();
        wsl.origin = "wsl:Ubuntu".into();
        wsl.used_pct = 80.0;
        let mut claude = host.clone();
        claude.provider = "claude-code".into();
        let all = [host, wsl, claude];
        let picked = prefer_origin(&all, "wsl:Ubuntu");
        assert_eq!(
            picked.len(),
            2,
            "wsl codex plus the host-only claude fallback"
        );
        assert!(
            picked
                .iter()
                .any(|s| s.provider == "codex" && s.used_pct == 80.0)
        );
        assert!(picked.iter().any(|s| s.provider == "claude-code"));
        assert_eq!(prefer_origin(&all, "").len(), 2);
        assert_eq!(prefer_origin(&all, "wsl:Other").len(), 3);
    }

    #[test]
    fn current_pools_preserves_current_blockers_and_other_sources() {
        for provider in ["codex", "claude-code", "antigravity", "other"] {
            let mut old = snap(
                QuotaWindow::FiveHour,
                100.0,
                Duration::hours(1),
                TrustLevel::Exact,
            );
            old.provider = provider.into();
            old.observed_at -= Duration::days(30);
            let mut fresh = old.clone();
            fresh.limit_id = "current".into();
            fresh.observed_at = now();
            let mut unknown = fresh.clone();
            unknown.window = QuotaWindow::Weekly;
            unknown.basis = TrustLevel::Unknown;
            let mut other_origin = old.clone();
            other_origin.origin = "wsl:Ubuntu".into();
            let mut other_provider = old.clone();
            other_provider.provider = "unrelated".into();
            let samples = vec![
                old,
                fresh.clone(),
                unknown.clone(),
                other_origin.clone(),
                other_provider.clone(),
            ];
            assert_eq!(
                current_pools(&samples),
                vec![fresh, unknown, other_origin, other_provider]
            );
        }
    }

    #[test]
    fn state_ok_when_plenty_left() {
        let s = snap(
            QuotaWindow::Weekly,
            30.0,
            Duration::days(3),
            TrustLevel::Exact,
        );
        assert_eq!(quota_state(&s, now()), QuotaState::Ok);
        assert_eq!(remaining_pct(&s, now()), Some(70.0));
    }

    #[test]
    fn state_low_below_twenty_left() {
        let s = snap(
            QuotaWindow::Weekly,
            85.0,
            Duration::days(3),
            TrustLevel::Exact,
        );
        assert_eq!(quota_state(&s, now()), QuotaState::Low);
    }

    #[test]
    fn state_exhausted_at_full_use() {
        let s = snap(
            QuotaWindow::Weekly,
            100.0,
            Duration::days(3),
            TrustLevel::Exact,
        );
        assert_eq!(quota_state(&s, now()), QuotaState::Exhausted);
    }

    #[test]
    fn state_reset_unconfirmed_after_reset_time() {
        let s = snap(
            QuotaWindow::FiveHour,
            50.0,
            -Duration::minutes(1),
            TrustLevel::Exact,
        );
        assert_eq!(quota_state(&s, now()), QuotaState::ResetUnconfirmed);
        assert_eq!(remaining_pct(&s, now()), Some(100.0));
        assert!((effective_used_pct(&s, now()) - 0.0).abs() < 1e-9);
        assert_eq!(effective_basis(&s, now()), TrustLevel::Estimated);
    }

    #[test]
    fn state_reset_unconfirmed_at_exact_reset_boundary() {
        let s = snap(
            QuotaWindow::FiveHour,
            99.0,
            Duration::zero(),
            TrustLevel::Api,
        );
        assert_eq!(quota_state(&s, now()), QuotaState::ResetUnconfirmed);
        assert_eq!(remaining_pct(&s, now()), Some(100.0));
        assert_eq!(effective_basis(&s, now()), TrustLevel::Estimated);
    }

    #[test]
    fn state_unknown_for_unknown_basis() {
        let s = snap(
            QuotaWindow::Weekly,
            10.0,
            Duration::days(3),
            TrustLevel::Unknown,
        );
        assert_eq!(quota_state(&s, now()), QuotaState::Unknown);
    }

    #[test]
    fn state_unknown_for_nan_used() {
        let s = snap(
            QuotaWindow::Weekly,
            f64::NAN,
            Duration::days(3),
            TrustLevel::Exact,
        );
        assert_eq!(quota_state(&s, now()), QuotaState::Unknown);
    }

    #[test]
    fn pace_none_for_estimated_basis() {
        let s = snap(
            QuotaWindow::Weekly,
            50.0,
            Duration::hours(84),
            TrustLevel::Estimated,
        );
        assert_eq!(quota_pace(&s, now()), None);
    }

    #[test]
    fn pace_none_in_first_five_percent_of_window() {
        // 10 minutes into a 5 hour window is 3.3% elapsed.
        let s = snap(
            QuotaWindow::FiveHour,
            5.0,
            Duration::minutes(290),
            TrustLevel::Exact,
        );
        assert_eq!(quota_pace(&s, now()), None);
    }

    #[test]
    fn pace_on_pace_when_usage_even() {
        let s = snap(
            QuotaWindow::Weekly,
            50.0,
            Duration::hours(84),
            TrustLevel::Exact,
        );
        let pace = quota_pace(&s, now()).expect("pace");
        assert_eq!(pace.verdict, PaceVerdict::OnPace);
        assert!((pace.pace_remaining_pct - 50.0).abs() < 1e-9);
        assert!(pace.delta_pct.abs() < 1e-9);
        assert_eq!(pace.runs_out_at, None);
    }

    #[test]
    fn recent_burn_predicts_exhaustion_even_when_whole_window_is_on_pace() {
        let recent = QuotaSnapshot {
            provider: "claude-code".into(),
            limit_id: "claude".into(),
            window: QuotaWindow::FiveHour,
            used_pct: 87.0,
            resets_at: Some(now() + Duration::minutes(30)),
            plan: None,
            basis: TrustLevel::Exact,
            observed_at: now(),
            origin: "host".into(),
        };
        let previous = QuotaSnapshot {
            used_pct: 83.0,
            observed_at: now() - Duration::minutes(8),
            ..recent.clone()
        };
        let pace = quota_pace_with_history(&recent, &[previous], now()).expect("pace");
        assert_eq!(pace.verdict, PaceVerdict::OnPace);
        assert_eq!(pace.runs_out_at, Some(now() + Duration::minutes(26)));
    }

    #[test]
    fn pace_ahead_with_run_out_before_reset() {
        let s = snap(
            QuotaWindow::FiveHour,
            80.0,
            Duration::minutes(150),
            TrustLevel::Exact,
        );
        let pace = quota_pace(&s, now()).expect("pace");
        assert_eq!(pace.verdict, PaceVerdict::Ahead);
        let eta = pace.runs_out_at.expect("run out");
        assert!(eta > now());
        assert!(eta < s.resets_at.expect("reset"));
    }

    #[test]
    fn pace_behind_when_in_reserve() {
        let s = snap(
            QuotaWindow::Weekly,
            20.0,
            Duration::hours(84),
            TrustLevel::Exact,
        );
        let pace = quota_pace(&s, now()).expect("pace");
        assert_eq!(pace.verdict, PaceVerdict::Behind);
        assert!((pace.delta_pct - 30.0).abs() < 1e-9);
        assert_eq!(pace.runs_out_at, None);
    }

    #[test]
    fn pace_ahead_late_in_window_still_runs_out_before_reset() {
        // Under a linear projection, a window that is ahead of pace always runs out before its
        // reset, so the "ahead without run-out" branch is purely defensive. Assert the invariant
        // at the extreme the plan names (90% elapsed, 96% used).
        let s = snap(
            QuotaWindow::Weekly,
            96.0,
            Duration::hours(17),
            TrustLevel::Exact,
        );
        let pace = quota_pace(&s, now()).expect("pace");
        assert_eq!(pace.verdict, PaceVerdict::Ahead);
        assert!(
            pace.runs_out_at
                .is_some_and(|eta| eta < s.resets_at.unwrap_or_default())
        );
    }

    #[test]
    fn stale_after_two_minutes() {
        let s = snap(
            QuotaWindow::Weekly,
            10.0,
            Duration::days(3),
            TrustLevel::Exact,
        );
        assert!(!is_stale(&s, now() + Duration::minutes(2)));
        assert!(is_stale(
            &s,
            now() + Duration::minutes(2) + Duration::seconds(1)
        ));
    }

    #[test]
    fn pace_stale_omits_runs_out_projection_with_reason() {
        let mut s = snap(
            QuotaWindow::FiveHour,
            99.0,
            Duration::minutes(66),
            TrustLevel::Exact,
        );
        s.observed_at = now() - Duration::hours(2);
        let pace = quota_pace(&s, now()).expect("pace");
        assert!(pace.stale);
        assert!(pace.stale_reason.is_some());
        assert_eq!(pace.runs_out_at, None);
    }

    #[test]
    fn severity_orders_exhausted_first() {
        let order = [
            QuotaState::Exhausted,
            QuotaState::Low,
            QuotaState::Unknown,
            QuotaState::ResetUnconfirmed,
            QuotaState::Ok,
        ];
        let severities: Vec<u8> = order.iter().map(|s| s.severity()).collect();
        assert_eq!(severities, vec![4, 3, 2, 1, 0]);
    }
}

/// Words agents print when a provider refuses work for a limit, lowercase.
pub const LIMIT_MARKERS: &[&str] = &[
    "individual quota reached",
    "quota reached",
    "usage limit reached",
    "you've hit your usage limit",
    "usage_limit_reached",
    "you've hit your limit",
    "rate limit reached",
    "rate limit exceeded",
    "quota exceeded",
    "rate_limit_exceeded",
    "resource_exhausted",
    "too many requests",
];

/// `text` as [`LIMIT_MARKERS`] are written: lowercase, with a plain apostrophe (Codex 0.179
/// writes "You\u{2019}ve hit your usage limit" with a curly one).
#[must_use]
pub fn limit_words(text: &str) -> String {
    text.to_ascii_lowercase().replace('\u{2019}', "'")
}

fn has_limit_marker(line: &str) -> bool {
    let words = limit_words(line);
    LIMIT_MARKERS.iter().any(|marker| words.contains(marker))
}

/// Recognizes an explicit provider rejection without guessing quota from generic errors.
#[must_use]
pub fn terminal_limit_message(text: &str) -> Option<String> {
    text.lines()
        .rev()
        .find(|line| has_limit_marker(line))
        .map(limit_message)
}

fn limit_message(line: &str) -> String {
    format!(
        "Limit reached. {}",
        line.trim().chars().take(400).collect::<String>()
    )
}

/// The limit an agent's screen shows now: its last limit line, when only the agent's own
/// screen furniture follows it (the input line, dividers, menu choices, key hints, turn
/// markers). The same words in a command, its output or a reply are followed by more output.
#[must_use]
pub fn live_terminal_limit<S: AsRef<str>>(lines: &[S]) -> Option<String> {
    let at = lines
        .iter()
        .rposition(|line| has_limit_marker(line.as_ref()))?;
    // Codex marks its own notices with a square and wraps a long one over several rows, up to
    // the next empty one. The reset time is often in the last of them.
    let wrapped = if lines[at].as_ref().trim_start().starts_with('\u{25a0}') {
        lines[at + 1..]
            .iter()
            .take_while(|line| {
                let line = line.as_ref().trim();
                !line.is_empty() && !screen_furniture(line)
            })
            .count()
    } else {
        0
    };
    let end = at + 1 + wrapped;
    // Below the last input line is only the agent's footer, whatever it says there.
    let footer = lines[end..]
        .iter()
        .rposition(|line| is_input_line(line.as_ref()))
        .map_or(lines.len(), |input| end + input);
    lines[end..footer]
        .iter()
        .all(|line| screen_furniture(line.as_ref()))
        .then(|| {
            let rows: Vec<&str> = lines[at..end]
                .iter()
                .map(|line| line.as_ref().trim())
                .collect();
            limit_message(&rows.join(" "))
        })
}

/// The rows of the last thing an agent's screen says above its input line, without the screen
/// furniture around it. A message wrapped over several rows is all of them.
#[must_use]
pub fn last_words_shown<S: AsRef<str>>(lines: &[S]) -> Vec<&str> {
    let input = lines
        .iter()
        .rposition(|line| is_input_line(line.as_ref()))
        .unwrap_or(lines.len());
    // Claude Code notes how long a turn took below what the turn said.
    let around = |line: &str| screen_furniture(line) || line.trim().starts_with('\u{273b}');
    let mut rows: Vec<&str> = lines[..input]
        .iter()
        .rev()
        .map(AsRef::as_ref)
        .skip_while(|line| around(line))
        .take_while(|line| !line.trim().is_empty() && !is_input_line(line))
        .collect();
    rows.reverse();
    rows
}

/// The line an agent's terminal takes input on, with or without a placeholder.
fn is_input_line(line: &str) -> bool {
    ["\u{276f}", "\u{203a}", ">"]
        .iter()
        .any(|prompt| line.trim_start().starts_with(prompt))
}

/// A line an agent's terminal draws around its output rather than as output.
fn screen_furniture(line: &str) -> bool {
    let line = line.trim();
    let lower = line.to_ascii_lowercase();
    let after_cursor = line.trim_start_matches(['\u{276f}', '\u{203a}', '>', ' ']);
    line.is_empty()
        || is_input_line(line)
        || line == "$"
        // Borders and dividers.
        || line.chars().all(|c| matches!(c, '\u{2500}'..='\u{257f}' | '-' | '=' | '_' | '|' | ' '))
        // Menu choices such as "1. Stop and wait for limit to reset".
        || after_cursor.split_once(". ").is_some_and(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
        // Key hints and the status footer.
        || ["for shortcuts", "esc to", "enter to", "ctrl+", "shift+tab", "tab to", "context left", "to cycle"]
            .iter()
            .any(|hint| lower.contains(hint))
        || ["[ERROR]", "[DONE]", "[CANCEL]"].iter().any(|marker| line.starts_with(marker))
}

#[cfg(test)]
mod terminal_limit_tests {
    #[test]
    fn explicit_rejection_keeps_reset_but_generic_errors_are_not_quota() {
        let message =
            super::terminal_limit_message("Individual quota reached. Resets in 110h28m58s.")
                .expect("limit");
        assert!(message.contains("Resets in 110h28m58s"));
        assert!(super::terminal_limit_message("Network error").is_none());
        assert!(super::terminal_limit_message("Context window 80% used").is_none());
    }

    #[test]
    fn a_limit_is_live_only_when_screen_furniture_alone_follows_it() {
        use super::live_terminal_limit;
        // Codex: the error, then its input line and footer redrawn below it.
        let codex = [
            "\u{25a0} You've hit your usage limit. Try again at 3:45 PM.",
            "",
            "\u{203a} Ask Codex to do anything",
            "  ? for shortcuts                                  100% context left",
        ];
        assert_eq!(
            live_terminal_limit(&codex).as_deref(),
            Some("Limit reached. \u{25a0} You've hit your usage limit. Try again at 3:45 PM.")
        );
        // Codex 0.179.0 at 80 columns: a curly apostrophe, and the notice over three rows.
        let wrapped = [
            "\u{25a0} You\u{2019}ve hit your usage limit. Upgrade to Pro (https://chatgpt.com/explore/pro),",
            "visit https://chatgpt.com/settings/usage to purchase more credits or try again",
            "at 9:28 PM.",
            "",
            "\u{2500}\u{2500}\u{2500}\u{2500}",
            "\u{203a} Ask Codex to do anything",
            "\u{2500}\u{2500}\u{2500}\u{2500}",
            "  gpt-5.5 default \u{b7} /work \u{b7} Fix the tests",
        ];
        let message = live_terminal_limit(&wrapped).expect("limit");
        assert!(message.ends_with("try again at 9:28 PM."), "{message}");
        // The person went on and got an answer: the old notice is history.
        let answered = [
            "\u{25a0} You\u{2019}ve hit your usage limit. Try again at 9:28 PM.",
            "",
            "\u{203a} go on",
            "\u{2022} Done, the tests pass.",
            "\u{203a} Ask Codex to do anything",
            "  gpt-5.5 default \u{b7} /work",
        ];
        assert_eq!(live_terminal_limit(&answered), None);
        // Claude: the limit, then its menu.
        let claude = [
            "You've hit your limit \u{b7} resets 11pm",
            "\u{276f} 1. Stop and wait for limit to reset",
            "  2. Switch to extra usage",
            "Enter to confirm \u{b7} Esc to cancel",
            "\u{2500}\u{2500}\u{2500}\u{2500}",
        ];
        assert!(live_terminal_limit(&claude).is_some());
        // The words in a command and its output, then a reply: not live.
        let grep = [
            "\u{23fa} Bash(grep -rn resource_exhausted crates)",
            "  \u{23bf} crates/core/src/quota.rs:654: \"resource_exhausted\",",
            "\u{23fa} Only the marker list mentions it.",
            "> ",
            "? for shortcuts",
        ];
        assert_eq!(live_terminal_limit(&grep), None);
        assert_eq!(live_terminal_limit(&["all good", "> "]), None);
    }
}
/// Narrows `snapshots` to the readings of the account a session runs under. For each provider,
/// readings whose origin equals `origin` win when any exist; otherwise every local reading of that
/// provider is kept, so a session never ends up with no limits at all.
#[must_use]
pub fn prefer_origin(snapshots: &[QuotaSnapshot], origin: &str) -> Vec<QuotaSnapshot> {
    snapshots
        .iter()
        .filter(|s| {
            s.origin == origin
                || !s.origin.starts_with("ssh:")
                    && !snapshots
                        .iter()
                        .any(|o| o.provider == s.provider && o.origin == origin)
        })
        .cloned()
        .collect()
}

/// The origin of the limits a chat in `workspace` uses: `ssh:<address>` for a folder on an SSH
/// machine (`ssh://<address>/...`), `wsl:<distro>` inside a distro share, else empty.
#[must_use]
pub fn workspace_origin(workspace: &str) -> String {
    workspace.strip_prefix("ssh://").map_or_else(
        || crate::wsl::origin_of(workspace),
        |rest| format!("ssh:{}", rest.split('/').next().unwrap_or(rest)),
    )
}

/// How one place (this computer, a WSL distro) reads a provider's exact limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaceState {
    /// The last poll read limits there.
    Ok,
    /// No reading, but nothing there used the agent lately (never signed in, or a sign-in left
    /// to lapse): neutral, not a problem, and not worth retrying.
    Idle,
    /// The agent is used there and its limits cannot be read: the person can fix it.
    NeedsAttention,
}

/// The state of one place from its last poll: `failure` is why it gave no reading, `in_use`
/// whether the agent ran there lately.
#[must_use]
pub fn place_state(failure: Option<&str>, in_use: bool) -> PlaceState {
    match failure {
        None => PlaceState::Ok,
        Some(_) if !in_use => PlaceState::Idle,
        Some(_) => PlaceState::NeedsAttention,
    }
}

/// A place in words that follow "on" or "in": "this computer", "WSL Ubuntu".
#[must_use]
pub fn place_name(origin: &str) -> String {
    origin.strip_prefix("wsl:").map_or_else(
        || "this computer".to_owned(),
        |distro| format!("WSL {distro}"),
    )
}

/// The provider-wide issue from its places: only places that need attention, each named, so a
/// place that was never signed in does not mark a working provider as broken.
#[must_use]
pub fn places_issue(name: &str, places: &[(String, PlaceState, String)]) -> Option<String> {
    let broken: Vec<String> = places
        .iter()
        .filter(|(_, state, _)| *state == PlaceState::NeedsAttention)
        .map(|(origin, _, reason)| {
            let on = if origin.is_empty() { "on" } else { "in" };
            format!("{name} {on} {}: {reason}", place_name(origin))
        })
        .collect();
    (!broken.is_empty()).then(|| broken.join(". "))
}

#[cfg(test)]
mod place_tests {
    use super::*;

    #[test]
    fn a_place_nobody_uses_is_neutral_and_a_used_one_needs_attention() {
        assert_eq!(place_state(None, false), PlaceState::Ok);
        assert_eq!(place_state(Some("expired"), false), PlaceState::Idle);
        assert_eq!(
            place_state(Some("expired"), true),
            PlaceState::NeedsAttention
        );
    }

    #[test]
    fn the_issue_names_only_broken_places() {
        let ok = ("wsl:Ubuntu".to_owned(), PlaceState::Ok, String::new());
        let idle = (String::new(), PlaceState::Idle, "expired".to_owned());
        assert_eq!(places_issue("Claude", &[ok.clone(), idle.clone()]), None);
        let broken = (
            "wsl:Ubuntu".to_owned(),
            PlaceState::NeedsAttention,
            "signed out".to_owned(),
        );
        assert_eq!(
            places_issue("Claude", &[idle, broken]).as_deref(),
            Some("Claude in WSL Ubuntu: signed out")
        );
        assert_eq!(
            places_issue(
                "Codex",
                &[(String::new(), PlaceState::NeedsAttention, "HTTP 500".into())]
            )
            .as_deref(),
            Some("Codex on this computer: HTTP 500")
        );
    }
}

/// Keeps pools reported within ten minutes of their provider and origin's newest reading.
/// Sources report their pools together; older pools have been renamed or regrouped.
#[must_use]
pub fn current_pools(snapshots: &[QuotaSnapshot]) -> Vec<QuotaSnapshot> {
    snapshots
        .iter()
        .filter(|snapshot| {
            let latest = snapshots
                .iter()
                .filter(|other| {
                    other.provider == snapshot.provider && other.origin == snapshot.origin
                })
                .map(|other| other.observed_at)
                .max();
            latest.is_none_or(|at| at - snapshot.observed_at <= Duration::minutes(10))
        })
        .cloned()
        .collect()
}

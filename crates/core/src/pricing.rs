//! Dated model prices, API-equivalent USD cost calculation, cache savings,
//! and Subscription Plan ROI ("Plan Value") calculation (`SPEC §3.6`, `§4.1`).
//!
//! Prices come from the list at <https://github.com/NoyceDev/prices>. A copy ships in the
//! binary; the daemon downloads newer ones. Every price has a first and last day, so a turn is
//! priced at what the model cost on the day it ran.

use crate::TrustLevel;
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, LazyLock, PoisonError, RwLock};

const BUNDLED: &str = include_str!("prices.json");
/// The list format this build reads.
const FORMAT: u32 = 1;
/// No model costs this much per million tokens; a higher number is a mistake in the list.
const MAX_USD_PER_MTOK: f64 = 2_000.0;

/// USD per million tokens. A missing cache price means the provider charges the input price.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rates {
    /// Uncached input tokens.
    pub input: f64,
    /// Output and reasoning tokens.
    pub output: f64,
    /// Cached input tokens read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_read: Option<f64>,
    /// Tokens written to the usual (5 or 30 minute) cache.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write: Option<f64>,
    /// Tokens written to the longer (1 or 12 hour) cache.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write_1h: Option<f64>,
}

impl Rates {
    fn cache_read(&self) -> f64 {
        self.cache_read.unwrap_or(self.input)
    }

    fn valid(&self) -> bool {
        let within = |usd: f64| (0.0..=MAX_USD_PER_MTOK).contains(&usd);
        self.input > 0.0
            && self.output > 0.0
            && [
                Some(self.input),
                Some(self.output),
                self.cache_read,
                self.cache_write,
                self.cache_write_1h,
            ]
            .into_iter()
            .flatten()
            .all(within)
    }
}

/// Prices for prompts longer than `above` tokens, cached tokens included.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tier {
    /// The prompt length these prices start after.
    pub above: u64,
    /// The prices.
    #[serde(flatten)]
    pub rates: Rates,
}

/// What a model costs from one day to another (UTC, both included).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelPrice {
    /// The provider's name for the model.
    pub model: String,
    /// First day; none means since the model exists.
    pub from: Option<NaiveDate>,
    /// Last day; none means until further notice.
    pub to: Option<NaiveDate>,
    /// The prices.
    #[serde(flatten)]
    pub rates: Rates,
    /// Prices for long prompts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tiers: Vec<Tier>,
}

impl ModelPrice {
    fn covers(&self, day: NaiveDate) -> bool {
        self.from.is_none_or(|from| from <= day) && self.to.is_none_or(|to| day <= to)
    }

    fn rates_for(&self, prompt: u64) -> &Rates {
        self.tiers
            .iter()
            .filter(|tier| prompt > tier.above)
            .max_by_key(|tier| tier.above)
            .map_or(&self.rates, |tier| &tier.rates)
    }
}

#[derive(Deserialize)]
struct ListFile {
    updated: DateTime<Utc>,
    suffixes: Vec<String>,
    aliases: BTreeMap<String, String>,
    prices: Vec<ModelPrice>,
}

/// Why a price list was refused.
#[derive(Debug, thiserror::Error)]
pub enum PriceListError {
    /// Not the JSON this build expects.
    #[error("the price list could not be read: {0}")]
    Json(#[from] serde_json::Error),
    /// A newer format than this build reads.
    #[error("the price list needs a newer Noyce")]
    Format,
    /// No prices, or one that cannot be right.
    #[error("the price list has a price that cannot be right: {0}")]
    Price(String),
}

/// A list of dated model prices.
#[derive(Debug, Clone, PartialEq)]
pub struct PriceList {
    updated: DateTime<Utc>,
    suffixes: Vec<String>,
    aliases: HashMap<String, String>,
    models: HashMap<String, Vec<ModelPrice>>,
}

/// One spelling for the ways agents write a model: `Claude Opus 5.5 (Medium)` and
/// `claude-opus-5-5-medium` are the same.
fn key(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.truncate(out.trim_end_matches('-').len());
    out
}

impl PriceList {
    /// Reads a price list, refusing one with prices that cannot be right.
    ///
    /// # Errors
    /// Returns [`PriceListError`] when the list is malformed, newer than this build or empty.
    pub fn parse(json: &str) -> Result<Self, PriceListError> {
        #[derive(Deserialize)]
        struct Head {
            format: u32,
        }
        if serde_json::from_str::<Head>(json)?.format != FORMAT {
            return Err(PriceListError::Format);
        }
        let file: ListFile = serde_json::from_str(json)?;
        if file.prices.is_empty() {
            return Err(PriceListError::Price("it is empty".to_owned()));
        }
        let mut models: HashMap<String, Vec<ModelPrice>> = HashMap::new();
        for price in file.prices {
            if !price.rates.valid() || !price.tiers.iter().all(|tier| tier.rates.valid()) {
                return Err(PriceListError::Price(price.model));
            }
            models.entry(key(&price.model)).or_default().push(price);
        }
        Ok(Self {
            updated: file.updated,
            suffixes: file.suffixes.iter().map(|word| key(word)).collect(),
            aliases: file
                .aliases
                .iter()
                .map(|(from, to)| (key(from), key(to)))
                .collect(),
            models,
        })
    }

    /// The copy that ships in this build.
    #[must_use]
    pub fn bundled() -> Arc<Self> {
        static LIST: LazyLock<Arc<PriceList>> = LazyLock::new(|| {
            Arc::new(PriceList::parse(BUNDLED).unwrap_or_else(|_| PriceList {
                updated: DateTime::UNIX_EPOCH,
                suffixes: Vec::new(),
                aliases: HashMap::new(),
                models: HashMap::new(),
            }))
        });
        Arc::clone(&LIST)
    }

    /// The text of the copy that ships in this build.
    #[must_use]
    pub const fn bundled_json() -> &'static str {
        BUNDLED
    }

    /// When a price last changed in this list.
    #[must_use]
    pub const fn updated(&self) -> DateTime<Utc> {
        self.updated
    }

    /// Every price, by model name and first day.
    #[must_use]
    pub fn prices(&self) -> Vec<&ModelPrice> {
        let mut all: Vec<_> = self.models.values().flatten().collect();
        all.sort_by(|a, b| (&a.model, a.from).cmp(&(&b.model, b.from)));
        all
    }

    fn rows(&self, model: &str) -> Option<&[ModelPrice]> {
        // `provider/model` as OpenCode writes it, and `model[1m]` as Claude Code does.
        let name = model.rsplit('/').next().unwrap_or(model);
        let name = name.split('[').next().unwrap_or(name);
        let mut name = key(name);
        loop {
            let known = self.aliases.get(&name).unwrap_or(&name);
            if let Some(rows) = self.models.get(known) {
                return Some(rows);
            }
            // Drop a trailing effort level or release date, and nothing else: an unknown model
            // has no price rather than its older relative's.
            let (rest, last) = name.rsplit_once('-')?;
            let date = last.len() == 8 && last.bytes().all(|b| b.is_ascii_digit());
            if !date && !self.suffixes.iter().any(|word| word == last) {
                return None;
            }
            name.truncate(rest.len());
        }
    }

    /// What `model`, as an agent's log names it, cost on `day`.
    #[must_use]
    pub fn price(&self, model: &str, day: NaiveDate) -> Option<&ModelPrice> {
        self.rows(model)?.iter().find(|price| price.covers(day))
    }

    /// The first day on which this list and `older` can disagree about a price: the beginning
    /// of time when a price without a first day changed, none when they agree.
    #[must_use]
    pub fn differs_from(&self, older: &Self) -> Option<NaiveDate> {
        if self.suffixes != older.suffixes || self.aliases != older.aliases {
            return Some(NaiveDate::MIN);
        }
        let start = |price: &ModelPrice| price.from.unwrap_or(NaiveDate::MIN);
        let first_change = |ours: &[ModelPrice], theirs: &[ModelPrice]| {
            // Rows that only gained or lost a last day agree until that day.
            let days = ours
                .iter()
                .chain(theirs)
                .flat_map(|price| [Some(start(price)), price.to.and_then(|to| to.succ_opt())]);
            let on = |rows: &[ModelPrice], day| {
                rows.iter()
                    .find(|price| price.covers(day))
                    .map(|price| (price.rates, price.tiers.clone()))
            };
            days.flatten()
                .filter(|day| on(ours, *day) != on(theirs, *day))
                .min()
        };
        self.models
            .iter()
            .filter_map(|(name, rows)| {
                first_change(rows, older.models.get(name).map_or(&[], Vec::as_slice))
            })
            .chain(
                older
                    .models
                    .iter()
                    .filter(|(name, _)| !self.models.contains_key(*name))
                    .filter_map(|(_, rows)| first_change(&[], rows)),
            )
            .min()
    }

    /// Computes the API-equivalent USD cost and prompt-cache savings for a turn at `at`.
    #[must_use]
    pub fn cost(&self, model: &str, usage: &TokenBreakdown, at: DateTime<Utc>) -> CostEvaluation {
        let mut result = CostEvaluation {
            cost_usd: 0.0,
            cache_savings_usd: 0.0,
            context_window: context_window(model),
            cost_basis: TrustLevel::Estimated,
            pricing_version: self
                .updated
                .to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        };
        let prompt = usage
            .input_tokens
            .saturating_add(usage.cache_read_tokens)
            .saturating_add(usage.cache_write_5m_tokens)
            .saturating_add(usage.cache_write_1h_tokens);
        // A turn that used nothing costs nothing, whatever the model.
        if prompt == 0 && usage.output_tokens == 0 {
            return result;
        }
        let Some(price) = self.price(model, at.date_naive()) else {
            result.cost_basis = TrustLevel::Unknown;
            return result;
        };
        let rates = price.rates_for(prompt);
        let write = rates.cache_write.unwrap_or(rates.input);
        let usd = |tokens: u64, rate: f64| u64_to_f64(tokens) / 1_000_000.0 * rate;
        result.cost_usd = usd(usage.input_tokens, rates.input)
            + usd(usage.output_tokens, rates.output)
            + usd(usage.cache_read_tokens, rates.cache_read())
            + usd(usage.cache_write_5m_tokens, write)
            + usd(
                usage.cache_write_1h_tokens,
                rates.cache_write_1h.unwrap_or(write),
            );
        result.cache_savings_usd = usd(
            usage.cache_read_tokens,
            (rates.input - rates.cache_read()).max(0.0),
        );
        result
    }
}

static CURRENT: LazyLock<RwLock<Arc<PriceList>>> =
    LazyLock::new(|| RwLock::new(PriceList::bundled()));

/// The price list in use: the newest one this process was given, or the bundled copy.
#[must_use]
pub fn current() -> Arc<PriceList> {
    Arc::clone(&CURRENT.read().unwrap_or_else(PoisonError::into_inner))
}

/// Uses `list` for every turn priced from now on in this process.
pub fn use_list(list: Arc<PriceList>) {
    *CURRENT.write().unwrap_or_else(PoisonError::into_inner) = list;
}

/// Prices a turn with the list in use. See [`PriceList::cost`].
#[must_use]
pub fn calculate_cost(model: &str, usage: &TokenBreakdown, at: DateTime<Utc>) -> CostEvaluation {
    current().cost(model, usage, at)
}

/// Raw token counts passed into [`calculate_cost`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenBreakdown {
    /// Uncached input tokens.
    pub input_tokens: u64,
    /// Output tokens.
    pub output_tokens: u64,
    /// Reasoning tokens (billed at output rate when reported separately).
    pub reasoning_tokens: u64,
    /// Cached input tokens read.
    pub cache_read_tokens: u64,
    /// 5-minute cache creation tokens.
    pub cache_write_5m_tokens: u64,
    /// 1-hour cache creation tokens.
    pub cache_write_1h_tokens: u64,
}

impl TokenBreakdown {
    /// The same turn for an agent whose input count includes the cached tokens (Codex), so
    /// that no token is billed twice.
    #[must_use]
    pub const fn without_cached_input(mut self) -> Self {
        self.input_tokens = self
            .input_tokens
            .saturating_sub(self.cache_read_tokens)
            .saturating_sub(self.cache_write_5m_tokens)
            .saturating_sub(self.cache_write_1h_tokens);
        self
    }
}

/// Computed API-equivalent USD cost, cache savings, and trust basis.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CostEvaluation {
    /// API-equivalent cost in USD.
    pub cost_usd: f64,
    /// USD saved by prompt caching vs full input price.
    pub cache_savings_usd: f64,
    /// Known context window for the model, if matched.
    pub context_window: Option<u64>,
    /// Trust basis of the cost calculation.
    pub cost_basis: TrustLevel,
    /// When the price list used last changed.
    pub pricing_version: String,
}

/// Subscription ROI ("Plan Value") summary (`SPEC §3.6`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PlanRoi {
    /// Total API-equivalent USD generated during the billing window.
    pub api_equivalent_usd: f64,
    /// Monthly subscription price in USD.
    pub monthly_plan_usd: f64,
    /// Ratio `api_equivalent_usd / monthly_plan_usd` (e.g. `9.2` for `9.2x`).
    pub multiplier: f64,
    /// Net value above subscription cost (`api_equivalent_usd - monthly_plan_usd`).
    pub net_savings_usd: f64,
}

/// Checks whether `word` appears in `text` bounded by non-alphanumeric, non-period characters
/// or start/end of string, preventing false substring collisions.
fn has_bounded_word(text: &str, word: &str) -> bool {
    let mut start = 0;
    while let Some(idx) = text[start..].find(word) {
        let abs_idx = start + idx;
        let end_idx = abs_idx + word.len();

        let prev_ok = if abs_idx == 0 {
            true
        } else {
            let prev_char = text[..abs_idx].chars().next_back().unwrap_or(' ');
            !prev_char.is_alphanumeric() && prev_char != '.'
        };

        let next_ok = if end_idx == text.len() {
            true
        } else {
            let next_char = text[end_idx..].chars().next().unwrap_or(' ');
            !next_char.is_alphanumeric() && next_char != '.'
        };

        if prev_ok && next_ok {
            return true;
        }
        start = abs_idx + 1;
    }
    false
}

/// The context window agents run a model with, from its name in an agent's log.
#[must_use]
pub fn context_window(model: &str) -> Option<u64> {
    let lower = model.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return None;
    }

    // 1. Anthropic Claude Opus models
    if lower.contains("opus") {
        if lower.contains("5.5") || lower.contains("5-5") {
            return Some(500_000);
        }
        if lower.contains("5.0")
            || lower.contains("5-0")
            || lower.contains("opus-5")
            || lower.contains("opus 5")
        {
            return Some(400_000);
        }
        if lower.contains("4.8") || lower.contains("4-8") {
            return Some(300_000);
        }
        if lower.contains("4.6") || lower.contains("4-6") {
            return Some(200_000);
        }
        if lower.contains("4.0")
            || lower.contains("4-0")
            || lower.contains("opus-4")
            || lower.contains("opus 4")
        {
            return Some(200_000);
        }
        return Some(200_000);
    }

    // 2. Anthropic Claude Sonnet models
    if lower.contains("sonnet") {
        if lower.contains("5.5") || lower.contains("5-5") {
            return Some(500_000);
        }
        if lower.contains("5.0")
            || lower.contains("5-0")
            || lower.contains("sonnet-5")
            || lower.contains("sonnet 5")
        {
            return Some(400_000);
        }
        if lower.contains("4.8") || lower.contains("4-8") {
            return Some(300_000);
        }
        if lower.contains("4.6") || lower.contains("4-6") {
            return Some(250_000);
        }
        if lower.contains("4.0")
            || lower.contains("4-0")
            || lower.contains("sonnet-4")
            || lower.contains("sonnet 4")
        {
            return Some(200_000);
        }
        if lower.contains("3.7") || lower.contains("3-7") {
            return Some(200_000);
        }
        return Some(200_000);
    }

    // 3. Anthropic Claude Haiku models
    if lower.contains("haiku") {
        if lower.contains("4.5") || lower.contains("4-5") {
            return Some(200_000);
        }
        if lower.contains("3.5") || lower.contains("3-5") {
            return Some(200_000);
        }
        return Some(200_000);
    }

    // 4. Google Gemini models (evaluated before OpenAI to avoid generic mini/nano collisions)
    if lower.contains("claude") && lower.contains("fable") {
        return Some(1_000_000);
    }
    if lower.contains("fable") {
        return Some(2_000_000);
    }
    if lower.contains("argon") {
        if lower.contains("high") {
            return Some(2_000_000);
        }
        if lower.contains("low") {
            return Some(2_000_000);
        }
        return Some(2_000_000);
    }
    if lower.contains("flash") {
        if lower.contains("high") {
            return Some(1_000_000);
        }
        if lower.contains("default") || lower.contains("low") {
            return Some(1_000_000);
        }
        if lower.contains("2.0") || lower.contains("2-0") {
            return Some(1_048_576);
        }
        return Some(1_000_000);
    }
    if (lower.contains("gemini") && lower.contains("ultra")) || has_bounded_word(&lower, "ultra") {
        return Some(1_000_000);
    }
    if lower.contains("gemini") {
        return Some(2_000_000);
    }

    // 5. OpenAI Sol / Astra / Luna Frontier models
    if lower.contains("6.1-sol") || lower.contains("6.1 sol") || lower.contains("6-1-sol") {
        return Some(1_000_000);
    }
    if has_bounded_word(&lower, "6-sol") || lower.contains("6 sol") {
        return Some(1_000_000);
    }
    if lower.contains("6-astra")
        || lower.contains("6 astra")
        || (lower.contains("astra") && lower.contains("gpt"))
        || lower == "astra"
    {
        return Some(1_000_000);
    }
    if lower.contains("5.6-luna") || lower.contains("5.6 luna") || lower.contains("5-6-luna") {
        return Some(500_000);
    }
    if has_bounded_word(&lower, "6-luna") || lower.contains("6 luna") {
        return Some(1_000_000);
    }
    if lower.contains("5-sol") || lower.contains("5 sol") || has_bounded_word(&lower, "gpt-5") {
        return Some(500_000);
    }

    // 6. OpenAI Reasoning & Flagship models
    if lower.contains("o3-mini") || has_bounded_word(&lower, "o3-mini") {
        return Some(200_000);
    }
    if has_bounded_word(&lower, "o3") {
        return Some(200_000);
    }
    if lower.contains("o1-mini") || has_bounded_word(&lower, "o1-mini") {
        return Some(128_000);
    }
    if has_bounded_word(&lower, "o1") {
        return Some(200_000);
    }
    if lower.contains("4o-mini")
        || has_bounded_word(&lower, "mini")
        || has_bounded_word(&lower, "nano")
    {
        return Some(128_000);
    }
    if lower.contains("gpt-4o") || has_bounded_word(&lower, "4o") {
        return Some(128_000);
    }
    if lower.contains("gpt-") || lower.contains("codex") || has_bounded_word(&lower, "o4") {
        return Some(258_400);
    }

    None
}

/// Calculates Subscription Plan ROI ("Plan Value") given API-equivalent spend
/// and the user's monthly plan price (`SPEC §3.6`).
#[must_use]
pub fn calculate_plan_roi(api_equivalent_usd: f64, monthly_plan_usd: f64) -> PlanRoi {
    let multiplier = if monthly_plan_usd > 0.0 {
        api_equivalent_usd / monthly_plan_usd
    } else {
        0.0
    };
    PlanRoi {
        api_equivalent_usd,
        monthly_plan_usd,
        multiplier,
        net_savings_usd: api_equivalent_usd - monthly_plan_usd,
    }
}

/// Maps an agent slug to a clean display name.
#[must_use]
pub fn format_agent_display(agent_slug: &str) -> &'static str {
    match agent_slug.to_lowercase().as_str() {
        "antigravity" => "Google Antigravity",
        "codex" => "OpenAI Codex",
        "claude-code" => "Claude Code",
        _ => "Unsupported agent",
    }
}

/// Maps a model name or agent slug to its provider name ("Anthropic", "OpenAI", "Google", "Other").
#[must_use]
pub fn classify_provider(agent_slug: &str, model: &str) -> &'static str {
    let m = model.to_lowercase();
    let a = agent_slug.to_lowercase();
    if a.contains("claude")
        || m.contains("claude")
        || m.contains("opus")
        || m.contains("sonnet")
        || m.contains("haiku")
    {
        "Anthropic"
    } else if a.contains("codex")
        || m.contains("gpt")
        || m.contains("o1")
        || m.contains("o3")
        || m.contains("sol")
    {
        "OpenAI"
    } else if a.contains("antigravity")
        || m.contains("gemini")
        || m.contains("argon")
        || m.contains("flash")
    {
        "Google"
    } else {
        "Other"
    }
}

fn u64_to_f64(val: u64) -> f64 {
    u32::try_from(val).map_or(f64::from(u32::MAX), f64::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(text: &str) -> NaiveDate {
        text.parse().expect("day")
    }

    fn at(text: &str) -> DateTime<Utc> {
        format!("{text}T12:00:00Z").parse().expect("time")
    }

    fn list(prices: &str) -> PriceList {
        PriceList::parse(&format!(
            r#"{{"format":1,"updated":"2026-12-24T00:00:00Z","suffixes":["high"],"aliases":{{}},"prices":[{prices}]}}"#
        ))
        .expect("list")
    }

    /// The names agents wrote in real logs. A model an agent runs must be in the list: without
    /// this a new one would go unpriced, or take an older model's price, without anyone noticing.
    #[test]
    fn every_known_model_has_its_own_price() {
        let bundled = PriceList::bundled();
        for (logged, model) in [
            ("claude-opus-5-6", "claude-opus-5-6"),
            ("claude-opus-5-5", "claude-opus-5-5"),
            ("claude-opus-5-5[1m]", "claude-opus-5-5"),
            ("claude-opus-5-5-medium", "claude-opus-5-5"),
            ("Claude Opus 5.5 (Low)", "claude-opus-5-5"),
            ("Claude Opus 4.6 (Thinking)", "claude-opus-4-6"),
            ("claude-opus-5", "claude-opus-5"),
            ("anthropic/claude-sonnet-5-5", "claude-sonnet-5-5"),
            ("claude-sonnet-4-20250514", "claude-sonnet-4-20250514"),
            ("claude-fable-5-2", "claude-fable-5-2"),
            ("claude-haiku-5-5", "claude-haiku-5-5"),
            ("claude-haiku-4-5-20251001", "claude-haiku-4-5-20251001"),
            ("gpt-6.3-astra", "gpt-6.3-astra"),
            ("gpt-6.2-sol", "gpt-6.2-sol"),
            ("gpt-6.1-terra", "gpt-6.1-terra"),
            ("gpt-6-luna", "gpt-6-luna"),
            ("gpt-5.6-luna", "gpt-5.6-luna"),
            ("gpt-reserve", "gpt-5.6-luna"),
            ("GPT-OSS 120B (Medium)", "gpt-oss-120b"),
            ("Orchestrator (Neon)", "gemini-4-neon"),
            ("Orchestrator (Argon)", "gemini-4-argon"),
            ("Gemini 4 Hydrogen (Orchestrator)", "gemini-4-hydrogen"),
            ("Gemini 4 Hydrogen (XHigh)", "gemini-4-hydrogen"),
            ("Gemini Hydrogen (Low)", "gemini-4-hydrogen"),
            ("Gemini Neon (High)", "gemini-4-neon"),
            ("Gemini Helium (Medium)", "gemini-helium"),
            ("Gemini 4 Carbon (Medium)", "gemini-4-carbon"),
            ("gemini-4-argon-trial", "gemini-4-argon"),
            ("Gemini 3.8 Flash (High)", "gemini-3.8-flash"),
            ("gemini-3.8-flash-n", "gemini-3.8-flash"),
            ("gemini-3.8-flash-tiered", "gemini-3.8-flash"),
            ("gemini-3-flash-a", "gemini-3-flash-preview"),
            ("gemini-3.1-pro-low", "gemini-3.1-pro"),
            ("Gemini 3.1 Pro (High)", "gemini-3.1-pro"),
            ("gemini-pro-default", "gemini-pro-latest"),
            ("Gemini Flash", "gemini-flash-latest"),
        ] {
            let price = bundled.price(logged, day("2026-12-20"));
            assert_eq!(price.map(|p| p.model.as_str()), Some(model), "{logged}");
        }
    }

    #[test]
    fn an_unknown_model_has_no_price_and_never_an_older_ones() {
        for model in [
            "claude-opus-9",
            "claude-opus-5-7",
            "gpt-7-sol",
            "gpt-6-luna-pro",
            "gemini-5-argon",
            "gemini-4",
            "mystery-custom-llm-v9",
            "unknown",
            "",
            "high",
        ] {
            assert_eq!(
                PriceList::bundled().price(model, day("2026-12-20")),
                None,
                "{model}"
            );
        }
        let used = TokenBreakdown {
            input_tokens: 5_000,
            ..TokenBreakdown::default()
        };
        let cost = PriceList::bundled().cost("claude-opus-9", &used, at("2026-12-20"));
        assert_eq!((cost.cost_basis, cost.cost_usd), (TrustLevel::Unknown, 0.0));
    }

    #[test]
    fn a_turn_without_tokens_costs_nothing_whatever_the_model() {
        let cost =
            PriceList::bundled().cost("unknown", &TokenBreakdown::default(), at("2026-12-20"));
        assert_eq!(
            (cost.cost_basis, cost.cost_usd),
            (TrustLevel::Estimated, 0.0)
        );
    }

    #[test]
    fn a_turn_costs_what_the_model_cost_that_day() {
        let million = TokenBreakdown {
            input_tokens: 1_000_000,
            ..TokenBreakdown::default()
        };
        let usd = |when| {
            PriceList::bundled()
                .cost("gemini-4-argon", &million, at(when))
                .cost_usd
        };
        assert!((usd("2026-11-30") - 2.0).abs() < 1e-9);
        assert!((usd("2026-12-01") - 4.0).abs() < 1e-9);
    }

    #[test]
    fn every_kind_of_token_has_its_price() {
        let usage = TokenBreakdown {
            input_tokens: 10_000,
            output_tokens: 1_000,
            reasoning_tokens: 200,
            cache_read_tokens: 100_000,
            cache_write_5m_tokens: 20_000,
            cache_write_1h_tokens: 30_000,
        };
        let cost = PriceList::bundled().cost("claude-opus-5-6", &usage, at("2026-12-23"));
        // Reasoning is part of the output and is not billed twice.
        assert!((cost.cost_usd - (0.04 + 0.02 + 0.02 + 0.1 + 0.24)).abs() < 1e-9);
        assert!((cost.cache_savings_usd - 0.38).abs() < 1e-9);
        assert_eq!(cost.cost_basis, TrustLevel::Estimated);
    }

    #[test]
    fn a_long_prompt_takes_its_own_prices_and_cached_tokens_count_towards_it() {
        let usd = |cache_read_tokens| {
            let usage = TokenBreakdown {
                output_tokens: 1_000_000,
                cache_read_tokens,
                ..TokenBreakdown::default()
            };
            PriceList::bundled()
                .cost("claude-haiku-5-5", &usage, at("2026-12-20"))
                .cost_usd
        };
        assert!((usd(100_000) - 0.501).abs() < 1e-9);
        assert!((usd(100_001) - 2.505).abs() < 1e-6);
    }

    #[test]
    fn a_bad_list_is_refused() {
        let whole = |format: u32, prices: &str| {
            PriceList::parse(&format!(
                r#"{{"format":{format},"updated":"2026-12-24T00:00:00Z","suffixes":[],"aliases":{{}},"prices":[{prices}]}}"#
            ))
        };
        assert!(
            whole(
                1,
                r#"{"model":"a","from":null,"to":null,"input":1,"output":2}"#
            )
            .is_ok()
        );
        assert!(whole(1, "").is_err());
        assert!(
            whole(
                1,
                r#"{"model":"a","from":null,"to":null,"input":0,"output":2}"#
            )
            .is_err()
        );
        assert!(
            whole(
                1,
                r#"{"model":"a","from":null,"to":null,"input":1,"output":99999}"#
            )
            .is_err()
        );
        assert!(matches!(
            PriceList::parse(r#"{"format":2,"anything":true}"#),
            Err(PriceListError::Format)
        ));
        assert!(PriceList::parse("<html>").is_err());
    }

    #[test]
    fn two_lists_differ_from_the_first_day_a_price_does() {
        let before = list(r#"{"model":"a","from":null,"to":null,"input":1,"output":2}"#);
        let cut = list(
            r#"{"model":"a","from":null,"to":"2026-12-09","input":1,"output":2},{"model":"a","from":"2026-12-10","to":null,"input":0.5,"output":1}"#,
        );
        assert_eq!(cut.differs_from(&before), Some(day("2026-12-10")));
        assert_eq!(before.differs_from(&before), None);
        let new = list(
            r#"{"model":"a","from":null,"to":null,"input":1,"output":2},{"model":"b","from":null,"to":null,"input":1,"output":2}"#,
        );
        assert_eq!(new.differs_from(&before), Some(NaiveDate::MIN));
        assert_eq!(before.differs_from(&new), Some(NaiveDate::MIN));
    }

    #[test]
    fn plan_roi_computes_multiplier_and_net_value() {
        let roi = calculate_plan_roi(184.50, 20.0);
        assert!((roi.multiplier - 9.225).abs() < 1e-6);
        assert!((roi.net_savings_usd - 164.50).abs() < 1e-6);

        let zero_plan = calculate_plan_roi(50.0, 0.0);
        assert!((zero_plan.multiplier - 0.0).abs() < f64::EPSILON);
    }

    #[test]
    fn context_windows_do_not_match_parts_of_other_words() {
        assert_eq!(context_window("gpt-6.1-sol"), Some(1_000_000));
        assert_eq!(context_window("Gemini 3.8 Flash (Medium)"), Some(1_000_000));
        assert_eq!(context_window("claude-fable-5-2"), Some(1_000_000));
        for other in [
            "turbo3",
            "echo3",
            "prompt-eval",
            "minimax-01",
            "ultravox-v0.5",
            "deepseek-v3",
        ] {
            assert_eq!(context_window(other), None, "{other}");
        }
    }
}

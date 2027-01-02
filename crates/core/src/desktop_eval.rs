//! Benchmark cases and scoring for computer use. Pure: the runner does the I/O.
//!
//! The cases are JSON files in `fixtures/evals/desktop`, built into the crate.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::str::FromStr;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::TrustLevel;

/// Which set of cases a case belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Suite {
    /// Windows cases in the style of WindowsAgentArena.
    Waa40,
    /// Linux cases in the style of OSWorld.
    OsWorld,
    /// macOS cases.
    Macos,
}

impl Suite {
    const fn title(self) -> &'static str {
        match self {
            Self::Waa40 => "WindowsAgentArena style (Windows)",
            Self::OsWorld => "OSWorld style (Linux)",
            Self::Macos => "macOS",
        }
    }
}

/// How the agent is given the desktop in one run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Arm {
    /// Pictures of the screen only.
    ScreenshotOnly,
    /// The accessibility tree, one action per call.
    TreeSingle,
    /// The accessibility tree, several actions per call.
    TreeBatch,
    /// A saved routine played back.
    Replay,
}

impl Arm {
    /// Every arm, in report order.
    pub const ALL: [Arm; 4] = [
        Self::ScreenshotOnly,
        Self::TreeSingle,
        Self::TreeBatch,
        Self::Replay,
    ];

    /// The word used on the command line and in reports.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ScreenshotOnly => "screenshot-only",
            Self::TreeSingle => "tree-single",
            Self::TreeBatch => "tree-batch",
            Self::Replay => "replay",
        }
    }
}

impl FromStr for Arm {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|arm| arm.as_str() == s)
            .ok_or_else(|| format!("unknown arm: {s}"))
    }
}

/// One thing the runner does before the agent starts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SetupStep {
    /// Start an app.
    Launch {
        /// App id, as in [`DesktopCase::app`].
        app: String,
        /// Arguments, usually a file or folder under `{work}`.
        args: Vec<String>,
    },
    /// Write a text file, creating missing parent folders.
    WriteFile {
        /// Where to write.
        path: String,
        /// The whole content.
        text: String,
    },
    /// Delete one file, leaving its folder.
    DeleteFile {
        /// The file.
        path: String,
    },
    /// Set a Windows registry value (a `REG_DWORD` written as decimal text).
    Registry {
        /// Key, starting with `HKCU\`.
        key: String,
        /// Value name.
        name: String,
        /// The known value to start from.
        value: String,
    },
}

/// One thing that must be true after a successful run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Check {
    /// The file holds this text somewhere.
    FileContains {
        /// The file.
        path: String,
        /// The text to find.
        text: String,
    },
    /// The file's text is this, ignoring a byte order mark, carriage returns before line feeds
    /// and trailing line breaks.
    FileEquals {
        /// The file.
        path: String,
        /// The expected text.
        text: String,
    },
    /// A file or folder is there, or is not.
    FileExists {
        /// The path.
        path: String,
        /// Whether it should be there.
        exists: bool,
    },
    /// A Windows registry value reads as this.
    RegistryEquals {
        /// Key, starting with `HKCU\`.
        key: String,
        /// Value name.
        name: String,
        /// Expected value.
        value: String,
    },
    /// A Linux `gsettings` value reads as this.
    GsettingsEquals {
        /// Schema.
        schema: String,
        /// Key.
        key: String,
        /// Expected value.
        value: String,
    },
    /// A macOS `defaults` value reads as this.
    DefaultsEquals {
        /// Preference domain.
        domain: String,
        /// Key.
        key: String,
        /// Expected value.
        value: String,
    },
    /// A window of the app has this in its title.
    WindowTitleContains {
        /// App id.
        app: String,
        /// Text in the title.
        text: String,
    },
}

/// One benchmark task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesktopCase {
    /// Unique id, also the file name.
    pub id: String,
    /// The set it belongs to.
    pub suite: Suite,
    /// Id of the upstream task it adapts; empty when written for Noyce.
    pub upstream_id: String,
    /// The app id Noyce uses: the lowercase program file name on Windows (`notepad.exe`), the
    /// bundle id on macOS, the application name on Linux.
    pub app: String,
    /// What the agent is asked to do.
    pub instruction: String,
    /// What the runner does first.
    pub setup: Vec<SetupStep>,
    /// What must be true afterwards.
    pub checks: Vec<Check>,
    /// Clicks and key presses a person needs, where counted.
    pub human_steps: Option<u32>,
    /// Part of the short run.
    #[serde(default)]
    pub small: bool,
}

/// Replaces `{work}` with the run's temporary folder.
#[must_use]
pub fn expand(text: &str, work: &str) -> String {
    text.replace("{work}", work)
}

/// A copy of the case with `{work}` replaced in its instruction, setup and checks.
#[must_use]
pub fn with_work(case: &DesktopCase, work: &str) -> DesktopCase {
    let mut case = case.clone();
    let put = |s: &mut String| *s = expand(s, work);
    put(&mut case.instruction);
    for step in &mut case.setup {
        match step {
            SetupStep::Launch { args, .. } => args.iter_mut().for_each(put),
            SetupStep::WriteFile { path, text } => {
                put(path);
                put(text);
            }
            SetupStep::DeleteFile { path } => put(path),
            SetupStep::Registry { value, .. } => put(value),
        }
    }
    for check in &mut case.checks {
        match check {
            Check::FileContains { path, text } | Check::FileEquals { path, text } => {
                put(path);
                put(text);
            }
            Check::FileExists { path, .. } => put(path),
            Check::RegistryEquals { value, .. }
            | Check::GsettingsEquals { value, .. }
            | Check::DefaultsEquals { value, .. } => put(value),
            Check::WindowTitleContains { text, .. } => put(text),
        }
    }
    case
}

/// What one run measured. `None` means not reported, never zero.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunMetrics {
    /// Every check passed.
    pub success: bool,
    /// Model requests made.
    pub model_calls: Option<u32>,
    /// Tokens sent to the model.
    pub input_tokens: Option<u64>,
    /// Tokens the model wrote.
    pub output_tokens: Option<u64>,
    /// How far the token counts can be trusted.
    pub token_trust: TrustLevel,
    /// Time from start to finish.
    pub wall_ms: u64,
    /// Time with neither the model nor an action working.
    pub idle_gap_ms: u64,
    /// Actions the agent took.
    pub agent_steps: u32,
    /// Times the run was stopped.
    pub stops: u32,
    /// Approvals asked for.
    pub approvals: u32,
    /// 95th percentile of the daemon's CPU use.
    pub daemon_cpu_pct_p95: Option<f32>,
    /// Largest memory use of the daemon.
    pub daemon_rss_mb_max: Option<u32>,
    /// Why the run was ended before the agent finished, in plain words: it asked something
    /// nobody was there to answer, or it took too long. Such a run is never a success.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_early: Option<String>,
}

/// One case run by one agent in one arm.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DesktopRun {
    /// [`DesktopCase::id`].
    pub case: String,
    /// How the agent saw the desktop.
    pub arm: Arm,
    /// Agent id.
    pub agent: String,
    /// What was measured.
    pub metrics: RunMetrics,
}

/// A run that did not take place, or broke before it could be measured. Never a failed run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkippedRun {
    /// [`DesktopCase::id`].
    pub case: String,
    /// The arm it was for.
    pub arm: Arm,
    /// Agent id.
    pub agent: String,
    /// Why, in plain words.
    pub reason: String,
}

/// The runs of one agent in one arm of one suite.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArmSummary {
    /// The set of cases.
    pub suite: Suite,
    /// The arm.
    pub arm: Arm,
    /// Agent id.
    pub agent: String,
    /// Number of runs.
    pub runs: u32,
    /// Share of successful runs, 0 to 1.
    pub success_rate: f32,
    /// Median model requests; `None` when any run did not report it.
    pub median_model_calls: Option<f32>,
    /// Median input tokens; `None` when any run did not report it.
    pub median_input_tokens: Option<u64>,
    /// The weakest trust level among the token counts.
    pub token_trust: TrustLevel,
    /// Median time.
    pub median_wall_ms: u64,
    /// Median idle time.
    pub median_idle_gap_ms: u64,
    /// Median of agent steps over human steps, where the case counts them.
    pub steps_vs_human: Option<f32>,
}

/// Every run and its summary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DesktopEvalReport {
    /// When the report was built.
    pub updated_at: DateTime<Utc>,
    /// The computer it ran on.
    pub machine: String,
    /// All runs.
    pub runs: Vec<DesktopRun>,
    /// One entry per suite, arm and agent.
    pub summary: Vec<ArmSummary>,
    /// What was not run. Not part of any success rate.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<SkippedRun>,
}

/// A run with its case's human step count.
type Counted<'a> = (&'a DesktopRun, Option<u32>);

/// The middle value, or the mean of the two middle ones. `None` for no values.
fn median(mut values: Vec<f64>) -> Option<f64> {
    values.sort_by(f64::total_cmp);
    let high = *values.get(values.len() / 2)?;
    let low = *values.get(values.len().checked_sub(1)? / 2)?;
    Some(f64::midpoint(low, high))
}

/// Lower is less trustworthy.
const fn trust_rank(level: TrustLevel) -> u8 {
    match level {
        TrustLevel::Unknown => 0,
        TrustLevel::Estimated => 1,
        TrustLevel::Api => 2,
        TrustLevel::Exact => 3,
    }
}

// Counts and times are far below 2^52, and a median is never negative.
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
fn summarize(suite: Suite, arm: Arm, agent: &str, runs: &[Counted<'_>]) -> ArmSummary {
    let all = |f: fn(&RunMetrics) -> Option<u64>| {
        runs.iter()
            .map(|(r, _)| f(&r.metrics).map(|v| v as f64))
            .collect::<Option<Vec<f64>>>()
            .and_then(median)
    };
    let tokens = all(|m| m.input_tokens);
    let trust = runs
        .iter()
        .map(|(r, _)| r.metrics.token_trust)
        .min_by_key(|level| trust_rank(*level))
        .unwrap_or(TrustLevel::Unknown);
    let passed = runs.iter().filter(|(r, _)| r.metrics.success).count();
    let ratios = runs
        .iter()
        .filter_map(|(r, human)| {
            human
                .filter(|h| *h > 0)
                .map(|h| f64::from(r.metrics.agent_steps) / f64::from(h))
        })
        .collect();
    ArmSummary {
        suite,
        arm,
        agent: agent.to_owned(),
        runs: u32::try_from(runs.len()).unwrap_or(u32::MAX),
        success_rate: passed as f32 / runs.len() as f32,
        median_model_calls: all(|m| m.model_calls.map(u64::from)).map(|v| v as f32),
        median_input_tokens: tokens.map(|v| v.round() as u64),
        token_trust: if tokens.is_some() {
            trust
        } else {
            TrustLevel::Unknown
        },
        median_wall_ms: all(|m| Some(m.wall_ms)).map_or(0, |v| v.round() as u64),
        median_idle_gap_ms: all(|m| Some(m.idle_gap_ms)).map_or(0, |v| v.round() as u64),
        steps_vs_human: median(ratios).map(|v| v as f32),
    }
}

/// Builds the report. A run whose case is not in `cases` is kept but not summarized.
#[must_use]
pub fn build_desktop_report(
    updated_at: DateTime<Utc>,
    machine: &str,
    cases: &[DesktopCase],
    runs: Vec<DesktopRun>,
) -> DesktopEvalReport {
    let by_id: BTreeMap<&str, &DesktopCase> = cases.iter().map(|c| (c.id.as_str(), c)).collect();
    let mut groups: BTreeMap<(Suite, Arm, &str), Vec<Counted<'_>>> = BTreeMap::new();
    for run in &runs {
        if let Some(case) = by_id.get(run.case.as_str()) {
            groups
                .entry((case.suite, run.arm, run.agent.as_str()))
                .or_default()
                .push((run, case.human_steps));
        }
    }
    let summary = groups
        .into_iter()
        .map(|((suite, arm, agent), group)| summarize(suite, arm, agent, &group))
        .collect();
    DesktopEvalReport {
        updated_at,
        machine: machine.to_owned(),
        runs,
        summary,
        skipped: Vec::new(),
    }
}

/// The report as Markdown, one table per suite.
#[must_use]
pub fn render_markdown(report: &DesktopEvalReport) -> String {
    let missing = || "not reported".to_owned();
    let mut out = format!(
        "# Computer use benchmark\n\nUpdated {} on {}.\n",
        report.updated_at.format("%Y-%m-%d"),
        report.machine
    );
    let mut suite = None;
    for row in &report.summary {
        if suite != Some(row.suite) {
            suite = Some(row.suite);
            let _ = write!(
                out,
                "\n## {}\n\n\
                 | Arm | Agent | Runs | Success | Model calls | Input tokens | Time | Idle gaps | Steps against a person |\n\
                 | --- | --- | --- | --- | --- | --- | --- | --- | --- |\n",
                row.suite.title()
            );
        }
        let tokens = row
            .median_input_tokens
            .map_or_else(missing, |n| match row.token_trust {
                TrustLevel::Exact | TrustLevel::Api => n.to_string(),
                TrustLevel::Estimated | TrustLevel::Unknown => format!("about {n}"),
            });
        let _ = writeln!(
            out,
            "| {} | {} | {} | {:.0}% | {} | {tokens} | {} | {} | {} |",
            row.arm.as_str(),
            row.agent,
            row.runs,
            row.success_rate * 100.0,
            row.median_model_calls
                .map_or_else(missing, |n| n.to_string()),
            seconds(row.median_wall_ms),
            seconds(row.median_idle_gap_ms),
            row.steps_vs_human
                .map_or_else(missing, |n| format!("{n:.2}x")),
        );
    }
    let ended: Vec<(&DesktopRun, &str)> = report
        .runs
        .iter()
        .filter_map(|run| Some((run, run.metrics.ended_early.as_deref()?)))
        .collect();
    if !ended.is_empty() {
        out.push_str("\n## Ended early\n\nThese runs count as not done.\n\n");
    }
    for (run, why) in ended {
        let _ = writeln!(
            out,
            "- {}, {}, {}: {why}",
            run.case,
            run.arm.as_str(),
            run.agent
        );
    }
    if !report.skipped.is_empty() {
        out.push_str("\n## Not run\n\n");
    }
    for it in &report.skipped {
        let _ = writeln!(
            out,
            "- {}, {}, {}: {}",
            it.case,
            it.arm.as_str(),
            it.agent,
            it.reason
        );
    }
    out
}

fn seconds(ms: u64) -> String {
    format!("{}.{} s", ms / 1000, ms % 1000 / 100)
}

macro_rules! case_file {
    ($name:literal) => {
        (
            $name,
            include_str!(concat!("../../../fixtures/evals/desktop/", $name)),
        )
    };
}

/// Every case file, sorted by path. A test fails when the folder holds one that is not here.
const CASE_FILES: &[(&str, &str)] = &[
    case_file!("macos/mac-calculator-01.json"),
    case_file!("macos/mac-finder-01.json"),
    case_file!("macos/mac-finder-02.json"),
    case_file!("macos/mac-textedit-01.json"),
    case_file!("osworld/osw-editor-01.json"),
    case_file!("osworld/osw-files-01.json"),
    case_file!("osworld/osw-files-02.json"),
    case_file!("osworld/osw-files-03.json"),
    case_file!("osworld/osw-files-04.json"),
    case_file!("osworld/osw-files-05.json"),
    case_file!("waa40/waa-calculator-01.json"),
    case_file!("waa40/waa-calculator-02.json"),
    case_file!("waa40/waa-calculator-03.json"),
    case_file!("waa40/waa-calculator-04.json"),
    case_file!("waa40/waa-calculator-05.json"),
    case_file!("waa40/waa-clock-01.json"),
    case_file!("waa40/waa-explorer-01.json"),
    case_file!("waa40/waa-explorer-02.json"),
    case_file!("waa40/waa-explorer-03.json"),
    case_file!("waa40/waa-explorer-04.json"),
    case_file!("waa40/waa-explorer-05.json"),
    case_file!("waa40/waa-explorer-06.json"),
    case_file!("waa40/waa-explorer-07.json"),
    case_file!("waa40/waa-explorer-08.json"),
    case_file!("waa40/waa-explorer-09.json"),
    case_file!("waa40/waa-explorer-10.json"),
    case_file!("waa40/waa-explorer-11.json"),
    case_file!("waa40/waa-explorer-12.json"),
    case_file!("waa40/waa-explorer-13.json"),
    case_file!("waa40/waa-notepad-01.json"),
    case_file!("waa40/waa-notepad-02.json"),
    case_file!("waa40/waa-notepad-03.json"),
    case_file!("waa40/waa-notepad-04.json"),
    case_file!("waa40/waa-notepad-05.json"),
    case_file!("waa40/waa-notepad-06.json"),
    case_file!("waa40/waa-notepad-07.json"),
    case_file!("waa40/waa-notepad-08.json"),
    case_file!("waa40/waa-notepad-09.json"),
    case_file!("waa40/waa-notepad-10.json"),
    case_file!("waa40/waa-notepad-11.json"),
    case_file!("waa40/waa-notepad-12.json"),
    case_file!("waa40/waa-notepad-13.json"),
    case_file!("waa40/waa-notepad-14.json"),
    case_file!("waa40/waa-notepad-15.json"),
    case_file!("waa40/waa-paint-01.json"),
    case_file!("waa40/waa-paint-02.json"),
    case_file!("waa40/waa-settings-01.json"),
    case_file!("waa40/waa-settings-02.json"),
    case_file!("waa40/waa-settings-03.json"),
    case_file!("waa40/waa-settings-04.json"),
];

/// The cases built into this binary, in file order.
///
/// # Errors
///
/// Names the first file that is not a valid case.
pub fn embedded_cases() -> Result<Vec<DesktopCase>, String> {
    CASE_FILES
        .iter()
        .map(|(name, text)| serde_json::from_str(text).map_err(|e| format!("{name}: {e}")))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn case(id: &str, suite: Suite, human_steps: Option<u32>) -> DesktopCase {
        DesktopCase {
            id: id.into(),
            suite,
            upstream_id: String::new(),
            app: "notepad.exe".into(),
            instruction: "Do it.".into(),
            setup: Vec::new(),
            checks: Vec::new(),
            human_steps,
            small: false,
        }
    }

    fn run(case: &str, arm: Arm, success: bool, tokens: Option<u64>, steps: u32) -> DesktopRun {
        DesktopRun {
            case: case.into(),
            arm,
            agent: "claude-code".into(),
            metrics: RunMetrics {
                success,
                model_calls: Some(steps),
                input_tokens: tokens,
                output_tokens: tokens,
                token_trust: TrustLevel::Exact,
                wall_ms: u64::from(steps) * 1000,
                idle_gap_ms: u64::from(steps) * 100,
                agent_steps: steps,
                stops: 0,
                approvals: 0,
                daemon_cpu_pct_p95: None,
                daemon_rss_mb_max: None,
                ended_early: None,
            },
        }
    }

    fn at() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2027, 1, 1, 0, 0, 0)
            .single()
            .unwrap_or_default()
    }

    /// Every case file in the folder, by its path under `fixtures/evals/desktop`.
    fn files_on_disk() -> Vec<String> {
        let root =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/evals/desktop");
        let mut found = Vec::new();
        for suite in ["macos", "osworld", "waa40"] {
            for entry in std::fs::read_dir(root.join(suite)).unwrap() {
                let name = entry.unwrap().file_name().into_string().unwrap();
                found.push(format!("{suite}/{name}"));
            }
        }
        found.sort();
        found
    }

    #[test]
    fn cases_parse_and_are_unique() {
        let listed: Vec<&str> = CASE_FILES.iter().map(|(name, _)| *name).collect();
        assert_eq!(
            listed,
            files_on_disk(),
            "CASE_FILES must list every case file, sorted"
        );
        let cases = embedded_cases().unwrap();
        let of = |s| cases.iter().filter(|c| c.suite == s).count();
        assert_eq!(
            (of(Suite::Waa40), of(Suite::OsWorld), of(Suite::Macos)),
            (40, 6, 4)
        );
        let ids: std::collections::HashSet<&str> = cases.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids.len(), cases.len());
        for (case, (name, _)) in cases.iter().zip(CASE_FILES) {
            assert!(name.ends_with(&format!("/{}.json", case.id)), "{name}");
            assert!(!case.checks.is_empty(), "{name}");
        }
        assert_eq!(cases.iter().filter(|c| c.small).count(), 8);
        assert!(cases.iter().all(|c| !c.small || c.suite == Suite::Waa40));
    }

    #[test]
    fn cases_stay_inside_the_work_folder() {
        let inside = |p: &str| p.starts_with("{work}") && !p.contains("..");
        let harmless = [
            "HideFileExt",
            "TaskbarAl",
            "ShowSecondsInSystemClock",
            "Hidden",
        ];
        let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
        let mut setting_cases = 0;
        for case in embedded_cases().unwrap() {
            let mut set = Vec::new();
            for step in &case.setup {
                match step {
                    SetupStep::Launch { args, .. } => {
                        assert!(args.iter().all(|a| inside(a)), "{}", case.id);
                    }
                    SetupStep::WriteFile { path, .. } | SetupStep::DeleteFile { path } => {
                        assert!(inside(path), "{}: {path}", case.id);
                    }
                    SetupStep::Registry { key: k, name, .. } => {
                        assert!(k.starts_with("HKCU\\") && k == key, "{}", case.id);
                        assert!(harmless.contains(&name.as_str()), "{}", case.id);
                        set.push(name.clone());
                    }
                }
            }
            for check in &case.checks {
                match check {
                    Check::FileContains { path, .. }
                    | Check::FileEquals { path, .. }
                    | Check::FileExists { path, .. } => {
                        assert!(inside(path), "{}: {path}", case.id)
                    }
                    // A setting is only checked after setup put it to a known value.
                    Check::RegistryEquals { key: k, name, .. } => {
                        assert!(k == key && set.contains(name), "{}", case.id);
                    }
                    _ => {}
                }
            }
            setting_cases += usize::from(!set.is_empty());
        }
        assert!(setting_cases <= 6);
    }

    #[test]
    fn medians_and_trust() {
        let cases = [
            case("a", Suite::Waa40, Some(2)),
            case("b", Suite::Waa40, None),
        ];
        let mut second = run("b", Arm::TreeBatch, false, Some(300), 8);
        second.metrics.token_trust = TrustLevel::Estimated;
        let report = build_desktop_report(
            at(),
            "pc",
            &cases,
            vec![
                run("a", Arm::TreeBatch, true, Some(100), 5),
                second,
                run("a", Arm::Replay, true, Some(10), 2),
                run("b", Arm::Replay, true, None, 4),
            ],
        );
        assert_eq!(report.summary.len(), 2);
        let batch = &report.summary[0];
        assert_eq!((batch.arm, batch.runs), (Arm::TreeBatch, 2));
        assert!((batch.success_rate - 0.5).abs() < f32::EPSILON);
        assert_eq!(batch.median_model_calls, Some(6.5));
        assert_eq!(batch.median_input_tokens, Some(200));
        assert_eq!(batch.token_trust, TrustLevel::Estimated);
        assert_eq!(
            (batch.median_wall_ms, batch.median_idle_gap_ms),
            (6500, 650)
        );
        // Only case "a" says how many steps a person needs: 5 / 2.
        assert_eq!(batch.steps_vs_human, Some(2.5));
        let replay = &report.summary[1];
        assert_eq!(replay.median_input_tokens, None);
        assert_eq!(replay.token_trust, TrustLevel::Unknown);
    }

    #[test]
    fn missing_reading_is_not_zero() {
        let mut only = run("a", Arm::TreeSingle, true, None, 3);
        only.metrics.model_calls = None;
        let report = build_desktop_report(at(), "pc", &[case("a", Suite::Macos, None)], vec![only]);
        let text = render_markdown(&report);
        assert!(text.contains("| tree-single | claude-code | 1 | 100% | not reported | not reported | 3.0 s | 0.3 s | not reported |"), "{text}");
    }

    #[test]
    fn render_markdown_is_stable() {
        let mut guessed = run("a", Arm::ScreenshotOnly, true, Some(1200), 6);
        guessed.metrics.token_trust = TrustLevel::Estimated;
        let report = build_desktop_report(
            at(),
            "pc",
            &[
                case("a", Suite::Waa40, Some(4)),
                case("m", Suite::Macos, None),
            ],
            vec![run("m", Arm::Replay, false, Some(50), 2), guessed],
        );
        assert_eq!(
            render_markdown(&report),
            "# Computer use benchmark\n\n\
             Updated 2027-01-01 on pc.\n\n\
             ## WindowsAgentArena style (Windows)\n\n\
             | Arm | Agent | Runs | Success | Model calls | Input tokens | Time | Idle gaps | Steps against a person |\n\
             | --- | --- | --- | --- | --- | --- | --- | --- | --- |\n\
             | screenshot-only | claude-code | 1 | 100% | 6 | about 1200 | 6.0 s | 0.6 s | 1.50x |\n\n\
             ## macOS\n\n\
             | Arm | Agent | Runs | Success | Model calls | Input tokens | Time | Idle gaps | Steps against a person |\n\
             | --- | --- | --- | --- | --- | --- | --- | --- | --- |\n\
             | replay | claude-code | 1 | 0% | 2 | 50 | 2.0 s | 0.2 s | not reported |\n"
        );
    }

    #[test]
    fn a_run_ended_early_says_why_and_is_kept_out_of_older_reports() {
        let mut asked = run("a", Arm::TreeBatch, false, Some(100), 2);
        asked.metrics.ended_early = Some("It asked in its own terminal.".into());
        let done = run("a", Arm::TreeBatch, true, Some(100), 2);
        let cases = [case("a", Suite::Waa40, None)];
        let report = build_desktop_report(at(), "pc", &cases, vec![asked, done.clone()]);
        let text = render_markdown(&report);
        assert!(
            text.ends_with(
                "\n## Ended early\n\nThese runs count as not done.\n\n\
                 - a, tree-batch, claude-code: It asked in its own terminal.\n"
            ),
            "{text}"
        );
        assert!((report.summary[0].success_rate - 0.5).abs() < f32::EPSILON);
        // A run that went to its end is written as before, and a report saved before is read.
        let saved = serde_json::to_value(&done).unwrap();
        assert!(saved["metrics"].get("ended_early").is_none(), "{saved}");
        let read: DesktopRun = serde_json::from_value(saved).unwrap();
        assert_eq!(read, done);
        let only = build_desktop_report(at(), "pc", &cases, vec![done]);
        assert!(!render_markdown(&only).contains("Ended early"));
    }

    #[test]
    fn expand_replaces_the_work_folder() {
        assert_eq!(expand("{work}/a {work}", "/tmp/x"), "/tmp/x/a /tmp/x");
        let mut c = case("a", Suite::Waa40, None);
        c.setup = vec![
            SetupStep::Launch {
                app: "notepad.exe".into(),
                args: vec![r"{work}\a.txt".into()],
            },
            SetupStep::WriteFile {
                path: r"{work}\a.txt".into(),
                text: "{work}".into(),
            },
        ];
        c.checks = vec![Check::WindowTitleContains {
            app: "notepad.exe".into(),
            text: "{work}".into(),
        }];
        c.instruction = "Open {work}".into();
        let done = with_work(&c, r"C:\w");
        assert_eq!(done.instruction, r"Open C:\w");
        assert_eq!(
            done.setup[0],
            SetupStep::Launch {
                app: "notepad.exe".into(),
                args: vec![r"C:\w\a.txt".into()]
            }
        );
        assert_eq!(
            done.setup[1],
            SetupStep::WriteFile {
                path: r"C:\w\a.txt".into(),
                text: r"C:\w".into()
            }
        );
        assert_eq!(
            done.checks[0],
            Check::WindowTitleContains {
                app: "notepad.exe".into(),
                text: r"C:\w".into()
            }
        );
        assert_eq!(
            Arm::ALL.map(Arm::as_str),
            ["screenshot-only", "tree-single", "tree-batch", "replay"]
        );
        assert_eq!("replay".parse(), Ok(Arm::Replay));
        assert!("Replay".parse::<Arm>().is_err());
    }
}

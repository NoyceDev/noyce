//! `noyce evals`: run the handoff quality evals (ADR 0055) or the desktop benchmark and print a
//! report.

use anyhow::{Context, Result};
use clap::Subcommand;
use noyce_core::desktop_eval::{Arm, DesktopCase, Suite};
use noyce_core::handoff_eval::{Comparison, EvalReport};
use noyce_daemon::desktop_eval;
use std::path::PathBuf;

/// Evaluation suites.
#[derive(Subcommand, Debug)]
pub(crate) enum EvalsCommands {
    /// Score how much of a conversation survives a handoff to another agent. Report only.
    Handoff {
        /// Print the report as JSON.
        #[arg(long)]
        json: bool,
        /// Run the `*.json` cases in this folder instead of the built-in set (not stored).
        #[arg(long)]
        dir: Option<PathBuf>,
        /// Do not store the built-in report for the console.
        #[arg(long)]
        no_save: bool,
        /// Compare the trimmed transcript with the ledger brief on the built-in cases.
        #[arg(long, conflicts_with_all = ["dir", "no_save"])]
        compare: bool,
        /// With --compare: fail when the brief carries less on any case.
        #[arg(long, requires = "compare")]
        gate: bool,
    },
    /// Let agents do small tasks in desktop apps and measure how well that goes. Report only.
    Desktop(DesktopArgs),
}

/// What `noyce evals desktop` runs.
#[derive(clap::Args, Debug)]
pub(crate) struct DesktopArgs {
    /// The set of cases: waa40 (Windows), osworld (Linux) or macos.
    #[arg(long, default_value = "waa40", value_parser = suite)]
    suite: Suite,
    /// Only the cases of the short run.
    #[arg(long)]
    small: bool,
    /// Only this case. Can be given more than once.
    #[arg(long = "case", value_name = "ID")]
    cases: Vec<String>,
    /// The agent to run. Can be given more than once.
    #[arg(long = "agent", required = true, value_parser = ["claude-code", "codex", "antigravity"])]
    agents: Vec<String>,
    /// How the agent is given the desktop: screenshot-only, tree-single, tree-batch or replay.
    /// Can be given more than once; every one when left out.
    #[arg(long = "arm", value_parser = str::parse::<Arm>)]
    arms: Vec<Arm>,
    /// How often each case is run.
    #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u32).range(1..))]
    runs: u32,
    /// The model an agent runs, as `agent=model`, instead of the agent's own default. Can be
    /// given more than once.
    #[arg(long = "model", value_name = "AGENT=MODEL", value_parser = agent_model)]
    models: Vec<(String, String)>,
    /// Print the report as JSON.
    #[arg(long)]
    json: bool,
    /// Use the `*.json` cases in this folder instead of the built-in ones.
    #[arg(long)]
    dir: Option<PathBuf>,
    /// Where to store the report, instead of the `evals` folder of Noyce.
    #[arg(long)]
    out: Option<PathBuf>,
}

fn agent_model(word: &str) -> Result<(String, String), String> {
    match word.split_once('=') {
        Some((agent, model)) if !agent.is_empty() && !model.is_empty() => {
            Ok((agent.to_owned(), model.to_owned()))
        }
        _ => Err("write it as agent=model, such as codex=gpt-6-luna".to_owned()),
    }
}

/// The word for a suite on the command line.
const SUITES: [(&str, Suite, &str); 3] = [
    ("waa40", Suite::Waa40, "Windows"),
    ("osworld", Suite::OsWorld, "Linux"),
    ("macos", Suite::Macos, "macOS"),
];

fn suite(word: &str) -> Result<Suite, String> {
    SUITES
        .iter()
        .find(|(name, ..)| *name == word)
        .map(|(_, suite, _)| *suite)
        .ok_or_else(|| "use waa40, osworld or macos".to_owned())
}

/// The cases asked for. An id that is not among them is an error, not a shorter run.
fn chosen(args: &DesktopArgs, all: Vec<DesktopCase>) -> Result<Vec<DesktopCase>> {
    let of_suite: Vec<DesktopCase> = all.into_iter().filter(|c| c.suite == args.suite).collect();
    for id in &args.cases {
        anyhow::ensure!(
            of_suite.iter().any(|case| case.id == *id),
            "There is no case {id} in this suite."
        );
    }
    let cases: Vec<DesktopCase> = of_suite
        .into_iter()
        .filter(|case| !args.small || case.small)
        .filter(|case| args.cases.is_empty() || args.cases.contains(&case.id))
        .collect();
    anyhow::ensure!(!cases.is_empty(), "No case fits what you asked for.");
    Ok(cases)
}

async fn run_desktop(args: DesktopArgs) -> Result<()> {
    let (word, _, system) = SUITES
        .into_iter()
        .find(|(_, suite, _)| *suite == args.suite)
        .context("unknown suite")?;
    anyhow::ensure!(
        desktop_eval::suite_here() == Some(args.suite),
        "The {word} suite runs on {system} only."
    );
    let all = match &args.dir {
        Some(dir) => desktop_eval::cases_in(dir)
            .with_context(|| format!("could not read the cases in {}", dir.display()))?,
        None => noyce_core::desktop_eval::embedded_cases().map_err(anyhow::Error::msg)?,
    };
    let cases = chosen(&args, all)?;
    let arms = if args.arms.is_empty() {
        Arm::ALL.to_vec()
    } else {
        args.arms.clone()
    };
    eprintln!(
        "The agent will use your mouse and keyboard. Esc stops what it is doing; Ctrl+C here ends the benchmark."
    );
    let plan = desktop_eval::Plan {
        cases: &cases,
        agents: &args.agents,
        arms: &arms,
        runs: args.runs,
    };
    let launcher = desktop_eval::NoyceLauncher::with_models(args.models.clone());
    let report = desktop_eval::run_suite(plan, &launcher, |line| eprintln!("{line}")).await?;
    // Printed first, so that a report that cannot be stored is not lost.
    if args.json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        print!("{}", noyce_core::desktop_eval::render_markdown(&report));
    }
    let path = args.out.unwrap_or_else(|| {
        let at = chrono::Local::now().format("%Y-%m-%d-%H%M%S");
        noyce_platform::noyce_home()
            .join("evals")
            .join(format!("desktop-{word}-{at}.json"))
    });
    desktop_eval::save_report(&path, &report)
        .with_context(|| format!("could not store the report at {}", path.display()))?;
    eprintln!("Stored in {}", path.display());
    Ok(())
}

/// Runs an evals subcommand. A low score never fails the command: this is a report.
pub(crate) async fn run(action: EvalsCommands) -> Result<()> {
    match action {
        EvalsCommands::Desktop(args) => run_desktop(args).await,
        EvalsCommands::Handoff {
            json,
            compare: true,
            gate,
            ..
        } => {
            let cases = noyce_daemon::handoff_eval::compare_embedded()?;
            if json {
                println!("{}", serde_json::to_string_pretty(&cases)?);
            } else {
                print!("{}", render_comparison(&cases));
            }
            anyhow::ensure!(
                !gate || cases.iter().all(Comparison::passes),
                "the ledger brief carries less than the transcript on at least one case"
            );
            Ok(())
        }
        EvalsCommands::Handoff {
            json, dir, no_save, ..
        } => {
            let report = match &dir {
                Some(dir) => noyce_daemon::handoff_eval::run_dir(dir)
                    .with_context(|| format!("could not run evals in {}", dir.display()))?,
                None => noyce_daemon::handoff_eval::run_embedded()?,
            };
            if dir.is_none() && !no_save {
                let path = noyce_daemon::handoff_eval::report_path();
                noyce_daemon::handoff_eval::save_report(&path, &report)
                    .with_context(|| format!("could not store the report at {}", path.display()))?;
            }
            if json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                print!("{}", render(&report));
            }
            Ok(())
        }
    }
}

fn render_comparison(cases: &[Comparison]) -> String {
    let mut out = String::from(
        "=== TRANSCRIPT VS LEDGER BRIEF (estimated, synthetic cases) ===\n  case                        transcript            brief\n",
    );
    for case in cases {
        out.push_str(&format!(
            "  [{}] {:<24} {:>5.1}% {:>6} chars  {:>5.1}% {:>6} chars\n",
            if case.passes() { "PASS" } else { "FAIL" },
            case.id,
            case.transcript_pct,
            case.transcript_chars,
            case.brief_pct,
            case.brief_chars
        ));
        for (label, items) in [
            ("missing", &case.missing),
            ("request not listed", &case.lost_requests),
            ("taken back but listed", &case.listed_withdrawn),
        ] {
            if !items.is_empty() {
                out.push_str(&format!("         {label}: {}\n", items.join("; ")));
            }
        }
    }
    let mut sum = |title: &str, wanted: bool| {
        let set: Vec<&Comparison> = cases.iter().filter(|c| c.for_brief == wanted).collect();
        let count = f64::from(u32::try_from(set.len().max(1)).unwrap_or(1));
        let mean = |pct: fn(&Comparison) -> f64| set.iter().map(|c| pct(c)).sum::<f64>() / count;
        out.push_str(&format!(
            "{title}: transcript {:.1}%, brief {:.1}% [EST]\n",
            mean(|c| c.transcript_pct),
            mean(|c| c.brief_pct)
        ));
    };
    sum("\nExisting cases", false);
    sum("Long and multi-topic cases", true);
    out
}

fn render(report: &EvalReport) -> String {
    let mut out = String::from("=== HANDOFF QUALITY EVALS (estimated, synthetic cases) ===\n");
    for case in &report.cases {
        let badge = if case.outcome == "passed" {
            "PASS"
        } else {
            "FAIL"
        };
        out.push_str(&format!(
            "  [{badge}] {:>5.1}%  {:<18} {} -> {}  (packet {:.1}%)\n         {}\n",
            case.score_pct,
            case.id,
            case.source_agent,
            case.target_agent,
            case.packet_score_pct,
            case.summary
        ));
        for (label, coverage) in [
            ("goals", &case.details.goals),
            ("files", &case.details.files),
            ("open tasks", &case.details.open_tasks),
        ] {
            if !coverage.missing.is_empty() {
                out.push_str(&format!(
                    "         missing {label}: {}\n",
                    coverage.missing.join("; ")
                ));
            }
        }
        if !case.details.leaked.is_empty() {
            out.push_str("         a secret reached the handoff\n");
        }
    }
    out.push_str("\nBy receiving provider:\n");
    for provider in &report.by_provider {
        out.push_str(&format!(
            "  {:<12} {}/{} passed ({:.1}%), mean score {:.1}%\n",
            provider.target_agent,
            provider.passed_cases,
            provider.cases,
            provider.pass_rate_pct,
            provider.mean_score_pct
        ));
    }
    out.push_str(&format!(
        "\nTotal: {}/{} passed ({:.1}%), mean score {:.1}% [EST]\n",
        report.summary.passed_cases,
        report.summary.total_cases,
        report.summary.pass_rate_pct,
        report.summary.mean_score_pct
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser as _;

    #[derive(clap::Parser)]
    struct Line {
        #[command(subcommand)]
        action: EvalsCommands,
    }

    fn desktop(words: &str) -> Result<DesktopArgs, String> {
        let words = ["evals", "desktop"]
            .into_iter()
            .chain(words.split_whitespace());
        match Line::try_parse_from(words)
            .map_err(|e| e.to_string())?
            .action
        {
            EvalsCommands::Desktop(args) => Ok(args),
            EvalsCommands::Handoff { .. } => Err("handoff".to_owned()),
        }
    }

    #[test]
    fn desktop_arguments() {
        let args = desktop("--agent codex").expect("defaults");
        assert_eq!((args.suite, args.runs), (Suite::Waa40, 1));
        assert!(args.arms.is_empty() && !args.small && !args.json);
        let args = desktop(
            "--suite osworld --agent codex --agent claude-code --arm replay --arm tree-batch --runs 3 --case a --case b --json",
        )
        .expect("all");
        assert_eq!(args.suite, Suite::OsWorld);
        assert_eq!(args.agents, ["codex", "claude-code"]);
        assert_eq!(args.arms, [Arm::Replay, Arm::TreeBatch]);
        assert_eq!((args.runs, args.cases.len()), (3, 2));
        for wrong in [
            "",
            "--agent ../x",
            "--agent codex --arm fast",
            "--agent codex --suite windows",
            "--agent codex --runs 0",
        ] {
            assert!(desktop(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn only_cases_that_exist_are_chosen() {
        let all = || noyce_core::desktop_eval::embedded_cases().expect("cases");
        let small = chosen(&desktop("--agent codex --small").expect("args"), all());
        let small = small.expect("small");
        assert_eq!(small.len(), 8);
        let one = format!("--agent codex --case {}", small[0].id);
        let one = chosen(&desktop(&one).expect("args"), all()).expect("one");
        assert_eq!(one.len(), 1);
        let none = chosen(&desktop("--agent codex --case nope").expect("args"), all());
        assert!(none.expect_err("unknown").to_string().contains("nope"));
    }

    #[tokio::test]
    async fn a_suite_of_another_system_is_refused() {
        let other = if cfg!(windows) { "osworld" } else { "waa40" };
        let args = desktop(&format!("--agent codex --suite {other}")).expect("args");
        let refused = run_desktop(args).await.expect_err("refused").to_string();
        assert!(refused.contains("only."), "{refused}");
    }

    #[test]
    fn report_lists_each_case_provider_and_total() {
        let report = noyce_daemon::handoff_eval::run_embedded().expect("run");
        let text = super::render(&report);
        assert!(text.contains("[PASS]") && !text.contains("[FAIL]"));
        assert!(text.contains("By receiving provider") && text.contains("[EST]"));
        assert!(text.contains("long-session") && text.contains("Total: 10/10 passed"));
    }
}

//! `noyce evals handoff`: run the handoff quality evals and print a report (ADR 0055).

use anyhow::{Context, Result};
use clap::Subcommand;
use noyce_core::handoff_eval::{Comparison, EvalReport};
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
}

/// Runs an evals subcommand. A low score never fails the command: this is a report.
pub(crate) fn run(action: EvalsCommands) -> Result<()> {
    match action {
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
    #[test]
    fn report_lists_each_case_provider_and_total() {
        let report = noyce_daemon::handoff_eval::run_embedded().expect("run");
        let text = super::render(&report);
        assert!(text.contains("[PASS]") && !text.contains("[FAIL]"));
        assert!(text.contains("By receiving provider") && text.contains("[EST]"));
        assert!(text.contains("long-session") && text.contains("Total: 10/10 passed"));
    }
}

//! What Jake writes on a pull request and on the ticket. Put together from what is known,
//! without a model.

use super::prompt::{Ticket, shorten};
use super::{EventSource, StepKind};
use crate::ledger::{TestState, plain_tags};
use crate::redact::redact_chat_content;
use std::fmt::Write;

/// Longest report quoted, in UTF-16 units.
const MAX_REPORT: usize = 8_000;
/// Longest title, in UTF-16 units. GitHub takes 256.
const MAX_TITLE: usize = 200;

/// What is known about a finished task.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DraftFacts {
    /// The agents' own report, from the last step that has one.
    pub report: String,
    /// Checks that were run, latest first, and how each ended.
    pub checks: Vec<(String, TestState)>,
    /// Steps in order, each with the name of its agent.
    pub steps: Vec<(StepKind, String)>,
    /// The commit that was reviewed.
    pub reviewed: Option<String>,
}

/// The pull request's title.
#[must_use]
pub fn pr_title(source: EventSource, ticket: &Ticket) -> String {
    let title = line(&ticket.title);
    let mut title = if matches!(source, EventSource::Ci | EventSource::Local) {
        title
    } else {
        format!("{}: {title}", line(&ticket.key))
    };
    shorten(&mut title, MAX_TITLE);
    title
}

/// The pull request's text.
#[must_use]
pub fn pr_body(source: EventSource, ticket: &Ticket, facts: &DraftFacts) -> String {
    let mut out = report(facts);
    let key = line(&ticket.key);
    match (source, ticket.url.as_deref().map(line)) {
        (EventSource::Github | EventSource::Gitlab, _) => {
            let _ = writeln!(out, "Closes {key}\n");
        }
        (EventSource::Ci, Some(url)) => {
            let _ = writeln!(out, "Fixes the failed checks: {url}\n");
        }
        (_, Some(url)) => {
            let _ = writeln!(out, "Ticket: [{key}]({url})\n");
        }
        (_, None) => {}
    }
    if !facts.checks.is_empty() {
        out.push_str("Checks run:\n");
        for (command, passed) in facts.checks.iter().take(10) {
            let how = match passed {
                TestState::Passing => "passed",
                TestState::Failing => "failed",
                TestState::Unknown => "result not known",
            };
            let _ = writeln!(out, "- `{}`: {how}", line(command).replace('`', "'"));
        }
        out.push('\n');
    }
    out.push_str(&who(facts));
    out
}

/// The comment on the ticket.
#[must_use]
pub fn issue_update(facts: &DraftFacts, pr_url: Option<&str>) -> String {
    match pr_url {
        Some(url) => format!(
            "A pull request is ready for review: {url}\n\n{}",
            who(facts)
        ),
        None => format!("{}{}", report(facts), who(facts)),
    }
}

/// The comment on a pull request he reviewed. `None` when his agent wrote nothing.
#[must_use]
pub fn review_comment(facts: &DraftFacts) -> Option<String> {
    let said = report(facts);
    (!said.is_empty()).then(|| said + &who(facts))
}

fn report(facts: &DraftFacts) -> String {
    let mut text = clean(facts.report.trim());
    if text.is_empty() {
        return text;
    }
    if shorten(&mut text, MAX_REPORT) {
        text.push_str("\n[Shortened.]");
    }
    text + "\n\n"
}

/// Which agents did the work, and whether the one that checked is another one.
fn who(facts: &DraftFacts) -> String {
    let by = |kind| {
        let mut steps = facts.steps.iter().rev();
        steps
            .find(|step| step.0 == kind)
            .map(|step| step.1.as_str())
    };
    let work = match (by(StepKind::Implement), by(StepKind::Verify)) {
        (Some(made), Some(checked)) if made == checked => {
            format!("Made and checked by {made}; no other agent was free to check it.")
        }
        (Some(made), Some(checked)) => format!("Made by {made}, checked by {checked}."),
        (Some(made), None) => format!("Made by {made}, not checked by another agent."),
        _ => match (by(StepKind::Investigate), by(StepKind::Review)) {
            (Some(by), _) => format!("Looked into by {by}."),
            (_, Some(by)) => {
                let commit = facts.reviewed.as_deref().and_then(|it| it.get(..7));
                let at = commit.map_or_else(String::new, |it| format!(" at {it}"));
                format!("Reviewed by {by}{at}.")
            }
            _ => String::new(),
        },
    };
    format!("{work} Prepared by Jake in Noyce.")
        .trim_start()
        .to_owned()
}

/// Text without secrets or tags. A page would leave out `<REDACTED>` as a tag it does not know.
fn clean(text: &str) -> String {
    plain_tags(&redact_chat_content(text).replace("<REDACTED>", "[hidden]"))
}

/// Untrusted text on one line.
fn line(text: &str) -> String {
    clean(text).split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ticket() -> Ticket {
        Ticket {
            key: "NOY-42".into(),
            title: "Fix export\ncrash".into(),
            body: "It crashes on empty rows.".into(),
            url: Some("https://linear.app/acme/issue/NOY-42".into()),
            said: String::new(),
            refined: String::new(),
        }
    }

    fn facts() -> DraftFacts {
        DraftFacts {
            report:
                "Empty rows give an empty file.\nToken ghp_abcdefghijklmnopqrstuvwxyz0123456789"
                    .into(),
            checks: vec![
                ("cargo test".into(), TestState::Passing),
                ("cargo clippy".into(), TestState::Unknown),
            ],
            steps: vec![
                (StepKind::Implement, "Claude Code".into()),
                (StepKind::Verify, "Codex".into()),
            ],
            reviewed: None,
        }
    }

    #[test]
    fn a_draft_says_what_was_done_and_by_whom() {
        let body = pr_body(EventSource::Linear, &ticket(), &facts());
        let who = "Made by Claude Code, checked by Codex. Prepared by Jake in Noyce.";
        assert_eq!(
            body,
            format!(
                "Empty rows give an empty file.\nToken [hidden]\n\n\
                 Ticket: [NOY-42](https://linear.app/acme/issue/NOY-42)\n\n\
                 Checks run:\n- `cargo test`: passed\n- `cargo clippy`: result not known\n\n{who}"
            )
        );
        assert_eq!(
            pr_title(EventSource::Linear, &ticket()),
            "NOY-42: Fix export crash"
        );
        let url = "https://github.com/acme/shop/pull/7";
        assert_eq!(
            issue_update(&facts(), Some(url)),
            format!(
                "A pull request is ready for review: {url}

{who}"
            )
        );
    }

    #[test]
    fn a_review_says_who_read_what_and_hides_secrets() {
        let facts = DraftFacts {
            steps: vec![(StepKind::Review, "Codex".into())],
            reviewed: Some("0123456789abcdef".into()),
            ..facts()
        };
        assert_eq!(
            review_comment(&facts).as_deref(),
            Some(
                "Empty rows give an empty file.\nToken [hidden]\n\n\
                 Reviewed by Codex at 0123456. Prepared by Jake in Noyce."
            )
        );
        assert_eq!(review_comment(&DraftFacts::default()), None);
    }

    #[test]
    fn a_github_issue_is_closed_by_its_pull_request_and_a_broken_branch_is_not_a_ticket() {
        let mut ticket = ticket();
        ticket.key = "acme/shop#7".into();
        let body = pr_body(EventSource::Github, &ticket, &facts());
        assert!(body.contains("Closes acme/shop#7\n"), "{body}");
        let body = pr_body(EventSource::Ci, &ticket, &facts());
        assert!(!body.contains("Closes"), "{body}");
        assert_eq!(pr_title(EventSource::Ci, &ticket), "Fix export crash");
    }

    #[test]
    fn nobody_is_told_that_another_agent_checked_when_none_did() {
        let mut facts = facts();
        facts.steps[1].1 = "Claude Code".into();
        assert!(issue_update(&facts, None).contains("no other agent was free"));
        facts.steps.truncate(1);
        assert!(issue_update(&facts, None).contains("not checked by another agent"));
    }
}

//! The message Jake starts the person's day with. Written from what he knows, without a model.

use super::BriefKind;
use std::fmt::Write as _;

/// What he says good morning with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Morning {
    /// Finished work that waits for their yes.
    pub finished: Vec<String>,
    /// Tickets he offered to take.
    pub offered: Vec<String>,
    /// News since yesterday they did not put away, newest first.
    pub news: Vec<(BriefKind, String)>,
    /// What the day has: when, and what.
    pub today: Vec<(String, String)>,
    /// People whose mail is not answered.
    pub mail: Vec<String>,
    /// Calendars and mailboxes that could not be looked at.
    pub unread: Vec<String>,
}

/// Named one by one up to here.
const NAMED: usize = 3;

fn named(names: &[String]) -> String {
    let shown = names.len().min(NAMED);
    let mut out = names[..shown].join(", ");
    if names.len() > shown {
        let _ = write!(out, " and {} more", names.len() - shown);
    }
    out
}

/// The message: a line for each thing that wants them, and nothing else.
#[must_use]
pub fn morning(it: &Morning) -> String {
    let mut out = String::from("Good morning.");
    let mut say = |what: &str, names: &[String]| {
        if !names.is_empty() {
            let _ = write!(out, "\n{what}: {}.", named(names));
        }
    };
    let news = |kinds: &[BriefKind]| {
        let mut found: Vec<String> = Vec::new();
        for (kind, title) in &it.news {
            if kinds.contains(kind) && !found.contains(title) {
                found.push(title.trim_end_matches('.').to_owned());
            }
        }
        found
    };
    say("Finished, waiting for your yes", &it.finished);
    say(
        "Broken",
        &news(&[
            BriefKind::CiRed,
            BriefKind::RunFailed,
            BriefKind::MergeConflict,
        ]),
    );
    say(
        "Waiting for your review",
        &news(&[BriefKind::ReviewRequested, BriefKind::ReviewWaiting]),
    );
    say("Waiting for your answer", &news(&[BriefKind::Unanswered]));
    say("Mail from", &it.mail);
    say("You said you\u{2019}d do", &news(&[BriefKind::Promised]));
    say("I can take", &it.offered);
    say("I could not look at", &it.unread);
    if out.contains('\n') || !it.today.is_empty() {
        for (at, what) in &it.today {
            let what = what.lines().next().unwrap_or_default();
            let _ = write!(out, "\n{at}: {what}");
        }
    } else {
        out.push_str(" Nothing is waiting for you.");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_names_what_wants_them_and_says_so_when_nothing_does() {
        assert_eq!(
            morning(&Morning::default()),
            "Good morning. Nothing is waiting for you."
        );
        let name = |it: &str| it.to_owned();
        let said = morning(&Morning {
            finished: vec![name("NOY-88")],
            offered: ["NOY-1", "NOY-2", "NOY-3", "NOY-4", "NOY-5"]
                .map(name)
                .to_vec(),
            news: vec![
                (BriefKind::CiRed, name("Checks fail on main")),
                (BriefKind::ReviewWaiting, name("Fix cart")),
                (BriefKind::ReviewRequested, name("Fix cart")),
                (BriefKind::QuotaReset, name("Codex can be used again")),
            ],
            today: vec![(name("15:00"), name("Call the bank"))],
            mail: vec![name("Sam")],
            unread: vec![name("kim@acme.dev")],
        });
        assert_eq!(
            said,
            "Good morning.\nFinished, waiting for your yes: NOY-88.\nBroken: Checks fail on main.\n\
             Waiting for your review: Fix cart.\nMail from: Sam.\nI can take: NOY-1, NOY-2, NOY-3 and 2 more.\n\
             I could not look at: kim@acme.dev.\n15:00: Call the bank"
        );
    }
}

//! The message Jake starts the person's day with. Written from what he knows, without a model.

use super::BriefKind;
use crate::ledger::word_enum;
use std::fmt::Write as _;

word_enum! {
    /// A part of his good morning, which the person can leave out.
    MorningPart {
        /// Reminders and the calendar.
        Day => "day",
        /// Finished work that waits for their yes.
        Finished => "finished",
        /// Failing checks.
        Checks => "checks",
        /// How the scheduled tasks and bots went, and what runs today.
        Automations => "automations",
        /// Branches with a merge conflict.
        Conflicts => "conflicts",
        /// Reviews, questions and promises that wait for them.
        Reviews => "reviews",
        /// Mail that is not answered.
        Mail => "mail",
        /// Tickets he can take.
        Tickets => "tickets",
    }
}

/// Something that happened, as the good morning tells it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct News {
    /// What happened.
    pub kind: BriefKind,
    /// What it is about, as its source calls it, such as `owner/repo#12`.
    pub id: String,
    /// Its title there.
    pub title: String,
}

/// What he says good morning with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Morning {
    /// Finished work that waits for their yes.
    pub finished: Vec<String>,
    /// Tickets he offered to take.
    pub offered: Vec<String>,
    /// News since yesterday they did not put away, newest first.
    pub news: Vec<News>,
    /// What the day has: when, and what.
    pub today: Vec<(String, String)>,
    /// People whose mail is not answered.
    pub mail: Vec<String>,
    /// Calendars and mailboxes that could not be looked at.
    pub unread: Vec<String>,
    /// Automations that finished since yesterday.
    pub ran: Vec<String>,
    /// Automations that were due and did not start.
    pub not_run: Vec<String>,
    /// Automations that wait for an answer of theirs.
    pub stuck: Vec<String>,
    /// Automations that run today: when, and which.
    pub runs_today: Vec<(String, String)>,
}

impl Morning {
    /// The same without what the person does not want in it.
    #[must_use]
    pub fn without(mut self, parts: &[MorningPart]) -> Self {
        let out = |part| parts.contains(&part);
        self.news.retain(|it| !match it.kind {
            BriefKind::CiRed => out(MorningPart::Checks),
            BriefKind::RunFailed => out(MorningPart::Automations),
            BriefKind::MergeConflict => out(MorningPart::Conflicts),
            BriefKind::ReviewRequested
            | BriefKind::ReviewWaiting
            | BriefKind::Unanswered
            | BriefKind::Promised => out(MorningPart::Reviews),
            _ => false,
        });
        if out(MorningPart::Day) {
            self.today.clear();
        }
        if out(MorningPart::Finished) {
            self.finished.clear();
        }
        if out(MorningPart::Tickets) {
            self.offered.clear();
        }
        if out(MorningPart::Mail) {
            self.mail.clear();
        }
        // It could not look at either for him.
        if out(MorningPart::Day) && out(MorningPart::Mail) {
            self.unread.clear();
        }
        if out(MorningPart::Automations) {
            self.ran.clear();
            self.not_run.clear();
            self.stuck.clear();
            self.runs_today.clear();
        }
        self
    }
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

/// A title without what a commit convention puts in front of it, such as `fix(app):`.
fn readable(title: &str) -> &str {
    const TYPES: [&str; 11] = [
        "build", "chore", "ci", "docs", "feat", "fix", "perf", "refactor", "revert", "style",
        "test",
    ];
    let title = title.trim().trim_end_matches('.');
    let Some((front, rest)) = title.split_once(": ") else {
        return title;
    };
    let front = front.trim_end_matches('!');
    let (word, scope) = front.split_once('(').unwrap_or((front, ")"));
    let known = TYPES.iter().any(|it| word.eq_ignore_ascii_case(it));
    if known && scope.find(')') == Some(scope.len() - 1) && !rest.trim().is_empty() {
        rest.trim()
    } else {
        title
    }
}

/// The title of a pull request or an issue with its number, `Fix cart (#12)`; else the title.
fn called(it: &News) -> String {
    let title = readable(&it.title);
    let number = it.id.rfind(['#', '!']).map(|at| &it.id[at..]);
    let number =
        number.filter(|it| it.len() > 1 && it[1..].bytes().all(|digit| digit.is_ascii_digit()));
    number.map_or_else(|| title.to_owned(), |number| format!("{title} ({number})"))
}

/// The message in Markdown: a paragraph for each thing that wants them, and nothing else.
#[must_use]
pub fn morning(it: &Morning) -> String {
    let mut out = String::from("Good morning.");
    let news = |kinds: &[BriefKind]| {
        let mut ids: Vec<&str> = Vec::new();
        let mut found = Vec::new();
        for it in it.news.iter().filter(|it| kinds.contains(&it.kind)) {
            if !ids.contains(&it.id.as_str()) {
                ids.push(&it.id);
                found.push(called(it));
            }
        }
        found
    };
    let list = |out: &mut String, kind, one: &str, more: &str| {
        let names = news(&[kind]);
        let many = names.len();
        if many == 0 {
            return;
        }
        let _ = match many {
            1 => write!(out, "\n\n{one}:"),
            _ => write!(out, "\n\n{}:", more.replace("{}", &many.to_string())),
        };
        for name in names.iter().take(NAMED) {
            let _ = write!(out, "\n- {name}");
        }
        if many > NAMED {
            let _ = write!(out, "\n- and {} more", many - NAMED);
        }
    };
    let say = |out: &mut String, what: &str, names: &[String]| {
        if !names.is_empty() {
            let _ = write!(out, "\n\n{what}: {}.", named(names));
        }
    };
    say(&mut out, "Finished, waiting for your yes", &it.finished);
    list(
        &mut out,
        BriefKind::CiRed,
        "Checks are failing on 1 pull request",
        "Checks are failing on {} pull requests",
    );
    list(
        &mut out,
        BriefKind::RunFailed,
        "1 run failed",
        "{} runs failed",
    );
    say(&mut out, "Automations waiting for you", &it.stuck);
    say(&mut out, "Did not start", &it.not_run);
    say(&mut out, "Ran since yesterday", &it.ran);
    list(
        &mut out,
        BriefKind::MergeConflict,
        "1 branch has a merge conflict",
        "{} branches have a merge conflict",
    );
    say(
        &mut out,
        "Waiting for your review",
        &news(&[BriefKind::ReviewRequested, BriefKind::ReviewWaiting]),
    );
    say(
        &mut out,
        "Waiting for your answer",
        &news(&[BriefKind::Unanswered]),
    );
    say(&mut out, "Mail from", &it.mail);
    say(
        &mut out,
        "You said you\u{2019}d do",
        &news(&[BriefKind::Promised]),
    );
    say(&mut out, "I can take", &it.offered);
    say(&mut out, "I could not look at", &it.unread);
    let runs = it.runs_today.iter();
    let runs = runs.map(|(at, name)| (at.clone(), format!("{name} runs")));
    let mut today: Vec<(String, String)> = it.today.iter().cloned().chain(runs).collect();
    // "All day" first, then by the clock.
    today.sort_by_key(|it| (it.0.starts_with(|c: char| c.is_ascii_digit()), it.0.clone()));
    if out.contains('\n') || !today.is_empty() {
        for (at, what) in &today {
            let what = what.lines().next().unwrap_or_default();
            let _ = write!(out, "\n\n{at}: {what}");
        }
    } else {
        out.push_str(" Nothing is waiting for you.");
    }
    out
}

/// The same message where Markdown is not shown, such as in a notification.
#[must_use]
pub fn morning_notice(said: &str) -> String {
    said.replace("\n\n", "\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn news(kind: BriefKind, id: &str, title: &str) -> News {
        News {
            kind,
            id: id.into(),
            title: title.into(),
        }
    }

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
                news(BriefKind::CiRed, "acme/shop#12", "fix(app): keep the cart."),
                news(BriefKind::CiRed, "acme/shop#12", "keep the cart"),
                news(BriefKind::CiRed, "shop/web!7", "Faster checkout"),
                news(
                    BriefKind::MergeConflict,
                    "conflict:jake/noy-4",
                    "jake/noy-4",
                ),
                news(BriefKind::RunFailed, "run:1", "Nightly tests"),
                news(BriefKind::ReviewWaiting, "acme/shop#30", "Fix cart"),
                news(BriefKind::ReviewRequested, "acme/shop#30", "Fix cart"),
                news(BriefKind::QuotaReset, "codex", "Codex can be used again"),
            ],
            today: vec![(name("15:00"), name("Call the bank"))],
            mail: vec![name("Sam")],
            unread: vec![name("kim@acme.dev")],
            ran: vec![name("Dependencies")],
            not_run: vec![name("Release notes")],
            stuck: vec![name("Triage")],
            ..Morning::default()
        });
        assert_eq!(
            said,
            "Good morning.\n\nFinished, waiting for your yes: NOY-88.\n\n\
             Checks are failing on 2 pull requests:\n- keep the cart (#12)\n- Faster checkout (!7)\n\n\
             1 run failed:\n- Nightly tests\n\nAutomations waiting for you: Triage.\n\n\
             Did not start: Release notes.\n\nRan since yesterday: Dependencies.\n\n\
             1 branch has a merge conflict:\n- jake/noy-4\n\n\
             Waiting for your review: Fix cart (#30).\n\nMail from: Sam.\n\n\
             I can take: NOY-1, NOY-2, NOY-3 and 2 more.\n\n\
             I could not look at: kim@acme.dev.\n\n15:00: Call the bank"
        );
        assert!(!said.contains("Broken"));
        let notice = morning_notice(&said);
        assert!(!notice.contains("\n\n"), "{notice}");
        assert_eq!(notice.lines().count(), 17);
    }

    #[test]
    fn many_failed_checks_are_counted_and_none_are_not_mentioned() {
        let many = Morning {
            news: (1..=5)
                .map(|it| news(BriefKind::CiRed, &format!("a/b#{it}"), "Fix"))
                .collect(),
            ..Morning::default()
        };
        assert_eq!(
            morning(&many),
            "Good morning.\n\nChecks are failing on 5 pull requests:\n- Fix (#1)\n- Fix (#2)\n\
             - Fix (#3)\n- and 2 more"
        );
        let calm = Morning {
            mail: vec!["Sam".into()],
            ..Morning::default()
        };
        assert_eq!(morning(&calm), "Good morning.\n\nMail from: Sam.");
    }

    #[test]
    fn it_leaves_out_what_the_person_does_not_want_in_it() {
        let name = |it: &str| vec![it.to_owned()];
        let at = |it: &str| vec![("09:00".to_owned(), it.to_owned())];
        let all = Morning {
            finished: name("done"),
            offered: name("ticket"),
            news: vec![
                news(BriefKind::CiRed, "a/b#1", "red"),
                news(BriefKind::RunFailed, "run:1", "broke"),
                news(BriefKind::MergeConflict, "conflict:x", "clash"),
                news(BriefKind::ReviewRequested, "a/b#2", "peek"),
                news(BriefKind::Unanswered, "a/b#3", "asked"),
            ],
            today: at("dentist"),
            mail: name("Sam"),
            unread: name("kim@acme.dev"),
            ran: name("ran"),
            not_run: name("missed"),
            stuck: name("stuck"),
            runs_today: at("nightly"),
        };
        for (part, gone) in [
            (MorningPart::Day, &["dentist"][..]),
            (MorningPart::Finished, &["done"]),
            (MorningPart::Checks, &["red"]),
            (
                MorningPart::Automations,
                &["broke", "ran", "missed", "stuck", "nightly"],
            ),
            (MorningPart::Conflicts, &["clash"]),
            (MorningPart::Reviews, &["peek", "asked"]),
            (MorningPart::Mail, &["Sam"]),
            (MorningPart::Tickets, &["ticket"]),
        ] {
            let said = morning(&all.clone().without(&[part]));
            for word in [
                "dentist", "done", "red", "broke", "ran", "missed", "stuck", "nightly", "clash",
                "peek", "asked", "Sam", "ticket",
            ] {
                let there = said
                    .split(|it: char| !it.is_alphanumeric())
                    .any(|it| it == word);
                assert_eq!(there, !gone.contains(&word), "{part:?} {word}: {said}");
            }
        }
        // What could not be looked at matters only for what he would have told.
        let blind = |parts: &[MorningPart]| morning(&all.clone().without(parts)).contains("kim@");
        assert!(blind(&[MorningPart::Day]) && blind(&[MorningPart::Mail]));
        assert!(!blind(&[MorningPart::Day, MorningPart::Mail]));
        assert_eq!(
            morning(&all.without(MorningPart::ALL)),
            "Good morning. Nothing is waiting for you."
        );
    }

    #[test]
    fn a_title_loses_only_the_prefix_of_a_commit_convention() {
        for (title, said) in [
            ("fix(app): keep the cart", "keep the cart"),
            ("feat!: new menu", "new menu"),
            ("chore(deps)!: bump x", "bump x"),
            ("Fix: the cart", "the cart"),
            ("Cart: keep it", "Cart: keep it"),
            (
                "fix the cart (again): really",
                "fix the cart (again): really",
            ),
            ("fix:", "fix:"),
            ("Plain", "Plain"),
        ] {
            assert_eq!(readable(title), said);
        }
    }
}

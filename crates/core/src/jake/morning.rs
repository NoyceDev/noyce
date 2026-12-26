//! The message Jake starts the person's day with. Written from what he knows, without a model.

use super::BriefKind;
use std::fmt::Write as _;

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
    if out.contains('\n') || !it.today.is_empty() {
        for (at, what) in &it.today {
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
        });
        assert_eq!(
            said,
            "Good morning.\n\nFinished, waiting for your yes: NOY-88.\n\n\
             Checks are failing on 2 pull requests:\n- keep the cart (#12)\n- Faster checkout (!7)\n\n\
             1 run failed:\n- Nightly tests\n\n1 branch has a merge conflict:\n- jake/noy-4\n\n\
             Waiting for your review: Fix cart (#30).\n\nMail from: Sam.\n\n\
             I can take: NOY-1, NOY-2, NOY-3 and 2 more.\n\n\
             I could not look at: kim@acme.dev.\n\n15:00: Call the bank"
        );
        assert!(!said.contains("Broken"));
        let notice = morning_notice(&said);
        assert!(!notice.contains("\n\n"), "{notice}");
        assert_eq!(notice.lines().count(), 14);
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

//! What the person said they would do, and who waits for an answer from them. Fixed rules, no
//! model.

use super::EventKind;
use chrono::{DateTime, Duration, Utc};

/// A comment on something the person takes part in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comment {
    /// They wrote it. Other work of theirs there, such as a commit, counts as one without text.
    pub mine: bool,
    /// It speaks to them.
    pub to_me: bool,
    /// What it says.
    pub text: String,
    /// When.
    pub at: DateTime<Utc>,
}

/// A review or an answer others wait for is brought up after this.
pub const WAITS: Duration = Duration::hours(24);
/// A promise of their own is brought up after this.
const PROMISE: Duration = Duration::days(2);
/// Older ones are let go.
pub const TOO_OLD: Duration = Duration::days(14);

/// Somebody who says this says they will do it.
const PROMISES: [&str; 11] = [
    "look",
    "take",
    "fix",
    "review",
    "check",
    "do",
    "handle",
    "get to",
    "have a look",
    "send",
    "update",
];

/// The part of these words, the person's own, that promises something.
#[must_use]
pub fn promise(text: &str) -> Option<&str> {
    // Words of others, quoted.
    let own = text
        .lines()
        .filter(|line| !line.trim_start().starts_with('>'));
    own.flat_map(|line| line.split(['.', '!', '?', ';', ':']))
        .find_map(|sentence| {
            // "Tell me which one and I'll do it" waits for them.
            let mut before = String::new();
            sentence.split(',').map(str::trim).find(|part| {
                let part = part.to_lowercase().replace('\u{2019}', "'");
                let at = part.find("i'll ").or_else(|| part.find("i will "));
                before.push_str(&part[..at.unwrap_or(0)]);
                let waits = CONDITIONS.iter().any(|it| before.contains(it));
                before.push_str(&part[at.unwrap_or(0)..]);
                before.push(' ');
                !waits && promises(&part)
            })
        })
}

/// What comes after these is only done once somebody else did something.
const CONDITIONS: [&str; 6] = [
    "if you ",
    "tell me",
    "let me know",
    "send me",
    "once you ",
    "when you ",
];

fn promises(said: &str) -> bool {
    let said = said.split_whitespace().collect::<Vec<_>>().join(" ");
    let rest = ["i'll ", "i will ", "will "].iter().find_map(|will| {
        let at = said.find(will)?;
        // "This will fix it" is no promise.
        let theirs = will.starts_with('i') && said[..at].ends_with(' ');
        (theirs || at == 0).then(|| &said[at + will.len()..])
    });
    let does = |rest: &str| {
        PROMISES.iter().any(|it| {
            rest.strip_prefix(it)
                .is_some_and(|after| after.is_empty() || after.starts_with(' '))
        })
    };
    said == "on it"
        || said.starts_with("i'm on it")
        || said.starts_with("i am on it")
        || rest.is_some_and(does)
}

/// What to bring up about a conversation, and the comment it is about.
#[must_use]
pub fn nudge(comments: &[Comment], now: DateTime<Utc>) -> Option<(EventKind, &Comment)> {
    let ripe = |it: &&Comment, after| (after..TOO_OLD).contains(&(now - it.at));
    let mine = comments.iter().filter(|it| it.mine).max_by_key(|it| it.at);
    if let Some(mine) = mine.filter(|it| promise(&it.text).is_some()) {
        return ripe(&mine, PROMISE).then_some((EventKind::Promised, mine));
    }
    let asked = comments
        .iter()
        .filter(|it| it.to_me && !it.mine && mine.is_none_or(|mine| it.at > mine.at))
        .max_by_key(|it| it.at)?;
    ripe(&asked, WAITS).then_some((EventKind::Unanswered, asked))
}

/// Whether `text` speaks to `name`, as `@name`.
#[must_use]
pub fn speaks_to(text: &str, name: &str) -> bool {
    let (text, name) = (text.to_lowercase(), format!("@{}", name.to_lowercase()));
    let part = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_');
    text.match_indices(&name)
        .any(|(at, _)| !text[..at].ends_with(part) && !text[at + name.len()..].starts_with(part))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_promise_is_one() {
        for said in [
            "I'll look at it tomorrow.",
            "Good point, will fix",
            "on it!",
            "Thanks. I\u{2019}ll have a look",
            "I will review this today",
            "Yes, I'm on it",
            "I'll fix it and let me know if it works",
        ] {
            assert!(promise(said).is_some(), "{said}");
        }
        for said in [
            "This will fix the crash.",
            "> I'll look at it\nDid you?",
            "It depends on it.",
            "I looked at it",
            "I will not merge this",
            "I'll be away",
            "I'll looksmaxx",
            "so tell me which one and I will do it",
            "If you send the logs, I'll look",
            "Let me know and I'll fix it",
            "",
        ] {
            assert_eq!(promise(said), None, "{said}");
        }
    }

    #[test]
    fn only_the_promise_itself_is_taken() {
        let said = "> The client is leaving us.\nUnderstood. I\u{2019}ll fix the export tomorrow.";
        assert_eq!(promise(said), Some("I\u{2019}ll fix the export tomorrow"));
    }

    #[test]
    fn a_promise_and_a_question_are_brought_up_once_they_waited_and_until_they_are_old() {
        let now = DateTime::UNIX_EPOCH + Duration::days(100);
        let said = |mine, to_me, text: &str, hours| Comment {
            mine,
            to_me,
            text: text.into(),
            at: now - Duration::hours(hours),
        };
        let kind = |all: &[Comment]| nudge(all, now).map(|it| it.0);
        let promise = said(true, false, "I'll look", 49);
        assert_eq!(
            kind(std::slice::from_ref(&promise)),
            Some(EventKind::Promised)
        );
        assert_eq!(kind(&[said(true, false, "I'll look", 47)]), None);
        assert_eq!(kind(&[said(true, false, "I'll look", 24 * 14)]), None);
        // They came back to it, in words or with a commit.
        assert_eq!(kind(&[promise.clone(), said(true, false, "", 20)]), None);

        let question = said(false, true, "@sam which one?", 25);
        assert_eq!(
            kind(std::slice::from_ref(&question)),
            Some(EventKind::Unanswered)
        );
        assert_eq!(kind(&[said(false, true, "@sam which one?", 23)]), None);
        assert_eq!(
            kind(&[question.clone(), said(true, false, "The first", 2)]),
            None
        );
        assert_eq!(
            kind(&[said(true, false, "Done", 30), question]),
            Some(EventKind::Unanswered)
        );
        assert_eq!(kind(&[said(false, false, "Nice", 30)]), None);
    }

    #[test]
    fn a_name_is_the_whole_name() {
        assert!(speaks_to("Hey @Sam, which one?", "sam"));
        assert!(!speaks_to("Hey @sammy", "sam"));
        assert!(!speaks_to("mail me@sam", "sam"));
        assert!(!speaks_to("Hey @sam-lee", "sam"));
        assert!(!speaks_to("sam", "sam"));
    }
}

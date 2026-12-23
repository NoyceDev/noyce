//! Who waits for an answer from the person, and what they may have left open. What a comment of
//! theirs means is for his agent to judge.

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
/// Their own last word is looked at after this.
const LEFT: Duration = Duration::days(2);
/// Older ones are let go.
pub const TOO_OLD: Duration = Duration::days(14);

/// What to bring up about a conversation, and the comment it is about.
#[must_use]
pub fn nudge(comments: &[Comment], now: DateTime<Utc>) -> Option<(EventKind, &Comment)> {
    let ripe = |it: &&Comment, after| (after..TOO_OLD).contains(&(now - it.at));
    let mine = comments.iter().filter(|it| it.mine).max_by_key(|it| it.at);
    let asked = comments
        .iter()
        .filter(|it| it.to_me && !it.mine && mine.is_none_or(|mine| it.at > mine.at))
        .max_by_key(|it| it.at);
    if let Some(asked) = asked {
        return ripe(&asked, WAITS).then_some((EventKind::Unanswered, asked));
    }
    let mine = mine.filter(|it| !it.text.trim().is_empty() && ripe(it, LEFT))?;
    Some((EventKind::Promised, mine))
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
    fn what_they_said_and_were_asked_is_looked_at_once_it_waited_and_until_they_are_old() {
        let now = DateTime::UNIX_EPOCH + Duration::days(100);
        let said = |mine, to_me, text: &str, hours| Comment {
            mine,
            to_me,
            text: text.into(),
            at: now - Duration::hours(hours),
        };
        let kind = |all: &[Comment]| nudge(all, now).map(|it| it.0);
        let promise = said(true, false, "Ich schaue morgen", 49);
        assert_eq!(
            kind(std::slice::from_ref(&promise)),
            Some(EventKind::Promised)
        );
        assert_eq!(kind(&[said(true, false, "Ich schaue morgen", 47)]), None);
        assert_eq!(
            kind(&[said(true, false, "Ich schaue morgen", 24 * 14)]),
            None
        );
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

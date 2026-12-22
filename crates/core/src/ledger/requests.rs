//! Finds what a person asked for in passing: work to do later, extra work, and standing rules.
//!
//! Rules over the person's own words, no model. A miss can be marked by hand in the app.

use super::types::{bounded_redacted, word_enum};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// Longest request kept.
pub const MAX_REQUEST: usize = 300;
/// Most requests taken from one message: a bound for pasted specifications.
const MAX_PER_MESSAGE: usize = 50;

word_enum! {
    /// What a request asks for.
    RequestKind {
        /// Work for later: "at the end, also update the docs".
        Deferred => "deferred",
        /// More work, now: "also fix the header".
        Added => "added",
        /// A rule that keeps applying: "never touch the migrations".
        Constraint => "constraint",
    }
}

word_enum! {
    /// Where a request stands.
    RequestState {
        /// Not done as far as anyone said.
        Open => "open",
        /// Something suggests it was done; nobody confirmed it.
        PossiblyDone => "possibly_done",
        /// Confirmed done.
        Done => "done",
        /// The person took it back.
        Withdrawn => "withdrawn",
    }
}

const DEFERRED: &[&str] = &[
    "at the end",
    "at the very end",
    "in the end",
    "after that",
    "afterwards",
    "after this",
    "after you",
    "when done",
    "when you're done",
    "when youre done",
    "when you are done",
    "when finished",
    "when it's done",
    "when its done",
    "when that's done",
    "once done",
    "once you",
    "once that",
    "once it",
    "once this",
    "once all",
    "once everything",
    "before you finish",
    "before finishing",
    "before we ship",
    "before you push",
    "before merging",
    "before we merge",
    "don't forget",
    "dont forget",
    "do not forget",
    "remember to",
    "later on",
    "for later",
];

const RULES: &[&str] = &[
    "from now on",
    "no matter what",
    "must not",
    "mustn't",
    "make sure",
    "do not ever",
    "don't ever",
    "dont ever",
    "don't touch",
    "dont touch",
    "do not touch",
    "don't change",
    "dont change",
    "do not change",
    "don't use",
    "dont use",
    "do not use",
    "don't modify",
    "do not modify",
    "don't commit",
    "do not commit",
    "don't push",
    "do not push",
    "only use",
    "keep the public",
];

/// Verbs that make "also …" or "… later" a request instead of a remark.
const VERBS: &[&str] = &[
    "add",
    "fix",
    "update",
    "write",
    "remove",
    "delete",
    "check",
    "run",
    "make",
    "create",
    "do",
    "test",
    "document",
    "change",
    "rename",
    "include",
    "send",
    "tell",
    "look",
    "verify",
    "ensure",
    "keep",
    "use",
    "please",
    "can",
    "could",
    "want",
    "need",
    "put",
    "move",
    "show",
    "try",
    "build",
    "clean",
    "review",
    "explain",
    "give",
    "set",
    "implement",
    "improve",
    "handle",
    "bump",
    "push",
    "commit",
    "open",
    "close",
    "merge",
    "translate",
    "refactor",
    "polish",
    "remind",
    "deploy",
    "ship",
    "release",
    "publish",
    "start",
    "stop",
    "install",
    "rerun",
    "replace",
    "convert",
    "list",
    "summarize",
    "summarise",
    "leave",
    "call",
    "go",
    "switch",
    "restart",
    "revert",
    "tag",
    "format",
    "lint",
    "save",
    "report",
    "ask",
    "copy",
];

/// Words a rule with "always" or "never" can follow. After others it describes something ("the
/// app never sends it").
const BEFORE_RULE: &[&str] = &[
    "and", "or", "please", "you", "u", "should", "must", "to", "then", "so", "also", "but", "pls",
];

const STOP: &[&str] = &[
    "the", "and", "for", "that", "this", "with", "you", "your", "our", "are", "was", "were", "but",
    "not", "can", "could", "will", "would", "should", "please", "also", "then", "them", "they",
    "its", "it's", "has", "have", "had", "from", "into", "about", "when", "once", "after",
    "before", "end", "done", "later", "make", "sure", "don't", "dont", "forget", "remember",
    "just", "all", "any", "some", "now", "need", "want", "let", "let's", "get", "too", "one",
    "always", "never", "what", "how", "why", "who", "there", "here", "out", "off", "its", "add",
    "update", "fix", "check", "finish", "finished",
];

/// The words of `text` that carry meaning, in a rough base form.
pub(crate) fn content_words(text: &str) -> HashSet<String> {
    text.to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || matches!(c, '\'' | '_')))
        .filter(|word| word.chars().count() >= 3 && !STOP.contains(word))
        .map(|word| {
            let base = ["ing", "ed", "es", "s"]
                .iter()
                .find_map(|end| word.strip_suffix(end).filter(|b| b.chars().count() >= 3))
                .unwrap_or(word);
            base.to_owned()
        })
        .collect()
}

/// Share of `wanted` found in `text`, 0 when `wanted` is empty.
#[allow(clippy::cast_precision_loss)]
pub(crate) fn share_of(wanted: &HashSet<String>, text: &HashSet<String>) -> f32 {
    if wanted.is_empty() {
        return 0.0;
    }
    wanted.intersection(text).count() as f32 / wanted.len() as f32
}

/// The sentences of a message that are its author's own words: no code blocks, quotes or tables.
fn sentences(text: &str) -> Vec<&str> {
    let mut fenced = false;
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if fenced || line.starts_with(['>', '|', '<', '{', '}']) {
            continue;
        }
        let line = line.trim_start_matches(['-', '*', ' ']);
        let mut from = 0;
        for (at, c) in line.char_indices() {
            let next = at + c.len_utf8();
            if matches!(c, '.' | '!' | '?' | ';')
                && line[next..].chars().next().is_none_or(char::is_whitespace)
            {
                out.push(line[from..next].trim());
                from = next;
            }
        }
        out.push(line[from..].trim());
    }
    out.retain(|sentence| !sentence.is_empty());
    out
}

fn words(sentence: &str) -> Vec<String> {
    sentence
        .to_lowercase()
        .split_whitespace()
        .map(|w| {
            w.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'')
                .to_owned()
        })
        .filter(|w| !w.is_empty())
        .collect()
}

/// Whether `phrase` stands in `sentence` as whole words.
fn has(sentence: &str, phrase: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(found) = sentence.get(from..)?.find(phrase) {
        let at = from + found;
        let end = at + phrase.len();
        let edge = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
        if edge(sentence[..at].chars().next_back()) && edge(sentence[end..].chars().next()) {
            return Some(at);
        }
        from = end;
    }
    None
}

/// What kind of request a sentence makes, and where in it the telling words are.
fn kind_of(sentence: &str) -> Option<(RequestKind, usize)> {
    // ASCII lowercase keeps byte positions.
    let lower = sentence.to_ascii_lowercase().replace('\u{2019}', "'");
    if let Some(at) = DEFERRED.iter().find_map(|cue| has(&lower, cue)) {
        let list = words(&lower);
        let asks = list.iter().any(|w| VERBS.contains(&w.as_str()))
            || lower.contains("forget")
            || lower.contains("remember");
        let reports = lower.starts_with("i ") || lower.ends_with('?') && !lower.contains("can you");
        if asks && !reports {
            return Some((RequestKind::Deferred, at));
        }
    }
    let wish = ["can we", "can't we", "cant we", "should we", "why"];
    if wish.iter().any(|start| lower.starts_with(start)) {
        return None;
    }
    if let Some(at) = RULES.iter().find_map(|cue| has(&lower, cue)) {
        return Some((RequestKind::Constraint, at));
    }
    let list = words(&lower);
    for (index, word) in list.iter().enumerate() {
        let before = index.checked_sub(1).map(|i| list[i].as_str());
        let after = list.get(index + 1).map(String::as_str);
        let asks = |w: Option<&str>| w.is_some_and(|w| VERBS.contains(&w));
        let at = lower.find(word.as_str()).unwrap_or(0);
        match word.as_str() {
            "always" | "never"
                if after.is_some_and(|w| !matches!(w, "mind" | "been" | "had" | "seen"))
                    && before.is_none_or(|w| BEFORE_RULE.contains(&w)) =>
            {
                return Some((RequestKind::Constraint, at));
            }
            "also"
                if !lower.ends_with('?')
                    && (asks(after) || asks(list.get(index + 2).map(String::as_str)))
                    || word == "also" && asks(after) && lower.contains("can you") =>
            {
                return Some((RequestKind::Added, at));
            }
            "later" | "afterwards"
                if index + 1 == list.len()
                    && list.len() > 2
                    && (!lower.ends_with('?') || asks_you(&lower))
                    && list.iter().any(|w| VERBS.contains(&w.as_str())) =>
            {
                return Some((RequestKind::Deferred, at));
            }
            _ => {}
        }
    }
    rules_out(&lower).then_some((RequestKind::Constraint, 0))
}

/// "could you", "can you": a question that is a request.
fn asks_you(lower: &str) -> bool {
    ["can you", "could you", "will you", "would you"]
        .iter()
        .any(|ask| lower.contains(ask))
}

/// "Money stays in pence, no floats": says how something is to be, then what is ruled out.
fn rules_out(lower: &str) -> bool {
    let Some((before, last)) = lower.rsplit_once(',') else {
        return false;
    };
    let (before, last) = (words(before), words(last));
    let how = |w: &String| {
        matches!(
            w.as_str(),
            "stays" | "stay" | "keep" | "must" | "should" | "only"
        )
    };
    !lower.ends_with('?')
        && before.len() <= 25
        && before.iter().any(how)
        && last.first().is_some_and(|w| w == "no")
        && (2..=5).contains(&last.len())
        && !matches!(
            last[1].as_str(),
            "worries" | "problem" | "problems" | "rush" | "need" | "one" | "matter" | "longer"
        )
}

/// The part of a long sentence around the telling words, at most [`MAX_REQUEST`] characters.
fn around(sentence: &str, at: usize) -> String {
    if sentence.chars().count() <= MAX_REQUEST {
        return sentence.to_owned();
    }
    let from = sentence
        .char_indices()
        .map(|(i, _)| i)
        .filter(|i| i + 100 >= at && sentence[..*i].ends_with(' '))
        .find(|i| *i <= at)
        .unwrap_or(0);
    sentence[from..].chars().take(MAX_REQUEST).collect()
}

/// The requests in one message, in the person's own words, redacted.
#[must_use]
pub fn detect_requests(text: &str) -> Vec<(RequestKind, String)> {
    let mut found: Vec<(RequestKind, String)> = Vec::new();
    for sentence in sentences(text) {
        if let Some((kind, at)) = kind_of(sentence) {
            let text = bounded_redacted(&around(sentence, at), MAX_REQUEST);
            if !found.iter().any(|(_, known)| *known == text) {
                found.push((kind, text));
            }
        }
        if found.len() == MAX_PER_MESSAGE {
            break;
        }
    }
    found
}

const TAKE_BACK: &[&str] = &[
    "skip",
    "never mind",
    "nevermind",
    "forget about",
    "no need to",
    "no need for",
    "don't need",
    "dont need",
    "leave out",
    "cancel",
    "drop the",
    "don't bother",
    "dont bother",
    "no longer need",
    "no, don't",
    "no don't",
    "no dont",
];

const FINISHED: &[&str] = &[
    "done with",
    "finished with",
    "already did",
    "i did the",
    "i've done",
];

/// Whether the words before a cue turn it around: "don't skip".
fn negated(before: &str) -> bool {
    words(before).last().is_some_and(|word| {
        matches!(
            word.as_str(),
            "don't" | "dont" | "not" | "never" | "cannot" | "can't" | "cant" | "without"
        )
    })
}

/// Whether a sentence only asks or supposes that work is finished or dropped.
fn supposes(lower: &str, before: &str) -> bool {
    let first = words(lower);
    first.first().is_some_and(|word| {
        matches!(
            word.as_str(),
            "should" | "did" | "do" | "why" | "are" | "is"
        ) && lower.ends_with('?')
    }) || words(before).iter().any(|word| {
        matches!(
            word.as_str(),
            "when" | "once" | "after" | "before" | "if" | "until"
        )
    })
}

/// Ids of the open requests a message takes back (`Withdrawn`) or calls finished (`Done`).
/// Only a request that shares its subject with the message is touched.
#[must_use]
pub fn detect_withdrawal(text: &str, open: &[(String, String)]) -> Vec<(String, RequestState)> {
    let mut out = Vec::new();
    for sentence in sentences(text) {
        let lower = sentence.to_ascii_lowercase().replace('\u{2019}', "'");
        let cue = |list: &[&str]| {
            list.iter()
                .filter_map(|cue| Some((has(&lower, cue)?, cue.len())))
                .find(|(at, _)| !negated(&lower[..*at]) && !supposes(&lower, &lower[..*at]))
                .map(|(at, length)| at + length)
        };
        let (state, end) = match (cue(TAKE_BACK), cue(FINISHED)) {
            (Some(end), _) => (RequestState::Withdrawn, end),
            (None, Some(end)) => (RequestState::Done, end),
            _ => continue,
        };
        // The subject follows the cue: "skip the docs". A few words are enough to name it.
        let subject = lower[end..]
            .split_whitespace()
            .take(8)
            .collect::<Vec<_>>()
            .join(" ");
        let subject = content_words(&subject);
        for (id, request) in open {
            if share_of(&subject, &content_words(request)) >= 0.5 {
                out.push((id.clone(), state));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use RequestKind::{Added, Constraint, Deferred};

    /// Messages in the words people use, with what each asks for beyond the message itself.
    const LABELLED: &[(&str, Option<RequestKind>)] = &[
        ("At the end, also update the README.", Some(Deferred)),
        (
            "fix the login bug and once you're done run the full test suite",
            Some(Deferred),
        ),
        ("dont forget to bump the version", Some(Deferred)),
        (
            "Remember to remove the debug prints before you push",
            Some(Deferred),
        ),
        ("after that write a short changelog entry", Some(Deferred)),
        ("when done tell me which files changed", Some(Deferred)),
        ("Once everything passes, open a draft PR.", Some(Deferred)),
        (
            "before we ship we need to add the migration test",
            Some(Deferred),
        ),
        ("we can add dark mode later", Some(Deferred)),
        ("when you're done, delete the temp branch", Some(Deferred)),
        (
            "before merging make a backup of the database",
            Some(Deferred),
        ),
        (
            "Do the rename first. Afterwards update the docs.",
            Some(Deferred),
        ),
        ("once it works remove the old endpoint", Some(Deferred)),
        ("also add a loading state to the button", Some(Added)),
        ("and also can you check the footer", Some(Added)),
        ("Also, please rename the helper", Some(Added)),
        ("Never edit the generated files.", Some(Constraint)),
        (
            "always run clippy before you say it works",
            Some(Constraint),
        ),
        ("from now on use pnpm", Some(Constraint)),
        (
            "make sure the API stays backwards compatible",
            Some(Constraint),
        ),
        ("please don't touch the billing module", Some(Constraint)),
        ("you should never commit to main", Some(Constraint)),
        (
            "And money stays in integer pence, no floats.",
            Some(Constraint),
        ),
        ("it should be plain text only, no emojis", Some(Constraint)),
        ("could you rename the helper later?", Some(Deferred)),
        ("Could discounts stack later?", None),
        ("How would we add vouchers later?", None),
        ("that should work, no worries", None),
        ("it should be there, no?", None),
        ("Why does the build fail on Windows?", None),
        ("it never works on my machine", None),
        ("The app never sends that to a server.", None),
        ("The menu always shows under the tab", None),
        ("never mind", None),
        ("I also saw this yesterday", None),
        ("is it also broken on Linux?", None),
        ("see you later", None),
        ("The later versions have this fixed", None),
        ("what happens after that?", None),
        ("looks good, thanks", None),
        ("I've always liked this layout", None),
    ];

    #[test]
    fn finds_labelled_requests() {
        let mut wrong = Vec::new();
        for (text, expected) in LABELLED {
            let found = detect_requests(text).first().map(|(kind, _)| *kind);
            if found != *expected {
                wrong.push((*text, found));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn keeps_only_the_sentence_that_asks_and_hides_secrets() {
        let found = detect_requests(
            "Fix the parser in src/a.rs. At the end, also deploy with --token sk-ant-abc123def456ghi789. Thanks.",
        );
        assert_eq!(
            found,
            [(
                Deferred,
                "At the end, also deploy with --token <REDACTED>".to_owned()
            )]
        );
    }

    #[test]
    fn pasted_code_and_quotes_are_not_requests() {
        let text =
            "Look at this:\n```\n// always call close()\n```\n> never do that\nWhat is wrong?";
        assert!(detect_requests(text).is_empty());
    }

    #[test]
    fn a_run_on_message_is_cut_around_the_request() {
        let text = format!(
            "{} at the end also update the docs {}",
            "blah ".repeat(90),
            "x ".repeat(200)
        );
        let found = detect_requests(&text);
        assert_eq!(found.len(), 1);
        assert!(found[0].1.contains("at the end also update the docs"));
        assert!(found[0].1.chars().count() <= MAX_REQUEST);
        // Characters of more than one byte do not break the cut.
        assert_eq!(detect_requests(&text.replace("blah", "éüß")).len(), 1);
    }

    #[test]
    fn takes_back_only_the_request_it_names() {
        let open = [
            (
                "a".to_owned(),
                "At the end, also update the docs".to_owned(),
            ),
            ("b".to_owned(), "once done run the benchmark".to_owned()),
        ];
        let ids = |text: &str| detect_withdrawal(text, &open);
        assert_eq!(
            ids("skip the docs"),
            [("a".to_owned(), RequestState::Withdrawn)]
        );
        assert_eq!(
            ids("I'm done with the benchmark"),
            [("b".to_owned(), RequestState::Done)]
        );
        assert!(ids("never mind").is_empty());
        assert!(ids("skip the header").is_empty());
        assert!(ids("The docs look good").is_empty());
    }

    #[test]
    fn a_negated_or_conditional_cue_takes_nothing_back() {
        let open = [("r1".to_owned(), "At the end, update the README.".to_owned())];
        for text in [
            "Don't skip the README.",
            "never skip the README",
            "please do not cancel the README",
            "I'm not done with the README",
            "are you done with the README?",
            "when you're done with the README tell me",
        ] {
            assert_eq!(detect_withdrawal(text, &open), [], "{text}");
        }
        for text in ["Skip the README.", "don't stop, but skip the README"] {
            assert_eq!(detect_withdrawal(text, &open).len(), 1, "{text}");
        }
    }

    #[test]
    fn a_rule_after_many_requests_is_still_found() {
        let mut text: String = (0..12).map(|n| format!("Also fix page{n}. ")).collect();
        text.push_str("Never modify production migrations.");
        let found = detect_requests(&text);
        assert_eq!(found.len(), 13);
        assert_eq!(found[12].0, Constraint);
    }
}

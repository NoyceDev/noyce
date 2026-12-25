//! What a source showed last time, so only what changed becomes an event.

use super::{EventKind, EventSource, JakeEvent};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// A ticket as last seen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct SeenTicket {
    updated_at: DateTime<Utc>,
    /// It was not in the list last time. Trackers' search can briefly miss one, so a ticket
    /// counts as gone only when it is missing twice in a row.
    #[serde(default)]
    missing: bool,
}

/// What a source showed last time.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Seen {
    tickets: BTreeMap<String, SeenTicket>,
    /// State by key, for things that are news when their state changes.
    states: BTreeMap<String, String>,
    /// Keys the source itself named this time, as opposed to kept ones.
    #[serde(skip)]
    named: BTreeSet<String>,
    /// Beginnings of the keys of which the source listed everything this time.
    #[serde(skip)]
    listed: Vec<String>,
}

/// Something with a state, such as the checks of a pull request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateNow {
    /// Unique within the source.
    pub key: String,
    /// Its state; `None` while undecided, which keeps the last one.
    pub state: Option<&'static str>,
    /// What to report when the state is new.
    pub event: JakeEvent,
}

impl Seen {
    /// Events for the person's open tickets as listed `now`, each given as
    /// [`EventKind::Assigned`]. `complete` is false when the source cut the list short, so a
    /// ticket that is not in it may still be theirs.
    pub fn tickets(
        &mut self,
        source: EventSource,
        now: Vec<JakeEvent>,
        complete: bool,
        at: DateTime<Utc>,
    ) -> Vec<JakeEvent> {
        let mut news = Vec::new();
        let mut before = std::mem::take(&mut self.tickets);
        for mut ticket in now {
            let known = before.remove(&ticket.external_id);
            self.tickets.insert(
                ticket.external_id.clone(),
                SeenTicket {
                    updated_at: ticket.updated_at,
                    missing: false,
                },
            );
            match known {
                Some(known) if known.updated_at == ticket.updated_at => {}
                Some(_) => {
                    ticket.kind = EventKind::Updated;
                    news.push(ticket);
                }
                None => news.push(ticket),
            }
        }
        for (external_id, mut ticket) in before {
            if complete && ticket.missing {
                news.push(JakeEvent {
                    id: 0,
                    source,
                    kind: EventKind::Unassigned,
                    title: external_id.clone(),
                    external_id,
                    repo: None,
                    project_key: None,
                    url: None,
                    labels: Vec::new(),
                    payload_redacted: String::new(),
                    updated_at: at,
                    seen_at: at,
                });
            } else {
                ticket.missing = complete;
                self.tickets.insert(external_id, ticket);
            }
        }
        news
    }

    /// Whether this ticket was open and the person's last time.
    #[must_use]
    pub fn has_ticket(&self, external_id: &str) -> bool {
        self.tickets.contains_key(external_id)
    }

    /// The state something had last time.
    #[must_use]
    pub fn state(&self, key: &str) -> Option<&str> {
        self.states.get(key).map(String::as_str)
    }

    /// Whether the source named it just now.
    #[must_use]
    pub fn names(&self, key: &str) -> bool {
        self.named.contains(key)
    }

    /// Says of which keys the next answer lists everything, by how they begin.
    pub fn lists(&mut self, beginnings: Vec<String>) {
        self.listed = beginnings;
    }

    /// Whether the source listed everything of this kind just now, and this was not in it.
    #[must_use]
    pub fn gone(&self, key: &str) -> bool {
        !self.named.contains(key) && self.listed.iter().any(|it| key.starts_with(it))
    }

    /// Events for everything whose state changed since last time. What is not in `now` is
    /// forgotten, unless the answer was not `complete`.
    pub fn states(&mut self, now: Vec<StateNow>, complete: bool) -> Vec<JakeEvent> {
        self.named.clear();
        let mut before = std::mem::take(&mut self.states);
        let mut news = Vec::new();
        for item in now {
            let known = before.remove(&item.key);
            self.named.insert(item.key.clone());
            let Some(state) = item.state.map(str::to_owned).or_else(|| known.clone()) else {
                continue;
            };
            if known.as_ref() != Some(&state) {
                news.push(item.event);
            }
            self.states.insert(item.key, state);
        }
        if !complete {
            before.retain(|key, _| !self.gone(key));
            self.states.append(&mut before);
        }
        news
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(minute: i64) -> DateTime<Utc> {
        DateTime::UNIX_EPOCH + chrono::Duration::minutes(minute)
    }

    fn ticket(id: &str, updated: i64) -> JakeEvent {
        JakeEvent {
            id: 0,
            source: EventSource::Linear,
            kind: EventKind::Assigned,
            external_id: id.into(),
            repo: None,
            project_key: None,
            title: id.into(),
            url: None,
            labels: Vec::new(),
            payload_redacted: String::new(),
            updated_at: at(updated),
            seen_at: at(updated),
        }
    }

    fn poll(seen: &mut Seen, now: &[(&str, i64)], complete: bool) -> Vec<(String, EventKind)> {
        let now = now.iter().map(|(id, at)| ticket(id, *at)).collect();
        seen.tickets(EventSource::Linear, now, complete, at(99))
            .into_iter()
            .map(|event| (event.external_id, event.kind))
            .collect()
    }

    fn news(id: &str, kind: EventKind) -> Vec<(String, EventKind)> {
        vec![(id.into(), kind)]
    }

    #[test]
    fn a_ticket_is_news_once_and_again_when_it_changes() {
        let mut seen = Seen::default();
        assert_eq!(
            poll(&mut seen, &[("A", 1)], true),
            news("A", EventKind::Assigned)
        );
        assert!(poll(&mut seen, &[("A", 1)], true).is_empty());
        assert_eq!(
            poll(&mut seen, &[("A", 2)], true),
            news("A", EventKind::Updated)
        );
        // Kept across a restart.
        let saved = serde_json::to_string(&seen).unwrap();
        let mut seen: Seen = serde_json::from_str(&saved).unwrap();
        assert!(poll(&mut seen, &[("A", 2)], true).is_empty());
    }

    #[test]
    fn a_ticket_is_gone_after_missing_twice() {
        let mut seen = Seen::default();
        poll(&mut seen, &[("A", 1), ("B", 1)], true);
        assert!(poll(&mut seen, &[("B", 1)], true).is_empty(), "missed once");
        assert!(
            poll(&mut seen, &[("A", 1), ("B", 1)], true).is_empty(),
            "back"
        );
        assert!(
            poll(&mut seen, &[("B", 1)], true).is_empty(),
            "counts from the start"
        );
        assert_eq!(
            poll(&mut seen, &[("B", 1)], true),
            news("A", EventKind::Unassigned)
        );
        assert!(poll(&mut seen, &[("B", 1)], true).is_empty(), "said once");
        assert_eq!(
            poll(&mut seen, &[("A", 3), ("B", 1)], true),
            news("A", EventKind::Assigned),
            "theirs again"
        );
    }

    #[test]
    fn a_list_cut_short_says_nothing_about_the_rest() {
        let mut seen = Seen::default();
        poll(&mut seen, &[("A", 1), ("B", 1)], true);
        for _ in 0..3 {
            assert!(poll(&mut seen, &[("B", 1)], false).is_empty());
        }
    }

    #[test]
    fn only_a_whole_list_says_that_something_is_gone() {
        let mut seen = Seen::default();
        let now = |key: &str, state| StateNow {
            key: key.into(),
            state,
            event: ticket(key, 1),
        };
        let both = ["checks:a#1", "checks:b#1"].map(|key| now(key, Some("failed")));
        seen.states(both.to_vec(), true);
        // One project did not answer.
        seen.lists(vec!["checks:a#".into()]);
        seen.states(Vec::new(), false);
        assert!(seen.gone("checks:a#1") && !seen.gone("checks:b#1"));
        assert_eq!(seen.state("checks:a#1"), None);
        assert_eq!(seen.state("checks:b#1"), Some("failed"));
        // Open, and its first checks still run.
        seen.states(vec![now("checks:a#2", None)], false);
        assert!(!seen.gone("checks:a#2"));
    }

    #[test]
    fn a_state_is_news_when_it_changes() {
        let mut seen = Seen::default();
        let mut poll = |state: Option<&'static str>| {
            let now = StateNow {
                key: "checks:a#1".into(),
                state,
                event: ticket("a#1", 1),
            };
            seen.states(vec![now], true).len()
        };
        assert_eq!(poll(None), 0, "still running");
        assert_eq!(poll(Some("failed")), 1);
        assert_eq!(poll(Some("failed")), 0);
        assert_eq!(poll(None), 0, "running again");
        assert_eq!(poll(Some("failed")), 0, "failed the same way");
        assert_eq!(poll(Some("passed")), 1);
        assert_eq!(poll(Some("failed")), 1);
        assert_eq!(seen.states(Vec::new(), false).len(), 0);
        assert!(!seen.states.is_empty(), "an answer in part forgets nothing");
        assert_eq!(seen.states(Vec::new(), true).len(), 0);
        assert_eq!(seen, Seen::default(), "what is gone is forgotten");
    }
}

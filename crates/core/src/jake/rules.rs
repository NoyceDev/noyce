//! What an event leads to.

use super::{AutoStartRule, EventKind, EventSource, JakeEvent, JakeSettings, TaskStatus, Template};
use crate::ledger::word_enum;
use std::collections::HashMap;

/// A task, as far as the rules need it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskRef {
    /// Task id.
    pub id: String,
    /// Where it stands.
    pub status: TaskStatus,
    /// Its project.
    pub project_id: String,
}

/// What the rules look at besides the event.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JakeState {
    /// Every task by the ticket it came from.
    pub tasks_by_source: HashMap<(EventSource, String), TaskRef>,
    /// Tasks started without asking today.
    pub auto_starts_today: u32,
    /// Input tokens used today.
    pub day_input_tokens: u64,
}

/// A project and the repository its remote points to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectRepo {
    /// Noyce project.
    pub project_id: String,
    /// What the remote points to: `owner/repo` on GitHub, elsewhere with the host in front.
    pub slug: Option<String>,
}

word_enum! {
    /// Why something is in the brief.
    BriefKind {
        /// A ticket Jake can take.
        TaskProposed => "task_proposed",
        /// The person asked him to put work more clearly, and he did. It waits for them.
        Refined => "refined",
        /// The same, not started because today's number of starts is used up.
        DailyStartsUsed => "daily_starts_used",
        /// The same, not started because the day's token cap is reached.
        DayCapReached => "day_cap_reached",
        /// Somebody waits for the person's review.
        ReviewRequested => "review_requested",
        /// The same, for a day or more.
        ReviewWaiting => "review_waiting",
        /// Somebody waits for the person's answer.
        Unanswered => "unanswered",
        /// The person said they would do it.
        Promised => "promised",
        /// An agent began on a task of his. Said once, and nothing waits for the person.
        Working => "working",
        /// Checks fail.
        CiRed => "ci_red",
        /// A chat waits for an approval.
        ApprovalWaiting => "approval_waiting",
        /// Finished work the person can read and approve.
        DraftReady => "draft_ready",
        /// A result of his that went out.
        Sent => "sent",
        /// An agent can be used again.
        QuotaReset => "quota_reset",
        /// An unattended run failed.
        RunFailed => "run_failed",
        /// One of Jake's branches no longer merges.
        MergeConflict => "merge_conflict",
        /// A ticket that belongs to no project.
        Unmapped => "unmapped",
    }
}

/// What to do about an event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JakeAction {
    /// Show it in the brief.
    BriefItem {
        /// Why.
        kind: BriefKind,
    },
    /// Offer a task.
    ProposeTask {
        /// Project it is for.
        project_id: String,
        /// What to do.
        template: Template,
    },
    /// Start a task without asking, the one the ticket already has if it was only offered.
    StartTask {
        /// Project it is for.
        project_id: String,
        /// What to do.
        template: Template,
    },
    /// Bring an existing task in step with its ticket.
    UpdateTask {
        /// The task.
        task_id: String,
    },
    /// Stop a task whose ticket went away.
    CancelTask {
        /// The task.
        task_id: String,
    },
    /// Nothing.
    Ignore,
}

/// The project a ticket belongs to: the person's own mapping, else the one project whose
/// repository it names. Two projects of the same repository need a mapping.
#[must_use]
pub fn map_project(
    event: &JakeEvent,
    settings: &JakeSettings,
    repos: &[ProjectRepo],
) -> Option<String> {
    let named = |key: &Option<String>, other: &str| {
        key.as_deref()
            .is_some_and(|key| key.eq_ignore_ascii_case(other))
    };
    let mapped = settings.mappings.iter().find(|it| {
        // A repository's checks belong where the repository does.
        let same =
            it.source == event.source || it.source.has_repos() && event.source == EventSource::Ci;
        same && (named(&event.project_key, &it.key) || named(&event.repo, &it.key))
    });
    if let Some(mapped) = mapped {
        return Some(mapped.project_id.clone());
    }
    let mut same_repo = repos.iter().filter(|it| {
        it.slug
            .as_deref()
            .is_some_and(|slug| named(&event.repo, slug))
    });
    match (same_repo.next(), same_repo.next()) {
        (Some(only), None) => Some(only.project_id.clone()),
        _ => None,
    }
}

/// What to do about `event`, whose ticket belongs to `project_id`.
#[must_use]
pub fn decide(
    event: &JakeEvent,
    project_id: Option<&str>,
    settings: &JakeSettings,
    state: &JakeState,
) -> Vec<JakeAction> {
    if !settings.enabled || settings.paused || !settings.sources.contains(&event.source) {
        return vec![JakeAction::Ignore];
    }
    let brief = |kind| JakeAction::BriefItem { kind };
    let needs_the_person = match event.kind {
        EventKind::ReviewRequested => Some(BriefKind::ReviewRequested),
        EventKind::ReviewWaiting => Some(BriefKind::ReviewWaiting),
        EventKind::Unanswered => Some(BriefKind::Unanswered),
        EventKind::Promised => Some(BriefKind::Promised),
        EventKind::ChecksFailed => Some(BriefKind::CiRed),
        EventKind::ApprovalWaiting => Some(BriefKind::ApprovalWaiting),
        EventKind::QuotaReset => Some(BriefKind::QuotaReset),
        EventKind::RunFailed => Some(BriefKind::RunFailed),
        EventKind::MergeConflict => Some(BriefKind::MergeConflict),
        EventKind::QuotaLow | EventKind::ChecksPassed => return vec![JakeAction::Ignore],
        _ => None,
    };
    if let Some(kind) = needs_the_person {
        let key = (event.source, event.external_id.clone());
        let on_it = state.tasks_by_source.get(&key);
        let on_it = on_it.is_some_and(|task| task.status.is_active());
        return match project_id {
            // He can read it first. Start rules are about tickets, so this one is only offered.
            Some(project_id) if event.kind == EventKind::ReviewRequested && !on_it => vec![
                JakeAction::ProposeTask {
                    project_id: project_id.to_owned(),
                    template: Template::Review,
                },
                brief(kind),
            ],
            _ => vec![brief(kind)],
        };
    }

    // What is left is about a ticket.
    let gone = matches!(event.kind, EventKind::Closed | EventKind::Unassigned);
    let key = (event.source, event.external_id.clone());
    let task = state.tasks_by_source.get(&key);
    let mut update = None;
    if let Some(task) = task {
        let task_id = task.id.clone();
        let moved = project_id != Some(task.project_id.as_str());
        if task.status.is_active() {
            if gone || moved {
                return vec![JakeAction::CancelTask { task_id }];
            }
            update = Some(JakeAction::UpdateTask { task_id });
            // One he offered can still start by a rule, such as a label added since.
            if task.status != TaskStatus::Proposed {
                return update.into_iter().collect();
            }
        } else if event.kind != EventKind::Assigned {
            return vec![JakeAction::Ignore];
        }
    } else if gone || event.kind == EventKind::Commented {
        return vec![JakeAction::Ignore];
    }
    let Some(project_id) = project_id.map(str::to_owned) else {
        return vec![if event.kind == EventKind::Assigned {
            brief(BriefKind::Unmapped)
        } else {
            JakeAction::Ignore
        }];
    };
    let template = settings.template_for(&project_id);
    let starts = settings
        .auto_start
        .iter()
        .any(|rule| matches_rule(rule, event, &project_id));
    let why = if !starts {
        BriefKind::TaskProposed
    } else if state.auto_starts_today >= settings.daily_auto_start_cap {
        BriefKind::DailyStartsUsed
    } else if settings
        .day_cap_input_tokens
        .is_some_and(|cap| state.day_input_tokens >= cap)
    {
        BriefKind::DayCapReached
    } else {
        return vec![JakeAction::StartTask {
            project_id,
            template,
        }];
    };
    if let Some(update) = update {
        return vec![update];
    }
    vec![
        JakeAction::ProposeTask {
            project_id,
            template,
        },
        brief(why),
    ]
}

fn matches_rule(rule: &AutoStartRule, event: &JakeEvent, project_id: &str) -> bool {
    rule.project_id
        .as_deref()
        .is_none_or(|only| only == project_id)
        && rule.source.is_none_or(|only| only == event.source)
        && rule.label.as_deref().is_none_or(|only| {
            event
                .labels
                .iter()
                .any(|label| label.eq_ignore_ascii_case(only))
        })
}

#[cfg(test)]
mod tests {
    use super::super::SourceMapping;
    use super::*;
    use chrono::{TimeZone, Utc};

    fn event(kind: EventKind) -> JakeEvent {
        let at = Utc.with_ymd_and_hms(2026, 12, 22, 3, 0, 0).unwrap();
        JakeEvent {
            id: 1,
            source: EventSource::Linear,
            kind,
            external_id: "lin-1".into(),
            repo: None,
            project_key: Some("NOY".into()),
            title: "Fix export crash".into(),
            url: None,
            labels: vec!["Jake".into()],
            payload_redacted: String::new(),
            updated_at: at,
            seen_at: at,
        }
    }

    fn on() -> JakeSettings {
        JakeSettings {
            enabled: true,
            sources: EventSource::ALL.to_vec(),
            ..JakeSettings::default()
        }
    }

    fn auto() -> JakeSettings {
        let rule = AutoStartRule {
            label: Some("jake".into()),
            ..AutoStartRule::default()
        };
        JakeSettings {
            auto_start: vec![rule],
            ..on()
        }
    }

    fn with_task(status: TaskStatus) -> JakeState {
        let task = TaskRef {
            id: "t1".into(),
            status,
            project_id: "p".into(),
        };
        JakeState {
            tasks_by_source: HashMap::from([((EventSource::Linear, "lin-1".into()), task)]),
            ..JakeState::default()
        }
    }

    fn proposed(why: BriefKind) -> Vec<JakeAction> {
        vec![
            JakeAction::ProposeTask {
                project_id: "p".into(),
                template: Template::ImplementOnly,
            },
            JakeAction::BriefItem { kind: why },
        ]
    }

    fn cancelled() -> Vec<JakeAction> {
        vec![JakeAction::CancelTask {
            task_id: "t1".into(),
        }]
    }

    #[test]
    fn an_assigned_ticket_is_offered() {
        let done = decide(
            &event(EventKind::Assigned),
            Some("p"),
            &on(),
            &JakeState::default(),
        );
        assert_eq!(done, proposed(BriefKind::TaskProposed));
    }

    #[test]
    fn a_matching_label_starts_the_task() {
        let start = vec![JakeAction::StartTask {
            project_id: "p".into(),
            template: Template::ImplementOnly,
        }];
        let ticket = event(EventKind::Assigned);
        assert_eq!(
            decide(&ticket, Some("p"), &auto(), &JakeState::default()),
            start
        );
        let other = JakeEvent {
            labels: vec!["bug".into()],
            ..ticket
        };
        assert_eq!(
            decide(&other, Some("p"), &auto(), &JakeState::default()),
            proposed(BriefKind::TaskProposed)
        );
    }

    #[test]
    fn every_field_of_a_start_rule_has_to_match() {
        let mut settings = auto();
        settings.auto_start[0].project_id = Some("another".into());
        assert_eq!(
            decide(
                &event(EventKind::Assigned),
                Some("p"),
                &settings,
                &JakeState::default()
            ),
            proposed(BriefKind::TaskProposed)
        );
        settings.auto_start[0] = AutoStartRule {
            source: Some(EventSource::Jira),
            ..AutoStartRule::default()
        };
        assert_eq!(
            decide(
                &event(EventKind::Assigned),
                Some("p"),
                &settings,
                &JakeState::default()
            ),
            proposed(BriefKind::TaskProposed)
        );
    }

    #[test]
    fn the_daily_number_of_starts_turns_a_start_into_an_offer() {
        let state = JakeState {
            auto_starts_today: 5,
            ..JakeState::default()
        };
        assert_eq!(
            decide(&event(EventKind::Assigned), Some("p"), &auto(), &state),
            proposed(BriefKind::DailyStartsUsed)
        );
    }

    #[test]
    fn only_a_token_cap_the_person_set_holds_a_start_back() {
        let state = JakeState {
            day_input_tokens: 5_000_000,
            ..JakeState::default()
        };
        let ticket = event(EventKind::Assigned);
        assert!(matches!(
            decide(&ticket, Some("p"), &auto(), &state)[..],
            [JakeAction::StartTask { .. }]
        ));
        let capped = JakeSettings {
            day_cap_input_tokens: Some(5_000_000),
            ..auto()
        };
        assert_eq!(
            decide(&ticket, Some("p"), &capped, &state),
            proposed(BriefKind::DayCapReached)
        );
    }

    #[test]
    fn a_review_asked_of_the_person_is_offered_and_never_starts_by_a_rule() {
        let mut asked = event(EventKind::ReviewRequested);
        let told = JakeAction::BriefItem {
            kind: BriefKind::ReviewRequested,
        };
        let mut settings = auto();
        settings.auto_start[0].label = None;
        let none = JakeState::default();
        let offered = [
            JakeAction::ProposeTask {
                project_id: "p".into(),
                template: Template::Review,
            },
            told.clone(),
        ];
        assert_eq!(decide(&asked, Some("p"), &settings, &none), offered);
        // Without a project there is nothing to read it in.
        assert_eq!(
            decide(&asked, None, &settings, &none),
            std::slice::from_ref(&told)
        );
        let on_it = with_task(TaskStatus::Running);
        assert_eq!(
            decide(&asked, Some("p"), &settings, &on_it),
            std::slice::from_ref(&told)
        );
        let done = with_task(TaskStatus::Published);
        assert_eq!(decide(&asked, Some("p"), &settings, &done), offered);
        asked.kind = EventKind::ReviewWaiting;
        assert_eq!(
            decide(&asked, Some("p"), &settings, &none),
            [JakeAction::BriefItem {
                kind: BriefKind::ReviewWaiting
            }]
        );
    }

    #[test]
    fn a_ticket_without_a_project_is_only_shown() {
        assert_eq!(
            decide(
                &event(EventKind::Assigned),
                None,
                &auto(),
                &JakeState::default()
            ),
            [JakeAction::BriefItem {
                kind: BriefKind::Unmapped
            }]
        );
    }

    #[test]
    fn a_ticket_never_gets_a_second_task() {
        for kind in [
            EventKind::Assigned,
            EventKind::Updated,
            EventKind::Commented,
        ] {
            assert_eq!(
                decide(
                    &event(kind),
                    Some("p"),
                    &auto(),
                    &with_task(TaskStatus::Running)
                ),
                [JakeAction::UpdateTask {
                    task_id: "t1".into()
                }]
            );
        }
    }

    #[test]
    fn a_change_can_make_a_ticket_ready_for_him() {
        let change = event(EventKind::Updated);
        let start = [JakeAction::StartTask {
            project_id: "p".into(),
            template: Template::ImplementOnly,
        }];
        let offered = with_task(TaskStatus::Proposed);
        let update = [JakeAction::UpdateTask {
            task_id: "t1".into(),
        }];
        assert_eq!(decide(&change, Some("p"), &on(), &offered), update);
        // The start label was added to a ticket he had offered.
        assert_eq!(decide(&change, Some("p"), &auto(), &offered), start);
        let used = JakeState {
            auto_starts_today: 5,
            ..offered
        };
        assert_eq!(decide(&change, Some("p"), &auto(), &used), update);
        // Its team got a project since.
        let none = JakeState::default();
        assert_eq!(
            decide(&change, Some("p"), &on(), &none),
            proposed(BriefKind::TaskProposed)
        );
        assert_eq!(decide(&change, None, &on(), &none), [JakeAction::Ignore]);
    }

    #[test]
    fn a_ticket_assigned_again_after_its_task_ended_is_offered_again() {
        let ended = with_task(TaskStatus::Cancelled);
        assert_eq!(
            decide(&event(EventKind::Assigned), Some("p"), &on(), &ended),
            proposed(BriefKind::TaskProposed)
        );
        assert_eq!(
            decide(&event(EventKind::Updated), Some("p"), &auto(), &ended),
            [JakeAction::Ignore],
            "a change to finished work starts nothing"
        );
    }

    #[test]
    fn a_ticket_that_goes_away_stops_its_task() {
        for kind in [EventKind::Closed, EventKind::Unassigned] {
            let running = with_task(TaskStatus::Running);
            assert_eq!(
                decide(&event(kind), Some("p"), &on(), &running),
                cancelled()
            );
            for state in [with_task(TaskStatus::Published), JakeState::default()] {
                assert_eq!(
                    decide(&event(kind), Some("p"), &on(), &state),
                    [JakeAction::Ignore]
                );
            }
        }
    }

    #[test]
    fn a_ticket_moved_to_another_project_stops_its_task() {
        let moved = event(EventKind::Updated);
        for project in [Some("other"), None] {
            assert_eq!(
                decide(&moved, project, &on(), &with_task(TaskStatus::Running)),
                cancelled()
            );
        }
        assert_eq!(
            decide(
                &moved,
                Some("other"),
                &on(),
                &with_task(TaskStatus::Published)
            ),
            [JakeAction::Ignore]
        );
    }

    #[test]
    fn what_needs_the_person_goes_to_the_brief() {
        for (kind, why) in [
            (EventKind::ReviewRequested, BriefKind::ReviewRequested),
            (EventKind::ChecksFailed, BriefKind::CiRed),
            (EventKind::ApprovalWaiting, BriefKind::ApprovalWaiting),
            (EventKind::QuotaReset, BriefKind::QuotaReset),
            (EventKind::RunFailed, BriefKind::RunFailed),
            (EventKind::MergeConflict, BriefKind::MergeConflict),
        ] {
            assert_eq!(
                decide(&event(kind), None, &on(), &JakeState::default()),
                [JakeAction::BriefItem { kind: why }]
            );
        }
    }

    #[test]
    fn off_paused_or_unwatched_does_nothing() {
        let paused = JakeSettings {
            paused: true,
            ..auto()
        };
        let off = JakeSettings {
            enabled: false,
            ..auto()
        };
        let unwatched = JakeSettings {
            sources: vec![EventSource::Github],
            ..auto()
        };
        for settings in [paused, off, unwatched] {
            for kind in EventKind::ALL {
                assert_eq!(
                    decide(
                        &event(*kind),
                        Some("p"),
                        &settings,
                        &with_task(TaskStatus::Running)
                    ),
                    [JakeAction::Ignore]
                );
            }
        }
    }

    #[test]
    fn projects_come_from_a_mapping_first_and_the_repository_second() {
        let repo = |id: &str, slug: &str| ProjectRepo {
            project_id: id.into(),
            slug: Some(slug.into()),
        };
        let repos = [repo("p", "Acme/Shop"), repo("q", "acme/docs")];
        let issue = JakeEvent {
            source: EventSource::Github,
            repo: Some("acme/shop".into()),
            project_key: None,
            ..event(EventKind::Assigned)
        };
        assert_eq!(map_project(&issue, &on(), &repos).as_deref(), Some("p"));
        let twice = [repo("p", "acme/shop"), repo("copy", "acme/shop")];
        assert_eq!(
            map_project(&issue, &on(), &twice),
            None,
            "two copies: the person says which"
        );

        let map = |source, key: &str| SourceMapping {
            source,
            key: key.into(),
            project_id: "mapped".into(),
        };
        let settings = JakeSettings {
            mappings: vec![
                map(EventSource::Github, "ACME/shop"),
                map(EventSource::Linear, "noy"),
            ],
            ..on()
        };
        assert_eq!(
            map_project(&issue, &settings, &twice).as_deref(),
            Some("mapped")
        );
        let ticket = event(EventKind::Assigned);
        assert_eq!(
            map_project(&ticket, &settings, &repos).as_deref(),
            Some("mapped")
        );
        assert_eq!(map_project(&ticket, &on(), &repos), None);
    }
}

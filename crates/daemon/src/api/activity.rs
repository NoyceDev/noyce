//! Unified cross-worktree activity feed API (`SPEC` Plan item 9, ADR 0060).

use super::*;
use noyce_store::{ActivityFeedRow, ActivitySessionRow};
use std::collections::{BTreeSet, HashMap};

/// Query parameters for `GET /api/v1/activity/feed`.
#[derive(Debug, Deserialize, Default)]
pub struct ActivityFeedQuery {
    /// Optional agent slug filter (e.g. `claude-code`, `codex`, `antigravity`, or `all`).
    pub agent: Option<String>,
    /// Optional worktree/branch or project filter (exact match, case-insensitive, or `all`).
    pub worktree: Option<String>,
    /// When true, return only items that need user attention.
    #[serde(default)]
    pub needs_attention: bool,
    /// 1-indexed page number (default 1).
    pub page: Option<usize>,
    /// Page size (default 30, clamped 1..=100).
    pub limit: Option<usize>,
}

/// Structured guidance for items that require user action.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ActivityAttention {
    /// What happened.
    pub what: String,
    /// Why it needs the user.
    pub why: String,
    /// Concrete next step to recover or continue.
    pub next_step: String,
}

/// One normalized entry in the unified activity feed.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ActivityItem {
    /// Stable unique item identifier.
    pub id: String,
    /// Normalized kind. Attention kinds: `approval_waiting` (live approvals only),
    /// `input_waiting` and `failed` (only while the session is still in that state).
    /// History kinds: `started`, `finished`, `approval_requested`, `error_logged`,
    /// `files_changed` (edits collapsed per session and turn; the count is edits).
    pub kind: String,
    /// ISO-8601 UTC timestamp, used for newest-first ordering.
    pub timestamp: String,
    /// Agent slug (e.g. `claude-code`, `codex`, `antigravity`).
    pub agent: String,
    /// Owning session identifier.
    pub session_id: String,
    /// Human-readable session title.
    pub session_title: String,
    /// Worktree branch name if isolated, otherwise project display name.
    pub worktree: String,
    /// Project display name.
    pub project: String,
    /// Redacted plain-English summary.
    pub summary: String,
    /// Optional count of changed files for `files_changed` items.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub files_changed: Option<usize>,
    /// Destination when the user clicks the item (`chat` or `diff`).
    pub target: String,
    /// True when the item requires user attention.
    pub needs_attention: bool,
    /// Structured what/why/next_step guidance for attention items.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attention: Option<ActivityAttention>,
    /// How many events of this chat this row stands for, when repeats were grouped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat: Option<usize>,
    /// `(id, timestamp)` of every feed item folded into this row; dismissing the row
    /// dismisses each of them.
    #[serde(skip)]
    pub members: Vec<(String, String)>,
}

/// Paginated response for `GET /api/v1/activity/feed`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActivityFeedResponse {
    /// Page of feed items, newest first.
    pub items: Vec<ActivityItem>,
    /// Total matching items across all pages.
    pub total: usize,
    /// 1-indexed current page.
    pub page: usize,
    /// Page size used.
    pub limit: usize,
    /// True when more pages follow.
    pub has_more: bool,
    /// Distinct worktree/lane names available for filtering.
    pub worktrees: Vec<String>,
    /// Distinct agent slugs available for filtering.
    pub agents: Vec<String>,
    /// Open items that need the person, among those matching the agent and worktree
    /// filters. Dismissed and resolved items are not counted.
    pub attention: usize,
}

/// Dismissed feed items: item id to the item time it had when it was dismissed. An item is
/// hidden while its time is not newer, so an item that comes back with a new time (a chat
/// that waits again, a session that fails again) shows again.
pub type ActivityDismissals = HashMap<String, String>;

fn is_dismissed(item: &ActivityItem, dismissed: &ActivityDismissals) -> bool {
    dismissed
        .get(&item.id)
        .is_some_and(|at| ts_millis(&item.timestamp) <= ts_millis(at))
}

/// History kinds whose repeats in one chat fold into a single row with a count.
const GROUPED_KINDS: [&str; 2] = ["approval_requested", "error_logged"];

fn worktree_label(
    session_id: &str,
    project_name: &str,
    worktrees: &HashMap<String, crate::worktree_session::WorktreeRecord>,
) -> String {
    if let Some(wt) = worktrees.get(session_id)
        && !wt.branch.trim().is_empty()
    {
        return wt.branch.clone();
    }
    project_name.to_owned()
}

fn session_title_of(title: Option<&String>, project: &str) -> String {
    title
        .filter(|t| !t.trim().is_empty())
        .cloned()
        .unwrap_or_else(|| project.to_owned())
}

fn is_edit_tool(tool: &str) -> bool {
    ["edit", "write", "multiedit", "apply_patch", "notebookedit"]
        .iter()
        .any(|t| tool.eq_ignore_ascii_case(t))
}

/// Turns stored `activity_event` rows (newest first) into history items.
///
/// Only kinds the ingest pipeline really writes are used: `approval_wait`, `error`
/// and edit-style `tool_end` rows. Edits are collapsed into one row per session and turn
/// (a `prompt` row starts a new turn). History rows never carry an attention box: whether
/// something still needs the user comes from live approvals and the session's current state.
fn history_from_events(
    events: &[ActivityFeedRow],
    worktrees: &HashMap<String, crate::worktree_session::WorktreeRecord>,
    sessions_with_pending_approval: &BTreeSet<&str>,
) -> Vec<ActivityItem> {
    let mut out: Vec<ActivityItem> = Vec::new();
    // Open edit group per session while walking oldest to newest.
    let mut open_edits: HashMap<&str, usize> = HashMap::new();
    for row in events.iter().rev() {
        let raw_kind = row.kind.to_ascii_lowercase();
        let summary_raw = row.summary_redacted.as_deref().unwrap_or("").trim();
        let tool = row.tool_name.as_deref().unwrap_or("").trim();
        let worktree = worktree_label(&row.session_id, &row.project_name, worktrees);
        let title = session_title_of(row.session_title.as_ref(), &row.project_name);
        let base = |kind: &str, summary: String, target: &str| ActivityItem {
            id: format!("evt-{}", row.id),
            kind: kind.to_owned(),
            timestamp: row.timestamp.clone(),
            agent: row.agent.clone(),
            session_id: row.session_id.clone(),
            session_title: title.clone(),
            worktree: worktree.clone(),
            project: row.project_name.clone(),
            summary: noyce_core::redact::redact_chat_content(&summary),
            files_changed: None,
            target: target.to_owned(),
            needs_attention: false,
            attention: None,
            repeat: None,
            members: Vec::new(),
        };
        match raw_kind.as_str() {
            "prompt" => {
                open_edits.remove(row.session_id.as_str());
            }
            "approval_wait" => {
                if sessions_with_pending_approval.contains(row.session_id.as_str()) {
                    continue;
                }
                let text = if summary_raw.is_empty() {
                    format!("{title} asked for permission to run a tool")
                } else {
                    summary_raw.to_owned()
                };
                out.push(base("approval_requested", text, "chat"));
            }
            "error" => {
                let text = if summary_raw.is_empty() {
                    format!("{title} reported an error")
                } else {
                    summary_raw.to_owned()
                };
                out.push(base("error_logged", text, "chat"));
            }
            "tool_end" if is_edit_tool(tool) => {
                if let Some(&idx) = open_edits.get(row.session_id.as_str()) {
                    let item = &mut out[idx];
                    let n = item.files_changed.unwrap_or(1) + 1;
                    item.files_changed = Some(n);
                    item.id = format!("evt-{}", row.id);
                    item.timestamp.clone_from(&row.timestamp);
                    item.summary = format!("{n} edits in {worktree}");
                } else {
                    let text = if summary_raw.is_empty() {
                        format!("Edited files in {worktree}")
                    } else {
                        summary_raw.to_owned()
                    };
                    let mut item = base("files_changed", text, "diff");
                    item.files_changed = Some(1);
                    open_edits.insert(row.session_id.as_str(), out.len());
                    out.push(item);
                }
            }
            _ => {}
        }
    }
    out
}

fn items_from_sessions(
    sessions: &[ActivitySessionRow],
    worktrees: &HashMap<String, crate::worktree_session::WorktreeRecord>,
    sessions_with_pending_approval: &BTreeSet<&str>,
) -> Vec<ActivityItem> {
    let mut out = Vec::new();
    for s in sessions {
        let worktree = worktree_label(&s.session_id, &s.project_name, worktrees);
        let title = session_title_of(s.session_title.as_ref(), &s.project_name);
        let state = s.state.to_ascii_lowercase();
        let make = |id: String,
                    kind: &str,
                    timestamp: &str,
                    summary: String,
                    attention: Option<ActivityAttention>| ActivityItem {
            id,
            kind: kind.to_owned(),
            timestamp: timestamp.to_owned(),
            agent: s.agent.clone(),
            session_id: s.session_id.clone(),
            session_title: title.clone(),
            worktree: worktree.clone(),
            project: s.project_name.clone(),
            summary,
            files_changed: None,
            target: "chat".to_owned(),
            needs_attention: attention.is_some(),
            attention,
            repeat: None,
            members: Vec::new(),
        };

        out.push(make(
            format!("start-{}", s.session_id),
            "started",
            &s.started_at,
            format!("Started session in {worktree}"),
            None,
        ));

        // The session's current state decides whether it still needs the user; once the
        // state moves on, these items stop being produced.
        match state.as_str() {
            "awaiting_approval"
                if !sessions_with_pending_approval.contains(s.session_id.as_str()) =>
            {
                let what = format!("{title} is waiting for you");
                out.push(make(
                    format!("wait-{}", s.session_id),
                    "input_waiting",
                    &s.last_event_at,
                    what.clone(),
                    Some(ActivityAttention {
                        what,
                        why: "The agent is blocked until you approve or answer.".to_owned(),
                        next_step: "Open the chat or terminal to respond.".to_owned(),
                    }),
                ));
            }
            "error" => {
                let what = format!("{title} stopped with an error");
                out.push(make(
                    format!("fail-{}", s.session_id),
                    "failed",
                    &s.last_event_at,
                    what.clone(),
                    Some(ActivityAttention {
                        what,
                        why: "The session's latest state is an error and it has not recovered."
                            .to_owned(),
                        next_step:
                            "Open the chat to read the error, then retry or adjust the task."
                                .to_owned(),
                    }),
                ));
            }
            "idle" | "ended" => out.push(make(
                format!("done-{}", s.session_id),
                "finished",
                &s.last_event_at,
                format!("{title} finished its turn"),
                None,
            )),
            _ => {}
        }
    }
    out
}

/// Rows for scheduled runs that wait for the person (an agent question or a usage limit) and
/// chats past a spending limit. Worked out from current state on every read, so each row goes
/// away by itself once the run moves on, the chat is resumed or the limit is changed.
fn live_items(
    runs: &[crate::automation_runs::AutomationRun],
    hits: &[crate::spend_watch::Hit],
) -> Vec<ActivityItem> {
    let row = |id: String,
               kind: &str,
               timestamp: &str,
               agent: &str,
               session_id: &str,
               title: &str,
               project: &str,
               attention: ActivityAttention| ActivityItem {
        id,
        kind: kind.to_owned(),
        timestamp: timestamp.to_owned(),
        agent: agent.to_owned(),
        session_id: session_id.to_owned(),
        session_title: title.to_owned(),
        worktree: project.to_owned(),
        project: project.to_owned(),
        summary: attention.what.clone(),
        files_changed: None,
        target: "chat".to_owned(),
        needs_attention: true,
        attention: Some(attention),
        repeat: None,
        members: Vec::new(),
    };
    let mut out = Vec::new();
    for run in runs.iter().filter(|run| run.status.active()) {
        let Some(reason) = run.needs_you.as_deref() else {
            continue;
        };
        let project = std::path::Path::new(&run.request.repo)
            .file_name()
            .map_or_else(
                || run.request.repo.clone(),
                |name| name.to_string_lossy().into_owned(),
            );
        let session = run.native_id.as_deref().unwrap_or(&run.session_id);
        let (kind, what, next_step) = if run.limit_hit {
            (
                "run_limit",
                format!(
                    "“{}” paused: the agent reached its usage limit",
                    run.request.name
                ),
                "Open Automations, then Runs, and choose Resume when it resets, or stop the run.",
            )
        } else {
            (
                "run_waiting",
                format!("“{}” is waiting for you", run.request.name),
                "Open the chat to answer, or stop the run in Automations, then Runs.",
            )
        };
        out.push(row(
            format!("run-{}", run.id),
            kind,
            &run.updated_at,
            &run.request.agent,
            session,
            &run.request.name,
            &project,
            ActivityAttention {
                what,
                why: reason.to_owned(),
                next_step: next_step.to_owned(),
            },
        ));
    }
    for hit in hits.iter().filter(|hit| !hit.stop || !hit.resumed) {
        let (kind, what, why, next_step) = if hit.stop && hit.outside {
            (
                "spend_warn",
                format!("“{}” passed your ${:.2} stop limit", hit.title, hit.limit),
                format!(
                    "It has cost ~${:.2}. Noyce is not running this chat, so it cannot end its turns.",
                    hit.cost
                ),
                "Stop it where it runs, or raise the limit in Insights.",
            )
        } else if hit.stop {
            (
                "spend_stop",
                format!("“{}” reached your ${:.2} limit", hit.title, hit.limit),
                format!(
                    "It has cost ~${:.2}. Noyce ends its turns until you choose.",
                    hit.cost
                ),
                "Open the chat and choose Resume to let it go on, or raise the limit in Insights.",
            )
        } else {
            (
                "spend_warn",
                format!("“{}” passed your ${:.2} warning", hit.title, hit.limit),
                format!("It has cost ~${:.2} so far and keeps going.", hit.cost),
                "Open the chat to check on it, or change your limits in Insights.",
            )
        };
        out.push(row(
            format!("{kind}-{}-{}", hit.chat, hit.rule_id),
            kind,
            &hit.at,
            &hit.agent,
            &hit.chat,
            &hit.title,
            "",
            ActivityAttention {
                what,
                why,
                next_step: next_step.to_owned(),
            },
        ));
    }
    out
}

/// Rows for bots that are listening but lost their connection; each row clears itself once the
/// connection works again or the bots are turned off.
fn bot_items(lost: &[crate::bot_inbound::LostConnection]) -> Vec<ActivityItem> {
    lost.iter()
        .map(|lost| {
            let is_default = lost.profile_id == noyce_core::profiles::DEFAULT_PROFILE_ID;
            let what = if is_default {
                format!("{} bots can't connect", lost.label)
            } else {
                format!("{} bots ({}) can't connect", lost.label, lost.profile_id)
            };
            let id = if is_default {
                format!("bot-offline-{}", lost.kind)
            } else {
                format!("bot-offline-{}-{}", lost.profile_id, lost.kind)
            };
            let session_id = if is_default {
                format!("bot:{}", lost.kind)
            } else {
                format!("bot:{}:{}", lost.profile_id, lost.kind)
            };
            ActivityItem {
                id,
                kind: "bot_offline".to_owned(),
                timestamp: lost.since.clone(),
                agent: "bot".to_owned(),
                session_id,
                session_title: lost.bots.join(", "),
                worktree: String::new(),
                project: String::new(),
                summary: what.clone(),
                files_changed: None,
                target: "automations".to_owned(),
                needs_attention: true,
                attention: Some(ActivityAttention {
                    what,
                    why: format!(
                        "{} Requests to {} are not received until it works again.",
                        lost.error,
                        lost.bots.join(", ")
                    ),
                    next_step: if lost.recovery.is_empty() {
                        "Open Automations, then Bots, and choose Test.".to_owned()
                    } else {
                        lost.recovery.clone()
                    },
                }),
                repeat: None,
                members: Vec::new(),
            }
        })
        .collect()
}

/// Parses a stored RFC 3339 timestamp to epoch milliseconds so mixed offsets and fraction
/// lengths sort correctly. Unparseable values sort oldest.
fn ts_millis(ts: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(ts)
        .map(|d| d.timestamp_millis())
        .unwrap_or(i64::MIN)
}

#[cfg(test)]
/// Every feed row matching `query`, newest first, with dismissed items removed and repeated
/// history events of one chat grouped. Also returns the worktree and agent facets.
fn matching_activity_items(
    events: &[ActivityFeedRow],
    sessions: &[ActivitySessionRow],
    approvals: &[noyce_core::approval::Approval],
    worktrees: &HashMap<String, crate::worktree_session::WorktreeRecord>,
    dismissed: &ActivityDismissals,
    query: &ActivityFeedQuery,
) -> (Vec<ActivityItem>, BTreeSet<String>, BTreeSet<String>) {
    matching_items_with_live(
        events,
        sessions,
        approvals,
        worktrees,
        dismissed,
        query,
        &[],
    )
}

/// [`matching_activity_items`] plus `live` rows worked out from current state elsewhere
/// (scheduled runs and spending limits), which clear on their own when that state moves on.
#[allow(clippy::too_many_arguments)]
fn matching_items_with_live(
    events: &[ActivityFeedRow],
    sessions: &[ActivitySessionRow],
    approvals: &[noyce_core::approval::Approval],
    worktrees: &HashMap<String, crate::worktree_session::WorktreeRecord>,
    dismissed: &ActivityDismissals,
    query: &ActivityFeedQuery,
    live: &[ActivityItem],
) -> (Vec<ActivityItem>, BTreeSet<String>, BTreeSet<String>) {
    let mut all: Vec<ActivityItem> = Vec::new();
    let pending_sessions: BTreeSet<&str> =
        approvals.iter().map(|a| a.session_id.as_str()).collect();

    // 1. Live pending approvals: the only source of approval attention items.
    let session_map: HashMap<&str, &ActivitySessionRow> = sessions
        .iter()
        .map(|s| (s.session_id.as_str(), s))
        .collect();
    for a in approvals {
        let s = session_map.get(a.session_id.as_str()).copied();
        let project = s
            .map(|row| row.project_name.clone())
            .unwrap_or_else(|| "Workspace".to_owned());
        let title = s
            .and_then(|row| row.session_title.clone())
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| project.clone());
        let worktree = worktree_label(&a.session_id, &project, worktrees);
        let summary = noyce_core::redact::redact_chat_content(&a.summary);
        let what = if summary.trim().is_empty() {
            format!("{} requested approval for {}", title, a.tool)
        } else {
            summary
        };
        let ts = chrono::DateTime::<chrono::Utc>::from_timestamp(
            i64::try_from(a.created_at).unwrap_or(0),
            0,
        )
        .unwrap_or_else(chrono::Utc::now)
        .to_rfc3339();
        // A bot request comes from someone in Slack, GitHub or Linear before any chat exists.
        let bot = a.agent == "bot";
        all.push(ActivityItem {
            id: format!("appr-{}", a.id),
            kind: if bot { "bot_request" } else { "approval_waiting" }.to_owned(),
            timestamp: ts,
            agent: a.agent.clone(),
            session_id: a.session_id.clone(),
            session_title: if bot { "Bot request".to_owned() } else { title },
            worktree: if bot { String::new() } else { worktree },
            project: if bot { String::new() } else { project },
            summary: what.clone(),
            files_changed: None,
            target: if bot { "automations" } else { "chat" }.to_owned(),
            needs_attention: true,
            attention: Some(if bot {
                ActivityAttention {
                    what,
                    why: "Someone asked a bot for work. Nothing runs until you approve it."
                        .to_owned(),
                    next_step: "Approve or decline it in the approvals bar, or in Automations, then Runs. Declining sends a polite reply."
                        .to_owned(),
                }
            } else {
                ActivityAttention {
                    what,
                    why: format!("Tool `{}` requires your permission before running.", a.tool),
                    next_step: "Open the chat to allow once or deny this request.".to_owned(),
                }
            }),
            repeat: None,
            members: Vec::new(),
        });
    }

    // 2. Activity event rows
    // Skipped entirely for the attention filter: history rows never need the user.
    if !query.needs_attention {
        all.extend(history_from_events(events, worktrees, &pending_sessions));
    }

    // 3. Session lifecycle rows
    all.extend(items_from_sessions(sessions, worktrees, &pending_sessions));

    // 4. Scheduled runs and spending limits that need the person, unless the chat already has
    // a row asking for them.
    for item in live {
        if !all
            .iter()
            .any(|row| row.needs_attention && row.session_id == item.session_id)
        {
            all.push(item.clone());
        }
    }

    // Collect distinct filter facets before applying filters.
    let mut worktree_set = BTreeSet::new();
    let mut agent_set = BTreeSet::new();
    for item in &all {
        if !item.worktree.trim().is_empty() {
            worktree_set.insert(item.worktree.clone());
        }
        if !item.agent.trim().is_empty() {
            agent_set.insert(item.agent.clone());
        }
    }

    // Apply filters
    let agent_filter = query
        .agent
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("all"));
    let worktree_filter = query
        .worktree
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("all"));

    let mut filtered: Vec<ActivityItem> = all
        .into_iter()
        .filter(|item| !is_dismissed(item, dismissed))
        .filter(|item| {
            if let Some(agent) = agent_filter
                && !item.agent.eq_ignore_ascii_case(agent)
            {
                return false;
            }
            if let Some(wt) = worktree_filter
                && !item.worktree.eq_ignore_ascii_case(wt)
                && !item.project.eq_ignore_ascii_case(wt)
            {
                return false;
            }
            !(query.needs_attention && !item.needs_attention)
        })
        .collect();

    // Sort newest first, deterministic tie-breaker by id descending.
    filtered.sort_by(|a, b| {
        ts_millis(&b.timestamp)
            .cmp(&ts_millis(&a.timestamp))
            .then_with(|| b.id.cmp(&a.id))
    });

    // Fold repeated history events of one chat into its newest row.
    let mut grouped: Vec<ActivityItem> = Vec::with_capacity(filtered.len());
    let mut groups: HashMap<(String, String), usize> = HashMap::new();
    for mut item in filtered {
        let member = (item.id.clone(), item.timestamp.clone());
        if GROUPED_KINDS.contains(&item.kind.as_str()) {
            let key = (item.session_id.clone(), item.kind.clone());
            if let Some(&idx) = groups.get(&key) {
                let row = &mut grouped[idx];
                row.repeat = Some(row.repeat.unwrap_or(1) + 1);
                row.members.push(member);
                continue;
            }
            groups.insert(key, grouped.len());
        }
        item.members = vec![member];
        grouped.push(item);
    }
    (grouped, worktree_set, agent_set)
}

#[cfg(test)]
/// Builds, filters, sorts, and paginates the unified activity feed.
pub(crate) fn build_activity_feed(
    events: &[ActivityFeedRow],
    sessions: &[ActivitySessionRow],
    approvals: &[noyce_core::approval::Approval],
    worktrees: &HashMap<String, crate::worktree_session::WorktreeRecord>,
    dismissed: &ActivityDismissals,
    query: &ActivityFeedQuery,
) -> ActivityFeedResponse {
    feed_with_live(
        events,
        sessions,
        approvals,
        worktrees,
        dismissed,
        query,
        &[],
    )
}

#[allow(clippy::too_many_arguments)]
fn feed_with_live(
    events: &[ActivityFeedRow],
    sessions: &[ActivitySessionRow],
    approvals: &[noyce_core::approval::Approval],
    worktrees: &HashMap<String, crate::worktree_session::WorktreeRecord>,
    dismissed: &ActivityDismissals,
    query: &ActivityFeedQuery,
    live: &[ActivityItem],
) -> ActivityFeedResponse {
    let (filtered, worktree_set, agent_set) = matching_items_with_live(
        events, sessions, approvals, worktrees, dismissed, query, live,
    );
    let attention = filtered.iter().filter(|i| i.needs_attention).count();
    let total = filtered.len();
    let page = query.page.unwrap_or(1).max(1);
    let limit = query.limit.unwrap_or(30).clamp(1, 100);
    let offset = (page - 1).saturating_mul(limit);
    let items: Vec<ActivityItem> = filtered.into_iter().skip(offset).take(limit).collect();
    let has_more = offset.saturating_add(items.len()) < total;

    ActivityFeedResponse {
        items,
        total,
        page,
        limit,
        has_more,
        worktrees: worktree_set.into_iter().collect(),
        agents: agent_set.into_iter().collect(),
        attention,
    }
}

/// Everything the feed is built from, read in one pass.
struct FeedSources {
    events: Vec<ActivityFeedRow>,
    sessions: Vec<ActivitySessionRow>,
    approvals: Vec<noyce_core::approval::Approval>,
    worktrees: HashMap<String, crate::worktree_session::WorktreeRecord>,
    dismissed: ActivityDismissals,
    live: Vec<ActivityItem>,
}

fn agent_filter(agent: Option<&str>) -> Option<String> {
    agent
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("all"))
        .map(str::to_ascii_lowercase)
}

async fn feed_sources(
    db: &Arc<Mutex<Database>>,
    agent: Option<&str>,
) -> Result<FeedSources, noyce_store::Error> {
    let agent = agent_filter(agent);
    let (events, sessions, dismissed, live) = crate::reads::read(db, move |db| {
        Ok::<_, noyce_store::Error>((
            db.list_activity_feed_rows(500, agent.as_deref())?,
            db.list_activity_sessions(200, agent.as_deref())?,
            db.list_activity_dismissals()?.into_iter().collect(),
            live_items(
                &crate::automation_runs::load(db).unwrap_or_default(),
                &crate::spend_watch::hits(db),
            )
            .into_iter()
            .chain(bot_items(&crate::bot_inbound::lost_connections(db)))
            .collect(),
        ))
    })
    .await
    .ok_or_else(|| noyce_store::Error::Migration("activity read worker stopped".into()))??;
    Ok(FeedSources {
        events,
        sessions,
        approvals: crate::approvals::global().pending(),
        worktrees: crate::worktree_session::record_index(&crate::worktree_session::managed_root()),
        dismissed,
        live,
    })
}

async fn activity_feed(
    db: &Arc<Mutex<Database>>,
    query: &ActivityFeedQuery,
) -> Result<ActivityFeedResponse, noyce_store::Error> {
    let src = feed_sources(db, query.agent.as_deref()).await?;
    Ok(feed_with_live(
        &src.events,
        &src.sessions,
        &src.approvals,
        &src.worktrees,
        &src.dismissed,
        query,
        &src.live,
    ))
}

/// Dismisses feed rows: the rows named in `ids`, or with `ids` empty every row matching
/// `query` (Clear all). Grouped rows dismiss all their events. Returns the undo batch id and
/// how many rows were dismissed.
async fn dismiss_activity(
    db: &Arc<Mutex<Database>>,
    ids: &[String],
    query: &ActivityFeedQuery,
) -> Result<(String, usize), noyce_store::Error> {
    let src = feed_sources(db, query.agent.as_deref()).await?;
    let (rows, _, _) = matching_items_with_live(
        &src.events,
        &src.sessions,
        &src.approvals,
        &src.worktrees,
        &src.dismissed,
        query,
        &src.live,
    );
    let chosen: Vec<&ActivityItem> = rows
        .iter()
        .filter(|row| ids.is_empty() || ids.contains(&row.id))
        .collect();
    let members: Vec<(String, String)> = chosen
        .iter()
        .flat_map(|row| row.members.iter().cloned())
        .collect();
    let mut bytes = [0_u8; 8];
    let _ = getrandom::fill(&mut bytes);
    let batch = format!(
        "dismiss-{}-{}",
        chrono::Utc::now().timestamp_millis(),
        bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()
    );
    if !members.is_empty() {
        db.lock().await.dismiss_activity_items(&members, &batch)?;
    }
    Ok((batch, chosen.len()))
}

pub(super) async fn activity_feed_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Query(params): Query<ActivityFeedQuery>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let feed = activity_feed(&state.db, &params)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(feed))
}

/// Body for `POST /api/v1/activity/dismiss`: `ids` to dismiss single rows, or no `ids` and
/// the feed filters to clear every row they show.
#[derive(Debug, Deserialize, Default)]
pub struct ActivityDismissRequest {
    /// Feed row ids to dismiss. Empty means every row matching the filters below.
    #[serde(default)]
    pub ids: Vec<String>,
    /// Agent filter, as in the feed query.
    pub agent: Option<String>,
    /// Worktree filter, as in the feed query.
    pub worktree: Option<String>,
    /// Attention-only filter, as in the feed query.
    #[serde(default)]
    pub needs_attention: bool,
}

impl ActivityDismissRequest {
    fn query(&self) -> ActivityFeedQuery {
        ActivityFeedQuery {
            agent: self.agent.clone(),
            worktree: self.worktree.clone(),
            needs_attention: self.needs_attention,
            page: None,
            limit: None,
        }
    }
}

pub(super) async fn activity_dismiss_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(body): Json<ActivityDismissRequest>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let (batch, dismissed) = dismiss_activity(&state.db, &body.ids, &body.query())
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(
        json!({ "ok": true, "batch": batch, "dismissed": dismissed }),
    ))
}

pub(super) async fn activity_undo_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(body): Json<Value>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let batch = body["batch"]
        .as_str()
        .filter(|b| !b.is_empty())
        .ok_or(StatusCode::BAD_REQUEST)?;
    let restored = state
        .db
        .lock()
        .await
        .undo_activity_dismissal(batch)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(json!({ "ok": true, "restored": restored })))
}

/// Remote (phone and web console) commands for the feed: `activity_feed`,
/// `activity_dismiss` and `activity_undo`, answering with the same shapes as the REST routes.
pub async fn activity_remote_command(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let kind = request["type"].as_str().unwrap_or("");
    let failed = |what: &str| json!({"type": "error", "message": format!("Noyce could not {what}. Check that the desktop app is running, then try again.")});
    match kind {
        "activity_feed" => {
            let query = ActivityFeedQuery {
                agent: request["agent"].as_str().map(str::to_owned),
                worktree: request["worktree"].as_str().map(str::to_owned),
                needs_attention: request["needs_attention"].as_bool().unwrap_or(false),
                page: request["page"]
                    .as_u64()
                    .and_then(|p| usize::try_from(p).ok()),
                limit: request["limit"]
                    .as_u64()
                    .and_then(|l| usize::try_from(l).ok()),
            };
            match activity_feed(db, &query).await {
                Ok(feed) => {
                    let mut out = serde_json::to_value(feed).unwrap_or_else(|_| json!({}));
                    out["type"] = json!("activity_feed");
                    out
                }
                Err(_) => failed("load the activity feed"),
            }
        }
        "activity_dismiss" => {
            let body: ActivityDismissRequest =
                serde_json::from_value(request.clone()).unwrap_or_default();
            match dismiss_activity(db, &body.ids, &body.query()).await {
                Ok((batch, dismissed)) => {
                    json!({"type": "activity_dismiss_ack", "batch": batch, "dismissed": dismissed})
                }
                Err(_) => failed("dismiss that activity"),
            }
        }
        "activity_undo" => {
            let Some(batch) = request["batch"].as_str().filter(|b| !b.is_empty()) else {
                return json!({"type": "error", "message": "Nothing to undo."});
            };
            match db.lock().await.undo_activity_dismissal(batch) {
                Ok(restored) => json!({"type": "activity_undo_ack", "restored": restored}),
                Err(_) => failed("restore that activity"),
            }
        }
        _ => json!({"type": "error", "message": "Unsupported activity request."}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_event(
        id: i64,
        session_id: &str,
        agent: &str,
        project: &str,
        ts: &str,
        kind: &str,
        summary: &str,
    ) -> ActivityFeedRow {
        ActivityFeedRow {
            id,
            session_id: session_id.to_owned(),
            agent: agent.to_owned(),
            session_title: Some(format!("Task {}", session_id)),
            project_name: project.to_owned(),
            repo_root: Some(format!("/repo/{}", project)),
            session_state: "running".to_owned(),
            timestamp: ts.to_owned(),
            kind: kind.to_owned(),
            tool_name: None,
            summary_redacted: Some(summary.to_owned()),
        }
    }

    fn sample_session(id: &str, agent: &str, state: &str, last: &str) -> ActivitySessionRow {
        ActivitySessionRow {
            session_id: id.to_owned(),
            agent: agent.to_owned(),
            session_title: Some(format!("Task {id}")),
            project_name: "alpha".to_owned(),
            repo_root: None,
            state: state.to_owned(),
            started_at: "2026-12-02T08:00:00+00:00".to_owned(),
            last_event_at: last.to_owned(),
        }
    }

    fn sample_approval(id: &str, session: &str) -> noyce_core::approval::Approval {
        noyce_core::approval::Approval {
            id: id.to_owned(),
            agent: "claude-code".to_owned(),
            session_id: session.to_owned(),
            tool: "bash".to_owned(),
            summary: "Run cargo test".to_owned(),
            native_session_scope: None,
            detail: None,
            created_at: 1_796_000_000,
            expires_at: 1_796_000_300,
            state: noyce_core::approval::State::Pending,
            decided_by: None,
            questions: Vec::new(),
            answers: None,
        }
    }

    fn feed(
        events: &[ActivityFeedRow],
        sessions: &[ActivitySessionRow],
        approvals: &[noyce_core::approval::Approval],
        q: ActivityFeedQuery,
    ) -> ActivityFeedResponse {
        build_activity_feed(
            events,
            sessions,
            approvals,
            &HashMap::new(),
            &HashMap::new(),
            &q,
        )
    }

    #[test]
    fn resolved_problems_are_history_not_attention() {
        // Real ingest kinds: an old approval_wait and error on a session that is now idle.
        let events = vec![
            sample_event(
                1,
                "s1",
                "claude-code",
                "alpha",
                "2026-12-02T10:00:00+00:00",
                "approval_wait",
                "Run bash",
            ),
            sample_event(
                2,
                "s1",
                "claude-code",
                "alpha",
                "2026-12-02T10:05:00+00:00",
                "error",
                "tool failed",
            ),
        ];
        let sessions = vec![sample_session(
            "s1",
            "claude-code",
            "idle",
            "2026-12-02T11:00:00+00:00",
        )];
        let res = feed(&events, &sessions, &[], ActivityFeedQuery::default());
        assert!(
            res.items.iter().all(|i| !i.needs_attention),
            "{:?}",
            res.items
        );
        assert!(res.items.iter().any(|i| i.kind == "error_logged"));
        assert!(res.items.iter().any(|i| i.kind == "finished"));
        let only = feed(
            &events,
            &sessions,
            &[],
            ActivityFeedQuery {
                needs_attention: true,
                ..Default::default()
            },
        );
        assert_eq!(only.total, 0);
    }

    #[test]
    fn pending_approval_shows_once() {
        let events = vec![sample_event(
            1,
            "s1",
            "claude-code",
            "alpha",
            "2026-12-02T10:00:00+00:00",
            "approval_wait",
            "Run bash",
        )];
        let sessions = vec![sample_session(
            "s1",
            "claude-code",
            "awaiting_approval",
            "2026-12-02T10:00:00+00:00",
        )];
        let res = feed(
            &events,
            &sessions,
            &[sample_approval("a1", "s1")],
            ActivityFeedQuery::default(),
        );
        let attn: Vec<_> = res.items.iter().filter(|i| i.needs_attention).collect();
        assert_eq!(attn.len(), 1);
        assert_eq!(attn[0].id, "appr-a1");
        assert!(!res.items.iter().any(|i| i.kind == "approval_requested"));
    }

    #[test]
    fn session_state_drives_attention() {
        let sessions = vec![
            sample_session(
                "w",
                "codex",
                "awaiting_approval",
                "2026-12-02T10:00:00+00:00",
            ),
            sample_session("e", "codex", "error", "2026-12-02T11:00:00+00:00"),
            sample_session("r", "codex", "thinking", "2026-12-02T12:00:00+00:00"),
        ];
        let res = feed(
            &[],
            &sessions,
            &[],
            ActivityFeedQuery {
                needs_attention: true,
                ..Default::default()
            },
        );
        let kinds: Vec<_> = res.items.iter().map(|i| i.kind.as_str()).collect();
        assert_eq!(kinds, vec!["failed", "input_waiting"]);
        assert!(res.items.iter().all(|i| i.attention.is_some()));
    }

    #[test]
    fn summaries_never_invent_pr_or_test_items() {
        let events = vec![sample_event(
            1,
            "s1",
            "codex",
            "alpha",
            "2026-12-02T10:00:00+00:00",
            "tool_end",
            "Opened pull request, test failed",
        )];
        let res = feed(&events, &[], &[], ActivityFeedQuery::default());
        assert!(res.items.is_empty());
    }

    #[test]
    fn edits_collapse_per_session_and_turn() {
        let edit = |id, ts: &str| {
            let mut e = sample_event(id, "s1", "codex", "alpha", ts, "tool_end", "Edit a.rs");
            e.tool_name = Some("Edit".to_owned());
            e
        };
        let events = vec![
            edit(5, "2026-12-02T10:09:00+00:00"),
            sample_event(
                4,
                "s1",
                "codex",
                "alpha",
                "2026-12-02T10:08:00+00:00",
                "prompt",
                "next",
            ),
            edit(3, "2026-12-02T10:03:00+00:00"),
            edit(2, "2026-12-02T10:02:00+00:00"),
            edit(1, "2026-12-02T10:01:00+00:00"),
        ];
        let res = feed(&events, &[], &[], ActivityFeedQuery::default());
        assert_eq!(res.total, 2);
        assert_eq!(res.items[0].files_changed, Some(1));
        assert_eq!(res.items[1].files_changed, Some(3));
        assert_eq!(res.items[1].id, "evt-3");
    }

    #[test]
    fn paging_clamps_and_past_end_is_empty() {
        let sessions: Vec<_> = (0..5)
            .map(|i| {
                sample_session(
                    &format!("s{i}"),
                    "codex",
                    "thinking",
                    "2026-12-02T10:00:00+00:00",
                )
            })
            .collect();
        let past = feed(
            &[],
            &sessions,
            &[],
            ActivityFeedQuery {
                page: Some(9),
                limit: Some(2),
                ..Default::default()
            },
        );
        assert!(past.items.is_empty());
        assert!(!past.has_more);
        assert_eq!(past.total, 5);
        let big = feed(
            &[],
            &sessions,
            &[],
            ActivityFeedQuery {
                page: Some(0),
                limit: Some(10_000),
                ..Default::default()
            },
        );
        assert_eq!(big.limit, 100);
        assert_eq!(big.page, 1);
    }

    #[test]
    fn mixed_timestamp_formats_sort_by_instant() {
        let sessions = vec![
            sample_session("a", "codex", "thinking", "2026-12-02T10:00:00.5+00:00"),
            sample_session("b", "codex", "idle", "2026-12-02T15:30:00+05:00"),
        ];
        let res = feed(&[], &sessions, &[], ActivityFeedQuery::default());
        // 15:30+05:00 is 10:30Z, newer than 10:00Z, though it sorts lower as text.
        assert_eq!(res.items[0].id, "done-b");
    }

    #[test]
    fn filters_by_agent_and_worktree() {
        let sessions = vec![
            sample_session("s1", "claude-code", "thinking", "2026-12-02T10:00:00+00:00"),
            sample_session("s2", "codex", "thinking", "2026-12-02T11:00:00+00:00"),
        ];
        let mut worktrees = HashMap::new();
        worktrees.insert(
            "s2".to_owned(),
            crate::worktree_session::WorktreeRecord {
                session_id: "s2".to_owned(),
                repo: "/repo/beta".to_owned(),
                path: "/wt/beta-fix".to_owned(),
                cwd: "/wt/beta-fix".to_owned(),
                branch: "feat/activity-feed".to_owned(),
                base_branch: "main".to_owned(),
                base_commit: "abc123".to_owned(),
                created_at: "2026-12-02T09:00:00Z".to_owned(),
                owner_kind: None,
                archived: false,
            },
        );
        let by_wt = build_activity_feed(
            &[],
            &sessions,
            &[],
            &worktrees,
            &HashMap::new(),
            &ActivityFeedQuery {
                worktree: Some("feat/activity-feed".to_owned()),
                ..Default::default()
            },
        );
        assert!(
            by_wt
                .items
                .iter()
                .all(|i| i.worktree == "feat/activity-feed")
        );
        let by_agent = build_activity_feed(
            &[],
            &sessions,
            &[],
            &worktrees,
            &HashMap::new(),
            &ActivityFeedQuery {
                agent: Some("claude-code".to_owned()),
                ..Default::default()
            },
        );
        assert!(by_agent.items.iter().all(|i| i.agent == "claude-code"));
        assert!(!by_agent.items.is_empty());
    }

    fn dismissed_of(items: &[ActivityItem]) -> ActivityDismissals {
        items
            .iter()
            .flat_map(|i| i.members.iter().cloned())
            .collect()
    }

    #[test]
    fn waiting_resolves_when_answered_and_dismissal_holds_until_it_waits_again() {
        let waiting = vec![sample_session(
            "w",
            "codex",
            "awaiting_approval",
            "2026-12-02T10:00:00+00:00",
        )];
        let attention = ActivityFeedQuery {
            needs_attention: true,
            ..Default::default()
        };
        let open = feed(&[], &waiting, &[], ActivityFeedQuery { ..attention });
        assert_eq!(open.total, 1);
        assert_eq!(open.attention, 1);

        // Answered anywhere: the session moves on and the item is no longer open.
        let answered = vec![sample_session(
            "w",
            "codex",
            "thinking",
            "2026-12-02T10:01:00+00:00",
        )];
        let res = feed(
            &[],
            &answered,
            &[],
            ActivityFeedQuery {
                needs_attention: true,
                ..Default::default()
            },
        );
        assert_eq!((res.total, res.attention), (0, 0));

        // Dismissed while still waiting: hidden from the feed and the count.
        let (rows, _, _) = matching_activity_items(
            &[],
            &waiting,
            &[],
            &HashMap::new(),
            &HashMap::new(),
            &ActivityFeedQuery {
                needs_attention: true,
                ..Default::default()
            },
        );
        let dismissed = dismissed_of(&rows);
        let hidden = build_activity_feed(
            &[],
            &waiting,
            &[],
            &HashMap::new(),
            &dismissed,
            &ActivityFeedQuery {
                needs_attention: true,
                ..Default::default()
            },
        );
        assert_eq!((hidden.total, hidden.attention), (0, 0));

        // It waits again later: a new state time, so it shows and counts again.
        let again = vec![sample_session(
            "w",
            "codex",
            "awaiting_approval",
            "2026-12-02T12:00:00+00:00",
        )];
        let back = build_activity_feed(
            &[],
            &again,
            &[],
            &HashMap::new(),
            &dismissed,
            &ActivityFeedQuery {
                needs_attention: true,
                ..Default::default()
            },
        );
        assert_eq!((back.total, back.attention), (1, 1));
        assert_eq!(back.items[0].id, "wait-w");
    }

    #[test]
    fn clear_all_dismisses_only_what_the_filters_show() {
        let sessions = vec![
            sample_session("a", "claude-code", "idle", "2026-12-02T10:00:00+00:00"),
            sample_session("b", "codex", "idle", "2026-12-02T11:00:00+00:00"),
        ];
        let only_codex = ActivityFeedQuery {
            agent: Some("codex".to_owned()),
            ..Default::default()
        };
        let (rows, _, _) = matching_activity_items(
            &[],
            &sessions,
            &[],
            &HashMap::new(),
            &HashMap::new(),
            &only_codex,
        );
        let dismissed = dismissed_of(&rows);
        let all = feed_with(&sessions, &dismissed);
        assert!(all.items.iter().all(|i| i.agent == "claude-code"));
        assert_eq!(all.total, 2, "{:?}", all.items);
        // Undo: dropping the batch's records brings everything back.
        assert_eq!(feed_with(&sessions, &HashMap::new()).total, 4);
    }

    fn feed_with(
        sessions: &[ActivitySessionRow],
        dismissed: &ActivityDismissals,
    ) -> ActivityFeedResponse {
        build_activity_feed(
            &[],
            sessions,
            &[],
            &HashMap::new(),
            dismissed,
            &ActivityFeedQuery::default(),
        )
    }

    #[test]
    fn repeated_errors_of_one_chat_fold_into_one_row_and_dismiss_together() {
        let events: Vec<_> = (1..=3)
            .map(|n| {
                sample_event(
                    n,
                    "s1",
                    "codex",
                    "alpha",
                    &format!("2026-12-02T10:0{n}:00+00:00"),
                    "error",
                    "tool failed",
                )
            })
            .collect();
        let res = feed(&events, &[], &[], ActivityFeedQuery::default());
        assert_eq!(res.total, 1);
        assert_eq!(res.items[0].repeat, Some(3));
        let (rows, _, _) = matching_activity_items(
            &events,
            &[],
            &[],
            &HashMap::new(),
            &HashMap::new(),
            &ActivityFeedQuery::default(),
        );
        assert_eq!(rows[0].members.len(), 3);
        let after = build_activity_feed(
            &events,
            &[],
            &[],
            &HashMap::new(),
            &dismissed_of(&rows),
            &ActivityFeedQuery::default(),
        );
        assert_eq!(after.total, 0);
    }

    #[test]
    fn dismissals_persist_in_the_database_and_undo_restores_them() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("noyce.db");
        let sessions = vec![sample_session(
            "s",
            "codex",
            "idle",
            "2026-12-02T10:00:00+00:00",
        )];
        let (rows, _, _) = matching_activity_items(
            &[],
            &sessions,
            &[],
            &HashMap::new(),
            &HashMap::new(),
            &ActivityFeedQuery::default(),
        );
        let members: Vec<_> = rows.iter().flat_map(|r| r.members.clone()).collect();
        {
            let db = Database::open(&path).expect("db");
            db.dismiss_activity_items(&members, "b1").expect("dismiss");
        }
        // A restart: the dismissal is read back from disk and still hides the rows.
        let db = Database::open(&path).expect("reopen");
        let dismissed: ActivityDismissals = db
            .list_activity_dismissals()
            .expect("list")
            .into_iter()
            .collect();
        assert_eq!(feed_with(&sessions, &dismissed).total, 0);
        assert_eq!(db.undo_activity_dismissal("b1").expect("undo"), 2);
        let restored: ActivityDismissals = db
            .list_activity_dismissals()
            .expect("list")
            .into_iter()
            .collect();
        assert_eq!(feed_with(&sessions, &restored).total, 2);
    }

    fn run(
        status: &str,
        needs_you: Option<&str>,
        limit_hit: bool,
    ) -> crate::automation_runs::AutomationRun {
        serde_json::from_value(serde_json::json!({
            "id": "run-1", "source": "job", "source_id": "job-1", "event_key": "now:1",
            "name": "Morning tests", "repo": "/code/shop", "agent": "codex", "prompt": "Run the tests",
            "budget_usd": null, "session_id": "host-1", "approval_id": null, "status": status,
            "created_at": "2026-12-04T09:00:00Z", "updated_at": "2026-12-04T09:05:00Z",
            "error": null, "saw_busy": true, "needs_you": needs_you, "limit_hit": limit_hit,
        }))
        .expect("run")
    }

    fn hit(stop: bool, resumed: bool) -> crate::spend_watch::Hit {
        crate::spend_watch::Hit {
            chat: "chat-1".into(),
            title: "Fix login".into(),
            agent: "antigravity".into(),
            rule_id: if stop { "spend-stop" } else { "spend-warn" }.into(),
            stop,
            limit: 5.0,
            cost: 5.4,
            at: "2026-12-04T10:00:00Z".into(),
            resumed,
            stopped_at: None,
            outside: false,
        }
    }

    fn live_feed(live: &[ActivityItem]) -> ActivityFeedResponse {
        feed_with_live(
            &[],
            &[],
            &[],
            &HashMap::new(),
            &HashMap::new(),
            &ActivityFeedQuery::default(),
            live,
        )
    }

    #[test]
    fn a_scheduled_run_waiting_for_you_needs_you_until_it_moves_on() {
        let waiting = live_items(
            &[run(
                "running",
                Some("The agent is asking permission."),
                false,
            )],
            &[],
        );
        let feed = live_feed(&waiting);
        assert_eq!(feed.attention, 1);
        assert_eq!(feed.items[0].kind, "run_waiting");
        assert_eq!(feed.items[0].session_id, "host-1");
        // Answered, or finished: the row is gone without anyone dismissing it.
        assert!(live_items(&[run("running", None, false)], &[]).is_empty());
        assert!(live_items(&[run("completed", Some("stale"), false)], &[]).is_empty());
    }

    #[test]
    fn a_scheduled_run_paused_on_a_limit_says_how_to_resume() {
        let rows = live_items(
            &[run(
                "running",
                Some("The agent reached its usage limit."),
                true,
            )],
            &[],
        );
        let feed = live_feed(&rows);
        assert_eq!(feed.attention, 1);
        assert_eq!(feed.items[0].kind, "run_limit");
        assert!(
            feed.items[0]
                .attention
                .as_ref()
                .expect("guidance")
                .next_step
                .contains("Resume when it resets")
        );
        assert!(live_items(&[run("stopped", None, true)], &[]).is_empty());
    }

    #[test]
    fn a_spending_warning_shows_and_counts() {
        let feed = live_feed(&live_items(&[], &[hit(false, false)]));
        assert_eq!(feed.attention, 1);
        assert_eq!(feed.items[0].kind, "spend_warn");
        assert!(feed.items[0].summary.contains("$5.00"));
    }

    #[test]
    fn a_spending_stop_shows_until_the_chat_is_resumed() {
        let feed = live_feed(&live_items(&[], &[hit(true, false)]));
        assert_eq!(feed.attention, 1);
        assert_eq!(feed.items[0].kind, "spend_stop");
        assert!(feed.items[0].summary.contains("reached your $5.00 limit"));
        assert_eq!(live_feed(&live_items(&[], &[hit(true, true)])).attention, 0);
    }

    #[test]
    fn bot_requests_and_lost_bot_connections_need_you_until_handled() {
        let mut request = sample_approval("a-bot", "bot-task-1");
        request.agent = "bot".to_owned();
        request.tool = "Bot request".to_owned();
        request.summary = "Reviewer asked by @sam in #eng: why is CI red?".to_owned();
        let lost = vec![crate::bot_inbound::LostConnection {
            profile_id: "default".to_owned(),
            kind: "slack",
            label: "Slack",
            bots: vec!["Reviewer".to_owned()],
            error: "Slack rejected the token.".to_owned(),
            recovery: "Paste a fresh token in Settings, Slack.".to_owned(),
            since: "2026-12-04T10:00:00+00:00".to_owned(),
        }];
        let query = ActivityFeedQuery {
            needs_attention: true,
            ..ActivityFeedQuery::default()
        };
        let live = bot_items(&lost);
        let open = feed_with_live(
            &[],
            &[],
            std::slice::from_ref(&request),
            &HashMap::new(),
            &HashMap::new(),
            &query,
            &live,
        );
        assert_eq!(open.attention, 2);
        let asked = open
            .items
            .iter()
            .find(|i| i.kind == "bot_request")
            .expect("request row");
        assert_eq!(asked.target, "automations");
        assert!(asked.summary.starts_with("Reviewer asked by @sam"));
        let offline = open
            .items
            .iter()
            .find(|i| i.kind == "bot_offline")
            .expect("offline row");
        assert_eq!(offline.summary, "Slack bots can't connect");
        assert!(
            offline
                .attention
                .as_ref()
                .is_some_and(|a| a.next_step.contains("fresh token"))
        );
        // A bot request that runs without approval adds nothing while it works.
        let mut working = run("running", None, false);
        working.request.source = "bot".to_owned();
        assert!(live_items(&[working], &[]).is_empty());
        // Approved or declined, and connected again: both rows are gone on the next read.
        let handled = feed_with_live(
            &[],
            &[],
            &[],
            &HashMap::new(),
            &HashMap::new(),
            &query,
            &bot_items(&[]),
        );
        assert_eq!(handled.attention, 0);
        assert!(handled.items.is_empty());
    }
}

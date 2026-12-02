//! Unified cross-worktree activity feed API (`SPEC` Plan item 9, ADR 0060).

use super::*;
use gnomcode_store::{ActivityFeedRow, ActivitySessionRow};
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
}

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
            summary: gnomcode_core::redact::redact_chat_content(&summary),
            files_changed: None,
            target: target.to_owned(),
            needs_attention: false,
            attention: None,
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

/// Parses a stored RFC 3339 timestamp to epoch milliseconds so mixed offsets and fraction
/// lengths sort correctly. Unparseable values sort oldest.
fn ts_millis(ts: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(ts)
        .map(|d| d.timestamp_millis())
        .unwrap_or(i64::MIN)
}

/// Builds, filters, sorts, and paginates the unified activity feed.
pub(crate) fn build_activity_feed(
    events: &[ActivityFeedRow],
    sessions: &[ActivitySessionRow],
    approvals: &[gnomcode_core::approval::Approval],
    worktrees: &HashMap<String, crate::worktree_session::WorktreeRecord>,
    query: &ActivityFeedQuery,
) -> ActivityFeedResponse {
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
        let summary = gnomcode_core::redact::redact_chat_content(&a.summary);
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
        all.push(ActivityItem {
            id: format!("appr-{}", a.id),
            kind: "approval_waiting".to_owned(),
            timestamp: ts,
            agent: a.agent.clone(),
            session_id: a.session_id.clone(),
            session_title: title,
            worktree,
            project,
            summary: what.clone(),
            files_changed: None,
            target: "chat".to_owned(),
            needs_attention: true,
            attention: Some(ActivityAttention {
                what,
                why: format!("Tool `{}` requires your permission before running.", a.tool),
                next_step: "Open the chat to allow once or deny this request.".to_owned(),
            }),
        });
    }

    // 2. Activity event rows
    // Skipped entirely for the attention filter: history rows never need the user.
    if !query.needs_attention {
        all.extend(history_from_events(events, worktrees, &pending_sessions));
    }

    // 3. Session lifecycle rows
    all.extend(items_from_sessions(sessions, worktrees, &pending_sessions));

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
            if query.needs_attention && !item.needs_attention {
                return false;
            }
            true
        })
        .collect();

    // Sort newest first, deterministic tie-breaker by id descending.
    filtered.sort_by(|a, b| {
        ts_millis(&b.timestamp)
            .cmp(&ts_millis(&a.timestamp))
            .then_with(|| b.id.cmp(&a.id))
    });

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
    }
}

pub(super) async fn activity_feed_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Query(params): Query<ActivityFeedQuery>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let (events, sessions) = {
        let db = state.db.lock().await;
        let agent = params
            .agent
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("all"))
            .map(str::to_ascii_lowercase);
        let events = db
            .list_activity_feed_rows(500, agent.as_deref())
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let sessions = db
            .list_activity_sessions(200, agent.as_deref())
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        (events, sessions)
    };
    let approvals = crate::approvals::global().pending();
    let worktrees = crate::worktree_session::record_index(&crate::worktree_session::managed_root());
    let feed = build_activity_feed(&events, &sessions, &approvals, &worktrees, &params);
    Ok(Json(feed))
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

    fn sample_approval(id: &str, session: &str) -> gnomcode_core::approval::Approval {
        gnomcode_core::approval::Approval {
            id: id.to_owned(),
            agent: "claude-code".to_owned(),
            session_id: session.to_owned(),
            tool: "bash".to_owned(),
            summary: "Run cargo test".to_owned(),
            native_session_scope: None,
            created_at: 1_796_000_000,
            expires_at: 1_796_000_300,
            state: gnomcode_core::approval::State::Pending,
            decided_by: None,
        }
    }

    fn feed(
        events: &[ActivityFeedRow],
        sessions: &[ActivitySessionRow],
        approvals: &[gnomcode_core::approval::Approval],
        q: ActivityFeedQuery,
    ) -> ActivityFeedResponse {
        build_activity_feed(events, sessions, approvals, &HashMap::new(), &q)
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
            &ActivityFeedQuery {
                agent: Some("claude-code".to_owned()),
                ..Default::default()
            },
        );
        assert!(by_agent.items.iter().all(|i| i.agent == "claude-code"));
        assert!(!by_agent.items.is_empty());
    }
}

//! The agent graph: who did what in a chat, as nodes and edges, built only from stored history.
//!
//! One chat's graph reads every agent session the chat went through with the chat export's
//! reader (handoffs and model switches keep one conversation id), then splits each session into
//! turns (a person's message and everything the agent did until the next one) and the tool steps
//! of each turn. Subagent sessions hang under the turn that was running when they started.
//! Workers, orchestration plans, scheduled task runs, bot requests and Jira links come from the
//! daemon's saved state; requests waiting for the person come from the live approval queue.
//! Everything else is stored, so the graph is the same after a restart and after a handoff.
//! Every text leaves through [`noyce_core::redact`].
//!
//! Served by the remote command `agent_graph` (desktop app, website and phone):
//! `{type:"agent_graph", session_id}` for one chat, `{type:"agent_graph", scope:"all-active"}`
//! (optionally with `project`) for every active chat. `turns`, `steps` and `expand` page large
//! sessions; `revision` makes an unchanged graph a cheap `{unchanged:true}` answer.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{Hash as _, Hasher as _};
use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};
use noyce_core::approval::Approval;
use noyce_core::redact::{clean_user_message, redact_chat_content};
use noyce_core::{AgentId, ChatEvent, ChatRole, Session, SessionState};
use noyce_store::{Database, GraphMark};
use serde::Serialize;
use serde_json::{Value, json};
use tokio::sync::Mutex;

/// Turns shown per session before older ones fold into "Show earlier turns".
const CHAT_TURNS: usize = 12;
/// Tool steps shown per turn before older ones fold.
const CHAT_STEPS: usize = 8;
/// The all-active view shows less of each chat.
const ALL_TURNS: usize = 3;
const ALL_STEPS: usize = 4;
/// How many more turns or steps one press of "Show earlier" adds.
pub(crate) const EXPAND_STEP: usize = 40;
/// Events read for one chat, and for each chat of the all-active view (the newest are kept).
const CHAT_EVENTS: usize = 50_000;
const ALL_EVENTS: usize = 4_000;
/// Events read from a subagent's own session.
const SUBAGENT_EVENTS: usize = 500;
/// Sessions read for linking chains and subagents (every one a real history has).
const ALL_SESSIONS: usize = 1_000_000;
/// Chats in the all-active view.
const ALL_CHATS: usize = 30;
/// A chat counts as active for this long after its last event.
const ACTIVE_HOURS: i64 = 2;
/// The graph stops adding nodes past this; the answer says so.
const MAX_NODES: usize = 2_500;
/// Longest exact input and last output kept on a node.
const INPUT_CHARS: usize = 4_000;
const OUTPUT_CHARS: usize = 2_000;
/// A usage limit this close before a switch is shown as its reason.
const LIMIT_REASON_MINUTES: i64 = 30;

const NO_STEPS: &str = "This agent doesn't report its steps, so only its session shows.";
const NO_TOOL_STEPS: &str =
    "This agent reports its messages but not its tool steps, so turns show without steps.";
const NOTHING_YET: &str = "No steps recorded yet.";
const NO_RESULT: &str = "The agent's log keeps what each step was asked to do, not its result.";
const READ_FAILED: &str = "Could not read the agent graph from the local database. Wait a moment and try again. If it keeps failing, restart Noyce.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum NodeKind {
    Task,
    Chat,
    Session,
    Turn,
    Tool,
    Skill,
    Mcp,
    Permission,
    Subagent,
    Worker,
    /// Folded older turns or steps: "Show 40 earlier turns".
    More,
}

impl NodeKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Task => "task",
            Self::Chat => "chat",
            Self::Session => "session",
            Self::Turn => "turn",
            Self::Tool => "tool",
            Self::Skill => "skill",
            Self::Mcp => "mcp",
            Self::Permission => "permission",
            Self::Subagent => "subagent",
            Self::Worker => "worker",
            Self::More => "more",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Status {
    Working,
    NeedsYou,
    Error,
    Done,
}

impl Status {
    /// The status a parent shows for its children: anything waiting on the person first.
    fn rank(self) -> u8 {
        match self {
            Self::NeedsYou => 3,
            Self::Error => 2,
            Self::Working => 1,
            Self::Done => 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum EdgeKind {
    Flow,
    Handoff,
    Spawned,
    Waiting,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Link {
    /// `open_chat`, `open_graph`, `approve`, `open_diff` or `open_url`.
    pub kind: &'static str,
    pub label: String,
    pub target: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Expand {
    /// Send back in `expand` with a larger count to show more.
    pub key: String,
    /// Items folded away.
    pub hidden: usize,
    /// Items shown now.
    pub shown: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Node {
    pub id: String,
    pub kind: NodeKind,
    pub title: String,
    pub subtitle: String,
    pub status: Status,
    /// Column, left to right: task 0, chat 1, session 2, turn 3, step 4, subagent step 5.
    pub rank: u8,
    /// The node this one hangs under, for the tree list and keyboard moves.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The chat this node belongs to, as the app opens it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chat_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    /// Exact input, redacted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input: Option<String>,
    /// What it did last, redacted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    /// Plain-words note about what this node cannot show.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approval_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expand: Option<Expand>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<Link>,
}

impl Node {
    fn new(id: String, kind: NodeKind, rank: u8, title: String, status: Status) -> Self {
        Self {
            id,
            kind,
            title,
            subtitle: String::new(),
            status,
            rank,
            parent: None,
            agent: None,
            model: None,
            chat_id: None,
            started_at: None,
            updated_at: None,
            input: None,
            output: None,
            note: None,
            approval_id: None,
            expand: None,
            links: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Edge {
    pub from: String,
    pub to: String,
    pub kind: EdgeKind,
    /// For a handoff: when the chat switched agents.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    /// For a handoff: why, when Noyce recorded it (`limit reached`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Default, Serialize)]
pub(crate) struct Graph {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    /// True when the node cap stopped the graph early.
    pub truncated: bool,
    /// Active chats left out of the all-active view.
    pub more_chats: usize,
    #[serde(skip)]
    ids: HashSet<String>,
}

impl Graph {
    /// Adds a node; false (and nothing added) past [`MAX_NODES`] or for a repeated id.
    fn add(&mut self, node: Node) -> bool {
        if self.nodes.len() >= MAX_NODES {
            self.truncated = true;
            return false;
        }
        if !self.ids.insert(node.id.clone()) {
            return false;
        }
        self.nodes.push(node);
        true
    }

    fn edge(&mut self, from: &str, to: &str, kind: EdgeKind) {
        if self.ids.contains(from) && self.ids.contains(to) {
            self.edges.push(Edge {
                from: from.to_owned(),
                to: to.to_owned(),
                kind,
                at: None,
                reason: None,
            });
        }
    }

    fn node_mut(&mut self, id: &str) -> Option<&mut Node> {
        self.nodes.iter_mut().rev().find(|node| node.id == id)
    }

    pub(crate) fn counts(&self) -> BTreeMap<&'static str, usize> {
        let mut counts = BTreeMap::new();
        for node in &self.nodes {
            *counts.entry(node.kind.as_str()).or_insert(0) += 1;
        }
        counts
    }
}

/// Paging for one build.
#[derive(Debug, Clone)]
pub(crate) struct Options {
    pub turns: usize,
    pub steps: usize,
    /// Expand key to how many items to show there.
    pub expand: HashMap<String, usize>,
    pub max_events: usize,
}

impl Options {
    pub(crate) fn chat() -> Self {
        Self {
            turns: CHAT_TURNS,
            steps: CHAT_STEPS,
            expand: HashMap::new(),
            max_events: CHAT_EVENTS,
        }
    }

    pub(crate) fn all() -> Self {
        Self {
            turns: ALL_TURNS,
            steps: ALL_STEPS,
            expand: HashMap::new(),
            max_events: ALL_EVENTS,
        }
    }

    fn shown(&self, key: &str, default: usize) -> usize {
        self.expand.get(key).copied().unwrap_or(default).max(1)
    }
}

/// Everything the graph reads besides chat history: live hosts, waiting approvals and the
/// daemon's saved workers, plans, runs, bot requests and Jira links.
#[derive(Default)]
pub(crate) struct Context {
    pub sessions: Vec<Session>,
    pub hosted: Vec<noyce_pty::SessionRecord>,
    pub approvals: Vec<Approval>,
    pub workers: Vec<crate::workers::Worker>,
    pub plans: Vec<crate::orchestration::OrchestrationPlan>,
    pub runs: Vec<crate::automation_runs::AutomationRun>,
    pub bots: Vec<crate::bots::BotTask>,
    pub jira: BTreeMap<String, crate::jira::JiraSessionLink>,
    pub now: DateTime<Utc>,
}

fn pref<T: serde::de::DeserializeOwned + Default>(db: &Database, key: &str) -> T {
    db.conn_query_pref(key)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

impl Context {
    /// Reads the saved state. Approvals and hosts are passed in: they live outside the database.
    pub(crate) fn load(
        db: &Database,
        hosted: Vec<noyce_pty::SessionRecord>,
        approvals: Vec<Approval>,
        now: DateTime<Utc>,
    ) -> Result<Self, noyce_store::Error> {
        Ok(Self {
            sessions: db.list_active_sessions(ALL_SESSIONS)?,
            hosted,
            approvals: approvals
                .into_iter()
                .filter(|approval| approval.state == noyce_core::approval::State::Pending)
                .collect(),
            workers: pref(db, "agent_workers"),
            plans: pref(db, "orchestration_plans"),
            runs: crate::automation_runs::load(db).unwrap_or_default(),
            bots: crate::bots::load_json(db, crate::bots::INBOX_KEY).unwrap_or_default(),
            jira: pref(db, "jira_session_links"),
            now,
        })
    }

    fn session(&self, id: &str) -> Option<&Session> {
        self.sessions.iter().find(|session| session.id == id)
    }

    /// The composite session id an approval belongs to.
    fn approval_session(approval: &Approval) -> String {
        let agent = noyce_core::canonical_agent(&approval.agent);
        if approval.session_id.starts_with(&format!("{agent}:")) {
            approval.session_id.clone()
        } else {
            noyce_pty::compose_native_id(agent, &approval.session_id)
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Text helpers

fn one_line(text: &str, max: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    cap(&flat, max)
}

fn cap(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('\u{2026}');
    out
}

fn clean(text: &str, max: usize) -> Option<String> {
    let text = redact_chat_content(text.trim());
    (!text.trim().is_empty()).then(|| cap(text.trim(), max))
}

fn stamp(at: DateTime<Utc>) -> String {
    at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

fn parse_time(raw: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(raw)
        .ok()
        .map(|at| at.with_timezone(&Utc))
}

fn agent_title(agent: &str, model: Option<&str>) -> String {
    let base = crate::chat_export::agent_label(agent.split(':').next().unwrap_or(agent));
    match model.map(str::trim).filter(|model| !model.is_empty()) {
        Some(model) => format!("{base} · {}", redact_chat_content(model)),
        None => base,
    }
}

fn state_status(state: SessionState) -> Status {
    match state {
        SessionState::Thinking | SessionState::Tool => Status::Working,
        SessionState::AwaitingApproval => Status::NeedsYou,
        SessionState::Error => Status::Error,
        SessionState::Idle | SessionState::Ended => Status::Done,
    }
}

fn worst(statuses: impl IntoIterator<Item = Status>) -> Status {
    statuses
        .into_iter()
        .max_by_key(|status| status.rank())
        .unwrap_or(Status::Done)
}

/// Which kind of step a tool call is, by its name.
fn step_kind(tool: &str) -> NodeKind {
    let lower = tool.to_ascii_lowercase();
    if lower == "skill" || lower.starts_with("skill:") {
        NodeKind::Skill
    } else if lower.starts_with("mcp__") || lower.starts_with("mcp:") || lower.starts_with("mcp_") {
        NodeKind::Mcp
    } else {
        NodeKind::Tool
    }
}

/// A readable name for a tool step: `mcp__github__create_issue` reads `github: create_issue`.
fn step_title(tool: &str, input: &str) -> String {
    let kind = step_kind(tool);
    if kind == NodeKind::Mcp {
        let rest = tool
            .trim_start_matches("mcp__")
            .trim_start_matches("mcp:")
            .trim_start_matches("mcp_");
        return match rest.split_once("__") {
            Some((server, name)) => format!("{server}: {name}"),
            None => rest.to_owned(),
        };
    }
    if kind == NodeKind::Skill {
        let name = one_line(input, 60);
        return if name.is_empty() {
            "Skill".to_owned()
        } else {
            format!("Skill: {name}")
        };
    }
    tool.to_owned()
}

/// Tools that change files: their step offers Open diff.
fn edits_files(tool: &str) -> bool {
    matches!(
        tool.to_ascii_lowercase().as_str(),
        "edit"
            | "write"
            | "multiedit"
            | "notebookedit"
            | "apply_patch"
            | "edit_file"
            | "write_file"
            | "write_to_file"
            | "replace_file_content"
            | "multi_replace_file_content"
            | "create_file"
    )
}

fn is_thought(event: &ChatEvent) -> bool {
    event.role == ChatRole::System && event.status.as_deref() == Some("thinking")
}

// ---------------------------------------------------------------------------------------------
// Turns

/// One turn: the person's message (absent when the agent carried on by itself, as after a
/// handoff) and everything until the next message.
struct Turn<'a> {
    prompt: Option<&'a ChatEvent>,
    events: Vec<&'a ChatEvent>,
}

impl Turn<'_> {
    fn start(&self) -> Option<DateTime<Utc>> {
        self.prompt
            .map(|event| event.created_at)
            .or_else(|| self.events.first().map(|event| event.created_at))
    }

    fn end(&self) -> Option<DateTime<Utc>> {
        self.events
            .last()
            .map(|event| event.created_at)
            .or_else(|| self.prompt.map(|event| event.created_at))
    }

    fn key(&self) -> &str {
        self.prompt
            .or_else(|| self.events.first().copied())
            .map_or("", |event| event.event_id.as_str())
    }

    fn tools(&self) -> Vec<&ChatEvent> {
        self.events
            .iter()
            .copied()
            .filter(|event| {
                event.role == ChatRole::Tool && event.tool_name.as_deref() != Some("image")
            })
            .collect()
    }

    fn reply(&self) -> Option<&ChatEvent> {
        self.events
            .iter()
            .rev()
            .copied()
            .find(|event| event.role == ChatRole::Assistant && !event.content.trim().is_empty())
    }
}

fn split_turns<'a>(events: &[&'a ChatEvent]) -> Vec<Turn<'a>> {
    let mut turns: Vec<Turn<'a>> = Vec::new();
    for event in events {
        let starts_turn =
            event.role == ChatRole::User && !clean_user_message(&event.content).trim().is_empty();
        if starts_turn {
            turns.push(Turn {
                prompt: Some(event),
                events: Vec::new(),
            });
            continue;
        }
        // Noyce's own notes and empty user entries are not steps of a turn.
        if event.role == ChatRole::User || (event.role == ChatRole::System && !is_thought(event)) {
            continue;
        }
        if turns.is_empty() {
            turns.push(Turn {
                prompt: None,
                events: Vec::new(),
            });
        }
        if let Some(turn) = turns.last_mut() {
            turn.events.push(event);
        }
    }
    turns
}

fn marks_between<'a>(
    marks: &'a [GraphMark],
    session: &str,
    from: Option<DateTime<Utc>>,
    to: Option<DateTime<Utc>>,
) -> impl Iterator<Item = &'a GraphMark> + 'a {
    let session = session.to_owned();
    marks.iter().filter(move |mark| {
        mark.session_id == session
            && parse_time(&mark.timestamp).is_some_and(|at| {
                from.is_none_or(|from| at >= from - Duration::seconds(1))
                    && to.is_none_or(|to| at < to)
            })
    })
}

fn mark_text(mark: &GraphMark) -> String {
    let summary = mark
        .summary
        .as_deref()
        .map(redact_chat_content)
        .filter(|summary| !summary.trim().is_empty());
    match (mark.kind.as_str(), summary) {
        ("rate_limited", Some(summary)) => format!("Usage limit reached: {summary}"),
        ("rate_limited", None) => "Usage limit reached".to_owned(),
        (_, Some(summary)) => summary,
        _ => "The agent reported an error".to_owned(),
    }
}

// ---------------------------------------------------------------------------------------------
// One chat

/// One agent session in a chat's chain.
struct Member {
    id: String,
    agent: String,
    model: Option<String>,
    state: Option<SessionState>,
    started_at: Option<DateTime<Utc>>,
    last_at: Option<DateTime<Utc>>,
}

/// What hangs a chat under a root other than its own task node (the all-active view links a
/// plan's workers to their chats).
#[derive(Clone)]
pub(crate) struct Parent {
    pub id: String,
}

/// Every id a chat goes by, for matching workers, runs and links saved under any of them.
fn chat_ids(db: &Database, root: &str, chain: &[Member]) -> HashSet<String> {
    let mut ids: HashSet<String> = db
        .conversation_member_ids(root)
        .unwrap_or_default()
        .into_iter()
        .collect();
    ids.insert(root.to_owned());
    ids.extend(chain.iter().map(|member| member.id.clone()));
    ids
}

fn chain_of(
    db: &Database,
    ctx: &Context,
    root: &str,
    native: &str,
    events: &[ChatEvent],
) -> Vec<Member> {
    let mut order: Vec<String> = Vec::new();
    let members = db.conversation_members(root).unwrap_or_default();
    for member in &members {
        let id = member
            .native_id
            .clone()
            .unwrap_or_else(|| member.host_id.clone());
        if !order.contains(&id) {
            order.push(id);
        }
    }
    for event in events {
        if !order.contains(&event.session_id)
            && !members
                .iter()
                .any(|member| member.host_id == event.session_id)
        {
            order.push(event.session_id.clone());
        }
    }
    if order.is_empty() {
        order.push(native.to_owned());
    }
    order
        .into_iter()
        .map(|id| {
            let first = events.iter().find(|event| event.session_id == id);
            let last = events.iter().rev().find(|event| event.session_id == id);
            if let Some(session) = ctx.session(&id) {
                return Member {
                    agent: session.agent.as_str().to_owned(),
                    model: session.model.clone(),
                    state: Some(session.state),
                    started_at: Some(session.started_at),
                    last_at: Some(session.last_event_at),
                    id,
                };
            }
            let host = members
                .iter()
                .find(|member| member.native_id.as_deref() == Some(&id) || member.host_id == id)
                .map_or(id.as_str(), |member| member.host_id.as_str());
            if let Some(record) = ctx.hosted.iter().find(|record| record.session_id == host) {
                return Member {
                    agent: noyce_core::canonical_agent(&record.agent).to_owned(),
                    model: record.model.clone(),
                    state: None,
                    started_at: parse_time(&record.started_at),
                    last_at: last.map(|event| event.created_at),
                    id,
                };
            }
            let launch = db.conversation_launch(host).ok().flatten();
            Member {
                agent: launch.as_ref().map_or_else(
                    || id.split(':').next().unwrap_or("agent").to_owned(),
                    |launch| noyce_core::canonical_agent(&launch.agent).to_owned(),
                ),
                model: launch.and_then(|launch| launch.model),
                state: None,
                started_at: first.map(|event| event.created_at),
                last_at: last.map(|event| event.created_at),
                id,
            }
        })
        .collect()
}

/// Builds one chat into `graph`. Returns the chat node id.
///
/// # Errors
/// Returns a store error when history cannot be read.
pub(crate) fn build_chat(
    db: &Database,
    ctx: &Context,
    requested: &str,
    options: &Options,
    parent: Option<&Parent>,
    graph: &mut Graph,
) -> Result<Option<String>, noyce_store::Error> {
    let collected = crate::chat_export::collect_from(
        db,
        requested,
        &ctx.hosted,
        &ctx.sessions,
        options.max_events,
    )?;
    let root = collected.root.clone();
    let native = crate::remote::conversation_session_id(requested, &ctx.sessions, &ctx.hosted);
    let chain = chain_of(db, ctx, &root, &native, &collected.events);
    let ids = chat_ids(db, &root, &chain);
    let chain_ids: Vec<String> = chain.iter().map(|member| member.id.clone()).collect();
    let children: Vec<&Session> = ctx
        .sessions
        .iter()
        .filter(|session| {
            session
                .parent_session_id
                .as_ref()
                .is_some_and(|parent| chain_ids.contains(parent))
        })
        .collect();
    let mut mark_ids = chain_ids.clone();
    mark_ids.extend(children.iter().map(|session| session.id.clone()));
    let marks = db.graph_marks(&mark_ids, 5_000)?;
    let approvals: Vec<&Approval> = ctx
        .approvals
        .iter()
        .filter(|approval| {
            let session = Context::approval_session(approval);
            ids.contains(&session) || ids.contains(&approval.session_id)
        })
        .collect();

    // The chat.
    let chat_id = format!("chat:{root}");
    let mut chat = Node::new(
        chat_id.clone(),
        NodeKind::Chat,
        1,
        cap(&redact_chat_content(&collected.title), 120),
        Status::Done,
    );
    chat.chat_id = Some(root.clone());
    chat.subtitle = collected
        .folder
        .as_deref()
        .and_then(|folder| folder.rsplit(['/', '\\']).find(|part| !part.is_empty()))
        .map(redact_chat_content)
        .unwrap_or_default();
    chat.started_at = collected
        .events
        .first()
        .map(|event| stamp(event.created_at));
    chat.updated_at = collected.events.last().map(|event| stamp(event.created_at));
    chat.links.push(Link {
        kind: "open_chat",
        label: "Open chat".to_owned(),
        target: root.clone(),
    });
    chat.links.push(Link {
        kind: "open_diff",
        label: "Open changes".to_owned(),
        target: root.clone(),
    });
    if collected.older_unread {
        chat.note = Some(format!(
            "This chat is very long, so only its newest {} messages are read.",
            group_digits(options.max_events)
        ));
    }
    if !graph.add(chat) {
        return Ok(None);
    }

    // What started it.
    let task_id = match parent {
        Some(parent) => Some(parent.id.clone()),
        None => add_task(graph, ctx, &root, &ids, &collected.events),
    };
    if let Some(task) = &task_id {
        graph.edge(task, &chat_id, EdgeKind::Flow);
        if let Some(node) = graph.node_mut(&chat_id) {
            node.parent = Some(task.clone());
        }
    }
    let mut pr_links: Vec<Link> = Vec::new();
    for (key, link) in &ctx.jira {
        if ids.contains(key)
            && let Some(url) = link.pr_url.as_deref().filter(|url| url.starts_with("http"))
        {
            pr_links.push(Link {
                kind: "open_url",
                label: "Open pull request".to_owned(),
                target: url.to_owned(),
            });
        }
    }

    // Each agent session, in order, chained by handoffs.
    let mut last_status = Status::Done;
    let mut child_working = false;
    let mut previous: Option<(String, &Member)> = None;
    let mut subagent_ordinal = 0usize;
    for (index, member) in chain.iter().enumerate() {
        let last_member = index + 1 == chain.len();
        let events: Vec<&ChatEvent> = collected
            .events
            .iter()
            .filter(|event| event.session_id == member.id)
            .collect();
        let session_approvals: Vec<&Approval> = approvals
            .iter()
            .copied()
            .filter(|approval| {
                let session = Context::approval_session(approval);
                session == member.id || (last_member && !chain_ids.contains(&session))
            })
            .collect();
        let mut status = member.state.map_or(Status::Done, state_status);
        if !last_member && status != Status::Error {
            status = Status::Done;
        }
        if !session_approvals.is_empty() {
            status = Status::NeedsYou;
        }
        let session_id = format!("session:{}", member.id);
        let mut node = Node::new(
            session_id.clone(),
            NodeKind::Session,
            2,
            agent_title(&member.agent, member.model.as_deref()),
            status,
        );
        node.parent = Some(chat_id.clone());
        node.agent = Some(member.agent.clone());
        node.model = member.model.as_deref().map(redact_chat_content);
        node.chat_id = Some(root.clone());
        node.started_at = member
            .started_at
            .or_else(|| events.first().map(|event| event.created_at))
            .map(stamp);
        node.updated_at = member
            .last_at
            .or_else(|| events.last().map(|event| event.created_at))
            .map(stamp);
        let generic =
            member.agent == AgentId::GenericCli.as_str() || member.agent.starts_with("generic-cli");
        let turns = if generic {
            Vec::new()
        } else {
            split_turns(&events)
        };
        let has_tools = turns.iter().any(|turn| !turn.tools().is_empty());
        node.note = if generic {
            Some(NO_STEPS.to_owned())
        } else if turns.is_empty() {
            Some(NOTHING_YET.to_owned())
        } else if member.agent == AgentId::OpenCode.as_str() && !has_tools {
            Some(NO_TOOL_STEPS.to_owned())
        } else {
            None
        };
        node.subtitle = match turns.len() {
            0 => String::new(),
            1 => "1 turn".to_owned(),
            n => format!("{n} turns"),
        };
        node.output = turns
            .last()
            .and_then(Turn::reply)
            .and_then(|reply| clean(&reply.content, OUTPUT_CHARS));
        if index == 0 {
            node.input = collected
                .events
                .iter()
                .find(|event| {
                    event.role == ChatRole::User
                        && !clean_user_message(&event.content).trim().is_empty()
                })
                .and_then(|event| clean(&clean_user_message(&event.content), INPUT_CHARS));
        }
        node.links.push(Link {
            kind: "open_chat",
            label: "Open chat".to_owned(),
            target: root.clone(),
        });
        if !graph.add(node) {
            break;
        }
        match &previous {
            Some((from, before)) => {
                let (at, reason) = switch_of(&collected.events, before, member, &marks);
                graph.edge(from, &session_id, EdgeKind::Handoff);
                if let Some(edge) = graph.edges.last_mut()
                    && edge.kind == EdgeKind::Handoff
                    && edge.to == session_id
                {
                    edge.at = at.map(stamp);
                    edge.reason = reason;
                }
            }
            None => graph.edge(&chat_id, &session_id, EdgeKind::Flow),
        }

        let working = last_member && status == Status::Working;
        let tool_state = member.state == Some(SessionState::Tool);
        let turn_ids = add_turns(
            graph,
            options,
            &root,
            &session_id,
            &member.id,
            &turns,
            &marks,
            working,
            tool_state,
        );

        // Requests waiting for the person, under the turn that is waiting.
        let waiting_parent = turn_ids
            .last()
            .map_or(session_id.clone(), |(id, _, _)| id.clone());
        for approval in &session_approvals {
            add_permission(graph, approval, &waiting_parent, &root, 4);
        }
        if !session_approvals.is_empty()
            && let Some((turn, _, _)) = turn_ids.last()
            && let Some(node) = graph.node_mut(turn)
        {
            node.status = Status::NeedsYou;
        }

        // Subagents, under the turn that was running when each started.
        for child in children
            .iter()
            .filter(|child| child.parent_session_id.as_deref() == Some(member.id.as_str()))
        {
            subagent_ordinal += 1;
            let under = turn_ids
                .iter()
                .rev()
                .find(|(_, start, _)| start.is_some_and(|start| start <= child.started_at))
                .or_else(|| turn_ids.first())
                .map_or(session_id.clone(), |(id, _, _)| id.clone());
            let child_status =
                add_subagent(db, graph, options, child, subagent_ordinal, &under, &marks)?;
            child_working |= last_member && child_status == Status::Working;
        }
        if member.state == Some(SessionState::Error)
            && let Some(mark) = marks
                .iter()
                .rev()
                .find(|mark| mark.session_id == member.id && mark.kind != "approval_wait")
            && let Some(node) = graph.node_mut(&session_id)
        {
            node.output = Some(mark_text(mark));
        }
        last_status = status;
        previous = Some((session_id, member));
    }

    // Workers this chat started.
    for worker in ctx
        .workers
        .iter()
        .filter(|worker| ids.contains(&worker.lead_id))
    {
        add_worker(graph, worker, &chat_id);
        if let Some(url) = worker
            .pr_url
            .as_deref()
            .filter(|url| url.starts_with("http"))
        {
            pr_links.push(Link {
                kind: "open_url",
                label: worker.pr_number.map_or_else(
                    || "Open pull request".to_owned(),
                    |n| format!("Open PR #{n}"),
                ),
                target: url.to_owned(),
            });
        }
    }

    let approvals_waiting = !approvals.is_empty();
    if let Some(node) = graph.node_mut(&chat_id) {
        node.status = if approvals_waiting {
            Status::NeedsYou
        } else if child_working && last_status == Status::Done {
            Status::Working
        } else {
            last_status
        };
        node.links.extend(pr_links);
        node.links.dedup();
    }
    if let Some(task) = task_id
        && parent.is_none()
        && let Some(chat_status) = graph.node_mut(&chat_id).map(|node| node.status)
        && let Some(node) = graph.node_mut(&task)
        && node.status != Status::Error
    {
        node.status = worst([node.status, chat_status]);
    }
    Ok(Some(chat_id))
}

fn group_digits(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// When and why the chat moved from `before` to `after`: Noyce's own switch note on the earlier
/// session when there is one, else the first event of the later session. A usage limit reached
/// shortly before is the reason; no reason is made up.
fn switch_of(
    events: &[ChatEvent],
    before: &Member,
    after: &Member,
    marks: &[GraphMark],
) -> (Option<DateTime<Utc>>, Option<String>) {
    let note = events.iter().rev().find(|event| {
        event.session_id == before.id
            && event.role == ChatRole::System
            && event.status.as_deref() == Some("model_changed")
            && event.event_id.starts_with("handoff:")
    });
    let at = note
        .map(|event| event.created_at)
        .or_else(|| {
            events
                .iter()
                .find(|event| event.session_id == after.id)
                .map(|event| event.created_at)
        })
        .or(after.started_at);
    let limit = at.is_some_and(|at| {
        marks.iter().any(|mark| {
            mark.session_id == before.id
                && mark.kind == "rate_limited"
                && parse_time(&mark.timestamp).is_some_and(|when| {
                    when <= at + Duration::minutes(1)
                        && when >= at - Duration::minutes(LIMIT_REASON_MINUTES)
                })
        })
    });
    (at, limit.then(|| "limit reached".to_owned()))
}

/// The task a chat started from: a scheduled task run, a bot request, a Jira issue, a worker or
/// plan task, else the person's first message.
fn add_task(
    graph: &mut Graph,
    ctx: &Context,
    root: &str,
    ids: &HashSet<String>,
    events: &[ChatEvent],
) -> Option<String> {
    let run = ctx.runs.iter().find(|run| {
        ids.contains(&run.session_id) || run.native_id.as_ref().is_some_and(|id| ids.contains(id))
    });
    let mut node = if let Some(run) = run {
        let bot = (run.request.source == "bot")
            .then(|| {
                ctx.bots
                    .iter()
                    .find(|task| task.run_id.as_deref() == Some(run.id.as_str()))
            })
            .flatten();
        let status = match run.status {
            crate::automation_runs::RunStatus::AwaitingApproval => Status::NeedsYou,
            crate::automation_runs::RunStatus::Failed => Status::Error,
            crate::automation_runs::RunStatus::Completed
            | crate::automation_runs::RunStatus::Stopped => Status::Done,
            _ if run.needs_you.is_some() => Status::NeedsYou,
            _ => Status::Working,
        };
        let mut node = if let Some(bot) = bot {
            let place = match bot.connector {
                crate::bots::ConnectorKind::Github => "GitHub",
                crate::bots::ConnectorKind::Linear => "Linear",
                crate::bots::ConnectorKind::Slack => "Slack",
                crate::bots::ConnectorKind::Discord => "Discord",
            };
            let mut node = Node::new(
                format!("task:bot:{}", bot.id),
                NodeKind::Task,
                0,
                format!("{place} request"),
                status,
            );
            node.subtitle = one_line(&redact_chat_content(&bot.untrusted_summary), 90);
            node.input = clean(
                if bot.untrusted_text.trim().is_empty() {
                    &bot.untrusted_summary
                } else {
                    &bot.untrusted_text
                },
                INPUT_CHARS,
            );
            node.output = bot
                .answer
                .as_deref()
                .and_then(|answer| clean(answer, OUTPUT_CHARS))
                .or_else(|| {
                    bot.last_error
                        .as_deref()
                        .and_then(|e| clean(e, OUTPUT_CHARS))
                });
            node
        } else {
            let mut node = Node::new(
                format!("task:run:{}", run.id),
                NodeKind::Task,
                0,
                "Scheduled task".to_owned(),
                status,
            );
            node.subtitle = one_line(&redact_chat_content(&run.request.name), 90);
            node.input = clean(&run.request.prompt, INPUT_CHARS);
            node.output = run
                .error
                .as_deref()
                .or(run.needs_you.as_deref())
                .or(run.output.as_deref())
                .and_then(|text| clean(text, OUTPUT_CHARS));
            node
        };
        node.started_at = run
            .started_at
            .clone()
            .or_else(|| Some(run.created_at.clone()));
        node.updated_at = run
            .finished_at
            .clone()
            .or_else(|| Some(run.updated_at.clone()));
        if let Some(approval) = run.approval_id.as_deref()
            && run.status == crate::automation_runs::RunStatus::AwaitingApproval
        {
            node.approval_id = Some(approval.to_owned());
        }
        node
    } else if let Some(link) = ctx
        .jira
        .iter()
        .find(|(key, _)| ids.contains(*key))
        .map(|(_, link)| link)
    {
        let mut node = Node::new(
            format!("task:jira:{}:{root}", link.key),
            NodeKind::Task,
            0,
            format!("Jira {}", redact_chat_content(&link.key)),
            Status::Done,
        );
        node.subtitle = one_line(&redact_chat_content(&link.summary), 90);
        node.input = clean(&link.summary, INPUT_CHARS);
        node.output = clean(&format!("Status: {}", link.status), OUTPUT_CHARS);
        if link.url.starts_with("http") {
            node.links.push(Link {
                kind: "open_url",
                label: "Open issue".to_owned(),
                target: link.url.clone(),
            });
        }
        node
    } else if let Some(worker) = ctx
        .workers
        .iter()
        .find(|worker| ids.contains(&worker.session_id))
    {
        let mut node = Node::new(
            format!("task:worker:{}", worker.id),
            NodeKind::Task,
            0,
            "Worker task".to_owned(),
            Status::Done,
        );
        node.subtitle = one_line(&redact_chat_content(&worker.task), 90);
        node.input = clean(&worker.task, INPUT_CHARS);
        node.links.push(Link {
            kind: "open_chat",
            label: "Open the chat that started it".to_owned(),
            target: worker.lead_id.clone(),
        });
        node
    } else if let Some((plan, step)) = ctx.plans.iter().find_map(|plan| {
        plan.workers
            .iter()
            .find(|step| step.session_id.as_ref().is_some_and(|id| ids.contains(id)))
            .map(|step| (plan, step))
    }) {
        let mut node = Node::new(
            format!("task:plan:{}:{}", plan.id, step.id),
            NodeKind::Task,
            0,
            format!("Plan: {}", one_line(&redact_chat_content(&plan.title), 60)),
            Status::Done,
        );
        node.subtitle = one_line(&redact_chat_content(&step.label), 90);
        node.input = clean(&step.prompt, INPUT_CHARS);
        node
    } else {
        let first = events.iter().find(|event| {
            event.role == ChatRole::User && !clean_user_message(&event.content).trim().is_empty()
        })?;
        let text = clean_user_message(&first.content);
        let mut node = Node::new(
            format!("task:prompt:{root}"),
            NodeKind::Task,
            0,
            "Your request".to_owned(),
            Status::Done,
        );
        node.subtitle = one_line(&redact_chat_content(&text), 90);
        node.input = clean(&text, INPUT_CHARS);
        node.started_at = Some(stamp(first.created_at));
        node
    };
    let id = node.id.clone();
    node.chat_id = Some(root.to_owned());
    graph.add(node).then_some(id)
}

/// A shown turn's node id with when it started and ended.
type TurnSpan = (String, Option<DateTime<Utc>>, Option<DateTime<Utc>>);

/// Adds a session's turns (newest kept, older folded) and their steps. Returns each shown
/// turn's id with its start and end.
#[allow(clippy::too_many_arguments)]
fn add_turns(
    graph: &mut Graph,
    options: &Options,
    chat: &str,
    session_node: &str,
    session: &str,
    turns: &[Turn<'_>],
    marks: &[GraphMark],
    working: bool,
    tool_state: bool,
) -> Vec<TurnSpan> {
    let shown = options.shown(session_node, options.turns).min(turns.len());
    let hidden = turns.len() - shown;
    if hidden > 0 {
        let mut more = Node::new(
            format!("more:{session_node}"),
            NodeKind::More,
            3,
            format!(
                "{hidden} earlier {}",
                if hidden == 1 { "turn" } else { "turns" }
            ),
            Status::Done,
        );
        more.parent = Some(session_node.to_owned());
        more.chat_id = Some(chat.to_owned());
        more.expand = Some(Expand {
            key: session_node.to_owned(),
            hidden,
            shown,
        });
        if graph.add(more) {
            graph.edge(
                session_node,
                &format!("more:{session_node}"),
                EdgeKind::Flow,
            );
        }
    }
    let mut out = Vec::new();
    for (index, turn) in turns.iter().enumerate().skip(hidden) {
        let last = index + 1 == turns.len();
        let next_start = turns.get(index + 1).and_then(Turn::start);
        let errors: Vec<&GraphMark> = marks_between(marks, session, turn.start(), next_start)
            .filter(|mark| mark.kind != "approval_wait")
            .collect();
        let status = if last && working {
            Status::Working
        } else if !errors.is_empty() {
            Status::Error
        } else {
            Status::Done
        };
        let id = format!("turn:{}:{}", session, turn.key());
        let mut node = Node::new(
            id.clone(),
            NodeKind::Turn,
            3,
            format!("Turn {}", index + 1),
            status,
        );
        node.parent = Some(session_node.to_owned());
        node.chat_id = Some(chat.to_owned());
        let prompt = turn
            .prompt
            .map(|prompt| clean_user_message(&prompt.content))
            .filter(|text| !text.trim().is_empty());
        node.subtitle = match &prompt {
            Some(text) => one_line(&redact_chat_content(text), 90),
            None => "Carried on without a new message".to_owned(),
        };
        node.input = prompt.as_deref().and_then(|text| clean(text, INPUT_CHARS));
        node.output = errors.last().map(|mark| mark_text(mark)).or_else(|| {
            turn.reply()
                .and_then(|reply| clean(&reply.content, OUTPUT_CHARS))
        });
        node.started_at = turn.start().map(stamp);
        node.updated_at = turn.end().map(stamp);
        if !graph.add(node) {
            break;
        }
        graph.edge(session_node, &id, EdgeKind::Flow);
        out.push((id.clone(), turn.start(), turn.end()));

        let tools = turn.tools();
        add_steps(
            graph,
            options,
            chat,
            &id,
            session,
            &tools,
            next_start,
            marks,
            4,
            last && working && tool_state,
        );
    }
    out
}

/// Adds tool steps under `parent` (newest kept, older folded).
#[allow(clippy::too_many_arguments)]
fn add_steps(
    graph: &mut Graph,
    options: &Options,
    chat: &str,
    parent: &str,
    session: &str,
    tools: &[&ChatEvent],
    end: Option<DateTime<Utc>>,
    marks: &[GraphMark],
    rank: u8,
    last_running: bool,
) {
    let shown = options.shown(parent, options.steps).min(tools.len());
    let hidden = tools.len() - shown;
    if hidden > 0 {
        let more_id = format!("more:{parent}");
        let mut more = Node::new(
            more_id.clone(),
            NodeKind::More,
            rank,
            format!(
                "{hidden} earlier {}",
                if hidden == 1 { "step" } else { "steps" }
            ),
            Status::Done,
        );
        more.parent = Some(parent.to_owned());
        more.chat_id = Some(chat.to_owned());
        more.expand = Some(Expand {
            key: parent.to_owned(),
            hidden,
            shown,
        });
        if graph.add(more) {
            graph.edge(parent, &more_id, EdgeKind::Flow);
        }
    }
    for (index, tool) in tools.iter().enumerate().skip(hidden) {
        let name = tool.tool_name.as_deref().unwrap_or("tool");
        let input = redact_chat_content(tool.content.trim());
        let next = tools.get(index + 1).map(|next| next.created_at).or(end);
        let error = marks_between(marks, session, Some(tool.created_at), next)
            .find(|mark| mark.kind == "error" && mark.tool_name.as_deref() == Some(name));
        let status = if error.is_some() {
            Status::Error
        } else if last_running && index + 1 == tools.len() {
            Status::Working
        } else {
            Status::Done
        };
        let kind = step_kind(name);
        let id = format!("step:{}", tool.event_id);
        let mut node = Node::new(
            id.clone(),
            kind,
            rank,
            cap(&step_title(name, &input), 80),
            status,
        );
        node.parent = Some(parent.to_owned());
        node.chat_id = Some(chat.to_owned());
        node.subtitle = if kind == NodeKind::Skill {
            name.to_owned()
        } else {
            one_line(&input, 90)
        };
        node.input = (!input.trim().is_empty()).then(|| cap(&input, INPUT_CHARS));
        node.output = error.map(mark_text);
        if node.output.is_none() {
            node.note = Some(NO_RESULT.to_owned());
        }
        node.started_at = Some(stamp(tool.created_at));
        if edits_files(name) {
            node.links.push(Link {
                kind: "open_diff",
                label: "Open diff".to_owned(),
                target: chat.to_owned(),
            });
        }
        if !graph.add(node) {
            return;
        }
        graph.edge(parent, &id, EdgeKind::Flow);
    }
}

fn add_permission(graph: &mut Graph, approval: &Approval, parent: &str, chat: &str, rank: u8) {
    let id = format!("permission:{}", approval.id);
    let handoff = approval.tool == "handoff_proposal";
    let title = if handoff {
        "Handoff proposal".to_owned()
    } else if approval.tool == "scheduled_prompt" {
        "Run this scheduled task?".to_owned()
    } else {
        format!(
            "Permission: {}",
            cap(&redact_chat_content(&approval.tool), 60)
        )
    };
    let mut node = Node::new(
        id.clone(),
        NodeKind::Permission,
        rank,
        title,
        Status::NeedsYou,
    );
    node.parent = Some(parent.to_owned());
    node.chat_id = Some(chat.to_owned());
    let summary = redact_chat_content(&approval.summary);
    node.subtitle = one_line(&summary, 90);
    node.input = clean(&summary, INPUT_CHARS);
    node.approval_id = Some(approval.id.clone());
    node.started_at = i64::try_from(approval.created_at)
        .ok()
        .and_then(|secs| DateTime::from_timestamp(secs, 0))
        .map(stamp);
    node.updated_at = i64::try_from(approval.expires_at)
        .ok()
        .and_then(|secs| DateTime::from_timestamp(secs, 0))
        .map(stamp);
    node.links.push(Link {
        kind: "approve",
        label: "Approve or deny".to_owned(),
        target: approval.id.clone(),
    });
    if !chat.is_empty() {
        node.links.push(Link {
            kind: "open_chat",
            label: "Open chat".to_owned(),
            target: chat.to_owned(),
        });
    }
    if graph.add(node) {
        graph.edge(parent, &id, EdgeKind::Waiting);
    }
}

/// A subagent and its own steps. Returns its status.
#[allow(clippy::too_many_arguments)]
fn add_subagent(
    db: &Database,
    graph: &mut Graph,
    options: &Options,
    child: &Session,
    ordinal: usize,
    parent: &str,
    marks: &[GraphMark],
) -> Result<Status, noyce_store::Error> {
    let events = db.get_session_chat(&child.id, Some(SUBAGENT_EVENTS))?;
    let failed = marks
        .iter()
        .any(|mark| mark.session_id == child.id && mark.kind != "approval_wait");
    // Subagents never have their own host; a transcript that stopped without a final event
    // must not show as working forever.
    let age = (chrono::Utc::now() - child.last_event_at).num_milliseconds();
    let status = match state_status(noyce_core::presence::settled_state(child.state, age, false)) {
        Status::Done if failed => Status::Error,
        status => status,
    };
    let id = format!("subagent:{}", child.id);
    let mut node = Node::new(
        id.clone(),
        NodeKind::Subagent,
        4,
        noyce_core::subagent::subagent_name(child.title.as_deref(), ordinal),
        status,
    );
    node.parent = Some(parent.to_owned());
    node.agent = Some(child.agent.as_str().to_owned());
    node.model = child.model.as_deref().map(redact_chat_content);
    node.chat_id = Some(child.id.clone());
    node.subtitle = agent_title(child.agent.as_str(), child.model.as_deref());
    node.started_at = Some(stamp(child.started_at));
    node.updated_at = Some(stamp(child.last_event_at));
    node.input = events
        .iter()
        .find(|event| {
            event.role == ChatRole::User && !clean_user_message(&event.content).trim().is_empty()
        })
        .and_then(|event| clean(&clean_user_message(&event.content), INPUT_CHARS));
    node.output = events
        .iter()
        .rev()
        .find(|event| event.role == ChatRole::Assistant && !event.content.trim().is_empty())
        .and_then(|event| clean(&event.content, OUTPUT_CHARS));
    let refs: Vec<&ChatEvent> = events.iter().collect();
    let turns = split_turns(&refs);
    let tools: Vec<&ChatEvent> = turns.iter().flat_map(Turn::tools).collect();
    if events.is_empty() {
        node.note = Some(NOTHING_YET.to_owned());
    }
    node.links.push(Link {
        kind: "open_chat",
        label: "Open subagent".to_owned(),
        target: child.id.clone(),
    });
    if !graph.add(node) {
        return Ok(status);
    }
    graph.edge(parent, &id, EdgeKind::Spawned);
    add_steps(
        graph,
        options,
        &child.id,
        &id,
        &child.id,
        &tools,
        None,
        marks,
        5,
        child.state == SessionState::Tool,
    );
    Ok(status)
}

fn worker_node(
    id: String,
    title: String,
    task: &str,
    status: Status,
    chat: Option<&str>,
    parent: &str,
) -> Node {
    let mut node = Node::new(id, NodeKind::Worker, 2, title, status);
    node.parent = Some(parent.to_owned());
    node.subtitle = one_line(&redact_chat_content(task), 90);
    node.input = clean(task, INPUT_CHARS);
    if let Some(chat) = chat.filter(|chat| !chat.is_empty()) {
        node.chat_id = Some(chat.to_owned());
        node.links.push(Link {
            kind: "open_chat",
            label: "Open worker chat".to_owned(),
            target: chat.to_owned(),
        });
        node.links.push(Link {
            kind: "open_graph",
            label: "Open its graph".to_owned(),
            target: chat.to_owned(),
        });
    }
    node
}

fn add_worker(graph: &mut Graph, worker: &crate::workers::Worker, parent: &str) {
    use crate::workers::WorkerState;
    let status = match worker.state {
        WorkerState::Starting | WorkerState::Running => Status::Working,
        WorkerState::Stalled => Status::NeedsYou,
        WorkerState::Failed => Status::Error,
        WorkerState::Finished | WorkerState::Stopped => Status::Done,
    };
    let id = format!("worker:{}", worker.id);
    let mut node = worker_node(
        id.clone(),
        format!("Worker · {}", redact_chat_content(&worker.agent_name)),
        &worker.task,
        status,
        Some(&worker.session_id),
        parent,
    );
    node.agent = Some(worker.agent.clone());
    node.started_at = Some(worker.started_at.clone());
    node.updated_at = worker
        .finished_at
        .clone()
        .or_else(|| Some(worker.last_output_at.clone()));
    node.output = worker
        .error
        .as_deref()
        .or(worker.report.as_deref())
        .or(Some(worker.last_line.as_str()))
        .and_then(|text| clean(text, OUTPUT_CHARS));
    if worker.state == WorkerState::Stalled {
        node.note = Some(
            "This worker has printed nothing for a while. Open its chat to check on it.".to_owned(),
        );
    }
    if let Some(url) = worker
        .pr_url
        .as_deref()
        .filter(|url| url.starts_with("http"))
    {
        node.links.push(Link {
            kind: "open_url",
            label: "Open pull request".to_owned(),
            target: url.to_owned(),
        });
    }
    if graph.add(node) {
        graph.edge(parent, &id, EdgeKind::Spawned);
    }
}

// ---------------------------------------------------------------------------------------------
// Every active chat

/// Builds the all-active view: every chat that is busy, waiting, live or recently used (in one
/// project when given), with the plans and scheduled tasks behind them.
///
/// # Errors
/// Returns a store error when history cannot be read.
pub(crate) fn build_all(
    db: &Database,
    ctx: &Context,
    project: Option<&str>,
    options: &Options,
) -> Result<Graph, noyce_store::Error> {
    let mut graph = Graph::default();
    let since = ctx.now - Duration::hours(ACTIVE_HOURS);
    let hidden = db.hidden_conversations().unwrap_or_default();
    let approval_sessions: HashSet<String> = ctx
        .approvals
        .iter()
        .map(Context::approval_session)
        .collect();
    // Candidate chats with their latest activity.
    let mut latest: HashMap<String, DateTime<Utc>> = HashMap::new();
    let mut note = |root: String, at: DateTime<Utc>| {
        let entry = latest.entry(root).or_insert(at);
        if at > *entry {
            *entry = at;
        }
    };
    for session in &ctx.sessions {
        if session.parent_session_id.is_some()
            || project.is_some_and(|project| session.project_id != project)
        {
            continue;
        }
        let busy = matches!(
            session.state,
            SessionState::Thinking | SessionState::Tool | SessionState::AwaitingApproval
        );
        if busy || session.last_event_at >= since || approval_sessions.contains(&session.id) {
            note(db.conversation_id(&session.id)?, session.last_event_at);
        }
    }
    if project.is_none() {
        for record in &ctx.hosted {
            let at = parse_time(&record.started_at).unwrap_or(ctx.now);
            note(db.conversation_id(&record.session_id)?, at);
        }
        for worker in &ctx.workers {
            if matches!(
                worker.state,
                crate::workers::WorkerState::Starting
                    | crate::workers::WorkerState::Running
                    | crate::workers::WorkerState::Stalled
            ) {
                note(db.conversation_id(&worker.session_id)?, ctx.now);
            }
        }
        for run in ctx.runs.iter().filter(|run| run.status.active()) {
            note(db.conversation_id(&run.session_id)?, ctx.now);
        }
    }
    let mut roots: Vec<(String, DateTime<Utc>)> = latest
        .into_iter()
        .filter(|(root, _)| !hidden.contains(root))
        .collect();
    roots.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    graph.more_chats = roots.len().saturating_sub(ALL_CHATS);
    roots.truncate(ALL_CHATS);
    let root_set: HashSet<&str> = roots.iter().map(|(root, _)| root.as_str()).collect();

    // Plans in progress hang their workers' chats under them.
    let mut plan_parent: HashMap<String, Parent> = HashMap::new();
    if project.is_none() {
        for plan in &ctx.plans {
            use crate::orchestration::{PlanState, WorkerStatus};
            let active = matches!(plan.state, PlanState::Running | PlanState::PausedQuota)
                || plan
                    .workers
                    .iter()
                    .any(|step| step.status == WorkerStatus::Running);
            if !active {
                continue;
            }
            let id = format!("task:plan:{}", plan.id);
            let mut node = Node::new(
                id.clone(),
                NodeKind::Task,
                0,
                format!("Plan: {}", one_line(&redact_chat_content(&plan.title), 60)),
                match plan.state {
                    PlanState::PausedQuota => Status::NeedsYou,
                    PlanState::PartialFailed => Status::Error,
                    PlanState::Running => Status::Working,
                    _ => Status::Done,
                },
            );
            node.subtitle = format!(
                "{} of {} steps done",
                plan.workers
                    .iter()
                    .filter(|step| step.status == WorkerStatus::Completed)
                    .count(),
                plan.workers.len()
            );
            if plan.state == PlanState::PausedQuota {
                node.note = Some("Paused at a usage limit. Open Workers to resume it.".to_owned());
            }
            if !graph.add(node) {
                break;
            }
            for step in &plan.workers {
                let chat_root = step
                    .session_id
                    .as_deref()
                    .map(|session| db.conversation_id(session))
                    .transpose()?;
                if let Some(chat_root) = chat_root.filter(|root| root_set.contains(root.as_str())) {
                    plan_parent.insert(chat_root, Parent { id: id.clone() });
                    continue;
                }
                let status = match step.status {
                    WorkerStatus::Running => Status::Working,
                    WorkerStatus::Failed => Status::Error,
                    _ => Status::Done,
                };
                let mut node = worker_node(
                    format!("plan-step:{}:{}", plan.id, step.id),
                    redact_chat_content(&step.label),
                    &step.prompt,
                    status,
                    step.session_id.as_deref(),
                    &id,
                );
                node.rank = 1;
                node.agent = Some(step.agent.clone());
                node.output = step
                    .error
                    .as_deref()
                    .or(step.output_summary.as_deref())
                    .and_then(|text| clean(text, OUTPUT_CHARS));
                if step.status == WorkerStatus::Pending {
                    node.subtitle = format!("Waiting to start · {}", node.subtitle);
                }
                let node_id = node.id.clone();
                if graph.add(node) {
                    graph.edge(&id, &node_id, EdgeKind::Spawned);
                }
            }
        }
    }

    // Scheduled tasks waiting for a yes before they start have no chat yet.
    for approval in ctx
        .approvals
        .iter()
        .filter(|approval| approval.tool == "scheduled_prompt" && project.is_none())
    {
        let id = format!("task:job:{}", approval.session_id);
        let mut node = Node::new(
            id.clone(),
            NodeKind::Task,
            0,
            "Scheduled task".to_owned(),
            Status::NeedsYou,
        );
        node.subtitle = one_line(&redact_chat_content(&approval.summary), 90);
        if graph.add(node) {
            add_permission(&mut graph, approval, &id, "", 1);
        }
    }

    for (root, _) in &roots {
        if graph.truncated {
            break;
        }
        build_chat(db, ctx, root, options, plan_parent.get(root), &mut graph)?;
    }
    Ok(graph)
}

// ---------------------------------------------------------------------------------------------
// Command

fn valid_id(id: &str) -> bool {
    !id.trim().is_empty() && id.len() <= 512 && !id.chars().any(char::is_control)
}

fn expand_of(request: &Value) -> HashMap<String, usize> {
    request
        .get("expand")
        .and_then(Value::as_object)
        .map(|map| {
            map.iter()
                .take(500)
                .filter(|(key, _)| valid_id(key))
                .filter_map(|(key, value)| {
                    value
                        .as_u64()
                        .and_then(|n| usize::try_from(n).ok())
                        .map(|n| (key.clone(), n.clamp(1, 5_000)))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// A stamp of everything a graph is built from, so an unchanged graph is not rebuilt.
fn revision(db: &Database, ctx: &Context, request: &Value) -> Result<String, noyce_store::Error> {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    db.graph_stamp()?.hash(&mut hasher);
    for key in [
        "agent_workers",
        "orchestration_plans",
        "automation_runs",
        crate::bots::INBOX_KEY,
        "jira_session_links",
    ] {
        db.conn_query_pref(key)?.hash(&mut hasher);
    }
    for approval in &ctx.approvals {
        approval.id.hash(&mut hasher);
    }
    for record in &ctx.hosted {
        record.session_id.hash(&mut hasher);
        record.native_id.hash(&mut hasher);
    }
    for key in ["session_id", "scope", "project", "turns", "steps", "expand"] {
        request.get(key).map(Value::to_string).hash(&mut hasher);
    }
    Ok(format!("{:016x}", hasher.finish()))
}

/// Answers one `agent_graph` request. Pure apart from the database, so tests drive it directly.
pub(crate) fn respond(db: &Database, request: &Value, ctx: &Context) -> Value {
    let session = request.get("session_id").and_then(Value::as_str);
    let all = request.get("scope").and_then(Value::as_str) == Some("all-active");
    let project = request
        .get("project")
        .and_then(Value::as_str)
        .filter(|project| valid_id(project));
    if !all && project.is_none() && !session.is_some_and(valid_id) {
        return json!({"type":"error","message":"Choose a chat to show its agent graph, or ask for every active chat."});
    }
    let revision = match revision(db, ctx, request) {
        Ok(revision) => revision,
        Err(_) => return json!({"type":"error","message":READ_FAILED}),
    };
    if request.get("revision").and_then(Value::as_str) == Some(revision.as_str()) {
        return json!({"type":"agent_graph","unchanged":true,"revision":revision});
    }
    let scoped = all || (project.is_some() && session.is_none());
    let mut options = if scoped {
        Options::all()
    } else {
        Options::chat()
    };
    let positive = |key: &str| {
        request
            .get(key)
            .and_then(Value::as_u64)
            .and_then(|n| usize::try_from(n).ok())
            .filter(|n| (1..=5_000).contains(n))
    };
    if let Some(turns) = positive("turns") {
        options.turns = turns;
    }
    if let Some(steps) = positive("steps") {
        options.steps = steps;
    }
    options.expand = expand_of(request);
    let built = if scoped {
        build_all(db, ctx, project, &options)
    } else {
        let mut graph = Graph::default();
        build_chat(
            db,
            ctx,
            session.unwrap_or_default(),
            &options,
            None,
            &mut graph,
        )
        .map(|_| graph)
    };
    let graph = match built {
        Ok(graph) => graph,
        Err(_) => return json!({"type":"error","message":READ_FAILED}),
    };
    let counts = graph.counts();
    json!({
        "type": "agent_graph",
        "scope": if scoped { "all" } else { "chat" },
        "revision": revision,
        "generated_at": stamp(ctx.now),
        "nodes": graph.nodes,
        "edges": graph.edges,
        "counts": counts,
        "truncated": graph.truncated,
        "more_chats": graph.more_chats,
        "expand_step": EXPAND_STEP,
    })
}

pub(crate) async fn remote_command(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let db = Arc::clone(db);
    let request = request.clone();
    tokio::task::spawn_blocking(move || {
        let hosted = noyce_pty::list_active_sessions();
        let approvals = crate::approvals::global().pending();
        let guard = db.blocking_lock();
        match Context::load(&guard, hosted, approvals, Utc::now()) {
            Ok(ctx) => respond(&guard, &request, &ctx),
            Err(_) => json!({"type":"error","message":READ_FAILED}),
        }
    })
    .await
    .unwrap_or_else(|_| json!({"type":"error","message":READ_FAILED}))
}

#[cfg(test)]
#[path = "agent_graph_tests.rs"]
mod tests;

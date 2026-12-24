//! Agent graph tests: graphs built from each adapter's real fixtures, a Claude Code to Codex
//! handoff, a subagent, approvals, folding, redaction and the same graph after a restart.

use super::*;
use noyce_adapters::{FileCtx, ParsedBatch, SourceAdapter};
use noyce_core::approval::{Decider, State};

fn checkpoint(path: &str) -> noyce_store::SourceCheckpoint {
    noyce_store::SourceCheckpoint {
        file_path: path.to_owned(),
        last_read_offset: 0,
        file_size: 0,
        fingerprint: "fixture".to_owned(),
        last_ingested_at: Utc::now(),
    }
}

/// Parses a fixture with its agent's adapter and stores it the way ingestion does.
fn ingest(
    db: &mut Database,
    adapter: &mut dyn SourceAdapter,
    path: &str,
    bytes: &[u8],
) -> ParsedBatch {
    let ctx = FileCtx {
        source_path: path.to_owned(),
        ..FileCtx::default()
    };
    let batch = adapter.parse(&ctx, bytes);
    db.commit_batch_with_chat(
        &batch.projects,
        &batch.sessions,
        &batch.usage_records,
        &batch.activity_events,
        &batch.quota_snapshots,
        &checkpoint(path),
        &batch.chat_events,
    )
    .expect("commit fixture");
    batch
}

fn context(db: &Database) -> Context {
    Context::load(db, Vec::new(), Vec::new(), Utc::now()).expect("context")
}

fn graph_of(db: &Database, ctx: &Context, id: &str, options: &Options) -> Graph {
    let mut graph = Graph::default();
    build_chat(db, ctx, id, options, None, &mut graph).expect("graph");
    graph
}

fn kinds(graph: &Graph, kind: NodeKind) -> Vec<&Node> {
    graph
        .nodes
        .iter()
        .filter(|node| node.kind == kind)
        .collect()
}

fn node<'a>(graph: &'a Graph, id: &str) -> &'a Node {
    graph
        .nodes
        .iter()
        .find(|node| node.id == id)
        .expect("the node is in the graph")
}

/// Every edge joins two nodes of the graph and every parent exists.
fn assert_consistent(graph: &Graph) {
    let ids: HashSet<&str> = graph.nodes.iter().map(|node| node.id.as_str()).collect();
    assert_eq!(ids.len(), graph.nodes.len(), "node ids are unique");
    for edge in &graph.edges {
        assert!(ids.contains(edge.from.as_str()), "edge from {}", edge.from);
        assert!(ids.contains(edge.to.as_str()), "edge to {}", edge.to);
    }
    for node in &graph.nodes {
        if let Some(parent) = &node.parent {
            assert!(
                ids.contains(parent.as_str()),
                "parent {parent} of {}",
                node.id
            );
        }
    }
}

const CLAUDE_SAMPLE: &[u8] =
    include_bytes!("../../../fixtures/claude-code/v2.1/session_sample.jsonl");
const CODEX_SAMPLE: &[u8] =
    include_bytes!("../../../fixtures/codex/v0.162/conversation_sample.jsonl");

/// A chat that ran on Claude Code, hit its limit, and switched to Codex in Noyce.
fn handoff_db() -> (Database, String, String) {
    let mut db = Database::open_in_memory().expect("db");
    let claude = ingest(
        &mut db,
        &mut noyce_adapters::claude::ClaudeAdapter::new(),
        "/fixtures/claude-code/v2.1/session_sample.jsonl",
        CLAUDE_SAMPLE,
    );
    let codex = ingest(
        &mut db,
        &mut noyce_adapters::codex::CodexAdapter::new(),
        "/fixtures/codex/v0.162/conversation_sample.jsonl",
        CODEX_SAMPLE,
    );
    let first = claude.sessions[0].id.clone();
    let second = codex.sessions[0].id.clone();
    db.bind_conversation_host("host-claude", &first)
        .expect("bind");
    db.continue_conversation("host-claude", "host-codex")
        .expect("switch");
    db.bind_conversation_host("host-codex", &second)
        .expect("bind codex");
    // What Noyce stores when it switches: a note on the earlier session, and the limit the
    // agent's log reported just before.
    let last = claude
        .chat_events
        .iter()
        .map(|event| event.created_at)
        .max()
        .expect("claude events");
    db.insert_chat_event(&ChatEvent {
        event_id: "handoff:host-codex:1".to_owned(),
        session_id: first.clone(),
        turn_index: i64::MAX / 2,
        role: ChatRole::System,
        content: "Switching to codex (gpt-5-codex)...".to_owned(),
        tool_name: None,
        status: Some("model_changed".to_owned()),
        created_at: last + Duration::seconds(30),
    })
    .expect("switch note");
    db.commit_batch(
        &[],
        &[],
        &[],
        &[noyce_core::ActivityEvent {
            session_id: first.clone(),
            timestamp: last + Duration::seconds(10),
            kind: noyce_core::ActivityKind::RateLimited,
            tool_name: None,
            summary_redacted: Some("Claude usage limit reached".to_owned()),
            duration_ms: None,
        }],
        &[],
        &checkpoint("/limit"),
    )
    .expect("limit mark");
    (db, first, second)
}

#[test]
fn claude_code_to_codex_handoff_is_one_chain_from_any_id() {
    let (db, first, second) = handoff_db();
    let ctx = context(&db);
    let graph = graph_of(&db, &ctx, "host-codex", &Options::chat());
    assert_consistent(&graph);
    let sessions = kinds(&graph, NodeKind::Session);
    assert_eq!(
        sessions
            .iter()
            .map(|node| node.id.as_str())
            .collect::<Vec<_>>(),
        vec![format!("session:{first}"), format!("session:{second}")],
        "both agent sessions, in order"
    );
    assert_eq!(sessions[0].agent.as_deref(), Some("claude-code"));
    assert_eq!(sessions[1].agent.as_deref(), Some("codex"));
    assert!(sessions[0].title.starts_with("Claude Code"));
    assert!(sessions[1].title.starts_with("Codex"));
    let handoff = graph
        .edges
        .iter()
        .find(|edge| edge.kind == EdgeKind::Handoff)
        .expect("handoff edge");
    assert_eq!(handoff.from, format!("session:{first}"));
    assert_eq!(handoff.to, format!("session:{second}"));
    assert_eq!(handoff.reason.as_deref(), Some("limit reached"));
    assert!(handoff.at.is_some());
    // Turns and tool steps roll into each session's stats, and the session endpoint lists them.
    let mut total_steps = 0usize;
    for session in [&first, &second] {
        let snode = node(&graph, &format!("session:{session}"));
        let stats = snode.stats.as_ref().expect("session stats");
        assert!(stats.turns > 0, "turns of {session}");
        total_steps += stats.tools + stats.skills + stats.mcp;
        let detail = respond_session(
            &db,
            &json!({"type": "agent_graph_session", "session_id": session}),
            &ctx,
        );
        assert_eq!(detail["type"], "agent_graph_session");
        assert_eq!(detail["turns"].as_array().map(Vec::len), Some(stats.turns));
    }
    assert!(total_steps > 0, "tool steps from the fixtures");
    // The same graph from every id the chat goes by.
    for id in ["host-claude", first.as_str(), second.as_str()] {
        let again = graph_of(&db, &ctx, id, &Options::chat());
        assert_eq!(
            serde_json::to_value(&again.nodes).expect("json"),
            serde_json::to_value(&graph.nodes).expect("json"),
            "graph by {id}"
        );
    }
}

#[test]
fn graph_is_identical_after_a_restart() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("noyce.db");
    let (memory, first, second) = handoff_db();
    drop(memory);
    {
        // The same history, stored in a file this time.
        let mut db = Database::open(&path).expect("db");
        ingest(
            &mut db,
            &mut noyce_adapters::claude::ClaudeAdapter::new(),
            "/fixtures/claude-code/v2.1/session_sample.jsonl",
            CLAUDE_SAMPLE,
        );
        ingest(
            &mut db,
            &mut noyce_adapters::codex::CodexAdapter::new(),
            "/fixtures/codex/v0.162/conversation_sample.jsonl",
            CODEX_SAMPLE,
        );
        db.bind_conversation_host("host-claude", &first)
            .expect("bind");
        db.continue_conversation("host-claude", "host-codex")
            .expect("switch");
        db.bind_conversation_host("host-codex", &second)
            .expect("bind codex");
    }
    let before = {
        let db = Database::open(&path).expect("db");
        let ctx = context(&db);
        serde_json::to_value(graph_of(&db, &ctx, "host-claude", &Options::chat()).nodes)
            .expect("json")
    };
    let after = {
        let db = Database::open(&path).expect("reopened");
        let ctx = context(&db);
        serde_json::to_value(graph_of(&db, &ctx, "host-claude", &Options::chat()).nodes)
            .expect("json")
    };
    assert_eq!(before, after);
    assert!(before.as_array().is_some_and(|nodes| nodes.len() >= 4));
}

#[test]
fn graph_collection_does_not_bind_a_host_on_a_readonly_connection() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("graph.db");
    let mut writer = Database::open(&path).expect("writer");
    let batch = ingest(
        &mut writer,
        &mut noyce_adapters::codex::CodexAdapter::new(),
        "/fixtures/codex/v0.162/conversation_sample.jsonl",
        CODEX_SAMPLE,
    );
    let native = batch.sessions[0].id.clone();
    writer
        .save_conversation_launch("graph-host", "codex", "/repo", None)
        .expect("launch");
    let reader = Database::open_read_only(&path).expect("reader");
    let hosted = serde_json::from_value(json!({
        "session_id": "graph-host", "agent": "codex", "repo_path": "/repo",
        "host_pid": 0, "child_pid": 0, "port": 0, "token": "fixture",
        "started_at": Utc::now().to_rfc3339(), "native_id": native
    }))
    .expect("host record");
    let ctx = Context::load(&reader, vec![hosted], Vec::new(), Utc::now()).expect("context");
    let reply = respond(&reader, &json!({"session_id": "graph-host"}), &ctx);
    assert_eq!(reply["type"], "agent_graph", "{reply}");
    assert!(
        reader
            .conversation_target("graph-host")
            .expect("target")
            .expect("host")
            .1
            .is_none()
    );
    writer
        .bind_conversation_host("graph-host", &native)
        .expect("bind on writer");
    let collected = crate::chat_export::collect_from(
        &reader,
        "graph-host",
        &ctx.hosted,
        &ctx.sessions,
        CHAT_EVENTS,
    )
    .expect("read linked history");
    assert!(!collected.events.is_empty());
    assert!(
        collected
            .events
            .iter()
            .any(|event| event.session_id == native)
    );
}

#[test]
fn claude_subagent_hangs_under_its_session() {
    let mut db = Database::open_in_memory().expect("db");
    let child = ingest(
        &mut db,
        &mut noyce_adapters::claude::ClaudeAdapter::new(),
        "/fixtures/claude-code/v2.1.321/desktop-subagent.jsonl",
        include_bytes!("../../../fixtures/claude-code/v2.1.321/desktop-subagent.jsonl"),
    );
    let parent = child.sessions[0]
        .parent_session_id
        .clone()
        .expect("subagent has a parent");
    let parent_native = parent.trim_start_matches("claude-code:");
    // The desktop main transcript, as the subagent's parent.
    let main = String::from_utf8_lossy(include_bytes!(
        "../../../fixtures/claude-code/v2.1.321/desktop-main.jsonl"
    ))
    .replace("\"id_0001\"", &format!("\"{parent_native}\""));
    let batch = ingest(
        &mut db,
        &mut noyce_adapters::claude::ClaudeAdapter::new(),
        "/fixtures/claude-code/v2.1.321/desktop-main.jsonl",
        main.as_bytes(),
    );
    assert_eq!(batch.sessions[0].id, parent);
    let ctx = context(&db);
    let graph = graph_of(&db, &ctx, &parent, &Options::chat());
    assert_consistent(&graph);
    let subagents = kinds(&graph, NodeKind::Subagent);
    assert_eq!(subagents.len(), 1);
    let sub = subagents[0];
    assert_eq!(sub.id, format!("subagent:{}", child.sessions[0].id));
    assert_eq!(sub.chat_id.as_deref(), Some(child.sessions[0].id.as_str()));
    assert_eq!(
        sub.session_id.as_deref(),
        Some(child.sessions[0].id.as_str())
    );
    assert_eq!(
        sub.parent.as_deref(),
        Some(format!("session:{parent}").as_str())
    );
    assert_eq!(sub.rank, 3);
    assert!(sub.stats.is_some(), "subagent rolls up stats");
    assert!(
        graph
            .edges
            .iter()
            .any(|edge| edge.to == sub.id && edge.kind == EdgeKind::Spawned)
    );
    assert!(sub.links.iter().any(|link| link.kind == "open_chat"));
}

#[test]
fn every_adapter_gives_turns_and_steps_or_says_why_not() {
    // Antigravity: turns and tool steps.
    let mut db = Database::open_in_memory().expect("db");
    let agy = ingest(
        &mut db,
        &mut noyce_adapters::antigravity::AntigravityAdapter::new(),
        "/home/user/.gemini/antigravity/brain/agy-fixture-1/transcript.jsonl",
        include_bytes!("../../../fixtures/antigravity/cli-1.5.8/transcript.jsonl"),
    );
    let ctx = context(&db);
    let graph = graph_of(&db, &ctx, &agy.sessions[0].id, &Options::chat());
    assert_consistent(&graph);
    assert_eq!(
        kinds(&graph, NodeKind::Session)[0].agent.as_deref(),
        Some("antigravity")
    );
    let agy_stats = kinds(&graph, NodeKind::Session)[0]
        .stats
        .as_ref()
        .expect("antigravity stats");
    assert!(agy_stats.turns > 0, "antigravity turns");
    assert!(
        agy_stats.tools + agy_stats.skills + agy_stats.mcp > 0,
        "antigravity steps"
    );
    let agy_detail = respond_session(
        &db,
        &json!({"type": "agent_graph_session", "session_id": &agy.sessions[0].id}),
        &ctx,
    );
    assert!(
        !agy_detail["turns"].as_array().expect("turns").is_empty(),
        "antigravity session detail turns"
    );

    // OpenCode: turns in session detail, and a plain note that it does not report tool steps.
    let mut db = Database::open_in_memory().expect("db");
    let open = ingest(
        &mut db,
        &mut noyce_adapters::opencode::OpenCodeAdapter::new(),
        "/fixtures/opencode/sample.jsonl",
        include_bytes!("../../../fixtures/opencode/sample.jsonl"),
    );
    let ctx = context(&db);
    let graph = graph_of(&db, &ctx, &open.sessions[0].id, &Options::chat());
    assert_consistent(&graph);
    let session = kinds(&graph, NodeKind::Session)[0];
    assert_eq!(session.agent.as_deref(), Some("opencode"));
    assert_eq!(session.note.as_deref(), Some(NO_TOOL_STEPS));
    assert_eq!(session.stats.as_ref().map(|s| s.turns), Some(1));
    let open_detail = respond_session(
        &db,
        &json!({"type": "agent_graph_session", "session_id": &open.sessions[0].id}),
        &ctx,
    );
    let open_turns = open_detail["turns"].as_array().expect("open turns");
    assert_eq!(open_turns.len(), 1);
    assert_eq!(
        open_turns[0]["prompt"].as_str(),
        Some("Summarize the repository layout")
    );
    assert_eq!(
        open_turns[0]["reply"].as_str(),
        Some("Done without token metadata.")
    );

    // A terminal agent with no structured events: only its session, with the reason.
    let mut db = Database::open_in_memory().expect("db");
    let project = noyce_core::Project::from_origin(None, "/repo", None);
    let session = Session {
        id: "generic-cli:aider-1".to_owned(),
        agent: AgentId::GenericCli,
        surface: noyce_core::Surface::Cli,
        project_id: project.id.clone(),
        parent_session_id: None,
        model: None,
        title: Some("Aider".to_owned()),
        state: SessionState::Thinking,
        pid: None,
        started_at: Utc::now(),
        last_event_at: Utc::now(),
    };
    db.commit_batch(
        &[project],
        &[session],
        &[],
        &[],
        &[],
        &checkpoint("/generic"),
    )
    .expect("generic");
    let ctx = context(&db);
    let graph = graph_of(&db, &ctx, "generic-cli:aider-1", &Options::chat());
    assert_consistent(&graph);
    let session = kinds(&graph, NodeKind::Session)[0];
    assert_eq!(session.note.as_deref(), Some(NO_STEPS));
    assert_eq!(session.status, Status::Working);
    assert_eq!(session.stats.as_ref().map(|s| s.turns), Some(0));
}

fn seeded_turns(turns: usize, steps_in_last: usize) -> Database {
    let mut db = Database::open_in_memory().expect("db");
    let project = noyce_core::Project::from_origin(None, "/repo", None);
    let start = Utc::now() - Duration::hours(1);
    let session = Session {
        id: "claude-code:long".to_owned(),
        agent: AgentId::ClaudeCode,
        surface: noyce_core::Surface::Cli,
        project_id: project.id.clone(),
        parent_session_id: None,
        model: Some("claude-opus-4-5".to_owned()),
        title: None,
        state: SessionState::Tool,
        pid: None,
        started_at: start,
        last_event_at: start,
    };
    let mut events = Vec::new();
    let mut at = start;
    let mut index = 0i64;
    let mut push =
        |role: ChatRole, content: String, tool: Option<&str>, events: &mut Vec<ChatEvent>| {
            index += 1;
            at += Duration::seconds(1);
            events.push(ChatEvent {
                event_id: format!("e{index}"),
                session_id: "claude-code:long".to_owned(),
                turn_index: index,
                role,
                content,
                tool_name: tool.map(str::to_owned),
                status: None,
                created_at: at,
            });
        };
    for turn in 0..turns {
        push(ChatRole::User, format!("Request {turn}"), None, &mut events);
        let steps = if turn + 1 == turns { steps_in_last } else { 1 };
        for step in 0..steps {
            push(
                ChatRole::Tool,
                format!("ls step-{step}"),
                Some("Bash"),
                &mut events,
            );
        }
        push(
            ChatRole::Assistant,
            format!("Reply {turn}"),
            None,
            &mut events,
        );
    }
    db.commit_batch_with_chat(
        &[project],
        &[session],
        &[],
        &[],
        &[],
        &checkpoint("/long"),
        &events,
    )
    .expect("commit");
    db
}

/// A chat of days: the list and the card count the same turns, and the first keeps its number.
#[test]
fn a_long_session_lists_the_turns_its_card_counts() {
    let db = seeded_turns(150, 5_200);
    let ctx = context(&db);
    let graph = graph_of(&db, &ctx, "claude-code:long", &Options::chat());
    let stats = node(&graph, "session:claude-code:long").stats.as_ref();
    let stats = stats.expect("session stats");
    assert_eq!(stats.turns, 150);
    assert!(
        stats.files_at_least,
        "a shell command may have changed more"
    );
    let detail = respond_session(&db, &json!({"session_id": "claude-code:long"}), &ctx);
    let turns = detail["turns"].as_array().expect("turns");
    assert_eq!(turns.len(), 150);
    assert_eq!(turns[0]["prompt"], "Request 0");
}

#[test]
fn session_rolls_totals_and_session_endpoint_lists_turns_and_steps() {
    let db = seeded_turns(52, 20);
    let ctx = context(&db);
    let graph = graph_of(&db, &ctx, "claude-code:long", &Options::chat());
    assert_consistent(&graph);
    let session = node(&graph, "session:claude-code:long");
    let stats = session.stats.as_ref().expect("session stats");
    assert_eq!(stats.turns, 52);
    assert_eq!(stats.tools, 71);
    assert!(stats.duration_ms.is_some());
    assert_eq!(stats.cost_trust, noyce_core::TrustLevel::Unknown);

    let detail = respond_session(
        &db,
        &json!({"type": "agent_graph_session", "session_id": "session:claude-code:long"}),
        &ctx,
    );
    assert_eq!(detail["type"], "agent_graph_session");
    assert_eq!(detail["session_id"], "claude-code:long");
    let turns = detail["turns"].as_array().expect("turns");
    assert_eq!(turns.len(), 52);
    let last_turn = turns.last().expect("last turn");
    assert_eq!(last_turn["title"], "Turn 52");
    assert_eq!(last_turn["status"], "working");
    let steps = last_turn["steps"].as_array().expect("steps");
    assert_eq!(steps.len(), 20);
    assert_eq!(
        steps.last().and_then(|s| s["status"].as_str()),
        Some("working")
    );
    assert_eq!(
        steps.last().and_then(|s| s["subtitle"].as_str()),
        Some("ls step-19")
    );
}

#[test]
fn many_subagents_collapse_past_five_while_keeping_failed_and_waiting_visible() {
    let mut db = seeded_turns(1, 0);
    let project = noyce_core::Project::from_origin(None, "/repo", None);
    let now = Utc::now();
    let mut sub_sessions = Vec::new();
    for i in 0..7 {
        sub_sessions.push(Session {
            id: format!("claude-code:sub-{i}"),
            agent: AgentId::ClaudeCode,
            surface: noyce_core::Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: Some("claude-code:long".to_owned()),
            model: Some("claude-sonnet-4-5".to_owned()),
            title: Some(format!("Subagent {i}")),
            state: if i == 0 {
                SessionState::Thinking
            } else if i == 1 {
                SessionState::Error
            } else {
                SessionState::Idle
            },
            pid: None,
            started_at: now - Duration::minutes(10 - i as i64),
            last_event_at: if i == 0 {
                now
            } else {
                now - Duration::minutes(9 - i as i64)
            },
        });
    }
    db.commit_batch(&[], &sub_sessions, &[], &[], &[], &checkpoint("/subs"))
        .expect("subs");
    let ctx = context(&db);
    let graph = graph_of(&db, &ctx, "claude-code:long", &Options::chat());
    assert_consistent(&graph);
    let subs = kinds(&graph, NodeKind::Subagent);
    assert_eq!(subs.len(), 5, "five subagents stay visible");
    assert!(
        subs.iter()
            .any(|s| s.id == "subagent:claude-code:sub-0" && s.status == Status::Working),
        "oldest active child stays visible"
    );
    assert!(
        subs.iter().any(|s| s.id == "subagent:claude-code:sub-6"),
        "newest child stays visible"
    );
    assert!(
        subs.iter()
            .any(|s| s.id == "subagent:claude-code:sub-1" && s.status == Status::Error),
        "failed subagent stays visible"
    );
    let more = kinds(&graph, NodeKind::More);
    assert_eq!(more.len(), 1);
    assert_eq!(more[0].expand.as_ref().map(|e| e.hidden), Some(2));
    assert_eq!(more[0].status, Status::Working);

    let mut expanded = Options::chat();
    expanded
        .expand
        .insert("subagents:session:claude-code:long".to_owned(), 40);
    let full = graph_of(&db, &ctx, "claude-code:long", &expanded);
    assert_eq!(kinds(&full, NodeKind::Subagent).len(), 7);
    assert!(kinds(&full, NodeKind::More).is_empty());
}

#[test]
fn secrets_never_leave_in_any_node() {
    let mut db = Database::open_in_memory().expect("db");
    let project = noyce_core::Project::from_origin(None, "/repo", None);
    let now = Utc::now();
    let session = Session {
        id: "codex:secret".to_owned(),
        agent: AgentId::Codex,
        surface: noyce_core::Surface::Cli,
        project_id: project.id.clone(),
        parent_session_id: None,
        model: Some("gpt-5-codex".to_owned()),
        title: None,
        state: SessionState::Idle,
        pid: None,
        started_at: now,
        last_event_at: now,
    };
    let secret = "sk-live-graphfixture0123456789abcdef";
    let event =
        |id: &str, role: ChatRole, content: String, tool: Option<&str>, offset: i64| ChatEvent {
            event_id: id.to_owned(),
            session_id: "codex:secret".to_owned(),
            turn_index: offset,
            role,
            content,
            tool_name: tool.map(str::to_owned),
            status: None,
            created_at: now + Duration::seconds(offset),
        };
    db.commit_batch_with_chat(
        &[project],
        &[session],
        &[],
        &[],
        &[],
        &checkpoint("/secret"),
        &[
            event(
                "a",
                ChatRole::User,
                format!("Deploy with STRIPE_KEY={secret}"),
                None,
                1,
            ),
            event(
                "b",
                ChatRole::Tool,
                format!("curl -H 'Authorization: Bearer {secret}'"),
                Some("shell"),
                2,
            ),
            event(
                "c",
                ChatRole::Assistant,
                format!("Used OPENAI_API_KEY={secret} to deploy"),
                None,
                3,
            ),
        ],
    )
    .expect("commit");
    let mut ctx = context(&db);
    ctx.approvals.push(Approval {
        id: "appr-1".to_owned(),
        agent: "codex".to_owned(),
        session_id: "secret".to_owned(),
        tool: "shell".to_owned(),
        summary: format!("run deploy --token {secret}"),
        native_session_scope: None,
        detail: None,
        created_at: 1,
        expires_at: 2,
        state: State::Pending,
        decided_by: None::<Decider>,
        questions: Vec::new(),
        answers: None,
    });
    let answer = respond(
        &db,
        &json!({"type":"agent_graph","session_id":"codex:secret"}),
        &ctx,
    );
    let text = answer.to_string();
    assert_eq!(answer["type"], "agent_graph", "{text}");
    assert!(!text.contains(secret), "{text}");
    assert!(!text.contains("graphfixture"), "{text}");
    // The waiting approval is there, with a dashed edge and Needs you all the way up.
    let nodes = answer["nodes"].as_array().expect("nodes");
    let permission = nodes
        .iter()
        .find(|node| node["kind"] == "permission")
        .expect("permission");
    assert_eq!(permission["status"], "needs_you");
    assert_eq!(permission["approval_id"], "appr-1");
    assert!(
        answer["edges"]
            .as_array()
            .expect("edges")
            .iter()
            .any(|edge| edge["to"] == permission["id"] && edge["kind"] == "waiting")
    );
    let chat = nodes
        .iter()
        .find(|node| node["kind"] == "chat")
        .expect("chat");
    assert_eq!(chat["status"], "needs_you");
}

#[test]
fn an_unchanged_graph_is_a_cheap_answer_and_bad_requests_say_what_to_do() {
    let db = seeded_turns(3, 2);
    let ctx = context(&db);
    let request = json!({"type":"agent_graph","session_id":"claude-code:long"});
    let first = respond(&db, &request, &ctx);
    let revision = first["revision"].as_str().expect("revision").to_owned();
    let again = respond(
        &db,
        &json!({"type":"agent_graph","session_id":"claude-code:long","revision":revision}),
        &ctx,
    );
    assert_eq!(again["unchanged"], true);
    assert!(again.get("nodes").is_none());
    // A new event changes it.
    db.insert_chat_event(&ChatEvent {
        event_id: "late".to_owned(),
        session_id: "claude-code:long".to_owned(),
        turn_index: 999,
        role: ChatRole::User,
        content: "One more thing".to_owned(),
        tool_name: None,
        status: None,
        created_at: Utc::now(),
    })
    .expect("event");
    let changed = respond(
        &db,
        &json!({"type":"agent_graph","session_id":"claude-code:long","revision":revision}),
        &ctx,
    );
    assert!(changed.get("unchanged").is_none());
    let snode = changed["nodes"]
        .as_array()
        .expect("nodes")
        .iter()
        .find(|n| n["kind"] == "session")
        .expect("session node");
    assert_eq!(snode["stats"]["turns"], 4);
    let bad = respond(&db, &json!({"type":"agent_graph"}), &ctx);
    assert_eq!(bad["type"], "error");
    assert!(
        bad["message"]
            .as_str()
            .is_some_and(|m| m.contains("Choose a chat"))
    );
}

#[test]
fn workers_runs_and_all_active_view() {
    let db = seeded_turns(2, 1);
    let worker = json!([{
        "id": "w1", "lead_id": "claude-code:long", "agent": "codex", "agent_name": "Codex",
        "provider": "codex", "task": "Write the migration", "session_id": "host-worker",
        "worktree": {"session_id": "host-worker", "repo": "/repo", "path": "/repo-wt", "cwd": "/repo-wt",
            "branch": "worker/migration", "base_branch": "main", "base_commit": "abc", "created_at": "2026-12-01T00:00:00Z"},
        "state": "failed", "started_at": "2026-12-01T00:00:00Z", "finished_at": "2026-12-01T00:05:00Z",
        "last_output_at": "2026-12-01T00:05:00Z", "last_line": "tests failed", "limit_used_pct": null,
        "report": null, "error": "Checks failed: 2 tests", "steps": [], "pr_url": "https://github.com/o/r/pull/7",
        "pr_number": 7, "retried_as": null
    }]);
    db.conn_execute_pref("agent_workers", &worker.to_string())
        .expect("workers");
    let ctx = context(&db);
    assert_eq!(ctx.workers.len(), 1, "saved workers are read");
    let graph = graph_of(&db, &ctx, "claude-code:long", &Options::chat());
    assert_consistent(&graph);
    let worker = node(&graph, "worker:w1");
    assert_eq!(worker.status, Status::Error);
    assert_eq!(worker.output.as_deref(), Some("Checks failed: 2 tests"));
    assert!(
        worker
            .links
            .iter()
            .any(|link| link.kind == "open_chat" && link.target == "host-worker")
    );
    assert!(
        graph
            .edges
            .iter()
            .any(|edge| edge.to == "worker:w1" && edge.kind == EdgeKind::Spawned)
    );
    let chat = node(&graph, "chat:claude-code:long");
    assert!(
        chat.links
            .iter()
            .any(|link| link.kind == "open_url" && link.label == "Open PR #7")
    );
    let results = kinds(&graph, NodeKind::Result);
    assert!(
        results
            .iter()
            .any(|r| r.title == "PR #7" && r.parent.as_deref() == Some("worker:w1")),
        "confirmed PR result node"
    );
    // The task is the person's first request.
    let task = kinds(&graph, NodeKind::Task);
    assert_eq!(task.len(), 1);
    assert_eq!(task[0].title, "Your request");
    assert_eq!(task[0].input.as_deref(), Some("Request 0"));

    // All active: the busy chat is in it.
    let all = respond(
        &db,
        &json!({"type":"agent_graph","scope":"all-active"}),
        &ctx,
    );
    assert_eq!(all["scope"], "all");
    assert!(
        all["nodes"]
            .as_array()
            .expect("nodes")
            .iter()
            .any(|node| node["id"] == "chat:claude-code:long")
    );
}

#[test]
fn lead_chat_shows_one_collapsed_plan_node_until_expanded() {
    let db = seeded_turns(1, 0);
    let plans = json!([
        {
            "id": "p1",
            "title": "Auth refactor",
            "repo_path": "/repo",
            "max_concurrency": 2,
            "state": "running",
            "lead_id": "claude-code:long",
            "workers": [
                {
                    "id": "w1", "label": "Update middleware", "agent": "claude-code",
                    "prompt": "Update auth middleware", "session_id": "host-w1",
                    "status": "completed", "dispatched": true
                },
                {
                    "id": "w2", "label": "Add login tests", "agent": "codex",
                    "prompt": "Add tests for login", "session_id": "host-w2",
                    "status": "running", "dispatched": true
                },
                {
                    "id": "w3", "label": "Fix token expiry", "agent": "antigravity",
                    "prompt": "Fix expiry check", "session_id": "host-w3",
                    "status": "failed", "dispatched": true, "error": "assertion failed"
                },
                {
                    "id": "w4", "label": "Update docs", "agent": "opencode",
                    "prompt": "Document auth flow", "session_id": "host-w4",
                    "status": "pending", "dispatched": false
                }
            ]
        },
        {
            "id": "p-other",
            "title": "Unrelated plan",
            "repo_path": "/other",
            "max_concurrency": 1,
            "state": "running",
            "lead_id": "codex:someone-else",
            "workers": [
                {
                    "id": "w9", "label": "Other worker", "agent": "codex",
                    "prompt": "Do other work", "session_id": "host-w9",
                    "status": "running", "dispatched": true
                }
            ]
        },
        {
            "id": "p-no-lead",
            "title": "Orphan plan",
            "repo_path": "/orphan",
            "max_concurrency": 1,
            "state": "running",
            "workers": []
        }
    ]);
    db.conn_execute_pref("orchestration_plans", &plans.to_string())
        .expect("plans");
    let ctx = context(&db);

    // Default view: 1 collapsed plan node, 0 worker nodes, unrelated plans excluded.
    let graph = graph_of(&db, &ctx, "claude-code:long", &Options::chat());
    assert_consistent(&graph);
    assert!(
        !graph.nodes.iter().any(|n| n.id == "plan:p-other"),
        "unrelated plan excluded"
    );
    assert!(
        !graph.nodes.iter().any(|n| n.id == "plan:p-no-lead"),
        "plan without lead excluded"
    );
    assert!(
        kinds(&graph, NodeKind::Worker).is_empty(),
        "workers stay collapsed in default view"
    );
    let plan = node(&graph, "plan:p1");
    assert_eq!(plan.kind, NodeKind::Task);
    assert_eq!(plan.parent.as_deref(), Some("chat:claude-code:long"));
    assert_eq!(plan.title, "Plan: Auth refactor");
    assert_eq!(plan.subtitle, "1 of 4 done · running");
    assert_eq!(plan.status, Status::Working);
    assert_eq!(
        plan.expand,
        Some(Expand {
            key: "plan:p1".to_owned(),
            hidden: 4,
            shown: 0,
        })
    );
    assert!(
        graph
            .edges
            .iter()
            .any(|e| e.from == "chat:claude-code:long" && e.to == "plan:p1")
    );

    // Expanded view: all 4 workers appear under the plan node with labels, states, and open_chat links.
    let mut expanded = Options::chat();
    expanded.expand.insert("plan:p1".to_owned(), EXPAND_STEP);
    let full = graph_of(&db, &ctx, "claude-code:long", &expanded);
    assert_consistent(&full);
    assert_eq!(node(&full, "plan:p1").expand, None);
    let workers = kinds(&full, NodeKind::Worker);
    assert_eq!(workers.len(), 4);
    for (id, label, status, sid) in [
        (
            "plan-step:p1:w1",
            "Update middleware",
            Status::Done,
            "host-w1",
        ),
        (
            "plan-step:p1:w2",
            "Add login tests",
            Status::Working,
            "host-w2",
        ),
        (
            "plan-step:p1:w3",
            "Fix token expiry",
            Status::Error,
            "host-w3",
        ),
        ("plan-step:p1:w4", "Update docs", Status::Done, "host-w4"),
    ] {
        let w = node(&full, id);
        assert_eq!(w.title, label);
        assert_eq!(w.status, status);
        assert_eq!(w.parent.as_deref(), Some("plan:p1"));
        assert_eq!(w.chat_id.as_deref(), Some(sid));
        assert!(
            w.links
                .iter()
                .any(|link| link.kind == "open_chat" && link.target == sid),
            "worker {id} links to chat {sid}"
        );
        assert!(
            full.edges
                .iter()
                .any(|e| e.from == "plan:p1" && e.to == id && e.kind == EdgeKind::Spawned)
        );
    }
    assert_eq!(
        node(&full, "plan-step:p1:w3").output.as_deref(),
        Some("assertion failed")
    );
    assert!(
        node(&full, "plan-step:p1:w4")
            .subtitle
            .starts_with("Waiting to start")
    );
}

#[test]
fn phantom_empty_switch_nodes_are_filtered_from_handoff_chain() {
    let (db, first, second) = handoff_db();
    // Insert an intermediate empty placeholder host in the handoff chain (0 turns/tools/events).
    db.continue_conversation("host-codex", "host-phantom")
        .expect("phantom switch");
    db.continue_conversation("host-phantom", "host-final")
        .expect("final switch");

    let ctx = context(&db);
    let graph = graph_of(&db, &ctx, "host-final", &Options::chat());
    assert_consistent(&graph);
    let sessions = kinds(&graph, NodeKind::Session);
    let session_ids: Vec<&str> = sessions.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(
        session_ids,
        vec![
            format!("session:{first}"),
            format!("session:{second}"),
            "session:host-final".to_owned(),
        ],
        "empty superseded placeholder must not appear in handoff chain: {session_ids:?}"
    );
    let handoffs: Vec<_> = graph
        .edges
        .iter()
        .filter(|e| e.kind == EdgeKind::Handoff)
        .collect();
    assert_eq!(handoffs.len(), 2);
}

/// Builds graphs from a copy of a real Noyce database and prints only counts and timings, never
/// content. Run with `NOYCE_GRAPH_DB=<copy of state.db> cargo test -p noyce-daemon
/// real_history_counts -- --ignored --nocapture`. Never point it at the live file.
#[test]
#[ignore = "needs a copy of a real database"]
fn real_history_counts() {
    let Ok(path) = std::env::var("NOYCE_GRAPH_DB") else {
        return;
    };
    let db = Database::open(std::path::Path::new(&path)).expect("open copy");
    let started = std::time::Instant::now();
    let ctx = Context::load(&db, Vec::new(), Vec::new(), Utc::now()).expect("context");
    eprintln!(
        "context: {} sessions, {} workers, {} plans, {} runs, {} bot requests, read in {:?}",
        ctx.sessions.len(),
        ctx.workers.len(),
        ctx.plans.len(),
        ctx.runs.len(),
        ctx.bots.len(),
        started.elapsed()
    );
    // The chats with the most history, one per conversation.
    let mut roots: Vec<String> = Vec::new();
    for session in ctx
        .sessions
        .iter()
        .filter(|s| s.parent_session_id.is_none())
    {
        let root = db.conversation_id(&session.id).expect("root");
        if !roots.contains(&root) {
            roots.push(root);
        }
        if roots.len() >= 60 {
            break;
        }
    }
    let mut totals: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut per_agent: BTreeMap<String, (usize, usize, usize, usize)> = BTreeMap::new();
    let mut slowest = (std::time::Duration::ZERO, 0usize);
    let mut largest = (0usize, std::time::Duration::ZERO);
    let mut handoffs = 0;
    for root in &roots {
        let started = std::time::Instant::now();
        let mut graph = Graph::default();
        build_chat(&db, &ctx, root, &Options::chat(), None, &mut graph).expect("graph");
        let took = started.elapsed();
        assert_consistent(&graph);
        let json = serde_json::to_string(&graph.nodes).expect("json");
        assert!(
            !json.contains("sk-live-") && !json.contains("ghp_"),
            "a secret pattern left a node"
        );
        if took > slowest.0 {
            slowest = (took, graph.nodes.len());
        }
        if graph.nodes.len() > largest.0 {
            largest = (graph.nodes.len(), took);
        }
        handoffs += graph
            .edges
            .iter()
            .filter(|e| e.kind == EdgeKind::Handoff)
            .count();
        for (kind, n) in graph.counts() {
            *totals.entry(kind).or_insert(0) += n;
        }
        for session in graph.nodes.iter().filter(|n| n.kind == NodeKind::Session) {
            let entry = per_agent
                .entry(session.agent.clone().unwrap_or_default())
                .or_default();
            entry.0 += 1;
            if let Some(stats) = &session.stats {
                entry.1 += stats.turns;
                entry.2 += stats.tools + stats.skills + stats.mcp;
            }
            entry.3 += usize::from(session.note.is_some());
        }
    }
    eprintln!("chats built: {}", roots.len());
    eprintln!("node counts by kind: {totals:?}");
    eprintln!("handoff edges: {handoffs}");
    eprintln!(
        "per agent (sessions, turns shown, steps shown, sessions with a note): {per_agent:?}"
    );
    eprintln!(
        "slowest chat: {:?} for {} nodes; largest: {} nodes in {:?}",
        slowest.0, slowest.1, largest.0, largest.1
    );
    // The all-active view, as of the newest stored event.
    let newest = ctx
        .sessions
        .iter()
        .map(|s| s.last_event_at)
        .max()
        .unwrap_or_else(Utc::now);
    let mut at_newest = Context::load(&db, Vec::new(), Vec::new(), newest).expect("context");
    at_newest.now = newest;
    let started = std::time::Instant::now();
    let all = build_all(&db, &at_newest, None, &Options::all()).expect("all");
    eprintln!(
        "all-active: {} nodes in {:?}, counts {:?}, more chats {}",
        all.nodes.len(),
        started.elapsed(),
        all.counts(),
        all.more_chats
    );
    let started = std::time::Instant::now();
    let _ = db.graph_stamp().expect("stamp");
    let stamp = started.elapsed();
    let started = std::time::Instant::now();
    let request = json!({"type": "agent_graph", "session_id": roots.first()});
    let first = respond(&db, &request, &ctx);
    let full = started.elapsed();
    let mut again = request.clone();
    again["revision"] = first["revision"].clone();
    let started = std::time::Instant::now();
    assert_eq!(respond(&db, &again, &ctx)["unchanged"], true);
    eprintln!(
        "stamp {stamp:?}; full answer {full:?}; unchanged answer {:?}",
        started.elapsed()
    );
}

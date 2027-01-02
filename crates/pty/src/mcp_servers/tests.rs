use super::import::{
    Locations, Scan, own_servers, parse_claude_user, parse_codex, parse_gemini, parse_mcp_json,
    parse_opencode, scan, strip_json_comments, to_managed,
};
use super::*;
use std::time::Duration;

fn stdio_server(id: &str, name: &str, env_keys: &[&str]) -> McpServer {
    McpServer {
        id: id.into(),
        name: name.into(),
        enabled: true,
        transport: Transport::Stdio {
            command: "npx".into(),
            args: vec!["-y".into(), "@acme/mcp".into()],
            env_keys: env_keys.iter().map(|k| (*k).to_owned()).collect(),
        },
        agents: None,
        projects: None,
        imported_from: None,
    }
}

fn http_server(id: &str, name: &str, header_keys: &[&str]) -> McpServer {
    McpServer {
        transport: Transport::Http {
            url: "https://mcp.example.com/mcp".into(),
            header_keys: header_keys.iter().map(|k| (*k).to_owned()).collect(),
        },
        ..stdio_server(id, name, &[])
    }
}

fn values(id: &str, env: &[(&str, &str)], headers: &[(&str, &str)]) -> Values {
    let mut all = Values::new();
    all.insert(
        id.into(),
        ServerValues {
            env: env
                .iter()
                .map(|(k, v)| ((*k).into(), (*v).into()))
                .collect(),
            headers: headers
                .iter()
                .map(|(k, v)| ((*k).into(), (*v).into()))
                .collect(),
        },
    );
    all
}

const SECRET: &str = "ghp_supersecretvalue123";

// --- validation ----------------------------------------------------------------------------

#[test]
fn validation_explains_each_problem() {
    let ok = stdio_server("m1", "github", &["GITHUB_TOKEN"]);
    assert_eq!(validate(&ok, &[]), Ok(()));
    let cases = [
        (
            McpServer {
                name: String::new(),
                ..ok.clone()
            },
            "Enter a name",
        ),
        (
            McpServer {
                name: "my server".into(),
                ..ok.clone()
            },
            "letters, numbers",
        ),
        (
            McpServer {
                name: "Noyce".into(),
                ..ok.clone()
            },
            "kept for Noyce",
        ),
        (
            McpServer {
                agents: Some(vec![]),
                ..ok.clone()
            },
            "at least one agent",
        ),
        (
            McpServer {
                agents: Some(vec!["opencode".into()]),
                ..ok.clone()
            },
            "can't add servers",
        ),
        (
            McpServer {
                projects: Some(vec!["relative/dir".into()]),
                ..ok.clone()
            },
            "full folder path",
        ),
        (
            stdio_server("m1", "x", &["1BAD"]),
            "not a valid environment",
        ),
        (stdio_server("m1", "x", &["A", "a"]), "listed twice"),
        (
            McpServer {
                transport: Transport::Stdio {
                    command: " ".into(),
                    args: vec![],
                    env_keys: vec![],
                },
                ..ok.clone()
            },
            "Enter the command",
        ),
        (
            McpServer {
                transport: Transport::Http {
                    url: "ftp://x".into(),
                    header_keys: vec![],
                },
                ..ok.clone()
            },
            "full address",
        ),
        (
            http_server("m1", "x", &["Bad Header"]),
            "not a valid header",
        ),
    ];
    for (server, expected) in cases {
        let error = validate(&server, &[]).expect_err(expected);
        assert!(
            error.contains(expected),
            "{error} should mention {expected}"
        );
    }
    let other = stdio_server("m2", "GitHub", &[]);
    assert!(
        validate(&ok, std::slice::from_ref(&other)).is_err(),
        "names are unique ignoring case"
    );
    assert_eq!(
        validate(&ok, std::slice::from_ref(&ok)),
        Ok(()),
        "a server may keep its own name"
    );
    let windows = McpServer {
        projects: Some(vec![
            r"C:\code\app".into(),
            "/home/me/app".into(),
            r"\\wsl.localhost\U\x".into(),
        ]),
        ..ok
    };
    assert_eq!(validate(&windows, &[]), Ok(()));
}

#[test]
fn saved_form_round_trips_and_older_entries_default() {
    let server = McpServer {
        agents: Some(vec!["codex".into()]),
        projects: Some(vec!["/p".into()]),
        ..http_server("m9", "api", &["Authorization"])
    };
    let text = serde_json::to_string(&server).expect("json");
    assert!(text.contains(r#""type":"http""#));
    assert_eq!(
        serde_json::from_str::<McpServer>(&text).expect("back"),
        server
    );
    let minimal: McpServer = serde_json::from_str(
        r#"{"id":"m1","name":"a","transport":{"type":"stdio","command":"x"}}"#,
    )
    .expect("minimal");
    assert!(minimal.enabled);
    assert_eq!(minimal.agents, None);
    assert_eq!(minimal.transport.secret_keys().len(), 0);
}

// --- scope ---------------------------------------------------------------------------------

#[test]
fn scope_by_agent_and_folder() {
    let mut server = stdio_server("m1", "fs", &[]);
    let folders = vec!["/home/me/app/sub".to_owned()];
    assert!(in_scope(&server, "claude", &folders));
    assert!(in_scope(&server, "agy", &folders));
    server.agents = Some(vec!["codex".into()]);
    assert!(!in_scope(&server, "claude", &folders));
    assert!(in_scope(&server, "codex", &folders));
    server.agents = Some(vec!["claude-code".into()]);
    assert!(
        in_scope(&server, "claude", &folders),
        "launch slugs map to stored ids"
    );
    server.projects = Some(vec!["/home/me/app".into()]);
    assert!(in_scope(&server, "claude-code", &folders));
    assert!(!in_scope(
        &server,
        "claude-code",
        &["/home/me/application".to_owned()]
    ));
    assert!(!in_scope(&server, "claude-code", &["/home/me".to_owned()]));
    server.enabled = false;
    assert!(!in_scope(&server, "claude-code", &folders));
}

#[test]
fn windows_paths_compare_without_case_or_slash_differences() {
    assert!(path_within(r"C:\Code\App\src", "c:/code/app"));
    assert!(path_within(r"C:\code\app", r"C:\code\app\"));
    assert!(!path_within(r"C:\code\apple", r"C:\code\app"));
    assert!(path_within(
        r"\\wsl.localhost\Ubuntu\home\a\p",
        r"\\WSL.localhost\ubuntu\home\a"
    ));
    assert!(
        !path_within("/Home/a", "/home/a"),
        "Unix paths keep their case"
    );
}

#[test]
fn a_worktree_counts_as_its_main_checkout() {
    let dir = tempfile::tempdir().expect("dir");
    let main = dir.path().join("app");
    let worktree = dir.path().join("wt");
    std::fs::create_dir_all(main.join(".git").join("worktrees").join("wt")).expect("main");
    std::fs::create_dir_all(&worktree).expect("wt");
    std::fs::write(
        worktree.join(".git"),
        format!("gitdir: {}\n", main.join(".git/worktrees/wt").display()),
    )
    .expect("gitfile");
    assert_eq!(main_checkout(&worktree), Some(main.clone()));
    let folders = launch_folders(&worktree);
    assert_eq!(folders.len(), 2);
    let server = McpServer {
        projects: Some(vec![main.to_string_lossy().into_owned()]),
        ..stdio_server("m1", "fs", &[])
    };
    assert!(in_scope(&server, "codex", &folders));
    assert_eq!(
        main_checkout(&main),
        None,
        "a normal checkout has a .git folder"
    );
}

// --- launch plan ---------------------------------------------------------------------------

#[test]
fn claude_gets_entries_with_values_by_reference_only() {
    let servers = [
        stdio_server("m1a", "github", &["GITHUB_TOKEN"]),
        http_server("m2b", "api", &["Authorization"]),
        McpServer {
            transport: Transport::Sse {
                url: "https://x.example/sse".into(),
                header_keys: vec![],
            },
            ..stdio_server("m3c", "events", &[])
        },
    ];
    let mut all = values("m1a", &[("GITHUB_TOKEN", SECRET)], &[]);
    all.extend(values("m2b", &[], &[("Authorization", "Bearer abc123")]));
    let plan = plan(&servers, &all, "claude", false, &["/p".into()], &[]);
    let config = serde_json::to_string(&plan.claude).expect("json");
    assert!(
        !config.contains(SECRET) && !config.contains("abc123"),
        "no value in the file"
    );
    assert_eq!(plan.claude["github"]["type"], "stdio");
    assert_eq!(plan.claude["github"]["command"], "npx");
    assert_eq!(
        plan.claude["github"]["env"]["GITHUB_TOKEN"],
        "${NOYCE_MCP_M1A_GITHUB_TOKEN}"
    );
    assert_eq!(plan.claude["api"]["type"], "http");
    assert_eq!(
        plan.claude["api"]["headers"]["Authorization"],
        "${NOYCE_MCP_M2B_H0}"
    );
    assert_eq!(plan.claude["events"]["type"], "sse");
    assert!(
        plan.env
            .contains(&("NOYCE_MCP_M1A_GITHUB_TOKEN".into(), SECRET.into()))
    );
    assert!(
        plan.env
            .contains(&("NOYCE_MCP_M2B_H0".into(), "Bearer abc123".into()))
    );
    assert_eq!(plan.attached.len(), 3);
    assert!(plan.skipped.is_empty());
    assert!(plan.codex_args.is_empty() && plan.acp.is_empty());
}

#[test]
fn codex_gets_overrides_and_header_values_through_the_environment() {
    let servers = [
        stdio_server("m1", "github", &["GITHUB_TOKEN"]),
        http_server("m2", "api", &["Authorization"]),
        McpServer {
            transport: Transport::Sse {
                url: "https://x.example/sse".into(),
                header_keys: vec![],
            },
            ..stdio_server("m3", "events", &[])
        },
    ];
    let mut all = values("m1", &[("GITHUB_TOKEN", "t\"q")], &[]);
    all.extend(values("m2", &[], &[("Authorization", "Bearer abc")]));
    let plan = plan(&servers, &all, "codex", false, &["/p".into()], &[]);
    assert_eq!(
        plan.codex_args,
        [
            "-c",
            r#"mcp_servers.github.command="npx""#,
            "-c",
            r#"mcp_servers.github.args=["-y", "@acme/mcp"]"#,
            "-c",
            r#"mcp_servers.github.env={GITHUB_TOKEN="t\"q"}"#,
            "-c",
            r#"mcp_servers.api.url="https://mcp.example.com/mcp""#,
            "-c",
            r#"mcp_servers.api.env_http_headers={"Authorization"="NOYCE_MCP_M2_H0"}"#,
        ]
    );
    assert!(!plan.codex_args.iter().any(|a| a.contains("Bearer abc")));
    assert_eq!(
        plan.env,
        [("NOYCE_MCP_M2_H0".to_owned(), "Bearer abc".to_owned())]
    );
    assert_eq!(plan.skipped.len(), 1);
    assert!(plan.skipped[0].reason.contains("not SSE"));
    // Every value parses as TOML, as Codex reads it.
    for pair in plan.codex_args.chunks(2) {
        let (_, value) = pair[1].split_once('=').expect("key=value");
        let doc = format!("v = {value}");
        assert!(doc.parse::<toml::Table>().is_ok(), "{doc}");
    }
}

#[test]
fn antigravity_gets_servers_per_chat_in_protocol_mode_and_through_its_list_in_a_terminal() {
    let servers = [
        stdio_server("m1", "github", &["GITHUB_TOKEN"]),
        http_server("m2", "api", &[]),
        stdio_server("m3", "plain", &[]),
        McpServer {
            transport: Transport::Sse {
                url: "https://x.example/sse".into(),
                header_keys: vec![],
            },
            ..stdio_server("m4", "events", &[])
        },
    ];
    let all = values("m1", &[("GITHUB_TOKEN", SECRET)], &[]);
    let terminal = plan(&servers, &all, "agy", false, &["/p".into()], &[]);
    assert_eq!(
        terminal
            .attached
            .iter()
            .map(|a| a.name.as_str())
            .collect::<Vec<_>>(),
        ["api", "plain"]
    );
    assert_eq!(
        terminal.agy_file["plain"],
        json!({"command": "npx", "args": ["-y", "@acme/mcp"], AGY_OWNED_KEY: true})
    );
    assert_eq!(
        terminal.agy_file["api"],
        json!({"serverUrl": "https://mcp.example.com/mcp", AGY_OWNED_KEY: true})
    );
    assert!(terminal.attached[0].note.as_deref() == Some(AGY_FILE_NOTE));
    assert_eq!(terminal.skipped.len(), 2);
    assert_eq!(
        terminal.skipped[0].reason, AGY_TERMINAL_VALUES,
        "values are never written to its file"
    );
    assert!(
        !serde_json::to_string(&terminal.agy_file)
            .expect("json")
            .contains(SECRET)
    );
    assert!(terminal.env.is_empty() && terminal.acp.is_empty() && terminal.claude.is_empty());

    let protocol = plan(&servers, &all, "antigravity", true, &["/p".into()], &[]);
    assert_eq!(
        protocol.acp[0],
        json!({"name": "github", "command": "npx", "args": ["-y", "@acme/mcp"], "env": [{"name": "GITHUB_TOKEN", "value": SECRET}]})
    );
    assert_eq!(protocol.acp.len(), 2);
    assert!(
        protocol.env.is_empty(),
        "values go over the protocol pipe, not the environment"
    );
    assert!(protocol.agy_file.is_empty());
    assert!(
        protocol
            .skipped
            .iter()
            .all(|s| s.reason.contains("only command (stdio)"))
    );
}

#[test]
fn antigravity_list_keeps_the_persons_entries_and_replaces_noyces() {
    let mut entries = Map::new();
    entries.insert(
        "fs".into(),
        json!({"command": "npx", "args": [], AGY_OWNED_KEY: true}),
    );
    let text = r#"{"theme":"x","mcpServers":{"mine":{"command":"node","args":["a.js"]},"old":{"command":"x",AGY_KEY:true}}}"#
        .replace("AGY_KEY", &format!("\"{AGY_OWNED_KEY}\""));
    let out = edit_agy_list(&text, &entries)
        .expect("ok")
        .expect("changed");
    let value: Value = serde_json::from_str(&out).expect("json");
    assert_eq!(value["theme"], "x");
    assert!(
        value["mcpServers"].get("mine").is_some(),
        "the person's entry stays"
    );
    assert!(
        value["mcpServers"].get("old").is_none(),
        "Noyce's earlier entry goes"
    );
    assert_eq!(value["mcpServers"]["fs"]["command"], "npx");
    assert_eq!(
        edit_agy_list(&out, &entries),
        Ok(None),
        "no change, no write"
    );
    let cleared = edit_agy_list(&out, &Map::new())
        .expect("ok")
        .expect("changed");
    assert!(
        serde_json::from_str::<Value>(&cleared).expect("json")["mcpServers"]
            .get("fs")
            .is_none()
    );
    assert_eq!(
        edit_agy_list("", &Map::new()),
        Ok(None),
        "an empty list stays untouched"
    );
    assert!(edit_agy_list("", &entries).expect("ok").is_some());
    assert!(edit_agy_list("{nope", &entries).is_err());
    // Its own entries are not offered for import and are not the person's servers.
    let mut scan = super::import::Scan::default();
    super::import::parse_gemini(&out, "/h/mcp_config.json", "Antigravity", &mut scan);
    assert!(
        scan.servers
            .iter()
            .find(|f| f.name == "fs")
            .is_some_and(|f| f.noyce)
    );
    assert!(
        scan.servers
            .iter()
            .find(|f| f.name == "mine")
            .is_some_and(|f| !f.noyce)
    );
}

#[test]
fn other_agents_get_nothing_but_are_told_why() {
    let servers = [stdio_server("m1", "fs", &[])];
    let plan = plan(
        &servers,
        &Values::new(),
        "opencode",
        false,
        &["/p".into()],
        &[],
    );
    assert!(plan.attached.is_empty() && plan.claude.is_empty() && plan.codex_args.is_empty());
    assert_eq!(plan.skipped[0].reason, OTHER_AGENTS);
    let none = super::plan(&servers, &Values::new(), "generic-cli:x", false, &[], &[]);
    assert_eq!(none.skipped.len(), 1);
}

#[test]
fn name_clashes_with_the_agents_own_servers() {
    let servers = [
        stdio_server("m1", "github", &[]),
        stdio_server("m2", "fs", &[]),
    ];
    let same = Transport::Stdio {
        command: "npx".into(),
        args: vec!["-y".into(), "@acme/mcp".into()],
        env_keys: vec!["OTHER".into()],
    };
    let different = Transport::Stdio {
        command: "node".into(),
        args: vec!["fs.js".into()],
        env_keys: vec![],
    };
    let own = vec![
        ("GitHub".to_owned(), same),
        ("fs".to_owned(), different.clone()),
        ("fs-noyce".to_owned(), different),
    ];
    let plan = plan(
        &servers,
        &Values::new(),
        "claude",
        false,
        &["/p".into()],
        &own,
    );
    assert_eq!(plan.skipped.len(), 1);
    assert!(plan.skipped[0].reason.contains("already has this server"));
    assert_eq!(plan.attached.len(), 1);
    assert_eq!(plan.attached[0].attached_as, "fs-noyce-2");
    assert!(
        plan.attached[0]
            .note
            .as_deref()
            .is_some_and(|n| n.contains("different server named fs"))
    );
    assert!(plan.claude.contains_key("fs-noyce-2"));
}

#[test]
fn a_server_whose_values_are_missing_is_skipped_with_a_fix() {
    let servers = [stdio_server("m1", "github", &["GITHUB_TOKEN"])];
    let plan = plan(
        &servers,
        &Values::new(),
        "claude",
        false,
        &["/p".into()],
        &[],
    );
    assert!(plan.attached.is_empty() && plan.claude.is_empty());
    assert!(plan.skipped[0].reason.contains("GITHUB_TOKEN"));
    assert!(plan.skipped[0].reason.contains("enter the value again"));
}

#[test]
fn scope_filters_the_plan() {
    let mut codex_only = stdio_server("m1", "a", &[]);
    codex_only.agents = Some(vec!["codex".into()]);
    let mut elsewhere = stdio_server("m2", "b", &[]);
    elsewhere.projects = Some(vec!["/other".into()]);
    let mut off = stdio_server("m3", "c", &[]);
    off.enabled = false;
    let here = stdio_server("m4", "d", &[]);
    let servers = [codex_only, elsewhere, off, here];
    let plan = plan(
        &servers,
        &Values::new(),
        "claude",
        false,
        &["/p".into()],
        &[],
    );
    assert_eq!(plan.claude.keys().collect::<Vec<_>>(), ["d"]);
    assert!(
        plan.skipped.is_empty(),
        "out of scope is not listed as skipped"
    );
}

#[test]
fn records_hold_names_only() {
    let servers = [stdio_server("m1", "github", &["GITHUB_TOKEN"])];
    let all = values("m1", &[("GITHUB_TOKEN", SECRET)], &[]);
    let plan = plan(&servers, &all, "claude", false, &["/p".into()], &[]);
    let record = record_for("claude", &plan, true);
    assert_eq!(record.agent, "claude-code");
    let text = serde_json::to_string(&record).expect("json");
    assert!(!text.contains(SECRET));
    let home = tempfile::tempdir().expect("home");
    let path = record_path(home.path(), "host-1");
    std::fs::create_dir_all(path.parent().expect("dir")).expect("mkdir");
    std::fs::write(&path, &text).expect("write");
    assert_eq!(read_record(home.path(), "host-1"), Some(record));
    assert_eq!(read_record(home.path(), "host-2"), None);
}

#[test]
fn a_record_says_what_the_agent_calls_noyces_tools() {
    let plan = Plan::default();
    let mut record = record_for("agy", &plan, true);
    assert_eq!(record.tools_name(), Some("noyce"));
    assert!(
        !serde_json::to_string(&record)
            .expect("json")
            .contains("noyce_name")
    );
    record.noyce_name = Some("noyce-launch".into());
    let text = serde_json::to_string(&record).expect("json");
    let read: Record = serde_json::from_str(&text).expect("record");
    assert_eq!(read.tools_name(), Some("noyce-launch"));
    assert_eq!(record_for("agy", &plan, false).tools_name(), None);
    // A record an earlier Noyce wrote has no name.
    let old =
        r#"{"agent":"antigravity","launched_at":"","noyce_tools":true,"attached":[],"skipped":[]}"#;
    let old: Record = serde_json::from_str(old).expect("record");
    assert_eq!(old.tools_name(), Some("noyce"));
}

// --- redaction -----------------------------------------------------------------------------

#[test]
fn redaction_hides_saved_values_and_token_shapes() {
    let line = format!("auth failed for {SECRET}; retry with --token abcdefabcdefabcdef");
    let out = redact(&line, &[SECRET]);
    assert!(!out.contains(SECRET), "{out}");
    assert!(out.contains("[hidden]"));
    assert!(!out.contains("abcdefabcdefabcdef"), "{out}");
    assert_eq!(
        redact("plain words", &["ab"]),
        "plain words",
        "very short values are not hunted"
    );
}

// --- import parsing ------------------------------------------------------------------------

#[test]
fn claude_user_settings_global_and_per_project() {
    let text = r#"{
      "mcpServers": {
        "github": {"type": "stdio", "command": "npx", "args": ["-y", "gh"], "env": {"GITHUB_TOKEN": "ghp_x"}},
        "remote": {"type": "http", "url": "https://r.example/mcp", "headers": {"Authorization": "Bearer y"}},
        "legacy": {"type": "sse", "url": "https://r.example/sse"},
        "noyce": {"type": "stdio", "command": "C:\\N\\noyce-hook.exe", "args": ["mcp-server"]},
        "broken": "not an object",
        "neither": {"type": "stdio"}
      },
      "projects": {
        "/home/me/app": {"mcpServers": {"fs": {"command": "node", "args": ["fs.js"]}}},
        "/home/me/other": {"allowedTools": []}
      }
    }"#;
    let mut scan = Scan::default();
    parse_claude_user(text, "/h/.claude.json", &mut scan);
    assert!(scan.problems.is_empty());
    let names: Vec<_> = scan.servers.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["github", "legacy", "noyce", "remote", "fs"]);
    let github = &scan.servers[0];
    assert_eq!(github.agent, "claude-code");
    assert_eq!(github.values.env["GITHUB_TOKEN"], "ghp_x");
    assert_eq!(github.transport.secret_keys(), ["GITHUB_TOKEN"]);
    assert!(github.origin.contains("user settings"));
    assert!(scan.servers[1].transport.kind() == "sse");
    assert!(scan.servers[2].noyce, "Noyce's own entry is recognised");
    assert_eq!(scan.servers[3].values.headers["Authorization"], "Bearer y");
    assert_eq!(scan.servers[4].project.as_deref(), Some("/home/me/app"));
    assert!(scan.servers[4].origin.contains("/home/me/app"));
    // Values never reach the app.
    let shown = serde_json::to_string(&scan).expect("json");
    assert!(
        !shown.contains("ghp_x") && !shown.contains("Bearer y"),
        "{shown}"
    );
}

#[test]
fn malformed_files_are_reported_not_fatal() {
    let mut scan = Scan::default();
    parse_claude_user("{ nope", "/h/.claude.json", &mut scan);
    parse_claude_user("[]", "/h/.claude.json", &mut scan);
    parse_mcp_json(r#"{"mcpServers": []}"#, "/p/.mcp.json", "/p", &mut scan);
    parse_codex(
        "[mcp_servers.x\ncommand = ",
        "/h/.codex/config.toml",
        &mut scan,
    );
    parse_codex("mcp_servers = 3", "/h/.codex/config.toml", &mut scan);
    parse_gemini("{,}", "/h/.gemini/settings.json", "Gemini", &mut scan);
    parse_gemini(
        r#"{"mcpServers": 1}"#,
        "/h/.gemini/settings.json",
        "Gemini",
        &mut scan,
    );
    parse_opencode(
        "{\"mcp\": [}",
        "/h/.config/opencode/opencode.json",
        None,
        &mut scan,
    );
    assert!(scan.servers.is_empty());
    assert_eq!(scan.problems.len(), 8);
    assert!(scan.problems[0].message.contains("line 1"));
    assert!(scan.problems[3].message.contains("TOML"));
    assert!(
        scan.problems
            .iter()
            .all(|p| p.message.contains("Noyce never changes it"))
    );
    // An empty Antigravity list (as agy leaves it) is not a problem.
    let mut empty = Scan::default();
    parse_gemini(
        "",
        "/h/.gemini/config/mcp_config.json",
        "Antigravity",
        &mut empty,
    );
    assert_eq!(empty, Scan::default());
}

#[test]
fn project_mcp_json() {
    let mut scan = Scan::default();
    parse_mcp_json(
        r#"{"mcpServers": {"db": {"command": "uvx", "args": ["db-mcp"], "env": {"DB_URL": "${DATABASE_URL}"}}}}"#,
        "/p/.mcp.json",
        "/p",
        &mut scan,
    );
    assert_eq!(scan.servers.len(), 1);
    assert_eq!(scan.servers[0].project.as_deref(), Some("/p"));
    assert!(scan.servers[0].origin.contains(".mcp.json"));
    assert!(
        scan.servers[0].notes[0].contains("environment variables"),
        "references are flagged"
    );
}

#[test]
fn codex_config_toml() {
    let text = r#"
model = "gpt-5"
[mcp_servers.node_repl]
command = "node"
args = ["repl.js", 3]
[mcp_servers.node_repl.env]
DEBUG = "1"
[mcp_servers.docs]
url = "https://docs.example/mcp"
http_headers = { "X-Key" = "k1" }
bearer_token_env_var = "DOCS_TOKEN"
[mcp_servers.off]
command = "x"
enabled = false
env_vars = ["HOME_TOKEN"]
[mcp_servers.weird]
nothing = true
"#;
    let mut scan = Scan::default();
    parse_codex(text, "/h/.codex/config.toml", &mut scan);
    assert!(scan.problems.is_empty());
    let names: Vec<_> = scan.servers.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["docs", "node_repl", "off"]);
    let docs = &scan.servers[0];
    assert_eq!(docs.transport.kind(), "http");
    assert_eq!(docs.values.headers["X-Key"], "k1");
    assert!(docs.notes[0].contains("environment variables"));
    let repl = &scan.servers[1];
    assert_eq!(
        repl.transport,
        Transport::Stdio {
            command: "node".into(),
            args: vec!["repl.js".into(), "3".into()],
            env_keys: vec!["DEBUG".into()]
        }
    );
    assert!(scan.servers[2].disabled);
    assert!(scan.servers[2].notes[0].contains("env_vars"));
}

#[test]
fn gemini_and_antigravity_lists() {
    let gemini = r#"{"mcpServers": {
        "a": {"command": "npx", "args": ["a"], "env": {"K": "v"}},
        "b": {"httpUrl": "https://b.example/mcp", "headers": {"Authorization": "x"}},
        "c": {"url": "https://c.example/sse"},
        "d": {"serverUrl": "https://d.example/mcp", "disabled": true}
    }}"#;
    let mut scan = Scan::default();
    parse_gemini(
        gemini,
        "/h/.gemini/settings.json",
        "Gemini CLI settings",
        &mut scan,
    );
    let kinds: Vec<_> = scan
        .servers
        .iter()
        .map(|s| (s.name.as_str(), s.transport.kind()))
        .collect();
    assert_eq!(
        kinds,
        [("a", "stdio"), ("b", "http"), ("c", "sse"), ("d", "http")]
    );
    assert!(scan.servers[3].disabled);
    assert!(scan.servers.iter().all(|s| s.agent == "antigravity"));
}

#[test]
fn opencode_with_comments() {
    let text = r#"{
      // my servers
      "$schema": "https://opencode.ai/config.json", /* trailing */
      "mcp": {
        "local-one": {"type": "local", "command": ["bun", "x", "srv"], "environment": {"A": "b // not a comment"}, "enabled": true},
        "remote-one": {"type": "remote", "url": "https://o.example/mcp", "headers": {"H": "v"}, "enabled": false},
        "empty": {"type": "local", "command": []}
      }
    }"#;
    assert!(strip_json_comments(text).contains("b // not a comment"));
    let mut scan = Scan::default();
    parse_opencode(text, "/h/.config/opencode/opencode.json", None, &mut scan);
    assert!(scan.problems.is_empty(), "{:?}", scan.problems);
    assert_eq!(scan.servers.len(), 2);
    assert_eq!(
        scan.servers[0].transport,
        Transport::Stdio {
            command: "bun".into(),
            args: vec!["x".into(), "srv".into()],
            env_keys: vec!["A".into()]
        }
    );
    assert!(scan.servers[1].disabled);
    assert_eq!(scan.servers[1].agent, "opencode");
}

#[test]
fn scanning_reads_every_location_and_changes_nothing() {
    let home = tempfile::tempdir().expect("home");
    let project = tempfile::tempdir().expect("project");
    let locations = Locations {
        claude_user: home.path().join(".claude.json"),
        codex: home.path().join(".codex/config.toml"),
        gemini_settings: home.path().join(".gemini/settings.json"),
        antigravity: home.path().join(".gemini/config/mcp_config.json"),
        opencode: vec![home.path().join(".config/opencode/opencode.json")],
    };
    let files = [
        (
            locations.claude_user.clone(),
            r#"{"mcpServers":{"a":{"command":"x"}}}"#,
        ),
        (
            locations.codex.clone(),
            "[mcp_servers.b]\ncommand = \"y\"\n",
        ),
        (locations.gemini_settings.clone(), "{ broken"),
        (
            locations.antigravity.clone(),
            r#"{"mcpServers":{"c":{"serverUrl":"https://c.example/mcp"}}}"#,
        ),
        (
            locations.opencode[0].clone(),
            r#"{"mcp":{"d":{"type":"local","command":["z"]}}}"#,
        ),
        (
            project.path().join(".mcp.json"),
            r#"{"mcpServers":{"e":{"command":"w"}}}"#,
        ),
    ];
    for (path, text) in &files {
        std::fs::create_dir_all(path.parent().expect("dir")).expect("mkdir");
        std::fs::write(path, text).expect("write");
    }
    let before: Vec<_> = files
        .iter()
        .map(|(p, _)| {
            (
                std::fs::read(p).expect("read"),
                std::fs::metadata(p)
                    .expect("meta")
                    .modified()
                    .expect("time"),
            )
        })
        .collect();
    let folder = project.path().to_string_lossy().into_owned();
    let found = scan(&locations, &[folder.clone(), folder]);
    let names: Vec<_> = found.servers.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["a", "b", "c", "d", "e"]);
    assert_eq!(found.problems.len(), 1);
    assert!(found.problems[0].path.ends_with("settings.json"));
    let after: Vec<_> = files
        .iter()
        .map(|(p, _)| {
            (
                std::fs::read(p).expect("read"),
                std::fs::metadata(p)
                    .expect("meta")
                    .modified()
                    .expect("time"),
            )
        })
        .collect();
    assert_eq!(before, after, "import never modifies an agent's files");
}

#[test]
fn own_servers_for_a_launch() {
    let home = tempfile::tempdir().expect("home");
    let repo = tempfile::tempdir().expect("repo");
    let repo_text = repo.path().to_string_lossy().into_owned();
    let claude = json!({
        "mcpServers": {"global": {"command": "g"}},
        "projects": {
            repo_text.clone(): {"mcpServers": {"here": {"command": "h"}}},
            "/elsewhere": {"mcpServers": {"there": {"command": "t"}}}
        }
    });
    std::fs::write(home.path().join(".claude.json"), claude.to_string()).expect("write");
    std::fs::write(
        repo.path().join(".mcp.json"),
        r#"{"mcpServers":{"shared":{"command":"s"}}}"#,
    )
    .expect("write");
    std::fs::create_dir_all(home.path().join(".codex")).expect("mkdir");
    std::fs::write(
        home.path().join(".codex/config.toml"),
        "[mcp_servers.cx]\ncommand = \"c\"\n",
    )
    .expect("write");
    let names = |agent| {
        own_servers(agent, repo.path(), home.path())
            .into_iter()
            .map(|(n, _)| n)
            .collect::<Vec<_>>()
    };
    if std::env::var_os("CLAUDE_CONFIG_DIR").is_none() {
        assert_eq!(names("claude"), ["global", "here", "shared"]);
    }
    if std::env::var_os("CODEX_HOME").is_none() {
        assert_eq!(names("codex"), ["cx"]);
    }
    assert!(names("opencode").is_empty());
}

#[test]
fn imported_servers_get_a_free_name_and_keep_project_scope() {
    let mut scan = Scan::default();
    parse_mcp_json(
        r#"{"mcpServers":{"my server!":{"command":"x"},"noyce":{"command":"node","args":["mine.js"]}}}"#,
        "/p/.mcp.json",
        "/p",
        &mut scan,
    );
    let existing = [stdio_server("m1", "my-server-", &[])];
    let first = to_managed(&scan.servers[0], &existing, "m2".into());
    assert_eq!(first.name, "my-server--2");
    assert_eq!(first.projects, Some(vec!["/p".to_owned()]));
    assert!(
        first
            .imported_from
            .as_deref()
            .is_some_and(|f| f.contains(".mcp.json"))
    );
    assert_eq!(validate(&first, &existing), Ok(()));
    let foreign_noyce = to_managed(&scan.servers[1], &existing, "m3".into());
    assert_eq!(
        foreign_noyce.name, "noyce-2",
        "the reserved name is never reused"
    );
    assert!(
        !scan.servers[1].noyce,
        "a person's own server called noyce is not Noyce's"
    );
}

// --- handshake -----------------------------------------------------------------------------

fn fixture() -> Option<(String, String)> {
    let script = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/mcp/tiny-mcp-server.mjs"
    );
    let node_ok = std::process::Command::new("node")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !node_ok {
        eprintln!("node is not installed; the stdio handshake tests need it");
        return None;
    }
    Some(("node".to_owned(), script.to_owned()))
}

fn fixture_server(node: &str, script: &str, env_keys: &[&str]) -> McpServer {
    McpServer {
        transport: Transport::Stdio {
            command: node.into(),
            args: vec![script.into()],
            env_keys: env_keys.iter().map(|k| (*k).to_owned()).collect(),
        },
        ..stdio_server("m1", "tiny", &[])
    }
}

fn env_values(pairs: &[(&str, &str)]) -> ServerValues {
    ServerValues {
        env: pairs
            .iter()
            .map(|(k, v)| ((*k).into(), (*v).into()))
            .collect(),
        headers: BTreeMap::new(),
    }
}

#[tokio::test]
async fn handshake_with_a_real_stdio_server() {
    let Some((node, script)) = fixture() else {
        return;
    };
    let dir = tempfile::tempdir().expect("dir");
    let log = dir.path().join("log.txt");
    let server = fixture_server(&node, &script, &["TINY_MCP_LOG", "TINY_MCP_CHECK", "PROBE"]);
    let given = env_values(&[
        ("TINY_MCP_LOG", log.to_str().expect("utf8")),
        ("TINY_MCP_CHECK", "PROBE"),
        ("PROBE", "s3cret"),
    ]);
    let outcome = handshake::test(&server, &given, dir.path(), Duration::from_secs(20)).await;
    assert!(outcome.ok, "{outcome:?}");
    assert_eq!(outcome.tools, ["probe_echo", "probe_time"]);
    assert_eq!(outcome.server.as_deref(), Some("tiny-mcp-server"));
    assert_eq!(outcome.message, "Connected. The server offers 2 tools.");
    let log = std::fs::read_to_string(log).expect("log");
    assert!(
        log.contains("PROBE=set(length 6)"),
        "the value reached the server: {log}"
    );
    assert!(log.contains("request initialize from noyce"));
    assert!(log.contains("request tools/list"));
}

#[tokio::test]
async fn handshake_reports_an_exit_with_redacted_stderr() {
    let Some((node, script)) = fixture() else {
        return;
    };
    let server = fixture_server(&node, &script, &["TINY_MCP_MODE", "TINY_MCP_SECRET"]);
    let given = env_values(&[("TINY_MCP_MODE", "exit"), ("TINY_MCP_SECRET", SECRET)]);
    let dir = tempfile::tempdir().expect("dir");
    let outcome = handshake::test(&server, &given, dir.path(), Duration::from_secs(20)).await;
    assert!(!outcome.ok);
    assert!(
        outcome.message.contains("exit code 3"),
        "{}",
        outcome.message
    );
    assert!(
        outcome
            .details
            .iter()
            .any(|l| l.contains("could not sign in")),
        "{:?}",
        outcome.details
    );
    let all = format!("{} {:?}", outcome.message, outcome.details);
    assert!(!all.contains(SECRET), "the saved value never shows: {all}");
}

#[tokio::test]
async fn handshake_times_out() {
    let Some((node, script)) = fixture() else {
        return;
    };
    let server = fixture_server(&node, &script, &["TINY_MCP_MODE"]);
    let given = env_values(&[("TINY_MCP_MODE", "hang")]);
    let dir = tempfile::tempdir().expect("dir");
    let outcome = handshake::test(&server, &given, dir.path(), Duration::from_secs(2)).await;
    assert!(!outcome.ok);
    assert!(
        outcome.message.contains("did not answer within 2 seconds"),
        "{}",
        outcome.message
    );
}

#[tokio::test]
async fn handshake_stops_an_endless_output_line_before_the_time_limit() {
    let Some((node, script)) = fixture() else {
        return;
    };
    let server = fixture_server(&node, &script, &["TINY_MCP_MODE"]);
    let given = env_values(&[("TINY_MCP_MODE", "flood")]);
    let dir = tempfile::tempdir().expect("dir");
    let started = std::time::Instant::now();
    let outcome = handshake::test(&server, &given, dir.path(), Duration::from_secs(60)).await;
    assert!(!outcome.ok);
    assert!(
        outcome.message.contains("larger than a test accepts"),
        "{}",
        outcome.message
    );
    assert!(
        started.elapsed() < Duration::from_secs(50),
        "it did not wait for the limit"
    );
    assert!(
        outcome.details.iter().all(|line| line.len() < 1000),
        "stderr lines are kept short: {:?}",
        outcome.details.iter().map(String::len).collect::<Vec<_>>()
    );
}

#[tokio::test]
async fn handshake_reports_a_missing_program_and_missing_values() {
    // A full path in an empty folder: no PATH search, so a PATH entry the machine cannot read
    // (a WSL `/mnt/c` mount that answers every lookup with an I/O error) cannot change it.
    let dir = tempfile::tempdir().expect("dir");
    let missing = dir.path().join("noyce-no-such-program-xyz");
    let server = McpServer {
        transport: Transport::Stdio {
            command: missing.to_string_lossy().into_owned(),
            args: vec![],
            env_keys: vec![],
        },
        ..stdio_server("m1", "x", &[])
    };
    let outcome = handshake::test(
        &server,
        &ServerValues::default(),
        dir.path(),
        Duration::from_secs(5),
    )
    .await;
    assert!(!outcome.ok);
    assert!(
        outcome.message.contains("could not find the program"),
        "{}",
        outcome.message
    );
    let needs = stdio_server("m1", "x", &["TOKEN"]);
    let outcome = handshake::test(
        &needs,
        &ServerValues::default(),
        dir.path(),
        Duration::from_secs(5),
    )
    .await;
    assert!(outcome.message.contains("no saved value for TOKEN"));
}

/// A minimal streamable HTTP MCP server that wants `Authorization: Bearer good`, answering in
/// JSON or, when `sse`, as an event stream.
async fn http_fixture(sse: bool) -> (String, tokio::task::JoinHandle<()>) {
    use axum::http::{HeaderMap, StatusCode};
    use axum::response::IntoResponse;
    let app = axum::Router::new().route(
        "/mcp",
        axum::routing::post(move |headers: HeaderMap, body: String| async move {
            if headers.get("authorization").and_then(|v| v.to_str().ok()) != Some("Bearer good") {
                return StatusCode::UNAUTHORIZED.into_response();
            }
            let request: Value = serde_json::from_str(&body).unwrap_or_default();
            let Some(id) = request.get("id").cloned() else {
                return StatusCode::ACCEPTED.into_response();
            };
            let result = match request["method"].as_str() {
                Some("initialize") => json!({"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}, "serverInfo": {"name": "http-fixture"}}),
                Some("tools/list") if request["params"]["cursor"].is_null() => json!({"tools": [{"name": "one"}], "nextCursor": "p2"}),
                Some("tools/list") => json!({"tools": [{"name": "two"}]}),
                _ => json!({}),
            };
            let answer = json!({"jsonrpc": "2.0", "id": id, "result": result});
            if sse {
                (
                    [("content-type", "text/event-stream"), ("mcp-session-id", "s1")],
                    format!("event: message\ndata: {answer}\n\n"),
                )
                    .into_response()
            } else {
                ([("content-type", "application/json")], answer.to_string()).into_response()
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (format!("http://{addr}/mcp"), task)
}

#[tokio::test]
async fn handshake_over_http_json_and_event_stream_with_auth() {
    for sse_answers in [false, true] {
        let (url, task) = http_fixture(sse_answers).await;
        let server = McpServer {
            transport: Transport::Http {
                url: url.clone(),
                header_keys: vec!["Authorization".into()],
            },
            ..stdio_server("m1", "remote", &[])
        };
        let good = ServerValues {
            env: BTreeMap::new(),
            headers: [("Authorization".to_owned(), "Bearer good".to_owned())].into(),
        };
        let dir = tempfile::tempdir().expect("dir");
        let outcome = handshake::test(&server, &good, dir.path(), Duration::from_secs(10)).await;
        assert!(outcome.ok, "{outcome:?}");
        assert_eq!(outcome.tools, ["one", "two"], "every page is read");
        let bad = ServerValues {
            env: BTreeMap::new(),
            headers: [("Authorization".to_owned(), "Bearer wrong".to_owned())].into(),
        };
        let outcome = handshake::test(&server, &bad, dir.path(), Duration::from_secs(10)).await;
        assert!(!outcome.ok);
        assert!(
            outcome.message.contains("refused the sign-in (HTTP 401)"),
            "{}",
            outcome.message
        );
        assert!(!outcome.message.contains("wrong"));
        task.abort();
    }
}

#[tokio::test]
async fn handshake_reports_404_and_unreachable_addresses() {
    let (url, task) = http_fixture(false).await;
    let missing = McpServer {
        transport: Transport::Http {
            url: url.replace("/mcp", "/nothing"),
            header_keys: vec![],
        },
        ..stdio_server("m1", "remote", &[])
    };
    let dir = tempfile::tempdir().expect("dir");
    let outcome = handshake::test(
        &missing,
        &ServerValues::default(),
        dir.path(),
        Duration::from_secs(10),
    )
    .await;
    assert!(outcome.message.contains("HTTP 404"), "{}", outcome.message);
    task.abort();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    drop(listener);
    let closed = McpServer {
        transport: Transport::Http {
            url: format!("http://127.0.0.1:{port}/mcp"),
            header_keys: vec![],
        },
        ..stdio_server("m1", "remote", &[])
    };
    let outcome = handshake::test(
        &closed,
        &ServerValues::default(),
        dir.path(),
        Duration::from_secs(10),
    )
    .await;
    assert!(
        outcome
            .message
            .starts_with("Could not connect to 127.0.0.1"),
        "{}",
        outcome.message
    );
}

//! End-to-end check with the real agent CLIs: builds each launch exactly as Noyce does
//! ([`super::plan`] and [`crate::agent_tools::launch_args_with`]) for the tiny fixture server,
//! runs the agent, and checks that it saw the server's tools and that the saved value reached
//! the server (its log records only the value's length).
//!
//! Ignored by default; it spends a little agent quota. Run with
//! `cargo test -p noyce-pty --lib mcp_servers::e2e -- --ignored --nocapture` and:
//!
//! - `NOYCE_E2E_CLAUDE`: the `claude` program (Linux or WSL).
//! - `NOYCE_E2E_CODEX`, `NOYCE_E2E_AGY`: Windows `codex.exe` / `agy.exe`, run through WSL
//!   interop, with `NOYCE_E2E_WIN_NODE`, `NOYCE_E2E_WIN_FIXTURE` and `NOYCE_E2E_WIN_DIR` (a
//!   Windows folder, as both `C:\...` and its `/mnt/c/...` form joined by `|`).

use super::*;
use std::process::Command;

const SECRET: &str = "e2e-secret-value-42";

fn server(id: &str, command: &str, script: &str, log: &str) -> (McpServer, Values) {
    let server = McpServer {
        id: id.into(),
        name: "probe".into(),
        enabled: true,
        transport: Transport::Stdio {
            command: command.into(),
            args: vec![script.into()],
            env_keys: vec![
                "TINY_MCP_LOG".into(),
                "TINY_MCP_CHECK".into(),
                "PROBE_TOKEN".into(),
            ],
        },
        agents: None,
        projects: None,
        imported_from: None,
    };
    let mut values = Values::new();
    values.insert(
        id.into(),
        ServerValues {
            env: [
                ("TINY_MCP_LOG".to_owned(), log.to_owned()),
                ("TINY_MCP_CHECK".to_owned(), "PROBE_TOKEN".to_owned()),
                ("PROBE_TOKEN".to_owned(), SECRET.to_owned()),
            ]
            .into(),
            headers: BTreeMap::new(),
        },
    );
    (server, values)
}

fn check_log(path: &Path, agent: &str) {
    let log = std::fs::read_to_string(path).unwrap_or_default();
    println!("[{agent}] fixture server log:\n{log}");
    assert!(
        log.contains(&format!("PROBE_TOKEN=set(length {})", SECRET.len())),
        "{agent}: the saved value did not reach the server"
    );
    assert!(log.contains("request tools/list"), "{agent}: no tools/list");
    assert!(!log.contains(SECRET), "the log never holds the value");
}

#[test]
#[ignore = "runs the real Claude Code CLI"]
fn claude_code_sees_the_managed_server() {
    let claude = std::env::var("NOYCE_E2E_CLAUDE").expect("set NOYCE_E2E_CLAUDE");
    let dir = tempfile::tempdir().expect("dir");
    let log = dir.path().join("claude.log");
    let script = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/mcp/tiny-mcp-server.mjs"
    );
    let (server, values) = server("me2e01", "node", script, log.to_str().expect("utf8"));
    let folder = dir.path().to_string_lossy().into_owned();
    let plan = plan(&[server], &values, "claude", false, &[folder], &[]);
    let config_path = dir.path().join("agent-tools.json");
    let args =
        crate::agent_tools::launch_args_with(false, "claude", None, false, &plan, |config| {
            let text = config.to_string();
            assert!(!text.contains(SECRET), "the config file holds no value");
            std::fs::write(&config_path, text).ok()?;
            Some(config_path.to_string_lossy().into_owned())
        });
    println!("[claude] launch args: {args:?}");
    println!(
        "[claude] env names: {:?}",
        plan.env.iter().map(|(k, _)| k).collect::<Vec<_>>()
    );
    let output = Command::new(claude)
        .args([
            "-p",
            "Reply with just OK.",
            "--output-format",
            "stream-json",
            "--verbose",
            "--model",
            "haiku",
            "--max-turns",
            "1",
        ])
        .args(&args)
        .envs(plan.env.iter().map(|(k, v)| (k, v)))
        .current_dir(dir.path())
        .output()
        .expect("run claude");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let init: Value = stdout
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|v| v["subtype"] == "init")
        .expect("init event");
    let tools: Vec<&str> = init["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .filter_map(Value::as_str)
        .filter(|t| t.starts_with("mcp__probe__"))
        .collect();
    println!("[claude] mcp_servers: {}", init["mcp_servers"]);
    println!("[claude] probe tools visible to the agent: {tools:?}");
    assert_eq!(tools, ["mcp__probe__probe_echo", "mcp__probe__probe_time"]);
    check_log(&log, "claude");
}

struct Windows {
    node: String,
    fixture: String,
    dir_win: String,
    dir_wsl: PathBuf,
}

fn windows() -> Windows {
    let var = |name: &str| std::env::var(name).expect("set the NOYCE_E2E_WIN_* variables");
    let dir = var("NOYCE_E2E_WIN_DIR");
    let (win, wsl) = dir.split_once('|').expect("C:\\dir|/mnt/c/dir");
    Windows {
        node: var("NOYCE_E2E_WIN_NODE"),
        fixture: var("NOYCE_E2E_WIN_FIXTURE"),
        dir_win: win.to_owned(),
        dir_wsl: PathBuf::from(wsl),
    }
}

#[test]
#[ignore = "runs the real Codex CLI"]
fn codex_sees_the_managed_server() {
    let codex = std::env::var("NOYCE_E2E_CODEX").expect("set NOYCE_E2E_CODEX");
    let win = windows();
    let log_name = "codex-e2e.log";
    let _ = std::fs::remove_file(win.dir_wsl.join(log_name));
    let (server, values) = server(
        "me2e02",
        &win.node,
        &win.fixture,
        &format!("{}\\{log_name}", win.dir_win),
    );
    let plan = plan(
        &[server],
        &values,
        "codex",
        false,
        std::slice::from_ref(&win.dir_win),
        &[],
    );
    let args = crate::agent_tools::launch_args_with(false, "codex", None, false, &plan, |_| None);
    let shown: Vec<String> = args.iter().map(|a| a.replace(SECRET, "<value>")).collect();
    println!("[codex] launch args (value hidden here): {shown:?}");
    let output = Command::new(codex)
        .args(["exec", "--skip-git-repo-check", "--json", "-c", "model_reasoning_effort=\"low\""])
        .args(&args)
        .arg("List the names of the tools you have from the MCP server named probe, comma separated, nothing else. Do not call them.")
        .current_dir(&win.dir_wsl)
        .stdin(std::process::Stdio::null())
        .output()
        .expect("run codex");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let answer: Vec<String> = stdout
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter_map(|v| v["item"]["text"].as_str().map(str::to_owned))
        .collect();
    println!("[codex] agent answer: {answer:?}");
    let all = answer.join(" ");
    assert!(
        all.contains("probe_echo") && all.contains("probe_time"),
        "{stdout}"
    );
    check_log(&win.dir_wsl.join(log_name), "codex");
}

#[test]
#[ignore = "runs the real Antigravity CLI in ACP mode (no model call)"]
fn antigravity_protocol_mode_starts_the_managed_server() {
    use std::io::{BufRead, BufReader, Write};
    let agy = std::env::var("NOYCE_E2E_AGY").expect("set NOYCE_E2E_AGY");
    let win = windows();
    let log_name = "agy-e2e.log";
    let _ = std::fs::remove_file(win.dir_wsl.join(log_name));
    let (server, values) = server(
        "me2e03",
        &win.node,
        &win.fixture,
        &format!("{}\\{log_name}", win.dir_win),
    );
    let plan = plan(
        &[server],
        &values,
        "agy",
        true,
        std::slice::from_ref(&win.dir_win),
        &[],
    );
    set_acp_servers(plan.acp.clone());
    let mut child = Command::new(agy)
        .arg("acp")
        .current_dir(&win.dir_wsl)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("run agy");
    let mut stdin = child.stdin.take().expect("stdin");
    let mut lines = BufReader::new(child.stdout.take().expect("stdout")).lines();
    let mut wait_for = |id: u64| loop {
        let line = lines.next().expect("answer").expect("line");
        if let Ok(v) = serde_json::from_str::<Value>(&line)
            && v["id"] == id
        {
            return v;
        }
    };
    writeln!(stdin, "{}", json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": 1, "clientCapabilities": {}}})).expect("write");
    wait_for(1);
    // The same params the protocol host sends.
    let params = json!({"cwd": win.dir_win, "mcpServers": acp_servers()});
    writeln!(
        stdin,
        "{}",
        json!({"jsonrpc": "2.0", "id": 2, "method": "session/new", "params": params})
    )
    .expect("write");
    let session = wait_for(2);
    println!(
        "[antigravity] session/new answered: {}",
        session.get("result").is_some()
    );
    assert!(session.get("result").is_some(), "{session}");
    std::thread::sleep(std::time::Duration::from_secs(6));
    let _ = child.kill();
    let _ = child.wait();
    check_log(&win.dir_wsl.join(log_name), "antigravity");
}

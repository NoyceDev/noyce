//! "Test" for one server: start it (or connect to it), run the MCP `initialize` and
//! `tools/list` handshake within a time limit, and say what happened in plain words.

use super::{McpServer, ServerValues, Transport, redact};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

/// Protocol version Noyce asks for; servers answer with the one they speak.
const PROTOCOL_VERSION: &str = "2025-06-18";
/// Most `tools/list` pages read.
const MAX_PAGES: usize = 20;
/// Last stderr lines kept for an error.
const STDERR_LINES: usize = 8;

/// What a test found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Outcome {
    /// Whether the handshake finished.
    pub ok: bool,
    /// The name the server gave for itself.
    pub server: Option<String>,
    /// Tool names it offers.
    pub tools: Vec<String>,
    /// What happened and, on failure, what to do.
    pub message: String,
    /// Extra lines (the server's last error output), with saved values hidden.
    pub details: Vec<String>,
}

impl Outcome {
    fn failed(message: impl Into<String>) -> Self {
        Self {
            ok: false,
            server: None,
            tools: Vec::new(),
            message: message.into(),
            details: Vec::new(),
        }
    }
}

#[derive(Debug)]
enum Failure {
    /// The connection or the process output ended.
    Closed,
    /// An HTTP status other than success.
    Status(u16),
    /// Could not connect, with the reason.
    Connect(String),
    /// The server answered a request with a JSON-RPC error.
    Rpc(String, String),
    /// The answer was not MCP.
    BadReply(String),
}

fn initialize_params() -> Value {
    json!({
        "protocolVersion": PROTOCOL_VERSION,
        "capabilities": {},
        "clientInfo": {"name": "noyce", "version": env!("CARGO_PKG_VERSION")},
    })
}

fn rpc_result(message: &Value, method: &str) -> Result<Value, Failure> {
    if let Some(error) = message.get("error") {
        let text = error
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("no message")
            .to_owned();
        return Err(Failure::Rpc(method.to_owned(), text));
    }
    message
        .get("result")
        .cloned()
        .ok_or_else(|| Failure::BadReply(format!("its answer to {method} has no result")))
}

/// Runs the handshake over `conn`: initialize, initialized, then every `tools/list` page.
async fn handshake<C: Conn>(conn: &mut C) -> Result<(Option<String>, Vec<String>), Failure> {
    let init = conn.request(1, "initialize", initialize_params()).await?;
    let init = rpc_result(&init, "initialize")?;
    let server = init
        .get("serverInfo")
        .and_then(|info| info.get("name"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    if let Some(version) = init.get("protocolVersion").and_then(Value::as_str) {
        conn.set_protocol(version);
    }
    conn.notify("notifications/initialized").await?;
    let mut tools = Vec::new();
    let mut cursor: Option<String> = None;
    for page in 0..MAX_PAGES {
        let params = cursor
            .as_ref()
            .map_or_else(|| json!({}), |c| json!({"cursor": c}));
        let id = 2 + u64::try_from(page).unwrap_or(0);
        let reply = conn.request(id, "tools/list", params).await?;
        let result = rpc_result(&reply, "tools/list")?;
        let Some(items) = result.get("tools").and_then(Value::as_array) else {
            return Err(Failure::BadReply(
                "its tools/list answer has no tools list".into(),
            ));
        };
        tools.extend(
            items
                .iter()
                .filter_map(|tool| tool.get("name").and_then(Value::as_str))
                .map(str::to_owned),
        );
        cursor = result
            .get("nextCursor")
            .and_then(Value::as_str)
            .filter(|c| !c.is_empty())
            .map(str::to_owned);
        if cursor.is_none() {
            break;
        }
    }
    Ok((server, tools))
}

trait Conn {
    async fn request(&mut self, id: u64, method: &str, params: Value) -> Result<Value, Failure>;
    async fn notify(&mut self, method: &str) -> Result<(), Failure>;
    fn set_protocol(&mut self, _version: &str) {}
}

// ---------------------------------------------------------------------------------------------
// stdio
// ---------------------------------------------------------------------------------------------

struct StdioConn {
    stdin: tokio::process::ChildStdin,
    lines: tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
}

impl StdioConn {
    async fn send(&mut self, message: &Value) -> Result<(), Failure> {
        let mut line = message.to_string();
        line.push('\n');
        self.stdin
            .write_all(line.as_bytes())
            .await
            .map_err(|_| Failure::Closed)?;
        self.stdin.flush().await.map_err(|_| Failure::Closed)
    }
}

impl Conn for StdioConn {
    async fn request(&mut self, id: u64, method: &str, params: Value) -> Result<Value, Failure> {
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .await?;
        loop {
            let Some(line) = self.lines.next_line().await.map_err(|_| Failure::Closed)? else {
                return Err(Failure::Closed);
            };
            // Lines that are not JSON (a banner printed to stdout) are passed over.
            let Ok(message) = serde_json::from_str::<Value>(line.trim()) else {
                continue;
            };
            if message.get("id").and_then(Value::as_u64) == Some(id)
                && message.get("method").is_none()
            {
                return Ok(message);
            }
            // A request from the server (roots, sampling): Noyce offers none of these.
            if let (Some(request_id), Some(_)) = (message.get("id"), message.get("method")) {
                let answer = json!({"jsonrpc": "2.0", "id": request_id, "error": {"code": -32601, "message": "Not supported by Noyce's test"}});
                self.send(&answer).await?;
            }
        }
    }

    async fn notify(&mut self, method: &str) -> Result<(), Failure> {
        self.send(&json!({"jsonrpc": "2.0", "method": method}))
            .await
    }
}

/// The program to start for `command`. On Windows a bare name is looked up on PATH with the
/// script extensions too, so `npx` finds `npx.cmd` (which the standard library then runs
/// through cmd.exe with safe quoting).
fn program(command: &str) -> PathBuf {
    #[cfg(windows)]
    {
        let path = Path::new(command);
        if path.extension().is_none()
            && path.components().count() == 1
            && let Some(paths) = std::env::var_os("PATH")
        {
            for dir in std::env::split_paths(&paths) {
                for ext in ["exe", "cmd", "bat", "com"] {
                    let candidate = dir.join(format!("{command}.{ext}"));
                    if candidate.is_file() {
                        return candidate;
                    }
                }
            }
        }
    }
    PathBuf::from(command)
}

fn spawn_failure(command: &str, error: &std::io::Error) -> Outcome {
    let message = match error.kind() {
        std::io::ErrorKind::NotFound => format!(
            "Noyce could not find the program \"{command}\". Install it, or enter its full path in Command. If you just installed it, restart Noyce so it sees the new PATH."
        ),
        std::io::ErrorKind::PermissionDenied => format!(
            "\"{command}\" could not be started: permission denied. Check that it is a program your account can run."
        ),
        _ => format!(
            "\"{command}\" could not be started ({error}). Check the command and try again."
        ),
    };
    Outcome::failed(message)
}

async fn test_stdio(
    command: &str,
    args: &[String],
    env: &BTreeMap<String, String>,
    cwd: &Path,
    limit: Duration,
) -> Outcome {
    let mut cmd = tokio::process::Command::new(program(command));
    cmd.args(args)
        .envs(env)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    if cwd.is_dir() {
        cmd.current_dir(cwd);
    }
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(error) => return spawn_failure(command, &error),
    };
    let (Some(stdin), Some(stdout), Some(stderr)) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        let _ = child.kill().await;
        return Outcome::failed("The server's input and output could not be opened. Try again.");
    };
    let tail: Arc<Mutex<VecDeque<String>>> = Arc::default();
    let collector = {
        let tail = Arc::clone(&tail);
        tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let mut tail = tail.lock().unwrap_or_else(PoisonError::into_inner);
                if tail.len() == STDERR_LINES {
                    tail.pop_front();
                }
                tail.push_back(line.chars().take(400).collect());
            }
        })
    };
    let mut conn = StdioConn {
        stdin,
        lines: BufReader::new(stdout).lines(),
    };
    let result = tokio::time::timeout(limit, handshake(&mut conn)).await;
    drop(conn);
    let exit = match &result {
        Ok(Err(Failure::Closed)) => tokio::time::timeout(Duration::from_secs(3), child.wait())
            .await
            .ok()
            .and_then(Result::ok),
        _ => None,
    };
    let _ = child.kill().await;
    let _ = tokio::time::timeout(Duration::from_secs(1), collector).await;
    let secrets: Vec<&str> = env.values().map(String::as_str).collect();
    let details: Vec<String> = tail
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .filter(|line| !line.trim().is_empty())
        .map(|line| redact(line, &secrets))
        .collect();
    match result {
        Ok(Ok((server, tools))) => success(server, tools),
        Ok(Err(Failure::Closed)) => {
            let ended = match exit.and_then(|status| status.code()) {
                Some(code) => {
                    format!("The server stopped with exit code {code} before it finished starting.")
                }
                None => "The server closed its output before it finished starting.".to_owned(),
            };
            let next = if details.is_empty() {
                " It printed no error. Run the same command in a terminal to see what happens."
            } else {
                " Its last messages are below; they usually say what is missing (a package, a value or a sign-in)."
            };
            Outcome {
                details,
                ..Outcome::failed(format!("{ended}{next}"))
            }
        }
        Ok(Err(failure)) => Outcome {
            details,
            ..Outcome::failed(describe(&failure, &secrets))
        },
        Err(_) => Outcome {
            details,
            ..Outcome::failed(format!(
                "The server did not answer within {} seconds. If it downloads packages the first time (npx, uvx), wait a minute and test again. Otherwise run the command in a terminal to see whether it starts.",
                limit.as_secs()
            ))
        },
    }
}

// ---------------------------------------------------------------------------------------------
// HTTP and SSE
// ---------------------------------------------------------------------------------------------

fn header_map(headers: &BTreeMap<String, String>) -> Result<reqwest::header::HeaderMap, String> {
    let mut map = reqwest::header::HeaderMap::new();
    for (key, value) in headers {
        let name = reqwest::header::HeaderName::from_bytes(key.as_bytes())
            .map_err(|_| format!("\"{key}\" is not a valid header name."))?;
        let value = reqwest::header::HeaderValue::from_str(value).map_err(|_| {
            format!(
                "The value of the header {key} has a character that can't be sent. Enter it again."
            )
        })?;
        map.insert(name, value);
    }
    Ok(map)
}

fn connect_failure(error: &reqwest::Error) -> Failure {
    if error.is_timeout() {
        return Failure::Connect("it took too long to answer".into());
    }
    let mut reason = String::new();
    let mut source: Option<&dyn std::error::Error> = Some(error);
    while let Some(err) = source {
        reason = err.to_string();
        source = err.source();
    }
    Failure::Connect(reason)
}

/// Collects server-sent events from a response body.
struct Events {
    response: reqwest::Response,
    buffer: String,
}

impl Events {
    /// The next event as (event name, data).
    async fn next(&mut self) -> Result<(String, String), Failure> {
        loop {
            let normalized = self.buffer.replace("\r\n", "\n");
            if let Some(end) = normalized.find("\n\n") {
                let block = normalized[..end].to_owned();
                self.buffer = normalized[end + 2..].to_owned();
                let mut event = "message".to_owned();
                let mut data: Vec<&str> = Vec::new();
                for line in block.lines() {
                    if let Some(name) = line.strip_prefix("event:") {
                        event = name.trim().to_owned();
                    } else if let Some(value) = line.strip_prefix("data:") {
                        data.push(value.strip_prefix(' ').unwrap_or(value));
                    }
                }
                if !data.is_empty() {
                    return Ok((event, data.join("\n")));
                }
                continue;
            }
            match self.response.chunk().await {
                Ok(Some(chunk)) => self.buffer.push_str(&String::from_utf8_lossy(&chunk)),
                Ok(None) => return Err(Failure::Closed),
                Err(error) => return Err(connect_failure(&error)),
            }
        }
    }

    /// Reads events until a JSON-RPC answer to `id`.
    async fn answer(&mut self, id: u64) -> Result<Value, Failure> {
        loop {
            let (event, data) = self.next().await?;
            if event != "message" {
                continue;
            }
            if let Ok(message) = serde_json::from_str::<Value>(&data)
                && message.get("id").and_then(Value::as_u64) == Some(id)
                && message.get("method").is_none()
            {
                return Ok(message);
            }
        }
    }
}

fn is_event_stream(response: &reqwest::Response) -> bool {
    response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("text/event-stream"))
}

struct HttpConn {
    client: reqwest::Client,
    url: String,
    headers: reqwest::header::HeaderMap,
    session: Option<String>,
    protocol: Option<String>,
}

impl HttpConn {
    async fn post(&self, body: &Value) -> Result<reqwest::Response, Failure> {
        let mut request = self
            .client
            .post(&self.url)
            .headers(self.headers.clone())
            .header(
                reqwest::header::ACCEPT,
                "application/json, text/event-stream",
            )
            .json(body);
        if let Some(session) = &self.session {
            request = request.header("Mcp-Session-Id", session);
        }
        if let Some(protocol) = &self.protocol {
            request = request.header("MCP-Protocol-Version", protocol);
        }
        let response = request.send().await.map_err(|e| connect_failure(&e))?;
        if !response.status().is_success() {
            return Err(Failure::Status(response.status().as_u16()));
        }
        Ok(response)
    }
}

impl Conn for HttpConn {
    async fn request(&mut self, id: u64, method: &str, params: Value) -> Result<Value, Failure> {
        let response = self
            .post(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .await?;
        if let Some(session) = response
            .headers()
            .get("mcp-session-id")
            .and_then(|v| v.to_str().ok())
        {
            self.session = Some(session.to_owned());
        }
        if is_event_stream(&response) {
            return Events {
                response,
                buffer: String::new(),
            }
            .answer(id)
            .await;
        }
        let text = response.text().await.map_err(|e| connect_failure(&e))?;
        serde_json::from_str(&text)
            .map_err(|_| Failure::BadReply(format!("its answer to {method} is not JSON")))
    }

    async fn notify(&mut self, method: &str) -> Result<(), Failure> {
        // Servers answer 202 with no body; any refusal here shows up at the next request.
        let _ = self
            .post(&json!({"jsonrpc": "2.0", "method": method}))
            .await;
        Ok(())
    }

    fn set_protocol(&mut self, version: &str) {
        self.protocol = Some(version.to_owned());
    }
}

struct SseConn {
    client: reqwest::Client,
    events: Events,
    endpoint: reqwest::Url,
    headers: reqwest::header::HeaderMap,
}

impl SseConn {
    async fn open(
        client: reqwest::Client,
        url: &str,
        headers: reqwest::header::HeaderMap,
    ) -> Result<Self, Failure> {
        let base = reqwest::Url::parse(url)
            .map_err(|_| Failure::Connect("the address is not valid".into()))?;
        let response = client
            .get(base.clone())
            .headers(headers.clone())
            .header(reqwest::header::ACCEPT, "text/event-stream")
            .send()
            .await
            .map_err(|e| connect_failure(&e))?;
        if !response.status().is_success() {
            return Err(Failure::Status(response.status().as_u16()));
        }
        if !is_event_stream(&response) {
            return Err(Failure::BadReply(
                "the address did not open an event stream".into(),
            ));
        }
        let mut events = Events {
            response,
            buffer: String::new(),
        };
        loop {
            let (event, data) = events.next().await?;
            if event == "endpoint" {
                let endpoint = base.join(data.trim()).map_err(|_| {
                    Failure::BadReply("it sent a message address that is not valid".into())
                })?;
                return Ok(Self {
                    client,
                    events,
                    endpoint,
                    headers,
                });
            }
        }
    }

    async fn post(&self, body: &Value) -> Result<(), Failure> {
        let response = self
            .client
            .post(self.endpoint.clone())
            .headers(self.headers.clone())
            .json(body)
            .send()
            .await
            .map_err(|e| connect_failure(&e))?;
        if response.status().is_success() {
            Ok(())
        } else {
            Err(Failure::Status(response.status().as_u16()))
        }
    }
}

impl Conn for SseConn {
    async fn request(&mut self, id: u64, method: &str, params: Value) -> Result<Value, Failure> {
        self.post(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .await?;
        self.events.answer(id).await
    }

    async fn notify(&mut self, method: &str) -> Result<(), Failure> {
        self.post(&json!({"jsonrpc": "2.0", "method": method}))
            .await
    }
}

async fn test_remote(
    url: &str,
    sse: bool,
    headers: &BTreeMap<String, String>,
    limit: Duration,
) -> Outcome {
    let secrets: Vec<&str> = headers.values().map(String::as_str).collect();
    let header_map = match header_map(headers) {
        Ok(map) => map,
        Err(message) => return Outcome::failed(message),
    };
    let client = match reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .build()
    {
        Ok(client) => client,
        Err(_) => {
            return Outcome::failed(
                "Noyce could not prepare a network connection. Restart Noyce and try again.",
            );
        }
    };
    let work = async {
        if sse {
            let mut conn = SseConn::open(client, url, header_map).await?;
            handshake(&mut conn).await
        } else {
            let mut conn = HttpConn {
                client,
                url: url.to_owned(),
                headers: header_map,
                session: None,
                protocol: None,
            };
            handshake(&mut conn).await
        }
    };
    match tokio::time::timeout(limit, work).await {
        Ok(Ok((server, tools))) => success(server, tools),
        Ok(Err(failure)) => Outcome::failed(remote_message(&failure, url, sse, &secrets)),
        Err(_) => Outcome::failed(format!(
            "The server did not finish answering within {} seconds. Check that it is running and reachable, then test again.",
            limit.as_secs()
        )),
    }
}

fn host_of(url: &str) -> String {
    reqwest::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .unwrap_or_else(|| "the server".to_owned())
}

fn remote_message(failure: &Failure, url: &str, sse: bool, secrets: &[&str]) -> String {
    match failure {
        Failure::Status(code @ (401 | 403)) => format!(
            "The server refused the sign-in (HTTP {code}). Check the token or header values, save them again, and test."
        ),
        Failure::Status(404) => format!(
            "Nothing answers at this address (HTTP 404). Check the URL; many servers use a path ending in {}.",
            if sse { "/sse" } else { "/mcp" }
        ),
        Failure::Status(code @ (405 | 406 | 415)) => format!(
            "The address answered, but not as an MCP {} server (HTTP {code}). Check the URL, and whether the server uses {} instead.",
            if sse { "SSE" } else { "HTTP" },
            if sse { "HTTP" } else { "SSE" }
        ),
        Failure::Status(code) if *code >= 500 => format!(
            "The server had an error (HTTP {code}). Try again later, or check the server's own logs."
        ),
        Failure::Status(code) => {
            format!("The server answered with HTTP {code}. Check the address and headers.")
        }
        Failure::Connect(reason) => format!(
            "Could not connect to {}: {}. Check the address and that the server is running.",
            host_of(url),
            redact(reason, secrets)
        ),
        other => describe(other, secrets),
    }
}

fn describe(failure: &Failure, secrets: &[&str]) -> String {
    match failure {
        Failure::Closed => "The server closed the connection before it finished starting.".into(),
        Failure::Rpc(method, message) => format!(
            "The server answered {method} with an error: {}. Check its settings and values.",
            redact(message, secrets)
        ),
        Failure::BadReply(what) => format!(
            "The server's answer was not valid MCP: {what}. Check that the command or address is an MCP server."
        ),
        Failure::Status(code) => format!("The server answered with HTTP {code}."),
        Failure::Connect(reason) => format!("Could not connect: {}.", redact(reason, secrets)),
    }
}

fn success(server: Option<String>, tools: Vec<String>) -> Outcome {
    let count = tools.len();
    let message = match count {
        0 => "Connected. The server offers no tools.".to_owned(),
        1 => "Connected. The server offers 1 tool.".to_owned(),
        n => format!("Connected. The server offers {n} tools."),
    };
    Outcome {
        ok: true,
        server,
        tools,
        message,
        details: Vec::new(),
    }
}

/// Tests `server` with its `values`, starting a command server in `cwd`, within `limit`.
pub async fn test(
    server: &McpServer,
    values: &ServerValues,
    cwd: &Path,
    limit: Duration,
) -> Outcome {
    let given = values.for_transport(&server.transport);
    if let Some(missing) = server
        .transport
        .secret_keys()
        .iter()
        .find(|key| !given.contains_key(*key))
    {
        return Outcome::failed(format!(
            "There is no saved value for {missing}. Enter it, then test again."
        ));
    }
    match &server.transport {
        Transport::Stdio { command, args, .. } => {
            test_stdio(command, args, &values.env, cwd, limit).await
        }
        Transport::Http { url, .. } => test_remote(url, false, &values.headers, limit).await,
        Transport::Sse { url, .. } => test_remote(url, true, &values.headers, limit).await,
    }
}

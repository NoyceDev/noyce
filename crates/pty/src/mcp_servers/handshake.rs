//! "Test" for one server: start it (or connect to it), run the MCP `initialize` and
//! `tools/list` handshake within a time limit, and say what happened in plain words.

use super::{McpServer, ServerValues, Transport, redact};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWriteExt, BufReader};

/// Protocol version Noyce asks for; servers answer with the one they speak.
const PROTOCOL_VERSION: &str = "2025-06-18";
/// Most `tools/list` pages read.
const MAX_PAGES: usize = 20;
/// Last stderr lines kept for an error.
const STDERR_LINES: usize = 8;
/// Longest single message (a stdout line, an event, a JSON body) a test accepts.
const MAX_MESSAGE_BYTES: usize = 8 * 1024 * 1024;
/// Most bytes of answers one test accepts in total.
const MAX_TOTAL_BYTES: usize = 32 * 1024 * 1024;
/// Longest stderr line kept; the rest of a longer line is read past without being stored.
const MAX_STDERR_LINE_BYTES: usize = 4096;

/// One line read with a size cap.
#[derive(Debug, PartialEq, Eq)]
enum Line {
    /// A line (without its line end); `cut` when it was longer than the cap and shortened.
    Text { bytes: Vec<u8>, cut: bool },
    /// The stream ended with nothing more.
    End,
    /// The line passed the cap and the caller asked to stop there.
    TooLong,
}

/// Reads one line, storing at most `max` bytes of it. With `stop_when_long`, a longer line
/// returns [`Line::TooLong`] as soon as the cap is passed; otherwise the rest of the line is
/// read past (without being stored) and the line comes back shortened.
async fn read_line_capped<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    max: usize,
    stop_when_long: bool,
) -> std::io::Result<Line> {
    let mut bytes = Vec::new();
    let mut cut = false;
    loop {
        let available = reader.fill_buf().await?;
        if available.is_empty() {
            return Ok(if bytes.is_empty() && !cut {
                Line::End
            } else if cut && stop_when_long {
                Line::TooLong
            } else {
                Line::Text { bytes, cut }
            });
        }
        let newline = available.iter().position(|b| *b == b'\n');
        let part = &available[..newline.unwrap_or(available.len())];
        let room = max.saturating_sub(bytes.len());
        bytes.extend_from_slice(&part[..part.len().min(room)]);
        cut |= part.len() > room;
        let used = newline.map_or(available.len(), |i| i + 1);
        reader.consume(used);
        if cut && stop_when_long {
            return Ok(Line::TooLong);
        }
        if newline.is_some() {
            if bytes.last() == Some(&b'\r') {
                bytes.pop();
            }
            return Ok(Line::Text { bytes, cut });
        }
    }
}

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
    /// The server sent more than a test accepts: one message or all answers together.
    TooLarge(&'static str),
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

/// What the handshake learned: the server's name, its tools, and whether the tool list was read
/// to its end (false when it had more than [`MAX_PAGES`] pages).
type Found = (Option<String>, Vec<String>, bool);

/// Runs the handshake over `conn`: initialize, initialized, then every `tools/list` page.
async fn handshake<C: Conn>(conn: &mut C) -> Result<Found, Failure> {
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
    let mut cursors = std::collections::HashSet::new();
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
        match &cursor {
            None => return Ok((server, tools, true)),
            Some(next) if !cursors.insert(next.clone()) => {
                return Err(Failure::BadReply(format!(
                    "its tools/list pages point back to a page it already sent (after {} tools), so the list never ends",
                    tools.len()
                )));
            }
            Some(_) => {}
        }
    }
    Ok((server, tools, false))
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
    stdout: BufReader<tokio::process::ChildStdout>,
    /// Bytes of output read so far, checked against [`MAX_TOTAL_BYTES`].
    received: usize,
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
            let line = read_line_capped(&mut self.stdout, MAX_MESSAGE_BYTES, true)
                .await
                .map_err(|_| Failure::Closed)?;
            let line = match line {
                Line::Text { bytes, .. } => bytes,
                Line::End => return Err(Failure::Closed),
                Line::TooLong => return Err(Failure::TooLarge("a single line of output")),
            };
            self.received += line.len() + 1;
            if self.received > MAX_TOTAL_BYTES {
                return Err(Failure::TooLarge("output"));
            }
            // Lines that are not JSON (a banner printed to stdout) are passed over.
            let Ok(message) = serde_json::from_slice::<Value>(line.trim_ascii()) else {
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
            let mut stderr = BufReader::new(stderr);
            while let Ok(Line::Text { bytes, cut }) =
                read_line_capped(&mut stderr, MAX_STDERR_LINE_BYTES, false).await
            {
                let mut line: String = String::from_utf8_lossy(&bytes).chars().take(400).collect();
                if cut {
                    line.push_str(" [line shortened]");
                }
                let mut tail = tail.lock().unwrap_or_else(PoisonError::into_inner);
                if tail.len() == STDERR_LINES {
                    tail.pop_front();
                }
                tail.push_back(line);
            }
        })
    };
    let mut conn = StdioConn {
        stdin,
        stdout: BufReader::new(stdout),
        received: 0,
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
        Ok(Ok((server, tools, complete))) => success(server, tools, complete),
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
    /// Bytes read from the stream so far, checked against [`MAX_TOTAL_BYTES`].
    received: usize,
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
            if self.buffer.len() > MAX_MESSAGE_BYTES {
                return Err(Failure::TooLarge("a single event"));
            }
            match self.response.chunk().await {
                Ok(Some(chunk)) => {
                    self.received += chunk.len();
                    if self.received > MAX_TOTAL_BYTES {
                        return Err(Failure::TooLarge("event stream data"));
                    }
                    self.buffer.push_str(&String::from_utf8_lossy(&chunk));
                }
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
                received: 0,
            }
            .answer(id)
            .await;
        }
        let mut response = response;
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|e| connect_failure(&e))? {
            if body.len() + chunk.len() > MAX_MESSAGE_BYTES {
                return Err(Failure::TooLarge("a single answer"));
            }
            body.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&body)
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
            received: 0,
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
        Ok(Ok((server, tools, complete))) => success(server, tools, complete),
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
        Failure::TooLarge(what) => format!(
            "The server sent {what} larger than a test accepts ({} MiB for one message, {} MiB in all), so Noyce stopped the test. Check that the command or address is an MCP server; a server that prints its logs to standard output instead of standard error also causes this.",
            MAX_MESSAGE_BYTES / (1024 * 1024),
            MAX_TOTAL_BYTES / (1024 * 1024)
        ),
    }
}

fn success(server: Option<String>, tools: Vec<String>, complete: bool) -> Outcome {
    let count = tools.len();
    let message = if complete {
        match count {
            0 => "Connected. The server offers no tools.".to_owned(),
            1 => "Connected. The server offers 1 tool.".to_owned(),
            n => format!("Connected. The server offers {n} tools."),
        }
    } else {
        format!(
            "Connected. The server offers at least {count} tools: Noyce read the first {MAX_PAGES} pages of its tool list and stopped, so the list below may be incomplete. Agents still get every tool the server offers."
        )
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

#[cfg(test)]
mod bound_tests {
    use super::*;

    /// A server whose `tools/list` answers come from `pages` (tool count, next cursor).
    struct Paged {
        pages: Vec<(usize, Option<&'static str>)>,
        asked: usize,
    }

    impl Conn for Paged {
        async fn request(&mut self, id: u64, method: &str, _: Value) -> Result<Value, Failure> {
            if method == "initialize" {
                return Ok(json!({"id": id, "result": {"serverInfo": {"name": "paged"}}}));
            }
            let (count, next) = self.pages[self.asked.min(self.pages.len() - 1)];
            let tools: Vec<Value> = (0..count)
                .map(|i| json!({"name": format!("p{}t{i}", self.asked)}))
                .collect();
            self.asked += 1;
            Ok(json!({"id": id, "result": {"tools": tools, "nextCursor": next}}))
        }
        async fn notify(&mut self, _: &str) -> Result<(), Failure> {
            Ok(())
        }
    }

    const CURSORS: [&str; 25] = [
        "c1", "c2", "c3", "c4", "c5", "c6", "c7", "c8", "c9", "c10", "c11", "c12", "c13", "c14",
        "c15", "c16", "c17", "c18", "c19", "c20", "c21", "c22", "c23", "c24", "c25",
    ];

    fn pages(total: usize) -> Vec<(usize, Option<&'static str>)> {
        (0..total)
            .map(|i| (2, (i + 1 < total).then(|| CURSORS[i])))
            .collect()
    }

    #[tokio::test]
    async fn exactly_the_page_budget_is_a_complete_list() {
        let mut conn = Paged {
            pages: pages(MAX_PAGES),
            asked: 0,
        };
        let (server, tools, complete) = handshake(&mut conn).await.expect("handshake");
        assert_eq!(server.as_deref(), Some("paged"));
        assert_eq!(tools.len(), 2 * MAX_PAGES);
        assert!(complete);
        assert!(
            success(server, tools, complete)
                .message
                .starts_with("Connected. The server offers 40 tools.")
        );
    }

    #[tokio::test]
    async fn a_list_longer_than_the_page_budget_is_reported_as_partial() {
        let mut conn = Paged {
            pages: pages(MAX_PAGES + 1),
            asked: 0,
        };
        let (server, tools, complete) = handshake(&mut conn).await.expect("handshake");
        assert!(!complete);
        assert_eq!(conn.asked, MAX_PAGES);
        let outcome = success(server, tools, complete);
        assert!(outcome.ok);
        assert!(
            outcome.message.contains("at least 40 tools"),
            "{}",
            outcome.message
        );
        assert!(outcome.message.contains("may be incomplete"));
    }

    #[tokio::test]
    async fn empty_pages_are_followed_and_a_repeating_cursor_is_an_error() {
        let mut empty = Paged {
            pages: vec![(0, Some("a")), (0, Some("b")), (3, None)],
            asked: 0,
        };
        let (_, tools, complete) = handshake(&mut empty).await.expect("handshake");
        assert_eq!(tools.len(), 3);
        assert!(complete);

        let mut looping = Paged {
            pages: vec![(1, Some("a")), (1, Some("b")), (1, Some("a"))],
            asked: 0,
        };
        let failure = handshake(&mut looping).await.expect_err("loops");
        let message = describe(&failure, &[]);
        assert!(message.contains("already sent"), "{message}");
        assert_eq!(looping.asked, 3);
    }

    #[tokio::test]
    async fn lines_are_read_within_their_cap() {
        let mut ok = tokio::io::BufReader::with_capacity(4, &b"short\r\nnext\nlast"[..]);
        assert_eq!(
            read_line_capped(&mut ok, 10, true).await.expect("read"),
            Line::Text {
                bytes: b"short".to_vec(),
                cut: false
            }
        );
        assert_eq!(
            read_line_capped(&mut ok, 10, true).await.expect("read"),
            Line::Text {
                bytes: b"next".to_vec(),
                cut: false
            }
        );
        assert_eq!(
            read_line_capped(&mut ok, 10, true).await.expect("read"),
            Line::Text {
                bytes: b"last".to_vec(),
                cut: false
            }
        );
        assert_eq!(
            read_line_capped(&mut ok, 10, true).await.expect("end"),
            Line::End
        );

        // An unterminated flood stops at the cap instead of growing.
        let flood = vec![b'x'; 1_000_000];
        let mut stop = tokio::io::BufReader::with_capacity(64, &flood[..]);
        assert_eq!(
            read_line_capped(&mut stop, 100, true).await.expect("read"),
            Line::TooLong
        );

        // stderr keeps the start of a long line and reads past the rest.
        let mut long = flood.clone();
        long.extend_from_slice(b"\nafter\n");
        let mut keep = tokio::io::BufReader::with_capacity(64, &long[..]);
        assert_eq!(
            read_line_capped(&mut keep, 100, false).await.expect("read"),
            Line::Text {
                bytes: vec![b'x'; 100],
                cut: true
            }
        );
        assert_eq!(
            read_line_capped(&mut keep, 100, false).await.expect("read"),
            Line::Text {
                bytes: b"after".to_vec(),
                cut: false
            }
        );
    }
}

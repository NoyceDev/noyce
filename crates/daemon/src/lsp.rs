//! Opt-in, workspace-confined language-server diagnostics.

use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

static REQUESTS: OnceLock<Mutex<HashMap<String, Arc<AtomicBool>>>> = OnceLock::new();

fn requests() -> &'static Mutex<HashMap<String, Arc<AtomicBool>>> {
    REQUESTS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn lock_requests() -> std::sync::MutexGuard<'static, HashMap<String, Arc<AtomicBool>>> {
    match requests().lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

pub(crate) fn cancel(request_id: &str) -> bool {
    lock_requests().get(request_id).is_some_and(|flag| {
        flag.store(true, Ordering::Release);
        true
    })
}

fn file_uri(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('\\', "/");
    let mut encoded = String::with_capacity(raw.len());
    for byte in raw.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b':' | b'-' | b'_' | b'.' | b'~') {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    if encoded.starts_with('/') {
        format!("file://{encoded}")
    } else {
        format!("file:///{encoded}")
    }
}

fn write_message(stdin: &mut ChildStdin, value: &Value) -> Result<(), String> {
    let body = serde_json::to_vec(value).map_err(|_| "Could not encode language-server request")?;
    write!(stdin, "Content-Length: {}\r\n\r\n", body.len())
        .and_then(|_| stdin.write_all(&body))
        .and_then(|_| stdin.flush())
        .map_err(|_| "The language server stopped accepting requests".to_owned())
}

fn read_message(reader: &mut BufReader<impl Read>) -> Option<Value> {
    let mut length = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).ok()? == 0 {
            return None;
        }
        if line == "\r\n" || line == "\n" {
            break;
        }
        if let Some(value) = line.strip_prefix("Content-Length:") {
            length = value.trim().parse::<usize>().ok();
        }
    }
    let mut body = vec![0; length?];
    reader.read_exact(&mut body).ok()?;
    serde_json::from_slice(&body).ok()
}

fn stop(child: &mut Child, stdin: &mut ChildStdin) {
    let _ = write_message(stdin, &json!({"jsonrpc":"2.0","id":2,"method":"shutdown"}));
    let _ = write_message(stdin, &json!({"jsonrpc":"2.0","method":"exit"}));
    let _ = child.kill();
    let _ = child.wait();
}

pub(crate) fn diagnostics(
    workspace: PathBuf,
    path: PathBuf,
    content: String,
    request_id: String,
) -> Result<Value, String> {
    if path.extension().and_then(|value| value.to_str()) != Some("rs") {
        return Err(
            "Local diagnostics currently support Rust files with rust-analyzer installed."
                .to_owned(),
        );
    }
    let cancelled = Arc::new(AtomicBool::new(false));
    lock_requests().insert(request_id.clone(), Arc::clone(&cancelled));
    let result = run_rust_analyzer(&workspace, &path, &content, &cancelled);
    lock_requests().remove(&request_id);
    result
}

fn run_rust_analyzer(
    workspace: &Path,
    path: &Path,
    content: &str,
    cancelled: &AtomicBool,
) -> Result<Value, String> {
    let mut command = Command::new("rust-analyzer");
    command
        .current_dir(workspace)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(0x0800_0000);
    }
    let mut child = command.spawn().map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            "rust-analyzer is not installed or is not on PATH.".to_owned()
        } else {
            "Could not start rust-analyzer.".to_owned()
        }
    })?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or("Could not open language-server input")?;
    let stdout = child
        .stdout
        .take()
        .ok_or("Could not open language-server output")?;
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        while let Some(message) = read_message(&mut reader) {
            if sender.send(message).is_err() {
                break;
            }
        }
    });
    let root_uri = file_uri(workspace);
    let document_uri = file_uri(path);
    write_message(
        &mut stdin,
        &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"processId":null,"rootUri":root_uri,"capabilities":{}}}),
    )?;
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut opened = false;
    loop {
        if cancelled.load(Ordering::Acquire) {
            stop(&mut child, &mut stdin);
            return Err("Diagnostics cancelled.".to_owned());
        }
        if Instant::now() >= deadline {
            stop(&mut child, &mut stdin);
            return Err("rust-analyzer did not return diagnostics in time.".to_owned());
        }
        if child.try_wait().ok().flatten().is_some() {
            return Err(
                "rust-analyzer is unavailable. Install the rust-analyzer component and try again."
                    .to_owned(),
            );
        }
        let Ok(message) = receiver.recv_timeout(Duration::from_millis(100)) else {
            continue;
        };
        if message.get("id") == Some(&json!(1)) && !opened {
            write_message(
                &mut stdin,
                &json!({"jsonrpc":"2.0","method":"initialized","params":{}}),
            )?;
            write_message(
                &mut stdin,
                &json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":document_uri,"languageId":"rust","version":1,"text":content}}}),
            )?;
            opened = true;
        }
        if message.get("method").and_then(Value::as_str) == Some("textDocument/publishDiagnostics")
            && message.pointer("/params/uri").and_then(Value::as_str) == Some(document_uri.as_str())
        {
            let diagnostics = message
                .pointer("/params/diagnostics")
                .cloned()
                .unwrap_or_else(|| json!([]));
            stop(&mut child, &mut stdin);
            return Ok(diagnostics);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_uris_escape_paths_without_losing_windows_drives() {
        let uri = file_uri(Path::new("C:\\work folder\\src\\lib.rs"));
        assert_eq!(uri, "file:///C:/work%20folder/src/lib.rs");
    }

    #[test]
    fn active_diagnostic_requests_can_be_cancelled() {
        let flag = Arc::new(AtomicBool::new(false));
        requests()
            .lock()
            .expect("request lock")
            .insert("request-1".to_owned(), Arc::clone(&flag));

        assert!(cancel("request-1"));
        assert!(flag.load(Ordering::Acquire));
        requests().lock().expect("request lock").remove("request-1");
        assert!(!cancel("request-1"));
    }
}

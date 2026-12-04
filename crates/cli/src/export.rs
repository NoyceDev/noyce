//! `noyce session export <id> [--out file] [--brief]`: the whole chat as Markdown, for a manual
//! handoff to another agent. The daemon builds it (`export_chat`), so the CLI, the app and the
//! phone all get the same file.

use std::path::PathBuf;

use clap::Args;
use serde_json::{Value, json};

use crate::ctl::{self, CtlGlobalOpts};

/// Arguments for `noyce session export`.
#[derive(Debug, Args)]
pub(crate) struct ExportArgs {
    /// Chat (session) id, as `noyce session list` shows it.
    pub id: String,
    /// Write the Markdown to this file instead of printing it.
    #[arg(long, short = 'o')]
    pub out: Option<PathBuf>,
    /// Only the header and handoff brief, without the transcript.
    #[arg(long)]
    pub brief: bool,
}

/// A long chat takes a few seconds to read; wait longer than the default command timeout.
const EXPORT_TIMEOUT_MS: u64 = 120_000;

/// The daemon command for these arguments.
pub(crate) fn request(args: &ExportArgs) -> Value {
    json!({"type": "export_chat", "session_id": args.id, "brief": args.brief})
}

/// Runs the export and prints or writes the Markdown; returns the process exit code.
pub(crate) async fn run(args: ExportArgs, opts: CtlGlobalOpts) -> i32 {
    let opts = CtlGlobalOpts {
        timeout_ms: Some(opts.timeout_ms.unwrap_or(EXPORT_TIMEOUT_MS)),
        ..opts
    };
    let payload = request(&args);
    let (code, envelope) = if opts.dry_run {
        ctl::execute_against("http://127.0.0.1:0", "", payload, false, &opts).await
    } else if let Some(endpoint) = noyce_daemon::approvals::client::Endpoint::from_daemon_info() {
        let base_url = format!("http://127.0.0.1:{}", endpoint.port);
        ctl::execute_against(&base_url, &endpoint.token, payload, false, &opts).await
    } else {
        (
            ctl::EXIT_DAEMON_UNAVAILABLE_OR_TIMEOUT,
            json!({"ok": false, "command": "export_chat", "error": ctl::DAEMON_NOT_RUNNING}),
        )
    };
    finish(code, &envelope, &args, &opts)
}

fn finish(code: i32, envelope: &Value, args: &ExportArgs, opts: &CtlGlobalOpts) -> i32 {
    if code != ctl::EXIT_OK || opts.dry_run {
        if opts.json || opts.dry_run {
            println!("{envelope}");
        } else {
            let error = envelope["error"].as_str().unwrap_or("The export failed.");
            eprintln!("[ERROR] {error}");
        }
        return code;
    }
    let data = &envelope["data"];
    let Some(markdown) = data["markdown"].as_str() else {
        eprintln!(
            "[ERROR] The Noyce daemon sent back an empty export. Update Noyce, then try again."
        );
        return ctl::EXIT_REMOTE_OR_MALFORMED;
    };
    if let Some(path) = &args.out {
        if let Err(error) = std::fs::write(path, markdown) {
            eprintln!(
                "[ERROR] Could not write {}: {error}. Check the folder exists and you can write to it, or leave out --out to print the export.",
                path.display()
            );
            return ctl::EXIT_CONFIRM_OR_INPUT;
        }
        if opts.json {
            println!(
                "{}",
                json!({"ok": true, "command": "export_chat", "path": path, "messages": data["messages"], "tool_steps": data["tool_steps"], "truncated": data["truncated"]})
            );
        } else {
            let messages = data["messages"].as_u64().unwrap_or(0);
            let what = if args.brief {
                "the handoff brief".to_owned()
            } else {
                format!(
                    "the whole chat ({messages} message{})",
                    if messages == 1 { "" } else { "s" }
                )
            };
            println!("Saved {what} to {}", path.display());
            if data["truncated"] == true {
                println!(
                    "The chat is too long to export whole, so the earliest messages were left out. The brief at the top still has the original request."
                );
            }
        }
    } else if opts.json {
        println!("{envelope}");
    } else {
        print!("{markdown}");
    }
    ctl::EXIT_OK
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_export_request() {
        let args = ExportArgs {
            id: "chat-1".into(),
            out: None,
            brief: true,
        };
        assert_eq!(
            request(&args),
            json!({"type": "export_chat", "session_id": "chat-1", "brief": true})
        );
    }

    #[test]
    fn writes_the_markdown_to_the_out_file() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("chat.md");
        let args = ExportArgs {
            id: "chat-1".into(),
            out: Some(path.clone()),
            brief: false,
        };
        let opts = CtlGlobalOpts {
            json: false,
            dry_run: false,
            yes: false,
            timeout_ms: None,
        };
        let envelope = json!({"ok": true, "data": {"type": "chat_export", "markdown": "# Chat\n", "messages": 2}});
        assert_eq!(finish(ctl::EXIT_OK, &envelope, &args, &opts), ctl::EXIT_OK);
        assert_eq!(std::fs::read_to_string(&path).expect("file"), "# Chat\n");
        let empty = json!({"ok": true, "data": {"type": "chat_export"}});
        assert_eq!(
            finish(ctl::EXIT_OK, &empty, &args, &opts),
            ctl::EXIT_REMOTE_OR_MALFORMED
        );
    }
}

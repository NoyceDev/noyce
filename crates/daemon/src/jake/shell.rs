//! A step on an SSH machine without Noyce. The run is one of this computer's; its folder and its
//! agent are there. It is asked for the same things as another computer with Noyce.

use super::engine::{AGENTS, Computer};
use super::guest::{self, Ask, Host, Said};
use super::spot;
use crate::ssh::{SshTarget, machine_name};
use crate::ssh_host::{HostRunner, in_scope};
use crate::ssh_remote::{TargetCheck, run_raw, workspace_label};
use noyce_adapters::{FileCtx, SourceAdapter};
use noyce_core::ChatRole;
use noyce_core::jake::LoadSnapshot;
use noyce_store::Database;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;

/// The machine called `id`, when this computer knows it.
pub(super) async fn target(db: &Arc<Mutex<Database>>, id: &str) -> Option<SshTarget> {
    let all = crate::ssh::load_targets(&*db.lock().await);
    all.into_iter().find(|it| it.id == id)
}

/// Asks `target` something about a step. An error means that it did not answer.
pub(super) async fn answer(
    db: &Arc<Mutex<Database>>,
    target: &SshTarget,
    ask: Ask,
) -> Result<Said, String> {
    let name = machine_name(target);
    match &ask {
        Ask::Check(who) => {
            let folder = match spot::folder_on(db, &who.project, target).await {
                Ok(folder) => folder,
                Err(why) => return Ok(Said::No { why }),
            };
            let there = SshTarget {
                cwd: folder.clone(),
                ..target.clone()
            };
            let seen = crate::ssh_remote::run_check(&there).await;
            if !seen.reachable {
                let why = seen.error.unwrap_or_default();
                return Err(format!("{name} does not answer. {why}"));
            }
            let lacks = if !seen.folder_exists || !seen.git_repo {
                Some(format!("a Git clone of {} in {folder}", who.project_name))
            } else if seen.tmux.is_none() {
                Some("tmux".to_owned())
            } else {
                None
            };
            if let Some(lacks) = lacks {
                let why = format!("{name} has no {lacks}. Add it there, or name another computer.");
                return Ok(Said::No { why });
            }
            let repo = workspace_label(target, &folder);
            let said = guest::check(
                db,
                &host(seen, name),
                Some(&target.id),
                who,
                Path::new(&repo),
            )
            .await;
            return Ok(said.unwrap_or_else(|why| Said::No { why }));
        }
        Ask::Look { id } => {
            if let Some(run) = guest::find(db, id).await.ok().flatten()
                && run.status.active()
                && let Some((session, _)) =
                    crate::ssh_remote::find_session(db, &run.session_id).await
                && matches!(session.state.as_str(), "reconnecting" | "disconnected")
            {
                if session.state == "disconnected" {
                    // After half an hour the chat itself no longer tries.
                    crate::ssh_remote::reattach(db, &run.session_id).await;
                }
                return Err(format!("{name} does not answer."));
            }
        }
        _ => {}
    }
    let nobody = Host {
        name,
        ..host(TargetCheck::default(), String::new())
    };
    let said = guest::answer(db, &nobody, Some(target), ask);
    let said = in_scope(HostRunner::on(target), said).await;
    Ok(said.unwrap_or_else(|why| Said::No { why }))
}

/// The machine as it was just seen.
fn host(seen: TargetCheck, name: String) -> Host {
    let on = name.clone();
    Host {
        name,
        look: Arc::new(|| Computer {
            load: LoadSnapshot::default(),
            agents: Vec::new(),
        }),
        ready: Arc::new(move |agent, _| {
            let cli = AGENTS.iter().find(|it| it.0 == agent).map_or("", |it| it.1);
            let ready = crate::ssh_remote::agent_there(&seen, cli, &on);
            Box::pin(async move { ready })
        }),
    }
}

/// The newest record of an agent that names the folder `$1`, written since its run began.
const RECORD: &str = r#"since=$1/.noyce/automation/REPORT.md
[ -e "$since" ] || exit 0
file=$(find "${CLAUDE_CONFIG_DIR:-$HOME/.claude}/projects" "${CODEX_HOME:-$HOME/.codex}/sessions" "$HOME/.gemini/antigravity-cli/brain" -type f -name '*.jsonl' -newer "$since" ! -path '*/subagents/*' -exec grep -lF -- "$1" {} + 2>/dev/null | tr '\n' '\0' | xargs -0 ls -t 2>/dev/null | head -n 1)
[ -n "$file" ] && [ -f "$file" ] || exit 0
date -r "$since" +%s
printf '%s\n' "$file"
tail -c 4194304 "$file""#;

/// What an agent said last, and whether its turn is over.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Last {
    pub text: String,
    pub over: bool,
}

/// The last thing an agent said in `folder` on `target` since its run began, by the clock there.
/// One that may only read has no other way to hand in what it found.
pub(crate) async fn last_answer(target: &SshTarget, agent: &str, folder: &str) -> Option<Last> {
    let ran = run_raw(target, RECORD, &[folder], None, Duration::from_secs(60)).await;
    let out = ran.ok().filter(|it| it.code == 0)?.stdout;
    let mut parts = out.splitn(3, |it| *it == b'\n');
    let since: i64 = String::from_utf8_lossy(parts.next()?).trim().parse().ok()?;
    let path = String::from_utf8_lossy(parts.next()?);
    let record = parts.next()?;
    let mut adapter: Box<dyn SourceAdapter + Send> = match agent {
        "codex" => Box::new(noyce_adapters::codex::CodexAdapter::new()),
        "antigravity" => Box::new(noyce_adapters::antigravity::AntigravityAdapter::new()),
        "claude-code" => Box::new(noyce_adapters::claude::ClaudeAdapter::new()),
        _ => return None,
    };
    let file = FileCtx {
        source_path: path.into_owned(),
        fallback_cwd: Some(folder.to_owned()),
        ..FileCtx::default()
    };
    let read = adapter.parse(&file, record);
    let over = read.sessions.last()?.state == noyce_core::SessionState::Idle;
    let is = |it: &&noyce_core::ChatEvent| {
        it.role == ChatRole::Assistant && !it.content.trim().is_empty()
    };
    let last = read.chat_events.iter().rfind(is)?;
    (last.created_at.timestamp() >= since).then(|| Last {
        text: noyce_core::redact::redact_chat_content(last.content.trim()),
        over,
    })
}

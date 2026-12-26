//! Watches every live agent host for a question waiting in its terminal (a tool permission, an
//! update or sign-in screen, folder trust), so the chat list shows the chat as needing you and a
//! notification goes out without anyone opening that chat or its terminal.
//!
//! Each host already judges its own screen (`/health` reports `setup`); this only asks every few
//! seconds and remembers the answer. The only question answered here is folder trust, and only
//! in a project the person trusted (Project trust) or remembered with "Trust this project".

use noyce_pty::SetupBlocker;
use noyce_store::Database;
use std::collections::HashMap;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

const EVERY: Duration = Duration::from_secs(3);
const HOST_TIMEOUT: Duration = Duration::from_millis(800);

#[derive(Default)]
struct Watch {
    last: Option<Instant>,
    waiting: HashMap<String, SetupBlocker>,
}

fn watch() -> &'static StdMutex<Watch> {
    static WATCH: std::sync::OnceLock<StdMutex<Watch>> = std::sync::OnceLock::new();
    WATCH.get_or_init(StdMutex::default)
}

/// What the host is waiting on, as last seen. `None` when it is not waiting or was not seen.
pub(crate) fn waiting(host: &str) -> Option<SetupBlocker> {
    watch()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .waiting
        .get(host)
        .copied()
}

/// Hosts that started waiting since the last look, given the previous and the current answers.
fn newly_waiting<'a>(
    before: &HashMap<String, SetupBlocker>,
    now: &'a HashMap<String, SetupBlocker>,
) -> Vec<&'a str> {
    now.iter()
        .filter(|(host, blocker)| before.get(*host) != Some(*blocker))
        .map(|(host, _)| host.as_str())
        .collect()
}

/// Asks each live host what it waits on (at most every few seconds) and notifies once per new
/// question, through the same path as held approvals.
pub(crate) async fn poll(db: &Arc<Mutex<Database>>) {
    {
        let mut state = watch()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.last.is_some_and(|last| last.elapsed() < EVERY) {
            return;
        }
        state.last = Some(Instant::now());
    }
    let hosts = tokio::task::spawn_blocking(noyce_pty::list_active_sessions)
        .await
        .unwrap_or_default();
    // Asked together, so a slow host never holds up queued delivery in the same tick.
    let answers = futures_util::future::join_all(
        hosts
            .iter()
            .map(|record| tokio::time::timeout(HOST_TIMEOUT, noyce_pty::setup_blocker(record))),
    )
    .await;
    let previous = watch()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .waiting
        .clone();
    let mut now = HashMap::new();
    for (record, answer) in hosts.iter().zip(answers) {
        // A host too slow to answer keeps its last answer: dropping it would show the chat as
        // working and notify again for the same question once it answers.
        let blocker = match answer {
            Ok(blocker) => blocker,
            Err(_) => previous.get(&record.session_id).copied(),
        };
        // A trusted or remembered project already answered the agent's folder question, as when
        // the chat is open (`session_setup::status`).
        if blocker == Some(SetupBlocker::TrustFolder)
            && crate::session_setup::answers_trust(db, record).await
            && noyce_pty::confirm_trust(record).await.unwrap_or(false)
        {
            tracing::info!(agent = %record.agent, "folder trust answered for a trusted project");
            continue;
        }
        // Claude Code asking about Noyce's own attachments folder (never any other folder).
        if blocker == Some(SetupBlocker::Setup)
            && (crate::session_setup::answer_attachment_folder(record).await
                || crate::session_setup::skip_hooks_for_jake(record).await)
        {
            continue;
        }
        if let Some(blocker) = blocker {
            now.insert(record.session_id.clone(), blocker);
        }
    }
    let fresh: Vec<(String, String)> = {
        let mut state = watch()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let fresh = newly_waiting(&state.waiting, &now)
            .into_iter()
            .filter_map(|host| hosts.iter().find(|record| record.session_id == host))
            .map(|record| (record.agent.clone(), record.session_id.clone()))
            .collect();
        state.waiting = now;
        fresh
    };
    for (agent, host) in fresh {
        crate::automation::notify_held_approval(db, &agent, &host).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_new_or_changed_question_notifies() {
        let mut before = HashMap::new();
        before.insert("a".to_owned(), SetupBlocker::Permission);
        let mut now = before.clone();
        assert!(
            newly_waiting(&before, &now).is_empty(),
            "same question: once"
        );
        now.insert("b".to_owned(), SetupBlocker::Setup);
        now.insert("a".to_owned(), SetupBlocker::Setup);
        let mut fresh = newly_waiting(&before, &now);
        fresh.sort_unstable();
        assert_eq!(fresh, ["a", "b"]);
        assert!(
            newly_waiting(&now, &HashMap::new()).is_empty(),
            "answered: nothing"
        );
    }
}

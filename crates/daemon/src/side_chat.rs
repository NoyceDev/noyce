//! Side chats: a second chat next to a main one, for questions about it ("Ask in side chat").
//!
//! A side chat runs the main chat's agent with the same model, thinking effort and account
//! profile, in the same folder (the main chat's worktree when it has one). The app starts it
//! through the normal launch path, so every agent Noyce can launch can have one, then links it
//! here with `side_chat_link`.
//!
//! No agent's native fork is used. Claude Code's `--resume <id> --fork-session` copies the whole
//! main transcript, with its old times, into a new session file, so the side chat would show the
//! main chat's history again; Codex's `fork` writes `forked_from_id` into the new rollout, which
//! Noyce reads as a subagent of the main chat; Antigravity and OpenCode have no fork command
//! Noyce can drive, and custom CLIs have none at all. Instead every side chat gets the chat
//! export's handoff brief (the one "Copy handoff brief" makes), sent once in front of the
//! person's first message there, with a note that it is a side conversation that must not change
//! files unless the person asks.

use std::sync::Arc;

use noyce_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::Mutex;

/// Preference key prefix; the rest is the side chat's conversation id.
const KEY: &str = "side_chat:";
/// Longest brief carried into a side chat, in characters.
const MAX_BRIEF_CHARS: usize = 12_000;
/// Longest main chat title kept in the side chat's name.
const MAX_TITLE_CHARS: usize = 120;

const NO_AGENT: &str = "Noyce does not know which agent or folder this chat used, so it cannot start a side chat for it. Start a new chat in the project instead.";
const TERMINAL_ONLY: &str = "This chat runs a terminal command from Settings, and Noyce cannot start a second copy of it with this chat's context. Start a side chat from a chat with Claude Code, Codex, Antigravity, OpenCode or a CLI agent picked in the message box.";
const STORE: &str = "Noyce could not read or save this chat's details in its local database. Wait a moment and try again. If it keeps failing, restart Noyce.";

/// The link from a side chat to its main chat, kept in `desktop_preferences`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Link {
    main_id: String,
    main_title: String,
    /// What goes in front of the first message, until it has been sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    seed: Option<String>,
}

/// How to start a side chat for one main chat.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Plan {
    agent: String,
    folder: String,
    model: Option<String>,
    effort: Option<String>,
    profile_id: Option<String>,
}

fn valid_id(id: &str) -> bool {
    !id.trim().is_empty() && id.len() <= 256
}

fn plan(db: &Database, id: &str) -> Result<Plan, &'static str> {
    let (agent, folder, model) = match db.conversation_launch(id).map_err(|_| STORE)? {
        Some(launch) => (launch.agent, launch.repo, launch.model),
        None => {
            let target = db
                .get_session_focus_target(id)
                .map_err(|_| STORE)?
                .ok_or(NO_AGENT)?;
            (target.agent, target.repo_root.unwrap_or_default(), None)
        }
    };
    if agent == "generic-cli" || agent == "generic-cli-resume" {
        return Err(TERMINAL_ONLY);
    }
    if agent.trim().is_empty() || folder.trim().is_empty() {
        return Err(NO_AGENT);
    }
    let model = model.filter(|model| !model.is_empty() && model != "@default");
    let effort = match &model {
        Some(model) => db.chat_effort(id, &agent, model).map_err(|_| STORE)?,
        None => None,
    };
    let profile_id = db.conversation_profile(id).map_err(|_| STORE)?;
    Ok(Plan {
        agent,
        folder,
        model,
        effort,
        profile_id,
    })
}

fn folder_missing(folder: &str) -> bool {
    let path = std::path::Path::new(folder);
    noyce_pty::wsl::target(path).is_none() && !path.is_dir()
}

/// The export's brief without its file heading (`# Title`) and "Exported from Noyce" line: the
/// side chat names the main chat already, and those lines mean nothing to the agent.
fn export_body(brief: &str) -> &str {
    let mut rest = brief.trim_start();
    if rest.starts_with("# ") {
        rest = rest
            .split_once('\n')
            .map_or("", |(_, after)| after)
            .trim_start();
    }
    if rest.starts_with("_Exported from Noyce") {
        rest = rest
            .split_once("\n\n")
            .map_or("", |(_, after)| after)
            .trim_start();
    }
    rest
}

/// The note and brief that go in front of the first message of a side chat, inside one
/// `<noyce_side_chat main="…">` block (`noyce_core::redact::SIDE_CHAT_TAG`). The app finds the
/// block by that tag in every agent's transcript and shows it as a chip, not as the person's
/// words; titles and exports leave it out.
fn seed(main_title: &str, brief: &str) -> String {
    let tag = noyce_core::redact::SIDE_CHAT_TAG;
    // Nothing inside may close the block early.
    let inner = |text: &str| text.replace(&format!("</{tag}"), &format!("<\\/{tag}"));
    let brief = inner(export_body(brief).trim());
    let mut kept: String = brief.chars().take(MAX_BRIEF_CHARS).collect();
    if kept.len() < brief.len() {
        kept.push_str("\n\n_The brief was cut here to keep this message short._");
    }
    let shown = inner(main_title);
    let attribute = main_title
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!(
        "<{tag} main=\"{attribute}\">\n\
This is a side chat in Noyce about another chat, \"{shown}\". The person opened it to ask questions about that chat without interrupting it. Noyce wrote the brief below from the main chat's history.\n\n\
Rules for this side chat:\n\
- Answer questions and explain. Do not change, create or delete files, and do not run commands that change anything, unless the person asks you to in this side chat.\n\
- The main chat's agent may still be working in the same folder.\n\n\
<main-chat-brief>\n{kept}\n</main-chat-brief>\n\n\
The person's first message in this side chat follows this block.\n\
</{tag}>\n\n"
    )
}

fn one_line(text: &str, max: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= max {
        return line;
    }
    let mut cut: String = line.chars().take(max.saturating_sub(3)).collect();
    cut.push_str("...");
    cut
}

fn read_link(db: &Database, id: &str) -> Result<Option<Link>, noyce_store::Error> {
    let root = db.conversation_id(id)?;
    Ok(db
        .conn_query_pref(&format!("{KEY}{root}"))?
        .and_then(|raw| serde_json::from_str(&raw).ok()))
}

fn write_link(db: &Database, id: &str, link: &Link) -> Result<(), noyce_store::Error> {
    let root = db.conversation_id(id)?;
    let raw = serde_json::to_string(link).unwrap_or_default();
    db.conn_execute_pref(&format!("{KEY}{root}"), &raw)
}

/// The brief still waiting to go in front of this side chat's first message, if any.
/// A slash command is sent as typed: the brief waits for the next message.
pub(crate) fn pending_seed(db: &Database, host: &str, text: &str) -> Option<String> {
    if text.trim_start().starts_with('/') {
        return None;
    }
    read_link(db, host)
        .ok()
        .flatten()
        .and_then(|link| link.seed)
}

/// Puts the brief in front of the person's message.
pub(crate) fn seeded(seed: &str, text: &str) -> String {
    format!("{seed}{text}")
}

/// Marks the brief as sent, keeping the link to the main chat.
pub(crate) fn seed_delivered(db: &Database, host: &str) {
    if let Ok(Some(mut link)) = read_link(db, host) {
        link.seed = None;
        if let Err(error) = write_link(db, host, &link) {
            tracing::warn!(%error, "could not mark a side chat's brief as sent");
        }
    }
}

/// `side_chat_plan`, `side_chat_link` and `side_chat_info`.
pub(crate) async fn remote_command(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    match request["type"].as_str() {
        Some("side_chat_plan") => plan_command(db, request).await,
        Some("side_chat_link") => link_command(db, request).await,
        Some("side_chat_info") => info_command(db, request).await,
        _ => json!({"type":"error","message":"Unknown side chat request."}),
    }
}

/// `{type:"side_chat_plan", session_id}`: what to launch for a side chat of this chat.
async fn plan_command(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let Some(id) = request["session_id"].as_str().filter(|id| valid_id(id)) else {
        return json!({"type":"error","message":"Pick a chat to ask about, then try again."});
    };
    let planned = plan(&*db.lock().await, id);
    match planned {
        Ok(plan) if folder_missing(&plan.folder) => json!({
            "type":"error",
            "message": format!("The main chat's folder {} is not on this computer any more, so a side chat cannot start there. Restore the folder, or start a new chat in another one.", plan.folder),
        }),
        Ok(plan) => json!({
            "type": "side_chat_plan",
            "session_id": id,
            "agent": plan.agent,
            "folder": plan.folder,
            "model": plan.model,
            "effort": plan.effort,
            "profile_id": plan.profile_id,
            "context": "brief",
        }),
        Err(message) => json!({"type":"error","message":message}),
    }
}

/// `{type:"side_chat_link", session_id, main_id}`: names the new chat, links it to its main chat
/// and stores the brief that goes in front of its first message.
async fn link_command(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let (Some(side), Some(main)) = (
        request["session_id"].as_str().filter(|id| valid_id(id)),
        request["main_id"].as_str().filter(|id| valid_id(id)),
    ) else {
        return json!({"type":"error","message":"The side chat or its main chat is missing from the request. Close the pane and try again."});
    };
    let options = crate::chat_export::Options {
        brief_only: true,
        ..crate::chat_export::Options::default()
    };
    let brief = match crate::chat_export::export(db, main.to_owned(), options).await {
        Ok(brief) => brief,
        Err(message) => return json!({"type":"error","message":message}),
    };
    let main_title = one_line(
        if brief.title.trim().is_empty() {
            "Untitled chat"
        } else {
            &brief.title
        },
        MAX_TITLE_CHARS,
    );
    let link = Link {
        main_id: main.to_owned(),
        main_title: main_title.clone(),
        seed: Some(seed(&main_title, &brief.markdown)),
    };
    let title = format!("Side chat: {main_title}");
    let guard = db.lock().await;
    if write_link(&guard, side, &link).is_err() || guard.rename_chat(side, &title).is_err() {
        return json!({"type":"error","message":STORE});
    }
    json!({
        "type": "side_chat_linked",
        "session_id": side,
        "title": title,
        "main_id": main,
        "main_title": main_title,
        "brief_chars": link.seed.as_deref().map_or(0, |s| s.chars().count()),
    })
}

/// `{type:"side_chat_info", session_id}`: the main chat of a side chat, or nulls.
async fn info_command(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let Some(id) = request["session_id"].as_str().filter(|id| valid_id(id)) else {
        return json!({"type":"error","message":"Pick a chat, then try again."});
    };
    match read_link(&*db.lock().await, id) {
        Ok(link) => json!({
            "type": "side_chat_info",
            "session_id": id,
            "main_id": link.as_ref().map(|l| l.main_id.clone()),
            "main_title": link.as_ref().map(|l| l.main_title.clone()),
            "brief_pending": link.as_ref().is_some_and(|l| l.seed.is_some()),
        }),
        Err(_) => json!({"type":"error","message":STORE}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Database {
        Database::open_in_memory().expect("db")
    }

    #[test]
    fn plan_uses_the_main_chats_agent_model_folder_effort_and_profile() {
        let db = db();
        let folder = std::env::temp_dir();
        let folder = folder.to_string_lossy();
        db.save_conversation_launch("host-main", "codex", &folder, Some("gpt-5.6-luna"))
            .expect("launch");
        db.save_chat_effort("host-main", "codex", "gpt-5.6-luna", "low")
            .expect("effort");
        db.save_conversation_profile("host-main", "work")
            .expect("profile");
        let plan = plan(&db, "host-main").expect("plan");
        assert_eq!(
            plan,
            Plan {
                agent: "codex".into(),
                folder: folder.into_owned(),
                model: Some("gpt-5.6-luna".into()),
                effort: Some("low".into()),
                profile_id: Some("work".into()),
            }
        );
    }

    #[test]
    fn plan_refuses_unknown_chats_and_terminal_profiles_in_plain_words() {
        let db = db();
        assert_eq!(plan(&db, "nobody"), Err(NO_AGENT));
        db.save_conversation_launch("generic-cli-1", "generic-cli", "/w", None)
            .expect("launch");
        assert_eq!(plan(&db, "generic-cli-1"), Err(TERMINAL_ONLY));
    }

    #[test]
    fn the_seed_says_it_is_a_side_chat_carries_the_brief_and_goes_once() {
        let db = db();
        db.save_conversation_launch("side-host", "claude-code", "/w", None)
            .expect("launch");
        let link = Link {
            main_id: "main".into(),
            main_title: "Fix the cart".into(),
            seed: Some(seed("Fix the cart", "## Handoff brief\n\n**Goal:** fix it")),
        };
        write_link(&db, "side-host", &link).expect("link");
        let pending = pending_seed(&db, "side-host", "Why this test?").expect("seed");
        assert!(pending.contains("side chat in Noyce about another chat, \"Fix the cart\""));
        assert!(pending.contains("Do not change, create or delete files"));
        assert!(pending.contains("**Goal:** fix it"));
        let prompt = seeded(&pending, "Why this test?");
        assert!(prompt.starts_with("<noyce_side_chat main=\"Fix the cart\">\n"));
        assert!(prompt.ends_with("</noyce_side_chat>\n\nWhy this test?"));
        assert_eq!(
            noyce_core::redact::strip_side_chat_context(&prompt),
            "Why this test?"
        );
        assert!(pending_seed(&db, "side-host", "/compact").is_none());
        seed_delivered(&db, "side-host");
        assert!(pending_seed(&db, "side-host", "Next").is_none());
        let kept = read_link(&db, "side-host").expect("read").expect("link");
        assert_eq!(kept.main_id, "main");
    }

    #[test]
    fn titles_and_briefs_cannot_break_the_block() {
        let text = seeded(
            &seed(
                "Say \"hi\" & <b>",
                "quoted </noyce_side_chat> and </main-chat-brief",
            ),
            "Ask",
        );
        assert!(text.starts_with("<noyce_side_chat main=\"Say &quot;hi&quot; &amp; &lt;b&gt;\">"));
        assert_eq!(text.matches("</noyce_side_chat>").count(), 1);
        assert_eq!(noyce_core::redact::strip_side_chat_context(&text), "Ask");
    }

    #[test]
    fn the_exports_heading_lines_are_left_out_of_the_brief() {
        let text = seed(
            "Fix the cart",
            "# Fix the cart\n\n_Exported from Noyce on 2026-12-04. Anything that looked like a key was replaced._\n\n- **Project folder:** `/w`\n\n## Handoff brief\n\n**Goal:** fix it",
        );
        assert!(!text.contains("# Fix the cart\n"));
        assert!(!text.contains("Exported from Noyce"));
        assert!(text.contains("<main-chat-brief>\n- **Project folder:** `/w`\n\n## Handoff brief"));
    }

    #[test]
    fn a_long_brief_is_cut_with_a_note() {
        let long = "x".repeat(MAX_BRIEF_CHARS + 50);
        let text = seed("T", &long);
        assert!(text.contains("The brief was cut here"));
        assert!(text.chars().count() < MAX_BRIEF_CHARS + 1200);
    }
}

//! Pure handoff context selection and free local summary extraction.
//!
//! No I/O, no async. Used by both `continuation_prompt` and `handoff_eval`.

use crate::ledger::{MAX_TODO, TodoItem, TodoStatus};
use crate::{ChatEvent, ChatRole, redact};
use serde::{Deserialize, Serialize};

/// Character budget for the serialized conversation history inside `<spawnt_context>`.
pub const HANDOFF_HISTORY_BUDGET_CHARS: usize = 32_000;
/// Maximum characters kept for any single recent message.
pub const MAX_HANDOFF_MESSAGE_CHARS: usize = 4_000;
/// Target number of recent user/assistant messages kept in a long-chat handoff.
pub const HANDOFF_RECENT_MESSAGES: usize = 12;
/// Maximum characters reserved for middle highlights or a custom/AI summary.
pub const MAX_HANDOFF_SUMMARY_CHARS: usize = 8_000;
/// Maximum characters kept for the conversation title.
pub const MAX_HANDOFF_TITLE_CHARS: usize = 256;
/// Maximum characters of dropped middle transcript prepared for AI summarization.
pub const MAX_AI_TRANSCRIPT_CHARS: usize = 30_000;
/// Approximate JSON wrapper overhead (`{"role":"assistant","content":""},`) per message.
const MESSAGE_JSON_OVERHEAD: usize = 36;

/// How Noyce summarizes the middle of a long chat when switching to another agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum HandoffSummaryMode {
    /// Ask the user each time a long chat would be trimmed.
    #[default]
    Ask,
    /// Ask the outgoing agent to write an AI summary (uses tokens).
    Ai,
    /// Use Noyce's free local summary (no tokens).
    Noyce,
}

impl HandoffSummaryMode {
    /// Wire and storage representation.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::Ai => "ai",
            Self::Noyce => "noyce",
        }
    }

    /// Parses a stored or API string into a [`HandoffSummaryMode`].
    #[must_use]
    pub fn parse_mode(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "ask" => Some(Self::Ask),
            "ai" => Some(Self::Ai),
            "noyce" => Some(Self::Noyce),
            _ => None,
        }
    }
}

/// One message entry placed inside `<spawnt_context>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandoffContextMessage {
    /// Role label (`system`, `user`, or `assistant`).
    pub role: String,
    /// Redacted message content.
    pub content: String,
}

/// Result of building handoff context from a conversation's events.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandoffContext {
    /// Ordered messages for `<spawnt_context>`.
    pub messages: Vec<HandoffContextMessage>,
    /// True when at least one middle user/assistant message did not fit in the budget.
    pub trimmed: bool,
    /// Redacted summary of the dropped middle (Noyce highlights or custom/AI summary).
    pub middle_summary: String,
    /// Redacted transcript of the dropped middle events for AI summarization.
    pub dropped_middle_text: String,
    /// Recent messages carried separately from the editable summary in a long chat.
    pub recent_messages: Vec<HandoffContextMessage>,
}

fn take_chars(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}

pub(crate) fn clip_message(text: &str, max_chars: usize) -> String {
    const MARKER: &str = "\n[Message clipped]";
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    let marker = take_chars(MARKER, max_chars);
    let body_chars = max_chars.saturating_sub(marker.chars().count());
    let head_chars = body_chars / 2;
    let tail: String = text.chars().rev().take(body_chars - head_chars).collect();
    format!(
        "{}{marker}{}",
        take_chars(text, head_chars),
        tail.chars().rev().collect::<String>()
    )
}

fn redacted_event_content(event: &ChatEvent) -> String {
    let raw = if event.role == ChatRole::User {
        redact::clean_user_message(&event.content)
    } else {
        event.content.clone()
    };
    redact::redact_chat_content(&raw)
}

/// Builds the ordered context messages for a cross-agent handoff.
///
/// Short chats that fit within [`HANDOFF_HISTORY_BUDGET_CHARS`] are returned untrimmed.
/// Long chats keep the title, the first user goal, either `custom_summary` or extracted
/// middle highlights (pinned messages, latest plan/todo list, key decisions), and the latest
/// twelve messages, sharing their remaining budget with explicit clipping markers.
#[must_use]
pub fn build_handoff_context(
    events: &[ChatEvent],
    title: Option<&str>,
    pinned_ids: &[String],
    custom_summary: Option<&str>,
) -> HandoffContext {
    let mut remaining = HANDOFF_HISTORY_BUDGET_CHARS;

    let title_msg = title.filter(|t| !t.trim().is_empty()).map(|t| {
        let content = take_chars(&redact::redact_chat_content(t), MAX_HANDOFF_TITLE_CHARS);
        remaining = remaining.saturating_sub(content.chars().count() + MESSAGE_JSON_OVERHEAD);
        HandoffContextMessage {
            role: "system".to_owned(),
            content,
        }
    });

    let original_idx = events.iter().position(|event| {
        event.role == ChatRole::User
            && !redact::clean_user_message(&event.content).trim().is_empty()
    });

    let goal_msg = original_idx.map(|idx| {
        let content = clip_message(
            &redacted_event_content(&events[idx]),
            remaining
                .saturating_sub(MESSAGE_JSON_OVERHEAD)
                .min(MAX_HANDOFF_MESSAGE_CHARS),
        );
        remaining = remaining.saturating_sub(content.chars().count() + MESSAGE_JSON_OVERHEAD);
        HandoffContextMessage {
            role: "user".to_owned(),
            content,
        }
    });

    let candidates: Vec<(usize, String)> = events
        .iter()
        .enumerate()
        .filter(|(idx, event)| {
            Some(*idx) != original_idx && matches!(event.role, ChatRole::User | ChatRole::Assistant)
        })
        .map(|(idx, event)| {
            (
                idx,
                clip_message(&redacted_event_content(event), MAX_HANDOFF_MESSAGE_CHARS),
            )
        })
        .collect();

    let total_candidate_chars: usize = candidates
        .iter()
        .map(|(_, c)| c.chars().count() + MESSAGE_JSON_OVERHEAD)
        .sum();
    let custom = custom_summary.map(str::trim).filter(|s| !s.is_empty());

    let mut messages = Vec::new();
    if let Some(msg) = title_msg {
        messages.push(msg);
    }
    if let Some(msg) = goal_msg {
        messages.push(msg);
    }

    if total_candidate_chars <= remaining && custom.is_none() {
        for (idx, content) in candidates {
            messages.push(HandoffContextMessage {
                role: events[idx].role.as_str().to_owned(),
                content,
            });
        }
        return HandoffContext {
            messages,
            trimmed: false,
            middle_summary: String::new(),
            dropped_middle_text: String::new(),
            recent_messages: Vec::new(),
        };
    }

    let trimmed = total_candidate_chars > remaining;
    let summary_reserve = remaining.min(MAX_HANDOFF_SUMMARY_CHARS);
    let recent_start_pos = candidates.len().saturating_sub(HANDOFF_RECENT_MESSAGES);
    let dropped_indices: Vec<usize> = candidates[..recent_start_pos]
        .iter()
        .map(|(idx, _)| *idx)
        .collect();

    let dropped_middle_text =
        build_dropped_transcript(events, &dropped_indices, MAX_AI_TRANSCRIPT_CHARS);

    let (summary_text, summary_prefix) = if let Some(custom_text) = custom {
        (
            redact::redact_chat_content(custom_text),
            "Summary of earlier conversation:\n",
        )
    } else {
        (
            middle_highlights(
                events,
                &dropped_indices,
                pinned_ids,
                summary_reserve.saturating_sub(64),
            ),
            "Key context from earlier in the conversation:\n",
        )
    };

    let middle_summary = if summary_text.trim().is_empty() {
        String::new()
    } else {
        let max_body = remaining.min(MAX_HANDOFF_SUMMARY_CHARS);
        let full = format!("{summary_prefix}{summary_text}");
        let bounded = take_chars(&full, max_body);
        remaining = remaining.saturating_sub(bounded.chars().count() + MESSAGE_JSON_OVERHEAD);
        messages.push(HandoffContextMessage {
            role: "system".to_owned(),
            content: bounded,
        });
        take_chars(&summary_text, max_body)
    };

    let mut recent = Vec::new();
    let recent_count = candidates.len() - recent_start_pos;
    for (offset, (idx, content)) in candidates
        .into_iter()
        .skip(recent_start_pos)
        .rev()
        .enumerate()
    {
        if remaining <= MESSAGE_JSON_OVERHEAD {
            break;
        }
        // Share the remaining space so a few large messages cannot crowd out earlier turns.
        let budget = (remaining / (recent_count - offset))
            .saturating_sub(MESSAGE_JSON_OVERHEAD)
            .min(MAX_HANDOFF_MESSAGE_CHARS);
        let clipped = clip_message(&content, budget);
        remaining = remaining.saturating_sub(clipped.chars().count() + MESSAGE_JSON_OVERHEAD);
        recent.push(HandoffContextMessage {
            role: events[idx].role.as_str().to_owned(),
            content: clipped,
        });
    }
    recent.reverse();
    messages.extend(recent.iter().cloned());

    HandoffContext {
        messages,
        trimmed,
        middle_summary,
        dropped_middle_text,
        recent_messages: recent,
    }
}

fn build_dropped_transcript(
    events: &[ChatEvent],
    dropped_indices: &[usize],
    max_chars: usize,
) -> String {
    let mut out = String::new();
    // Share the budget across the whole dropped range instead of stopping at the oldest
    // messages, so the newest dropped turns still reach the summarizer.
    let per_message = (max_chars / dropped_indices.len().max(1))
        .saturating_sub(16)
        .clamp(200, 1_200);
    for &idx in dropped_indices {
        let event = &events[idx];
        let content = take_chars(&redacted_event_content(event), per_message);
        if content.trim().is_empty() {
            continue;
        }
        let line = format!("[{}]: {}\n", event.role.as_str(), content.trim());
        if out.chars().count() + line.chars().count() > max_chars {
            break;
        }
        out.push_str(&line);
    }
    out.trim_end().to_owned()
}

/// Extracts pinned messages, the latest plan/todo list, and key decisions from `dropped_indices`.
#[must_use]
pub fn middle_highlights(
    events: &[ChatEvent],
    dropped_indices: &[usize],
    pinned_ids: &[String],
    max_chars: usize,
) -> String {
    if dropped_indices.is_empty() || max_chars == 0 {
        return String::new();
    }

    let mut sections = Vec::new();

    let pinned = extract_pinned(events, dropped_indices, pinned_ids);
    if !pinned.is_empty() {
        sections.push(format!("Pinned messages:\n{}", pinned.join("\n")));
    }

    if let Some(plan) = extract_latest_plan(events, dropped_indices) {
        sections.push(format!("Latest plan:\n{plan}"));
    }

    let last_result = dropped_indices.iter().rev().find_map(|&idx| {
        let event = &events[idx];
        if event.role != ChatRole::Assistant {
            return None;
        }
        let text = redacted_event_content(event);
        let text = text.trim();
        (!text.is_empty()).then(|| take_chars(text, 700))
    });
    if let Some(result) = last_result {
        sections.push(format!(
            "Last assistant result before the carried-over turns:\n{result}"
        ));
    }

    let decisions = extract_decisions(events, dropped_indices);
    if !decisions.is_empty() {
        sections.push(format!("Decisions:\n{}", decisions.join("\n")));
    }

    let updates: Vec<_> = dropped_indices
        .iter()
        .rev()
        .filter_map(|&idx| {
            let event = &events[idx];
            if event.role != ChatRole::User || pinned_ids.contains(&event.event_id) {
                return None;
            }
            let content = redacted_event_content(event);
            let content = content.trim();
            (!content.is_empty()).then(|| format!("- {}", take_chars(content, 350)))
        })
        .take(4)
        .collect();
    if !updates.is_empty() {
        sections.insert(
            0,
            format!(
                "Recent user updates before the carried-over turns:\n{}",
                updates.into_iter().rev().collect::<Vec<_>>().join("\n")
            ),
        );
    }

    take_chars(&sections.join("\n\n"), max_chars)
}

fn extract_pinned(
    events: &[ChatEvent],
    dropped_indices: &[usize],
    pinned_ids: &[String],
) -> Vec<String> {
    let mut out = Vec::new();
    for &idx in dropped_indices {
        let event = &events[idx];
        let text = redacted_event_content(event);
        let trimmed = text.trim();
        let lower = trimmed.to_ascii_lowercase();
        let is_pinned = pinned_ids.iter().any(|id| id == &event.event_id)
            || lower.starts_with("[pinned]")
            || lower.starts_with("[starred]");
        if is_pinned && !trimmed.is_empty() {
            out.push(format!(
                "- ({}): {}",
                event.role.as_str(),
                take_chars(trimmed, 500)
            ));
        }
    }
    out
}

fn extract_latest_plan(events: &[ChatEvent], dropped_indices: &[usize]) -> Option<String> {
    for &idx in dropped_indices.iter().rev() {
        let event = &events[idx];
        if !matches!(event.role, ChatRole::Assistant | ChatRole::User) {
            continue;
        }
        let text = redacted_event_content(event);
        if let Some(plan) = find_plan_block(&text) {
            return Some(take_chars(&plan, 1_500));
        }
    }
    None
}

fn is_task_checkbox(line: &str) -> bool {
    let t = line.trim_start();
    t.starts_with("- [ ] ")
        || t.starts_with("- [x] ")
        || t.starts_with("- [X] ")
        || t.starts_with("* [ ] ")
        || t.starts_with("* [x] ")
        || t.starts_with("* [X] ")
}

fn is_list_item(line: &str) -> bool {
    let t = line.trim_start();
    if t.starts_with("- ") || t.starts_with("* ") {
        return true;
    }
    let digits: String = t.chars().take_while(char::is_ascii_digit).collect();
    !digits.is_empty() && t[digits.len()..].starts_with(". ")
}

fn is_plan_header(line: &str) -> bool {
    let lower = line
        .trim()
        .trim_start_matches('#')
        .trim()
        .to_ascii_lowercase();
    const HEADERS: [&str; 12] = [
        "plan:",
        "todo:",
        "to-do:",
        "to do:",
        "tasks:",
        "open tasks:",
        "next steps:",
        "remaining:",
        "checklist:",
        "action items:",
        "plan",
        "todo",
    ];
    HEADERS.iter().any(|h| {
        if h.ends_with(':') {
            lower.starts_with(h)
        } else {
            lower == *h
        }
    })
}

/// The tasks of the plan a message states, or `None` when it states none.
pub(crate) fn plan_items(text: &str) -> Option<Vec<TodoItem>> {
    let block = find_plan_block(text)?;
    let items: Vec<TodoItem> = block
        .lines()
        .filter(|line| is_list_item(line))
        .map(|line| {
            let text = line.trim_start_matches(|c: char| c.is_ascii_digit() || "-*. ".contains(c));
            let (text, status) = match text.split_once("] ") {
                Some(("[x" | "[X", rest)) => (rest, TodoStatus::Done),
                Some(("[ ", rest)) => (rest, TodoStatus::Open),
                _ => (text, TodoStatus::Open),
            };
            TodoItem {
                text: take_chars(text.trim(), MAX_TODO),
                status,
            }
        })
        .collect();
    (!items.is_empty()).then_some(items)
}

fn find_plan_block(text: &str) -> Option<String> {
    let lines: Vec<&str> = text.lines().collect();

    // 1. Prefer an explicit plan/todo header followed by list items (or inline content).
    for (i, line) in lines.iter().enumerate() {
        if is_plan_header(line) {
            let mut block = vec![line.trim().to_owned()];
            for next in lines.iter().skip(i + 1) {
                if next.trim().is_empty() {
                    if block.len() > 1 {
                        break;
                    }
                    continue;
                }
                if is_list_item(next) || is_task_checkbox(next) {
                    block.push(next.trim().to_owned());
                } else {
                    break;
                }
            }
            if block.len() > 1 {
                return Some(block.join("\n"));
            }
        }
    }

    // 2. Otherwise look for a contiguous markdown checkbox list (>= 2 items).
    let mut i = 0;
    while i < lines.len() {
        if is_task_checkbox(lines[i]) {
            let mut block = Vec::new();
            if i > 0 && !lines[i - 1].trim().is_empty() {
                block.push(lines[i - 1].trim().to_owned());
            }
            while i < lines.len() && is_task_checkbox(lines[i]) {
                block.push(lines[i].trim().to_owned());
                i += 1;
            }
            if block.iter().filter(|l| is_task_checkbox(l)).count() >= 2 {
                return Some(block.join("\n"));
            }
        }
        i += 1;
    }

    None
}

pub(crate) const DECISION_MARKERS: [&str; 19] = [
    "we'll use ",
    "we will use ",
    "let's use ",
    "decided to ",
    "decision:",
    "agreed:",
    "we chose ",
    "we're using ",
    "we are using ",
    "going with ",
    "settled on ",
    "switched to ",
    "approach:",
    "architecture:",
    "constraint:",
    "requirement:",
    "must use ",
    "instead of ",
    "confirmed:",
];

fn extract_decisions(events: &[ChatEvent], dropped_indices: &[usize]) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut seen_norm: Vec<String> = Vec::new();

    for &idx in dropped_indices {
        let event = &events[idx];
        if !matches!(event.role, ChatRole::User | ChatRole::Assistant) {
            continue;
        }
        let text = redacted_event_content(event);
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || is_task_checkbox(trimmed) {
                continue;
            }
            let lower = trimmed.to_ascii_lowercase();
            if DECISION_MARKERS.iter().any(|m| lower.contains(m)) {
                let clipped = take_chars(trimmed, 300);
                let norm = clipped.to_ascii_lowercase();
                if !seen_norm.contains(&norm) {
                    seen_norm.push(norm);
                    found.push(format!("- {clipped}"));
                }
            }
        }
    }

    if found.len() > 8 {
        found.drain(..found.len() - 8);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    fn event(idx: i64, role: ChatRole, content: &str) -> ChatEvent {
        ChatEvent {
            event_id: format!("e-{idx}"),
            session_id: "claude-code:test".into(),
            turn_index: idx,
            role,
            content: content.into(),
            tool_name: None,
            status: None,
            created_at: Utc::now(),
        }
    }

    #[test]
    fn mode_round_trips_and_defaults_to_ask() {
        assert_eq!(HandoffSummaryMode::default(), HandoffSummaryMode::Ask);
        for mode in [
            HandoffSummaryMode::Ask,
            HandoffSummaryMode::Ai,
            HandoffSummaryMode::Noyce,
        ] {
            assert_eq!(HandoffSummaryMode::parse_mode(mode.as_str()), Some(mode));
        }
        assert_eq!(HandoffSummaryMode::parse_mode("unknown"), None);
    }

    #[test]
    fn middle_highlights_preserve_user_corrections_without_decision_keywords() {
        let events = [
            event(0, ChatRole::User, "Only show Spotify when connected."),
            event(1, ChatRole::Assistant, "Working on the change."),
            event(
                2,
                ChatRole::User,
                "Build the APK locally and put it on my Desktop.",
            ),
        ];
        let summary = middle_highlights(&events, &[0, 1, 2], &[], 1_000);
        assert!(summary.contains("Only show Spotify when connected."));
        assert!(summary.contains("Build the APK locally and put it on my Desktop."));
    }

    #[test]
    fn short_chat_is_not_trimmed() {
        let events = vec![
            event(0, ChatRole::User, "Add dark mode toggle"),
            event(1, ChatRole::Assistant, "Working on src/theme.ts"),
        ];
        let ctx = build_handoff_context(&events, Some("Theme"), &[], None);
        assert!(!ctx.trimmed);
        assert!(ctx.middle_summary.is_empty());
        assert_eq!(ctx.messages.len(), 3);
    }

    #[test]
    fn long_handoff_keeps_twelve_recent_messages_even_with_an_oversized_goal() {
        let mut events = vec![event(0, ChatRole::User, &"original goal ".repeat(4000))];
        for i in 1..=30 {
            let role = if i % 2 == 0 {
                ChatRole::User
            } else {
                ChatRole::Assistant
            };
            events.push(event(
                i,
                role,
                &format!("message-{i}: {}", "detail ".repeat(900)),
            ));
        }
        let ctx = build_handoff_context(&events, Some("Long chat"), &[], None);
        let recent: Vec<_> = ctx
            .messages
            .iter()
            .filter(|message| message.content.starts_with("message-"))
            .collect();
        assert_eq!(recent.len(), 12);
        for (message, number) in recent.iter().zip(19..=30) {
            assert!(message.content.starts_with(&format!("message-{number}:")));
            assert!(message.content.contains("[Message clipped]"));
            assert_eq!(
                message.role,
                if number % 2 == 0 { "user" } else { "assistant" }
            );
        }
        assert!(ctx.trimmed);
        assert!(
            ctx.messages
                .iter()
                .map(|message| message.content.chars().count() + MESSAGE_JSON_OVERHEAD)
                .sum::<usize>()
                <= HANDOFF_HISTORY_BUDGET_CHARS
        );
    }

    #[test]
    fn highlights_keep_short_assistant_results() {
        let events = [
            event(0, ChatRole::User, "Run the tests"),
            event(1, ChatRole::Assistant, "All 42 tests passed."),
        ];
        let summary = middle_highlights(&events, &[0, 1], &[], 1000);
        assert!(summary.contains("All 42 tests passed."));
    }

    #[test]
    fn clipping_keeps_both_ends_and_marks_the_missing_middle() {
        let text = format!(
            "Original goal: {} Keep the tail constraint",
            "界".repeat(8000)
        );
        let clipped = clip_message(&text, 100);
        assert!(clipped.starts_with("Original goal:"));
        assert!(clipped.ends_with("Keep the tail constraint"));
        assert!(clipped.contains("[Message clipped]"));
        assert_eq!(clipped.chars().count(), 100);
    }

    #[test]
    fn long_chat_preserves_middle_decisions_plan_and_pinned() {
        let mut events = vec![
            event(0, ChatRole::User, "Build idempotency layer for billing"),
            event(
                1,
                ChatRole::Assistant,
                "We'll use PostgreSQL advisory locks instead of Redis for idempotency keys.\n\nPlan:\n- [x] Add lock helper in src/locks.rs\n- [ ] Add concurrent lock test in src/locks_test.rs",
            ),
            event(2, ChatRole::User, "[pinned] Keep lock timeout under 250ms."),
        ];
        for i in 3..40 {
            events.push(event(i, ChatRole::Assistant, &"filler ".repeat(300)));
        }
        events.push(event(40, ChatRole::User, "Now update README"));
        events.push(event(41, ChatRole::Assistant, "Updated README."));

        let ctx = build_handoff_context(&events, Some("Billing locks"), &[], None);
        assert!(ctx.trimmed);
        assert!(ctx.middle_summary.contains("PostgreSQL advisory locks"));
        assert!(ctx.middle_summary.contains("src/locks_test.rs"));
        assert!(ctx.middle_summary.contains("Keep lock timeout under 250ms"));
        let total_chars: usize = ctx.messages.iter().map(|m| m.content.chars().count()).sum();
        assert!(total_chars <= HANDOFF_HISTORY_BUDGET_CHARS);
    }

    #[test]
    fn dropped_transcript_covers_newest_dropped_turns_and_last_result() {
        let mut events = vec![event(0, ChatRole::User, "Ship the release")];
        for i in 1..120 {
            let role = if i % 2 == 0 {
                ChatRole::User
            } else {
                ChatRole::Assistant
            };
            events.push(event(
                i,
                role,
                &format!("step {i} {}", "detail ".repeat(150)),
            ));
        }
        events.push(event(
            120,
            ChatRole::Assistant,
            &format!("FINAL-OUTCOME the build is green. {}", "ok ".repeat(60)),
        ));
        events.push(event(121, ChatRole::User, "next"));
        events.push(event(122, ChatRole::Assistant, &"tail ".repeat(7000)));
        let ctx = build_handoff_context(&events, None, &[], None);
        assert!(ctx.trimmed);
        assert!(ctx.dropped_middle_text.contains("step 90 "));
        assert!(ctx.middle_summary.contains("Last assistant result"));
    }
}

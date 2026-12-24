//! Works out what a chat's record says now: its topics, changed files, tests, tasks, decisions
//! and open requests. Pure and repeatable: the same calls and messages give the same view.

use super::requests::{
    RequestKind, RequestState, content_words, detect_requests, detect_withdrawal, share_of,
};
use super::types::{
    MAX_COMMAND, StepClass, StepOutcome, TodoItem, TodoStatus, ToolStep, word_enum,
};
use crate::handoff::{DECISION_MARKERS, plan_items};
use crate::{ChatEvent, ChatRole, redact};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

word_enum! {
    /// Where an entry comes from.
    Origin {
        /// Seen in the agent's own log.
        Observed => "observed",
        /// An agent put it on record with Noyce's tool.
        AgentDeclared => "agent_declared",
        /// The person marked it.
        UserPinned => "user_pinned",
        /// Read from text by a rule.
        Heuristic => "heuristic",
        /// Written by the optional AI summary.
        AiSummary => "ai_summary",
    }
}

word_enum! {
    /// What somebody put on record on purpose.
    MarkKind {
        /// A settled choice.
        Decision => "decision",
        /// A request the rules missed.
        Request => "request",
        /// A standing rule the rules missed.
        Constraint => "constraint",
        /// The state of a request (`key` is its id).
        RequestStatus => "request_status",
        /// A topic starts at the message `key`.
        TopicStart => "topic_start",
        /// No topic starts at the message `key`.
        TopicJoin => "topic_join",
        /// The name of the topic that starts at the message `key`.
        TopicName => "topic_name",
    }
}

/// Something a person or an agent put on record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    /// What it is.
    pub kind: MarkKind,
    /// What it is about: a message's event id, a request's id, or its own id.
    pub key: String,
    /// Redacted text.
    pub text: String,
    /// State word, where the kind has one.
    pub status: Option<String>,
    /// Who made it.
    pub origin: Origin,
    /// Files it concerns.
    pub files: Vec<String>,
    /// When it was made.
    pub at: DateTime<Utc>,
}

/// Everything a view is worked out from.
#[derive(Debug, Clone, Copy)]
pub struct LedgerInput<'a> {
    /// The chat's messages, oldest first.
    pub messages: &'a [ChatEvent],
    /// Its recorded tool calls, oldest first.
    pub steps: &'a [ToolStep],
    /// What was put on record on purpose.
    pub marks: &'a [Mark],
    /// Sessions that worked for the chat as subagents.
    pub subagents: &'a HashSet<String>,
    /// When recording began; calls before it are not known.
    pub recorded_since: Option<DateTime<Utc>>,
}

/// One message of the chat, redacted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Message {
    /// Position in the chat, from 1.
    pub number: usize,
    /// The event's id.
    pub event_id: String,
    /// Whether the person wrote it.
    pub from_user: bool,
    /// Redacted text.
    pub text: String,
    /// When it was written.
    pub at: DateTime<Utc>,
    /// Index into [`LedgerView::topics`].
    pub topic: usize,
}

/// One subject the chat worked on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Topic {
    /// Event id of the message it starts at.
    pub id: String,
    /// The name the person gave it, else its first message.
    pub label: String,
    /// The person's messages in it, as message numbers.
    pub messages: Vec<usize>,
    /// Files worked on, changed ones first.
    pub files: Vec<String>,
    /// When it was last worked on.
    pub last_at: DateTime<Utc>,
}

word_enum! {
    /// The last thing done to a file.
    FileAction {
        /// Only read.
        Read => "read",
        /// Written as a whole.
        Written => "written",
        /// Changed.
        Edited => "edited",
        /// Deleted.
        Deleted => "deleted",
    }
}

/// A file the chat worked on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileEntry {
    /// Repository-relative, or whole when it is outside the chat's checkout.
    pub path: String,
    /// The last change, or `Read` when it was never changed.
    pub action: FileAction,
    /// When that was.
    pub at: DateTime<Utc>,
    /// Every topic that touched it.
    pub topics: Vec<usize>,
    /// How many calls changed it.
    pub changes: usize,
}

word_enum! {
    /// How a test command last ended.
    TestState {
        /// All tests passed.
        Passing => "passing",
        /// Some failed.
        Failing => "failing",
        /// The log does not say.
        Unknown => "unknown",
    }
}

/// The last run of one test command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TestEntry {
    /// The command.
    pub command: String,
    /// How it ended.
    pub state: TestState,
    /// Tests that passed, read from the runner's text.
    pub passed: Option<u32>,
    /// Tests that failed, read from the runner's text.
    pub failed: Option<u32>,
    /// Names of failing tests.
    pub failing: Vec<String>,
    /// When it ran.
    pub at: DateTime<Utc>,
    /// Topic it ran in.
    pub topic: usize,
    /// Files changed since it ran.
    pub changed_since: Vec<String>,
    /// Files changed between its last failure and the pass after it.
    pub fixed_by: Vec<String>,
}

/// A command that failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Failure {
    /// The command.
    pub command: String,
    /// The line that says why.
    pub error: String,
    /// When it last failed.
    pub at: DateTime<Utc>,
    /// Topic it ran in.
    pub topic: usize,
    /// Whether the same command worked later.
    pub resolved: bool,
    /// Files changed between the failure and the success.
    pub fixed_by: Vec<String>,
}

/// Something the person asked for besides the message itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Request {
    /// Stable id.
    pub id: String,
    /// What it asks for.
    pub kind: RequestKind,
    /// Where it stands.
    pub state: RequestState,
    /// The person's own words, redacted.
    pub text: String,
    /// Number of the message it is in.
    pub message: usize,
    /// Its topic.
    pub topic: usize,
    /// Who found it.
    pub origin: Origin,
}

/// A settled choice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Decision {
    /// The mark's key, or an id of its own when a rule found it.
    pub id: String,
    /// Redacted text.
    pub text: String,
    /// Who made or found it.
    pub origin: Origin,
    /// Files it concerns.
    pub files: Vec<String>,
    /// When.
    pub at: DateTime<Utc>,
    /// Its topic.
    pub topic: usize,
}

/// What a chat's record says now.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct LedgerView {
    /// The conversation, without tool lines.
    #[serde(skip)]
    pub messages: Vec<Message>,
    /// Subjects in the order they came up.
    pub topics: Vec<Topic>,
    /// The topic of the last message.
    pub current_topic: usize,
    /// Files, latest first.
    pub files: Vec<FileEntry>,
    /// Test commands, latest first.
    pub tests: Vec<TestEntry>,
    /// Failed commands, latest first.
    pub failures: Vec<Failure>,
    /// The agent's task list.
    pub tasks: Vec<TodoItem>,
    /// Requests and rules, oldest first.
    pub requests: Vec<Request>,
    /// Decisions, oldest first.
    pub decisions: Vec<Decision>,
    /// Set when the chat is older than its record.
    pub recorded_since: Option<DateTime<Utc>>,
}

/// A stable short id for something found in a message.
fn short_id(event_id: &str, text: &str) -> String {
    let hash = event_id
        .bytes()
        .chain(text.bytes())
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
    format!("r{:08x}", hash >> 32)
}

/// Works out the view.
#[must_use]
pub fn build_view(input: &LedgerInput<'_>) -> LedgerView {
    let mut messages = conversation(input.messages);
    // Number of the person's message each call was made for: the last one before it.
    let asked: Vec<usize> = (0..messages.len())
        .filter(|i| messages[*i].from_user)
        .collect();
    let turn_of = |at: DateTime<Utc>| {
        asked
            .partition_point(|i| messages[*i].at <= at)
            .saturating_sub(1)
    };
    let turns: Vec<usize> = input.steps.iter().map(|s| turn_of(s.started_at)).collect();
    let (topics, topic_of_turn) = topics(&messages, &asked, input, &turns);
    // By position: two messages may share a time.
    let mut seen = 0_usize;
    for message in &mut messages {
        seen += usize::from(message.from_user);
        let turn = seen.saturating_sub(1);
        message.topic = topic_of_turn.get(turn).copied().unwrap_or(0);
    }
    let step_topics: Vec<usize> = turns
        .iter()
        .map(|turn| topic_of_turn.get(*turn).copied().unwrap_or(0))
        .collect();
    let (files, tests, failures) = work(input.steps, &step_topics);
    let mut tasks = tasks(input);
    if tasks.is_empty() {
        tasks = messages
            .iter()
            .rev()
            .filter(|m| !m.from_user)
            .find_map(|m| plan_items(&m.text))
            .unwrap_or_default();
    }
    let requests = requests(&messages, input.marks, &tasks);
    let decisions = decisions(&messages, input.marks);
    let first = messages.first().map(|m| m.at);
    LedgerView {
        current_topic: topic_of_turn.last().copied().unwrap_or(0),
        recorded_since: input
            .recorded_since
            .filter(|since| first.is_some_and(|first| first < *since)),
        messages,
        topics,
        files,
        tests,
        failures,
        tasks,
        requests,
        decisions,
    }
}

/// A person's message without what agents and Noyce wrap around it. Of pasted text only the tags
/// go.
fn own_words(content: &str) -> String {
    const PASTE: &str = "pasted_content";
    let cleaned = redact::clean_user_message(content);
    let mut text = redact::strip_side_chat_context(&cleaned).to_owned();
    text = text.replace(&format!("</{PASTE}>"), "");
    let open = format!("<{PASTE}");
    let mut from = 0;
    while let Some(found) = text[from..].find(&open) {
        let at = from + found;
        let after = &text[at + open.len()..];
        if !after.starts_with(['>', ' ', '\t', '\n', '\r']) {
            from = at + open.len();
            continue;
        }
        let end = after
            .find('>')
            .map_or(text.len(), |i| at + open.len() + i + 1);
        text.replace_range(at..end, "");
        from = at;
    }
    text
}

fn conversation(events: &[ChatEvent]) -> Vec<Message> {
    let mut out: Vec<Message> = events
        .iter()
        .filter(|event| matches!(event.role, ChatRole::User | ChatRole::Assistant))
        .filter_map(|event| {
            let from_user = event.role == ChatRole::User;
            let text = if from_user {
                redact::redact_chat_content(&own_words(&event.content))
            } else {
                redact::redact_chat_content(&event.content)
            };
            let text = text.trim();
            (!text.is_empty()).then(|| Message {
                number: 0,
                event_id: event.event_id.clone(),
                from_user,
                text: text.to_owned(),
                at: event.created_at,
                topic: 0,
            })
        })
        .collect();
    out.sort_by_key(|message| message.at);
    for (index, message) in out.iter_mut().enumerate() {
        message.number = index + 1;
    }
    out
}

const NEW_TOPIC: &[&str] = &[
    "new thing",
    "new task",
    "next task",
    "new topic",
    "unrelated",
    "different question",
    "different topic",
    "another thing",
    "separate issue",
    "separate question",
    "something else",
    "switching to",
    "switch to something",
    "moving on",
    "lets move on",
    "let's move on",
    "next up",
];

const RETURN_TO: &[&str] = &["back to", "return to", "returning to"];

/// Points a message needs to start a topic.
const NEW_TOPIC_AT: u32 = 45;

#[derive(Default)]
struct Turn {
    files: HashSet<String>,
    tasks_replaced: bool,
}

struct Segment {
    words: HashSet<String>,
    files: HashSet<String>,
    turns: Vec<usize>,
}

#[allow(clippy::cast_precision_loss)]
fn share_files(turn: &HashSet<String>, topic: &HashSet<String>) -> f32 {
    if turn.is_empty() {
        return 0.0;
    }
    turn.intersection(topic).count() as f32 / turn.len() as f32
}

/// Splits the person's messages into topics; a later message may return to an earlier one.
/// Gives the topics and, for each of those messages, the index of its topic.
fn topics(
    messages: &[Message],
    asked: &[usize],
    input: &LedgerInput<'_>,
    turn_of_step: &[usize],
) -> (Vec<Topic>, Vec<usize>) {
    let mut turns: Vec<Turn> = asked.iter().map(|_| Turn::default()).collect();
    let mut list: HashSet<String> = HashSet::new();
    for (step, turn) in input.steps.iter().zip(turn_of_step) {
        let Some(turn) = turns.get_mut(*turn) else {
            continue;
        };
        if touches(step) {
            turn.files.extend(step.paths.iter().cloned());
        }
        if let Some(todos) = whole_list(step, input.subagents) {
            let next: HashSet<String> = todos.iter().map(|t| t.text.clone()).collect();
            turn.tasks_replaced |= !list.is_empty() && list.is_disjoint(&next);
            list = next;
        }
    }
    let marked = |kind: MarkKind, id: &str| {
        input
            .marks
            .iter()
            .rev()
            .find(|mark| mark.kind == kind && mark.key == id)
    };
    let mut segments: Vec<Segment> = Vec::new();
    let mut topic_of_turn = Vec::with_capacity(asked.len());
    let mut current = 0;
    for (index, turn) in turns.iter().enumerate() {
        let message = &messages[asked[index]];
        let lower = message.text.to_lowercase();
        // A cue counts at the start of a message, not somewhere in a long paste.
        let opening: String = lower.chars().take(160).collect();
        let words = content_words(&message.text.chars().take(2_000).collect::<String>());
        let next =
            if segments.is_empty() || marked(MarkKind::TopicStart, &message.event_id).is_some() {
                None
            } else if marked(MarkKind::TopicJoin, &message.event_id).is_some() {
                Some(current)
            } else {
                let here = &segments[current];
                let returns = RETURN_TO.iter().find_map(|cue| opening.split_once(cue));
                let named = returns.and_then(|(_, rest)| {
                    let subject = content_words(rest);
                    best(&segments, |segment| {
                        let files: HashSet<String> = segment
                            .files
                            .iter()
                            .flat_map(|f| content_words(f))
                            .collect();
                        share_of(&subject, &segment.words).max(share_of(&subject, &files))
                    })
                    .filter(|(_, score)| *score >= 0.5)
                });
                let elsewhere = turn.files.len() >= 2
                    && here.files.len() >= 2
                    && share_files(&turn.files, &here.files) < 0.2;
                let earlier = best(&segments, |segment| {
                    share_files(&turn.files, &segment.files)
                })
                .filter(|(at, share)| elsewhere && *at != current && *share >= 0.5);
                if let Some((at, _)) = named.or(earlier) {
                    Some(at)
                } else {
                    let last = here.turns.last().map(|t| messages[asked[*t]].at);
                    let gap = last.is_some_and(|at| message.at - at > Duration::hours(2));
                    let other_words = words.len() >= 4 && words.is_disjoint(&here.words);
                    let points = 50 * u32::from(NEW_TOPIC.iter().any(|cue| opening.contains(cue)))
                        + 30 * u32::from(elsewhere)
                        + 20 * u32::from(turn.tasks_replaced)
                        + 15 * u32::from(gap)
                        + 15 * u32::from(other_words);
                    (points < NEW_TOPIC_AT).then_some(current)
                }
            };
        current = next.unwrap_or_else(|| {
            segments.push(Segment {
                words: HashSet::new(),
                files: HashSet::new(),
                turns: Vec::new(),
            });
            segments.len() - 1
        });
        let segment = &mut segments[current];
        segment.words.extend(words);
        segment.files.extend(turn.files.iter().cloned());
        segment.turns.push(index);
        topic_of_turn.push(current);
    }
    let topics = segments
        .iter()
        .map(|segment| {
            let first = &messages[asked[segment.turns[0]]];
            let mut files: Vec<String> = segment.files.iter().cloned().collect();
            files.sort();
            Topic {
                id: first.event_id.clone(),
                label: marked(MarkKind::TopicName, &first.event_id)
                    .map_or_else(|| label(&first.text), |mark| mark.text.clone()),
                messages: segment
                    .turns
                    .iter()
                    .map(|turn| messages[asked[*turn]].number)
                    .collect(),
                files,
                last_at: segment
                    .turns
                    .last()
                    .map_or(first.at, |turn| messages[asked[*turn]].at),
            }
        })
        .collect();
    (topics, topic_of_turn)
}

/// The segment with the highest score above zero, the latest one of equals.
fn best(segments: &[Segment], score: impl Fn(&Segment) -> f32) -> Option<(usize, f32)> {
    segments
        .iter()
        .enumerate()
        .map(|(index, segment)| (index, score(segment)))
        .filter(|(_, score)| *score > 0.0)
        .max_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)))
}

fn label(text: &str) -> String {
    let line = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= 80 {
        return line;
    }
    let cut: String = line.chars().take(77).collect();
    format!("{}...", cut.trim_end())
}

fn touches(step: &ToolStep) -> bool {
    step.outcome != StepOutcome::Failed
        && matches!(
            step.class,
            StepClass::Read | StepClass::Edit | StepClass::Write | StepClass::Delete
        )
}

/// Whether a part of a command only prepares what follows it.
fn prepares(part: &str) -> bool {
    let part = part.trim();
    part.is_empty()
        || ["cd ", "export ", "set ", "$env:"]
            .iter()
            .any(|s| part.starts_with(s))
        // `NAME=value` with no command after it.
        || part.split_once('=').is_some_and(|(name, value)| {
            let name_only = name.chars().all(|c| c == '_' || c.is_ascii_alphanumeric());
            name_only && !name.is_empty() && !value.contains([' ', '"', '\''])
        })
}

/// Where the first pipe outside quotes is, and whether the exit code is the main command's: not
/// behind a pipe, `|| true`, a later command or `&`.
fn shell_shape(command: &str) -> (Option<usize>, bool) {
    let (mut pipe, mut tells) = (None, true);
    let mut quote = None;
    let mut part = 0;
    let mut chars = command.char_indices().peekable();
    let mut last = ' ';
    while let Some((at, c)) = chars.next() {
        let next = chars.peek().map(|(_, c)| *c);
        match (quote, c) {
            (Some(open), _) if open == c => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'' | '`') => quote = Some(c),
            (None, '|') => {
                pipe.get_or_insert(at);
                tells = false;
            }
            (None, ';' | '\n') => {
                let more = !command[at + 1..].trim().is_empty();
                tells &= !more || prepares(&command[part..at]);
                part = at + 1;
            }
            (None, '&') if next == Some('&') => {
                chars.next();
                part = at + 2;
            }
            (None, '&') if last != '>' && next != Some('>') => tells = false,
            _ => {}
        }
        last = c;
    }
    (pipe, tells)
}

/// The folder a command changes to, and the command without what does not change its meaning, so
/// that reruns are recognised.
fn same_command(command: &str) -> (String, String) {
    let mut command = &command[..shell_shape(command).0.unwrap_or(command.len())];
    let mut folder = "";
    // Up to the first command that does something. Quotes there only hold a value or a folder.
    while let Some((part, rest)) = command.split_once([';', '\n'])
        && part.split("&&").all(prepares)
        && part.matches(['"', '\'']).count() % 2 == 0
    {
        for to in part
            .split("&&")
            .filter_map(|it| it.trim().strip_prefix("cd "))
        {
            folder = to.trim();
        }
        command = rest;
    }
    let main: Vec<&str> = command
        .split("&&")
        .map(str::trim)
        .filter(|part| {
            if let Some(to) = part.strip_prefix("cd ") {
                folder = to.trim();
            }
            !prepares(part)
        })
        .collect();
    let main = main.join(" && ").replace("2>&1", "");
    let main = main.split_whitespace().collect::<Vec<_>>().join(" ");
    (folder.to_owned(), main)
}

/// Commands that look around; one that finds nothing is not a failed attempt.
fn only_looks(command: &str) -> bool {
    let mut words = command.split_whitespace();
    let program = words.next().unwrap_or("");
    match program.rsplit('/').next().unwrap_or(program) {
        "ls" | "cat" | "head" | "tail" | "grep" | "rg" | "find" | "test" | "[" | "which"
        | "stat" | "sed" | "awk" | "echo" | "wc" | "diff" | "cmp" | "file" | "pwd" | "sleep"
        | "Get-Content" | "Get-ChildItem" | "Select-String" | "Test-Path" | "type" | "dir" => true,
        "git" => matches!(
            words.next(),
            Some("status" | "log" | "diff" | "show" | "grep" | "ls-files" | "rev-parse")
        ),
        _ => false,
    }
}

/// Most files named as changed between two runs of a command.
const MAX_CHANGED: usize = 50;

type Work = (Vec<FileEntry>, Vec<TestEntry>, Vec<Failure>);

fn work(steps: &[ToolStep], topics: &[usize]) -> Work {
    let mut files: BTreeMap<String, FileEntry> = BTreeMap::new();
    let mut tests: HashMap<String, TestEntry> = HashMap::new();
    let mut failures: HashMap<String, Failure> = HashMap::new();
    // Changes in order, to say what lies between a failure and the success after it.
    let mut changes: Vec<(DateTime<Utc>, &String)> = Vec::new();
    let between = |changes: &[(DateTime<Utc>, &String)], from: DateTime<Utc>| {
        let mut seen: HashSet<&String> = HashSet::new();
        let mut out: Vec<String> = changes
            .iter()
            .rev()
            .take_while(|(at, _)| *at > from)
            .filter(|(_, path)| seen.insert(path))
            .take(MAX_CHANGED)
            .map(|(_, path)| (*path).clone())
            .collect();
        out.reverse();
        out
    };
    // Folders each command ran in. One without a folder belongs to the only one known.
    let mut folders: HashMap<String, Vec<String>> = HashMap::new();
    for (step, topic) in steps.iter().zip(topics) {
        let at = step.ended_at.unwrap_or(step.started_at);
        if touches(step) {
            let action = match step.class {
                StepClass::Edit => FileAction::Edited,
                StepClass::Write => FileAction::Written,
                StepClass::Delete => FileAction::Deleted,
                _ => FileAction::Read,
            };
            for path in &step.paths {
                let entry = files.entry(path.clone()).or_insert_with(|| FileEntry {
                    path: path.clone(),
                    action,
                    at,
                    topics: Vec::new(),
                    changes: 0,
                });
                if !entry.topics.contains(topic) {
                    entry.topics.push(*topic);
                }
                if action != FileAction::Read {
                    entry.action = action;
                    entry.at = at;
                    entry.changes += 1;
                    changes.push((at, path));
                }
            }
        }
        let Some(command) = &step.command else {
            continue;
        };
        let (_, exit_tells) = shell_shape(command);
        let (mut folder, main) = same_command(command);
        let known = folders.entry(main.clone()).or_default();
        if folder.is_empty() && known.len() == 1 {
            folder.clone_from(&known[0]);
        } else if !known.contains(&folder) {
            known.push(folder.clone());
        }
        let looks = only_looks(&main);
        let shown = if folder.is_empty() {
            main
        } else {
            format!("cd {folder} && {main}")
        };
        // Of a command that was cut when it was saved, the part that differs may be gone.
        let key = if command.chars().count() < MAX_COMMAND {
            shown.clone()
        } else {
            command.clone()
        };
        if let Some(run) = &step.test {
            let state = match step.outcome {
                _ if run.failed.is_some_and(|failed| failed > 0) => TestState::Failing,
                StepOutcome::Failed => TestState::Failing,
                StepOutcome::Ok if run.failed == Some(0) || exit_tells => TestState::Passing,
                _ => TestState::Unknown,
            };
            let before = tests.remove(&key);
            let fixed_by = match &before {
                Some(old) if state == TestState::Passing && old.state == TestState::Failing => {
                    between(&changes, old.at)
                }
                Some(old) if state == TestState::Passing => old.fixed_by.clone(),
                _ => Vec::new(),
            };
            tests.insert(
                key,
                TestEntry {
                    command: shown,
                    state,
                    passed: run.passed,
                    failed: run.failed,
                    failing: run.failing.clone(),
                    at,
                    topic: *topic,
                    changed_since: Vec::new(),
                    fixed_by,
                },
            );
        } else if step.outcome == StepOutcome::Failed {
            if let Some(error) = step.error_line.clone().filter(|_| !looks) {
                failures.insert(
                    key,
                    Failure {
                        command: shown,
                        error,
                        at,
                        topic: *topic,
                        resolved: false,
                        fixed_by: Vec::new(),
                    },
                );
            }
        } else if step.outcome == StepOutcome::Ok
            && exit_tells
            && let Some(failure) = failures.get_mut(&key).filter(|f| !f.resolved)
        {
            failure.resolved = true;
            failure.fixed_by = between(&changes, failure.at);
        }
    }
    let mut tests: Vec<TestEntry> = tests.into_values().collect();
    let mut files: Vec<FileEntry> = files.into_values().collect();
    let mut failures: Vec<Failure> = failures.into_values().collect();
    files.sort_by(|a, b| b.at.cmp(&a.at).then(a.path.cmp(&b.path)));
    for test in &mut tests {
        test.changed_since = files
            .iter()
            .take_while(|file| file.at > test.at)
            .filter(|file| file.action != FileAction::Read)
            .take(MAX_CHANGED)
            .map(|file| file.path.clone())
            .collect();
        test.changed_since.reverse();
    }
    tests.sort_by(|a, b| b.at.cmp(&a.at).then(a.command.cmp(&b.command)));
    failures.sort_by(|a, b| b.at.cmp(&a.at).then(a.command.cmp(&b.command)));
    (files, tests, failures)
}

/// The whole task list a call sets, for the chat's own agent.
fn whole_list<'a>(step: &'a ToolStep, subagents: &HashSet<String>) -> Option<&'a Vec<TodoItem>> {
    step.todos
        .as_ref()
        .filter(|_| !is_task_call(step) && !subagents.contains(&step.session_id))
}

/// Claude Code's newer list is changed one task per call.
fn is_task_call(step: &ToolStep) -> bool {
    matches!(step.tool_name.as_str(), "TaskCreate" | "TaskUpdate")
}

fn tasks(input: &LedgerInput<'_>) -> Vec<TodoItem> {
    let mut list: Vec<TodoItem> = Vec::new();
    let mut numbered: BTreeMap<u32, TodoItem> = BTreeMap::new();
    let mut session = "";
    for step in input.steps {
        if step.outcome == StepOutcome::Failed || input.subagents.contains(&step.session_id) {
            continue;
        }
        if let Some(todos) = whole_list(step, input.subagents) {
            list.clone_from(todos);
            numbered.clear();
        } else if is_task_call(step) {
            // Numbers start again in another session.
            if session != step.session_id && step.tool_name == "TaskCreate" {
                numbered.clear();
            }
            session = &step.session_id;
            list.clear();
            for item in step.todos.iter().flatten() {
                let (number, text) = split_number(&item.text);
                let next = numbered.keys().next_back().map_or(1, |n| n + 1);
                let entry = numbered
                    .entry(number.unwrap_or(next))
                    .or_insert_with(|| item.clone());
                entry.status = item.status;
                if !text.is_empty() {
                    text.clone_into(&mut entry.text);
                }
            }
        }
    }
    list.extend(numbered.into_values().filter(|t| !t.text.starts_with('#')));
    list.retain(|task| task.status != TodoStatus::Dropped);
    list
}

/// `#3 Write the test` as its number and text.
fn split_number(text: &str) -> (Option<u32>, &str) {
    let Some(rest) = text.strip_prefix('#') else {
        return (None, text);
    };
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    (rest[..end].parse().ok(), rest[end..].trim())
}

/// Words an agent reports finished work with.
const REPORTS_DONE: &[&str] = &[
    "done",
    "added",
    "updated",
    "finished",
    "fixed",
    "completed",
    "merged",
    "wrote",
    "created",
    "removed",
    "deleted",
    "renamed",
    "implemented",
    "ran ",
    "pushed",
    "opened",
    "documented",
    "now ",
    "passes",
    "passed",
];

/// Words that say something was not done.
const REPORTS_TROUBLE: &[&str] = &[
    "cannot",
    "can't",
    "can not",
    "could not",
    "couldn't",
    "unable",
    "not able",
    "wasn't able",
    "failed to",
];

/// Applies what somebody put on record about requests. Gives false when it is about a request
/// that is not there (yet).
fn apply_mark(out: &mut Vec<Request>, mark: &Mark, messages: &[Message]) -> bool {
    let kind = match mark.kind {
        MarkKind::Request => RequestKind::Deferred,
        MarkKind::Constraint => RequestKind::Constraint,
        MarkKind::RequestStatus => {
            let state = mark.status.as_deref().and_then(RequestState::parse);
            let request = out.iter_mut().find(|r| r.id == mark.key);
            let (Some(state), Some(request)) = (state, request) else {
                return false;
            };
            request.state = state;
            return true;
        }
        _ => return true,
    };
    let message = messages.iter().find(|m| m.event_id == mark.key);
    // The person's mark stands for whatever a rule found in the same message.
    out.retain(|r| Some(r.message) != message.map(|m| m.number) || r.kind != kind);
    out.push(Request {
        id: short_id(&mark.key, mark.kind.as_str()),
        kind,
        state: RequestState::Open,
        text: mark.text.clone(),
        message: message.map_or(0, |m| m.number),
        topic: message.map_or(0, |m| m.topic),
        origin: mark.origin,
    });
    true
}

fn requests(messages: &[Message], marks: &[Mark], tasks: &[TodoItem]) -> Vec<Request> {
    let mut out: Vec<Request> = Vec::new();
    // Marks take their place among the messages, so that the last word counts.
    let mut marks: Vec<&Mark> = marks.iter().collect();
    marks.sort_by_key(|mark| std::cmp::Reverse(mark.at));
    // Requests somebody set the state of: guesses leave them alone.
    let set: HashSet<&str> = marks
        .iter()
        .filter(|mark| mark.kind == MarkKind::RequestStatus)
        .map(|mark| mark.key.as_str())
        .collect();
    let mut early: Vec<&Mark> = Vec::new();
    for (index, message) in messages.iter().enumerate() {
        while let Some(mark) = marks.pop_if(|mark| mark.at < message.at) {
            if !apply_mark(&mut out, mark, messages) {
                early.push(mark);
            }
        }
        if !message.from_user {
            let last_of_turn = messages.get(index + 1).is_none_or(|next| next.from_user);
            if last_of_turn {
                // What the agent reported at the end of its turn, line by line.
                let report: Vec<HashSet<String>> = message
                    .text
                    .lines()
                    .filter(|line| {
                        let lower = line.to_lowercase();
                        REPORTS_DONE.iter().any(|word| lower.contains(word))
                    })
                    .map(content_words)
                    .collect();
                let lower = message.text.to_lowercase().replace('\u{2019}', "'");
                let trouble = REPORTS_TROUBLE.iter().any(|word| lower.contains(word));
                for request in &mut out {
                    let wanted = content_words(&request.text);
                    let reported = report.iter().any(|line| share_of(&wanted, line) >= 0.6);
                    // Extra work asked for in a message is part of the turn it starts.
                    let its_turn = request.kind == RequestKind::Added
                        && !report.is_empty()
                        && !trouble
                        && !set.contains(request.id.as_str());
                    if request.state == RequestState::Open
                        && request.kind != RequestKind::Constraint
                        && (reported || its_turn)
                    {
                        request.state = RequestState::PossiblyDone;
                    }
                }
            }
            continue;
        }
        let open: Vec<(String, String)> = out
            .iter()
            .filter(|r| matches!(r.state, RequestState::Open | RequestState::PossiblyDone))
            .map(|r| (r.id.clone(), r.text.clone()))
            .collect();
        for (id, state) in detect_withdrawal(&message.text, &open) {
            if let Some(request) = out.iter_mut().find(|r| r.id == id) {
                request.state = state;
            }
        }
        for (kind, text) in detect_requests(&message.text) {
            // Said again: the latest wording counts, in its place.
            out.retain(|r| r.text != text || r.state == RequestState::Withdrawn);
            out.push(Request {
                id: short_id(&message.event_id, &text),
                kind,
                state: RequestState::Open,
                text,
                message: message.number,
                topic: message.topic,
                origin: Origin::Heuristic,
            });
        }
    }
    early.extend(marks.into_iter().rev());
    for mark in early {
        apply_mark(&mut out, mark, messages);
    }
    for request in &mut out {
        let wanted = content_words(&request.text);
        let task_done = tasks.iter().any(|task| {
            task.status == TodoStatus::Done && share_of(&content_words(&task.text), &wanted) >= 0.6
        });
        if request.state == RequestState::Open
            && request.kind != RequestKind::Constraint
            && !set.contains(request.id.as_str())
            && task_done
        {
            request.state = RequestState::PossiblyDone;
        }
    }
    out.sort_by_key(|request| request.message);
    out
}

fn decisions(messages: &[Message], marks: &[Mark]) -> Vec<Decision> {
    let mut out: Vec<Decision> = Vec::new();
    let marked: HashSet<&str> = marks
        .iter()
        .filter(|mark| mark.kind == MarkKind::Decision)
        .map(|mark| mark.key.as_str())
        .collect();
    for message in messages {
        // The person's mark stands for whatever a rule finds in the same message.
        if marked.contains(message.event_id.as_str()) {
            continue;
        }
        for line in message.text.lines() {
            let line = line.trim().trim_start_matches(['-', '*', '#', ' ']);
            let lower = line.to_ascii_lowercase();
            let settled = DECISION_MARKERS.iter().any(|marker| lower.contains(marker));
            if !settled || line.ends_with('?') || line.starts_with('[') {
                continue;
            }
            let text: String = line.chars().take(300).collect();
            let id = short_id(&message.event_id, &text);
            if !marked.contains(id.as_str())
                && !out.iter().any(|d| d.text.eq_ignore_ascii_case(&text))
            {
                out.push(Decision {
                    id,
                    text,
                    origin: Origin::Heuristic,
                    files: Vec::new(),
                    at: message.at,
                    topic: message.topic,
                });
            }
        }
    }
    for mark in marks.iter().filter(|mark| {
        mark.kind == MarkKind::Decision && mark.status.as_deref() != Some("superseded")
    }) {
        let topic = messages
            .iter()
            .rev()
            .find(|m| m.event_id == mark.key || m.at <= mark.at)
            .map_or(0, |m| m.topic);
        out.push(Decision {
            id: mark.key.clone(),
            text: mark.text.clone(),
            origin: mark.origin,
            files: mark.files.clone(),
            at: mark.at,
            topic,
        });
    }
    out.sort_by_key(|decision| decision.at);
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::TrustLevel;
    use crate::ledger::TestOutcome;

    pub(crate) fn at(minute: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(1_800_000_000 + minute * 60, 0).unwrap()
    }

    pub(crate) fn say(minute: i64, role: ChatRole, text: &str) -> ChatEvent {
        ChatEvent {
            event_id: format!("e{minute}"),
            session_id: "claude-code:a".into(),
            turn_index: minute,
            role,
            content: text.into(),
            tool_name: None,
            status: None,
            created_at: at(minute),
        }
    }

    pub(crate) fn user(minute: i64, text: &str) -> ChatEvent {
        say(minute, ChatRole::User, text)
    }

    pub(crate) fn agent(minute: i64, text: &str) -> ChatEvent {
        say(minute, ChatRole::Assistant, text)
    }

    pub(crate) fn step(minute: i64, class: StepClass) -> ToolStep {
        ToolStep {
            session_id: "claude-code:a".into(),
            call_id: format!("c{minute}"),
            turn_index: minute,
            started_at: at(minute),
            ended_at: Some(at(minute)),
            class,
            tool_name: "tool".into(),
            paths: Vec::new(),
            command: None,
            query: None,
            outcome: StepOutcome::Ok,
            exit_code: None,
            test: None,
            error_line: None,
            todos: None,
            handle: None,
        }
    }

    pub(crate) fn edit(minute: i64, path: &str) -> ToolStep {
        ToolStep {
            paths: vec![path.into()],
            ..step(minute, StepClass::Edit)
        }
    }

    pub(crate) fn run(minute: i64, command: &str, error: Option<&str>) -> ToolStep {
        ToolStep {
            command: Some(command.into()),
            outcome: if error.is_some() {
                StepOutcome::Failed
            } else {
                StepOutcome::Ok
            },
            error_line: error.map(str::to_owned),
            ..step(minute, StepClass::Shell)
        }
    }

    pub(crate) fn test(minute: i64, command: &str, failing: &[&str]) -> ToolStep {
        ToolStep {
            test: Some(TestOutcome {
                runner: "cargo test".into(),
                passed: Some(3),
                failed: u32::try_from(failing.len()).ok(),
                failing: failing.iter().map(|n| (*n).to_owned()).collect(),
                trust: TrustLevel::Estimated,
            }),
            ..run(
                minute,
                command,
                (!failing.is_empty()).then_some("a test failed"),
            )
        }
    }

    pub(crate) fn plan(minute: i64, items: &[(&str, TodoStatus)]) -> ToolStep {
        ToolStep {
            todos: Some(
                items
                    .iter()
                    .map(|(text, status)| TodoItem {
                        text: (*text).into(),
                        status: *status,
                    })
                    .collect(),
            ),
            ..step(minute, StepClass::Todo)
        }
    }

    pub(crate) fn mark(kind: MarkKind, key: &str, text: &str, status: Option<&str>) -> Mark {
        Mark {
            kind,
            key: key.into(),
            text: text.into(),
            status: status.map(str::to_owned),
            origin: Origin::UserPinned,
            files: Vec::new(),
            at: at(1),
        }
    }

    pub(crate) fn view(messages: &[ChatEvent], steps: &[ToolStep], marks: &[Mark]) -> LedgerView {
        build_view(&LedgerInput {
            messages,
            steps,
            marks,
            subagents: &HashSet::from(["claude-code:sub".to_owned()]),
            recorded_since: None,
        })
    }

    fn topics_of(view: &LedgerView) -> Vec<Vec<usize>> {
        view.topics.iter().map(|t| t.messages.clone()).collect()
    }

    #[test]
    fn a_file_shows_its_last_change_and_only_read_files_say_so() {
        let steps = [
            edit(2, "a.rs"),
            ToolStep {
                class: StepClass::Read,
                ..edit(3, "a.rs")
            },
            ToolStep {
                class: StepClass::Read,
                ..edit(4, "b.rs")
            },
            ToolStep {
                outcome: StepOutcome::Failed,
                ..edit(5, "refused.rs")
            },
        ];
        let view = view(&[user(1, "go")], &steps, &[]);
        let files: Vec<_> = view
            .files
            .iter()
            .map(|f| (f.path.as_str(), f.action))
            .collect();
        assert_eq!(
            files,
            [("b.rs", FileAction::Read), ("a.rs", FileAction::Edited)]
        );
    }

    #[test]
    fn a_failing_then_passing_test_names_the_files_changed_between() {
        let steps = [
            edit(2, "early.rs"),
            test(
                3,
                "cd x && cargo test -p shop 2>&1 | tail -5",
                &["adds_tax"],
            ),
            edit(4, "tax.rs"),
        ];
        let failing = view(&[user(1, "go")], &steps, &[]);
        assert_eq!(failing.tests.len(), 1);
        assert_eq!(failing.tests[0].state, TestState::Failing);
        assert_eq!(failing.tests[0].command, "cd x && cargo test -p shop");
        assert_eq!(failing.tests[0].failing, ["adds_tax"]);
        assert_eq!(failing.tests[0].changed_since, ["tax.rs"]);
        let mut steps = steps.to_vec();
        steps.push(test(5, "cargo test -p shop", &[]));
        let fixed = view(&[user(1, "go")], &steps, &[]);
        assert_eq!(fixed.tests[0].state, TestState::Passing);
        assert_eq!(fixed.tests[0].fixed_by, ["tax.rs"]);
        assert!(fixed.tests[0].changed_since.is_empty());
    }

    #[test]
    fn a_piped_test_without_counts_is_not_called_passing() {
        let mut step = test(2, "cargo test | tail -1", &[]);
        step.test.as_mut().unwrap().failed = None;
        let view = view(&[user(1, "go")], &[step], &[]);
        assert_eq!(view.tests[0].state, TestState::Unknown);
    }

    #[test]
    fn a_test_passes_only_when_the_log_says_so() {
        let state = |command: &str, failed: Option<u32>| {
            let mut step = test(2, command, &[]);
            step.test.as_mut().unwrap().failed = failed;
            view(&[user(1, "go")], &[step], &[]).tests[0].state
        };
        assert_eq!(state("cargo test", None), TestState::Passing);
        assert_eq!(state("cargo test -- 'a|b'", None), TestState::Passing);
        assert_eq!(state("cargo test 2>&1", None), TestState::Passing);
        for hides_the_result in [
            "cargo test|tail -20",
            "cargo test || true",
            "cargo test; echo end",
            "cargo test &",
        ] {
            assert_eq!(
                state(hides_the_result, None),
                TestState::Unknown,
                "{hides_the_result}"
            );
            assert_eq!(
                state(hides_the_result, Some(3)),
                TestState::Failing,
                "{hides_the_result}"
            );
            assert_eq!(state(hides_the_result, Some(0)), TestState::Passing);
        }
    }

    #[test]
    fn the_same_command_in_another_folder_is_another_command() {
        let steps = [
            run(2, "cd backend && npm run build", Some("error TS1")),
            run(3, "cd frontend && npm run build", None),
            test(4, "cd backend && npm test", &["a"]),
            test(5, "cd frontend && npm test", &[]),
            run(6, "cd api && make", Some("no rule")),
            run(7, "make | tail -3", None),
            run(8, "cd api && make all", Some("no rule")),
            run(9, "make all", None),
        ];
        let view = view(&[user(1, "go")], &steps, &[]);
        let resolved: Vec<_> = view
            .failures
            .iter()
            .map(|f| (f.command.as_str(), f.resolved))
            .collect();
        assert_eq!(
            resolved,
            [
                ("cd api && make all", true),
                ("cd api && make", false),
                ("cd backend && npm run build", false)
            ]
        );
        assert_eq!(view.tests.len(), 2);
        assert_eq!(view.tests[1].state, TestState::Failing);
    }

    /// Everything up to the `&&` was taken for the folder, so each run was a test of its own.
    #[test]
    fn a_rerun_is_recognised_behind_a_semicolon_and_settings() {
        let cut = |fill: &str| format!("cd /app; S={}; cargo te", fill.repeat(MAX_COMMAND - 21));
        let steps = [
            test(1, "cd /app; cargo test -p shop", &["a"]),
            test(
                2,
                "cd /app; S=/tmp/x; export A=1 B=$S; cargo test -p shop",
                &["b"],
            ),
            test(3, "cd /app && cargo test -p shop 2>&1 | tail -3", &[]),
            // Two that were cut when they were saved may not be the same.
            test(4, &cut("x"), &["c"]),
            test(5, &cut("y"), &[]),
        ];
        let view = view(&[user(0, "go")], &steps, &[]);
        let commands: Vec<_> = view.tests.iter().map(|t| t.command.as_str()).collect();
        assert_eq!(commands.len(), 3, "{commands:?}");
        assert_eq!(commands[2], "cd /app && cargo test -p shop");
        assert_eq!(view.tests[2].failed, Some(0));
    }

    #[test]
    fn a_request_marked_before_it_is_taken_back_stays_taken_back() {
        let messages = [
            user(0, "At the end, update the README."),
            user(2, "Skip the README."),
        ];
        let text = "At the end, update the README.";
        let mut marks = [mark(MarkKind::Request, "e0", text, None)];
        let states = |marks: &[Mark]| -> Vec<RequestState> {
            let view = view(&messages, &[], marks);
            view.requests.iter().map(|r| r.state).collect()
        };
        assert_eq!(states(&marks), [RequestState::Withdrawn]);
        // Marked after that, the person wants it again.
        marks[0].at = at(3);
        assert_eq!(states(&marks), [RequestState::Open]);
        // The same goes for a request that was opened again.
        let id = view(&messages, &[], &[]).requests[0].id.clone();
        let mut again = [mark(MarkKind::RequestStatus, &id, "", Some("open"))];
        assert_eq!(states(&again), [RequestState::Withdrawn]);
        again[0].at = at(3);
        assert_eq!(states(&again), [RequestState::Open]);
    }

    #[test]
    fn added_work_the_agent_could_not_do_stays_open() {
        for (reply, state) in [
            ("I cannot access the repository.", RequestState::Open),
            ("Which header do you mean?", RequestState::Open),
            (
                "I added logging but could not reach it.",
                RequestState::Open,
            ),
            ("Done.", RequestState::PossiblyDone),
        ] {
            let messages = [user(1, "Also fix the header."), agent(2, reply)];
            let view = view(&messages, &[], &[]);
            assert_eq!(view.requests[0].state, state, "{reply}");
        }
    }

    #[test]
    fn messages_of_the_same_moment_keep_their_own_topics() {
        let mut second = user(1, "New task: also fix the header");
        second.event_id = "second".into();
        let messages = [user(1, "Also fix the footer"), second];
        let view = view(&messages, &[], &[]);
        let topics: Vec<_> = view.requests.iter().map(|r| r.topic).collect();
        assert_eq!(topics, [0, 1]);
    }

    #[test]
    fn a_failed_command_is_resolved_when_it_works_later() {
        let steps = [
            run(2, "npm run build", Some("error TS2304")),
            run(3, "grep x y", Some("grep: y: No such file")),
            run(4, "make", Some("fatal: no rule")),
            edit(5, "a.ts"),
            run(6, "npm run build", None),
        ];
        let view = view(&[user(1, "go")], &steps, &[]);
        let failures: Vec<_> = view
            .failures
            .iter()
            .map(|f| (f.command.as_str(), f.resolved, f.fixed_by.len()))
            .collect();
        assert_eq!(failures, [("make", false, 0), ("npm run build", true, 1)]);
    }

    #[test]
    fn tasks_are_the_chats_own_latest_list() {
        use TodoStatus::{Done, InProgress, Open};
        let mut steps = vec![
            plan(2, &[("old", Open)]),
            plan(3, &[("write", Done), ("test", InProgress)]),
            ToolStep {
                session_id: "claude-code:sub".into(),
                ..plan(4, &[("subagent's", Open)])
            },
        ];
        let texts = |steps: &[ToolStep]| -> Vec<(String, TodoStatus)> {
            let view = view(&[user(1, "go")], steps, &[]);
            view.tasks.into_iter().map(|t| (t.text, t.status)).collect()
        };
        assert_eq!(
            texts(&steps),
            [("write".into(), Done), ("test".into(), InProgress)]
        );
        // One call per task, as newer Claude Code versions do it.
        let call = |minute, tool: &str, text: &str, status| ToolStep {
            tool_name: tool.into(),
            ..plan(minute, &[(text, status)])
        };
        steps.extend([
            call(5, "TaskCreate", "#1 Parse the log", Open),
            call(6, "TaskCreate", "#2 Store it", Open),
            call(7, "TaskUpdate", "#1", Done),
            call(8, "TaskUpdate", "#9", Done),
            call(9, "TaskCreate", "#3 Not needed", Open),
            call(10, "TaskUpdate", "#3", TodoStatus::Dropped),
        ]);
        assert_eq!(
            texts(&steps),
            [("Parse the log".into(), Done), ("Store it".into(), Open)]
        );
        // Without a list, a plan the agent wrote in the chat.
        let said = [
            user(1, "go"),
            agent(2, "Plan:\n- [x] Add the lock\n- [ ] Test it"),
        ];
        let view = view(&said, &[], &[]);
        assert_eq!(view.tasks[1].text, "Test it");
        assert_eq!(view.tasks[0].status, Done);
    }

    #[test]
    fn a_cue_starts_a_topic_and_a_follow_up_does_not() {
        let messages = [
            user(1, "Fix the login redirect"),
            user(2, "use the cookie expiry"),
            user(3, "New task: export invoices as CSV"),
            user(4, "with a header row"),
        ];
        let view = view(&messages, &[], &[]);
        assert_eq!(topics_of(&view), [vec![1, 2], vec![3, 4]]);
        assert_eq!(view.current_topic, 1);
        assert_eq!(view.topics[0].label, "Fix the login redirect");
    }

    #[test]
    fn other_files_and_other_words_start_a_topic_and_a_return_is_seen() {
        let messages = [
            user(1, "Fix the login redirect loop in the session cookie"),
            user(10, "The invoice export needs a header row and totals"),
            user(20, "Handle an expired cookie too"),
            user(30, "back to the invoice export, sort rows by date"),
        ];
        let steps = [
            edit(2, "auth/login.rs"),
            edit(3, "auth/cookie.rs"),
            edit(11, "billing/export.rs"),
            edit(12, "billing/rows.rs"),
            edit(21, "auth/login.rs"),
            edit(22, "auth/cookie.rs"),
        ];
        let view = view(&messages, &steps, &[]);
        assert_eq!(topics_of(&view), [vec![1, 3], vec![2, 4]]);
        assert_eq!(view.current_topic, 1);
        assert_eq!(
            view.topics[1].files,
            ["billing/export.rs", "billing/rows.rs"]
        );
    }

    #[test]
    fn the_persons_topic_marks_win() {
        let messages = [user(1, "one"), user(2, "two"), user(3, "new task: three")];
        let marks = [
            mark(MarkKind::TopicStart, "e2", "", None),
            mark(MarkKind::TopicJoin, "e3", "", None),
            mark(MarkKind::TopicName, "e2", "Second", None),
        ];
        let view = view(&messages, &[], &marks);
        assert_eq!(topics_of(&view), [vec![1], vec![2, 3]]);
        assert_eq!(view.topics[1].label, "Second");
    }

    #[test]
    fn requests_live_until_reported_taken_back_or_closed() {
        let messages = [
            user(1, "Fix the parser. At the end, also update the README."),
            agent(2, "Fixed the parser."),
            user(3, "also add a benchmark"),
            agent(4, "Done, it runs with the others."),
            user(
                5,
                "never edit the generated files. once done, publish the crate",
            ),
            user(6, "skip the benchmark"),
        ];
        let state = |messages: &[ChatEvent], marks: &[Mark], text: &str| {
            let view = view(messages, &[], marks);
            let found = view.requests.iter().find(|r| r.text.contains(text));
            found.map(|r| (r.id.clone(), r.kind, r.state)).unwrap()
        };
        let (id, _, readme) = state(&messages, &[], "README");
        assert_eq!(readme, RequestState::Open);
        assert_eq!(
            state(&messages, &[], "benchmark").2,
            RequestState::Withdrawn
        );
        assert_eq!(
            state(&messages[..4], &[], "benchmark").2,
            RequestState::PossiblyDone
        );
        assert_eq!(
            state(&messages, &[], "generated").1,
            RequestKind::Constraint
        );
        assert_eq!(state(&messages, &[], "publish").2, RequestState::Open);
        // The agent says it did it; the person closes it.
        let mut later = messages.to_vec();
        later.push(agent(7, "Updated the README."));
        assert_eq!(state(&later, &[], "README").2, RequestState::PossiblyDone);
        let closed = [mark(MarkKind::RequestStatus, &id, "", Some("done"))];
        assert_eq!(state(&messages, &closed, "README").2, RequestState::Done);
    }

    #[test]
    fn a_marked_message_is_a_request() {
        let messages = [user(1, "the footer looks odd btw")];
        let marks = [mark(
            MarkKind::Request,
            "e1",
            "the footer looks odd btw",
            None,
        )];
        let view = view(&messages, &[], &marks);
        assert_eq!(view.requests.len(), 1);
        assert_eq!(view.requests[0].origin, Origin::UserPinned);
        assert_eq!(view.requests[0].message, 1);
    }

    #[test]
    fn decisions_come_from_marks_and_from_text() {
        let messages = [
            user(1, "Which lock?"),
            agent(
                2,
                "We'll use advisory locks instead of Redis.\nShould we use Redis instead of it?",
            ),
        ];
        let mut old = mark(MarkKind::Decision, "d1", "Use Redis", Some("superseded"));
        old.origin = Origin::AgentDeclared;
        let marks = [old, mark(MarkKind::Decision, "d2", "Use Postgres", None)];
        let view = view(&messages, &[], &marks);
        let texts: Vec<_> = view
            .decisions
            .iter()
            .map(|d| (d.text.as_str(), d.origin))
            .collect();
        assert_eq!(
            texts,
            [
                ("Use Postgres", Origin::UserPinned),
                (
                    "We'll use advisory locks instead of Redis.",
                    Origin::Heuristic
                ),
            ]
        );
    }

    #[test]
    fn a_decision_found_by_a_rule_can_be_taken_off_or_marked_over() {
        let text = "We decided to store cents.\nWe decided to drop Redis.";
        let messages = [user(1, "go"), agent(2, text)];
        let found = view(&messages, &[], &[]).decisions;
        assert_eq!(found.len(), 2);
        assert_ne!(found[0].id, found[1].id);
        let off = Mark {
            kind: MarkKind::Decision,
            key: found[0].id.clone(),
            text: String::new(),
            status: Some("superseded".into()),
            origin: Origin::UserPinned,
            files: Vec::new(),
            at: messages[1].created_at,
        };
        let left = view(&messages, &[], std::slice::from_ref(&off)).decisions;
        assert_eq!(left, found[1..]);
        let over = Mark {
            key: messages[1].event_id.clone(),
            text: "Cents, no Redis".into(),
            status: None,
            ..off
        };
        let marked = view(&messages, &[], &[over]).decisions;
        assert_eq!(marked.len(), 1);
        assert_eq!(marked[0].text, "Cents, no Redis");
    }

    #[test]
    fn a_message_is_the_persons_own_words() {
        let tag = redact::SIDE_CHAT_TAG;
        let messages = [
            user(
                1,
                "look at <pasted_content id=\"a1\">the log</pasted_content> please",
            ),
            user(
                2,
                &format!("<{tag} main=\"x\">\nseed\n</{tag}>\n\nWhy is it slow?"),
            ),
        ];
        let view = view(&messages, &[], &[]);
        assert_eq!(view.messages[0].text, "look at the log please");
        assert_eq!(view.messages[1].text, "Why is it slow?");
    }

    #[test]
    fn a_chat_older_than_its_record_says_so() {
        let messages = [user(1, "go"), user(9, "on")];
        let since = |minute| {
            build_view(&LedgerInput {
                messages: &messages,
                steps: &[],
                marks: &[],
                subagents: &HashSet::new(),
                recorded_since: Some(at(minute)),
            })
            .recorded_since
        };
        assert_eq!(since(5), Some(at(5)));
        assert_eq!(since(0), None);
        assert_eq!(view(&[], &[], &[]), LedgerView::default());
    }
}

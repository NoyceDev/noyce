//! GitHub and Linear task views with least-privilege reads, sanitization, stale cache, and
//! idempotent task-to-worktree preview/creation (IDE Step 12).

use noyce_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, LazyLock};
use tokio::sync::Mutex;

static IN_FLIGHT_WORKTREES: LazyLock<Mutex<HashSet<String>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));

/// Supported external task providers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum TaskProvider {
    Github,
    Linear,
}

impl TaskProvider {
    fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "github" => Some(Self::Github),
            "linear" => Some(Self::Linear),
            _ => None,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Github => "github",
            Self::Linear => "linear",
        }
    }
}

/// Normalized, sanitized task item returned to the UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct TaskItem {
    pub id: String,
    pub key: String,
    pub provider: TaskProvider,
    pub title: String,
    pub summary: String,
    pub state: String,
    pub url: Option<String>,
    pub labels: Vec<String>,
    pub assignee: Option<String>,
    pub updated_at: String,
}

/// The most of a description that is shown and given to an agent.
const DESCRIPTION_CHARS: usize = 10_000;
/// Stands at the end of a longer one.
const CUT_SHORT: &str =
    "[This is only the first part of the description. The task's own page has all of it.]";

/// Strips ANSI escapes and control characters from untrusted text. A `<` is text like any other:
/// the console escapes HTML itself.
#[must_use]
pub(crate) fn sanitize_task_text(raw: &str, max_len: usize) -> String {
    let mut out = String::with_capacity(raw.len().min(max_len));
    let mut left = max_len;
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for esc in chars.by_ref() {
                    if esc.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        if c.is_control() && c != '\n' && c != '\t' {
            continue;
        }
        if left == 0 {
            break;
        }
        left -= 1;
        out.push(c);
    }
    out.trim().to_owned()
}

/// A description as it is shown and given to an agent: its Markdown without the HTML that GitHub
/// does not show as text either, and with a word at the end when it is cut.
fn task_description(raw: &str) -> String {
    let text = without_html(&sanitize_task_text(raw, usize::MAX));
    let text = text.trim();
    let Some((end, _)) = text.char_indices().nth(DESCRIPTION_CHARS) else {
        return text.to_owned();
    };
    let shown = &text[..end];
    // Whole lines, unless the last one is very long.
    let shown = match shown.rfind('\n') {
        Some(line) if end - line < DESCRIPTION_CHARS / 5 => &shown[..line],
        _ => shown,
    };
    let mut fence = None;
    for line in shown.lines() {
        fence = fence_after(fence, line);
    }
    let close = fence.map_or_else(String::new, |(mark, count)| {
        format!("\n{}", String::from(mark).repeat(count))
    });
    format!("{}{close}\n\n{CUT_SHORT}", shown.trim_end())
}

/// The code block that is open after `line`: its mark and how many of them.
fn fence_after(open: Option<(char, usize)>, line: &str) -> Option<(char, usize)> {
    let line = line.trim();
    let Some(mark) = line.chars().next().filter(|it| matches!(it, '`' | '~')) else {
        return open;
    };
    let count = line.chars().take_while(|it| *it == mark).count();
    match open {
        Some((by, least)) => {
            (by != mark || count < least || count < line.len()).then_some((by, least))
        }
        None => (count >= 3 && !line[count..].contains('`')).then_some((mark, count)),
    }
}

/// `text` without HTML tags and comments. What stands in code stays, and so does every `<` that
/// begins no tag GitHub knows: a type, a comparison, a link.
fn without_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let (mut fence, mut comment) = (None, false);
    for line in text.split_inclusive('\n') {
        let was = fence;
        if !comment {
            fence = fence_after(fence, line);
        }
        if was.is_some() || fence.is_some() {
            out.push_str(line);
            continue;
        }
        let mut rest = line;
        loop {
            if comment {
                let Some(end) = rest.find("-->") else {
                    rest = "";
                    break;
                };
                (comment, rest) = (false, &rest[end + 3..]);
            }
            let Some(at) = rest.find(['`', '<']) else {
                break;
            };
            out.push_str(&rest[..at]);
            rest = &rest[at..];
            if rest.starts_with('`') {
                let count = rest.len() - rest.trim_start_matches('`').len();
                let len = code_len(rest, count).unwrap_or(count);
                out.push_str(&rest[..len]);
                rest = &rest[len..];
            } else if let Some(after) = rest.strip_prefix("<!--") {
                (comment, rest) = (true, after);
            } else if let Some((len, name)) = tag(rest) {
                if name == "br" {
                    out.push('\n');
                }
                rest = &rest[len..];
            } else {
                out.push('<');
                rest = &rest[1..];
            }
        }
        out.push_str(rest);
    }
    out
}

/// How long the code is that `count` backticks open: it ends at just as many.
fn code_len(text: &str, count: usize) -> Option<usize> {
    let mut at = count;
    loop {
        at += text[at..].find('`')?;
        let run = text[at..].len() - text[at..].trim_start_matches('`').len();
        at += run;
        if run == count {
            return Some(at);
        }
    }
}

/// The HTML tag `text` begins with: its length and its name.
fn tag(text: &str) -> Option<(usize, String)> {
    const NAMES: &[&str] = &[
        "a",
        "b",
        "blockquote",
        "br",
        "center",
        "code",
        "dd",
        "del",
        "details",
        "div",
        "dl",
        "dt",
        "em",
        "font",
        "h1",
        "h2",
        "h3",
        "h4",
        "h5",
        "h6",
        "hr",
        "i",
        "img",
        "ins",
        "kbd",
        "li",
        "ol",
        "p",
        "picture",
        "pre",
        "q",
        "s",
        "samp",
        "small",
        "source",
        "span",
        "strike",
        "strong",
        "sub",
        "summary",
        "sup",
        "table",
        "tbody",
        "td",
        "tfoot",
        "th",
        "thead",
        "tr",
        "u",
        "ul",
        "var",
        "video",
    ];
    let end = text.find('>')?;
    let inside = text[1..end].trim_end_matches('/');
    let inside = inside.strip_prefix('/').unwrap_or(inside);
    let (name, attributes) = inside
        .split_once(char::is_whitespace)
        .unwrap_or((inside, ""));
    let name = name.to_ascii_lowercase();
    let attributes = attributes.trim();
    // `a <b && c> d` is no tag: attributes have a name and mostly a value.
    let named = attributes.starts_with(|it: char| it.is_ascii_alphabetic());
    let tag = attributes.is_empty()
        || attributes == "open"
        || (named && attributes.contains('=') && !attributes.contains('<'));
    (tag && NAMES.contains(&name.as_str())).then_some((end + 1, name))
}

/// Validates that a task URL is HTTPS and belongs to the expected provider host.
#[must_use]
pub(crate) fn validate_task_url(raw: &str, provider: TaskProvider) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.bytes().any(|b| b <= 0x20) {
        return None;
    }
    let rest = trimmed.strip_prefix("https://")?;
    let host = rest.split('/').next()?.to_ascii_lowercase();
    let valid_host = match provider {
        TaskProvider::Github => host == "github.com",
        TaskProvider::Linear => host == "linear.app",
    };
    valid_host.then(|| trimmed.to_owned())
}

/// Builds a deterministic, git-safe branch name for a task.
#[must_use]
pub(crate) fn task_branch_name(provider: TaskProvider, key: &str, title: &str) -> String {
    let key_slug: String = key
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .take(24)
        .collect();
    let title_slug: String = title
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|s| !s.is_empty())
        .take(5)
        .collect::<Vec<_>>()
        .join("-");
    let suffix = if title_slug.is_empty() {
        "task".to_owned()
    } else {
        title_slug
    };
    let key_part = if key_slug.is_empty() {
        "item".to_owned()
    } else {
        key_slug.to_ascii_lowercase()
    };
    format!("task/{}-{key_part}-{suffix}", provider.as_str())
}

pub(crate) fn is_auth_revoked(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("not logged")
        || lower.contains("auth login")
        || lower.contains("http 401")
        || lower.contains("401 unauthorized")
        || lower.contains("bad credentials")
        || lower.contains("authentication required")
        || lower.contains("token expired")
        || lower.contains("revoked")
}

fn cache_key(provider: TaskProvider, scope: &str) -> String {
    format!("tasks_cache:{}:{scope}", provider.as_str())
}

fn profile_cache_key(profile_id: &str, provider: TaskProvider, scope: &str) -> String {
    format!("tasks_cache:{profile_id}:{}:{scope}", provider.as_str())
}

#[cfg_attr(not(test), allow(dead_code))]
fn save_tasks_cache(db: &Database, provider: TaskProvider, scope: &str, items: &[TaskItem]) {
    let payload = json!({
        "cached_at": chrono::Utc::now().to_rfc3339(),
        "items": items,
    });
    let _ = db.conn_execute_pref(&cache_key(provider, scope), &payload.to_string());
}

fn save_tasks_cache_for_profile(
    db: &Database,
    profile_id: &str,
    provider: TaskProvider,
    scope: &str,
    items: &[TaskItem],
) {
    let payload = json!({
        "cached_at": chrono::Utc::now().to_rfc3339(),
        "items": items,
    });
    let _ = db.conn_execute_pref(
        &profile_cache_key(profile_id, provider, scope),
        &payload.to_string(),
    );
}

#[cfg_attr(not(test), allow(dead_code))]
fn load_tasks_cache(
    db: &Database,
    provider: TaskProvider,
    scope: &str,
) -> Option<(String, Vec<TaskItem>)> {
    let raw = db.conn_query_pref(&cache_key(provider, scope)).ok()??;
    let v: Value = serde_json::from_str(&raw).ok()?;
    let cached_at = v.get("cached_at")?.as_str()?.to_owned();
    let items: Vec<TaskItem> = serde_json::from_value(v.get("items")?.clone()).ok()?;
    Some((cached_at, items))
}

fn load_tasks_cache_for_profile(
    db: &Database,
    profile_id: &str,
    provider: TaskProvider,
    scope: &str,
) -> Option<(String, Vec<TaskItem>)> {
    let raw = db
        .conn_query_pref(&profile_cache_key(profile_id, provider, scope))
        .ok()??;
    let v: Value = serde_json::from_str(&raw).ok()?;
    let cached_at = v.get("cached_at")?.as_str()?.to_owned();
    let items: Vec<TaskItem> = serde_json::from_value(v.get("items")?.clone()).ok()?;
    Some((cached_at, items))
}

#[cfg_attr(not(test), allow(dead_code))]
fn clear_tasks_cache(db: &Database, provider: TaskProvider, scope: &str) {
    let _ = db.conn_delete_pref(&cache_key(provider, scope));
}

fn clear_tasks_cache_for_profile(
    db: &Database,
    profile_id: &str,
    provider: TaskProvider,
    scope: &str,
) {
    let _ = db.conn_delete_pref(&profile_cache_key(profile_id, provider, scope));
}

/// Resolves the Linear API key for `profile_id` fail-closed.
///
/// Only `"default"` may fall back to `env_key` (`LINEAR_API_KEY`) when no profile secret is stored.
pub(crate) fn resolve_linear_api_key_with(
    store: &dyn crate::profiles::ProfileSecretStore,
    profile_id: &str,
    env_key: Option<&str>,
) -> Option<String> {
    let stored = crate::profiles::load_profile_secret_with(store, profile_id, "linear_api_key")
        .ok()
        .flatten()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    if stored.is_some() {
        return stored;
    }
    if profile_id == noyce_core::profiles::DEFAULT_PROFILE_ID {
        return env_key
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
    }
    None
}

pub(crate) fn parse_github_issues_json(raw: &str) -> Result<Vec<TaskItem>, String> {
    let rows: Vec<Value> =
        serde_json::from_str(raw).map_err(|e| format!("Invalid GitHub issue JSON: {e}"))?;
    let mut items = Vec::with_capacity(rows.len());
    for row in rows {
        let number = row.get("number").and_then(Value::as_u64).unwrap_or(0);
        if number == 0 {
            continue;
        }
        let title = sanitize_task_text(row.get("title").and_then(Value::as_str).unwrap_or(""), 200);
        let summary = task_description(row.get("body").and_then(Value::as_str).unwrap_or(""));
        let state = row
            .get("state")
            .and_then(Value::as_str)
            .unwrap_or("OPEN")
            .to_ascii_lowercase();
        let url = row
            .get("url")
            .and_then(Value::as_str)
            .and_then(|u| validate_task_url(u, TaskProvider::Github));
        let labels = row
            .get("labels")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|l| l.get("name").and_then(Value::as_str))
                    .map(|s| sanitize_task_text(s, 40))
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        let assignee = row
            .get("assignees")
            .and_then(Value::as_array)
            .and_then(|arr| arr.first())
            .and_then(|a| a.get("login").and_then(Value::as_str))
            .map(|s| sanitize_task_text(s, 64));
        let updated_at = row
            .get("updatedAt")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        items.push(TaskItem {
            id: number.to_string(),
            key: format!("#{number}"),
            provider: TaskProvider::Github,
            title,
            summary,
            state,
            url,
            labels,
            assignee,
            updated_at,
        });
    }
    Ok(items)
}

pub(crate) fn parse_linear_issues_json(
    raw: &str,
) -> Result<(Vec<TaskItem>, Option<String>), String> {
    let root: Value =
        serde_json::from_str(raw).map_err(|e| format!("Invalid Linear response JSON: {e}"))?;
    if let Some(errors) = root.get("errors").and_then(Value::as_array)
        && let Some(first) = errors.first()
    {
        let msg = first
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("Linear API error");
        return Err(msg.to_owned());
    }
    let issues = root
        .pointer("/data/issues")
        .ok_or_else(|| "Missing data.issues in Linear response".to_owned())?;
    let nodes = issues
        .get("nodes")
        .and_then(Value::as_array)
        .ok_or_else(|| "Missing nodes in Linear issues".to_owned())?;
    let next_cursor = issues
        .pointer("/pageInfo/hasNextPage")
        .and_then(Value::as_bool)
        .filter(|has| *has)
        .and_then(|_| {
            issues
                .pointer("/pageInfo/endCursor")
                .and_then(Value::as_str)
        })
        .map(ToOwned::to_owned);

    let mut items = Vec::with_capacity(nodes.len());
    for node in nodes {
        let Some(id) = node.get("id").and_then(Value::as_str) else {
            continue;
        };
        let key = sanitize_task_text(
            node.get("identifier").and_then(Value::as_str).unwrap_or(id),
            32,
        );
        let title =
            sanitize_task_text(node.get("title").and_then(Value::as_str).unwrap_or(""), 200);
        let summary = task_description(
            node.get("description")
                .and_then(Value::as_str)
                .unwrap_or(""),
        );
        let state = sanitize_task_text(
            node.pointer("/state/name")
                .and_then(Value::as_str)
                .unwrap_or("open"),
            40,
        )
        .to_ascii_lowercase();
        let url = node
            .get("url")
            .and_then(Value::as_str)
            .and_then(|u| validate_task_url(u, TaskProvider::Linear));
        let assignee = node
            .pointer("/assignee/name")
            .and_then(Value::as_str)
            .map(|s| sanitize_task_text(s, 64));
        // The project first: it says what an issue belongs to, like a label does.
        let labels = node
            .get("project")
            .into_iter()
            .chain(
                node.pointer("/labels/nodes")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten(),
            )
            .filter_map(|it| it.get("name").and_then(Value::as_str))
            .map(|name| sanitize_task_text(name, 64))
            .collect();
        let updated_at = node
            .get("updatedAt")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        items.push(TaskItem {
            id: id.to_owned(),
            key,
            provider: TaskProvider::Linear,
            title,
            summary,
            state,
            url,
            labels,
            assignee,
            updated_at,
        });
    }
    Ok((items, next_cursor))
}

async fn fetch_github_tasks(
    workspace: &Path,
    gh: &str,
    state: &str,
    query: &str,
    mine: bool,
    limit: usize,
) -> Result<Vec<TaskItem>, (bool, String)> {
    let mut args = vec![
        "issue".to_owned(),
        "list".to_owned(),
        "--json".to_owned(),
        "number,title,body,url,state,labels,assignees,updatedAt".to_owned(),
        "--limit".to_owned(),
        limit.to_string(),
        "--state".to_owned(),
        match state {
            "closed" => "closed",
            "all" => "all",
            _ => "open",
        }
        .to_owned(),
    ];
    if mine {
        args.push("--assignee".to_owned());
        args.push("@me".to_owned());
    }
    if !query.trim().is_empty() {
        args.push("--search".to_owned());
        args.push(query.trim().to_owned());
    }
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let out = crate::worktree_session::run(gh, workspace, &arg_refs)
        .await
        .map_err(|e| (false, e.to_string()))?;
    if !out.ok {
        let msg = if out.stderr.is_empty() {
            out.stdout
        } else {
            out.stderr
        };
        let environment = noyce_core::wsl::distro_of(&workspace.to_string_lossy())
            .map(|distro| format!(" inside WSL {distro}"))
            .unwrap_or_default();
        if msg.contains("not a git repository") {
            return Err((
                false,
                "This project folder is not a git repository, so it has no GitHub issues. Pick a project that was cloned from GitHub.".to_owned(),
            ));
        }
        if msg.contains("no git remotes") || msg.contains("none of the git remotes") {
            return Err((
                false,
                "This project has no GitHub remote, so it has no GitHub issues. Pick a project that was cloned from GitHub.".to_owned(),
            ));
        }
        if msg.contains("dubious ownership") {
            return Err((
                false,
                format!(
                    "Git does not trust this project's ownership{environment}. Check the folder owner in that environment, then retry."
                ),
            ));
        }
        if !environment.is_empty() && (msg.contains("No such file") || msg.contains("not found")) {
            return Err((
                false,
                format!(
                    "GitHub CLI is unavailable{environment}. Install gh and sign in there, then retry."
                ),
            ));
        }
        if is_auth_revoked(&msg) {
            return Err((
                true,
                format!(
                    "GitHub access is unavailable{environment}. Run gh auth login there, then retry."
                ),
            ));
        }
        return Err((
            false,
            format!(
                "Could not load GitHub issues{environment}: {}",
                msg.trim().chars().take(160).collect::<String>()
            ),
        ));
    }
    parse_github_issues_json(&out.stdout).map_err(|e| (false, e))
}

/// Linear issue filter for the Tasks filters: assigned to me, open or closed, and a title or
/// identifier (ENG-42) search.
pub(crate) fn linear_filter(state: &str, query: &str, mine: bool) -> Value {
    let mut and = Vec::new();
    if mine {
        and.push(json!({ "assignee": { "isMe": { "eq": true } } }));
    }
    match state {
        "closed" => and.push(json!({ "state": { "type": { "in": ["completed", "canceled"] } } })),
        "all" => {}
        "open" => and.push(json!({ "state": { "type": { "nin": ["completed", "canceled"] } } })),
        name => and.push(json!({ "state": { "name": { "eqIgnoreCase": name } } })),
    }
    let q = query.trim();
    if !q.is_empty() {
        let mut or = vec![
            json!({ "title": { "containsIgnoreCase": q } }),
            json!({ "project": { "name": { "containsIgnoreCase": q } } }),
            json!({ "labels": { "name": { "containsIgnoreCase": q } } }),
            json!({ "team": { "name": { "containsIgnoreCase": q } } }),
        ];
        if let Some((team, num)) = q.split_once('-')
            && let Ok(n) = num.trim().parse::<u32>()
        {
            or.push(json!({ "and": [
                { "number": { "eq": n } },
                { "team": { "key": { "eqIgnoreCase": team.trim() } } }
            ] }));
        }
        and.push(json!({ "or": or }));
    }
    json!({ "and": and })
}

async fn fetch_linear_tasks(
    api_key: &str,
    cursor: Option<&str>,
    limit: usize,
    filter: Value,
) -> Result<(Vec<TaskItem>, Option<String>), (bool, String)> {
    let query = r#"
      query($first: Int!, $after: String, $filter: IssueFilter) {
        issues(first: $first, after: $after, orderBy: updatedAt, filter: $filter) {
          pageInfo { hasNextPage endCursor }
          nodes { id identifier title description url updatedAt state { name } assignee { name } project { name } labels(first: 10) { nodes { name } } }
        }
      }
    "#;
    let body = json!({
        "query": query,
        "variables": { "first": limit, "after": cursor, "filter": filter },
    });
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(|e| (false, e.to_string()))?;
    let resp = client
        .post("https://api.linear.app/graphql")
        .header("Authorization", api_key)
        .json(&body)
        .send()
        .await
        .map_err(|e| (false, format!("Linear unreachable: {e}")))?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if status.as_u16() == 401 || status.as_u16() == 403 || is_auth_revoked(&text) {
        return Err((
            true,
            "Linear access was revoked or unauthorized. Update your key in Settings → Linear."
                .to_owned(),
        ));
    }
    if !status.is_success() {
        return Err((false, format!("Linear returned HTTP {status}")));
    }
    parse_linear_issues_json(&text).map_err(|e| (false, e))
}

fn paginate(items: &[TaskItem], page: usize, page_size: usize) -> (Vec<TaskItem>, bool) {
    let start = page.saturating_mul(page_size);
    if start >= items.len() {
        return (Vec::new(), false);
    }
    let end = (start + page_size).min(items.len());
    (items[start..end].to_vec(), end < items.len())
}

/// Handles `tasks`, `task_preview`, and `task_start_worktree` remote commands.
pub(crate) async fn remote_command(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    match request.get("type").and_then(Value::as_str) {
        Some("tasks") => {
            let provider = request
                .get("provider")
                .and_then(Value::as_str)
                .and_then(TaskProvider::parse)
                .unwrap_or(TaskProvider::Github);
            let state = request
                .get("state")
                .and_then(Value::as_str)
                .unwrap_or("open");
            let query = request
                .get("query")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let mine = request
                .get("mine")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let page = request.get("page").and_then(Value::as_u64).unwrap_or(0) as usize;
            let page_size = request
                .get("page_size")
                .and_then(Value::as_u64)
                .unwrap_or(15)
                .clamp(1, 50) as usize;
            let fetch_limit = (page + 1).saturating_mul(page_size).min(100);
            let scope = request
                .get("session_id")
                .and_then(Value::as_str)
                .unwrap_or("default");
            let requested_profile = request.get("profile_id").and_then(Value::as_str);
            let ws = match requested_profile {
                Some(_) => None,
                None => crate::workspace_files::session_workspace(db, scope)
                    .await
                    .ok(),
            };
            let (profile_id, profile_name) = {
                let guard = db.lock().await;
                if let Some(req_pid) = requested_profile {
                    match crate::profiles::effective_profile_id(&guard, Some(req_pid)) {
                        Ok(pid) => {
                            let name = crate::profiles::profile_display_name(&guard, &pid);
                            (pid, name)
                        }
                        Err(msg) => return json!({"type": "error", "message": msg}),
                    }
                } else {
                    crate::profiles::session_or_workspace_profile(
                        &guard,
                        (scope != "default").then_some(scope),
                        ws.as_deref(),
                    )
                }
            };

            match provider {
                TaskProvider::Github => {
                    // The Tasks page names the project folder; the Overview passes its chat.
                    let repo = request
                        .get("repo_path")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|p| !p.is_empty())
                        .map(std::path::PathBuf::from);
                    let workspace = match repo {
                        Some(path) => Ok(path),
                        None => crate::workspace_files::session_workspace(db, scope).await,
                    };
                    let Ok(workspace) = workspace else {
                        return json!({"type":"tasks","provider":"github","tasks":[],"stale":false,"has_more":false,"unavailable":"Open a git workspace to load GitHub issues."});
                    };
                    match fetch_github_tasks(&workspace, "gh", state, query, mine, fetch_limit)
                        .await
                    {
                        Ok(all) => {
                            {
                                let guard = db.lock().await;
                                save_tasks_cache_for_profile(
                                    &guard,
                                    &profile_id,
                                    provider,
                                    scope,
                                    &all,
                                );
                            }
                            let (slice, has_more) = paginate(&all, page, page_size);
                            json!({"type":"tasks","provider":"github","tasks":slice,"stale":false,"has_more":has_more,"page":page})
                        }
                        Err((true, msg)) => {
                            let guard = db.lock().await;
                            clear_tasks_cache_for_profile(&guard, &profile_id, provider, scope);
                            json!({"type":"tasks","provider":"github","tasks":[],"stale":false,"revoked":true,"has_more":false,"error":msg})
                        }
                        Err((false, msg)) => {
                            let guard = db.lock().await;
                            if let Some((cached_at, cached)) =
                                load_tasks_cache_for_profile(&guard, &profile_id, provider, scope)
                            {
                                let (slice, has_more) = paginate(&cached, page, page_size);
                                json!({"type":"tasks","provider":"github","tasks":slice,"stale":true,"cached_at":cached_at,"has_more":has_more,"page":page,"warning":msg})
                            } else {
                                json!({"type":"error","message":msg})
                            }
                        }
                    }
                }
                TaskProvider::Linear => {
                    let pid_for_secret = profile_id.clone();
                    // A Linear sign-in in Noyce comes first (renewed here when it has expired,
                    // say after the computer slept), then a pasted key.
                    let signed_in = crate::connections::access_token(
                        db,
                        &profile_id,
                        crate::connections::Provider::Linear,
                    )
                    .await
                    .ok()
                    .flatten()
                    .map(|bearer| format!("Bearer {}", bearer.token));
                    let api_key = tokio::task::spawn_blocking(move || {
                        if signed_in.is_some() {
                            return signed_in;
                        }
                        let env_val = std::env::var("LINEAR_API_KEY").ok();
                        resolve_linear_api_key_with(
                            &crate::profiles::OsProfileSecretStore,
                            &pid_for_secret,
                            env_val.as_deref(),
                        )
                    })
                    .await
                    .ok()
                    .flatten();
                    let Some(api_key) = api_key else {
                        let unavailable = if profile_id == noyce_core::profiles::DEFAULT_PROFILE_ID
                        {
                            "Linear is not configured. Save a personal API key in Settings → Linear to view issues.".to_owned()
                        } else {
                            noyce_core::profiles::fail_closed_error("Linear", &profile_name)
                        };
                        return json!({
                            "type": "tasks",
                            "provider": "linear",
                            "tasks": [],
                            "stale": false,
                            "has_more": false,
                            "unavailable": unavailable
                        });
                    };
                    // Fetch up to the end of the page asked for and slice it, like GitHub: the
                    // UI pages by number, and Linear filters on its side so search and Show
                    // cover every issue, not just the page in view.
                    let filter = linear_filter(state, query, mine);
                    match fetch_linear_tasks(&api_key, None, fetch_limit, filter).await {
                        Ok((items, next_cursor)) => {
                            {
                                let guard = db.lock().await;
                                save_tasks_cache_for_profile(
                                    &guard,
                                    &profile_id,
                                    provider,
                                    scope,
                                    &items,
                                );
                            }
                            let (slice, more_here) = paginate(&items, page, page_size);
                            let has_more = more_here || next_cursor.is_some();
                            json!({"type":"tasks","provider":"linear","tasks":slice,"stale":false,"has_more":has_more,"page":page})
                        }
                        Err((true, msg)) => {
                            let guard = db.lock().await;
                            clear_tasks_cache_for_profile(&guard, &profile_id, provider, scope);
                            json!({"type":"tasks","provider":"linear","tasks":[],"stale":false,"revoked":true,"has_more":false,"error":msg})
                        }
                        Err((false, msg)) => {
                            let guard = db.lock().await;
                            if let Some((cached_at, cached)) =
                                load_tasks_cache_for_profile(&guard, &profile_id, provider, scope)
                            {
                                let (slice, has_more) = paginate(&cached, page, page_size);
                                json!({"type":"tasks","provider":"linear","tasks":slice,"stale":true,"cached_at":cached_at,"has_more":has_more,"page":page,"warning":msg})
                            } else {
                                json!({"type":"error","message":msg})
                            }
                        }
                    }
                }
            }
        }
        Some("task_preview") => {
            let provider = request
                .get("provider")
                .and_then(Value::as_str)
                .and_then(TaskProvider::parse)
                .unwrap_or(TaskProvider::Github);
            let key = sanitize_task_text(
                request.get("key").and_then(Value::as_str).unwrap_or("task"),
                32,
            );
            let title = sanitize_task_text(
                request.get("title").and_then(Value::as_str).unwrap_or(""),
                200,
            );
            let summary =
                task_description(request.get("summary").and_then(Value::as_str).unwrap_or(""));
            let branch = task_branch_name(provider, &key, &title);
            let context = if summary.is_empty() {
                format!("[Task {key}] {title}")
            } else {
                format!("[Task {key}] {title}\n\n{summary}")
            };
            json!({
                "type": "task_preview",
                "provider": provider.as_str(),
                "key": key,
                "branch": branch,
                "context": context,
            })
        }
        Some("task_start_worktree") => {
            let provider = request
                .get("provider")
                .and_then(Value::as_str)
                .and_then(TaskProvider::parse)
                .unwrap_or(TaskProvider::Github);
            let key = sanitize_task_text(
                request.get("key").and_then(Value::as_str).unwrap_or("task"),
                32,
            );
            let title = sanitize_task_text(
                request.get("title").and_then(Value::as_str).unwrap_or(""),
                200,
            );
            let Some(repo_path) = request.get("repo_path").and_then(Value::as_str) else {
                return json!({"type":"error","message":"Missing repo_path"});
            };
            let branch = task_branch_name(provider, &key, &title);
            let dedup_key = format!("{}:{}:{repo_path}", provider.as_str(), key);
            {
                let mut guard = IN_FLIGHT_WORKTREES.lock().await;
                if !guard.insert(dedup_key.clone()) {
                    return json!({"type":"error","message":"Worktree creation is already in progress for this task."});
                }
            }
            let session_id = format!(
                "task-{}-{}",
                provider.as_str(),
                crate::unique_id::unique_nanos()
            );
            let res = crate::worktree_api::prepare_launch(
                Path::new(repo_path),
                &session_id,
                true,
                Some(&branch),
            )
            .await;
            IN_FLIGHT_WORKTREES.lock().await.remove(&dedup_key);
            match res {
                Ok(Some(record)) => json!({
                    "type": "task_start_worktree_ack",
                    "branch": record.branch,
                    "cwd": record.cwd,
                    "session_id": session_id,
                }),
                Ok(None) => json!({"type":"error","message":"Worktree was not created"}),
                Err(err) => json!({"type":"error","message":err.to_string()}),
            }
        }
        _ => json!({"type": "error", "message": "Unsupported task command"}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The description of an issue, as both services give it.
    fn described(body: &str) -> [String; 2] {
        let github = json!([{"number": 7, "title": "T", "body": body}]).to_string();
        let linear = json!({"data":{"issues":{"nodes":[{"id":"x","identifier":"ENG-7","title":"T","description":body}]}}});
        [
            parse_github_issues_json(&github).unwrap().remove(0).summary,
            parse_linear_issues_json(&linear.to_string())
                .unwrap()
                .0
                .remove(0)
                .summary,
        ]
    }

    /// Issue #989: everything from a `<` to the next `>` was dropped.
    #[test]
    fn a_description_keeps_code_comparisons_and_links() {
        for kept in [
            "Return `Vec<u8>` or Vec<u8> when a < b and c > d",
            "See <https://example.com/a?b=c> and <me@example.com>",
            "if (a <b && c> d) and x <a == b> y",
            "Write `<br>` or ``<b>`x`</b>`` in it",
            "```html\n<details open>\n<!-- kept -->\n```\nafter",
            "~~~\n<b>x</b>\n~~~",
            "one <!- two",
        ] {
            assert_eq!(described(kept), [kept, kept]);
        }
        // What GitHub does not show as text either.
        for (raw, shown) in [
            ("a<br>b<br/>c", "a\nb\nc"),
            (
                "<details open>\n<summary><b>Log</b></summary>\n\nx\n</details>",
                "Log\n\nx",
            ),
            ("<!-- Tell us\nwhat `happened` -->\nIt broke", "It broke"),
            (
                "see <img width=\"9\" src=\"https://x/y.png\" /> it",
                "see  it",
            ),
            ("open <!-- never closed", "open"),
        ] {
            assert_eq!(described(raw), [shown, shown], "{raw}");
        }
    }

    /// Issue #989: a description ended after 500 characters without a word about it.
    #[tokio::test]
    async fn a_long_description_is_whole_or_says_that_it_was_cut() {
        let whole = "A line of the report.\n".repeat(400);
        assert_eq!(described(&whole), [whole.trim(), whole.trim()]);
        let long = format!("Start\n\n```rust\n{}```\nend", "let a = b;\n".repeat(2_000));
        let [cut, _] = described(&long);
        assert!(cut.chars().count() <= DESCRIPTION_CHARS + 200);
        let (shown, note) = cut.rsplit_once("\n\n").unwrap();
        assert_eq!(note, CUT_SHORT);
        // Whole lines, and the code block is closed: the note is no code.
        assert!(
            shown.ends_with("let a = b;\n```"),
            "{}",
            &shown[shown.len() - 40..]
        );
        // The agent starts from the same text, cut once.
        let db = Arc::new(Mutex::new(Database::open_in_memory().unwrap()));
        let request =
            json!({"type":"task_preview","provider":"github","key":"#7","title":"T","summary":cut});
        let reply = remote_command(&db, &request).await;
        assert_eq!(reply["context"], format!("[Task #7] T\n\n{cut}"));
        // A line without an end is cut too.
        let [cut, _] = described(&"x".repeat(50_000));
        assert!(cut.ends_with(CUT_SHORT) && cut.chars().count() <= DESCRIPTION_CHARS + 200);
    }

    #[test]
    fn sanitizes_untrusted_text_and_rejects_forged_links() {
        let dirty = "\x1b[31mFix\x1b[0m <script>alert(1)</script>bug\x07";
        assert_eq!(
            sanitize_task_text(dirty, 100),
            "Fix <script>alert(1)</script>bug"
        );

        assert!(
            validate_task_url(
                "https://github.com/org/repo/issues/42",
                TaskProvider::Github
            )
            .is_some()
        );
        assert!(
            validate_task_url("https://evil.com/org/repo/issues/42", TaskProvider::Github)
                .is_none()
        );
        assert!(validate_task_url("javascript:alert(1)", TaskProvider::Github).is_none());
        assert!(
            validate_task_url("http://github.com/org/repo/issues/42", TaskProvider::Github)
                .is_none()
        );
        assert!(
            validate_task_url("https://linear.app/team/issue/ENG-12", TaskProvider::Linear)
                .is_some()
        );
        assert!(
            validate_task_url(
                "https://linear.evil.com/team/issue/ENG-12",
                TaskProvider::Linear
            )
            .is_none()
        );
    }

    #[test]
    fn pagination_and_offline_stale_cache_work() {
        let dir = tempfile::tempdir().expect("tempdir");
        let db = Database::open(&dir.path().join("tasks.db")).expect("db");
        let items: Vec<TaskItem> = (1..=5)
            .map(|n| TaskItem {
                id: n.to_string(),
                key: format!("#{n}"),
                provider: TaskProvider::Github,
                title: format!("Issue {n}"),
                summary: String::new(),
                state: "open".to_owned(),
                url: None,
                labels: Vec::new(),
                assignee: None,
                updated_at: "2026-12-01T00:00:00Z".to_owned(),
            })
            .collect();
        save_tasks_cache(&db, TaskProvider::Github, "s1", &items);
        let (_, loaded) = load_tasks_cache(&db, TaskProvider::Github, "s1").expect("cached");
        let (p0, more0) = paginate(&loaded, 0, 2);
        assert_eq!(p0.len(), 2);
        assert!(more0);
        let (p2, more2) = paginate(&loaded, 2, 2);
        assert_eq!(p2.len(), 1);
        assert!(!more2);

        clear_tasks_cache(&db, TaskProvider::Github, "s1");
        assert!(load_tasks_cache(&db, TaskProvider::Github, "s1").is_none());
    }

    #[test]
    fn parses_github_and_linear_and_detects_revocation() {
        let gh = r#"[{"number":7,"title":"<b>Auth</b>","body":"Body","url":"https://evil.com/x","state":"OPEN","labels":[{"name":"bug"}],"assignees":[{"login":"dev"}],"updatedAt":"2026-12-01T00:00:00Z"}]"#;
        let parsed = parse_github_issues_json(gh).expect("gh");
        assert_eq!(parsed[0].title, "<b>Auth</b>", "as GitHub shows it");
        assert!(parsed[0].url.is_none()); // forged link stripped

        let lin = r#"{"data":{"issues":{"pageInfo":{"hasNextPage":true,"endCursor":"c1"},"nodes":[{"id":"1","identifier":"ENG-9","title":"Fix","description":"Desc","url":"https://linear.app/t/issue/ENG-9","updatedAt":"2026-12-01T00:00:00Z","state":{"name":"Todo"},"assignee":{"name":"Ada"},"project":{"name":"Shop"},"labels":{"nodes":[{"name":"bug"}]}}]}}}"#;
        let (lin_items, cursor) = parse_linear_issues_json(lin).expect("linear");
        assert_eq!(lin_items[0].key, "ENG-9");
        assert_eq!(lin_items[0].labels, ["Shop", "bug"]);
        assert_eq!(cursor.as_deref(), Some("c1"));
        assert!(is_auth_revoked("HTTP 401: Bad credentials"));
    }

    #[tokio::test]
    async fn duplicate_task_start_worktree_click_is_blocked_while_in_flight() {
        let key = "github:#99:/tmp/repo".to_owned();
        IN_FLIGHT_WORKTREES.lock().await.insert(key.clone());
        let db = Arc::new(Mutex::new(
            Database::open(&tempfile::tempdir().unwrap().path().join("t.db")).unwrap(),
        ));
        let reply = remote_command(
            &db,
            &json!({"type":"task_start_worktree","provider":"github","key":"#99","title":"Fix","repo_path":"/tmp/repo"}),
        )
        .await;
        IN_FLIGHT_WORKTREES.lock().await.remove(&key);
        assert_eq!(reply["type"], "error");
        assert!(
            reply["message"]
                .as_str()
                .unwrap()
                .contains("already in progress")
        );
    }

    #[test]
    fn linear_filter_covers_mine_state_and_key_search() {
        let f = linear_filter("open", "nq-817", true);
        let and = f["and"].as_array().unwrap();
        assert_eq!(and[0], json!({ "assignee": { "isMe": { "eq": true } } }));
        assert_eq!(
            and[1]["state"]["type"]["nin"],
            json!(["completed", "canceled"])
        );
        let or = and[2]["or"].as_array().unwrap();
        assert_eq!(or[0]["title"]["containsIgnoreCase"], "nq-817");
        // By the project, label or team it is in, too: a person names the work, not its title.
        assert_eq!(or[1]["project"]["name"]["containsIgnoreCase"], "nq-817");
        assert_eq!(or[2]["labels"]["name"]["containsIgnoreCase"], "nq-817");
        assert_eq!(or[3]["team"]["name"]["containsIgnoreCase"], "nq-817");
        assert_eq!(or[4]["and"][0]["number"]["eq"], 817);
        assert_eq!(or[4]["and"][1]["team"]["key"]["eqIgnoreCase"], "nq");

        let all = linear_filter("all", "", false);
        assert!(all["and"].as_array().unwrap().is_empty());
        let closed = linear_filter("closed", "login bug", false);
        assert_eq!(
            closed["and"][0]["state"]["type"]["in"],
            json!(["completed", "canceled"])
        );
        assert_eq!(closed["and"][1]["or"].as_array().unwrap().len(), 4);
    }
}

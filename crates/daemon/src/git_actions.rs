//! Git pane actions past the basics: stage, unstage and discard by hunk or line, discard a
//! file, pull, amend, force push with a lease, finish or abort a stopped merge, rebase or
//! cherry-pick, and commit hook failures shown with their output.
//!
//! Partial patches are built here from git's own diff of the file, never from request text:
//! the request names a file, the hunks and lines the person chose, and the revision of the
//! diff they were looking at. A diff that changed since then is refused, so a stale view can
//! never stage or throw away lines the person did not see. Every command runs `git` with fixed
//! arguments after `--`, in the repository Noyce resolved for the session.

use crate::worktree_session::{self as wt, WorktreeError};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(120);
/// Larger single-file diffs are shown whole-file only.
const MAX_DIFF_BYTES: usize = 1024 * 1024;
const MAX_HOOK_OUTPUT: usize = 16 * 1024;
const MAX_LISTED_COMMITS: usize = 20;
/// Conflict excerpts sent to an agent stay small: a few files, a bounded number of lines.
const MAX_CONFLICT_FILES: usize = 10;
const MAX_CONFLICT_LINES: usize = 160;
const MAX_CONFLICT_TOTAL: usize = 48 * 1024;

/// A refusal or failure with a stable `code` the UI can act on, plus any extra fields.
#[derive(Debug)]
pub(crate) struct ActionError {
    pub(crate) code: &'static str,
    pub(crate) message: String,
    pub(crate) extra: Value,
}

impl ActionError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            extra: json!({}),
        }
    }

    fn with(mut self, extra: Value) -> Self {
        self.extra = extra;
        self
    }

    /// The `error` reply: message first, then `code` and the extra fields.
    pub(crate) fn reply(&self) -> Value {
        let mut body = json!({"type": "error", "message": self.message, "code": self.code});
        if let (Some(target), Some(extra)) = (body.as_object_mut(), self.extra.as_object()) {
            for (key, value) in extra {
                target.insert(key.clone(), value.clone());
            }
        }
        body
    }
}

impl From<WorktreeError> for ActionError {
    fn from(error: WorktreeError) -> Self {
        error_from_worktree(&error)
    }
}

/// The reply fields for a worktree error, keeping hook output and conflict lists structured.
pub(crate) fn error_from_worktree(error: &WorktreeError) -> ActionError {
    match error {
        WorktreeError::HookFailed { hook, output } => {
            ActionError::new("hook_failed", error.to_string())
                .with(json!({"hook": hook, "output": output}))
        }
        WorktreeError::Conflicts { files, repo, base } => {
            ActionError::new("conflicts", error.to_string()).with(json!({
                "conflict": {"operation": "merge", "conflicted": files.split(", ").collect::<Vec<_>>(), "repo": repo, "branch": base, "target": "base"}
            }))
        }
        _ => ActionError::new("git", error.to_string()),
    }
}

type Result<T> = std::result::Result<T, ActionError>;

/// Raw output: stdout is kept byte for byte (diffs need their trailing spaces and newlines).
struct Raw {
    ok: bool,
    stdout: String,
    stderr: String,
}

impl Raw {
    fn last_error(&self) -> String {
        let text = if self.stderr.trim().is_empty() {
            &self.stdout
        } else {
            &self.stderr
        };
        text.lines()
            .rev()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("git failed without saying why")
            .trim()
            .chars()
            .take(300)
            .collect()
    }

    fn combined(&self) -> String {
        let mut text = self.stdout.trim_end().to_owned();
        if !self.stderr.trim().is_empty() {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(self.stderr.trim_end());
        }
        text
    }
}

/// Runs git with optional stdin and extra environment; never trims the output.
async fn raw(
    dir: &Path,
    args: &[&str],
    input: Option<&[u8]>,
    envs: &[(&str, &str)],
) -> Result<Raw> {
    use tokio::io::AsyncWriteExt as _;
    // A chat on an SSH target: git runs on that host.
    if let Some(ran) =
        crate::ssh_host::scoped_run("git", dir, args, input.map(<[u8]>::to_vec), envs).await
    {
        let ran = ran.map_err(|message| ActionError::new("ssh", message))?;
        return Ok(Raw {
            ok: ran.code == 0,
            stdout: String::from_utf8_lossy(&ran.stdout).into_owned(),
            stderr: ran.stderr,
        });
    }
    let native = noyce_platform::executables::workspace_command("git", dir, args)
        .map_err(|error| ActionError::new("git", error.to_string()))?;
    let mut command = tokio::process::Command::from(native);
    command
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_MERGE_AUTOEDIT", "no")
        .env("LC_ALL", "C")
        .envs(envs.iter().copied())
        .stdin(if input.is_some() {
            std::process::Stdio::piped()
        } else {
            std::process::Stdio::null()
        })
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    let mut child = command.spawn().map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            ActionError::from(WorktreeError::not_found(dir))
        } else {
            ActionError::new("git", error.to_string())
        }
    })?;
    if let Some(bytes) = input
        && let Some(mut stdin) = child.stdin.take()
    {
        let bytes = bytes.to_vec();
        tokio::spawn(async move {
            let _ = stdin.write_all(&bytes).await;
            let _ = stdin.shutdown().await;
        });
    }
    let output = tokio::time::timeout(TIMEOUT, child.wait_with_output())
        .await
        .map_err(|_| {
            ActionError::new(
                "timeout",
                "Git did not finish within two minutes, so Noyce stopped waiting. Check your network or the repository, then try again.",
            )
        })?
        .map_err(|error| ActionError::new("git", error.to_string()))?;
    Ok(Raw {
        ok: output.status.success(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

/// Runs git and returns trimmed stdout, or its last error line.
async fn git(dir: &Path, args: &[&str]) -> Result<String> {
    let out = raw(dir, args, None, &[]).await?;
    if out.ok {
        Ok(out.stdout.trim().to_owned())
    } else {
        Err(ActionError::new(
            "git",
            format!("git: {}", out.last_error()),
        ))
    }
}

async fn succeeds(dir: &Path, args: &[&str]) -> Result<bool> {
    Ok(raw(dir, args, None, &[]).await?.ok)
}

/// The repository top level for a workspace.
pub(crate) async fn top(workspace: &Path) -> Result<PathBuf> {
    let out = raw(workspace, &["rev-parse", "--show-toplevel"], None, &[]).await?;
    if !out.ok {
        return Err(WorktreeError::NotGit.into());
    }
    Ok(noyce_platform::executables::path_in_workspace(
        workspace,
        out.stdout.trim(),
    ))
}

/// A path git printed relative to the repository, as a path this process can open.
fn repo_path(top: &Path, printed: &str) -> PathBuf {
    let path = noyce_platform::executables::path_in_workspace(top, printed);
    if path.is_relative() {
        top.join(path)
    } else {
        path
    }
}

fn valid_path(path: &str) -> Result<&str> {
    let path = path.trim();
    let bad = path.is_empty()
        || path.starts_with('-')
        || path.starts_with('/')
        || path.starts_with('\\')
        || path.contains('\0')
        || path.as_bytes().get(1) == Some(&b':')
        || path.split(['/', '\\']).any(|part| part == "..");
    if bad {
        return Err(ActionError::new(
            "invalid_path",
            "That file path is not inside this repository. Refresh the Git pane and choose the file again.",
        ));
    }
    Ok(path)
}

pub(crate) async fn current_branch(top: &Path) -> Result<String> {
    git(top, &["symbolic-ref", "--short", "-q", "HEAD"])
        .await
        .map_err(|_| WorktreeError::DetachedHead.into())
}

fn plural(count: u64, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

// ---------------------------------------------------------------------------------------------
// Diffs and partial patches
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum LineKind {
    Ctx,
    Add,
    Del,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct DiffLine {
    pub(crate) kind: LineKind,
    pub(crate) text: String,
    pub(crate) old: Option<u32>,
    pub(crate) new: Option<u32>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) no_newline: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Hunk {
    pub(crate) header: String,
    pub(crate) old_start: u32,
    pub(crate) old_lines: u32,
    pub(crate) new_start: u32,
    pub(crate) new_lines: u32,
    pub(crate) lines: Vec<DiffLine>,
}

/// One file's diff as the Git pane shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct FileDiff {
    pub(crate) path: String,
    /// `modified`, `new`, `deleted`, `binary` or `mode`.
    pub(crate) kind: &'static str,
    /// Changes with the shown diff; a selection made on another revision is refused.
    pub(crate) revision: String,
    /// Set when only the whole file can be staged or discarded, with the reason.
    pub(crate) whole_file_only: Option<String>,
    pub(crate) hunks: Vec<Hunk>,
    #[serde(skip)]
    header: Vec<String>,
    #[serde(skip)]
    raw: String,
}

fn revision_of(raw: &str) -> String {
    let digest = Sha256::digest(raw.as_bytes());
    digest[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn parse_range(text: &str) -> Option<(u32, u32)> {
    let (start, count) = match text.split_once(',') {
        Some((start, count)) => (start, count.parse().ok()?),
        None => (text, 1),
    };
    Some((start.parse().ok()?, count))
}

fn parse_hunk_header(line: &str) -> Option<(u32, u32, u32, u32)> {
    let rest = line.strip_prefix("@@ -")?;
    let (ranges, _) = rest.split_once(" @@")?;
    let (old, new) = ranges.split_once(" +")?;
    let (old_start, old_lines) = parse_range(old)?;
    let (new_start, new_lines) = parse_range(new)?;
    Some((old_start, old_lines, new_start, new_lines))
}

/// Parses git's diff of a single file. Returns `None` when the text holds no file diff.
pub(crate) fn parse_file_diff(path: &str, raw: &str) -> Option<FileDiff> {
    if raw.trim().is_empty() {
        return None;
    }
    let body = raw.strip_suffix('\n').unwrap_or(raw);
    let lines: Vec<&str> = body.split('\n').collect();
    let mut header = Vec::new();
    let mut index = 0;
    while index < lines.len() && !lines[index].starts_with("@@ ") {
        header.push(lines[index].to_owned());
        index += 1;
    }
    let has = |prefix: &str| header.iter().any(|line| line.starts_with(prefix));
    let binary = has("Binary files ") || has("GIT binary patch");
    let new_file = has("new file mode");
    let deleted = has("deleted file mode");
    let mut hunks = Vec::new();
    while index < lines.len() {
        let Some((old_start, old_lines, new_start, new_lines)) = parse_hunk_header(lines[index])
        else {
            index += 1;
            continue;
        };
        let header_line = lines[index].to_owned();
        index += 1;
        let (mut old_left, mut new_left) = (old_lines, new_lines);
        let (mut old_no, mut new_no) = (old_start, new_start);
        let mut body: Vec<DiffLine> = Vec::new();
        while index < lines.len() && (old_left > 0 || new_left > 0) {
            let line = lines[index];
            let (kind, text) = match line.as_bytes().first() {
                Some(b'+') => (LineKind::Add, &line[1..]),
                Some(b'-') => (LineKind::Del, &line[1..]),
                Some(b' ') => (LineKind::Ctx, &line[1..]),
                None => (LineKind::Ctx, ""),
                Some(b'\\') => {
                    if let Some(last) = body.last_mut() {
                        last.no_newline = true;
                    }
                    index += 1;
                    continue;
                }
                Some(_) => break,
            };
            let (old, new) = match kind {
                LineKind::Ctx => {
                    old_left = old_left.saturating_sub(1);
                    new_left = new_left.saturating_sub(1);
                    old_no += 1;
                    new_no += 1;
                    (Some(old_no - 1), Some(new_no - 1))
                }
                LineKind::Add => {
                    new_left = new_left.saturating_sub(1);
                    new_no += 1;
                    (None, Some(new_no - 1))
                }
                LineKind::Del => {
                    old_left = old_left.saturating_sub(1);
                    old_no += 1;
                    (Some(old_no - 1), None)
                }
            };
            body.push(DiffLine {
                kind,
                text: text.to_owned(),
                old,
                new,
                no_newline: false,
            });
            index += 1;
        }
        if index < lines.len() && lines[index].starts_with('\\') {
            if let Some(last) = body.last_mut() {
                last.no_newline = true;
            }
            index += 1;
        }
        hunks.push(Hunk {
            header: header_line,
            old_start,
            old_lines,
            new_start,
            new_lines,
            lines: body,
        });
    }
    let (kind, whole_file_only) = if binary {
        (
            "binary",
            Some(
                "This is a binary file, so it can only be staged or discarded as a whole."
                    .to_owned(),
            ),
        )
    } else if hunks.is_empty() && (has("old mode") || has("new mode")) {
        (
            "mode",
            Some("Only the file's permissions changed, so it can only be staged or discarded as a whole.".to_owned()),
        )
    } else if hunks.is_empty() {
        (
            if new_file {
                "new"
            } else if deleted {
                "deleted"
            } else {
                "modified"
            },
            Some("This file has no line changes to choose from.".to_owned()),
        )
    } else if new_file {
        ("new", None)
    } else if deleted {
        ("deleted", None)
    } else {
        ("modified", None)
    };
    Some(FileDiff {
        path: path.to_owned(),
        kind,
        revision: revision_of(raw),
        whole_file_only,
        hunks,
        header,
        raw: raw.to_owned(),
    })
}

/// What the person chose in one hunk: the whole hunk, or some of its changed lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Pick {
    pub(crate) hunk: usize,
    /// Indices into the hunk's `lines`; `None` takes every change in the hunk.
    pub(crate) lines: Option<Vec<usize>>,
}

/// Whether a patch is applied as written (stage) or in reverse (unstage, discard).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Direction {
    Forward,
    Reverse,
}

/// The other side's name in a `---`/`+++` line, keeping quoting.
fn swap_side(name: &str, from: char, to: char) -> String {
    if let Some(rest) = name.strip_prefix('"')
        && rest.starts_with(from)
    {
        return format!("\"{to}{}", &rest[1..]);
    }
    if name.starts_with(from) {
        return format!("{to}{}", &name[1..]);
    }
    name.to_owned()
}

/// Header lines for a partial patch. A new or deleted file whose patch no longer creates or
/// removes the whole file becomes a plain modification of that file.
fn partial_header(header: &[String], as_modification: bool) -> Vec<String> {
    let old_name = header
        .iter()
        .find_map(|line| line.strip_prefix("--- "))
        .unwrap_or("/dev/null");
    let new_name = header
        .iter()
        .find_map(|line| line.strip_prefix("+++ "))
        .unwrap_or("/dev/null");
    header
        .iter()
        .filter(|line| !line.starts_with("index "))
        .filter(|line| {
            !(as_modification
                && (line.starts_with("new file mode") || line.starts_with("deleted file mode")))
        })
        .map(|line| {
            if !as_modification {
                return line.clone();
            }
            if line == "--- /dev/null" {
                format!("--- {}", swap_side(new_name, 'b', 'a'))
            } else if line == "+++ /dev/null" {
                format!("+++ {}", swap_side(old_name, 'a', 'b'))
            } else {
                line.clone()
            }
        })
        .collect()
}

/// Builds the patch for the chosen hunks and lines.
///
/// Forward (stage): unchosen additions are left out and unchosen removals become context, so
/// the patch applies to the index as it is. Reverse (unstage, discard): unchosen additions
/// become context and unchosen removals are left out, so the reversed patch applies to the
/// side that already has every change.
pub(crate) fn build_patch(
    file: &FileDiff,
    picks: &[Pick],
    direction: Direction,
) -> std::result::Result<String, String> {
    if file.whole_file_only.is_some() {
        return Err(file
            .whole_file_only
            .clone()
            .unwrap_or_else(|| "Choose the whole file.".to_owned()));
    }
    let mut chosen: Vec<Vec<bool>> = file
        .hunks
        .iter()
        .map(|hunk| vec![false; hunk.lines.len()])
        .collect();
    for pick in picks {
        let Some(hunk) = file.hunks.get(pick.hunk) else {
            return Err("That hunk is no longer in the diff. Reload it and choose again.".into());
        };
        match &pick.lines {
            None => {
                for (index, line) in hunk.lines.iter().enumerate() {
                    chosen[pick.hunk][index] = line.kind != LineKind::Ctx;
                }
            }
            Some(indices) => {
                for &index in indices {
                    match hunk.lines.get(index) {
                        Some(line) if line.kind != LineKind::Ctx => chosen[pick.hunk][index] = true,
                        Some(_) => {}
                        None => {
                            return Err(
                                "That line is no longer in the diff. Reload it and choose again."
                                    .into(),
                            );
                        }
                    }
                }
            }
        }
    }
    let changes = |hunk: &Hunk| {
        hunk.lines
            .iter()
            .filter(|l| l.kind != LineKind::Ctx)
            .count()
    };
    let picked: usize = chosen.iter().flatten().filter(|&&c| c).count();
    if picked == 0 {
        return Err("Choose at least one changed line first.".into());
    }
    let total: usize = file.hunks.iter().map(changes).sum();
    if picked == total {
        let mut whole = file.raw.clone();
        if !whole.ends_with('\n') {
            whole.push('\n');
        }
        return Ok(whole);
    }
    // Partial: does the patch still create or delete the whole file?
    let as_modification = match (file.kind, direction) {
        ("new", Direction::Reverse) | ("deleted", Direction::Forward) => true,
        ("new" | "deleted", _) => false,
        _ => false,
    };
    let mut out = partial_header(&file.header, as_modification).join("\n");
    out.push('\n');
    let mut delta: i64 = 0;
    for (hunk_index, hunk) in file.hunks.iter().enumerate() {
        let picks = &chosen[hunk_index];
        if !picks.iter().any(|&c| c) {
            continue;
        }
        let mut body = String::new();
        let (mut old_count, mut new_count) = (0u32, 0u32);
        for (index, line) in hunk.lines.iter().enumerate() {
            let keep_as = match (line.kind, picks[index], direction) {
                (LineKind::Ctx, _, _) => Some(' '),
                (LineKind::Add, true, _) => Some('+'),
                (LineKind::Del, true, _) => Some('-'),
                (LineKind::Add, false, Direction::Forward) => None,
                (LineKind::Del, false, Direction::Forward) => Some(' '),
                (LineKind::Add, false, Direction::Reverse) => Some(' '),
                (LineKind::Del, false, Direction::Reverse) => None,
            };
            let Some(mark) = keep_as else { continue };
            match mark {
                ' ' => {
                    old_count += 1;
                    new_count += 1;
                }
                '+' => new_count += 1,
                _ => old_count += 1,
            }
            body.push(mark);
            body.push_str(&line.text);
            body.push('\n');
            if line.no_newline {
                body.push_str("\\ No newline at end of file\n");
            }
        }
        // An empty side names the line before it (`-0,0` for a new file), so a side that is
        // empty on one end and not the other shifts by one.
        let shift = i64::from(old_count == 0) - i64::from(new_count == 0);
        let (old_start, new_start) = match direction {
            Direction::Forward => {
                let old_start = i64::from(hunk.old_start);
                (old_start, (old_start + delta + shift).max(0))
            }
            Direction::Reverse => {
                let new_start = i64::from(hunk.new_start);
                ((new_start - delta - shift).max(0), new_start)
            }
        };
        out.push_str(&format!(
            "@@ -{old_start},{old_count} +{new_start},{new_count} @@\n"
        ));
        out.push_str(&body);
        delta += i64::from(new_count) - i64::from(old_count);
    }
    Ok(out)
}

/// Both diffs of one file: what is staged, and what is not yet staged.
#[derive(Debug, Serialize)]
pub(crate) struct FileDiffs {
    pub(crate) path: String,
    pub(crate) staged: Option<FileDiff>,
    pub(crate) unstaged: Option<FileDiff>,
    /// Git does not track the file yet; its unstaged diff is the whole file.
    pub(crate) untracked: bool,
}

const DIFF_ARGS: [&str; 9] = [
    "-c",
    "core.quotePath=false",
    "-c",
    "diff.suppressBlankEmpty=false",
    "diff",
    "--no-color",
    "--no-ext-diff",
    "--src-prefix=a/",
    "--dst-prefix=b/",
];

async fn tracked(top: &Path, path: &str) -> Result<bool> {
    succeeds(top, &["ls-files", "--error-unmatch", "--", path]).await
}

async fn one_diff(
    top: &Path,
    path: &str,
    cached: bool,
    untracked: bool,
) -> Result<Option<FileDiff>> {
    let mut args: Vec<&str> = DIFF_ARGS.to_vec();
    args.extend(["--no-textconv", "-U3"]);
    if untracked {
        args.extend(["--no-index", "--", "/dev/null", path]);
    } else {
        args.push("--no-renames");
        if cached {
            args.push("--cached");
        }
        args.extend(["--", path]);
    }
    let out = raw(top, &args, None, &[]).await?;
    // `--no-index` exits 1 when the files differ.
    if !out.ok && !(untracked && out.stderr.trim().is_empty()) {
        return Err(ActionError::new(
            "git",
            format!("Could not read the diff of {path}: {}", out.last_error()),
        ));
    }
    if out.stdout.len() > MAX_DIFF_BYTES {
        return Ok(Some(FileDiff {
            path: path.to_owned(),
            kind: if untracked { "new" } else { "modified" },
            revision: revision_of(&out.stdout),
            whole_file_only: Some(
                "This diff is larger than 1 MB, so it can only be staged or discarded as a whole."
                    .into(),
            ),
            hunks: Vec::new(),
            header: Vec::new(),
            raw: String::new(),
        }));
    }
    Ok(parse_file_diff(path, &out.stdout))
}

/// The staged and unstaged diffs of one file.
pub(crate) async fn file_diffs(workspace: &Path, path: &str) -> Result<FileDiffs> {
    let path = valid_path(path)?;
    let top = top(workspace).await?;
    let is_tracked = tracked(&top, path).await?;
    let untracked = !is_tracked
        && !git(
            &top,
            &["ls-files", "--others", "--exclude-standard", "--", path],
        )
        .await?
        .is_empty();
    // On a branch with no commits yet, `diff --cached` compares with the empty tree.
    let staged = if is_tracked {
        one_diff(&top, path, true, false).await?
    } else {
        None
    };
    let unstaged = if untracked {
        one_diff(&top, path, false, true).await?
    } else if is_tracked {
        one_diff(&top, path, false, false).await?
    } else {
        None
    };
    Ok(FileDiffs {
        path: path.to_owned(),
        staged,
        unstaged,
        untracked,
    })
}

/// What to do with the chosen lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Target {
    Stage,
    Unstage,
    Discard,
}

impl Target {
    pub(crate) fn parse(text: &str) -> Option<Self> {
        match text {
            "stage" => Some(Self::Stage),
            "unstage" => Some(Self::Unstage),
            "discard" => Some(Self::Discard),
            _ => None,
        }
    }
}

/// Stages, unstages or discards the chosen hunks and lines of one file.
pub(crate) async fn apply_selection(
    workspace: &Path,
    path: &str,
    target: Target,
    revision: &str,
    picks: &[Pick],
) -> Result<String> {
    let path = valid_path(path)?;
    let diffs = file_diffs(workspace, path).await?;
    let top = top(workspace).await?;
    let diff = match target {
        Target::Stage | Target::Discard => diffs.unstaged,
        Target::Unstage => diffs.staged,
    };
    let Some(diff) = diff else {
        return Err(ActionError::new(
            "stale",
            format!(
                "{path} has no {} changes any more, so nothing was changed. The diff was reloaded.",
                if target == Target::Unstage {
                    "staged"
                } else {
                    "unstaged"
                }
            ),
        ));
    };
    if diff.revision != revision {
        return Err(ActionError::new(
            "stale",
            format!(
                "{path} changed since its diff was loaded, so nothing was changed. The diff was reloaded; choose the lines again."
            ),
        ));
    }
    let direction = match target {
        Target::Stage => Direction::Forward,
        Target::Unstage | Target::Discard => Direction::Reverse,
    };
    let patch = build_patch(&diff, picks, direction)
        .map_err(|message| ActionError::new("selection", message))?;
    let mut args = vec!["apply", "--whitespace=nowarn"];
    if target != Target::Discard {
        args.push("--cached");
    }
    if direction == Direction::Reverse {
        args.push("-R");
    }
    args.push("-");
    let out = raw(&top, &args, Some(patch.as_bytes()), &[]).await?;
    if !out.ok {
        return Err(ActionError::new(
            "apply_failed",
            format!(
                "Git could not apply those lines to {path}: {}. Nothing was changed. Reload the diff and try a whole hunk instead.",
                out.last_error()
            ),
        ));
    }
    let lines: usize = picks
        .iter()
        .map(|pick| match &pick.lines {
            Some(lines) => lines.len(),
            None => diff.hunks.get(pick.hunk).map_or(0, |h| {
                h.lines.iter().filter(|l| l.kind != LineKind::Ctx).count()
            }),
        })
        .sum();
    let what = if picks.iter().all(|pick| pick.lines.is_none()) {
        plural(picks.len() as u64, "hunk", "hunks")
    } else {
        plural(lines as u64, "line", "lines")
    };
    Ok(match target {
        Target::Stage => format!("Staged {what} of {path}."),
        Target::Unstage => format!("Unstaged {what} of {path}."),
        Target::Discard => format!("Discarded {what} of {path}."),
    })
}

/// Throws away every change to a file, staged and unstaged, returning it to the last commit.
/// A file that was never committed is deleted. For a staged rename, both names are restored.
pub(crate) async fn discard_file(
    workspace: &Path,
    path: &str,
    old_path: Option<&str>,
) -> Result<String> {
    let path = valid_path(path)?.to_owned();
    let old_path = old_path
        .filter(|p| !p.trim().is_empty())
        .map(valid_path)
        .transpose()?
        .map(str::to_owned);
    let top = top(workspace).await?;
    if operation(&top).await?.is_some() {
        return Err(ActionError::new(
            "in_progress",
            "Finish or abort the merge, rebase or cherry-pick in progress before discarding files.",
        ));
    }
    let has_head = succeeds(&top, &["rev-parse", "--verify", "-q", "HEAD"]).await?;
    let mut deleted_new = false;
    for name in std::iter::once(path.as_str()).chain(old_path.as_deref()) {
        let spec = format!("HEAD:{name}");
        let in_head = has_head && succeeds(&top, &["cat-file", "-e", &spec]).await?;
        if in_head {
            git(&top, &["checkout", "-q", "HEAD", "--", name]).await?;
            continue;
        }
        if tracked(&top, name).await? {
            git(&top, &["rm", "-q", "--cached", "-f", "--", name]).await?;
        }
        let mut clean = vec!["clean", "-f", "-q"];
        if name.ends_with('/') {
            clean.push("-d");
        }
        clean.extend(["--", name]);
        git(&top, &clean).await?;
        deleted_new = true;
    }
    Ok(if deleted_new && old_path.is_none() {
        format!("Deleted {path}. It was a new file that was never committed.")
    } else {
        format!("Discarded all changes to {path}.")
    })
}

// ---------------------------------------------------------------------------------------------
// Merge, rebase and cherry-pick state
// ---------------------------------------------------------------------------------------------

/// A merge, rebase, cherry-pick or revert that stopped part way.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct RepoState {
    pub(crate) operation: Option<&'static str>,
    pub(crate) conflicted: Vec<String>,
    pub(crate) repo: String,
    pub(crate) branch: Option<String>,
    /// For a merge: the branch or commit being merged in, as git recorded it.
    pub(crate) incoming: Option<String>,
}

async fn git_dir_exists(top: &Path, name: &str) -> Result<bool> {
    let printed = git(top, &["rev-parse", "--git-path", name]).await?;
    Ok(crate::ssh_host::path_exists(&repo_path(top, &printed)).await)
}

async fn operation(top: &Path) -> Result<Option<&'static str>> {
    if git_dir_exists(top, "rebase-merge").await? || git_dir_exists(top, "rebase-apply").await? {
        return Ok(Some("rebase"));
    }
    for (head, name) in [
        ("CHERRY_PICK_HEAD", "cherry-pick"),
        ("REVERT_HEAD", "revert"),
        ("MERGE_HEAD", "merge"),
    ] {
        if succeeds(top, &["rev-parse", "-q", "--verify", head]).await? {
            return Ok(Some(name));
        }
    }
    Ok(None)
}

async fn conflicted(top: &Path) -> Result<Vec<String>> {
    let out = git(
        top,
        &[
            "-c",
            "core.quotePath=false",
            "diff",
            "--name-only",
            "--diff-filter=U",
        ],
    )
    .await?;
    let mut files: Vec<String> = out
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(str::to_owned)
        .collect();
    files.dedup();
    Ok(files)
}

/// Where the repository stands: an operation in progress and its conflicted files.
pub(crate) async fn repo_state(workspace: &Path) -> Result<RepoState> {
    let top = top(workspace).await?;
    let operation = operation(&top).await?;
    let conflicted = if operation.is_some() {
        conflicted(&top).await?
    } else {
        Vec::new()
    };
    let incoming = if operation == Some("merge") {
        let merge_msg = git(&top, &["rev-parse", "--git-path", "MERGE_MSG"]).await?;
        crate::ssh_host::read_file(&repo_path(&top, &merge_msg))
            .await
            .ok()
            .and_then(|bytes| {
                String::from_utf8_lossy(&bytes)
                    .lines()
                    .next()
                    .map(str::to_owned)
            })
    } else {
        None
    };
    Ok(RepoState {
        operation,
        conflicted,
        repo: noyce_platform::workspaces::display_path(&top),
        branch: current_branch(&top).await.ok(),
        incoming,
    })
}

fn has_markers(text: &str) -> bool {
    text.lines().any(|line| {
        line.starts_with("<<<<<<< ")
            || line.starts_with(">>>>>>> ")
            || line == "<<<<<<<"
            || line == ">>>>>>>"
    })
}

/// One conflicted file's marker regions, for an agent to resolve.
#[derive(Debug, Serialize)]
pub(crate) struct ConflictExcerpt {
    pub(crate) path: String,
    pub(crate) regions: usize,
    pub(crate) excerpt: String,
    pub(crate) truncated: bool,
}

/// The conflict marker regions (with a little context) of each conflicted file.
pub(crate) async fn conflict_excerpts(workspace: &Path) -> Result<Vec<ConflictExcerpt>> {
    let top = top(workspace).await?;
    let mut total = 0;
    let mut out = Vec::new();
    for path in conflicted(&top).await?.into_iter().take(MAX_CONFLICT_FILES) {
        let Ok(bytes) = crate::ssh_host::read_file(&top.join(&path)).await else {
            out.push(ConflictExcerpt {
                path,
                regions: 0,
                excerpt: "(The file was deleted on one side. Decide whether to keep or delete it.)"
                    .into(),
                truncated: false,
            });
            continue;
        };
        if bytes.contains(&0) {
            out.push(ConflictExcerpt {
                path,
                regions: 0,
                excerpt: "(Binary file. Choose one side's version.)".into(),
                truncated: false,
            });
            continue;
        }
        let text = String::from_utf8_lossy(&bytes);
        let lines: Vec<&str> = text.lines().collect();
        let mut keep = vec![false; lines.len()];
        let mut regions = 0;
        let mut start = None;
        for (index, line) in lines.iter().enumerate() {
            if line.starts_with("<<<<<<<") {
                start = Some(index);
                regions += 1;
            } else if line.starts_with(">>>>>>>")
                && let Some(begin) = start.take()
            {
                for flag in &mut keep[begin.saturating_sub(3)..(index + 4).min(lines.len())] {
                    *flag = true;
                }
            }
        }
        let mut excerpt = String::new();
        let mut shown = 0;
        let mut truncated = false;
        let mut gap = false;
        for (index, line) in lines.iter().enumerate() {
            if !keep[index] {
                gap = true;
                continue;
            }
            if shown >= MAX_CONFLICT_LINES || total + excerpt.len() > MAX_CONFLICT_TOTAL {
                truncated = true;
                break;
            }
            if gap && !excerpt.is_empty() {
                excerpt.push_str("...\n");
            }
            gap = false;
            excerpt.push_str(&format!("{:>5} | {line}\n", index + 1));
            shown += 1;
        }
        total += excerpt.len();
        out.push(ConflictExcerpt {
            path,
            regions,
            excerpt,
            truncated,
        });
    }
    Ok(out)
}

fn operation_label(operation: &str) -> &'static str {
    match operation {
        "rebase" => "rebase",
        "cherry-pick" => "cherry-pick",
        "revert" => "revert",
        _ => "merge",
    }
}

fn conflict_error(state: RepoState, message: String) -> ActionError {
    ActionError::new("conflicts", message).with(json!({"conflict": state}))
}

/// Stages resolved files, then finishes the merge, rebase, cherry-pick or revert.
pub(crate) async fn continue_operation(workspace: &Path) -> Result<String> {
    let top = top(workspace).await?;
    let Some(operation) = operation(&top).await? else {
        return Err(ActionError::new(
            "nothing_in_progress",
            "There is no merge, rebase or cherry-pick to continue. Refresh the Git pane.",
        ));
    };
    let label = operation_label(operation);
    let mut unresolved = Vec::new();
    for path in conflicted(&top).await? {
        match crate::ssh_host::read_file(&top.join(&path)).await {
            Ok(bytes) if has_markers(&String::from_utf8_lossy(&bytes)) => unresolved.push(path),
            Ok(_) => {
                git(&top, &["add", "--", &path]).await?;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                git(&top, &["rm", "-q", "--", &path]).await?;
            }
            Err(error) => {
                return Err(ActionError::new(
                    "git",
                    format!("Could not read {path}: {error}."),
                ));
            }
        }
    }
    if !unresolved.is_empty() {
        let state = repo_state(&top).await?;
        return Err(conflict_error(
            state,
            format!(
                "Still has conflict markers: {}. Edit the files so no <<<<<<<, ======= or >>>>>>> lines are left, then press Continue.",
                unresolved.join(", ")
            ),
        ));
    }
    let envs = [("GIT_EDITOR", "true"), ("GIT_SEQUENCE_EDITOR", "true")];
    let out = match operation {
        "merge" => raw(&top, &["commit", "--no-edit", "-q"], None, &envs).await?,
        "rebase" => raw(&top, &["rebase", "--continue"], None, &envs).await?,
        "cherry-pick" => raw(&top, &["cherry-pick", "--continue"], None, &envs).await?,
        _ => raw(&top, &["revert", "--continue"], None, &envs).await?,
    };
    let after = repo_state(&top).await?;
    if !out.ok {
        if after.operation.is_some() && !after.conflicted.is_empty() {
            let files = after.conflicted.join(", ");
            return Err(conflict_error(
                after,
                format!(
                    "Git moved on to the next commit and stopped on conflicts again in {files}. Resolve them, then press Continue again."
                ),
            ));
        }
        if operation == "merge" {
            return Err(commit_failure(&top, &out.stdout, &out.stderr).await.into());
        }
        let hook = commit_failure(&top, &out.stdout, &out.stderr).await;
        if matches!(hook, WorktreeError::HookFailed { .. }) {
            return Err(hook.into());
        }
        let reason = out.last_error();
        let hint = if reason.contains("nothing to commit") || reason.contains("No changes") {
            format!(
                " After your resolution this commit changes nothing. Run git {label} --skip in a terminal, or Abort."
            )
        } else {
            format!(" Fix what it says, then press Continue again, or Abort to undo the {label}.")
        };
        return Err(ActionError::new(
            "git",
            format!("Could not continue the {label}: {reason}.{hint}"),
        ));
    }
    if after.operation.is_some() {
        if !after.conflicted.is_empty() {
            let files = after.conflicted.join(", ");
            return Err(conflict_error(
                after,
                format!(
                    "Git stopped on conflicts again in {files}. Resolve them, then press Continue again."
                ),
            ));
        }
        return Ok(format!(
            "Git paused the {label} again without conflicts. Press Continue to go on, or Abort."
        ));
    }
    Ok(match operation {
        "merge" => "Merge finished. The merge commit was created.".to_owned(),
        "rebase" => "Rebase finished. Your commits now sit on top of the new base.".to_owned(),
        "cherry-pick" => "Cherry-pick finished.".to_owned(),
        _ => "Revert finished.".to_owned(),
    })
}

/// Abandons the merge, rebase, cherry-pick or revert and returns to where it started.
pub(crate) async fn abort_operation(workspace: &Path) -> Result<String> {
    let top = top(workspace).await?;
    let Some(operation) = operation(&top).await? else {
        return Err(ActionError::new(
            "nothing_in_progress",
            "There is no merge, rebase or cherry-pick to abort. Refresh the Git pane.",
        ));
    };
    let label = operation_label(operation);
    let args: [&str; 2] = [label, "--abort"];
    let out = raw(&top, &args, None, &[]).await?;
    if !out.ok {
        return Err(ActionError::new(
            "git",
            format!(
                "Could not abort the {label}: {}. Open a terminal in {} and run git {label} --abort.",
                out.last_error(),
                noyce_platform::workspaces::display_path(&top)
            ),
        ));
    }
    Ok(format!(
        "The {label} was aborted. Your branch is back where it was before it started."
    ))
}

// ---------------------------------------------------------------------------------------------
// Commit hooks
// ---------------------------------------------------------------------------------------------

fn cap_output(text: &str) -> String {
    if text.len() <= MAX_HOOK_OUTPUT {
        return text.to_owned();
    }
    let mut start = text.len() - MAX_HOOK_OUTPUT;
    while !text.is_char_boundary(start) {
        start += 1;
    }
    format!("... (earlier output cut)\n{}", &text[start..])
}

async fn existing_hooks(top: &Path) -> Vec<String> {
    let mut found = Vec::new();
    for hook in ["pre-commit", "prepare-commit-msg", "commit-msg"] {
        let Ok(printed) = git(top, &["rev-parse", "--git-path", &format!("hooks/{hook}")]).await
        else {
            continue;
        };
        let path = repo_path(top, &printed);
        if let Some(runnable) = crate::ssh_host::scoped_runnable(&path).await {
            if runnable {
                found.push(hook.to_owned());
            }
            continue;
        }
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        #[cfg(unix)]
        let runnable = {
            use std::os::unix::fs::PermissionsExt as _;
            meta.is_file() && meta.permissions().mode() & 0o111 != 0
        };
        #[cfg(not(unix))]
        let runnable = meta.is_file();
        if runnable {
            found.push(hook.to_owned());
        }
    }
    found
}

/// Explains why `git commit` failed: a hook that refused it (with its output), a missing
/// identity, or git's own last line.
pub(crate) async fn commit_failure(top: &Path, stdout: &str, stderr: &str) -> WorktreeError {
    let combined = format!("{}\n{}", stdout.trim_end(), stderr.trim_end())
        .trim()
        .to_owned();
    if combined.contains("Please tell me who you are")
        || combined.contains("Author identity unknown")
    {
        return WorktreeError::Git(
            "Git does not know who you are, so it cannot commit. Set your name and email with git config --global user.name and user.email, then commit again.".into(),
        );
    }
    // Failures git reports itself, whatever hooks exist.
    let git_said = [
        "nothing to commit",
        "no changes added to commit",
        "gpg failed",
        "failed to write commit object",
        "empty ident",
        "Aborting commit due to empty commit message",
    ]
    .iter()
    .any(|known| combined.contains(known));
    let hooks = existing_hooks(top).await;
    if !hooks.is_empty() && !git_said {
        return WorktreeError::HookFailed {
            hook: hooks.join(", "),
            output: cap_output(if combined.is_empty() {
                "(The hook printed nothing.)"
            } else {
                &combined
            }),
        };
    }
    let line = combined
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("commit failed")
        .chars()
        .take(300)
        .collect::<String>();
    WorktreeError::Git(line)
}

/// Runs `git commit` with the given arguments, explaining hook and identity failures.
pub(crate) async fn commit(top: &Path, args: &[&str]) -> std::result::Result<(), WorktreeError> {
    let mut full = vec!["commit"];
    full.extend_from_slice(args);
    let out = wt::run_env("git", top, &full, &[("GIT_EDITOR", "true")]).await?;
    if out.ok {
        return Ok(());
    }
    Err(commit_failure(top, &out.stdout, &out.stderr).await)
}

// ---------------------------------------------------------------------------------------------
// Pull, amend and force push
// ---------------------------------------------------------------------------------------------

/// One commit in a list of what came in or what a force push replaces.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Commit {
    pub(crate) sha: String,
    pub(crate) subject: String,
    pub(crate) author: String,
}

async fn commits(top: &Path, range: &str) -> Result<(u64, Vec<Commit>)> {
    let count: u64 = git(top, &["rev-list", "--count", range])
        .await?
        .parse()
        .unwrap_or(0);
    let limit = MAX_LISTED_COMMITS.to_string();
    let listed = git(
        top,
        &["log", "-n", &limit, "--format=%h%x1f%s%x1f%an", range],
    )
    .await?;
    let list = listed
        .lines()
        .filter_map(|line| {
            let mut parts = line.split('\x1f');
            Some(Commit {
                sha: parts.next()?.to_owned(),
                subject: parts.next().unwrap_or("").to_owned(),
                author: parts.next().unwrap_or("").to_owned(),
            })
        })
        .collect();
    Ok((count, list))
}

/// What a pull brought in.
#[derive(Debug, Serialize)]
pub(crate) struct Pulled {
    pub(crate) message: String,
    /// `fast-forward`, `merge`, `rebase` or `up-to-date`.
    pub(crate) mode: &'static str,
    pub(crate) upstream: String,
    pub(crate) incoming_count: u64,
    pub(crate) incoming: Vec<Commit>,
    /// `git diff --shortstat` of what came in, such as "3 files changed, 10 insertions(+)".
    pub(crate) stat: String,
}

/// How the person's git settings ask `git pull` to combine work: `None` means unset.
async fn pull_setting(top: &Path, branch: &str) -> Option<String> {
    for key in [format!("branch.{branch}.rebase"), "pull.rebase".to_owned()] {
        if let Ok(value) = git(top, &["config", "--get", &key]).await
            && !value.is_empty()
        {
            return Some(value.to_ascii_lowercase());
        }
    }
    None
}

/// Pulls the tracked upstream, rebasing or merging as the person's git config says
/// (merging when nothing is set, as git always did). Stops and reports on conflicts.
pub(crate) async fn pull(workspace: &Path) -> Result<Pulled> {
    let top = top(workspace).await?;
    if let Some(op) = operation(&top).await? {
        return Err(ActionError::new(
            "in_progress",
            format!(
                "A {} is in progress. Continue or abort it before pulling.",
                operation_label(op)
            ),
        ));
    }
    let branch = current_branch(&top).await?;
    let (remote, merge) = wt::tracked_upstream(&top, &branch).await?;
    let upstream = format!(
        "{remote}/{}",
        merge.strip_prefix("refs/heads/").unwrap_or(&merge)
    );
    let before = git(&top, &["rev-parse", "HEAD"]).await?;
    let setting = pull_setting(&top, &branch).await;
    let (flag, rebasing) = match setting.as_deref() {
        Some("true" | "interactive" | "i") => ("--rebase=true", true),
        Some("merges" | "m" | "preserve" | "p") => ("--rebase=merges", true),
        _ => ("--no-rebase", false),
    };
    let out = raw(
        &top,
        &["pull", "--no-edit", flag],
        None,
        &[("GIT_EDITOR", "true"), ("GIT_SEQUENCE_EDITOR", "true")],
    )
    .await?;
    if !out.ok {
        let state = repo_state(&top).await?;
        if state.operation.is_some() && !state.conflicted.is_empty() {
            let files = state.conflicted.join(", ");
            let how = if rebasing { "rebase" } else { "merge" };
            return Err(conflict_error(
                state,
                format!(
                    "The pull from {upstream} stopped on conflicts in {files}. Resolve them, then press Continue, or Abort to undo the {how}."
                ),
            ));
        }
        let reason = out.last_error();
        let combined = out.combined();
        let hint = if combined.contains("would be overwritten")
            || combined.contains("unstaged changes")
            || combined.contains("uncommitted changes")
        {
            " Your uncommitted changes are in the way. Commit or stash them, then pull again."
        } else if combined.contains("Not possible to fast-forward")
            || combined.contains("divergent")
        {
            " Your branch and the remote both have new commits, and your git settings only allow fast-forward pulls (pull.ff=only). Set pull.rebase or pull.ff in git config, or merge in a terminal."
        } else if combined.contains("Could not read from remote")
            || combined.contains("unable to access")
        {
            " Check your network and your access to the remote, then pull again."
        } else {
            " Nothing was changed. Fix what it says, then pull again."
        };
        return Err(ActionError::new(
            "pull_failed",
            format!(
                "Could not pull from {upstream}: {}.{hint}",
                reason.trim_end().trim_end_matches('.')
            ),
        ));
    }
    let after = git(&top, &["rev-parse", "HEAD"]).await?;
    if after == before {
        return Ok(Pulled {
            message: format!("{branch} is already up to date with {upstream}."),
            mode: "up-to-date",
            upstream,
            incoming_count: 0,
            incoming: Vec::new(),
            stat: String::new(),
        });
    }
    let (incoming_count, incoming) = commits(&top, &format!("{before}..@{{u}}")).await?;
    let stat = git(&top, &["diff", "--shortstat", &before, &after])
        .await
        .unwrap_or_default();
    let fast_forward = succeeds(&top, &["merge-base", "--is-ancestor", &before, "@{u}"])
        .await
        .unwrap_or(false)
        && after == git(&top, &["rev-parse", "@{u}"]).await.unwrap_or_default();
    let mode = if fast_forward {
        "fast-forward"
    } else if rebasing {
        "rebase"
    } else {
        "merge"
    };
    let commits_text = plural(incoming_count, "commit", "commits");
    let how = match mode {
        "fast-forward" => "Fast-forwarded".to_owned(),
        "rebase" => "Your commits were rebased on top".to_owned(),
        _ => {
            if setting.is_none() {
                "Merged (your git config sets no pull.rebase, so Noyce merged as git does by default)".to_owned()
            } else {
                "Merged".to_owned()
            }
        }
    };
    let mut message = format!("Pulled {commits_text} from {upstream}. {how}.");
    if !stat.is_empty() {
        message.push_str(&format!(" {stat}."));
    }
    Ok(Pulled {
        message,
        mode,
        upstream,
        incoming_count,
        incoming,
        stat,
    })
}

/// Remote branches that already have the last commit.
async fn pushed_to(top: &Path) -> Result<Vec<String>> {
    let out = git(
        top,
        &[
            "branch",
            "-r",
            "--contains",
            "HEAD",
            "--format=%(refname:short)",
        ],
    )
    .await?;
    Ok(out
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.ends_with("/HEAD"))
        .map(str::to_owned)
        .collect())
}

/// Rewrites the last commit with the staged changes (or all changes) and an optional new
/// message. A commit already on a remote is refused unless `allow_pushed` is set.
pub(crate) async fn amend(
    workspace: &Path,
    message: Option<&str>,
    staged_only: bool,
    allow_pushed: bool,
) -> Result<String> {
    let top = top(workspace).await?;
    if !succeeds(&top, &["rev-parse", "--verify", "-q", "HEAD"]).await? {
        return Err(ActionError::new(
            "no_commits",
            "There is no commit to amend yet. Make a first commit instead.",
        ));
    }
    if let Some(op) = operation(&top).await? {
        return Err(ActionError::new(
            "in_progress",
            format!(
                "A {} is in progress. Continue or abort it before amending.",
                operation_label(op)
            ),
        ));
    }
    let remotes = pushed_to(&top).await?;
    if !remotes.is_empty() && !allow_pushed {
        return Err(ActionError::new(
            "amend_pushed",
            format!(
                "Your last commit is already on {}. Amending rewrites it, so the remote would then need a force push, which replaces the commit for anyone who already pulled it. Amend anyway, or make a new commit instead.",
                remotes.join(", ")
            ),
        )
        .with(json!({"remotes": remotes})));
    }
    if !staged_only {
        git(&top, &["add", "-A"]).await?;
    }
    let message = message.map(str::trim).filter(|m| !m.is_empty());
    let mut args = vec!["--amend", "-q"];
    match message {
        Some(text) => args.extend(["-m", text]),
        None => args.push("--no-edit"),
    }
    commit(&top, &args).await?;
    let sha = git(&top, &["rev-parse", "--short", "HEAD"]).await?;
    Ok(if remotes.is_empty() {
        format!("Amended the last commit. It is now {sha}.")
    } else {
        format!(
            "Amended the last commit. It is now {sha}. {} still has the old commit; use Force push to replace it.",
            remotes.join(", ")
        )
    })
}

/// What a force push would do, checked against a fresh fetch.
#[derive(Debug, Serialize)]
pub(crate) struct ForcePreview {
    pub(crate) branch: String,
    pub(crate) upstream: String,
    /// The remote commit the push is allowed to replace. Sent back with the push.
    pub(crate) expected: String,
    pub(crate) local: String,
    /// Commits on the remote that the push removes from the branch.
    pub(crate) replaced_count: u64,
    pub(crate) replaced: Vec<Commit>,
    /// Local commits the push adds.
    pub(crate) adding_count: u64,
}

async fn fetched_upstream(top: &Path) -> Result<(String, String, String, String)> {
    let branch = current_branch(top).await?;
    let (remote, merge) = wt::tracked_upstream(top, &branch).await?;
    let upstream = format!(
        "{remote}/{}",
        merge.strip_prefix("refs/heads/").unwrap_or(&merge)
    );
    let out = raw(top, &["fetch", "--quiet", &remote], None, &[]).await?;
    if !out.ok {
        return Err(ActionError::new(
            "fetch_failed",
            format!(
                "Could not check {remote}: {}. Nothing was pushed. Check your network and access to {remote}, then try again.",
                out.last_error()
            ),
        ));
    }
    Ok((branch, remote, merge, upstream))
}

/// Fetches, then reports what a force push would replace on the remote.
pub(crate) async fn force_push_preview(workspace: &Path) -> Result<ForcePreview> {
    let top = top(workspace).await?;
    let (branch, _remote, _merge, upstream) = fetched_upstream(&top).await?;
    let expected = git(&top, &["rev-parse", "--verify", "-q", "@{u}"])
        .await
        .map_err(|_| {
            ActionError::new(
                "no_upstream",
                format!("{upstream} does not exist on the remote any more. Use Push to publish {branch} again."),
            )
        })?;
    let local = git(&top, &["rev-parse", "HEAD"]).await?;
    let (replaced_count, replaced) = commits(&top, "HEAD..@{u}").await?;
    let adding_count = git(&top, &["rev-list", "--count", "@{u}..HEAD"])
        .await?
        .parse()
        .unwrap_or(0);
    Ok(ForcePreview {
        branch,
        upstream,
        expected,
        local,
        replaced_count,
        replaced,
        adding_count,
    })
}

/// Force pushes the branch, but only if the remote still points at `expected` (the commit the
/// person saw in the preview). Anything pushed since then is never overwritten.
pub(crate) async fn force_push(workspace: &Path, expected: &str) -> Result<String> {
    let expected = expected.trim();
    if !(expected.len() == 40 || expected.len() == 64)
        || !expected.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(ActionError::new(
            "invalid_expected",
            "Check the remote again before force pushing: Noyce needs to know which remote commit you agreed to replace.",
        ));
    }
    let top = top(workspace).await?;
    let branch = current_branch(&top).await?;
    let (remote, merge) = wt::tracked_upstream(&top, &branch).await?;
    let upstream = format!(
        "{remote}/{}",
        merge.strip_prefix("refs/heads/").unwrap_or(&merge)
    );
    let lease = format!("--force-with-lease={merge}:{expected}");
    let refspec = format!("HEAD:{merge}");
    let out = raw(
        &top,
        &["push", "--porcelain", &lease, &remote, &refspec],
        None,
        &[],
    )
    .await?;
    if !out.ok {
        let combined = out.combined();
        if combined.contains("stale info")
            || combined.contains("fetch first")
            || combined.contains("[rejected]")
        {
            return Err(ActionError::new(
                "lease_refused",
                format!(
                    "{upstream} has changed since you checked it, so nothing was overwritten. Someone else may have pushed. Pull to see their commits, then decide again."
                ),
            ));
        }
        return Err(ActionError::new(
            "push_failed",
            format!(
                "Force push to {upstream} failed: {}. Nothing was overwritten. Check your access to {remote}, then try again.",
                out.last_error()
            ),
        ));
    }
    Ok(format!(
        "Force pushed {branch}. {upstream} now matches your local branch."
    ))
}

// ---------------------------------------------------------------------------------------------
// Request surface
// ---------------------------------------------------------------------------------------------

/// The request kinds this module answers.
pub(crate) const KINDS: [&str; 11] = [
    "git_file_diff",
    "git_apply_selection",
    "git_discard_file",
    "git_pull",
    "git_amend",
    "git_force_push_preview",
    "git_force_push",
    "git_repo_state",
    "git_conflict_details",
    "git_continue",
    "git_abort",
];

fn picks_from(request: &Value) -> Vec<Pick> {
    request
        .get("hunks")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let hunk = usize::try_from(item.get("index")?.as_u64()?).ok()?;
                    let lines = item.get("lines").and_then(Value::as_array).map(|lines| {
                        lines
                            .iter()
                            .filter_map(|n| n.as_u64().and_then(|n| usize::try_from(n).ok()))
                            .collect()
                    });
                    Some(Pick { hunk, lines })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn ack(id: &str, kind: &str, message: String) -> Value {
    json!({"type": "git_action_ack", "session_id": id, "action": kind, "ok": true, "message": message})
}

/// Answers one Git pane request for the repository at `workspace`.
pub(crate) async fn command(workspace: &Path, id: &str, kind: &str, request: &Value) -> Value {
    let text = |key: &str| request.get(key).and_then(Value::as_str).unwrap_or("");
    let flag = |key: &str| request.get(key).and_then(Value::as_bool).unwrap_or(false);
    let result: Result<Value> = match kind {
        "git_file_diff" => file_diffs(workspace, text("path")).await.map(|diffs| {
            json!({"type": "git_file_diff", "session_id": id, "diff": diffs})
        }),
        "git_apply_selection" => match Target::parse(text("target")) {
            Some(target) => apply_selection(
                workspace,
                text("path"),
                target,
                text("revision"),
                &picks_from(request),
            )
            .await
            .map(|message| ack(id, kind, message)),
            None => Err(ActionError::new(
                "invalid_target",
                "Choose stage, unstage or discard.",
            )),
        },
        "git_discard_file" => {
            let old = request.get("old_path").and_then(Value::as_str);
            discard_file(workspace, text("path"), old)
                .await
                .map(|message| ack(id, kind, message))
        }
        "git_pull" => pull(workspace).await.map(|pulled| {
            json!({"type": "git_pull_result", "session_id": id, "ok": true, "message": pulled.message, "pull": pulled})
        }),
        "git_amend" => {
            let message = request.get("message").and_then(Value::as_str);
            amend(workspace, message, flag("staged_only"), flag("allow_pushed"))
                .await
                .map(|message| ack(id, kind, message))
        }
        "git_force_push_preview" => force_push_preview(workspace).await.map(|preview| {
            json!({"type": "git_force_push_preview", "session_id": id, "preview": preview})
        }),
        "git_force_push" => force_push(workspace, text("expected"))
            .await
            .map(|message| ack(id, kind, message)),
        "git_repo_state" => repo_state(workspace).await.map(|state| {
            json!({"type": "git_repo_state", "session_id": id, "state": state})
        }),
        "git_conflict_details" => conflict_excerpts(workspace).await.map(|files| {
            json!({"type": "git_conflict_details", "session_id": id, "files": files})
        }),
        "git_continue" => continue_operation(workspace)
            .await
            .map(|message| ack(id, kind, message)),
        "git_abort" => abort_operation(workspace)
            .await
            .map(|message| ack(id, kind, message)),
        _ => Err(ActionError::new("unknown", "Unknown Git request.")),
    };
    result.unwrap_or_else(|error| error.reply())
}

#[cfg(test)]
#[path = "git_actions_tests.rs"]
mod tests;

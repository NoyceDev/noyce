//! Reading git's own output into a file list, the way a git client shows it: pure parsing, no I/O.
//!
//! The daemon runs git; this module turns `git status --porcelain=v1 -z --branch` and a unified
//! diff into what the Changes list shows (state, staged or not, line counts, branch).

use serde::Serialize;

/// Where the checked-out branch stands.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct BranchInfo {
    /// Branch name, or `None` for a detached HEAD.
    pub name: Option<String>,
    /// The branch it tracks, when it tracks one.
    pub upstream: Option<String>,
    /// Commits not yet pushed.
    pub ahead: u32,
    /// Commits not yet pulled.
    pub behind: u32,
}

/// One line of `git status`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusEntry {
    /// Path relative to the repository root, with `/` separators.
    pub path: String,
    /// Where a renamed file came from.
    pub old_path: Option<String>,
    /// Index column (`X`): the staged state.
    pub index: char,
    /// Working tree column (`Y`): the unstaged state.
    pub worktree: char,
}

impl StatusEntry {
    /// `true` for a file git does not track yet.
    #[must_use]
    pub fn untracked(&self) -> bool {
        self.index == '?' && self.worktree == '?'
    }

    /// `true` when part of the change is staged.
    #[must_use]
    pub fn staged(&self) -> bool {
        !matches!(self.index, ' ' | '?' | '!')
    }

    /// `true` when part of the change is not staged (including a new, untracked file).
    #[must_use]
    pub fn unstaged(&self) -> bool {
        !matches!(self.worktree, ' ' | '!')
    }

    /// The file's state in words a Changes list uses.
    #[must_use]
    pub fn state(&self) -> &'static str {
        let (x, y) = (self.index, self.worktree);
        if self.untracked() {
            "untracked"
        } else if x == 'U' || y == 'U' || (x == 'A' && y == 'A') || (x == 'D' && y == 'D') {
            "conflicted"
        } else if x == 'R' || y == 'R' {
            "renamed"
        } else if x == 'C' || y == 'C' {
            "copied"
        } else if x == 'D' || y == 'D' {
            "deleted"
        } else if x == 'A' {
            "added"
        } else {
            "modified"
        }
    }
}

/// Added and removed lines for one file of a diff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileCount {
    /// The file's path (the new name for a rename).
    pub path: String,
    /// Lines added.
    pub added: u32,
    /// Lines removed.
    pub removed: u32,
    /// `true` for a binary file, which has no line counts.
    pub binary: bool,
}

/// Parses `git status --porcelain=v1 -z --branch` (fields separated by NUL).
#[must_use]
pub fn parse_status(raw: &str) -> (Option<BranchInfo>, Vec<StatusEntry>) {
    let mut branch = None;
    let mut entries = Vec::new();
    let mut fields = raw.split('\0').filter(|field| !field.is_empty());
    while let Some(field) = fields.next() {
        if let Some(header) = field.strip_prefix("## ") {
            branch = Some(parse_branch(header));
            continue;
        }
        let mut chars = field.chars();
        let (Some(index), Some(worktree), Some(' ')) = (chars.next(), chars.next(), chars.next())
        else {
            continue;
        };
        let path = chars.as_str().to_owned();
        // With -z a rename or copy is followed by its original name as the next field.
        let old_path = if matches!(index, 'R' | 'C') || matches!(worktree, 'R' | 'C') {
            fields.next().map(str::to_owned)
        } else {
            None
        };
        entries.push(StatusEntry {
            path,
            old_path,
            index,
            worktree,
        });
    }
    (branch, entries)
}

fn parse_branch(header: &str) -> BranchInfo {
    if let Some(initial) = header.strip_prefix("No commits yet on ") {
        return BranchInfo {
            name: Some(initial.to_owned()),
            ..BranchInfo::default()
        };
    }
    if header.starts_with("HEAD (no branch)") {
        return BranchInfo::default();
    }
    let (names, tracking) = header
        .split_once(" [")
        .map_or((header, ""), |(names, rest)| {
            (names, rest.trim_end_matches(']'))
        });
    let (name, upstream) = names
        .split_once("...")
        .map_or((names, None), |(name, upstream)| (name, Some(upstream)));
    let mut info = BranchInfo {
        name: Some(name.to_owned()),
        upstream: upstream.map(str::to_owned),
        ..BranchInfo::default()
    };
    for part in tracking.split(", ") {
        if let Some(count) = part.strip_prefix("ahead ") {
            info.ahead = count.parse().unwrap_or(0);
        } else if let Some(count) = part.strip_prefix("behind ") {
            info.behind = count.parse().unwrap_or(0);
        }
    }
    info
}

/// Counts added and removed lines per file in a unified diff.
#[must_use]
pub fn per_file_counts(diff: &str) -> Vec<FileCount> {
    let mut files: Vec<FileCount> = Vec::new();
    let mut in_hunk = false;
    for line in diff.lines() {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            in_hunk = false;
            // "a/old b/new": the new name follows the last " b/".
            let path = rest
                .rsplit_once(" b/")
                .map_or(rest, |(_, new)| new)
                .to_owned();
            files.push(FileCount {
                path,
                added: 0,
                removed: 0,
                binary: false,
            });
            continue;
        }
        let Some(file) = files.last_mut() else {
            continue;
        };
        if line.starts_with("@@") {
            in_hunk = true;
        } else if line.starts_with("Binary files ") || line.starts_with("GIT binary patch") {
            file.binary = true;
        } else if in_hunk {
            if line.starts_with('+') {
                file.added += 1;
            } else if line.starts_with('-') {
                file.removed += 1;
            }
        }
    }
    files
}

/// A unified diff that shows a whole new file as added, for files git has not tracked yet.
/// `None` for a file that is not text.
#[must_use]
pub fn new_file_diff(path: &str, bytes: &[u8]) -> Option<String> {
    if bytes.contains(&0) {
        return None;
    }
    let text = String::from_utf8_lossy(bytes);
    let lines: Vec<&str> = text.lines().collect();
    let mut out = format!(
        "diff --git a/{path} b/{path}\nnew file mode 100644\n--- /dev/null\n+++ b/{path}\n"
    );
    if lines.is_empty() {
        return Some(out);
    }
    out.push_str(&format!("@@ -0,0 +1,{} @@\n", lines.len()));
    for line in &lines {
        out.push('+');
        out.push_str(line);
        out.push('\n');
    }
    if !text.ends_with('\n') {
        out.push_str("\\ No newline at end of file\n");
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_lists_staged_unstaged_untracked_and_renamed_files() {
        let raw = "## main...origin/main [ahead 2, behind 1]\0M  staged.rs\0 M edited.rs\0MM both.rs\0A  new.rs\0 D gone.rs\0R  renamed.rs\0old name.rs\0?? scratch.txt\0UU clash.rs\0";
        let (branch, entries) = parse_status(raw);
        let branch = branch.expect("branch");
        assert_eq!(branch.name.as_deref(), Some("main"));
        assert_eq!(branch.upstream.as_deref(), Some("origin/main"));
        assert_eq!((branch.ahead, branch.behind), (2, 1));
        let by = |path: &str| entries.iter().find(|e| e.path == path).expect(path);
        assert_eq!(
            (
                by("staged.rs").state(),
                by("staged.rs").staged(),
                by("staged.rs").unstaged()
            ),
            ("modified", true, false)
        );
        assert_eq!(
            (by("edited.rs").staged(), by("edited.rs").unstaged()),
            (false, true)
        );
        assert_eq!(
            (by("both.rs").staged(), by("both.rs").unstaged()),
            (true, true)
        );
        assert_eq!(by("new.rs").state(), "added");
        assert_eq!(by("gone.rs").state(), "deleted");
        assert_eq!(by("renamed.rs").state(), "renamed");
        assert_eq!(by("renamed.rs").old_path.as_deref(), Some("old name.rs"));
        assert_eq!(
            (by("scratch.txt").state(), by("scratch.txt").unstaged()),
            ("untracked", true)
        );
        assert_eq!(by("clash.rs").state(), "conflicted");
        assert_eq!(
            entries.len(),
            8,
            "the rename's old name is not an entry of its own"
        );
    }

    #[test]
    fn branch_headers_cover_detached_new_and_untracked_branches() {
        assert_eq!(
            parse_status("## HEAD (no branch)\0").0.expect("b").name,
            None
        );
        assert_eq!(
            parse_status("## No commits yet on trunk\0")
                .0
                .expect("b")
                .name
                .as_deref(),
            Some("trunk")
        );
        let local = parse_status("## feature\0").0.expect("b");
        assert_eq!(
            (local.name.as_deref(), local.upstream, local.ahead),
            (Some("feature"), None, 0)
        );
    }

    #[test]
    fn diff_counts_lines_per_file_and_flags_binary() {
        let diff = "diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1,2 +1,3 @@\n-old\n+new\n+more\n context\ndiff --git a/img.png b/img.png\nBinary files a/img.png and b/img.png differ\ndiff --git a/old.rs b/moved/new.rs\nsimilarity index 90%\nrename from old.rs\nrename to moved/new.rs\n@@ -1 +1 @@\n-x\n+y\n";
        let counts = per_file_counts(diff);
        assert_eq!(counts.len(), 3);
        assert_eq!(
            (counts[0].path.as_str(), counts[0].added, counts[0].removed),
            ("a.rs", 2, 1)
        );
        assert!(counts[1].binary);
        assert_eq!(
            (counts[2].path.as_str(), counts[2].added, counts[2].removed),
            ("moved/new.rs", 1, 1)
        );
    }

    #[test]
    fn an_untracked_text_file_becomes_an_all_added_diff_and_a_binary_one_does_not() {
        let diff = new_file_diff("notes.md", b"one\ntwo").expect("text");
        let counts = per_file_counts(&diff);
        assert_eq!(
            (counts[0].path.as_str(), counts[0].added, counts[0].removed),
            ("notes.md", 2, 0)
        );
        assert!(diff.contains("\\ No newline at end of file"));
        assert!(new_file_diff("a.bin", &[1, 0, 2]).is_none());
        assert_eq!(
            per_file_counts(&new_file_diff("empty.txt", b"").expect("empty"))[0].added,
            0
        );
    }
}

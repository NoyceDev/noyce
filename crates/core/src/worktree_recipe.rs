//! Pure worktree setup recipe parsing, path validation, and consent hashing.
//!
//! Supports `.noyce/worktree.yaml` and `.worktreeinclude` without external YAML dependencies.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

/// Errors returned when parsing or validating a worktree setup recipe.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum RecipeError {
    /// A line in `.noyce/worktree.yaml` could not be understood.
    #[error("Line {line}: {message}")]
    Syntax {
        /// 1-based line number in the recipe file.
        line: usize,
        /// Plain-English explanation of what is wrong.
        message: String,
    },
    /// A path in `copy` or `.worktreeinclude` escapes the repository or targets `.git`.
    #[error("Unsafe copy path \"{path}\": {reason}")]
    UnsafePath {
        /// The rejected path string.
        path: String,
        /// Plain-English explanation of why it was rejected.
        reason: String,
    },
}

/// Parsed per-repository worktree setup recipe.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeRecipe {
    /// Relative paths (files or directories) to copy from the main checkout.
    #[serde(default)]
    pub copy: Vec<String>,
    /// Shell commands to run inside the new worktree root.
    #[serde(default)]
    pub setup: Vec<String>,
    /// Default console tabs/panes to open (e.g. `terminal`, `files`, `changes`, `overview`, or `file:<path>`).
    #[serde(default)]
    pub tabs: Vec<String>,
}

impl WorktreeRecipe {
    /// Returns `true` when the recipe has no copy paths, setup commands, or default tabs.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.copy.is_empty() && self.setup.is_empty() && self.tabs.is_empty()
    }

    /// Returns `true` when the recipe declares repo-provided setup commands that require consent.
    #[must_use]
    pub fn requires_consent(&self) -> bool {
        !self.setup.is_empty()
    }
}

/// Computes a deterministic SHA-256 hex digest over the canonical recipe contents.
///
/// Any change to `copy`, `setup`, or `tabs` produces a different hash, invalidating
/// previously stored repo-wide consent.
#[must_use]
pub fn consent_hash(recipe: &WorktreeRecipe) -> String {
    let mut hasher = Sha256::new();
    // Length-prefixed fields so a command containing a newline can never hash like two commands.
    // The label keeps its Gnomcode-era text: changing it would void every repo approval made before the rename.
    hasher.update(b"gnomcode-worktree-recipe-v2\n");
    for (label, items) in [
        ("copy", &recipe.copy),
        ("setup", &recipe.setup),
        ("tabs", &recipe.tabs),
    ] {
        hasher.update(label.as_bytes());
        hasher.update((items.len() as u64).to_le_bytes());
        for item in items {
            hasher.update((item.len() as u64).to_le_bytes());
            hasher.update(item.as_bytes());
        }
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}

/// Validates and normalizes a relative path for `copy` / `.worktreeinclude`.
///
/// Rejects absolute paths, drive prefixes, `..` traversal, `.git` entries, and NUL bytes.
pub fn validate_relative_path(raw: &str) -> Result<String, RecipeError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(RecipeError::UnsafePath {
            path: raw.to_owned(),
            reason: "path cannot be empty".to_owned(),
        });
    }
    if trimmed.contains('\0') {
        return Err(RecipeError::UnsafePath {
            path: raw.to_owned(),
            reason: "path contains a NUL byte".to_owned(),
        });
    }
    if trimmed.starts_with('/') || trimmed.starts_with('\\') {
        return Err(RecipeError::UnsafePath {
            path: raw.to_owned(),
            reason: "path must be relative to the repository root".to_owned(),
        });
    }
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(RecipeError::UnsafePath {
            path: raw.to_owned(),
            reason: "path cannot include a drive prefix".to_owned(),
        });
    }

    let normalized = trimmed.replace('\\', "/");
    let mut parts = Vec::new();
    for segment in normalized.split('/') {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." {
            return Err(RecipeError::UnsafePath {
                path: raw.to_owned(),
                reason: "path cannot traverse outside the repository with '..'".to_owned(),
            });
        }
        if segment.eq_ignore_ascii_case(".git") && parts.is_empty() {
            return Err(RecipeError::UnsafePath {
                path: raw.to_owned(),
                reason: "copying '.git' metadata is not allowed".to_owned(),
            });
        }
        parts.push(segment);
    }

    if parts.is_empty() {
        return Err(RecipeError::UnsafePath {
            path: raw.to_owned(),
            reason: "path cannot point to the repository root itself".to_owned(),
        });
    }

    Ok(parts.join("/"))
}

/// Parses a `.worktreeinclude` file (one relative path per line, `#` comments ignored).
pub fn parse_worktreeinclude(input: &str) -> Result<Vec<String>, RecipeError> {
    let mut paths = Vec::new();
    for raw_line in input.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let normalized = validate_relative_path(line)?;
        if !paths.contains(&normalized) {
            paths.push(normalized);
        }
    }
    Ok(paths)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Copy,
    Setup,
    Tabs,
}

fn strip_comment(line: &str) -> &str {
    let mut in_single = false;
    let mut in_double = false;
    let mut prev_escape = false;
    for (idx, ch) in line.char_indices() {
        if prev_escape {
            prev_escape = false;
            continue;
        }
        if ch == '\\' && in_double {
            prev_escape = true;
            continue;
        }
        if ch == '\'' && !in_double {
            in_single = !in_single;
        } else if ch == '"' && !in_single {
            in_double = !in_double;
        } else if ch == '#'
            && !in_single
            && !in_double
            && (idx == 0 || line[..idx].ends_with(char::is_whitespace))
        {
            return &line[..idx];
        }
    }
    line
}

fn unquote(raw: &str) -> String {
    let s = raw.trim();
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        let inner = &s[1..s.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                    None => out.push('\\'),
                }
            } else {
                out.push(c);
            }
        }
        return out;
    }
    if s.len() >= 2 && s.starts_with('\'') && s.ends_with('\'') {
        return s[1..s.len() - 1].replace("''", "'");
    }
    s.to_owned()
}

fn parse_inline_list(value: &str) -> Option<Vec<String>> {
    let trimmed = value.trim();
    if !trimmed.starts_with('[') || !trimmed.ends_with(']') {
        return None;
    }
    let inner = trimmed[1..trimmed.len() - 1].trim();
    if inner.is_empty() {
        return Some(Vec::new());
    }
    let mut items = Vec::new();
    let mut current = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut prev_escape = false;
    for ch in inner.chars() {
        if prev_escape {
            current.push(ch);
            prev_escape = false;
            continue;
        }
        if ch == '\\' && in_double {
            current.push(ch);
            prev_escape = true;
            continue;
        }
        if ch == '\'' && !in_double {
            in_single = !in_single;
            current.push(ch);
        } else if ch == '"' && !in_single {
            in_double = !in_double;
            current.push(ch);
        } else if ch == ',' && !in_single && !in_double {
            let item = unquote(&current);
            if !item.is_empty() {
                items.push(item);
            }
            current.clear();
        } else {
            current.push(ch);
        }
    }
    let last = unquote(&current);
    if !last.is_empty() {
        items.push(last);
    }
    Some(items)
}

fn push_item(
    recipe: &mut WorktreeRecipe,
    section: Section,
    raw: String,
) -> Result<(), RecipeError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    match section {
        Section::Copy => {
            let normalized = validate_relative_path(trimmed)?;
            if !recipe.copy.contains(&normalized) {
                recipe.copy.push(normalized);
            }
        }
        Section::Setup => {
            let cmd = trimmed.to_owned();
            if !recipe.setup.contains(&cmd) {
                recipe.setup.push(cmd);
            }
        }
        Section::Tabs => {
            let tab = trimmed.to_owned();
            if !recipe.tabs.contains(&tab) {
                recipe.tabs.push(tab);
            }
        }
    }
    Ok(())
}

/// Parses `.noyce/worktree.yaml` into a [`WorktreeRecipe`].
pub fn parse_yaml(input: &str) -> Result<WorktreeRecipe, RecipeError> {
    let mut recipe = WorktreeRecipe::default();
    let mut current_section: Option<Section> = None;

    for (idx, raw_line) in input.lines().enumerate() {
        let line_no = idx + 1;
        let without_comment = strip_comment(raw_line);
        let trimmed = without_comment.trim();
        if trimmed.is_empty() {
            continue;
        }

        if let Some(rest) = trimmed.strip_prefix('-')
            && (rest.is_empty() || rest.starts_with(char::is_whitespace))
        {
            let Some(section) = current_section else {
                return Err(RecipeError::Syntax {
                    line: line_no,
                    message: "list item appears before any section (copy, setup, or tabs)"
                        .to_owned(),
                });
            };
            let value = unquote(rest);
            push_item(&mut recipe, section, value)?;
            continue;
        }

        if let Some((key, value)) = trimmed.split_once(':') {
            let key = key.trim();
            let section = match key {
                "copy" => Section::Copy,
                "setup" => Section::Setup,
                "tabs" => Section::Tabs,
                other => {
                    return Err(RecipeError::Syntax {
                        line: line_no,
                        message: format!("unknown key \"{other}\" (expected copy, setup, or tabs)"),
                    });
                }
            };
            current_section = Some(section);
            let value = value.trim();
            if !value.is_empty() {
                if let Some(items) = parse_inline_list(value) {
                    for item in items {
                        push_item(&mut recipe, section, item)?;
                    }
                } else {
                    return Err(RecipeError::Syntax {
                        line: line_no,
                        message: format!(
                            "\"{key}\" must be a list (either inline [a, b] or indented '- item' lines)"
                        ),
                    });
                }
            }
            continue;
        }

        return Err(RecipeError::Syntax {
            line: line_no,
            message: "expected a section key (copy:, setup:, tabs:) or a '- item' entry".to_owned(),
        });
    }

    Ok(recipe)
}

/// Merges an optional `.noyce/worktree.yaml` recipe with paths from `.worktreeinclude`.
#[must_use]
pub fn merge_recipes(yaml: Option<WorktreeRecipe>, include_paths: Vec<String>) -> WorktreeRecipe {
    let mut recipe = yaml.unwrap_or_default();
    for path in include_paths {
        if !recipe.copy.contains(&path) {
            recipe.copy.push(path);
        }
    }
    recipe
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_full_yaml_recipe_with_comments_and_crlf() {
        let yaml = "\
# Worktree setup\r\n\
copy:\r\n\
  - .env\r\n\
  - config/local.json # local overrides\r\n\
setup:\r\n\
  - \"npm ci\"\r\n\
  - 'echo \"hello # world\"'\r\n\
tabs:\r\n\
  - terminal\r\n\
  - changes\r\n\
  - file:README.md\r\n";

        let recipe = parse_yaml(yaml).expect("valid yaml");
        assert_eq!(recipe.copy, vec![".env", "config/local.json"]);
        assert_eq!(recipe.setup, vec!["npm ci", "echo \"hello # world\""]);
        assert_eq!(recipe.tabs, vec!["terminal", "changes", "file:README.md"]);
        assert!(recipe.requires_consent());
    }

    #[test]
    fn parses_inline_lists_and_empty_lists() {
        let yaml = "copy: [.env, .env.local]\nsetup: []\ntabs: [terminal, files]\n";
        let recipe = parse_yaml(yaml).expect("valid inline yaml");
        assert_eq!(recipe.copy, vec![".env", ".env.local"]);
        assert!(recipe.setup.is_empty());
        assert!(!recipe.requires_consent());
        assert_eq!(recipe.tabs, vec!["terminal", "files"]);
    }

    #[test]
    fn parses_worktreeinclude_and_merges_without_duplicates() {
        let include = "# ignored files\n.env\n./.env.local\n.env\n";
        let paths = parse_worktreeinclude(include).expect("valid worktreeinclude");
        assert_eq!(paths, vec![".env", ".env.local"]);

        let yaml = parse_yaml("copy:\n  - .env\ntabs:\n  - terminal\n").expect("valid");
        let merged = merge_recipes(Some(yaml), paths);
        assert_eq!(merged.copy, vec![".env", ".env.local"]);
        assert_eq!(merged.tabs, vec!["terminal"]);
    }

    #[test]
    fn rejects_unsafe_copy_paths() {
        for bad in [
            "../secret.env",
            "a/../../outside",
            "/etc/passwd",
            "\\Windows\\System32",
            "C:\\secrets\\.env",
            ".git/config",
            ".git",
            ".",
            "",
        ] {
            let err = validate_relative_path(bad).expect_err(&format!("should reject {bad}"));
            assert!(matches!(err, RecipeError::UnsafePath { .. }));
        }
    }

    #[test]
    fn consent_hash_is_deterministic_and_sensitive_to_changes() {
        let r1 = parse_yaml("copy:\n  - .env\nsetup:\n  - npm ci\ntabs:\n  - terminal\n")
            .expect("valid");
        let r2 = parse_yaml("copy: [.env]\nsetup: [npm ci]\ntabs: [terminal]\n").expect("valid");
        assert_eq!(consent_hash(&r1), consent_hash(&r2));
        assert_eq!(consent_hash(&r1).len(), 64);

        let r3 = parse_yaml("copy:\n  - .env\nsetup:\n  - npm install\ntabs:\n  - terminal\n")
            .expect("valid");
        assert_ne!(consent_hash(&r1), consent_hash(&r3));
    }

    #[test]
    fn consent_hash_distinguishes_newline_in_command_from_two_commands() {
        let one = WorktreeRecipe {
            copy: vec![],
            setup: vec!["a\nb".to_owned()],
            tabs: vec![],
        };
        let two = WorktreeRecipe {
            copy: vec![],
            setup: vec!["a".to_owned(), "b".to_owned()],
            tabs: vec![],
        };
        assert_ne!(consent_hash(&one), consent_hash(&two));
    }

    #[test]
    fn rejects_unknown_yaml_key() {
        let err = parse_yaml("unknown:\n  - foo\n").expect_err("should reject unknown key");
        assert!(matches!(err, RecipeError::Syntax { line: 1, .. }));
    }
}

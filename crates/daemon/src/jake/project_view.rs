//! What Jake reads of a project before he puts work more clearly, so that his wording names what
//! is really there.

use super::memory;
use crate::api::git_output;
use noyce_core::redact::redact_chat_content;
use std::cmp::Reverse;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Most words of the work that are looked for.
const MOST_WORDS: usize = 10;
/// Most files named, and how many of them are quoted.
const MOST_FILES: usize = 12;
const MOST_QUOTED: usize = 5;
/// Characters of the project's own rules, of what is remembered, and of the matches.
const RULES: usize = 1_800;
const REMEMBERED: usize = 1_200;
const MATCHES: usize = 2_600;
/// A line longer than this is generated, not written.
const LONG_LINE: usize = 300;
/// How long what he read counts.
const FRESH: Duration = Duration::from_secs(30 * 60);

/// Which work he has read the project for, and when.
static READ: LazyLock<Mutex<HashMap<String, Instant>>> = LazyLock::new(Mutex::default);

/// Notes that he now has the project in view for `work`.
pub(super) fn mark(work: &str) {
    let mut all = READ.lock().unwrap_or_else(PoisonError::into_inner);
    all.retain(|_, at| at.elapsed() < FRESH);
    all.insert(work.to_owned(), Instant::now());
}

/// Whether he read the project for `work` a short time ago.
pub(super) fn has_read(work: &str) -> bool {
    let all = READ.lock().unwrap_or_else(PoisonError::into_inner);
    all.get(work).is_some_and(|at| at.elapsed() < FRESH)
}

/// The words worth looking for, each once, longest first.
fn words(work: &str) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    for word in work.split(|c: char| !c.is_alphanumeric() && c != '_') {
        let word = word.to_lowercase();
        // Letters outside ASCII carry more each: two can be a word.
        if (word.chars().count() > 3 || (!word.is_ascii() && word.chars().count() > 1))
            && !all.contains(&word)
        {
            all.push(word);
        }
    }
    all.sort_by_key(|it| Reverse(it.chars().count()));
    all.truncate(MOST_WORDS);
    all
}

/// The files the words point to, best first. A word that few files have says more than one that
/// is everywhere, and a name says more than a mention.
fn ranked(paths: &[&str], words: &[String], found: &[Vec<String>]) -> Vec<String> {
    let mut points: HashMap<&str, f64> = HashMap::new();
    for (word, files) in words.iter().zip(found) {
        let named: Vec<&str> = paths
            .iter()
            .copied()
            .filter(|it| it.to_lowercase().contains(word.as_str()))
            .collect();
        for (files, worth) in [
            (files.iter().map(String::as_str).collect(), 1.0),
            (named, 3.0),
        ] {
            let files: Vec<&str> = files;
            #[allow(clippy::cast_precision_loss)]
            let each = worth / files.len().max(1) as f64;
            for file in files {
                *points.entry(file).or_default() += each;
            }
        }
    }
    let mut all: Vec<(&str, f64)> = points.into_iter().filter(|it| !private(it.0)).collect();
    all.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(b.0)));
    all.into_iter().map(|it| it.0.to_owned()).collect()
}

/// Files that hold keys. They are never quoted, also when somebody committed one.
fn private(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_lowercase();
    name.starts_with(".env")
        || [".pem", ".key", ".p12", ".pfx", ".jks"]
            .iter()
            .any(|end| name.ends_with(end))
}

fn cut(text: &str, most: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= most {
        return text.to_owned();
    }
    let start: String = text.chars().take(most).collect();
    format!("{start}\n[Shortened.]")
}

/// What the project in `folder` says about `work`. Nothing when it is no Git project here.
pub(super) async fn read(folder: &Path, id: &str, work: &str) -> Option<String> {
    let git = async |args: Vec<String>| {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        git_output(folder, &args).await.ok().map(|it| it.0)
    };
    let ask = |args: &[&str]| git(args.iter().map(|&it| it.to_owned()).collect());
    let words = words(work);
    let look = words
        .iter()
        .map(|word| ask(&["grep", "-lIiF", "--untracked", "-e", word]));
    let (paths, rules, log, found) = tokio::join!(
        ask(&["ls-files"]),
        async {
            for name in ["AGENTS.md", "CLAUDE.md", "README.md"] {
                let text = ask(&["show", &format!("HEAD:./{name}")]).await;
                if let Some(text) = text.filter(|it| !it.trim().is_empty()) {
                    return Some((name, text));
                }
            }
            None
        },
        ask(&["log", "-8", "--format=%s"]),
        futures_util::future::join_all(look),
    );
    let paths = paths?;
    let paths: Vec<&str> = paths.lines().collect();
    let found: Vec<Vec<String>> = found
        .into_iter()
        .map(|it| it.unwrap_or_default().lines().map(str::to_owned).collect())
        .collect();
    let files = ranked(&paths, &words, &found);
    let mut quotes = String::new();
    let mut quoted = 0;
    for file in files.iter().take(MOST_FILES) {
        if quoted == MOST_QUOTED {
            break;
        }
        let mut args = vec!["grep", "-nhIiF", "--untracked"];
        for word in &words {
            args.extend(["-e", word]);
        }
        args.extend(["--", file]);
        let hits = ask(&args).await.unwrap_or_default();
        let lines: Vec<&str> = hits
            .lines()
            .filter(|it| it.len() <= LONG_LINE)
            .take(4)
            .collect();
        if !lines.is_empty() {
            quoted += 1;
            quotes.push_str(&format!("{file}\n  {}\n", lines.join("\n  ")));
        }
    }
    let mut out = String::new();
    let mut add = |title: &str, text: &str, most: usize| {
        if !text.trim().is_empty() {
            out.push_str(&format!("\n\n[{title}]\n{}", cut(text, most)));
        }
    };
    if let Some((name, text)) = rules {
        add(name, &text, RULES);
    }
    add("remembered", &memory::project_digest(id), REMEMBERED);
    let named: Vec<&str> = files.iter().take(MOST_FILES).map(String::as_str).collect();
    add("files that fit the words", &named.join("\n"), 1_000);
    add("lines in them", &quotes, MATCHES);
    add("newest commits", &log.unwrap_or_default(), 700);
    Some(redact_chat_content(out.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rare_words_and_names_decide_which_files_fit() {
        let words = words("Fix the export, the export button is slow");
        assert_eq!(words, ["export", "button", "slow"]);
        let paths = ["src/export.rs", "src/ui.rs", "a.rs", "b.rs", ".env.export"];
        let some = |all: &[&str]| all.iter().map(|&it| it.to_owned()).collect::<Vec<_>>();
        let found = [
            some(&["src/ui.rs", ".env.export"]),
            some(&["src/ui.rs", "a.rs", "b.rs"]),
            some(&["a.rs"]),
        ];
        let files = ranked(&paths, &words, &found);
        assert_eq!(files[0], "src/export.rs");
        assert!(!files.iter().any(|it| it.starts_with(".env")), "{files:?}");
    }
}

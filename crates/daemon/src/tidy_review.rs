//! The list of every worktree Noyce made on this computer, with what each one holds, for a person
//! who wants to delete old ones, merged or not. The computer decides: what a person confirmed is
//! compared with what is there right before anything goes (`worktree_api::remove_seen`).

use crate::api::{AppState, validate_auth};
use crate::tidy::awake;
use crate::worktree_session::{self as wt, WorktreeRecord};
use axum::Json;
use axum::extract::{Path as UrlPath, State};
use axum::http::{HeaderMap, StatusCode};
use noyce_core::tidy::{WorktreeLoss, changed_files};
use noyce_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{Mutex, Semaphore};

/// Worktrees looked at side by side.
const AT_ONCE: usize = 4;
/// A folder that takes longer to count is shown without a size.
const SIZE_LIMIT: Duration = Duration::from_secs(10);

/// What a person was shown of a worktree when they chose to delete it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Seen {
    pub(crate) session_id: String,
    /// Its last commit; empty when its branch is gone.
    pub(crate) commit: String,
    /// Fingerprint of its uncommitted files and of the numbers shown.
    pub(crate) changes: String,
}

/// What is in a worktree now.
#[derive(Debug)]
pub(crate) struct Found {
    exists: bool,
    /// Commits made in it, merged or not.
    made: Option<u64>,
    pub(crate) loss: WorktreeLoss,
    pub(crate) commit: String,
    changes: String,
}

impl Found {
    pub(crate) fn matches(&self, seen: &Seen) -> bool {
        self.commit == seen.commit && self.changes == seen.changes
    }
}

async fn count(repo: &Path, args: &[&str]) -> Option<u64> {
    let mut all = vec!["rev-list", "--count"];
    all.extend(args);
    wt::git(repo, &all).await.ok()?.trim().parse().ok()
}

/// Asks Git what would be lost with this worktree.
pub(crate) async fn look(record: &WorktreeRecord) -> Found {
    let (repo, path) = (Path::new(&record.repo), Path::new(&record.path));
    let name = format!("refs/heads/{}", record.branch);
    // Empty when the branch is gone; an error when Git cannot tell.
    let tip = wt::git(repo, &["for-each-ref", "--format=%(objectname)", &name]).await;
    let exists = path.is_dir();
    let mut known = tip.is_ok();
    let tip = tip.unwrap_or_default();
    let mut commit = tip.clone();
    // A branch the person switched to stays. Commits on no branch go with the folder.
    let mut stays = None;
    if exists {
        match wt::git(path, &["rev-parse", "HEAD"]).await {
            Ok(head) => match wt::git(path, &["symbolic-ref", "-q", "HEAD"]).await {
                Ok(on) if on == name => {}
                Ok(_) => stays = Some(head),
                Err(_) => commit = head,
            },
            Err(_) => known = false,
        }
    }
    let mut from: Vec<&str> = [tip.as_str(), commit.as_str()]
        .into_iter()
        .filter(|it| !it.is_empty())
        .collect();
    from.dedup();
    let (commits, made) = if !known {
        (None, None)
    } else if from.is_empty() {
        (Some(0), Some(0))
    } else {
        let without = |base: &str| {
            let mut args = from.clone();
            args.push("--not");
            args.extend(stays.as_deref());
            args.push(base);
            args.into_iter().map(str::to_owned).collect::<Vec<_>>()
        };
        let ask = async |base: &str| {
            let args = without(base);
            count(repo, &args.iter().map(String::as_str).collect::<Vec<_>>()).await
        };
        let made = ask(&record.base_commit).await;
        let unmerged = if record.base_branch.is_empty() {
            made
        } else {
            // When the branch it was cut from is gone, everything made in it counts.
            ask(&record.base_branch).await.or(made)
        };
        (unmerged, made)
    };
    let status = if exists {
        let args = [
            "status",
            "--porcelain=v2",
            "-z",
            "--untracked-files=all",
            "--ignore-submodules=none",
        ];
        wt::git(path, &args).await.ok()
    } else {
        Some(String::new())
    };
    let files = status
        .as_deref()
        .map(|it| u64::try_from(changed_files(it).len()).unwrap_or(u64::MAX));
    let folder = path.to_owned();
    let mut print = Sha256::new();
    print.update(format!("{exists} {tip} {commits:?} {files:?}\n"));
    // Status names a changed file but not its content, so its size and time count too.
    let print = tokio::task::spawn_blocking(move || {
        let status = status.unwrap_or_default();
        print.update(&status);
        for file in changed_files(&status) {
            if let Ok(meta) = std::fs::symlink_metadata(folder.join(file)) {
                print.update(format!("{} {:?}\n", meta.len(), meta.modified().ok()));
            }
        }
        print.finalize()
    })
    .await;
    let (changes, files) = match print {
        Ok(print) => (print.iter().map(|it| format!("{it:02x}")).collect(), files),
        Err(_) => (String::new(), None),
    };
    Found {
        exists,
        made,
        loss: WorktreeLoss { commits, files },
        commit,
        changes,
    }
}

/// Every worktree Noyce made that nothing uses, the ones with nothing to lose first.
pub(crate) async fn list(
    db: &Arc<Mutex<Database>>,
    root: &Path,
    busy: fn(&WorktreeRecord) -> bool,
) -> Vec<Value> {
    let (at_work, workers) = {
        let db = db.lock().await;
        (
            crate::workers::sessions_in_work(&db),
            crate::workers::chat_labels(&db),
        )
    };
    // Without knowing which workers run, nothing can be called unused.
    let Some(at_work) = at_work else {
        return Vec::new();
    };
    let folder = root.to_owned();
    let records = tokio::task::spawn_blocking(move || wt::record_index(&folder))
        .await
        .unwrap_or_default();
    let gate = Arc::new(Semaphore::new(AT_ONCE));
    let mut looks = tokio::task::JoinSet::new();
    for (id, record) in records {
        if at_work.contains(&id) {
            continue;
        }
        let gate = Arc::clone(&gate);
        looks.spawn(async move {
            let _turn = gate.acquire().await.ok()?;
            let asked = record.clone();
            // Awake first: looking for its agents reads the folder.
            let (awake, busy) = tokio::task::spawn_blocking(move || {
                let awake = awake(Path::new(&asked.repo));
                (awake, awake && busy(&asked))
            })
            .await
            .ok()?;
            if busy {
                return None;
            }
            let found = if awake {
                Some(look(&record).await)
            } else {
                None
            };
            Some((id, record, found))
        });
    }
    let mut rows = Vec::new();
    while let Some(done) = looks.join_next().await {
        let Ok(Some((id, record, found))) = done else {
            continue;
        };
        let title = {
            let db = db.lock().await;
            crate::conversation_title(&db, &id)
        };
        let loss = found.as_ref().map(|it| it.loss).unwrap_or_default();
        let seen = found.as_ref().filter(|_| loss.known()).map(|it| Seen {
            session_id: id.clone(),
            commit: it.commit.clone(),
            changes: it.changes.clone(),
        });
        let row = json!({
            "session_id": id,
            "title": title.or_else(|| workers.get(&id).cloned()),
            "worker": workers.contains_key(&id),
            "branch": record.branch,
            "base_branch": record.base_branch,
            "path": record.path,
            "asleep": found.is_none(),
            "exists": found.as_ref().is_none_or(|it| it.exists),
            "made": found.as_ref().and_then(|it| it.made),
            "commits": loss.commits,
            "files": loss.files,
            "safe": loss.nothing(),
            "seen": seen,
        });
        rows.push((!loss.nothing(), record.branch, row));
    }
    rows.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    rows.into_iter().map(|it| it.2).collect()
}

/// `GET /api/v1/tidy/worktrees/all`
pub(crate) async fn list_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<Json<Value>, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let rows = list(&state.db, &wt::managed_root(), wt::may_be_in_use).await;
    Ok(Json(json!({ "worktrees": rows })))
}

/// The bytes of all files below `folder`, or `None` when that takes too long. Links are not
/// followed.
fn size(folder: PathBuf, limit: Duration) -> Option<u64> {
    let start = Instant::now();
    let (mut total, mut open) = (0_u64, vec![folder]);
    while let Some(folder) = open.pop() {
        for entry in std::fs::read_dir(folder).ok()?.flatten() {
            if start.elapsed() >= limit {
                return None;
            }
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                open.push(entry.path());
            } else {
                total = total.saturating_add(meta.len());
            }
        }
    }
    Some(total)
}

/// `GET /api/v1/tidy/worktrees/{id}/size`: asked for one at a time, after the list shows.
pub(crate) async fn size_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    UrlPath(id): UrlPath<String>,
) -> Result<Json<Value>, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let bytes = tokio::task::spawn_blocking(move || {
        let record = wt::load_record(&wt::managed_root(), &id)?;
        awake(Path::new(&record.repo))
            .then(|| size(PathBuf::from(record.path), SIZE_LIMIT))
            .flatten()
    })
    .await
    .ok()
    .flatten();
    Ok(Json(json!({ "bytes": bytes })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_counts_files_below_and_gives_up_when_it_takes_too_long() {
        let dir = tempfile::tempdir().expect("dir");
        std::fs::create_dir(dir.path().join("sub")).expect("sub");
        std::fs::write(dir.path().join("a"), "12345").expect("a");
        std::fs::write(dir.path().join("sub").join("b"), "123").expect("b");
        let of = |limit| size(dir.path().to_owned(), limit);
        assert_eq!(of(SIZE_LIMIT), Some(8));
        assert_eq!(of(Duration::ZERO), None);
        assert_eq!(size(dir.path().join("none"), SIZE_LIMIT), None);
    }
}

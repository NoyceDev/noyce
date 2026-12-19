//! Antigravity conversations that live in more than one data directory (`SPEC §3.5`).
//!
//! The CLI (`antigravity-cli`), the IDE (`antigravity-ide`) and the 2.0 app (`antigravity`) each
//! keep `brain/<id>/` transcripts and `conversations/<id>.db` trajectories. The 2.0 app also holds
//! copies of the conversations the IDE migrated, so one id can sit in several directories. Each id
//! has one owner surface, and token usage comes from the trajectory once per model call.

use crate::Error;
use chrono::{DateTime, Utc};
use noyce_adapters::antigravity::{
    GENERATION_KEY_PREFIX, generation_usage, owner_surface, parse_generation,
    parse_step_response_time, surface_of_path,
};
use noyce_core::{AgentId, Session, Surface};
use noyce_platform::AgentRoot;
use noyce_store::{Database, SourceCheckpoint, read_trajectory, trajectory_max_generation};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// One `conversations/<id>.db` file and the surface of the directory it sits in.
#[derive(Debug, Clone)]
pub(crate) struct Trajectory {
    pub(crate) conversation: String,
    pub(crate) path: PathBuf,
    pub(crate) surface: Surface,
}

/// Every Antigravity conversation id found on disk with its owner surface and trajectory files.
#[derive(Debug, Default)]
pub(crate) struct Catalog {
    pub(crate) owners: HashMap<String, Surface>,
    pub(crate) trajectories: Vec<Trajectory>,
}

impl Catalog {
    /// Scans the data directories next to each Antigravity `brain` root. Only directory listings
    /// are read, never conversation content.
    pub(crate) fn scan(roots: &[AgentRoot]) -> Self {
        let mut seen: HashMap<String, Vec<Surface>> = HashMap::new();
        let mut trajectories = Vec::new();
        for root in roots
            .iter()
            .filter(|root| root.agent == AgentId::Antigravity && root.exists)
        {
            let Some(data) = root.path.parent() else {
                continue;
            };
            let surface = surface_of_path(&data.to_string_lossy());
            for entry in fs::read_dir(&root.path).into_iter().flatten().flatten() {
                if let Some(id) = entry.file_name().to_str() {
                    seen.entry(id.to_owned()).or_default().push(surface);
                }
            }
            for entry in fs::read_dir(data.join("conversations"))
                .into_iter()
                .flatten()
                .flatten()
            {
                let path = entry.path();
                let (Some(stem), Some(ext)) = (
                    path.file_stem().and_then(|s| s.to_str()),
                    path.extension().and_then(|s| s.to_str()),
                ) else {
                    continue;
                };
                // `.pb` files are the encrypted pre-2.0 format and cannot be read.
                if ext.eq_ignore_ascii_case("db") {
                    trajectories.push(Trajectory {
                        conversation: stem.to_owned(),
                        path: path.clone(),
                        surface,
                    });
                }
                if ext.eq_ignore_ascii_case("db") || ext.eq_ignore_ascii_case("pb") {
                    seen.entry(stem.to_owned()).or_default().push(surface);
                }
            }
        }
        let owners = seen
            .into_iter()
            .filter_map(|(id, surfaces)| Some((id, owner_surface(surfaces)?)))
            .collect();
        Self {
            owners,
            trajectories,
        }
    }

    /// Like [`Catalog::scan`] for a few known conversations only: checks where each id exists
    /// instead of listing whole data directories, for the live pass over files already found.
    pub(crate) fn scan_only(roots: &[AgentRoot], conversations: &[&str]) -> Self {
        let mut seen: HashMap<String, Vec<Surface>> = HashMap::new();
        let mut trajectories = Vec::new();
        for root in roots
            .iter()
            .filter(|root| root.agent == AgentId::Antigravity && root.exists)
        {
            let Some(data) = root.path.parent() else {
                continue;
            };
            let surface = surface_of_path(&data.to_string_lossy());
            for id in conversations.iter().filter(|id| !id.is_empty()) {
                let mut found = root.path.join(id).exists();
                let db = data.join("conversations").join(format!("{id}.db"));
                if db.is_file() {
                    trajectories.push(Trajectory {
                        conversation: (*id).to_owned(),
                        path: db,
                        surface,
                    });
                    found = true;
                }
                found = found
                    || data
                        .join("conversations")
                        .join(format!("{id}.pb"))
                        .is_file();
                if found {
                    seen.entry((*id).to_owned()).or_default().push(surface);
                }
            }
        }
        let owners = seen
            .into_iter()
            .filter_map(|(id, surfaces)| Some((id, owner_surface(surfaces)?)))
            .collect();
        Self {
            owners,
            trajectories,
        }
    }

    /// The surface that owns a conversation, when it was found on disk.
    pub(crate) fn owner(&self, conversation: &str) -> Option<Surface> {
        self.owners.get(conversation).copied()
    }

    /// Whether a trajectory of this conversation has already supplied its usage, so transcripts
    /// must not count the same calls again.
    pub(crate) fn usage_from_trajectory(&self, db: &Database, conversation: &str) -> bool {
        self.trajectories
            .iter()
            .filter(|t| t.conversation == conversation)
            .any(|t| {
                db.get_checkpoint(&t.path.to_string_lossy())
                    .is_ok_and(|checkpoint| checkpoint.is_some())
            })
    }

    /// Points stored sessions at their owner surface (idempotent).
    pub(crate) fn repair_surfaces(&self, db: &mut Database) -> Result<(), Error> {
        let surfaces: Vec<(String, Surface)> = self
            .owners
            .iter()
            .map(|(id, surface)| (Session::compose_id(AgentId::Antigravity, id), *surface))
            .collect();
        db.set_session_surfaces(&surfaces)?;
        Ok(())
    }
}

fn fingerprint(path: &Path) -> Option<String> {
    let stamp = |path: &Path| {
        fs::metadata(path).ok().map(|meta| {
            let modified = meta
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |elapsed| elapsed.as_nanos());
            format!("{}:{modified}", meta.len())
        })
    };
    let mut wal = path.as_os_str().to_owned();
    wal.push("-wal");
    Some(format!(
        "{}|{}",
        stamp(path)?,
        stamp(Path::new(&wal)).unwrap_or_default()
    ))
}

/// How long a conversation database that could not be read is left alone. A trajectory on a WSL
/// share seen from Windows cannot be locked, so every open fails after its busy timeout (about a
/// second); retrying each one on every pass once kept a pass at 14 seconds and a core busy.
const UNREADABLE_RETRY: std::time::Duration = std::time::Duration::from_secs(10 * 60);

static UNREADABLE: std::sync::LazyLock<std::sync::Mutex<HashMap<String, std::time::Instant>>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(HashMap::new()));

/// Whether `path` failed to open within the last [`UNREADABLE_RETRY`].
fn unreadable_recently(path: &str) -> bool {
    unreadable_within(path, UNREADABLE_RETRY)
}

fn unreadable_within(path: &str, retry: std::time::Duration) -> bool {
    let mut failed = UNREADABLE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match failed.get(path) {
        Some(at) if at.elapsed() < retry => true,
        Some(_) => {
            failed.remove(path);
            false
        }
        None => false,
    }
}

fn note_unreadable(path: &str) {
    UNREADABLE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(path.to_owned(), std::time::Instant::now());
}

fn owner_generation_max(catalog: &Catalog, conversation: &str) -> Option<i64> {
    let owner = catalog.owner(conversation)?;
    let t = catalog
        .trajectories
        .iter()
        .find(|t| t.conversation == conversation && t.surface == owner)?;
    generation_max(&t.path)
}

/// The newest model call in a trajectory, or `None` when it cannot be read; a file that fails is
/// left alone for [`UNREADABLE_RETRY`] like any other unreadable trajectory.
fn generation_max(path: &Path) -> Option<i64> {
    let key = path.to_string_lossy();
    if unreadable_recently(&key) {
        return None;
    }
    trajectory_max_generation(path).unwrap_or_else(|_| {
        note_unreadable(&key);
        None
    })
}

/// Records each model call of every readable trajectory once and returns how many were new.
///
/// A copy held by a surface that does not own the conversation is read only when it has model
/// calls the owner's copy lacks (the conversation was continued there). Sessions come from the
/// transcript pass, so a trajectory whose session is not stored yet waits for the next pass.
pub(crate) fn ingest_trajectories(db: &mut Database, catalog: &Catalog) -> Result<u64, Error> {
    let mut added = 0;
    for t in &catalog.trajectories {
        let session_id = Session::compose_id(AgentId::Antigravity, &t.conversation);
        if !db.session_exists(&session_id)? {
            continue;
        }
        let path_str = t.path.to_string_lossy().into_owned();
        let Some(fingerprint) = fingerprint(&t.path) else {
            continue;
        };
        let checkpoint = db.get_checkpoint(&path_str)?;
        if checkpoint
            .as_ref()
            .is_some_and(|checkpoint| checkpoint.fingerprint == fingerprint)
        {
            continue;
        }
        if unreadable_recently(&path_str) {
            continue;
        }
        let owned = catalog.owner(&t.conversation) == Some(t.surface);
        if !owned
            && let Some(owner) = owner_generation_max(catalog, &t.conversation)
            && generation_max(&t.path) <= Some(owner)
        {
            // Nothing the owner's copy lacks; remember the file so it is not opened every pass.
            db.commit_trajectory_usage(
                &session_id,
                &[],
                GENERATION_KEY_PREFIX,
                &SourceCheckpoint {
                    file_path: path_str,
                    last_read_offset: 0,
                    file_size: fs::metadata(&t.path).map_or(0, |meta| meta.len()),
                    fingerprint,
                    last_ingested_at: Utc::now(),
                },
            )?;
            continue;
        }
        let after = checkpoint.as_ref().map_or(-1, |checkpoint| {
            i64::try_from(checkpoint.last_read_offset).map_or(-1, |next| next - 1)
        });
        let rows = match read_trajectory(&t.path, after) {
            Ok(rows) => rows,
            Err(error) => {
                // Antigravity holds the file while it writes: expected, and tried again later
                // from the same checkpoint, so nothing is lost.
                if error.is_locked() {
                    tracing::debug!("Antigravity trajectory busy, trying later: {error}");
                } else {
                    tracing::warn!("Antigravity trajectory unreadable: {error}");
                }
                note_unreadable(&path_str);
                continue;
            }
        };
        let generations: Vec<_> = rows
            .generations
            .iter()
            .filter_map(|(idx, blob)| parse_generation(*idx, blob))
            .collect();
        let mut started: HashMap<String, i64> = HashMap::new();
        let mut earliest = i64::MAX;
        for (response, seconds) in rows
            .step_metadata
            .iter()
            .filter_map(|metadata| parse_step_response_time(metadata))
        {
            earliest = earliest.min(seconds);
            started
                .entry(response)
                .and_modify(|seen| *seen = (*seen).min(seconds))
                .or_insert(seconds);
        }
        // A turn with no recorded time is dated by when the conversation file was last
        // written. The Unix epoch used before put thousands of turns in January 1970.
        let written = fs::metadata(&t.path)
            .and_then(|meta| meta.modified())
            .map_or_else(|_| Utc::now(), DateTime::<Utc>::from);
        let usage = generation_usage(&t.conversation, &generations, |generation| {
            generation
                .response_id
                .as_ref()
                .and_then(|response| started.get(response))
                .copied()
                .or((earliest != i64::MAX).then_some(earliest))
                .and_then(|seconds| DateTime::from_timestamp(seconds, 0))
                .unwrap_or(written)
        });
        let last = rows.generations.last().map_or(after, |(idx, _)| *idx);
        let size = fs::metadata(&t.path).map_or(0, |meta| meta.len());
        db.commit_trajectory_usage(
            &session_id,
            &usage,
            GENERATION_KEY_PREFIX,
            &SourceCheckpoint {
                file_path: path_str,
                last_read_offset: u64::try_from(last + 1).unwrap_or(0),
                file_size: size,
                fingerprint,
                last_ingested_at: Utc::now(),
            },
        )?;
        added += usage.len() as u64;
    }
    Ok(added)
}

#[cfg(test)]
mod unreadable_tests {
    use super::*;

    /// A conversation database that cannot be opened (one on a WSL share, which cannot be
    /// locked from Windows) is not opened again on every pass, only after the retry interval.
    #[test]
    fn an_unreadable_trajectory_waits_before_it_is_tried_again() {
        let path = "unreadable-test/conversations/a.db";
        assert!(!unreadable_recently(path));
        note_unreadable(path);
        assert!(unreadable_recently(path), "skipped on the next pass");
        assert!(
            !unreadable_within(path, std::time::Duration::ZERO),
            "tried again once the interval passed"
        );
        assert!(
            !unreadable_recently(path),
            "and forgotten until it fails again"
        );
    }

    /// Every pass skips a database that failed to open: the failing read happens once.
    #[test]
    fn a_pass_does_not_reopen_a_database_that_failed() {
        let dir = tempfile::tempdir().expect("dir");
        let data = dir.path().join("antigravity");
        let brain = data.join("brain");
        let id = "0bad0000-0000-4000-8000-000000000009";
        fs::create_dir_all(brain.join(id)).expect("brain");
        fs::create_dir_all(data.join("conversations")).expect("conversations");
        let trajectory = data.join("conversations").join(format!("{id}.db"));
        fs::write(&trajectory, b"not a database").expect("bad trajectory");
        let mut db = Database::open_in_memory().expect("db");
        let project = noyce_core::Project::from_origin(None, "/workspace/agy", None);
        let session = Session {
            id: Session::compose_id(AgentId::Antigravity, id),
            agent: AgentId::Antigravity,
            surface: Surface::DesktopApp,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: None,
            title: None,
            state: noyce_core::SessionState::Idle,
            pid: None,
            started_at: Utc::now(),
            last_event_at: Utc::now(),
        };
        db.commit_batch(
            &[project],
            &[session],
            &[],
            &[],
            &[],
            &SourceCheckpoint {
                file_path: "fixture".into(),
                last_read_offset: 0,
                file_size: 0,
                fingerprint: "fixture".into(),
                last_ingested_at: Utc::now(),
            },
        )
        .expect("session");
        let roots = [AgentRoot {
            agent: AgentId::Antigravity,
            path: brain,
            exists: true,
        }];
        let catalog = Catalog::scan(&roots);
        assert_eq!(catalog.trajectories.len(), 1);
        let key = trajectory.to_string_lossy().into_owned();
        assert_eq!(
            ingest_trajectories(&mut db, &catalog).expect("first pass"),
            0
        );
        assert!(unreadable_recently(&key), "the failure is remembered");
        assert_eq!(
            ingest_trajectories(&mut db, &catalog).expect("second pass"),
            0
        );
        assert!(
            db.get_checkpoint(&key).expect("checkpoint").is_none(),
            "nothing was recorded for a file that was never read"
        );
    }

    /// Reading a copy's newest model call (done for copies a surface does not own) is skipped
    /// for a file that just failed, like the full read.
    #[test]
    fn a_failed_generation_read_is_not_retried_every_pass() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("copy.db");
        fs::write(&path, b"not a database").expect("bad copy");
        assert_eq!(generation_max(&path), None);
        assert!(
            unreadable_recently(&path.to_string_lossy()),
            "the failure is remembered"
        );
        assert_eq!(generation_max(&path), None);
    }
}

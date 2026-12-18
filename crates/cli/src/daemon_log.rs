//! The daemon's own log: `logs/daemon.log` in the data folder, moved to `daemon.previous.log` when
//! it reaches 2 MB. Only the daemon's tracing lines go there (never chat content or tokens; see
//! AGENTS.md), so "Report a problem" has the daemon's own story to send.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const MAX_BYTES: u64 = 2 * 1024 * 1024;
/// Noyce's own crates at info, everything else (HTTP, TLS, websockets) only when it warns.
const FILTER: &str = "warn,noyce=info,noyce_daemon=info,noyce_ingest=info,noyce_pty=info,noyce_store=info,noyce_platform=info,noyce_core=info,noyce_adapters=info,noyce_tray=info";

/// Size-capped append-only log file, shared by every tracing writer.
#[derive(Clone)]
pub(crate) struct DaemonLog(Arc<Mutex<LogFile>>);

struct LogFile {
    path: PathBuf,
    file: Option<File>,
    size: u64,
    max: u64,
}

impl LogFile {
    /// Closes the file, moves it aside once it is full, and opens it again for appending. The
    /// handle is closed first: Windows cannot rename an open file. When it cannot be moved (another
    /// program holds it open), it starts again empty, so it never grows past its cap.
    fn reopen(&mut self) -> io::Result<()> {
        self.file = None;
        let full = fs::metadata(&self.path).is_ok_and(|meta| meta.len() >= self.max);
        let moved =
            full && fs::rename(&self.path, self.path.with_file_name("daemon.previous.log")).is_ok();
        // Truncated through its own handle: on Windows an append-only handle cannot set the length.
        OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(full && !moved)
            .open(&self.path)?;
        let file = OpenOptions::new().append(true).open(&self.path)?;
        self.size = file.metadata()?.len();
        self.file = Some(file);
        Ok(())
    }
}

impl DaemonLog {
    pub(crate) fn open(dir: &Path, max: u64) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        let mut log = LogFile {
            path: dir.join("daemon.log"),
            file: None,
            size: 0,
            max,
        };
        log.reopen()?;
        Ok(Self(Arc::new(Mutex::new(log))))
    }
}

impl Write for &DaemonLog {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut log = self
            .0
            .lock()
            .map_err(|_| io::Error::other("log lock poisoned"))?;
        if log.size >= log.max {
            log.reopen()?;
        }
        let Some(file) = log.file.as_mut() else {
            return Ok(buf.len());
        };
        let written = file.write(buf)?;
        log.size += written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for DaemonLog {
    type Writer = &'a DaemonLog;

    fn make_writer(&'a self) -> Self::Writer {
        self
    }
}

fn subscriber(log: DaemonLog) -> impl tracing::Subscriber + Send + Sync {
    tracing_subscriber::fmt()
        .with_writer(log)
        .with_ansi(false)
        .with_env_filter(tracing_subscriber::EnvFilter::new(FILTER))
        .finish()
}

/// Sends the daemon's tracing lines, and panics, to `dir/daemon.log`.
///
/// # Errors
/// Fails when the log file cannot be opened or a subscriber is already set.
pub(crate) fn init(dir: &Path) -> io::Result<()> {
    tracing::subscriber::set_global_default(subscriber(DaemonLog::open(dir, MAX_BYTES)?))
        .map_err(io::Error::other)?;
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // Only a literal message: a formatted one could carry data.
        let detail = info.payload().downcast_ref::<&str>().copied().unwrap_or("");
        let location = info
            .location()
            .map(|at| format!("{}:{}", at.file(), at.line()))
            .unwrap_or_default();
        log_panic(&location, detail);
        default(info);
    }));
    Ok(())
}

/// `detail`, not `message`: that name is the line's own text ("panic").
fn log_panic(location: &str, detail: &str) {
    tracing::error!(%location, detail, "panic");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daemon_lines_reach_the_log_and_it_rotates_when_full() {
        let dir = tempfile::tempdir().expect("tempdir");
        let log = DaemonLog::open(dir.path(), 200).expect("open");
        tracing::subscriber::with_default(subscriber(log), || {
            tracing::info!(target: "noyce_daemon", port = 41738, "daemon started");
            tracing::info!(target: "hyper", "noisy dependency line");
            for _ in 0..4 {
                tracing::warn!(target: "noyce_daemon", "something degraded");
            }
        });
        let previous = fs::read_to_string(dir.path().join("daemon.previous.log")).expect("rotated");
        assert!(previous.contains("daemon started port=41738"), "{previous}");
        let all = previous + &fs::read_to_string(dir.path().join("daemon.log")).expect("log");
        assert!(!all.contains("noisy dependency"), "{all}");
        assert_eq!(all.matches("something degraded").count(), 4, "{all}");
    }

    /// A panic line names the panic once, with its place and literal message as their own fields.
    #[test]
    fn a_panic_line_has_one_message() {
        let dir = tempfile::tempdir().expect("tempdir");
        let log = DaemonLog::open(dir.path(), MAX_BYTES).expect("open");
        tracing::subscriber::with_default(subscriber(log), || log_panic("src/a.rs:7", "boom"));
        let text = fs::read_to_string(dir.path().join("daemon.log")).expect("log");
        assert!(
            text.trim_end()
                .ends_with(r#"panic location=src/a.rs:7 detail="boom""#),
            "{text}"
        );
    }

    /// When the full log cannot be moved aside (on Windows, another program holding it open), it
    /// still never grows past its cap.
    #[test]
    fn a_log_that_cannot_be_moved_aside_stays_bounded() {
        let dir = tempfile::tempdir().expect("tempdir");
        // A folder in the way makes every rename fail, on every system.
        fs::create_dir_all(dir.path().join("daemon.previous.log").join("busy")).expect("block");
        let log = DaemonLog::open(dir.path(), 200).expect("open");
        tracing::subscriber::with_default(subscriber(log), || {
            for _ in 0..50 {
                tracing::warn!(target: "noyce_daemon", "something degraded");
            }
        });
        let size = fs::metadata(dir.path().join("daemon.log"))
            .expect("log")
            .len();
        assert!(size < 400, "the log grew to {size} bytes");
        let text = fs::read_to_string(dir.path().join("daemon.log")).expect("log");
        assert!(text.contains("something degraded"), "{text}");
    }
}

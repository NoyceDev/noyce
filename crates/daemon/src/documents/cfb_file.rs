//! The container of Office 97 and Outlook: folders and streams in one file.

use std::collections::HashMap;
use std::io::{Cursor, Read as _};
use std::sync::Mutex;

/// Whether these bytes start such a file.
pub(super) fn is(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\xD0\xCF\x11\xE0")
}

/// An opened file.
pub(super) struct Storage<'a> {
    file: Mutex<cfb::CompoundFile<Cursor<&'a [u8]>>>,
    /// The streams and their sizes.
    streams: HashMap<String, u64>,
    folders: Vec<String>,
}

impl<'a> Storage<'a> {
    pub(super) fn open(bytes: &'a [u8]) -> Option<Self> {
        let file = cfb::CompoundFile::open(Cursor::new(bytes)).ok()?;
        let (mut streams, mut folders) = (HashMap::new(), Vec::new());
        for it in file.walk().take(20_000) {
            // Everywhere the same slash.
            let path = it.path().to_string_lossy().replace('\\', "/");
            let path = path.trim_start_matches('/').to_owned();
            if it.is_stream() {
                streams.insert(path, it.len());
            } else {
                folders.push(path);
            }
        }
        Some(Self {
            file: Mutex::new(file),
            streams,
            folders,
        })
    }

    pub(super) fn has(&self, path: &str) -> bool {
        self.streams.contains_key(path)
    }

    /// The bytes of a stream.
    pub(super) fn read(&self, path: &str) -> Option<Vec<u8>> {
        let size = *self.streams.get(path)?;
        let mut file = self.file.lock().ok()?;
        let mut out = Vec::new();
        let stream = file.open_stream(format!("/{path}")).ok()?;
        // Its size is only what the file says of itself.
        let most = size.min(super::MAX_FILE);
        stream.take(most).read_to_end(&mut out).ok()?;
        Some(out)
    }

    /// The folders at the top whose names start with `start`, in order.
    pub(super) fn folders(&self, start: &str) -> Vec<String> {
        let mut all: Vec<_> = self
            .folders
            .iter()
            .filter(|it| it.starts_with(start) && !it.contains('/'))
            .cloned()
            .collect();
        all.sort_unstable();
        all
    }
}

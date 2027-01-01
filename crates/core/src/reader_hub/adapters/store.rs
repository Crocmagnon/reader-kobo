//! The client state, persisted as a JSON file.

use crate::clock;
use crate::helpers::{load_or_set_aside, write_atomic};
use crate::reader_hub::domain::ports::StateStore;
use crate::reader_hub::domain::types::ClientState;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const STATE_FILE: &str = ".reader-hub-state.json";

const TAKEN_FILE: &str = ".reader-hub-applied.json";

/// What the interface took of the worker's plans, for the worker to read. A file, written once
/// the library is on disk: it still tells after Plato stops.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Taken {
    /// The number of the last plan the interface handled.
    pub plan: u32,
    /// The documents left out of the last plan that had them.
    pub skipped: BTreeSet<String>,
}

impl Taken {
    /// Records the plan `plan`, which had `planned`, all applied but `skipped`, in `dir`.
    pub fn record<'a>(
        &mut self,
        dir: &Path,
        plan: u32,
        planned: impl IntoIterator<Item = &'a String>,
        skipped: Vec<String>,
    ) {
        self.plan = plan;
        for id in planned {
            self.skipped.remove(id);
        }
        self.skipped.extend(skipped);
        let written = serde_json::to_vec(self)
            .map_err(io::Error::from)
            .and_then(|bytes| write_atomic(&dir.join(TAKEN_FILE), &bytes));
        if let Err(e) = written {
            eprintln!("reader-hub: can't record the plan applied: {e}");
        }
    }

    /// None if no plan was recorded since `forget`, or if the record can't be read.
    pub fn load(dir: &Path) -> Option<Taken> {
        let read = fs::read(dir.join(TAKEN_FILE))
            .and_then(|bytes| serde_json::from_slice(&bytes).map_err(io::Error::from));
        match read {
            Ok(taken) => Some(taken),
            Err(e) => {
                if e.kind() != io::ErrorKind::NotFound {
                    eprintln!("reader-hub: can't read the plans applied: {e}");
                }
                None
            }
        }
    }

    pub fn forget(dir: &Path) {
        if let Err(e) = fs::remove_file(dir.join(TAKEN_FILE)) {
            if e.kind() != io::ErrorKind::NotFound {
                eprintln!("reader-hub: can't forget the plans applied: {e}");
            }
        }
    }
}

pub struct JsonFileStore {
    pub path: PathBuf,
}

impl StateStore for JsonFileStore {
    /// The default state when the file is missing or unreadable; an unreadable file is kept
    /// aside as `<name>.bad` (or the next free name), not overwritten by the next save.
    fn load(&self) -> ClientState {
        let parse = |bytes: &[u8]| {
            eprintln!("reader-hub: state loaded, {} bytes", bytes.len());
            serde_json::from_slice(bytes)
        };
        match load_or_set_aside(&self.path, false, parse) {
            Ok(state) => state.unwrap_or_default(),
            Err(e) => {
                eprintln!("reader-hub: can't read the state file ({e}): starting from scratch");
                ClientState::default()
            }
        }
    }

    fn save(&self, state: &ClientState) -> io::Result<()> {
        let bytes = serde_json::to_vec(state)?;
        write_atomic(&self.path, &bytes)?;
        // The last line before a crash tells whether the file on disk should be whole.
        eprintln!(
            "reader-hub: {} state saved, {} bytes",
            clock::now().strftime("%Y-%m-%d %H:%M:%S"),
            bytes.len()
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader_hub::domain::types::{SyncOutcome, SyncResult};
    use crate::reader_hub::test_support::TempDir;

    #[test]
    fn state_save_is_atomic() {
        let dir = TempDir::new("state");
        let store = JsonFileStore {
            path: dir.join(STATE_FILE),
        };

        let mut s = ClientState::default();
        s.tokens.insert("t".into(), 1);
        s.pending_links
            .insert("https://a.example/".into(), "s".into());
        s.last_sync = Some(SyncOutcome {
            at: "2026-11-29T10:00:00+01:00".into(),
            result: SyncResult::Offline,
        });
        store.save(&s).unwrap();
        assert_eq!(store.load(), s);
        let leftovers = fs::read_dir(&dir)
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .path()
                    .extension()
                    .is_some_and(|x| x == "tmp")
            })
            .count();
        assert_eq!(leftovers, 0);

        fs::write(&store.path, "{\"queue\": [").unwrap();
        assert_eq!(store.load(), ClientState::default());
        assert!(!store.path.exists());
        assert_eq!(
            fs::read_to_string(dir.join(format!("{STATE_FILE}.bad"))).unwrap(),
            "{\"queue\": ["
        );
    }
}

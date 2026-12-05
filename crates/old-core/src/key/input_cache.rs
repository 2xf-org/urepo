//! Cache of workspace tree walks and file hashes shared across key
//! computations, with the file hashes also kept between commands.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use urepo_sys::{Kind, Metadata, Sys};

use crate::machine_state;
use crate::model::Hash;

/// The file in `.urepo/local` that keeps file hashes between commands.
const KNOWN_HASHES: &str = "hashes.json";

/// How long after a file last changed its hash may be reused: a file that
/// changed this close to the moment its hash was kept could change again
/// without its modification time moving, on a filesystem whose clock is
/// coarse. Git's index waits the same way.
const SETTLED: Duration = Duration::from_secs(2);

/// Workspace tree listings and file content hashes reused across tasks within
/// one survey or one quiescent wave of a run, and the file hashes of earlier
/// commands.
///
/// The trees and `files` never outlive the command, never cache errors, and
/// are cleared by a caller that executes a task or restores outputs. A hash
/// of an earlier command is reused only while the file's size, executable bit
/// and modification time are those it was taken with, so each use reads the
/// file's metadata again.
#[derive(Debug, Default)]
pub(crate) struct InputCache {
    /// Sorted workspace-relative files of each walked project folder.
    pub(crate) trees: BTreeMap<PathBuf, Vec<String>>,
    /// Sorted workspace-relative files under each folder a pattern from the
    /// workspace root walked, nested projects' files included.
    pub(crate) whole_trees: BTreeMap<PathBuf, Vec<String>>,
    /// Executable bit and BLAKE3 hash of each read file, or `None` when the
    /// path is absent or is a link that does not resolve to a readable file.
    pub(crate) files: BTreeMap<String, Option<(bool, Hash)>>,
    /// The hashes earlier commands kept, by workspace-relative path.
    known: BTreeMap<String, KnownFile>,
    /// The hashes this command took, to keep for later ones.
    taken: BTreeMap<String, KnownFile>,
}

/// One file's hash, the metadata it was taken with, and when it was kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct KnownFile {
    size: u64,
    executable: bool,
    modified: Duration,
    hash: Hash,
    /// When the hash was kept, since the Unix epoch; zero until it is.
    kept: Duration,
}

impl KnownFile {
    fn of(metadata: &Metadata, hash: Hash) -> Self {
        Self {
            size: metadata.size,
            executable: metadata.executable,
            modified: metadata.modified.since_epoch(),
            hash,
            kept: Duration::ZERO,
        }
    }

    /// Whether `metadata` is the metadata the hash was taken with.
    fn matches(&self, metadata: &Metadata) -> bool {
        self.size == metadata.size
            && self.executable == metadata.executable
            && self.modified == metadata.modified.since_epoch()
    }
}

impl InputCache {
    /// An empty cache that reuses the hashes earlier commands kept in the
    /// worktree at `root`. A missing or unreadable file only costs reading
    /// every input again.
    pub(crate) fn load(sys: &dyn Sys, root: &Path) -> Self {
        let known = sys
            .read(&machine_state::local(root).join(KNOWN_HASHES))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self {
            known,
            ..Self::default()
        }
    }

    /// Drops all cached trees and file hashes of this command after the
    /// workspace may have changed. Kept hashes stay, since each use checks
    /// the file's metadata again.
    pub(crate) fn clear(&mut self) {
        self.trees.clear();
        self.whole_trees.clear();
        self.files.clear();
    }

    /// The hash an earlier command took of the file at `path`, when the file
    /// still has the metadata it had then and had settled by then.
    pub(crate) fn reuse(&self, path: &str, metadata: &Metadata) -> Option<Hash> {
        if metadata.kind != Kind::File {
            return None;
        }
        let known = self.known.get(path)?;
        let settled = known.modified + SETTLED < known.kept;
        (known.matches(metadata) && settled).then_some(known.hash)
    }

    /// Records the hash this command took of the regular file at `path`.
    pub(crate) fn remember(&mut self, path: &str, metadata: &Metadata, hash: Hash) {
        if metadata.kind == Kind::File {
            self.taken
                .insert(path.to_owned(), KnownFile::of(metadata, hash));
        }
    }

    /// Writes the hashes this command took, over those earlier commands
    /// kept, to the worktree at `root`. Nothing is written when it took
    /// none, and a write that fails costs only reading the files next time.
    pub(crate) fn save(&self, sys: &dyn Sys, root: &Path) {
        if self.taken.is_empty() {
            return;
        }
        let now = sys.wall().since_epoch();
        let mut files = self.known.clone();
        files.extend(
            self.taken
                .iter()
                .map(|(path, file)| (path.clone(), KnownFile { kept: now, ..*file })),
        );
        let bytes = serde_json::to_vec(&files).expect("the hashes are JSON");
        let path = machine_state::local(root).join(KNOWN_HASHES);
        // A failed write keeps the hashes earlier commands kept.
        let _ = urepo_sys::replace(sys, &path, &bytes);
    }
}

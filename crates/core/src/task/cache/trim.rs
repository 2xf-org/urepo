//! The cache trims itself: an entry that no run used for [`KEEP`] goes, and
//! then each file that no entry names. The records of the tasks and the
//! files of builds that did not change for [`KEEP`] go too.

use std::collections::BTreeSet;
use std::path::Path;
use std::time::Duration;

use urepo_sys::{Kind, Sys};

use crate::task::cache::entry::{Entry, Piece, is_hash};
use crate::task::cache::folder::{Folder, Side};

/// How long an entry stays when no run uses it.
pub(crate) const KEEP: Duration = Duration::from_secs(14 * 24 * 60 * 60);

/// How often the cache trims itself, and how old an entry gets before a run
/// that uses it marks it as used again.
pub(crate) const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// How old a file that no entry names must be before a trim removes it, so
/// that a save that wrote its files and not yet its entry keeps them.
const YOUNG: Duration = Duration::from_secs(60 * 60);

/// The marker whose time says when the cache last trimmed itself.
const MARKER: &str = "trimmed";

/// How long ago `path` last changed, or `None` when nothing is there.
pub(crate) fn age(sys: &dyn Sys, path: &Path) -> Option<Duration> {
    let modified = sys.metadata(path).ok()??.modified.since_epoch();
    Some(sys.wall().since_epoch().saturating_sub(modified))
}

/// Trims the cache when it did not trim itself for a day.
pub(crate) fn trim(sys: &dyn Sys, folder: &Folder<'_>) {
    if age(sys, &folder.path().join(MARKER)).is_some_and(|age| age < DAY) {
        return;
    }
    if folder.write(Path::new(MARKER), b"").is_err() {
        return;
    }
    for side in [Side::Shared, Side::Machine] {
        trim_side(sys, folder, side);
    }
    for records in RECORDS {
        remove_old(sys, &folder.path().join(records));
    }
}

/// The folders of the cache whose entries are records or builds, which go
/// when they did not change for [`KEEP`]. A record that is gone makes a
/// task run again.
const RECORDS: [&str; 5] = [
    "last",
    "machine/written",
    "machine/installs",
    "builds",
    "contexts",
];

/// Removes each entry of `folder` that did not change for [`KEEP`].
fn remove_old(sys: &dyn Sys, folder: &Path) {
    for entry in sys.list(folder).unwrap_or_default() {
        let path = folder.join(&entry.name);
        if age(sys, &path).is_some_and(|age| age >= KEEP) {
            let _gone = sys.remove(&path);
        }
    }
}

/// Removes the old entries of `side`, then the files that no entry names.
fn trim_side(sys: &dyn Sys, folder: &Folder<'_>, side: Side) {
    let tasks = folder.side(side).join("tasks");
    let mut named = BTreeSet::new();
    for entry in sys.list(&tasks).unwrap_or_default() {
        let path = tasks.join(&entry.name);
        if entry.kind != Kind::File || age(sys, &path).is_none_or(|age| age >= KEEP) {
            let _gone = sys.remove(&path);
            continue;
        }
        let read = sys.read(&path).ok();
        let Some(kept) = read.and_then(|bytes| serde_json::from_slice::<Entry>(&bytes).ok()) else {
            continue;
        };
        named.extend(kept.files.into_values().filter_map(|piece| match piece {
            Piece::File { hash, .. } => Some(hash),
            Piece::Link { .. } => None,
        }));
    }
    let files = folder.files(side);
    for file in sys.list(&files).unwrap_or_default() {
        if is_hash(&file.name) && named.contains(&file.name) {
            continue;
        }
        let path = files.join(&file.name);
        if age(sys, &path).is_none_or(|age| age >= YOUNG) {
            let _gone = sys.remove(&path);
        }
    }
}

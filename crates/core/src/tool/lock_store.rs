//! Recording the archives of tools in `urepo.lock`. The
//! configuration reads the file; this is its one writer.

use std::path::Path;

use urepo_sys::Sys;

use crate::config::{Configuration, LockFile, LockedArchive, LockedUrepo};
use crate::error::Error;

/// Adds `archive` to the lock file, or replaces the entry for the same tool,
/// version and platform, and writes the file sorted.
pub(crate) fn record(sys: &dyn Sys, folder: &Path, archive: LockedArchive) -> Result<(), Error> {
    rewrite(sys, folder, |lock| {
        lock.archives.retain(|locked| {
            !(locked.tool == archive.tool
                && locked.version == archive.version
                && locked.platform == archive.platform)
        });
        lock.archives.push(archive);
    })
}

/// Replaces every archive in the lock file with `archives`, keeping the pin of
/// `urepo`, and writes the file sorted.
pub(crate) fn record_all(
    sys: &dyn Sys,
    folder: &Path,
    archives: Vec<LockedArchive>,
) -> Result<(), Error> {
    rewrite(sys, folder, |lock| lock.archives = archives)
}

/// Replaces the pin of `urepo` in the lock file with `pin`.
pub(crate) fn record_urepo(sys: &dyn Sys, folder: &Path, pin: LockedUrepo) -> Result<(), Error> {
    rewrite(sys, folder, |lock| lock.urepo = Some(pin))
}

/// Reads the lock file, applies `change`, and writes it.
///
/// The file is read and written without waiting in between, so two
/// installations in one process never drop each other's entries. The file
/// is replaced whole, so it is whole or as it was.
fn rewrite(sys: &dyn Sys, folder: &Path, change: impl FnOnce(&mut LockFile)) -> Result<(), Error> {
    let mut lock = Configuration::read_lock(sys, folder)?;
    change(&mut lock);
    urepo_sys::replace(sys, &folder.join(LockFile::PATH), lock.to_toml().as_bytes())?;
    Ok(())
}

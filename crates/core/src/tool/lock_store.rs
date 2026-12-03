//! Recording the archives of tools in `urepo.lock`. The
//! configuration reads the file; this is its one writer.

use std::path::Path;

use urepo_sys::Sys;

use crate::config::{LockFile, LockedArchive};
use crate::error::Error;

/// Replaces the lock file with one that holds `archives`, written sorted,
/// whatever the file held before. The file is replaced whole, so it is whole
/// or as it was.
pub(crate) fn record_all(
    sys: &dyn Sys,
    folder: &Path,
    archives: Vec<LockedArchive>,
) -> Result<(), Error> {
    let lock = LockFile { archives };
    urepo_sys::replace(sys, &folder.join(LockFile::PATH), lock.to_toml().as_bytes())?;
    Ok(())
}

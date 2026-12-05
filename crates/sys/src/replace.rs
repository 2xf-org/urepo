//! Replacing a file or placing a folder so that a reader sees it whole.

use std::path::{Path, PathBuf};

use crate::error::{Error, Result};
use crate::file::Created;
use crate::sys::Sys;

/// The end of the name of every temporary file or folder urepo writes:
/// `.<16 hexadecimal digits>.partial` beside what it becomes. The name is
/// short, so that a file with the longest name the disk allows still has a
/// temporary name.
pub const PARTIAL: &str = ".partial";

/// The temporary name beside `path` that `nonce` picks.
#[must_use]
pub fn partial(path: &Path, nonce: u64) -> PathBuf {
    path.with_file_name(format!(".{nonce:016x}{PARTIAL}"))
}

/// Whether `name` is a name that [`partial`] gives: the temporary file of a
/// write that was stopped before its rename.
#[must_use]
pub fn is_partial(name: &str) -> bool {
    name.strip_prefix('.')
        .and_then(|rest| rest.strip_suffix(PARTIAL))
        .is_some_and(|nonce| {
            nonce.len() == 16 && nonce.bytes().all(|byte| byte.is_ascii_hexdigit())
        })
}

/// Writes `bytes` to `path` in place of a file there, creating its missing
/// parent folders. The bytes go to a new temporary file beside it, made
/// only when no entry has its name, which is renamed over it, so a reader,
/// or a process killed at any point, sees the old file or the whole new
/// one. urepo removes only the temporary file that it made, and only when
/// the rename fails.
///
/// # Errors
///
/// [`Error::File`](crate::Error::File) when the system refuses a write or
/// the rename.
pub fn replace(sys: &dyn Sys, path: &Path, bytes: &[u8]) -> Result<()> {
    let temporary = loop {
        let candidate = partial(path, sys.random());
        if sys.write_new(&candidate, bytes)? == Created::New {
            break candidate;
        }
    };
    if let Err(error) = sys.rename(&temporary, path) {
        let _ignored = sys.remove(&temporary);
        return Err(error);
    }
    Ok(())
}

/// Populates a new private temporary folder beside `path` with `populate`,
/// and renames it into place, so that `path` appears whole or not at all.
/// The temporary folder is made only when no entry has its name. When
/// populating fails, or another writer places `path` first, urepo removes
/// the temporary folder that it made, and only that one.
///
/// # Errors
///
/// Any error returned by `populate`, or a seam error from creating, renaming,
/// or inspecting the folder.
pub fn place_folder<E>(
    sys: &dyn Sys,
    path: &Path,
    populate: impl FnOnce(&Path) -> std::result::Result<(), E>,
) -> std::result::Result<Created, E>
where
    E: From<Error>,
{
    let temporary = loop {
        let candidate = partial(path, sys.random());
        if sys.create_new_folder(&candidate)? == Created::New {
            break candidate;
        }
    };
    if let Err(error) = populate(&temporary) {
        let _ignored = sys.remove(&temporary);
        return Err(error);
    }
    if sys.metadata(path)?.is_some() {
        let _ignored = sys.remove(&temporary);
        return Ok(Created::Existed);
    }
    match sys.rename(&temporary, path) {
        Ok(()) => Ok(Created::New),
        Err(error) => {
            let _ignored = sys.remove(&temporary);
            if sys.metadata(path)?.is_some() {
                Ok(Created::Existed)
            } else {
                Err(error.into())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_temporary_name_is_short() {
        let long = "n".repeat(250);
        let temporary = partial(&Path::new("/work").join(&long), 0x2a);
        assert_eq!(temporary, Path::new("/work/.000000000000002a.partial"));
        assert!(is_partial(".000000000000002a.partial"));
        assert!(!is_partial("urepo.lock.000000000000002a.partial"));
        assert!(!is_partial(".00000000000000zz.partial"));
    }

    #[cfg(feature = "sim")]
    #[test]
    fn place_folder_returns_existed_for_an_existing_empty_folder() {
        let mut world = crate::sim::World::new(1);
        world.files_mut().write("/work/keep", "x");
        let created = world
            .run(async |sys| {
                let target = Path::new("/work/empty");
                sys.create_folder(target).unwrap();
                place_folder::<Error>(sys, target, |staging| {
                    sys.write_new(&staging.join("added"), b"data").map(|_| ())
                })
                .unwrap()
            })
            .finished()
            .unwrap();
        assert_eq!(created, Created::Existed);
        assert!(world.files().read("/work/empty/added").is_none());
    }
}

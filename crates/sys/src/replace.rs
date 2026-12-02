//! Replacing a file or placing a folder so that a reader sees it whole.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::error::{Error, Result};
use crate::file::{Created, Kind};
use crate::sys::Sys;

/// The end of the name of every temporary file or folder urepo writes:
/// `<name>.<16 hexadecimal digits>.partial` beside what it becomes. No other
/// name holds it, so that a cleaner can recognize a stray.
pub const PARTIAL: &str = ".partial";

/// How old a temporary file or folder must be before cleanup removes it as a
/// stray. A write in progress renames its entry within moments.
const STRAY: Duration = Duration::from_secs(60 * 60);

/// The temporary name beside `path` that `nonce` picks.
#[must_use]
pub fn partial(path: &Path, nonce: u64) -> PathBuf {
    let name = path
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    path.with_file_name(format!("{name}.{nonce:016x}{PARTIAL}"))
}

/// Writes `bytes` to `path` in place of a file there, creating its missing
/// parent folders. The bytes go to a temporary file beside it, which is
/// renamed over it, so a reader, or a process killed at any point, sees the
/// old file or the whole new one. The temporary file is removed when the
/// rename fails, and once the replace succeeds it removes the temporary
/// files of `path` that a killed writer left, when they are older than an
/// hour.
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
    remove_strays(sys, path);
    Ok(())
}

/// Populates a temporary folder beside `path` with `populate` and renames it
/// into place so that `path` appears whole or not at all. If populating fails,
/// the temporary folder is removed without hiding the error. If another writer
/// places `path` first, the temporary folder is removed and
/// [`Created::Existed`] is returned.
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
        if sys.metadata(&candidate)?.is_none() {
            sys.create_folder(&candidate)?;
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
        Ok(()) => {
            if let Some(parent) = path.parent() {
                remove_stale_partials(sys, parent);
            }
            Ok(Created::New)
        }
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

/// Removes temporary `.partial` folders directly under `folder` that are older
/// than an hour. Failures are ignored because stale cleanup never affects a
/// live reader.
pub fn remove_stale_partials(sys: &dyn Sys, folder: &Path) {
    remove_stale(sys, folder, Kind::Folder, is_any_partial);
}

/// Removes the temporary files of `path` older than [`STRAY`]. The file is
/// already replaced, so a failure here changes nothing a reader sees.
fn remove_strays(sys: &dyn Sys, path: &Path) {
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
        return;
    };
    let name = name.to_string_lossy();
    remove_stale(sys, folder, Kind::File, |entry| is_partial_of(entry, &name));
}

/// Removes entries directly under `folder` of `kind` matching `matches` whose
/// modification time is at least [`STRAY`] old.
fn remove_stale(sys: &dyn Sys, folder: &Path, kind: Kind, matches: impl Fn(&str) -> bool) {
    let Ok(entries) = sys.list(folder) else {
        return;
    };
    let now = sys.wall().since_epoch();
    for entry in entries {
        if entry.kind != kind || !matches(&entry.name) {
            continue;
        }
        let stray = folder.join(&entry.name);
        if let Ok(Some(metadata)) = sys.metadata(&stray)
            && metadata.modified.since_epoch().saturating_add(STRAY) <= now
        {
            let _ignored = sys.remove(&stray);
        }
    }
}

/// Whether `entry` is a name [`partial`] gives `name`.
fn is_partial_of(entry: &str, name: &str) -> bool {
    entry
        .strip_prefix(name)
        .and_then(|rest| rest.strip_prefix('.'))
        .and_then(|rest| rest.strip_suffix(PARTIAL))
        .is_some_and(is_nonce)
}

/// Whether `entry` is a name [`partial`] gives any file or folder.
fn is_any_partial(entry: &str) -> bool {
    entry
        .strip_suffix(PARTIAL)
        .and_then(|rest| rest.rsplit_once('.'))
        .is_some_and(|(base, nonce)| !base.is_empty() && is_nonce(nonce))
}

fn is_nonce(text: &str) -> bool {
    text.len() == 16 && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_temporary_name_is_recognized_only_for_its_own_file() {
        let temporary = partial(Path::new("/work/urepo.lock"), 0x2a);
        assert_eq!(
            temporary,
            Path::new("/work/urepo.lock.000000000000002a.partial")
        );
        let name = temporary
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        assert!(is_partial_of(&name, "urepo.lock"));
        assert!(is_any_partial(&name));
        assert!(!is_partial_of(&name, "urepo"));
        assert!(!is_partial_of("urepo.lock.partial", "urepo.lock"));
        assert!(!is_any_partial(".000000000000002a.partial"));
        assert!(!is_partial_of(
            "urepo.lock.00000000000000zz.partial",
            "urepo.lock"
        ));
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

//! The file calls of the real world that take more than one system call.

use std::fs::{self, File, FileType};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::clock::Timestamp;
use crate::error::{Error, Result};
use crate::file::{Created, Entry, Kind, Metadata};
use crate::replace;

/// The error of a failed file call, [`Error::NotFound`] when nothing was at
/// `path`.
pub(crate) fn failure(action: &'static str, path: &Path, error: &io::Error) -> Error {
    if error.kind() == ErrorKind::NotFound {
        Error::NotFound {
            path: path.to_path_buf(),
        }
    } else {
        Error::File {
            action,
            path: path.to_path_buf(),
            reason: error.to_string(),
        }
    }
}

/// Writes the bytes to a temporary file beside `path`, then hard-links it to
/// `path`. The link either creates the whole file or fails because an entry
/// is there, so of two writers that race, exactly one creates it. On a disk
/// without hard links, such as exFAT, it creates `path` itself, which only
/// one writer can do, and writes the bytes into it.
pub(crate) fn write_new(path: &Path, bytes: &[u8]) -> Result<Created> {
    match fs::symlink_metadata(path) {
        Ok(_) => return Ok(Created::Existed),
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(failure("write", path, &error)),
    }
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder).map_err(|error| failure("write", path, &error))?;
    }
    let temporary = temporary_beside(path);
    let written = write_whole(&temporary, bytes).and_then(|()| fs::hard_link(&temporary, path));
    // The temporary name goes either way; the link, if made, keeps the data.
    let _ = fs::remove_file(&temporary);
    match written {
        Ok(()) => Ok(Created::New),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => Ok(Created::Existed),
        Err(error) if no_hard_links(&error) => match File::create_new(path) {
            Ok(mut file) => match file.write_all(bytes).and_then(|()| file.sync_all()) {
                Ok(()) => Ok(Created::New),
                Err(error) => {
                    let _ = fs::remove_file(path);
                    Err(failure("write", path, &error))
                }
            },
            Err(error) if error.kind() == ErrorKind::AlreadyExists => Ok(Created::Existed),
            Err(error) => Err(failure("write", path, &error)),
        },
        Err(error) => Err(failure("write", path, &error)),
    }
}

/// Whether `error` says that the disk makes no hard links.
fn no_hard_links(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        ErrorKind::Unsupported | ErrorKind::PermissionDenied
    ) || error.raw_os_error() == Some(45)
}

/// Creates `path`, which must not exist, with `bytes`, and flushes it to the
/// disk so that a crash cannot leave a linked but empty file.
fn write_whole(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = File::create_new(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// A name in the folder of `path` that no other writer picks.
fn temporary_beside(path: &Path) -> PathBuf {
    let unique = getrandom::u64()
        .expect("the system's random source never fails once the system has booted");
    replace::partial(path, unique)
}

/// Lists a folder, sorted by name.
pub(crate) fn list(path: &Path) -> Result<Vec<Entry>> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(path).map_err(|error| failure("list", path, &error))? {
        let entry = entry.map_err(|error| failure("list", path, &error))?;
        let file_type = entry
            .file_type()
            .map_err(|error| failure("list", path, &error))?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|name| Error::File {
                action: "list",
                path: path.to_path_buf(),
                reason: format!("the name {} is not UTF-8", name.to_string_lossy()),
            })?;
        entries.push(Entry {
            name,
            kind: kind(file_type),
        });
    }
    entries.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(entries)
}

/// What is at `path`, without following a link there.
pub(crate) fn metadata(path: &Path) -> Result<Option<Metadata>> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(failure("inspect", path, &error)),
    };
    let kind = kind(metadata.file_type());
    let since_epoch = metadata
        .modified()
        .ok()
        .and_then(|modified| modified.duration_since(UNIX_EPOCH).ok())
        .unwrap_or_default();
    Ok(Some(Metadata {
        kind,
        size: if kind == Kind::File {
            metadata.len()
        } else {
            0
        },
        executable: kind == Kind::File && is_executable(&metadata),
        modified: Timestamp::from_unix(since_epoch),
    }))
}

fn kind(file_type: FileType) -> Kind {
    if file_type.is_symlink() {
        Kind::Link
    } else if file_type.is_dir() {
        Kind::Folder
    } else {
        Kind::File
    }
}

#[cfg(unix)]
fn is_executable(metadata: &fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    metadata.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn is_executable(_metadata: &fs::Metadata) -> bool {
    false
}

/// Removes whatever is at `path`, and nothing when nothing is.
pub(crate) fn remove(path: &Path) -> Result<()> {
    let removed = match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(error) => Err(error),
    };
    match removed {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(failure("remove", path, &error)),
        _ => Ok(()),
    }
}

/// Copies to a temporary file beside `to`, then renames it over `to`, so a
/// reader of `to` sees the old file or the whole new one. `fs::copy` clones
/// on APFS and, through `copy_file_range`, on btrfs and XFS, and it keeps the
/// permissions.
pub(crate) fn copy(from: &Path, to: &Path) -> Result<()> {
    fs::metadata(from).map_err(|error| failure("copy", from, &error))?;
    let temporary = temporary_beside(to);
    if let Err(error) = fs::copy(from, &temporary) {
        let _ = fs::remove_file(&temporary);
        let blamed = if to.parent().is_some_and(|parent| !parent.exists()) {
            to
        } else {
            from
        };
        return Err(failure("copy", blamed, &error));
    }
    if let Err(error) = fs::rename(&temporary, to) {
        let _ = fs::remove_file(&temporary);
        return Err(failure("copy", to, &error));
    }
    Ok(())
}

/// Sets or clears execute permission bits matching existing read bits on Unix.
#[cfg(unix)]
pub(crate) fn set_executable(path: &Path, executable: bool) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mut permissions = fs::metadata(path)
        .map_err(|error| failure("change", path, &error))?
        .permissions();
    let mode = permissions.mode();
    // Whoever may read the file may also run it.
    let mode = if executable {
        mode | (mode & 0o444) >> 2
    } else {
        mode & !0o111
    };
    permissions.set_mode(mode);
    fs::set_permissions(path, permissions).map_err(|error| failure("change", path, &error))
}

/// Checks that `path` exists; non-Unix platforms have no POSIX execute bit.
#[cfg(not(unix))]
pub(crate) fn set_executable(path: &Path, _executable: bool) -> Result<()> {
    fs::metadata(path)
        .map(|_| ())
        .map_err(|error| failure("change", path, &error))
}

/// The target of the symbolic link at `path`.
pub(crate) fn read_link(path: &Path) -> Result<PathBuf> {
    fs::read_link(path).map_err(|error| {
        if error.kind() == ErrorKind::NotFound {
            Error::NotFound {
                path: path.to_path_buf(),
            }
        } else {
            failure("read_link", path, &error)
        }
    })
}

/// Creates a symbolic link at `path` pointing to `target`.
#[cfg(unix)]
pub(crate) fn link(target: &Path, path: &Path) -> Result<()> {
    std::os::unix::fs::symlink(target, path).map_err(|error| failure("link", path, &error))
}

/// Windows needs to know whether the target is a folder, which is looked up
/// relative to the link's folder as the link itself will resolve it.
#[cfg(windows)]
pub(crate) fn link(target: &Path, path: &Path) -> Result<()> {
    let resolved = path
        .parent()
        .map_or_else(|| target.to_path_buf(), |folder| folder.join(target));
    let linked = if resolved.is_dir() {
        std::os::windows::fs::symlink_dir(target, path)
    } else {
        std::os::windows::fs::symlink_file(target, path)
    };
    linked.map_err(|error| failure("link", path, &error))
}

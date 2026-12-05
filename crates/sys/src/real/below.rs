//! File calls below a folder that never follow a symbolic link: each name
//! of the path is opened from the folder before it, so a link that appears
//! on the way while a call runs is refused, not followed.

use std::ffi::OsStr;
use std::path::{Component, Path};

use crate::error::{Error, Result};
use crate::file::{Found, Put};

/// The names of `path`, which must be relative and hold only names.
fn names<'path>(action: &'static str, base: &Path, path: &'path Path) -> Result<Vec<&'path OsStr>> {
    let mut names = Vec::new();
    for component in path.components() {
        match component {
            Component::Normal(name) => names.push(name),
            _ => {
                return Err(Error::File {
                    action,
                    path: base.join(path),
                    reason: "it is not a relative path of names".to_owned(),
                });
            }
        }
    }
    if names.is_empty() {
        return Err(Error::File {
            action,
            path: base.join(path),
            reason: "it names no file".to_owned(),
        });
    }
    Ok(names)
}

/// A temporary name beside `name` that no other writer picks.
fn temporary(name: &OsStr) -> std::ffi::OsString {
    let nonce = getrandom::u64()
        .expect("the system's random source never fails once the system has booted");
    crate::replace::partial(Path::new(name), nonce).into_os_string()
}

#[cfg(unix)]
mod calls {
    use std::ffi::OsStr;
    use std::io::{self, Read as _, Write as _};
    use std::os::fd::OwnedFd;
    use std::os::unix::ffi::OsStrExt as _;
    use std::path::Path;

    use rustix::fs::{AtFlags, Dir, FileType, Mode, OFlags};
    use rustix::io::Errno;

    use super::{names, temporary};
    use crate::error::{Error, Result};
    use crate::file::{Entry, Found, Kind, Put};
    use crate::real::files::failure;

    const FOLDER: OFlags = OFlags::RDONLY
        .union(OFlags::DIRECTORY)
        .union(OFlags::NOFOLLOW)
        .union(OFlags::CLOEXEC);

    fn refused(action: &'static str, path: &Path, errno: Errno) -> Error {
        failure(action, path, &io::Error::from(errno))
    }

    fn blocked(action: &'static str, path: &Path, reason: &str) -> Error {
        Error::File {
            action,
            path: path.to_path_buf(),
            reason: reason.to_owned(),
        }
    }

    /// The kind of `name` in `folder`, without following a link, or `None`.
    fn kind(folder: &OwnedFd, name: &OsStr) -> std::result::Result<Option<FileType>, Errno> {
        match rustix::fs::statat(folder, name, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(stat) => Ok(Some(FileType::from_raw_mode(stat.st_mode))),
            Err(Errno::NOENT) => Ok(None),
            Err(errno) => Err(errno),
        }
    }

    /// The folder that holds the last name of `path` below `base`, opened
    /// name by name with no link followed, or `None` when a name is missing
    /// and `create` is false. With `create`, a missing folder is made.
    fn holder(
        action: &'static str,
        base: &Path,
        path: &Path,
        create: bool,
    ) -> Result<Option<OwnedFd>> {
        let names = names(action, base, path)?;
        let full = base.join(path);
        let mut folder = rustix::fs::open(base, FOLDER.difference(OFlags::NOFOLLOW), Mode::empty())
            .map_err(|errno| refused(action, base, errno))?;
        for name in &names[..names.len() - 1] {
            let mut made = false;
            folder = loop {
                match rustix::fs::openat(&folder, *name, FOLDER, Mode::empty()) {
                    Ok(next) => break next,
                    Err(Errno::NOENT) if create && !made => {
                        made = true;
                        match rustix::fs::mkdirat(&folder, *name, Mode::from_bits_truncate(0o777)) {
                            Ok(()) | Err(Errno::EXIST) => {}
                            Err(errno) => return Err(refused(action, &full, errno)),
                        }
                    }
                    Err(Errno::NOENT) => return Ok(None),
                    Err(errno) => {
                        return Err(match kind(&folder, name) {
                            Ok(Some(FileType::Symlink)) => {
                                blocked(action, &full, "a name on its way is a symbolic link")
                            }
                            Ok(Some(found)) if found != FileType::Directory => {
                                blocked(action, &full, "a name on its way is a file")
                            }
                            _ => refused(action, &full, errno),
                        });
                    }
                }
            };
        }
        Ok(Some(folder))
    }

    fn last(path: &Path) -> &OsStr {
        path.file_name().unwrap_or_default()
    }

    pub(super) fn look(base: &Path, path: &Path) -> Result<Option<Found>> {
        let full = base.join(path);
        let Some(folder) = holder("read", base, path, /* create */ false)? else {
            return Ok(None);
        };
        let name = last(path);
        let read = |errno| refused("read", &full, errno);
        match kind(&folder, name).map_err(read)? {
            None => Ok(None),
            Some(FileType::Symlink) => {
                let target = rustix::fs::readlinkat(&folder, name, Vec::new()).map_err(read)?;
                Ok(Some(Found::Link {
                    target: OsStr::from_bytes(target.as_bytes()).into(),
                }))
            }
            Some(FileType::Directory) => {
                let opened =
                    rustix::fs::openat(&folder, name, FOLDER, Mode::empty()).map_err(read)?;
                let mut entries = Vec::new();
                for entry in Dir::read_from(&opened).map_err(read)? {
                    let entry = entry.map_err(read)?;
                    let bytes = entry.file_name().to_bytes();
                    if bytes == b"." || bytes == b".." {
                        continue;
                    }
                    let name = String::from_utf8(bytes.to_vec())
                        .map_err(|_| blocked("list", &full, "a name in it is not UTF-8"))?;
                    let found = match entry.file_type() {
                        FileType::Unknown => kind(&opened, OsStr::new(&name))
                            .map_err(read)?
                            .unwrap_or(FileType::RegularFile),
                        found => found,
                    };
                    let kind = match found {
                        FileType::Directory => Kind::Folder,
                        FileType::Symlink => Kind::Link,
                        _ => Kind::File,
                    };
                    entries.push(Entry { name, kind });
                }
                entries.sort_by(|left, right| left.name.cmp(&right.name));
                Ok(Some(Found::Folder { entries }))
            }
            Some(_) => {
                let opened = rustix::fs::openat(
                    &folder,
                    name,
                    OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                    Mode::empty(),
                )
                .map_err(read)?;
                let stat = rustix::fs::fstat(&opened).map_err(read)?;
                let mut bytes = Vec::new();
                std::fs::File::from(opened)
                    .read_to_end(&mut bytes)
                    .map_err(|error| failure("read", &full, &error))?;
                Ok(Some(Found::File {
                    bytes,
                    executable: stat.st_mode & 0o111 != 0,
                }))
            }
        }
    }

    pub(super) fn put(base: &Path, path: &Path, put: Put<'_>) -> Result<()> {
        let full = base.join(path);
        let write = |errno| refused("write", &full, errno);
        let folder = holder("write", base, path, /* create */ true)?
            .ok_or_else(|| blocked("write", &full, "a folder on its way cannot be made"))?;
        let name = last(path);
        if kind(&folder, name).map_err(write)? == Some(FileType::Directory) {
            return Err(blocked("write", &full, "it is a folder"));
        }
        let partial = temporary(name);
        let made = match put {
            Put::File { bytes, executable } => {
                let mode = if executable { 0o777 } else { 0o666 };
                rustix::fs::openat(
                    &folder,
                    &partial,
                    OFlags::WRONLY
                        | OFlags::CREATE
                        | OFlags::EXCL
                        | OFlags::NOFOLLOW
                        | OFlags::CLOEXEC,
                    Mode::from_bits_truncate(mode),
                )
                .map_err(io::Error::from)
                .and_then(|opened| std::fs::File::from(opened).write_all(bytes))
            }
            Put::Link { target } => {
                rustix::fs::symlinkat(target, &folder, &partial).map_err(io::Error::from)
            }
        };
        let placed = made.and_then(|()| {
            rustix::fs::renameat(&folder, &partial, &folder, name).map_err(io::Error::from)
        });
        if let Err(error) = placed {
            let _ = rustix::fs::unlinkat(&folder, &partial, AtFlags::empty());
            return Err(failure("write", &full, &error));
        }
        Ok(())
    }

    pub(super) fn remove(base: &Path, path: &Path) -> Result<()> {
        let full = base.join(path);
        let Some(folder) = holder("remove", base, path, /* create */ false)? else {
            return Ok(());
        };
        let name = last(path);
        let remove = |errno| refused("remove", &full, errno);
        match kind(&folder, name).map_err(remove)? {
            None => Ok(()),
            Some(FileType::Directory) => Err(blocked("remove", &full, "it is a folder")),
            Some(_) => match rustix::fs::unlinkat(&folder, name, AtFlags::empty()) {
                Ok(()) | Err(Errno::NOENT) => Ok(()),
                Err(errno) => Err(remove(errno)),
            },
        }
    }
}

#[cfg(not(unix))]
mod calls {
    // The standard library has no call relative to an open folder here, so each folder on the way is checked without following links, then a temporary file in it is renamed into place.
    // The check and the call that uses the path are two steps here, so the check is not atomic: a link swapped in between them is followed.
    use std::fs;
    use std::io::ErrorKind;
    use std::path::{Path, PathBuf};

    use super::{names, temporary};
    use crate::error::{Error, Result};
    use crate::file::{Found, Kind, Put};
    use crate::real::files::{self, failure};

    fn blocked(action: &'static str, path: &Path, reason: &str) -> Error {
        Error::File {
            action,
            path: path.to_path_buf(),
            reason: reason.to_owned(),
        }
    }

    /// The folder that holds the last name of `path`, checked name by name
    /// without following a link, or `None` when a name is missing and
    /// `create` is false.
    fn holder(
        action: &'static str,
        base: &Path,
        path: &Path,
        create: bool,
    ) -> Result<Option<PathBuf>> {
        let names = names(action, base, path)?;
        let full = base.join(path);
        let mut folder = base.to_path_buf();
        for name in &names[..names.len() - 1] {
            folder.push(name);
            match fs::symlink_metadata(&folder) {
                Ok(metadata) if metadata.file_type().is_symlink() => {
                    return Err(blocked(
                        action,
                        &full,
                        "a name on its way is a symbolic link",
                    ));
                }
                Ok(metadata) if !metadata.is_dir() => {
                    return Err(blocked(action, &full, "a name on its way is a file"));
                }
                Ok(_) => {}
                Err(error) if error.kind() == ErrorKind::NotFound && create => {
                    fs::create_dir(&folder).map_err(|error| failure(action, &full, &error))?;
                }
                Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
                Err(error) => return Err(failure(action, &full, &error)),
            }
        }
        Ok(Some(folder))
    }

    pub(super) fn look(base: &Path, path: &Path) -> Result<Option<Found>> {
        let Some(folder) = holder("read", base, path, /* create */ false)? else {
            return Ok(None);
        };
        let at = folder.join(path.file_name().unwrap_or_default());
        let Some(metadata) = files::metadata(&at)? else {
            return Ok(None);
        };
        Ok(Some(match metadata.kind {
            Kind::Link => Found::Link {
                target: files::read_link(&at)?,
            },
            Kind::Folder => Found::Folder {
                entries: files::list(&at)?,
            },
            Kind::File => Found::File {
                bytes: fs::read(&at).map_err(|error| failure("read", &at, &error))?,
                executable: metadata.executable,
            },
        }))
    }

    pub(super) fn put(base: &Path, path: &Path, put: Put<'_>) -> Result<()> {
        let full = base.join(path);
        let folder = holder("write", base, path, /* create */ true)?
            .ok_or_else(|| blocked("write", &full, "a folder on its way cannot be made"))?;
        let name = path.file_name().unwrap_or_default();
        let at = folder.join(name);
        if files::metadata(&at)?.is_some_and(|metadata| metadata.kind == Kind::Folder) {
            return Err(blocked("write", &full, "it is a folder"));
        }
        let partial = folder.join(temporary(name));
        let made = match put {
            Put::File { bytes, .. } => fs::write(&partial, bytes),
            Put::Link { target } => files::link(target, &partial)
                .map_err(|_| std::io::Error::other("cannot make the link")),
        };
        if let Err(error) = made.and_then(|()| fs::rename(&partial, &at)) {
            let _ = fs::remove_file(&partial);
            return Err(failure("write", &full, &error));
        }
        Ok(())
    }

    pub(super) fn remove(base: &Path, path: &Path) -> Result<()> {
        let full = base.join(path);
        let Some(folder) = holder("remove", base, path, /* create */ false)? else {
            return Ok(());
        };
        let at = folder.join(path.file_name().unwrap_or_default());
        match files::metadata(&at)? {
            None => Ok(()),
            Some(metadata) if metadata.kind == Kind::Folder => {
                Err(blocked("remove", &full, "it is a folder"))
            }
            Some(_) => files::remove(&at),
        }
    }
}

/// What is at `path` below `base`, read with no link followed.
pub(crate) fn look(base: &Path, path: &Path) -> Result<Option<Found>> {
    calls::look(base, path)
}

/// Puts `put` at `path` below `base`, with no link followed.
pub(crate) fn put(base: &Path, path: &Path, put: Put<'_>) -> Result<()> {
    calls::put(base, path, put)
}

/// Removes the file or the link at `path` below `base`, with no link
/// followed.
pub(crate) fn remove(base: &Path, path: &Path) -> Result<()> {
    calls::remove(base, path)
}

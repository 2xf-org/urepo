//! File calls below a folder that never follow a symbolic link: each name
//! of the path is opened from the folder before it, so a link that appears
//! on the way while a call runs is refused, not followed.

use std::ffi::OsStr;
use std::path::{Component, Path};

use crate::error::{Error, Result};
use crate::file::{Created, Found, Put};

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

/// How many bytes a read of a file takes at a time.
const PIECE: usize = 64 * 1024;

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
    use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
    use std::path::Path;

    use rustix::fs::{AtFlags, Dir, FileType, Mode, OFlags, RenameFlags};
    use rustix::io::Errno;

    use super::{PIECE, names, temporary};
    use crate::error::{Error, Result};
    use crate::file::{Entry, Found, Kind, MODE_BITS, Put};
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

    /// The kind and the permission bits of `name` in `folder`, without
    /// following a link, or `None`.
    fn stat(folder: &OwnedFd, name: &OsStr) -> std::result::Result<Option<(FileType, u32)>, Errno> {
        match rustix::fs::statat(folder, name, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(stat) => Ok(Some((
                FileType::from_raw_mode(stat.st_mode),
                u32::from(stat.st_mode) & MODE_BITS,
            ))),
            Err(Errno::NOENT) => Ok(None),
            Err(errno) => Err(errno),
        }
    }

    /// The kind of `name` in `folder`, without following a link, or `None`.
    fn kind(folder: &OwnedFd, name: &OsStr) -> std::result::Result<Option<FileType>, Errno> {
        Ok(stat(folder, name)?.map(|(kind, _)| kind))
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
                let mode = u32::from(rustix::fs::fstat(&opened).map_err(read)?.st_mode) & MODE_BITS;
                Ok(Some(Found::Folder { entries, mode }))
            }
            Some(FileType::RegularFile) => {
                let (_, mode) = stat(&folder, name)
                    .map_err(read)?
                    .ok_or_else(|| blocked("read", &full, "it was removed while it was read"))?;
                Ok(Some(Found::File { mode }))
            }
            Some(_) => Ok(Some(Found::Other)),
        }
    }

    /// The regular file at `path` below `base`, opened with no link
    /// followed, and its permission bits, or `None` when nothing is there.
    /// Nothing but a regular file is ever opened.
    fn open_file(base: &Path, path: &Path) -> Result<Option<(std::fs::File, u32)>> {
        let full = base.join(path);
        let Some(folder) = holder("read", base, path, /* create */ false)? else {
            return Ok(None);
        };
        let name = last(path);
        let read = |errno| refused("read", &full, errno);
        match kind(&folder, name).map_err(read)? {
            None => return Ok(None),
            Some(FileType::RegularFile) => {}
            Some(FileType::Symlink) => return Err(blocked("read", &full, "it is a symbolic link")),
            Some(_) => return Err(blocked("read", &full, "it is not a regular file")),
        }
        let opened = rustix::fs::openat(
            &folder,
            name,
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK,
            Mode::empty(),
        )
        .map_err(read)?;
        let stat = rustix::fs::fstat(&opened).map_err(read)?;
        if FileType::from_raw_mode(stat.st_mode) != FileType::RegularFile {
            return Err(blocked("read", &full, "it is not a regular file"));
        }
        Ok(Some((
            std::fs::File::from(opened),
            u32::from(stat.st_mode) & MODE_BITS,
        )))
    }

    pub(super) fn read(
        base: &Path,
        path: &Path,
        each: &mut dyn FnMut(&[u8]),
    ) -> Result<Option<u32>> {
        let full = base.join(path);
        let Some((mut file, mode)) = open_file(base, path)? else {
            return Ok(None);
        };
        pieces(&mut file, each).map_err(|error| failure("read", &full, &error))?;
        Ok(Some(mode))
    }

    pub(super) fn copy(
        base: &Path,
        path: &Path,
        to: &Path,
        each: &mut dyn FnMut(&[u8]),
    ) -> Result<Option<u32>> {
        let full = base.join(path);
        let Some((mut file, mode)) = open_file(base, path)? else {
            return Ok(None);
        };
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent).map_err(|error| failure("write", to, &error))?;
        }
        let mut copy = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(to)
            .map_err(|error| failure("write", to, &error))?;
        let mut sparse = Sparse::new(&mut copy);
        let mut written = Ok(());
        let read = pieces(&mut file, &mut |piece| {
            each(piece);
            if written.is_ok() {
                written = sparse.write(piece);
            }
        });
        if written.is_ok() {
            written = sparse.finish();
        }
        if let Err(error) = read {
            let _ = std::fs::remove_file(to);
            return Err(failure("read", &full, &error));
        }
        if let Err(error) = written {
            let _ = std::fs::remove_file(to);
            return Err(failure("write", to, &error));
        }
        Ok(Some(mode))
    }

    /// Writes pieces to a new file, and leaves a hole for each piece that
    /// holds only zeros, so that a sparse file stays sparse where the disk
    /// allows it.
    struct Sparse<'file> {
        file: &'file mut std::fs::File,
        /// The bytes of zeros that are not written yet.
        hole: u64,
        /// The length of the file when it is whole.
        length: u64,
    }

    impl<'file> Sparse<'file> {
        fn new(file: &'file mut std::fs::File) -> Self {
            Self {
                file,
                hole: 0,
                length: 0,
            }
        }

        fn write(&mut self, piece: &[u8]) -> io::Result<()> {
            let size = piece.len() as u64;
            self.length += size;
            if piece.iter().all(|&byte| byte == 0) {
                self.hole += size;
                return Ok(());
            }
            if self.hole > 0 {
                let hole = i64::try_from(self.hole).map_err(io::Error::other)?;
                io::Seek::seek(self.file, io::SeekFrom::Current(hole))?;
                self.hole = 0;
            }
            self.file.write_all(piece)
        }

        /// Gives the file its whole length, with a hole at its end.
        fn finish(self) -> io::Result<()> {
            if self.hole > 0 {
                self.file.set_len(self.length)?;
            }
            Ok(())
        }
    }

    /// Reads `file` to its end, and gives each piece to `each`.
    fn pieces(file: &mut std::fs::File, each: &mut dyn FnMut(&[u8])) -> io::Result<()> {
        let mut buffer = vec![0; PIECE];
        loop {
            match file.read(&mut buffer) {
                Ok(0) => return Ok(()),
                Ok(read) => each(&buffer[..read]),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
    }

    pub(super) fn create_private_folder(path: &Path) -> Result<()> {
        if std::fs::symlink_metadata(path).is_ok() {
            return std::fs::create_dir_all(path).map_err(|error| failure("create", path, &error));
        }
        std::fs::create_dir_all(path).map_err(|error| failure("create", path, &error))?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
            .map_err(|error| failure("create", path, &error))
    }

    pub(super) fn put(base: &Path, path: &Path, put: Put<'_>, replace: bool) -> Result<()> {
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
            Put::File { from, mode } => std::fs::File::open(from).and_then(|mut source| {
                let opened = rustix::fs::openat(
                    &folder,
                    &partial,
                    OFlags::WRONLY
                        | OFlags::CREATE
                        | OFlags::EXCL
                        | OFlags::NOFOLLOW
                        | OFlags::CLOEXEC,
                    Mode::from_bits_truncate(0o600),
                )?;
                let mut copy = std::fs::File::from(opened);
                let mut sparse = Sparse::new(&mut copy);
                let mut written = Ok(());
                pieces(&mut source, &mut |piece| {
                    if written.is_ok() {
                        written = sparse.write(piece);
                    }
                })?;
                written.and_then(|()| sparse.finish())?;
                copy.set_permissions(std::fs::Permissions::from_mode(mode & MODE_BITS))?;
                Ok(())
            }),
            Put::Link { target } => {
                rustix::fs::symlinkat(target, &folder, &partial).map_err(io::Error::from)
            }
        };
        let flags = if replace {
            RenameFlags::empty()
        } else {
            RenameFlags::NOREPLACE
        };
        let placed = made.and_then(|()| {
            rustix::fs::renameat_with(&folder, &partial, &folder, name, flags)
                .map_err(io::Error::from)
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
            Some(FileType::Directory) => {
                match rustix::fs::unlinkat(&folder, name, AtFlags::REMOVEDIR) {
                    Ok(()) | Err(Errno::NOENT) => Ok(()),
                    Err(Errno::NOTEMPTY | Errno::EXIST) => {
                        Err(blocked("remove", &full, "it is a folder that is not empty"))
                    }
                    Err(errno) => Err(remove(errno)),
                }
            }
            Some(_) => match rustix::fs::unlinkat(&folder, name, AtFlags::empty()) {
                Ok(()) | Err(Errno::NOENT) => Ok(()),
                Err(errno) => Err(remove(errno)),
            },
        }
    }
    pub(super) fn set_folder_mode(base: &Path, path: &Path, mode: u32) -> Result<()> {
        let full = base.join(path);
        let write = |errno| refused("write", &full, errno);
        let folder = holder("write", base, path, /* create */ false)?
            .ok_or_else(|| blocked("write", &full, "it is not there"))?;
        let opened =
            rustix::fs::openat(&folder, last(path), FOLDER, Mode::empty()).map_err(write)?;
        std::fs::File::from(opened)
            .set_permissions(std::fs::Permissions::from_mode(mode & MODE_BITS))
            .map_err(|error| failure("write", &full, &error))
    }
}

#[cfg(not(unix))]
mod calls {
    // The standard library has no call relative to an open folder here, so each folder on the way is checked without following links, then a temporary file in it is renamed into place.
    // The check and the call that uses the path are two steps here, so the check is not atomic: a link swapped in between them is followed, and an entry made in between is replaced by a write that must not replace.
    use std::fs;
    use std::io::{ErrorKind, Read as _, Write as _};
    use std::path::{Path, PathBuf};

    use super::{PIECE, names, temporary};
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
                mode: 0o755,
            },
            Kind::File => Found::File {
                mode: if metadata.executable { 0o755 } else { 0o644 },
            },
        }))
    }

    /// The regular file at `path` below `base`, opened, and its permission
    /// bits, or `None` when nothing is there.
    fn open_file(base: &Path, path: &Path) -> Result<Option<(fs::File, u32)>> {
        let Some(folder) = holder("read", base, path, /* create */ false)? else {
            return Ok(None);
        };
        let at = folder.join(path.file_name().unwrap_or_default());
        match fs::symlink_metadata(&at) {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(failure("read", &at, &error)),
            Ok(metadata) if !metadata.is_file() => {
                Err(blocked("read", &at, "it is not a regular file"))
            }
            Ok(metadata) => {
                let mode = if metadata.permissions().readonly() {
                    0o444
                } else {
                    0o644
                };
                let file = fs::File::open(&at).map_err(|error| failure("read", &at, &error))?;
                Ok(Some((file, mode)))
            }
        }
    }

    fn pieces(file: &mut fs::File, each: &mut dyn FnMut(&[u8])) -> std::io::Result<()> {
        let mut buffer = vec![0; PIECE];
        loop {
            match file.read(&mut buffer)? {
                0 => return Ok(()),
                read => each(&buffer[..read]),
            }
        }
    }

    pub(super) fn read(
        base: &Path,
        path: &Path,
        each: &mut dyn FnMut(&[u8]),
    ) -> Result<Option<u32>> {
        let full = base.join(path);
        let Some((mut file, mode)) = open_file(base, path)? else {
            return Ok(None);
        };
        pieces(&mut file, each).map_err(|error| failure("read", &full, &error))?;
        Ok(Some(mode))
    }

    pub(super) fn copy(
        base: &Path,
        path: &Path,
        to: &Path,
        each: &mut dyn FnMut(&[u8]),
    ) -> Result<Option<u32>> {
        let full = base.join(path);
        let Some((mut file, mode)) = open_file(base, path)? else {
            return Ok(None);
        };
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent).map_err(|error| failure("write", to, &error))?;
        }
        let mut copy = fs::File::create_new(to).map_err(|error| failure("write", to, &error))?;
        let mut sparse = Sparse::new(&mut copy);
        let mut written = Ok(());
        let read = pieces(&mut file, &mut |piece| {
            each(piece);
            if written.is_ok() {
                written = sparse.write(piece);
            }
        });
        if written.is_ok() {
            written = sparse.finish();
        }
        if let Err(error) = read {
            let _ = fs::remove_file(to);
            return Err(failure("read", &full, &error));
        }
        if let Err(error) = written {
            let _ = fs::remove_file(to);
            return Err(failure("write", to, &error));
        }
        Ok(Some(mode))
    }

    pub(super) fn create_private_folder(path: &Path) -> Result<()> {
        fs::create_dir_all(path).map_err(|error| failure("create", path, &error))
    }

    pub(super) fn put(base: &Path, path: &Path, put: Put<'_>, replace: bool) -> Result<()> {
        let full = base.join(path);
        let folder = holder("write", base, path, /* create */ true)?
            .ok_or_else(|| blocked("write", &full, "a folder on its way cannot be made"))?;
        let name = path.file_name().unwrap_or_default();
        let at = folder.join(name);
        match files::metadata(&at)? {
            Some(metadata) if metadata.kind == Kind::Folder => {
                return Err(blocked("write", &full, "it is a folder"));
            }
            Some(_) if !replace => return Err(blocked("write", &full, "an entry is there")),
            _ => {}
        }
        let partial = folder.join(temporary(name));
        let made = match put {
            Put::File { from, .. } => fs::copy(from, &partial).map(|_| ()),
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
            Some(metadata) if metadata.kind == Kind::Folder => fs::remove_dir(&at)
                .map_err(|_| blocked("remove", &full, "it is a folder that is not empty")),
            Some(_) => files::remove(&at),
        }
    }

    pub(super) fn set_folder_mode(_base: &Path, _path: &Path, _mode: u32) -> Result<()> {
        Ok(())
    }
}

/// Gives the folder at `path` below `base` the permission bits `mode`,
/// with no link followed.
pub(crate) fn set_folder_mode(base: &Path, path: &Path, mode: u32) -> Result<()> {
    calls::set_folder_mode(base, path, mode)
}

/// What is at `path` below `base`, read with no link followed.
pub(crate) fn look(base: &Path, path: &Path) -> Result<Option<Found>> {
    calls::look(base, path)
}

/// Reads the regular file at `path` below `base` in pieces, with no link
/// followed.
pub(crate) fn read(base: &Path, path: &Path, each: &mut dyn FnMut(&[u8])) -> Result<Option<u32>> {
    calls::read(base, path, each)
}

/// Copies the regular file at `path` below `base` to the new file `to`.
pub(crate) fn copy(
    base: &Path,
    path: &Path,
    to: &Path,
    each: &mut dyn FnMut(&[u8]),
) -> Result<Option<u32>> {
    calls::copy(base, path, to, each)
}

/// Makes the folder `path` so that only its owner can open it.
pub(crate) fn create_private_folder(path: &Path) -> Result<()> {
    calls::create_private_folder(path)
}

/// Makes the private folder `path` only when no entry has its name.
pub(crate) fn create_new_folder(path: &Path) -> Result<Created> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| super::files::failure("create", parent, &error))?;
    }
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    match builder.create(path) {
        Ok(()) => Ok(Created::New),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(Created::Existed),
        Err(error) => Err(super::files::failure("create", path, &error)),
    }
}

/// Puts `put` at `path` below `base`, with no link followed. Without
/// `replace`, an entry at `path` is kept, and the call fails.
pub(crate) fn put(base: &Path, path: &Path, put: Put<'_>, replace: bool) -> Result<()> {
    calls::put(base, path, put, replace)
}

/// Removes the file or the link at `path` below `base`, with no link
/// followed.
pub(crate) fn remove(base: &Path, path: &Path) -> Result<()> {
    calls::remove(base, path)
}

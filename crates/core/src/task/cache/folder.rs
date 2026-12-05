//! The folder of the cache on this machine, `~/.urepo/cache`, which only
//! its owner can open.
//!
//! - `tasks/<name>.json` is the entry of a result, and `files/<hash>` holds
//!   the bytes of each file of an entry, named by their hash. The forge
//!   keeps these two folders between the runs of CI.
//! - `machine/tasks/` and `machine/files/` hold the results that never
//!   leave this machine, such as those of a task with `secrets`.
//! - `last/<name>.json` holds the inputs of the last run of a task that
//!   passed, `machine/written/<name>.json` the files that urepo last put in
//!   the outputs of a task in one clone, and `machine/installs/<name>` what the
//!   dependencies of a workspace were installed from.
//!
//! Every name is a hash that urepo computes, so no name that a person wrote
//! becomes a path. An entry is written beside its place and renamed into
//! it, after the files that it names, so that a reader sees a whole entry
//! or none. A file is checked against its hash each time that urepo reads
//! it, and a file that is not what its name says counts as not there.

use std::path::{Path, PathBuf};

use urepo_sys::{Sys, partial, replace};

use crate::task::cache::entry::{Entry, is_hash};

/// Where the results of one kind live: in the folder, or in `machine/`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    /// Results that the forge and the bucket can keep too.
    Shared,
    /// Results that never leave this machine.
    Machine,
}

impl Side {
    /// The side of a result that stays on this machine when `machine` says
    /// so.
    pub(crate) const fn of(machine: bool) -> Self {
        if machine { Self::Machine } else { Self::Shared }
    }
}

/// The folder of the cache.
pub(crate) struct Folder<'sys> {
    sys: &'sys dyn Sys,
    path: PathBuf,
}

impl<'sys> Folder<'sys> {
    /// The cache in the folder `path`.
    pub(crate) const fn new(sys: &'sys dyn Sys, path: PathBuf) -> Self {
        Self { sys, path }
    }

    /// The folder itself.
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Makes the folder, so that only its owner can open it.
    ///
    /// # Errors
    ///
    /// When the folder cannot be made.
    pub(crate) fn open(&self) -> urepo_sys::Result<()> {
        self.sys.create_private_folder(&self.path)
    }

    /// The folder of `side`.
    pub(crate) fn side(&self, side: Side) -> PathBuf {
        match side {
            Side::Shared => self.path.clone(),
            Side::Machine => self.path.join("machine"),
        }
    }

    /// The path of the entry `name`.
    pub(crate) fn entry_path(&self, side: Side, name: &str) -> PathBuf {
        self.side(side).join("tasks").join(format!("{name}.json"))
    }

    /// The folder of the files of `side`.
    pub(crate) fn files(&self, side: Side) -> PathBuf {
        self.side(side).join("files")
    }

    /// The bytes of the entry `name`, or `None`.
    pub(crate) fn entry_bytes(&self, side: Side, name: &str) -> Option<Vec<u8>> {
        self.sys.read(&self.entry_path(side, name)).ok()
    }

    /// Keeps `entry` as the entry `name`, in one step.
    ///
    /// # Errors
    ///
    /// When it cannot be written.
    pub(crate) fn write_entry(
        &self,
        side: Side,
        name: &str,
        entry: &Entry,
    ) -> urepo_sys::Result<()> {
        self.write(&self.entry_path(side, name), &entry.json())
    }

    /// Forgets the entry `name`, which is damaged or names a file that the
    /// cache does not have.
    pub(crate) fn forget_entry(&self, side: Side, name: &str) {
        let _gone = self.sys.remove(&self.entry_path(side, name));
    }

    /// Whether the cache holds the bytes of `hash`, checked against it. A
    /// file that is not what its name says is removed.
    pub(crate) fn has(&self, side: Side, hash: &str) -> bool {
        let files = self.files(side);
        let mut hasher = blake3::Hasher::new();
        let read = self.sys.read_below(&files, Path::new(hash), &mut |piece| {
            hasher.update(piece);
        });
        match read {
            Ok(Some(_)) if hasher.finalize().to_hex().as_str() == hash => true,
            Ok(None) => false,
            _ => {
                let _gone = self.sys.remove(&files.join(hash));
                false
            }
        }
    }

    /// The path of the bytes of `hash`.
    pub(crate) fn file_path(&self, side: Side, hash: &str) -> PathBuf {
        self.files(side).join(hash)
    }

    /// Copies the regular file at `path` below `root` into the cache, and
    /// returns its hash and its permission bits, or `None` when nothing is
    /// there. The bytes that the hash names are exactly the bytes copied.
    ///
    /// # Errors
    ///
    /// When the file cannot be read, or the copy cannot be written.
    pub(crate) fn keep_file(
        &self,
        side: Side,
        root: &Path,
        path: &Path,
    ) -> urepo_sys::Result<Option<(String, u32)>> {
        let files = self.files(side);
        let temporary = partial(&files.join("file"), self.sys.random());
        let mut hasher = blake3::Hasher::new();
        let copied = self.sys.copy_below(root, path, &temporary, &mut |piece| {
            hasher.update(piece);
        });
        let mode = match copied {
            Ok(Some(mode)) => mode,
            Ok(None) => return Ok(None),
            Err(error) => {
                let _gone = self.sys.remove(&temporary);
                return Err(error);
            }
        };
        let hash = hasher.finalize().to_hex().to_string();
        if let Err(error) = self.sys.rename(&temporary, &files.join(&hash)) {
            let _gone = self.sys.remove(&temporary);
            return Err(error);
        }
        Ok(Some((hash, mode)))
    }

    /// Keeps `bytes`, which a bucket gave for `hash`, when they are what the
    /// hash names.
    ///
    /// # Errors
    ///
    /// When the bytes are not what the hash names, or cannot be written.
    pub(crate) fn keep_bytes(&self, side: Side, hash: &str, bytes: &[u8]) -> urepo_sys::Result<()> {
        let path = self.file_path(side, hash);
        if !is_hash(hash) || crate::hash::bytes(bytes) != hash {
            return Err(urepo_sys::Error::File {
                action: "keep",
                path,
                reason: "its bytes are not what their name says".to_owned(),
            });
        }
        self.write(&path, bytes)
    }

    /// The bytes of `hash`, when they are what the hash names.
    pub(crate) fn bytes(&self, side: Side, hash: &str) -> Option<Vec<u8>> {
        let bytes = self.sys.read(&self.file_path(side, hash)).ok()?;
        (crate::hash::bytes(&bytes) == hash).then_some(bytes)
    }

    /// The bytes of the small file `path` in the folder, or `None`.
    pub(crate) fn read(&self, path: &Path) -> Option<Vec<u8>> {
        self.sys.read(&self.path.join(path)).ok()
    }

    /// Writes `bytes` at `path`, in one step, with the folders above it.
    ///
    /// # Errors
    ///
    /// When it cannot be written.
    pub(crate) fn write(&self, path: &Path, bytes: &[u8]) -> urepo_sys::Result<()> {
        let path = self.path.join(path);
        if let Some(parent) = path.parent() {
            self.sys.create_folder(parent)?;
        }
        replace(self.sys, &path, bytes)
    }
}

//! The archive of a task's outputs.

use std::collections::BTreeSet;
use std::io::Read as _;
use std::path::Path;

use tar::{EntryType, Header};
use urepo_sys::{Kind, Sys};

use crate::git::Tracked;
use crate::key::PathSelector;
use crate::model::{Hash, relative_path};
use crate::store::store_error::StoreError;

/// The files a task's `outputs` select, packed as a tar archive with paths
/// relative to the project folder.
///
/// The archive is deterministic: paths are sorted, and each entry keeps only
/// its path, its bytes and its executable bit, with no time or owner. Equal
/// outputs give equal archives and so one blob.
///
/// Version 1 builds the archive in memory from bytes read through `Sys`, so
/// outputs must fit in memory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Archive {
    bytes: Vec<u8>,
    hash: Hash,
}

/// One file of an archive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchivedFile {
    /// The path relative to the project folder, written with `/`.
    pub path: String,
    /// Whether the file has its executable bit set.
    pub executable: bool,
    /// Its contents.
    pub bytes: Vec<u8>,
}

impl Archive {
    /// Packs the files under the absolute project `folder` that the globs
    /// `outputs` select. A glob without wildcards names a file, or a folder
    /// and everything in it.
    ///
    /// Only a task with `cache = true` is ever packed, so every output that
    /// git tracks is refused.
    ///
    /// # Errors
    ///
    /// When a glob is not one, an output is tracked, or the world refuses to
    /// list or read a file.
    pub fn pack(
        sys: &dyn Sys,
        folder: &Path,
        outputs: &[String],
        tracked: &Tracked,
    ) -> Result<Self, StoreError> {
        let mut paths = BTreeSet::new();
        for glob in outputs {
            let selector = PathSelector::new(glob).map_err(|reason| StoreError::Pattern {
                folder: folder.to_path_buf(),
                pattern: glob.clone(),
                reason,
            })?;
            let base = PathSelector::fixed_prefix(glob);
            match sys.metadata(&folder.join(&base))? {
                Some(metadata) if metadata.kind == Kind::Folder => {
                    let mut found = BTreeSet::new();
                    walk(sys, folder, &base, &mut found)?;
                    paths.extend(found.into_iter().filter(|path| selector.selects(path)));
                }
                Some(_) if selector.selects(&base) => {
                    paths.insert(base);
                }
                Some(_) | None => {}
            }
        }
        let mut files = Vec::with_capacity(paths.len());
        for path in paths {
            if tracked.contains(&path) {
                return Err(StoreError::TrackedOutput {
                    folder: folder.to_path_buf(),
                    path,
                });
            }
            let absolute = folder.join(&path);
            let executable = sys
                .metadata(&absolute)?
                .is_some_and(|metadata| metadata.executable);
            let bytes = sys.read(&absolute)?;
            files.push(ArchivedFile {
                path,
                executable,
                bytes,
            });
        }
        Ok(Self::from_files(&files))
    }

    /// The archive of `files`, which must have distinct paths.
    ///
    /// # Panics
    ///
    /// When a path cannot be written in a tar archive, such as an empty one.
    #[must_use]
    pub fn from_files(files: &[ArchivedFile]) -> Self {
        let mut sorted: Vec<&ArchivedFile> = files.iter().collect();
        sorted.sort_by(|left, right| left.path.cmp(&right.path));
        let capacity = sorted
            .iter()
            .map(|file| 512 + file.bytes.len().next_multiple_of(512))
            .sum::<usize>()
            + 1024;
        let mut builder = tar::Builder::new(Vec::with_capacity(capacity));
        for file in sorted {
            let mut header = Header::new_gnu();
            header.set_entry_type(EntryType::Regular);
            header.set_mode(if file.executable { 0o755 } else { 0o644 });
            header.set_size(file.bytes.len() as u64);
            header.set_mtime(0);
            header.set_uid(0);
            header.set_gid(0);
            builder
                .append_data(&mut header, &file.path, file.bytes.as_slice())
                .expect("an output's path is relative and not empty");
        }
        let bytes = builder
            .into_inner()
            .expect("a tar archive in memory always finishes");
        let hash = Hash::of(&bytes);
        Self { bytes, hash }
    }

    /// Reads back the archive whose bytes are `bytes`.
    ///
    /// # Errors
    ///
    /// When the bytes are not a tar archive of regular files with relative
    /// paths that stay inside the project folder.
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self, StoreError> {
        let hash = Hash::of(&bytes);
        unpack(&bytes, hash)?;
        Ok(Self { bytes, hash })
    }

    /// Unpacks the files of a tar archive whose content hash was already
    /// verified as `hash`, avoiding a second full-archive hash pass.
    ///
    /// # Errors
    ///
    /// As [`Archive::from_bytes`].
    pub(crate) fn unpack_verified(
        bytes: &[u8],
        hash: Hash,
    ) -> Result<Vec<ArchivedFile>, StoreError> {
        unpack(bytes, hash)
    }

    /// The hash of the archive, which names its blob and is the record's
    /// `outputs`.
    #[must_use]
    pub const fn hash(&self) -> Hash {
        self.hash
    }

    /// The bytes of the archive.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The files of the archive, in its order.
    ///
    /// # Errors
    ///
    /// As [`Archive::from_bytes`].
    pub fn files(&self) -> Result<Vec<ArchivedFile>, StoreError> {
        unpack(&self.bytes, self.hash)
    }
}

/// Validates and reads every regular file of `bytes` in a single pass.
fn unpack(bytes: &[u8], hash: Hash) -> Result<Vec<ArchivedFile>, StoreError> {
    let refuse = |reason: String| StoreError::Archive { hash, reason };
    let mut archive = tar::Archive::new(bytes);
    let mut files = Vec::new();
    for entry in archive
        .entries()
        .map_err(|error| refuse(error.to_string()))?
    {
        let mut entry = entry.map_err(|error| refuse(error.to_string()))?;
        if entry.header().entry_type() != EntryType::Regular {
            return Err(refuse("it holds an entry that is not a file".to_owned()));
        }
        let path = entry.path().map_err(|error| refuse(error.to_string()))?;
        let path = inside(&path)
            .ok_or_else(|| refuse(format!("{} leaves the project folder", path.display())))?;
        let mode = entry
            .header()
            .mode()
            .map_err(|error| refuse(error.to_string()))?;
        let hint = usize::try_from(entry.size())
            .unwrap_or(bytes.len())
            .min(bytes.len());
        let mut contents = Vec::with_capacity(hint);
        entry
            .read_to_end(&mut contents)
            .map_err(|error| refuse(error.to_string()))?;
        files.push(ArchivedFile {
            path,
            executable: mode & 0o111 != 0,
            bytes: contents,
        });
    }
    Ok(files)
}

/// Adds every file under `relative`, a folder inside the absolute `folder`,
/// without `.git`.
fn walk(
    sys: &dyn Sys,
    folder: &Path,
    relative: &str,
    found: &mut BTreeSet<String>,
) -> Result<(), StoreError> {
    for entry in sys.list(&folder.join(relative))? {
        if entry.name == ".git" {
            continue;
        }
        let path = relative_path::join(relative, &entry.name);
        match entry.kind {
            Kind::Folder => walk(sys, folder, &path, found)?,
            Kind::File | Kind::Link => {
                found.insert(path);
            }
        }
    }
    Ok(())
}

/// `path` written with `/`, when it is relative, UTF-8, non-empty, and stays
/// inside its folder.
fn inside(path: &Path) -> Option<String> {
    let safe = relative_path::safe_relative(path)?;
    if safe.as_os_str().is_empty() {
        return None;
    }
    safe.to_str()?;
    Some(relative_path::slashed(&safe))
}

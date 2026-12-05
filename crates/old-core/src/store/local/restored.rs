//! Restoring a record's outputs into the workspace.

use std::path::{Path, PathBuf};

use serde::Serialize;
use urepo_sys::{Kind, Sys};

use crate::store::local::local_store::LocalStore;
use crate::store::records::archive::Archive;
use crate::store::records::object_name;
use crate::store::records::record::Record;
use crate::store::store_error::StoreError;

/// What restoring a record's outputs did.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Restored {
    /// The outputs written, relative to the project folder.
    pub written: Vec<String>,
    /// The outputs that already held the right content and were left
    /// untouched, with their modification times.
    pub untouched: Vec<String>,
}

impl LocalStore<'_> {
    /// Restores the outputs of `record` under the absolute project `folder`.
    ///
    /// The archive is unpacked once into the store, under `v1/trees/`, and
    /// each output is copied from there with [`Sys::copy`](urepo_sys::Sys::copy),
    /// which clones the file where the file system supports it and copies it
    /// otherwise, and never hard-links it, so an edit in a worktree cannot
    /// damage the store. An output whose content and executable bit already
    /// match is left untouched. A file the outputs do not name is left as it
    /// is.
    ///
    /// # Errors
    ///
    /// When the outputs' blob is missing or damaged, a folder stands where
    /// an output goes, or a write fails.
    pub async fn restore(&self, record: &Record, folder: &Path) -> Result<Restored, StoreError> {
        let tree = self.unpacked(record).await?;
        let sys = self.disk().sys();
        let mut files = Vec::new();
        list_files(sys, &tree, "", &mut files)?;
        let mut restored = Restored::default();
        for path in files {
            let source = tree.join(&path);
            let target = folder.join(&path);
            let source_meta = sys.metadata(&source)?;
            let wanted = source_meta
                .as_ref()
                .is_some_and(|metadata| metadata.executable);
            let source_size = source_meta.map(|metadata| metadata.size);
            match sys.metadata(&target)? {
                Some(metadata) if metadata.kind == Kind::Folder => {
                    return Err(StoreError::Restore {
                        path: target,
                        reason: "a folder is in the way".to_owned(),
                    });
                }
                Some(metadata)
                    if metadata.kind == Kind::File
                        && metadata.executable == wanted
                        && source_size == Some(metadata.size)
                        && sys.read(&target)? == sys.read(&source)? =>
                {
                    restored.untouched.push(path);
                    continue;
                }
                Some(_) | None => {}
            }
            if let Some(parent) = target.parent() {
                sys.create_folder(parent)?;
            }
            sys.copy(&source, &target)?;
            restored.written.push(path);
        }
        Ok(restored)
    }

    /// The folder that holds the record's outputs unpacked, which this
    /// unpacks first when it is not there: into a temporary folder, then
    /// renamed into place, so that a tree that exists is whole.
    async fn unpacked(&self, record: &Record) -> Result<PathBuf, StoreError> {
        let disk = self.disk();
        let sys = disk.sys();
        let name = object_name::tree(&record.outputs);
        let tree = disk.path(&name);
        if sys.metadata(&tree)?.is_some() {
            return Ok(tree);
        }
        let content =
            self.records()
                .blob(&record.outputs)
                .await?
                .ok_or(StoreError::MissingBlob {
                    hash: record.outputs,
                })?;
        let files = Archive::unpack_verified(&content, record.outputs)?;
        let _ = urepo_sys::place_folder(sys, &tree, |staging| -> Result<(), StoreError> {
            for file in &files {
                let path = staging.join(&file.path);
                sys.write_new(&path, &file.bytes)?;
                if file.executable {
                    sys.set_executable(&path, true)?;
                }
            }
            Ok(())
        })?;
        Ok(tree)
    }
}

/// Adds the files under `relative` in the absolute `folder`, written with
/// `/`.
fn list_files(
    sys: &dyn Sys,
    folder: &Path,
    relative: &str,
    files: &mut Vec<String>,
) -> Result<(), StoreError> {
    for entry in sys.list(&folder.join(relative))? {
        let path = if relative.is_empty() {
            entry.name
        } else {
            format!("{relative}/{}", entry.name)
        };
        if entry.kind == Kind::Folder {
            list_files(sys, folder, &path, files)?;
        } else {
            files.push(path);
        }
    }
    Ok(())
}

//! A store's objects in a folder of this machine.

use std::path::{Path, PathBuf};

use urepo_sys::{BoxFuture, Created, Kind, Sys};

use crate::store::objects::{ObjectEntry, Objects};
use crate::store::store_error::StoreError;

/// The objects of a store in a folder, such as `~/.urepo/store`, which
/// holds `v1/`.
///
/// A conditional write is [`Sys::write_new`], which writes a temporary file
/// and links it into place, so that the object appears whole or not at all
/// and the first of two writers wins. A replacement writes a temporary file
/// and renames it over the object.
pub struct Disk<'sys> {
    sys: &'sys dyn Sys,
    root: PathBuf,
}

impl<'sys> Disk<'sys> {
    /// The objects in the folder `root`.
    #[must_use]
    pub const fn new(sys: &'sys dyn Sys, root: PathBuf) -> Self {
        Self { sys, root }
    }

    /// The folder that holds `v1/`.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The path of the object `name`.
    pub(crate) fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    /// The world the objects live in.
    pub(crate) fn sys(&self) -> &'sys dyn Sys {
        self.sys
    }

    /// Writes the object `name` in place of the one there, so that a reader
    /// sees the old bytes or the new ones.
    pub(crate) fn replace(&self, name: &str, bytes: &[u8]) -> Result<(), StoreError> {
        Ok(urepo_sys::replace(self.sys, &self.path(name), bytes)?)
    }

    /// Removes the object or folder `name`.
    pub(crate) fn remove(&self, name: &str) -> Result<(), StoreError> {
        Ok(self.sys.remove(&self.path(name))?)
    }

    /// Every file whose name starts with `prefix`, temporary files included,
    /// sorted by name.
    pub(crate) fn files(&self, prefix: &str) -> Result<Vec<ObjectEntry>, StoreError> {
        let (folder, _) = prefix.rsplit_once('/').unwrap_or(("", prefix));
        let mut found = Vec::new();
        self.walk(folder, prefix, &mut found)?;
        Ok(found)
    }

    /// Adds the files under `folder` whose names start with `prefix`.
    fn walk(
        &self,
        folder: &str,
        prefix: &str,
        found: &mut Vec<ObjectEntry>,
    ) -> Result<(), StoreError> {
        let entries = match self.sys.list(&self.path(folder)) {
            Ok(entries) => entries,
            Err(urepo_sys::Error::NotFound { .. }) => return Ok(()),
            Err(error) => return Err(error.into()),
        };
        for entry in entries {
            let name = if folder.is_empty() {
                entry.name
            } else {
                format!("{folder}/{}", entry.name)
            };
            match entry.kind {
                Kind::Folder if prefix.starts_with(&name) || name.starts_with(prefix) => {
                    self.walk(&name, prefix, found)?;
                }
                Kind::Folder => {}
                Kind::File | Kind::Link if name.starts_with(prefix) => {
                    if let Some(metadata) = self.sys.metadata(&self.path(&name))? {
                        found.push(ObjectEntry {
                            name,
                            size: metadata.size,
                            modified: metadata.modified,
                        });
                    }
                }
                Kind::File | Kind::Link => {}
            }
        }
        Ok(())
    }
}

impl Objects for Disk<'_> {
    fn get<'call>(
        &'call self,
        name: &'call str,
    ) -> BoxFuture<'call, Result<Option<Vec<u8>>, StoreError>> {
        Box::pin(async move {
            match self.sys.read(&self.path(name)) {
                Ok(bytes) => Ok(Some(bytes)),
                Err(urepo_sys::Error::NotFound { .. }) => Ok(None),
                Err(error) => Err(error.into()),
            }
        })
    }

    fn put_if_absent<'call>(
        &'call self,
        name: &'call str,
        bytes: &'call [u8],
    ) -> BoxFuture<'call, Result<Created, StoreError>> {
        Box::pin(async move { Ok(self.sys.write_new(&self.path(name), bytes)?) })
    }

    fn exists<'call>(&'call self, name: &'call str) -> BoxFuture<'call, Result<bool, StoreError>> {
        Box::pin(async move {
            Ok(self
                .sys
                .metadata(&self.path(name))?
                .is_some_and(|metadata| metadata.kind != Kind::Folder))
        })
    }

    fn list<'call>(
        &'call self,
        prefix: &'call str,
    ) -> BoxFuture<'call, Result<Vec<ObjectEntry>, StoreError>> {
        Box::pin(async move {
            let mut entries = self.files(prefix)?;
            entries.retain(|entry| !entry.name.contains(urepo_sys::PARTIAL));
            Ok(entries)
        })
    }
}

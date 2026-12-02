//! Read-only layered access over the local store and the remote prefixes in
//! lookup order, without copying hits locally.

use std::collections::BTreeMap;
use std::iter;

use urepo_sys::{BoxFuture, Created};

use crate::store::objects::{ObjectEntry, Objects};
use crate::store::remote::remote_objects::RemoteObjects;
use crate::store::store_error::StoreError;

/// Several places that keep objects, read as one: an object is the first
/// layer's that has it. Dry resolutions in continuous integration read the
/// store through this so a record written to the bucket by another job counts
/// without being copied to this machine.
pub(crate) struct Layers<'store> {
    /// The local store's objects.
    local: &'store dyn Objects,
    /// The remote prefixes, in the order they are read.
    remote: Vec<RemoteObjects<'store>>,
}

impl<'store> Layers<'store> {
    pub(crate) fn new(local: &'store dyn Objects, remote: Vec<RemoteObjects<'store>>) -> Self {
        Self { local, remote }
    }

    fn each(&self) -> impl Iterator<Item = &dyn Objects> {
        iter::once(self.local).chain(self.remote.iter().map(|objects| objects as &dyn Objects))
    }
}

impl Objects for Layers<'_> {
    fn get<'call>(
        &'call self,
        name: &'call str,
    ) -> BoxFuture<'call, Result<Option<Vec<u8>>, StoreError>> {
        Box::pin(async move {
            for layer in self.each() {
                if let Some(bytes) = layer.get(name).await? {
                    return Ok(Some(bytes));
                }
            }
            Ok(None)
        })
    }

    fn exists<'call>(&'call self, name: &'call str) -> BoxFuture<'call, Result<bool, StoreError>> {
        Box::pin(async move {
            for layer in self.each() {
                if layer.exists(name).await? {
                    return Ok(true);
                }
            }
            Ok(false)
        })
    }

    /// Writes to the local store: a dry resolution never writes, and a write
    /// that reached this would belong to this machine.
    fn put_if_absent<'call>(
        &'call self,
        name: &'call str,
        bytes: &'call [u8],
    ) -> BoxFuture<'call, Result<Created, StoreError>> {
        self.local.put_if_absent(name, bytes)
    }

    fn list<'call>(
        &'call self,
        prefix: &'call str,
    ) -> BoxFuture<'call, Result<Vec<ObjectEntry>, StoreError>> {
        Box::pin(async move {
            let mut found: BTreeMap<String, ObjectEntry> = BTreeMap::new();
            for layer in self.each() {
                for entry in layer.list(prefix).await? {
                    found.entry(entry.name.clone()).or_insert(entry);
                }
            }
            Ok(found.into_values().collect())
        })
    }
}

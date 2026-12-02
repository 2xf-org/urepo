//! The seam between the rules of the store and the place that keeps its
//! objects: a folder on this machine, or a bucket.

use urepo_sys::{BoxFuture, Created, Timestamp};

use crate::store::store_error::StoreError;

/// A place that keeps a store's objects by name, such as
/// `v1/records/7d/7d19....json`.
///
/// [`Disk`](crate::store::Disk) keeps them in a folder. Every write is atomic and
/// conditional, so that the first writer of a name wins and later writers
/// change nothing, as a bucket's conditional upload does.
pub trait Objects: Send + Sync {
    /// The bytes of the object `name`, or `None` when there is none.
    fn get<'call>(
        &'call self,
        name: &'call str,
    ) -> BoxFuture<'call, Result<Option<Vec<u8>>, StoreError>>;

    /// Writes the object `name` when no object has that name. The object
    /// appears whole or not at all.
    fn put_if_absent<'call>(
        &'call self,
        name: &'call str,
        bytes: &'call [u8],
    ) -> BoxFuture<'call, Result<Created, StoreError>>;

    /// Whether the object `name` is there, without reading it. A bucket
    /// answers this with `HEAD`.
    fn exists<'call>(&'call self, name: &'call str) -> BoxFuture<'call, Result<bool, StoreError>> {
        Box::pin(async move {
            Ok(self
                .list(name)
                .await?
                .iter()
                .any(|entry| entry.name == name))
        })
    }

    /// The objects whose names start with `prefix`, sorted by name.
    fn list<'call>(
        &'call self,
        prefix: &'call str,
    ) -> BoxFuture<'call, Result<Vec<ObjectEntry>, StoreError>>;
}

/// One object that [`Objects::list`] found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectEntry {
    /// Its name.
    pub name: String,
    /// Its size in bytes, as kept.
    pub size: u64,
    /// When it was written or last replaced.
    pub modified: Timestamp,
}

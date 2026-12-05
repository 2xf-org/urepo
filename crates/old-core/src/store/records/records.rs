//! The rules of records and blobs over any place that keeps objects.

use futures::future;
use urepo_sys::Created;

use crate::key::Key;
use crate::model::Hash;
use crate::store::objects::Objects;
use crate::store::records::blob::Blob;
use crate::store::records::object_name;
use crate::store::records::record::Record;
use crate::store::store_error::StoreError;

/// The records and blobs of one store, whatever keeps its objects.
///
/// A record is written after its blobs, and a lookup that finds a record
/// whose blob is missing treats it as a miss, so a reader never sees a
/// result whose outputs it cannot restore.
#[derive(Clone, Copy)]
pub struct Records<'objects> {
    objects: &'objects dyn Objects,
}

impl<'objects> Records<'objects> {
    /// The records kept in `objects`.
    #[must_use]
    pub const fn new(objects: &'objects dyn Objects) -> Self {
        Self { objects }
    }

    /// The record of `key`, when it is readable: it parses, it is for
    /// `key`, and both of its blobs are present.
    ///
    /// # Errors
    ///
    /// When the objects cannot be read.
    pub async fn lookup(&self, key: &Key) -> Result<Option<Record>, StoreError> {
        let Some(bytes) = self.objects.get(&object_name::record(key)).await? else {
            return Ok(None);
        };
        let Some(record) = Record::parse(&bytes).filter(|record| record.key == *key) else {
            return Ok(None);
        };
        let blobs = record.blobs();
        let present = future::try_join_all(blobs.iter().map(|hash| self.has_blob(hash))).await?;
        Ok(present.into_iter().all(|exists| exists).then_some(record))
    }

    /// Writes each of `blobs`, then `record` unless a record of its key is
    /// already there, and says which happened. A blob already there is left
    /// as it is: its name is its content.
    ///
    /// # Errors
    ///
    /// When a write fails. The record is then not written.
    pub async fn put(&self, record: &Record, blobs: &[&Blob]) -> Result<Created, StoreError> {
        let names: Vec<String> = blobs
            .iter()
            .map(|blob| object_name::blob(&blob.hash()))
            .collect();
        future::try_join_all(
            names
                .iter()
                .zip(blobs)
                .map(|(name, blob)| self.objects.put_if_absent(name, blob.stored())),
        )
        .await?;
        self.objects
            .put_if_absent(
                &object_name::record(&record.key),
                record.to_json().as_bytes(),
            )
            .await
    }

    /// The content of the blob `hash`, or `None` when it is missing or does
    /// not hold what its name says.
    ///
    /// # Errors
    ///
    /// When the objects cannot be read.
    pub async fn blob(&self, hash: &Hash) -> Result<Option<Vec<u8>>, StoreError> {
        let stored = self.objects.get(&object_name::blob(hash)).await?;
        Ok(stored.and_then(|stored| Blob::open(hash, &stored)))
    }

    /// Whether the blob `hash` is present, without reading it.
    async fn has_blob(&self, hash: &Hash) -> Result<bool, StoreError> {
        self.objects.exists(&object_name::blob(hash)).await
    }
}

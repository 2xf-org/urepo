//! Copying a record and its blobs from one place that keeps objects to
//! another.

use futures::future;
use urepo_sys::Created;

use crate::model::Hash;
use crate::store::objects::Objects;
use crate::store::records::blob::Blob;
use crate::store::records::object_name;
use crate::store::records::record::Record;
use crate::store::store_error::StoreError;

/// A record with the bytes of its blobs, as a store keeps them.
///
/// It is read in full before anything is written, so that a failure of the
/// place it comes from is told apart from a failure of the place it goes to.
pub(crate) struct Transfer {
    record: Record,
    blobs: Vec<(Hash, Vec<u8>)>,
}

impl Transfer {
    /// Reads `record` and its blobs from `from`, polling blob fetches together.
    ///
    /// # Errors
    ///
    /// When `from` cannot be read, or a blob is missing or does not hold what
    /// its name says.
    pub(crate) async fn read(from: &dyn Objects, record: &Record) -> Result<Self, StoreError> {
        let hashes = record.blobs();
        let blobs = future::try_join_all(hashes.into_iter().map(|hash| async move {
            let name = object_name::blob(&hash);
            let stored = from
                .get(&name)
                .await?
                .filter(|stored| Blob::open(&hash, stored).is_some())
                .ok_or(StoreError::MissingBlob { hash })?;
            Ok::<_, StoreError>((hash, stored))
        }))
        .await?;
        Ok(Self {
            record: record.clone(),
            blobs,
        })
    }

    /// Writes the blobs that `to` lacks concurrently, then writes the record
    /// unless `to` already has an object of that name, and says which happened
    /// to the record.
    ///
    /// # Errors
    ///
    /// When a write fails. The record is then not written.
    pub(crate) async fn write(&self, to: &dyn Objects) -> Result<Created, StoreError> {
        future::try_join_all(self.blobs.iter().map(|(hash, stored)| async move {
            let name = object_name::blob(hash);
            // Whether the blob is there only saves a write, so a failed check
            // falls through to the write, which reports its own failure.
            if !to.exists(&name).await.unwrap_or(false) {
                to.put_if_absent(&name, stored).await?;
            }
            Ok::<_, StoreError>(())
        }))
        .await?;
        to.put_if_absent(
            &object_name::record(&self.record.key),
            self.record.to_json().as_bytes(),
        )
        .await
    }

    /// The record, as it will be written.
    pub(crate) const fn record(&self) -> &Record {
        &self.record
    }
}

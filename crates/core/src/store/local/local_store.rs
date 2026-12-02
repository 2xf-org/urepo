//! The store on this machine, under `~/.urepo/store/v1/`.

use std::time::Duration;

use urepo_sys::{Created, Sys, Timestamp};

use crate::error::Error;
use crate::key::Key;
use crate::machine_state;
use crate::model::Hash;
use crate::model::{TaskAddress, Version};
use crate::store::local::disk::Disk;
use crate::store::objects::Objects;
use crate::store::records::archive::Archive;
use crate::store::records::blob::Blob;
use crate::store::records::failure::Failure;
use crate::store::records::object_name;
use crate::store::records::record::Record;
use crate::store::records::record_fields;
use crate::store::records::records::Records;
use crate::store::store_error::StoreError;

/// How long a use mark stands before a later use rewrites it, so that a hit
/// costs a write at most once an hour.
const USE_MARK_INTERVAL: Duration = Duration::from_secs(3600);

/// A task that finished, as the store records it.
#[derive(Clone, Copy, Debug)]
pub struct Finished<'a> {
    /// The task's key.
    pub key: Key,
    /// The task.
    pub task: &'a TaskAddress,
    /// Its captured output text.
    pub log: &'a [u8],
    /// How long it ran.
    pub duration: Duration,
    /// The identity of the machine class that ran it, such as `linux-8cpu`.
    pub runner: &'a str,
    /// When it finished.
    pub finished: Timestamp,
}

/// The local store: records and blobs on this machine, the failures it saw,
/// when each key was last used, and archives unpacked for restoring.
///
/// Every machine writes its results here first. A use of a key rewrites an
/// empty use mark at most once an hour, and cleaning reads the marks'
/// modification times, so the order of use survives restarts at the cost of
/// one small write an hour per key in use.
pub struct LocalStore<'sys> {
    disk: Disk<'sys>,
}

impl<'sys> LocalStore<'sys> {
    /// The store in `~/.urepo/store`.
    ///
    /// # Errors
    ///
    /// When the machine has no home folder.
    pub fn open(sys: &'sys dyn Sys) -> Result<Self, Error> {
        let root = machine_state::store(sys)?;
        Ok(Self::new(Disk::new(sys, root)))
    }

    /// The store whose objects `disk` keeps.
    #[must_use]
    pub const fn new(disk: Disk<'sys>) -> Self {
        Self { disk }
    }

    /// The objects of the store.
    #[must_use]
    pub const fn disk(&self) -> &Disk<'sys> {
        &self.disk
    }

    /// The records of the store.
    #[must_use]
    pub fn records(&self) -> Records<'_> {
        Records::new(&self.disk)
    }

    /// The readable record of `key`, which marks the key as used. A failure
    /// never satisfies a lookup.
    ///
    /// # Errors
    ///
    /// When the store cannot be read.
    pub async fn lookup(&self, key: &Key) -> Result<Option<Record>, StoreError> {
        let record = self.records().lookup(key).await?;
        if record.is_some() {
            self.mark_used(key);
        }
        Ok(record)
    }

    /// Records the success of a task with `outputs`: both blobs, then the
    /// record, and removes the key's failure.
    ///
    /// When a readable record of the key is already there, it stays, and it
    /// is what this returns, so every reader agrees on the outputs of a key.
    /// A record whose blobs are gone is replaced.
    ///
    /// # Errors
    ///
    /// When a write fails. The key then has the record it had before.
    pub async fn record_success(
        &self,
        finished: &Finished<'_>,
        outputs: &Archive,
    ) -> Result<Record, StoreError> {
        let outputs_blob = Blob::from_hashed(outputs.hash(), outputs.bytes());
        let log_blob = Blob::new(finished.log);
        let record = Record {
            v: Record::VERSION,
            key: finished.key,
            task: finished.task.clone(),
            outputs: outputs_blob.hash(),
            log: log_blob.hash(),
            seconds: record_fields::to_milliseconds(finished.duration),
            urepo: Version::urepo(),
            runner: finished.runner.to_owned(),
            finished: finished.finished,
        };
        let records = self.records();
        let current = match records.put(&record, &[&outputs_blob, &log_blob]).await? {
            Created::New => record,
            Created::Existed => match records.lookup(&finished.key).await? {
                Some(existing) => existing,
                None => {
                    let name = object_name::record(&finished.key);
                    self.disk.replace(&name, record.to_json().as_bytes())?;
                    record
                }
            },
        };
        self.disk.remove(&object_name::failure(&finished.key))?;
        self.mark_used(&finished.key);
        Ok(current)
    }

    /// Keeps the failure of a task on this machine, in place of the key's
    /// earlier failure, with its captured output.
    ///
    /// # Errors
    ///
    /// When a write fails.
    pub async fn record_failure(
        &self,
        finished: &Finished<'_>,
        status: Option<i32>,
    ) -> Result<Failure, StoreError> {
        let log_blob = Blob::new(finished.log);
        self.disk
            .put_if_absent(&object_name::blob(&log_blob.hash()), log_blob.stored())
            .await?;
        let failure = Failure {
            v: 1,
            key: finished.key,
            task: finished.task.clone(),
            status,
            log: log_blob.hash(),
            seconds: record_fields::to_milliseconds(finished.duration),
            urepo: Version::urepo(),
            runner: finished.runner.to_owned(),
            finished: finished.finished,
        };
        self.disk.replace(
            &object_name::failure(&finished.key),
            failure.to_json().as_bytes(),
        )?;
        Ok(failure)
    }

    /// The last failure of `key` on this machine, for `urepo task why`.
    ///
    /// # Errors
    ///
    /// When the store cannot be read.
    pub async fn failure(&self, key: &Key) -> Result<Option<Failure>, StoreError> {
        let bytes = self.disk.get(&object_name::failure(key)).await?;
        Ok(bytes
            .and_then(|bytes| Failure::parse(&bytes))
            .filter(|failure| failure.key == *key))
    }

    /// The captured output text named `log` by a record or a failure, or
    /// `None` when its blob is gone.
    ///
    /// # Errors
    ///
    /// When the store cannot be read.
    pub async fn log(&self, log: &Hash) -> Result<Option<Vec<u8>>, StoreError> {
        self.records().blob(log).await
    }

    /// Rewrites the use mark of `key` when it is older than the interval.
    /// A mark that cannot be written only makes cleaning drop the key
    /// sooner, so a failure here does not fail the lookup.
    fn mark_used(&self, key: &Key) {
        let name = object_name::use_mark(key);
        let sys = self.disk.sys();
        let fresh = sys
            .metadata(&self.disk.path(&name))
            .ok()
            .flatten()
            .is_some_and(|mark| {
                sys.wall().since_epoch()
                    < mark
                        .modified
                        .since_epoch()
                        .saturating_add(USE_MARK_INTERVAL)
            });
        if !fresh {
            let _unmarked = self.disk.replace(&name, b"");
        }
    }
}

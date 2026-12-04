//! The store as a workspace uses it: the local store, and the remote store
//! when `[store] remote` names one.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use urepo_sys::{Created, Sys};

use crate::actions;
use crate::error::Error;
use crate::key::Key;
use crate::model::Hash;
use crate::model::{Size, StoreSettings};
use crate::store::layers::Layers;
use crate::store::local::local_store::{Finished, LocalStore};
use crate::store::local::restored::Restored;
use crate::store::objects::Objects;
use crate::store::records::archive::Archive;
use crate::store::records::failure::Failure;
use crate::store::records::object_name;
use crate::store::records::record::Record;
use crate::store::records::records::Records;
use crate::store::records::sharing::Sharing;
use crate::store::remote::remote::Remote;
use crate::store::remote::remote_objects::RemoteObjects;
use crate::store::remote::remote_status::RemoteStatus;
use crate::store::store_error::StoreError;
use crate::store::store_status_view::StoreStatusView;
use crate::store::transfer::Transfer;

/// Whether the workspace configures a remote store, and whether this process
/// uses it.
enum RemoteUse<'sys> {
    /// `[store]` names no remote.
    None,
    /// `UREPO_STORE_REMOTE=off`: the remote at `address` is neither read nor
    /// written.
    TurnedOff { address: String },
    /// The remote is read, and written when this machine writes `trusted`.
    On(Remote<'sys>),
}

/// The local store, and the remote store when the workspace has one.
///
/// It has the operations of [`LocalStore`] that the scheduler uses, over both:
///
/// - Only a job of GitHub Actions for a push to the main branch writes to
///   the bucket, under `trusted`. A pull request's run, any other run and a
///   laptop only read it.
/// - A lookup reads the local store, then `trusted`. A hit there is copied,
///   record and blobs, into the local store, and the next lookup of the key
///   is local.
/// - A result is always written to the local store. When the caller allows
///   it with [`Sharing::Shared`] and this machine writes `trusted`, it is
///   written there too, blobs first and the record last, so that a reader of
///   the bucket never finds a record whose blob is missing.
/// - A failure, a restore and a log are local.
///
/// "Trust is a property of credentials, not of configuration": the event
/// says whether to write, and the bucket decides whether the credentials may.
///
/// The remote store never fails a run. A remote that cannot be read is a
/// miss, and a write it refuses or fails leaves the result in the local
/// store only and stops this process writing to the remote store. Either
/// error waits in [`remote_problems`](Self::remote_problems) for the caller
/// to print.
///
/// With `UREPO_STORE_REMOTE=off` the process neither reads nor writes the
/// remote store, as if `[store]` named none.
pub struct WorkspaceStore<'sys> {
    local: LocalStore<'sys>,
    remote: RemoteUse<'sys>,
    /// Whether this machine writes `trusted`, or would with the remote store on.
    writes: bool,
    /// Set once a write to the remote store failed, so later results skip it.
    write_failed: AtomicBool,
    problems: Mutex<Vec<StoreError>>,
}

impl<'sys> WorkspaceStore<'sys> {
    /// The store of a workspace with `settings` whose main branch is
    /// `main_branch`, using the caller's variables: the GitHub Actions event,
    /// `UREPO_STORE_REMOTE`, and what [`Remote`] reads.
    ///
    /// # Errors
    ///
    /// When the machine has no home folder, `[store] remote` is not an
    /// address, or `UREPO_STORE_REMOTE` is set to anything but `off`.
    pub fn open(
        sys: &'sys dyn Sys,
        settings: &StoreSettings,
        main_branch: &str,
    ) -> Result<Self, Error> {
        Ok(Self::new(
            sys,
            LocalStore::open(sys)?,
            settings,
            main_branch,
        )?)
    }

    /// The store of a workspace with `settings` over `local`, which is a store
    /// other than the one in the home folder, such as another machine's in a
    /// test.
    ///
    /// # Errors
    ///
    /// As [`open`](Self::open), except for the home folder.
    pub fn new(
        sys: &'sys dyn Sys,
        local: LocalStore<'sys>,
        settings: &StoreSettings,
        main_branch: &str,
    ) -> Result<Self, StoreError> {
        let turned_off = Remote::turned_off(sys)?;
        let remote = match &settings.remote {
            Some(address) if turned_off => RemoteUse::TurnedOff {
                address: Remote::from_variables(sys, address)?.address(),
            },
            Some(address) => RemoteUse::On(Remote::from_variables(sys, address)?),
            None => RemoteUse::None,
        };
        Ok(Self {
            local,
            remote,
            writes: actions::writes_trusted(sys, main_branch),
            write_failed: AtomicBool::new(false),
            problems: Mutex::new(Vec::new()),
        })
    }

    /// The local store.
    #[must_use]
    pub const fn local(&self) -> &LocalStore<'sys> {
        &self.local
    }

    /// The remote store when this process uses it.
    const fn shared(&self) -> Option<&Remote<'sys>> {
        match &self.remote {
            RemoteUse::On(remote) => Some(remote),
            RemoteUse::None | RemoteUse::TurnedOff { .. } => None,
        }
    }

    /// The local store followed by `trusted`, read in place without copying
    /// hits into the local store.
    pub(crate) fn read_layers(&self) -> Layers<'_> {
        Layers::new(self.local.disk(), self.shared().map(Remote::trusted))
    }

    /// The readable record of `key`: from the local store, or else from
    /// `trusted`, copied into the local store first.
    ///
    /// # Errors
    ///
    /// When the local store cannot be read or written. A remote that fails is
    /// a miss.
    pub async fn lookup(&self, key: &Key) -> Result<Option<Record>, StoreError> {
        if let Some(record) = self.local.lookup(key).await? {
            return Ok(Some(record));
        }
        let Some(remote) = self.shared() else {
            return Ok(None);
        };
        match Self::download(&remote.trusted(), key).await {
            Ok(Some(transfer)) => {
                self.keep(&transfer).await?;
                self.local.lookup(key).await
            }
            Ok(None) => Ok(None),
            Err(error) => {
                self.problems().push(error);
                Ok(None)
            }
        }
    }

    /// As [`WorkspaceStore::lookup`], consulting only the local store when
    /// `sharing` is [`Sharing::Private`].
    ///
    /// # Errors
    ///
    /// As [`WorkspaceStore::lookup`].
    pub(crate) async fn lookup_for(
        &self,
        key: &Key,
        sharing: Sharing,
    ) -> Result<Option<Record>, StoreError> {
        match sharing {
            Sharing::Private => self.local.lookup(key).await,
            Sharing::Shared => self.lookup(key).await,
        }
    }

    /// Records the success of a task in the local store, as
    /// [`LocalStore::record_success`] does, and shares it when `sharing`
    /// says so and this machine writes `trusted`. It returns the record the
    /// local store holds.
    ///
    /// A remote write that fails or is refused is kept for
    /// [`remote_problems`](Self::remote_problems), and this process stops
    /// writing to the remote store; the local record stands, and a later run
    /// shares it.
    ///
    /// # Errors
    ///
    /// When a local write fails.
    pub async fn record_success(
        &self,
        finished: &Finished<'_>,
        outputs: &Archive,
        sharing: Sharing,
    ) -> Result<Record, StoreError> {
        let record = self.local.record_success(finished, outputs).await?;
        if sharing == Sharing::Shared
            && self.writes
            && !self.write_failed.load(Ordering::Relaxed)
            && let Some(remote) = self.shared()
            && let Err(error) = self.upload(&remote.trusted(), &record).await
            && !self.write_failed.swap(true, Ordering::Relaxed)
        {
            self.problems().push(error);
        }
        Ok(record)
    }

    /// Keeps the failure of a task on this machine, as
    /// [`LocalStore::record_failure`] does. A failure is never shared.
    ///
    /// # Errors
    ///
    /// When a write fails.
    pub async fn record_failure(
        &self,
        finished: &Finished<'_>,
        status: Option<i32>,
    ) -> Result<Failure, StoreError> {
        self.local.record_failure(finished, status).await
    }

    /// The last failure of `key` on this machine.
    ///
    /// # Errors
    ///
    /// When the store cannot be read.
    pub async fn failure(&self, key: &Key) -> Result<Option<Failure>, StoreError> {
        self.local.failure(key).await
    }

    /// The captured output text named `log`, which a lookup that hit has
    /// already copied here.
    ///
    /// # Errors
    ///
    /// When the store cannot be read.
    pub async fn log(&self, log: &Hash) -> Result<Option<Vec<u8>>, StoreError> {
        self.local.log(log).await
    }

    /// Restores the outputs of `record` under `folder`, as
    /// [`LocalStore::restore`] does.
    ///
    /// # Errors
    ///
    /// As [`LocalStore::restore`].
    pub async fn restore(
        &self,
        record: &Record,
        folder: &std::path::Path,
    ) -> Result<Restored, StoreError> {
        self.local.restore(record, folder).await
    }

    /// The view of `urepo store status`: the local store, and the remote store
    /// with the prefixes read and written and whether it answered, or that
    /// `UREPO_STORE_REMOTE` turned it off, in which case it is not asked.
    ///
    /// # Errors
    ///
    /// When the local store cannot be listed. A remote that does not answer
    /// is part of the view.
    pub async fn status(&self, keep: Size) -> Result<StoreStatusView, Error> {
        let mut view = self.local.status(keep)?;
        match &self.remote {
            RemoteUse::None => {}
            RemoteUse::TurnedOff { address } => {
                view.remote = Some(RemoteStatus {
                    address: address.clone(),
                    writes: false,
                    answered: false,
                    problem: None,
                    turned_off: true,
                });
            }
            RemoteUse::On(remote) => {
                let answer = remote.answers().await;
                view.remote = Some(RemoteStatus {
                    address: remote.address(),
                    writes: self.writes,
                    answered: answer.is_ok(),
                    problem: answer.err().map(|error| error.to_string()),
                    turned_off: false,
                });
            }
        }
        Ok(view)
    }

    /// The errors of the remote store that lookups turned into misses since
    /// the last call, oldest first.
    pub fn remote_problems(&self) -> Vec<StoreError> {
        std::mem::take(&mut *self.problems())
    }

    fn problems(&self) -> std::sync::MutexGuard<'_, Vec<StoreError>> {
        self.problems
            .lock()
            .expect("the lock is held only to push or take, which cannot panic")
    }

    /// The readable record of `key` in `objects` with its blobs.
    async fn download(objects: &dyn Objects, key: &Key) -> Result<Option<Transfer>, StoreError> {
        let Some(record) = Records::new(objects).lookup(key).await? else {
            return Ok(None);
        };
        Transfer::read(objects, &record).await.map(Some)
    }

    /// Writes a downloaded record into the local store, in place of a record
    /// there whose blob is gone.
    async fn keep(&self, transfer: &Transfer) -> Result<(), StoreError> {
        let disk = self.local.disk();
        if transfer.write(disk).await? == Created::Existed {
            let record = transfer.record();
            disk.replace(
                &object_name::record(&record.key),
                record.to_json().as_bytes(),
            )?;
        }
        Ok(())
    }

    /// Writes `record` and its blobs from the local store to `objects`, unless
    /// a readable record of its key is there: the first writer wins.
    async fn upload(&self, objects: &RemoteObjects<'_>, record: &Record) -> Result<(), StoreError> {
        let records = Records::new(objects);
        // A failed lookup only means the write is tried, and it reports its own
        // failure, so a writer that cannot read still writes.
        if let Ok(Some(_)) = records.lookup(&record.key).await {
            return Ok(());
        }
        let transfer = Transfer::read(self.local.disk(), record).await?;
        if transfer.write(objects).await? == Created::Existed
            && !matches!(records.lookup(&record.key).await, Ok(Some(_)))
        {
            // The record that is there names a blob that is gone.
            objects
                .replace(
                    &object_name::record(&record.key),
                    record.to_json().as_bytes(),
                )
                .await?;
        }
        Ok(())
    }
}

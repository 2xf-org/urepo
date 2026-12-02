//! The view of `urepo store status`.

use std::path::PathBuf;

use serde::Serialize;

use crate::error::{Error, Exits};
use crate::model::Size;
use crate::store::local::local_store::LocalStore;
use crate::store::records::object_name::{self, Parsed};
use crate::store::remote::remote_status::RemoteStatus;

/// What `urepo store status` shows: the local store's size and what it holds,
/// and the remote store when the workspace has one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StoreStatusView {
    /// The version of the view, 1.
    pub v: u32,
    /// The store on this machine.
    pub local: LocalStatus,
    /// The remote store this machine reads, or `None` when `[store]` names
    /// none.
    pub remote: Option<RemoteStatus>,
}

/// The size and contents of the local store.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LocalStatus {
    /// The folder that holds `v1/`.
    pub folder: PathBuf,
    /// Every byte under `v1/`, written like `keep` in `--json`.
    pub bytes: Size,
    /// The records.
    pub records: u64,
    /// The failures kept for `urepo task why`.
    pub failures: u64,
    /// The blobs.
    pub blobs: u64,
    /// The size limit, `keep` of `[store]`.
    pub keep: Size,
}

impl LocalStore<'_> {
    /// The view of `urepo store status`, with the limit `keep` of `[store]`.
    ///
    /// # Errors
    ///
    /// When the store cannot be listed.
    pub fn status(&self, keep: Size) -> Result<StoreStatusView, Error> {
        let (mut bytes, mut records, mut failures, mut blobs) = (0, 0, 0, 0);
        for file in self.disk().files(&format!("{}/", object_name::VERSION))? {
            bytes += file.size;
            match object_name::parse(&file.name) {
                Parsed::Record(_) => records += 1,
                Parsed::Failure(_) => failures += 1,
                Parsed::Blob(_) => blobs += 1,
                Parsed::UseMark(_) | Parsed::Tree(_) | Parsed::Partial | Parsed::Other => {}
            }
        }
        let local = LocalStatus {
            folder: self.disk().root().to_path_buf(),
            bytes: Size::from_bytes(bytes),
            records,
            failures,
            blobs,
            keep,
        };
        Ok(StoreStatusView {
            v: 1,
            local,
            remote: None,
        })
    }
}

impl Exits for StoreStatusView {}

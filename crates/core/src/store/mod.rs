//! The store: records and blobs, the local store, restoring and cleaning.
//!
//! `records/` holds records, blobs, archives and failures and their rules over any place that keeps
//! objects, `local/` the store on this machine and restoring, `remote/` the bucket, its prefixes,
//! credentials and signed requests, and the folder itself the workspace's store, the `Objects`
//! seam, transfers and the views of `urepo store status` and `urepo store clean`.

mod layers;
mod local;
mod objects;
mod records;
mod remote;
mod store_clean_view;
mod store_error;
mod store_status_view;
mod transfer;
mod workspace_store;

// Views.
pub use store_clean_view::StoreCleanView;
pub use store_status_view::StoreStatusView;

// The types the views and the requests carry.
pub use local::local_store::LocalStore;
pub use store_clean_view::{CleanScope, DroppedKind};

// Exported for the suite, which tests these below the commands.
pub use local::disk::Disk;
pub use local::local_store::Finished;
pub use local::restored::Restored;
pub use objects::{ObjectEntry, Objects};
pub use records::archive::{Archive, ArchivedFile};
pub use records::blob::Blob;
pub use records::failure::Failure;
pub use records::record::Record;
pub use records::records::Records;
pub use records::sharing::Sharing;
pub use remote::remote::Remote;
pub use remote::remote_prefix::RemotePrefix;
pub use store_error::StoreError;
pub use workspace_store::WorkspaceStore;

pub(crate) use remote::credentials::{
    ACCESS_KEY_ID, Credentials, SECRET_ACCESS_KEY, SESSION_TOKEN,
};

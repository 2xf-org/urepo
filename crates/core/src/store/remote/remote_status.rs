//! What `urepo store status` says of the remote store.

use serde::Serialize;

/// The remote store as `urepo store status` shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RemoteStatus {
    /// The address, such as `s3://acme-urepo`.
    pub address: String,
    /// The prefixes a lookup reads, in order: `pr/1042`, then `trusted`.
    pub read: Vec<String>,
    /// The prefix this machine writes to, from its GitHub Actions event, or
    /// `None` when it writes only locally.
    pub write: Option<String>,
    /// Whether the bucket answered a listing of the first prefix read.
    pub answered: bool,
    /// Why it did not, when it did not.
    pub problem: Option<String>,
    /// Whether `UREPO_STORE_REMOTE=off` turned it off for this process, which
    /// then reads and writes nothing there and does not ask it.
    pub turned_off: bool,
}

//! What `urepo store status` says of the remote store.

use serde::Serialize;

/// The remote store as `urepo store status` shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RemoteStatus {
    /// The address, such as `s3://acme-urepo`.
    pub address: String,
    /// Whether this machine writes `trusted`: a job of GitHub Actions for a
    /// push to the main branch. Every other caller only reads it.
    pub writes: bool,
    /// Whether the bucket answered a listing of `trusted`.
    pub answered: bool,
    /// Why it did not, when it did not.
    pub problem: Option<String>,
    /// Whether `UREPO_STORE_REMOTE=off` turned it off for this process, which
    /// then reads and writes nothing there and does not ask it.
    pub turned_off: bool,
}

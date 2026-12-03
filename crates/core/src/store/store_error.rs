//! Why the store cannot do what was asked.

use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::error::{ExitStatus, Fault};
use crate::git::GitError;
use crate::model::Hash;

/// Why a store operation failed.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum StoreError {
    /// An output of a task is a file that git tracks, and urepo never
    /// writes over a tracked file.
    #[error(
        "the output {path} of the task in {} is tracked by git; a task that writes a tracked file sets cache = false",
        folder.display()
    )]
    TrackedOutput {
        /// The project folder.
        folder: PathBuf,
        /// The output, relative to the project folder.
        path: String,
    },
    /// A pattern of `outputs` is not a glob.
    #[error("the output pattern `{pattern}` of the task in {} is not a glob: {reason}", folder.display())]
    Pattern {
        /// The project folder.
        folder: PathBuf,
        /// The pattern as written.
        pattern: String,
        /// What the glob parser reported.
        reason: String,
    },
    /// A blob that a record names is missing or does not hold what its hash
    /// says.
    #[error("the store has no readable blob {hash}")]
    MissingBlob {
        /// The blob's hash.
        hash: Hash,
    },
    /// An archive of outputs cannot be written or read.
    #[error("the archive of outputs {hash} is not readable: {reason}")]
    Archive {
        /// The archive's hash.
        hash: Hash,
        /// What went wrong.
        reason: String,
    },
    /// An output cannot be restored where it belongs.
    #[error("cannot restore the output {}: {reason}", path.display())]
    Restore {
        /// Where the output goes.
        path: PathBuf,
        /// What is in the way.
        reason: String,
    },
    /// `git ls-files` did not say which files git tracks.
    #[error("cannot ask git which files it tracks in {}: {reason}", folder.display())]
    Git {
        /// The project folder.
        folder: PathBuf,
        /// What git reported.
        reason: String,
    },
    /// git could not be started to say which files it tracks.
    #[error(
        "git could not be started to list the files it tracks in {} ({reason}); install git and \
         put it on the PATH",
        folder.display()
    )]
    NoGit {
        /// The project folder.
        folder: PathBuf,
        /// What the system reported.
        reason: String,
    },
    /// A setting of the remote store is not valid: `[store] remote`, or the
    /// variable that turns it off.
    #[error("{name} is `{value}`, which is not valid: {reason}")]
    RemoteSetting {
        /// The key or the variable.
        name: String,
        /// What it holds.
        value: String,
        /// What is wrong with it.
        reason: String,
    },
    /// The event of a pull request's run cannot be read, so its prefix of the
    /// remote store is not known.
    #[error("the GitHub event of this pull request's run cannot be read: {reason}")]
    Event {
        /// What is wrong with the event.
        reason: String,
    },
    /// The remote store did not do what was asked of it.
    #[error("the remote store {address} cannot {action}: {reason}")]
    Remote {
        /// The store's address, such as `s3://acme-urepo`.
        address: String,
        /// What was asked, such as `write v1/records/7d/7d19.json`.
        action: String,
        /// What the service answered.
        reason: String,
    },
    /// The bucket refused a write, so the credentials may not write under
    /// the prefix of this run.
    #[error(
        "the remote store {address} refused the write under `{prefix}`: these credentials may not write there"
    )]
    RemoteRefused {
        /// The store's address.
        address: String,
        /// The prefix that was written to, `trusted` or `pr/<number>`.
        prefix: String,
    },
    /// The bucket refused a write sent without credentials, because the
    /// caller set none.
    #[error(
        "the remote store {address} refused a write under `{prefix}` sent without credentials: \
         set AWS_ACCESS_KEY_ID and AWS_SECRET_ACCESS_KEY"
    )]
    NoCredentials {
        /// The store's address.
        address: String,
        /// The prefix that was written to, `trusted` or `pr/<number>`.
        prefix: String,
    },
    /// The world refused a call.
    #[error(transparent)]
    Sys(#[from] urepo_sys::Error),
}

impl StoreError {
    /// The error of git refusing to say which files it tracks in `folder`.
    pub(crate) fn tracked(folder: &Path, error: GitError) -> Self {
        let folder = folder.to_path_buf();
        match error {
            GitError::NotStarted { reason } => Self::NoGit { folder, reason },
            GitError::Failed { reason } => Self::Git { folder, reason },
        }
    }
}

impl Fault for StoreError {
    fn exit_status(&self) -> ExitStatus {
        match self {
            Self::TrackedOutput { .. }
            | Self::Pattern { .. }
            | Self::RemoteSetting { .. }
            | Self::Event { .. }
            | Self::NoCredentials { .. }
            | Self::NoGit { .. } => ExitStatus::Invalid,
            Self::MissingBlob { .. }
            | Self::Archive { .. }
            | Self::Restore { .. }
            | Self::Git { .. }
            | Self::Remote { .. }
            | Self::RemoteRefused { .. }
            | Self::Sys(_) => ExitStatus::Failed,
        }
    }
}

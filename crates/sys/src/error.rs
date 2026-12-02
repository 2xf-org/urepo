//! What the world can refuse.

use std::path::PathBuf;

use thiserror::Error;

/// A result of a call to the world.
pub type Result<T> = std::result::Result<T, Error>;

/// Why a call to the world failed.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum Error {
    /// Nothing is at the path.
    #[error("{} does not exist", path.display())]
    NotFound {
        /// The path that was asked for.
        path: PathBuf,
    },
    /// A file call failed for another reason.
    #[error("cannot {action} {}: {reason}", path.display())]
    File {
        /// What was tried, as a verb such as `read`.
        action: &'static str,
        /// The path it was tried on.
        path: PathBuf,
        /// What the system reported.
        reason: String,
    },
    /// A process did not start, or was lost while it ran.
    #[error("cannot run `{program}`: {reason}")]
    Process {
        /// The program that was asked for.
        program: String,
        /// What the system reported.
        reason: String,
    },
    /// A request got no response.
    #[error("no response from {url}: {reason}")]
    Network {
        /// The address that was asked.
        url: String,
        /// What the system reported.
        reason: String,
    },
    /// The machine has no answer to a question about itself.
    #[error("{reason}")]
    Host {
        /// What is missing.
        reason: String,
    },
}

//! The Build primitive.

use serde::{Deserialize, Serialize};

use crate::commit::Commit;

/// A project at one commit, made ready to run. It knows nothing of an
/// environment, so one build runs in each of them.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Build {
    /// The project.
    pub project: String,
    /// The commit that it was made from.
    pub commit: Commit,
    /// What the build is known by: the digest of its kept files, or of its
    /// image.
    pub digest: String,
    /// The files that the build keeps, as paths from the root of the
    /// repository.
    pub keep: Vec<String>,
}

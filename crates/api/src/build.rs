//! The Build primitive.

use serde::{Deserialize, Serialize};

use crate::commit::Commit;

/// A project at one commit, made ready to run. It knows nothing of an
/// environment, so one build runs in each of them.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Build {
    /// The name of the project that the build was made of.
    pub project: String,
    /// The commit that it was made from.
    pub commit: Commit,
    /// What the build is known by: the digest of its image, or of its kept
    /// files.
    pub digest: String,
    /// Where the kept files of the build were, as paths from the root of the
    /// repository. A build that is only an image keeps no files.
    pub keep: Vec<String>,
    /// The image of the build in its registry, such as
    /// `ghcr.io/acme/a@sha256:5b0e`, or `None` for a build of files.
    pub image: Option<String>,
}

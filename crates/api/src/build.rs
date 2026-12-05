//! The Build primitive, and the seam between `deploy/build/` and the rest of
//! `deploy/`.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use urepo_sys::BoxFuture;

use crate::commit::Commit;
use crate::deploy::Deploy;
use crate::error::ExtensionError;
use crate::project::Project;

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

/// Makes builds, finds them again, and keeps them.
pub trait Builds: Send + Sync {
    /// Makes a build of `project` at `commit`, the commit of the checkout,
    /// with `deploy`, for `environment` when its build names it, and keeps
    /// it.
    fn make<'a>(
        &'a self,
        project: &'a Project,
        deploy: &'a dyn Deploy,
        commit: &'a Commit,
        environment: Option<&'a str>,
    ) -> BoxFuture<'a, Result<Build, ExtensionError>>;

    /// The folder that holds the kept files of `build`, at their paths from
    /// the root of the repository, checked to be the files of that build.
    fn files<'a>(&'a self, build: &'a Build) -> BoxFuture<'a, Result<PathBuf, ExtensionError>>;

    /// `{context}` of `project`: a folder that holds the project, the
    /// projects that it needs, and the root files of their workspace.
    fn context<'a>(
        &'a self,
        project: &'a Project,
    ) -> BoxFuture<'a, Result<PathBuf, ExtensionError>>;
}

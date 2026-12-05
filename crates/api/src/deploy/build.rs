//! The Build primitive, and the seam between `deploy/build/` and the rest of
//! `deploy/`.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use urepo_sys::BoxFuture;

use crate::{Commit, Deploy, ExtensionError, Project};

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

    /// Makes a build of the project named `project` at `commit`, an older
    /// commit than the checkout, from the files of that commit, and keeps
    /// it. The checkout does not change.
    fn remake<'a>(
        &'a self,
        _project: &'a str,
        _deploy: &'a dyn Deploy,
        _commit: &'a Commit,
        _environment: Option<&'a str>,
    ) -> BoxFuture<'a, Result<Build, ExtensionError>> {
        ExtensionError::later("a build from the files of another commit")
    }

    /// The folder that holds the kept files of `build`, at their paths from
    /// the root of the repository, checked to be the files of that build, or
    /// `None` when the build is gone: its files are on no machine and in no
    /// bucket that urepo can reach. A build that keeps no files, such as an
    /// image, is never gone: its folder is empty.
    fn files<'a>(
        &'a self,
        build: &'a Build,
    ) -> BoxFuture<'a, Result<Option<PathBuf>, ExtensionError>>;

    /// The folder of `build`, which `run`, `verify`, and the preview of a
    /// deploy use: the repository at the commit of the build, written from
    /// git in a folder of its own, with the kept files of the build at
    /// their paths, and the dependencies of the project named `project`
    /// installed. It is `None` when the build is gone. The checkout does not
    /// change. The caller removes it with [`leave`](Self::leave).
    fn enter<'a>(
        &'a self,
        _project: &'a str,
        _build: &'a Build,
    ) -> BoxFuture<'a, Result<Option<Entered>, ExtensionError>> {
        ExtensionError::later("the folder of a build")
    }

    /// Removes the folder of a build that [`enter`](Self::enter) wrote.
    ///
    /// # Errors
    ///
    /// When the folder cannot be removed.
    fn leave(&self, _entered: &Entered) -> Result<(), ExtensionError> {
        Ok(())
    }
}

/// The folder of a build, which a deploy uses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entered {
    /// The root of the repository at the commit of the build, with its kept
    /// files.
    pub root: PathBuf,
    /// The folder that holds it, which [`Builds::leave`] removes.
    pub folder: PathBuf,
}

//! What the store's trusted records say about a commit.

use urepo_sys::Sys;

use crate::model::{Commit, ProjectName};
use crate::release::capabilities::forge::Answer;

/// The records under `trusted` for the tree of a commit. The scheduler and
/// the store implement it by computing the keys of the commit's tree and
/// looking them up under the trusted prefix. A method that fails returns
/// [`ReleaseError::Trusted`](crate::release::ReleaseError::Trusted).
pub trait Trusted: Send + Sync {
    /// Whether every cached task of `project` alone has a record under
    /// `trusted` for `commit`, or `None` when the commit has no such
    /// project. The gate *checks* asks this of each project that the
    /// release ships: the project, the projects nested in its folder, and
    /// the projects that they depend on.
    fn tested<'call>(
        &'call self,
        sys: &'call dyn Sys,
        project: &'call ProjectName,
        commit: &'call Commit,
    ) -> Answer<'call, Option<bool>>;
}

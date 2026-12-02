//! What the store's trusted records say about a commit.

use urepo_sys::Sys;

use crate::model::{Commit, ImageName, ProjectName, TaskAddress};
use crate::release::capabilities::github::Answer;

/// The records under `trusted` for the tree of a commit. The scheduler and
/// the store implement it by computing the keys of the commit's tree and
/// looking them up under the trusted prefix. A method that fails returns
/// [`ReleaseError::Trusted`](crate::release::ReleaseError::Trusted).
pub trait Trusted: Send + Sync {
    /// Whether every cached task of `project` alone has a record under
    /// `trusted` for `commit`. The gate *checks* asks this of the project
    /// and of each project it depends on.
    fn tested<'call>(
        &'call self,
        sys: &'call dyn Sys,
        project: &'call ProjectName,
        commit: &'call Commit,
    ) -> Answer<'call, bool>;

    /// The digest recorded under `trusted` for the image `image` of
    /// `project` at `commit`, such as `sha256:41d7...`, or `None` when no
    /// trusted record holds one.
    fn image_digest<'call>(
        &'call self,
        sys: &'call dyn Sys,
        project: &'call ProjectName,
        image: &'call ImageName,
        commit: &'call Commit,
    ) -> Answer<'call, Option<String>>;

    /// Whether the task `check` has a record under `trusted` for `commit`
    /// with the variable `UREPO_PEER_COMMIT` set to `peer`: the contract's check
    /// declared the change compatible with a peer live on `peer`.
    fn compatible<'call>(
        &'call self,
        sys: &'call dyn Sys,
        check: &'call TaskAddress,
        commit: &'call Commit,
        peer: &'call Commit,
    ) -> Answer<'call, bool>;
}

//! GitHub, as releases read and write it.
//!
//! The `github` extension implements [`GitHub`] over GitHub's API; the core
//! names only what the release rules ask of it.

use serde::Serialize;
use urepo_sys::{BoxFuture, Sys, Timestamp};

use crate::model::{Commit, EnvironmentName, ProjectName, ReleaseAddress};
use crate::release::release_error::ReleaseError;
use crate::release::request::{ReleaseInputs, Request};

/// What a capability of a release returns: the answer, or why it failed.
pub type Answer<'call, T> = BoxFuture<'call, Result<T, ReleaseError>>;

/// The task of the GitHub deployments that record the releases of `project`:
/// `urepo:<project>`.
#[must_use]
pub fn deployment_task(project: &ProjectName) -> String {
    format!("urepo:{project}")
}

/// GitHub, as the release protocol uses it: the deployments that record what
/// is live, the runs of the release workflow that are the requests, and
/// dispatching that workflow.
///
/// A method that fails returns [`ReleaseError::GitHub`].
pub trait GitHub: Send + Sync {
    /// The commit live for `project` in `environment`: the commit of the
    /// newest deployment of `environment` whose task is
    /// [`deployment_task`] and whose newest status is *success*, or `None`
    /// when there is none.
    fn live_commit<'call>(
        &'call self,
        sys: &'call dyn Sys,
        environment: &'call EnvironmentName,
        project: &'call ProjectName,
    ) -> Answer<'call, Option<Commit>>;

    /// Every deployment of `environment` whose task is [`deployment_task`],
    /// newest first.
    fn releases<'call>(
        &'call self,
        sys: &'call dyn Sys,
        environment: &'call EnvironmentName,
        project: &'call ProjectName,
    ) -> Answer<'call, Vec<PastRelease>>;

    /// Records that `commit` of `project` is live in `environment`: a
    /// deployment of `environment` whose task is [`deployment_task`] and whose
    /// ref is `commit`, with the status *success*.
    fn record_release<'call>(
        &'call self,
        sys: &'call dyn Sys,
        environment: &'call EnvironmentName,
        project: &'call ProjectName,
        commit: &'call Commit,
    ) -> Answer<'call, ()>;

    /// The head commit of `branch`.
    fn branch_head<'call>(
        &'call self,
        sys: &'call dyn Sys,
        branch: &'call str,
    ) -> Answer<'call, Commit>;

    /// The newest request for `address`: of the runs of the release workflow
    /// that a `workflow_dispatch` started on `branch` and that succeeded or
    /// are still running, newest first, the first whose name
    /// [`ReleaseInputs::from_run_name`] reads as a request for `address`.
    fn newest_request<'call>(
        &'call self,
        sys: &'call dyn Sys,
        address: &'call ReleaseAddress,
        branch: &'call str,
    ) -> Answer<'call, Option<Request>>;

    /// Dispatches the release workflow on `branch` with `inputs`.
    fn dispatch_release<'call>(
        &'call self,
        sys: &'call dyn Sys,
        branch: &'call str,
        inputs: &'call ReleaseInputs,
    ) -> Answer<'call, ()>;
}

/// One deployment that recorded a release.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PastRelease {
    /// The deployment's identifier. Later deployments have greater ones.
    pub id: u64,
    /// The commit released.
    pub commit: Commit,
    /// When the deployment was written, in RFC 3339.
    pub created: Timestamp,
}

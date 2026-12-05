//! The forge: the service that hosts the repository, as releases read and
//! write it.
//!
//! An extension implements [`Forge`]; the `github` extension is the
//! built-in one. The core names only what the release rules ask of it.

use std::fmt::{self, Display};

use serde::Serialize;
use urepo_sys::{BoxFuture, Sys, Timestamp};

use crate::model::{Commit, DryRun, EnvironmentName, ProjectName, ReleaseAddress};
use crate::release::release_error::ReleaseError;
use crate::release::request::{Ask, Request};

/// What a capability of a release returns: the answer, or why it failed.
pub type Answer<'call, T> = BoxFuture<'call, Result<T, ReleaseError>>;

/// The forge, as the release rules use it: the deployments that record what
/// is live, the requests, and the head of a branch.
///
/// A method that fails returns [`ReleaseError::Forge`].
pub trait Forge: Send + Sync {
    /// The caller's variables that hold the credentials of the forge. A
    /// release's commands and tasks never see them, since the credentials of
    /// a release job can write deployments.
    fn credentials(&self) -> &'static [&'static str];

    /// The commit live for `project` in `environment`: the commit of the
    /// newest deployment of the project there whose newest status is
    /// *success*, or `None` when there is none.
    fn live_commit<'call>(
        &'call self,
        sys: &'call dyn Sys,
        environment: &'call EnvironmentName,
        project: &'call ProjectName,
    ) -> Answer<'call, Option<Commit>>;

    /// Every deployment of `project` in `environment`, of `commit` alone
    /// when it is given, newest first.
    fn releases<'call>(
        &'call self,
        sys: &'call dyn Sys,
        environment: &'call EnvironmentName,
        project: &'call ProjectName,
        commit: Option<&'call Commit>,
    ) -> Answer<'call, Vec<PastRelease>>;

    /// Records an attempt to release `commit` of `project` in `environment`:
    /// a deployment that names the request `request` when one set the
    /// commit, with the status `state`.
    fn record_release<'call>(
        &'call self,
        sys: &'call dyn Sys,
        environment: &'call EnvironmentName,
        project: &'call ProjectName,
        commit: &'call Commit,
        request: Option<u64>,
        state: ReleaseState,
    ) -> Answer<'call, ()>;

    /// The head commit of `branch`.
    fn branch_head<'call>(
        &'call self,
        sys: &'call dyn Sys,
        branch: &'call str,
    ) -> Answer<'call, Commit>;

    /// The newest request made on `branch` whose scope covers `address`,
    /// whatever became of it.
    fn newest_request<'call>(
        &'call self,
        sys: &'call dyn Sys,
        address: &'call ReleaseAddress,
        branch: &'call str,
    ) -> Answer<'call, Option<Request>>;

    /// Makes a request for `ask` on `branch`, unless `dry_run` is on, and
    /// returns the name the forge shows the request under.
    fn request<'call>(
        &'call self,
        sys: &'call dyn Sys,
        branch: &'call str,
        ask: &'call Ask,
        dry_run: DryRun,
    ) -> Answer<'call, String>;
}

/// One deployment that recorded an attempt to release a commit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PastRelease {
    /// The deployment's identifier. Later deployments have greater ones.
    pub id: u64,
    /// The commit released.
    pub commit: Commit,
    /// When the deployment was written, in RFC 3339.
    pub created: Timestamp,
    /// How its newest status says the attempt ended, `None` when that status
    /// is neither *success* nor *failure*, or when it has none.
    pub state: Option<ReleaseState>,
    /// The request the attempt carried out, `None` in an automatic
    /// environment or when the deployment names none.
    pub request: Option<u64>,
}

/// How an attempt to release a commit ended, as a deployment status says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReleaseState {
    /// The commit went live.
    Success,
    /// `prepare` or `apply` failed.
    Failure,
}

impl ReleaseState {
    /// The state as a deployment status spells it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Success => "success",
            Self::Failure => "failure",
        }
    }
}

impl Display for ReleaseState {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

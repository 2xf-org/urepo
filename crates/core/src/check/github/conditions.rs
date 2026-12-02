//! Read-only GitHub queries used by `urepo config check` release condition checks.

use urepo_sys::{BoxFuture, Sys};

use crate::check::github::account::Account;
use crate::check::github::deployment_environment::DeploymentEnvironment;
use crate::check::github::installation::Installation;
use crate::check::github::repository_facts::RepositoryFacts;
use crate::check::github::ruleset::Ruleset;
use crate::check::github::unanswered::Unanswered;

/// What a question to GitHub returns: the answer, or why it got none.
pub type Asked<'call, T> = BoxFuture<'call, Result<T, Unanswered>>;

/// Read-only GitHub interface queried by `urepo config check` for release
/// conditions and the urepo app. Every method only reads.
///
/// The `github` extension implements it over GitHub's REST API. A question
/// the token cannot ask returns [`Unanswered`], and the check reports *not
/// checked*.
pub trait Conditions: Send + Sync {
    /// The repository: who owns it and which branch it opens on.
    fn repository<'call>(&'call self, sys: &'call dyn Sys) -> Asked<'call, RepositoryFacts>;

    /// The account `login`, or `None` when there is none.
    fn account<'call>(
        &'call self,
        sys: &'call dyn Sys,
        login: &'call str,
    ) -> Asked<'call, Option<Account>>;

    /// Whether the organization `organization` has a team `team`.
    fn team_exists<'call>(
        &'call self,
        sys: &'call dyn Sys,
        organization: &'call str,
        team: &'call str,
    ) -> Asked<'call, bool>;

    /// Every ruleset that may apply to `branch`, those of the organization
    /// included, and the classic protection of `branch` when it has one.
    fn rulesets<'call>(
        &'call self,
        sys: &'call dyn Sys,
        branch: &'call str,
    ) -> Asked<'call, Vec<Ruleset>>;

    /// The text of the file at `path` on `branch`, or `None` when the branch
    /// has none.
    fn file<'call>(
        &'call self,
        sys: &'call dyn Sys,
        branch: &'call str,
        path: &'call str,
    ) -> Asked<'call, Option<String>>;

    /// The deployment environments of the repository.
    fn environments<'call>(
        &'call self,
        sys: &'call dyn Sys,
    ) -> Asked<'call, Vec<DeploymentEnvironment>>;

    /// The installation of the app whose slug is `app` on the repository's
    /// organization, or `None` when the app is not installed there.
    fn installation<'call>(
        &'call self,
        sys: &'call dyn Sys,
        app: &'call str,
    ) -> Asked<'call, Option<Installation>>;
}

//! `Github`: the extension and release operations over GitHub's REST API.

use std::path::Path;
use std::sync::OnceLock;

use urepo_old_core::git::Repository;
use urepo_old_core::graph::Graph;
use urepo_old_core::init::FileToWrite;
use urepo_old_core::model::{
    Commit, DryRun, EnvironmentName, ProjectName, ReleaseAddress, StoreCredentials,
};
use urepo_old_core::release::{
    Answer, Ask, Forge, PastRelease, ReleaseError, ReleaseState, Request,
};
use urepo_sys::Sys;

use crate::github::api::Api;
use crate::github::settings::{Settings, TOKEN_VARIABLES};
use crate::github::workflows::WorkflowError;
use crate::github::{branches, deployments, runs, workflows};

/// GitHub as releases and CI use it, over the REST API.
///
/// It reads its token from `GITHUB_TOKEN` or `GH_TOKEN`, its repository
/// from `GITHUB_REPOSITORY` or else from the remote `origin` of the clone at
/// the workspace root, and its API address from `GITHUB_API_URL`. An
/// `[environment]` or a release table is what turns it on.
pub struct Github {
    repository: Repository,
    /// Cached `git remote get-url origin` result so multiple calls on a laptop
    /// do not spawn `git` repeatedly.
    origin: OnceLock<String>,
}

impl Github {
    /// The extension for the workspace at `root`.
    #[must_use]
    pub fn new(root: &Path) -> Self {
        Self {
            repository: Repository::new(root),
            origin: OnceLock::new(),
        }
    }

    async fn api<'call>(&self, sys: &'call dyn Sys) -> Result<Api<'call>, ReleaseError> {
        Ok(Api::new(
            sys,
            Settings::read(sys, &self.repository, &self.origin).await?,
        ))
    }
}

/// The workflows, which need no token and no repository.
impl Github {
    /// The command that writes the workflows again.
    pub const WORKFLOWS_COMMAND: &'static str = workflows::COMMAND;

    /// The workflows of the workspace of `graph`, each with its path
    /// relative to the workspace root: the check workflow, then the release
    /// workflow when the root file has an environment. `.urepo/github/steps.yml`
    /// and `.urepo/github/env.yml` give the steps and the variables of the
    /// repository.
    ///
    /// # Errors
    ///
    /// When one of those two files cannot be read or is not the YAML its
    /// place takes, or a project that releases is named `all`.
    pub fn workflows(sys: &dyn Sys, graph: &Graph) -> Result<Vec<FileToWrite>, WorkflowError> {
        workflows::of_workspace(sys, graph)
    }

    /// The workflows of a new workspace, whose jobs reach the store the way
    /// `credentials` says.
    #[must_use]
    pub fn first_workflows(credentials: StoreCredentials) -> Vec<FileToWrite> {
        workflows::of_new_workspace(credentials)
    }

    /// What to set up in GitHub before the check workflow writes to the
    /// store, one sentence each.
    #[must_use]
    pub fn setup(credentials: StoreCredentials) -> Vec<String> {
        workflows::setup(credentials)
    }
}

impl Forge for Github {
    fn credentials(&self) -> &'static [&'static str] {
        &TOKEN_VARIABLES
    }

    fn live_commit<'call>(
        &'call self,
        sys: &'call dyn Sys,
        environment: &'call EnvironmentName,
        project: &'call ProjectName,
    ) -> Answer<'call, Option<Commit>> {
        Box::pin(async move {
            deployments::live_commit(&self.api(sys).await?, environment, project).await
        })
    }

    fn releases<'call>(
        &'call self,
        sys: &'call dyn Sys,
        environment: &'call EnvironmentName,
        project: &'call ProjectName,
        commit: Option<&'call Commit>,
    ) -> Answer<'call, Vec<PastRelease>> {
        Box::pin(async move {
            deployments::releases(&self.api(sys).await?, environment, project, commit).await
        })
    }

    fn record_release<'call>(
        &'call self,
        sys: &'call dyn Sys,
        environment: &'call EnvironmentName,
        project: &'call ProjectName,
        commit: &'call Commit,
        request: Option<u64>,
        state: ReleaseState,
    ) -> Answer<'call, ()> {
        Box::pin(async move {
            deployments::record(
                &self.api(sys).await?,
                environment,
                project,
                commit,
                request,
                state,
            )
            .await
        })
    }

    fn branch_head<'call>(
        &'call self,
        sys: &'call dyn Sys,
        branch: &'call str,
    ) -> Answer<'call, Commit> {
        Box::pin(async move { branches::head(&self.api(sys).await?, branch).await })
    }

    fn newest_request<'call>(
        &'call self,
        sys: &'call dyn Sys,
        address: &'call ReleaseAddress,
        branch: &'call str,
    ) -> Answer<'call, Option<Request>> {
        Box::pin(async move { runs::newest_request(&self.api(sys).await?, address, branch).await })
    }

    fn request<'call>(
        &'call self,
        sys: &'call dyn Sys,
        branch: &'call str,
        ask: &'call Ask,
        dry_run: DryRun,
    ) -> Answer<'call, String> {
        Box::pin(async move {
            if dry_run == DryRun::Off {
                runs::dispatch(&self.api(sys).await?, branch, ask).await?;
            }
            Ok(runs::run_name(ask))
        })
    }
}

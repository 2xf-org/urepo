//! `Github`: the extension, release operations, and read-only repository
//! condition checks over GitHub's REST API.

use std::path::Path;
use std::sync::OnceLock;

use urepo_core::check::{
    Account, Asked, Conditions, DeploymentEnvironment, RepositoryFacts, Ruleset, Unanswered,
};
use urepo_core::ci::PullRequestComment;
use urepo_core::extension::Extension;
use urepo_core::git::Repository;
use urepo_core::model::{Commit, EnvironmentName, ExtensionName, ProjectName, ReleaseAddress};
use urepo_core::release::{Answer, GitHub, PastRelease, ReleaseError, ReleaseInputs, Request};
use urepo_sys::Sys;

use crate::asking;
use crate::github::api::Api;
use crate::github::comments;
use crate::github::settings::Settings;
use crate::github::{accounts, branches, deployments, rulesets, runs};

/// GitHub as releases, CI, and `urepo config check` use it, over the REST API.
///
/// It reads its token from `GITHUB_TOKEN` or `GH_TOKEN`, its repository
/// from `GITHUB_REPOSITORY` or else from the remote `origin` of the clone at
/// the workspace root, and its API address from `GITHUB_API_URL`. It answers
/// no [`Extension`] questions directly.
pub struct Github {
    name: ExtensionName,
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
            name: asking::name("github"),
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

    /// The API as this caller's token sees it for read-only condition checks,
    /// or why it cannot be queried.
    async fn asking<'call>(&self, sys: &'call dyn Sys) -> Result<Api<'call>, Unanswered> {
        if !Settings::has_token(sys) {
            return Err(Unanswered::NoToken);
        }
        self.api(sys).await.map_err(|error| Unanswered::Failed {
            reason: match error {
                ReleaseError::GitHub { reason, .. } => reason,
                other => other.to_string(),
            },
        })
    }
}

impl Extension for Github {
    fn name(&self) -> &ExtensionName {
        &self.name
    }

    fn schema(&self) -> u32 {
        1
    }
}

impl PullRequestComment for Github {
    fn keep<'call>(
        &'call self,
        sys: &'call dyn Sys,
        pull_request: u64,
        marker: &'call str,
        body: &'call str,
    ) -> Answer<'call, ()> {
        Box::pin(
            async move { comments::keep(&self.api(sys).await?, pull_request, marker, body).await },
        )
    }
}

impl GitHub for Github {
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
    ) -> Answer<'call, Vec<PastRelease>> {
        Box::pin(
            async move { deployments::releases(&self.api(sys).await?, environment, project).await },
        )
    }

    fn record_release<'call>(
        &'call self,
        sys: &'call dyn Sys,
        environment: &'call EnvironmentName,
        project: &'call ProjectName,
        commit: &'call Commit,
    ) -> Answer<'call, ()> {
        Box::pin(async move {
            deployments::record(&self.api(sys).await?, environment, project, commit).await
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

    fn dispatch_release<'call>(
        &'call self,
        sys: &'call dyn Sys,
        branch: &'call str,
        inputs: &'call ReleaseInputs,
    ) -> Answer<'call, ()> {
        Box::pin(async move { runs::dispatch(&self.api(sys).await?, branch, inputs).await })
    }
}

impl Conditions for Github {
    fn repository<'call>(&'call self, sys: &'call dyn Sys) -> Asked<'call, RepositoryFacts> {
        Box::pin(async move { accounts::repository(&self.asking(sys).await?).await })
    }

    fn account<'call>(
        &'call self,
        sys: &'call dyn Sys,
        login: &'call str,
    ) -> Asked<'call, Option<Account>> {
        Box::pin(async move { accounts::account(&self.asking(sys).await?, login).await })
    }

    fn team_exists<'call>(
        &'call self,
        sys: &'call dyn Sys,
        organization: &'call str,
        team: &'call str,
    ) -> Asked<'call, bool> {
        Box::pin(async move {
            accounts::team_exists(&self.asking(sys).await?, organization, team).await
        })
    }

    fn rulesets<'call>(
        &'call self,
        sys: &'call dyn Sys,
        branch: &'call str,
    ) -> Asked<'call, Vec<Ruleset>> {
        Box::pin(async move { rulesets::rulesets(&self.asking(sys).await?, branch).await })
    }

    fn file<'call>(
        &'call self,
        sys: &'call dyn Sys,
        branch: &'call str,
        path: &'call str,
    ) -> Asked<'call, Option<String>> {
        Box::pin(async move { branches::file_text(&self.asking(sys).await?, branch, path).await })
    }

    fn environments<'call>(
        &'call self,
        sys: &'call dyn Sys,
    ) -> Asked<'call, Vec<DeploymentEnvironment>> {
        Box::pin(async move { deployments::environments(&self.asking(sys).await?).await })
    }
}

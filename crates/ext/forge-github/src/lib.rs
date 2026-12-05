//! The forge extension of urepo for GitHub.
//!
//! - `checks` writes `.github/workflows/check.yml`, in `check/`, and
//!   `.github/workflows/deploy.yml`, in `deploy/`. The check keeps
//!   `~/.urepo/cache` between runs of `main`, without what stays on one
//!   machine. The deploy workflow has one job for each environment, in the
//!   GitHub environment of the same name.
//! - The marks of a commit are the artifact `urepo-marks` of a run on `main`
//!   for that commit, started by a push or a dispatch. Only such a run can
//!   write it.
//! - The record of each deploy is a GitHub deployment with the task
//!   `urepo:<project>` and the build in its payload, and its state is the
//!   newest status of that deployment.
//! - A request is a `repository_dispatch` event, `urepo-deploy`, which runs
//!   the deploy workflow of `main`.
//!
//! `check/` holds the check workflow and the marks. `deploy/` holds the
//! deploy workflow, the deployments, and the requests.
//!
//! It reads its token from `GITHUB_TOKEN` or `GH_TOKEN`, or else from
//! `gh auth token`, its repository from `GITHUB_REPOSITORY` or else from the
//! remote `origin`, and the address of the API from `GITHUB_API_URL`.

mod api;
mod check;
mod deploy;
mod settings;

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use urepo_api::{
    Commit, Config, DeployState, Deployment, ExtensionError, Forge, ForgeFile, Marks, Project,
    Request,
};
use urepo_sys::{BoxFuture, Sys};

use crate::api::Api;
use crate::settings::Settings;

/// The events that start the deploy workflow.
const DEPLOY_EVENTS: [&str; 3] = ["workflow_dispatch", "repository_dispatch", "workflow_run"];

/// The forge extension for GitHub.
#[derive(Debug)]
pub struct GitHub {
    root: PathBuf,
    settings: OnceLock<Settings>,
}

impl GitHub {
    /// The forge of the repository at `root`.
    #[must_use]
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            settings: OnceLock::new(),
        }
    }

    /// The API, with the settings that the first call read.
    async fn api<'a>(&'a self, sys: &'a dyn Sys) -> Result<Api<'a>, ExtensionError> {
        if let Some(settings) = self.settings.get() {
            return Ok(Api::new(sys, settings));
        }
        let settings = Settings::read(sys, &self.root).await?;
        Ok(Api::new(sys, self.settings.get_or_init(|| settings)))
    }
}

impl Forge for GitHub {
    fn name(&self) -> &str {
        "github"
    }

    fn checks(
        &self,
        _sys: &dyn Sys,
        config: &Config,
        projects: &[Project],
    ) -> Result<Vec<ForgeFile>, ExtensionError> {
        Ok(vec![
            check::file(config, projects),
            deploy::file(config, projects),
        ])
    }

    fn marks<'a>(
        &'a self,
        sys: &'a dyn Sys,
        commit: &'a Commit,
    ) -> BoxFuture<'a, Result<Option<Marks>, ExtensionError>> {
        Box::pin(async move { check::marks(&self.api(sys).await?, commit).await })
    }

    fn record<'a>(
        &'a self,
        sys: &'a dyn Sys,
        project: &'a str,
        environment: &'a str,
    ) -> BoxFuture<'a, Result<Vec<Deployment>, ExtensionError>> {
        Box::pin(async move { deploy::list(&self.api(sys).await?, project, environment).await })
    }

    fn add_record<'a>(
        &'a self,
        sys: &'a dyn Sys,
        deployment: &'a Deployment,
    ) -> BoxFuture<'a, Result<String, ExtensionError>> {
        Box::pin(async move { deploy::add(&self.api(sys).await?, deployment).await })
    }

    fn set_state<'a>(
        &'a self,
        sys: &'a dyn Sys,
        id: &'a str,
        state: DeployState,
    ) -> BoxFuture<'a, Result<(), ExtensionError>> {
        Box::pin(async move { deploy::set_state(&self.api(sys).await?, id, state).await })
    }

    fn request<'a>(
        &'a self,
        sys: &'a dyn Sys,
        request: &'a Request,
    ) -> BoxFuture<'a, Result<(), ExtensionError>> {
        Box::pin(async move { deploy::request(&self.api(sys).await?, request).await })
    }

    fn person<'a>(&'a self, _sys: &'a dyn Sys) -> BoxFuture<'a, Result<String, ExtensionError>> {
        Box::pin(async { deploy::person() })
    }

    fn only_main<'a>(
        &'a self,
        _sys: &'a dyn Sys,
        environment: &'a str,
    ) -> BoxFuture<'a, Result<bool, ExtensionError>> {
        Box::pin(async move { deploy::only_main(environment) })
    }

    fn registry<'a>(
        &'a self,
        _sys: &'a dyn Sys,
        project: &'a str,
    ) -> BoxFuture<'a, Result<String, ExtensionError>> {
        Box::pin(async move { deploy::registry(project) })
    }

    /// A job deploys when it runs a workflow file of `main`, on `main`, for
    /// an event of the deploy workflow. The check workflow runs on a push or
    /// a pull request.
    fn deploys_here(&self, sys: &dyn Sys) -> bool {
        let variable = |name: &str| sys.variable(name).unwrap_or_default();
        variable("GITHUB_ACTIONS") == "true"
            && variable("GITHUB_REF") == "refs/heads/main"
            && variable("GITHUB_WORKFLOW_REF").ends_with("@refs/heads/main")
            && DEPLOY_EVENTS.contains(&variable("GITHUB_EVENT_NAME").as_str())
    }
}

#[cfg(test)]
mod tests;

//! The forge extension of urepo for GitHub.
//!
//! - `checks` writes `.github/workflows/check.yml` and
//!   `.github/workflows/deploy.yml`.
//! - The marks of a commit are the artifact `urepo-marks` of the run of the
//!   check workflow for a push of that commit to `main`. Only such a run can
//!   write it.
//! - Each deploy is a GitHub deployment with the task `urepo:<project>`, and
//!   its state is the newest status of that deployment.
//! - A request is a `repository_dispatch` event, `urepo-deploy`, which runs
//!   the deploy workflow of `main`.
//!
//! It reads its token from `GITHUB_TOKEN` or `GH_TOKEN`, or else from
//! `gh auth token`, its repository from `GITHUB_REPOSITORY` or else from the
//! remote `origin`, and the address of the API from `GITHUB_API_URL`.

mod api;
mod deployments;
mod marks;
mod settings;
mod workflows;

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde_json::json;
use urepo_api::{
    Commit, Config, DeployState, Deployment, ExtensionError, Forge, ForgeFile, Marks, Request,
};
use urepo_sys::{BoxFuture, Method, Sys};

use crate::api::Api;
use crate::settings::Settings;

/// The workflow file of the deploy job.
const DEPLOY_WORKFLOW: &str = ".github/workflows/deploy.yml";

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
    fn name(&self) -> &'static str {
        "github"
    }

    fn checks(&self, config: &Config) -> Vec<ForgeFile> {
        workflows::files(config)
    }

    fn marks<'a>(
        &'a self,
        sys: &'a dyn Sys,
        commit: &'a Commit,
    ) -> BoxFuture<'a, Result<Option<Marks>, ExtensionError>> {
        Box::pin(async move { marks::read(&self.api(sys).await?, commit).await })
    }

    fn deployments<'a>(
        &'a self,
        sys: &'a dyn Sys,
        project: &'a str,
        environment: &'a str,
    ) -> BoxFuture<'a, Result<Vec<Deployment>, ExtensionError>> {
        Box::pin(
            async move { deployments::list(&self.api(sys).await?, project, environment).await },
        )
    }

    fn add_deployment<'a>(
        &'a self,
        sys: &'a dyn Sys,
        deployment: &'a Deployment,
    ) -> BoxFuture<'a, Result<String, ExtensionError>> {
        Box::pin(async move { deployments::add(&self.api(sys).await?, deployment).await })
    }

    fn set_state<'a>(
        &'a self,
        sys: &'a dyn Sys,
        id: &'a str,
        state: DeployState,
    ) -> BoxFuture<'a, Result<(), ExtensionError>> {
        Box::pin(async move { deployments::set_state(&self.api(sys).await?, id, state).await })
    }

    fn request<'a>(
        &'a self,
        sys: &'a dyn Sys,
        request: &'a Request,
    ) -> BoxFuture<'a, Result<(), ExtensionError>> {
        Box::pin(async move {
            let api = self.api(sys).await?;
            let body = json!({
                "event_type": "urepo-deploy",
                "client_payload": {
                    "project": request.project,
                    "environment": request.environment,
                },
            });
            api.send(Method::Post, &api.repository("/dispatches"), Some(&body))
                .await?;
            Ok(())
        })
    }

    fn deploys_here(&self, sys: &dyn Sys) -> bool {
        let variable = |name: &str| sys.variable(name).unwrap_or_default();
        variable("GITHUB_ACTIONS") == "true"
            && variable("GITHUB_REF") == "refs/heads/main"
            && variable("GITHUB_WORKFLOW_REF").contains(&format!("/{DEPLOY_WORKFLOW}@"))
    }
}

#[cfg(test)]
mod tests;

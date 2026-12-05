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
//! - Each deploy is a GitHub deployment with the task `urepo:<project>` and
//!   its run in the payload, for people to see. What urepo trusts of it is
//!   the artifact `urepo-deploys-*` that its job uploads to that run, a run
//!   of the deploy workflow on `main`. Only such a run can write it.
//! - A request is a `repository_dispatch` event, `urepo-deploy`, which runs
//!   the deploy workflow of `main`.
//!
//! `check/` holds the check workflow and the marks, and answers
//! [`ForgeChecks`](urepo_api::ForgeChecks). `deploy/` holds the deploy
//! workflow, the deployments, the requests, and the facts of a job, and
//! answers [`ForgeDeploys`](urepo_api::ForgeDeploys).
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

use urepo_api::{Config, ExtensionError, Forge};
use urepo_sys::Sys;

use crate::api::Api;
use crate::settings::Settings;

/// The runner of a job when `[check]` names none.
const DEFAULT_RUNNER: &str = "ubuntu-latest";

/// The forge extension for GitHub.
#[derive(Debug)]
pub struct GitHub {
    root: PathBuf,
    settings: OnceLock<Settings>,
    runs: deploy::Runs,
}

impl GitHub {
    /// The forge of the repository at `root`.
    #[must_use]
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            settings: OnceLock::new(),
            runs: deploy::Runs::default(),
        }
    }

    /// The API, with the settings that the first call read.
    pub(crate) async fn api<'a>(&'a self, sys: &'a dyn Sys) -> Result<Api<'a>, ExtensionError> {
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
}

/// `text` with the runner of `[check]` and the version of urepo that the
/// file pins, in place of `@RUNNER@` and `@VERSION@`.
pub(crate) fn fill(text: &str, config: &Config) -> String {
    let runner = config.runner.as_deref().unwrap_or(DEFAULT_RUNNER);
    text.replace("@RUNNER@", runner)
        .replace("@VERSION@", &config.urepo)
}

#[cfg(test)]
mod tests;

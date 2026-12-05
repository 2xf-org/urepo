//! The Forge extension point: where the checks run, and where the record of
//! what each environment runs lives.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use urepo_sys::{BoxFuture, Sys};

use crate::build::Build;
use crate::commit::Commit;
use crate::config::Config;
use crate::error::ExtensionError;

/// An extension that knows one forge, such as `urepo-forge-github`.
///
/// Its questions are those of the design: `checks`, the marks that a check
/// leaves, the `record` of each deploy, and a `request` for a deploy. The
/// forge keeps task results between runs in the workflows that `checks`
/// writes.
pub trait Forge: Send + Sync {
    /// The name of the forge, such as `github`.
    fn name(&self) -> &'static str;

    /// `checks`: the files that run the checks on the forge, and the deploys
    /// that follow them.
    ///
    /// # Errors
    ///
    /// When the file cannot be written as workflows of the forge.
    fn checks(&self, sys: &dyn Sys, config: &Config) -> Result<Vec<ForgeFile>, ExtensionError>;

    /// The marks that the check of `commit` on `main` left, or `None` when
    /// no check of it on `main` left marks.
    fn marks<'a>(
        &'a self,
        sys: &'a dyn Sys,
        commit: &'a Commit,
    ) -> BoxFuture<'a, Result<Option<Marks>, ExtensionError>>;

    /// `record`: each deploy of `project` to `environment`, newest first.
    fn record<'a>(
        &'a self,
        sys: &'a dyn Sys,
        project: &'a str,
        environment: &'a str,
    ) -> BoxFuture<'a, Result<Vec<Deployment>, ExtensionError>>;

    /// Adds a deploy of `build` to `environment`, in `state`, to the record,
    /// and returns the id of the new [`Deployment`].
    fn add_record<'a>(
        &'a self,
        sys: &'a dyn Sys,
        environment: &'a str,
        build: &'a Build,
        state: DeployState,
    ) -> BoxFuture<'a, Result<String, ExtensionError>>;

    /// Sets the state of the deploy with the id `id`.
    fn set_state<'a>(
        &'a self,
        sys: &'a dyn Sys,
        id: &'a str,
        state: DeployState,
    ) -> BoxFuture<'a, Result<(), ExtensionError>>;

    /// `request`: asks the forge to deploy.
    fn request<'a>(
        &'a self,
        sys: &'a dyn Sys,
        request: &'a Request,
    ) -> BoxFuture<'a, Result<(), ExtensionError>>;

    /// Whether this process is the deploy job of the forge, on `main`, so
    /// that a deploy runs here and is not requested.
    fn deploys_here(&self, sys: &dyn Sys) -> bool;
}

/// A file that a forge reads, such as a workflow.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeFile {
    /// The path, from the root of the repository.
    pub path: String,
    /// The whole text of the file.
    pub text: String,
}

/// What the check of one commit on `main` says of each project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Marks {
    /// The mark of each project, by name.
    pub projects: BTreeMap<String, Mark>,
}

/// Whether the checks of a project passed at a commit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mark {
    /// Every check task of the project passed.
    Passed,
    /// A check task of the project failed, or did not run.
    Failed,
}

/// One deploy of a build to an environment, as the record of the forge
/// holds it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Deployment {
    /// What the forge names the deploy by. Ids grow, so a deploy with a
    /// smaller id started earlier.
    pub id: String,
    /// The environment that it deploys to.
    pub environment: String,
    /// The build that it deploys.
    pub build: Build,
    /// How far it got.
    pub state: DeployState,
}

/// How far a deploy got.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeployState {
    /// It waits to start.
    Waiting,
    /// It runs, or waits for the deploy before it to end.
    Running,
    /// The environment runs the build.
    Succeeded,
    /// It stopped before the environment ran the build, or its `verify`
    /// failed.
    Failed,
}

/// A request to deploy a project to an environment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    /// The name of the project to deploy.
    pub project: String,
    /// The environment to deploy it to.
    pub environment: String,
    /// The commit that the person was shown. The deploy job deploys it, or
    /// refuses.
    pub commit: Commit,
}

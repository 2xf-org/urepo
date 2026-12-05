//! The Forge extension point: where the checks run, and where the facts of
//! each deploy live.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use urepo_sys::{BoxFuture, Sys};

use crate::commit::Commit;
use crate::config::Config;
use crate::error::ExtensionError;

/// An extension that knows one forge, such as `urepo-forge-github`.
pub trait Forge: Send + Sync {
    /// The name of the forge, such as `github`.
    fn name(&self) -> &'static str;

    /// `checks`: the files that run the checks on the forge, and the deploys
    /// that follow them.
    ///
    /// # Errors
    ///
    /// When a file of the repository that the workflows copy cannot be read.
    fn checks(&self, sys: &dyn Sys, config: &Config) -> Result<Vec<ForgeFile>, ExtensionError>;

    /// The marks of the check of `commit` on `main`, or `None` when no check
    /// of it on `main` left marks.
    fn marks<'a>(
        &'a self,
        sys: &'a dyn Sys,
        commit: &'a Commit,
    ) -> BoxFuture<'a, Result<Option<Marks>, ExtensionError>>;

    /// The deploys of `project` to `environment`, newest first.
    fn deployments<'a>(
        &'a self,
        sys: &'a dyn Sys,
        project: &'a str,
        environment: &'a str,
    ) -> BoxFuture<'a, Result<Vec<Deployment>, ExtensionError>>;

    /// Saves a new deploy, and returns what names it for
    /// [`set_state`](Self::set_state).
    fn add_deployment<'a>(
        &'a self,
        sys: &'a dyn Sys,
        deployment: &'a Deployment,
    ) -> BoxFuture<'a, Result<String, ExtensionError>>;

    /// Sets the state of the deploy that `id` names.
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
    /// The text.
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

/// One deploy of a build of a project to an environment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Deployment {
    /// The project.
    pub project: String,
    /// The environment.
    pub environment: String,
    /// The commit of the build.
    pub commit: Commit,
    /// The digest of the build.
    pub build: String,
    /// The files that the build keeps, from the root of the repository.
    pub keep: Vec<String>,
    /// How far it got.
    pub state: DeployState,
}

/// How far a deploy got.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeployState {
    /// It waits to start.
    Waiting,
    /// It runs.
    Running,
    /// The environment runs the build.
    Succeeded,
    /// It stopped before the environment ran the build.
    Failed,
}

/// A request to deploy a project to an environment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    /// The project.
    pub project: String,
    /// The environment.
    pub environment: String,
    /// The commit that the person was shown. The deploy job deploys it, or
    /// refuses.
    pub commit: Commit,
}

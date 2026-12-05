//! The deploy side of the Forge extension point: where the record of what
//! each environment runs lives, requests, and where urepo runs.

use serde::{Deserialize, Serialize};
use urepo_sys::{BoxFuture, Sys};

use crate::{Build, Commit, ExtensionError};

/// The deploy side of a forge, such as `urepo-forge-github`: the `record`
/// of each deploy, a `request` for a deploy, and the facts of the job that
/// urepo runs in.
pub trait ForgeDeploys: Send + Sync {
    /// `record`: each deploy of `project` to `environment`, newest first.
    fn record<'a>(
        &'a self,
        sys: &'a dyn Sys,
        project: &'a str,
        environment: &'a str,
    ) -> BoxFuture<'a, Result<Vec<DeployRecord>, ExtensionError>>;

    /// Adds `deployment` to the record, and returns the id that the forge
    /// gives it, in place of its `id`.
    fn add_record<'a>(
        &'a self,
        sys: &'a dyn Sys,
        deployment: &'a DeployRecord,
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

    /// Whether the forge lets only `main` deploy to `environment`. It
    /// answers `Ok` when it does, and an error that names the fix when it
    /// does not, or when it cannot tell. A deploy is requested only after an
    /// `Ok`.
    fn only_main<'a>(
        &'a self,
        _sys: &'a dyn Sys,
        _environment: &'a str,
    ) -> BoxFuture<'a, Result<(), ExtensionError>> {
        ExtensionError::later("the branch rules of an environment")
    }

    /// Where the images of `project` go, such as `ghcr.io/acme/acme/a`.
    fn registry<'a>(
        &'a self,
        _sys: &'a dyn Sys,
        _project: &'a str,
    ) -> BoxFuture<'a, Result<String, ExtensionError>> {
        ExtensionError::later("the registry of the forge")
    }

    /// Where this process runs, as the forge knows it: on a machine of a
    /// person, or in a job of the forge for a branch.
    fn job(&self, sys: &dyn Sys) -> Job;
}

/// Where urepo runs, as the forge knows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Job {
    /// Not in a job of the forge, such as on a laptop.
    Laptop,
    /// In a job of the forge.
    Ci {
        /// The branch that the job runs for, such as `main`.
        branch: String,
        /// Whether it is a job of the deploy workflow of `main`, where a
        /// deploy runs and is not requested.
        deploys: bool,
    },
}

/// One deploy of a build to an environment, as the record of the forge
/// holds it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeployRecord {
    /// What the forge names the deploy by. Ids grow, so a deploy with a
    /// smaller id started earlier.
    pub id: String,
    /// The environment that it deploys to.
    pub environment: String,
    /// The build that it deploys.
    pub build: Build,
    /// How far it got.
    pub state: DeployState,
    /// The login of the person who asked for it, or `None` when a check of
    /// `main` started it.
    #[serde(default)]
    pub by: Option<String>,
    /// The reason of `--force`, or `None` when the second rule held.
    #[serde(default)]
    pub force: Option<String>,
}

/// How far a deploy got.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeployState {
    /// It waits for the approval of a person that `approve` names.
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
    /// Whether it approves a deploy that waits, with `--approve`.
    #[serde(default)]
    pub approve: bool,
    /// The reason of `--force`, or `None`.
    #[serde(default)]
    pub force: Option<String>,
    /// The login of the person who asks, or `None` when the forge knows it
    /// by itself.
    #[serde(default)]
    pub by: Option<String>,
}

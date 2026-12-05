//! The Deploy extension point: how to make a build of a project, and how to
//! make an environment run it.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use urepo_sys::{BoxFuture, Sys};

use crate::build::Build;
use crate::commit::Commit;
use crate::error::ExtensionError;
use crate::tasks::Tasks;

/// An extension that deploys to one kind of host, such as
/// `urepo-deploy-wrangler`.
pub trait Deploy: Send + Sync {
    /// The name that `deploy` writes, such as `wrangler`.
    fn name(&self) -> &'static str;

    /// `build`: make a build of this project at this commit.
    ///
    /// It runs the tasks that it needs through `tasks`, and answers with the
    /// files to keep. A program that answers this question runs
    /// `urepo run <project>:<task>` for the same effect.
    fn build<'a>(
        &'a self,
        sys: &'a dyn Sys,
        question: &'a BuildQuestion,
        tasks: &'a dyn Tasks,
    ) -> BoxFuture<'a, Result<BuildAnswer, ExtensionError>>;

    /// `run`: make this environment run this build. It returns when the host
    /// reports the deploy as done.
    fn run<'a>(
        &'a self,
        sys: &'a dyn Sys,
        question: &'a RunQuestion,
    ) -> BoxFuture<'a, Result<RunAnswer, ExtensionError>>;
}

/// A project, as a deploy extension sees it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectPlace {
    /// The name.
    pub name: String,
    /// The folder, from the root of the repository.
    pub path: String,
}

/// The question `build`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildQuestion {
    /// The root of the repository, checked out at `commit`.
    pub root: PathBuf,
    /// The project.
    pub project: ProjectPlace,
    /// The commit.
    pub commit: Commit,
}

/// The answer to `build`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildAnswer {
    /// The files and folders to keep with the build, from the root of the
    /// repository.
    pub keep: Vec<String>,
}

/// The question `run`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunQuestion {
    /// The root of the repository.
    pub root: PathBuf,
    /// The project.
    pub project: ProjectPlace,
    /// The environment, such as `qa`.
    pub environment: String,
    /// The commit that the environment runs before, or `None` when it runs
    /// no build of the project.
    pub from: Option<Commit>,
    /// The build to run.
    pub build: Build,
    /// The folder that holds the kept files of the build, at their paths from
    /// the root of the repository.
    pub files: PathBuf,
}

/// The answer to `run`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunAnswer {}

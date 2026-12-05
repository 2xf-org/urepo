//! The Deploy extension point: how to make a build of a project, and how to
//! make an environment run it.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use urepo_sys::{BoxFuture, Sys};

use crate::build::Build;
use crate::commit::Commit;
use crate::error::ExtensionError;
use crate::project::Project;
use crate::tasks::Tasks;

/// An extension that deploys to one kind of host, such as
/// `urepo-deploy-wrangler`.
pub trait Deploy: Send + Sync {
    /// The name that `deploy` writes, such as `wrangler`.
    fn name(&self) -> &str;

    /// The keys of `[project.<name>.deploy]` that it reads, beside `use` and
    /// `verify`, such as `service`. The deploy of a project that sets
    /// another key is refused.
    fn settings(&self) -> Vec<String> {
        Vec::new()
    }

    /// `build`: make a build of this project at this commit.
    ///
    /// It runs the tasks that it needs through `tasks`, and answers with the
    /// files to keep, or the image that it pushed. The core makes the
    /// [`Build`] from the answer: the digest of an image, or of the kept
    /// files.
    fn build<'a>(
        &'a self,
        _sys: &'a dyn Sys,
        _question: &'a BuildQuestion,
        _tasks: &'a dyn Tasks,
    ) -> BoxFuture<'a, Result<BuildAnswer, ExtensionError>> {
        ExtensionError::later("the build of this deploy extension")
    }

    /// `run`: make this environment run this build. It returns when the host
    /// reports the deploy as healthy.
    fn run<'a>(
        &'a self,
        _sys: &'a dyn Sys,
        _question: &'a RunQuestion,
    ) -> BoxFuture<'a, Result<RunAnswer, ExtensionError>> {
        ExtensionError::later("the deploy of this deploy extension")
    }

    /// `verify`: check that the environment works after `run`. When it
    /// fails, the deploy fails. An extension that has no check of its own
    /// passes.
    fn verify<'a>(
        &'a self,
        _sys: &'a dyn Sys,
        _question: &'a RunQuestion,
    ) -> BoxFuture<'a, Result<RunAnswer, ExtensionError>> {
        Box::pin(async { Ok(RunAnswer {}) })
    }
}

/// A project, as a deploy extension sees it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectPlace {
    /// The name, as `urepo list` shows it.
    pub name: String,
    /// The folder, from the root of the repository.
    pub path: String,
    /// The keys of `[project.<name>.deploy]` that the deploy extension reads,
    /// such as `service`, by key.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub settings: BTreeMap<String, String>,
}

impl ProjectPlace {
    /// `project`, as a deploy extension sees it.
    #[must_use]
    pub fn of(project: &Project) -> Self {
        Self {
            name: project.name.clone(),
            path: project.path.clone(),
            settings: project
                .deploy
                .as_ref()
                .map(|deploy| deploy.settings.clone())
                .unwrap_or_default(),
        }
    }
}

/// The question `build`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildQuestion {
    /// The root of the repository, which holds `commit`.
    pub root: PathBuf,
    /// `{context}`: a folder that holds the project, the projects that it
    /// needs, and the root files of their workspace, each at its path from
    /// the root of the repository.
    pub context: PathBuf,
    /// The project to build.
    pub project: ProjectPlace,
    /// The commit to build.
    pub commit: Commit,
    /// `{environment}`, when the build command names it, so the build is made
    /// once for each environment, or `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub environment: Option<String>,
    /// Where an image of the build goes, as the forge answers it, such as
    /// `ghcr.io/acme/acme/a`, or `None` when the forge has no registry. The
    /// Dockerfile of a project is `<folder of the project>/Dockerfile`. The
    /// keys `image` and `dockerfile` of `[project.<name>.deploy]` override
    /// both.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registry: Option<String>,
}

/// The answer to `build`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildAnswer {
    /// The files and folders to keep with the build, from the root of the
    /// repository.
    pub keep: Vec<String>,
    /// The image that the build pushed, with its digest, such as
    /// `ghcr.io/acme/a@sha256:5b0e`, or `None` when it pushed no image.
    pub image: Option<String>,
}

/// The question `run`, and the question `verify` after it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunQuestion {
    /// The root of the repository.
    pub root: PathBuf,
    /// `{context}`, as in [`BuildQuestion::context`].
    pub context: PathBuf,
    /// The project to deploy.
    pub project: ProjectPlace,
    /// The environment, such as `qa`.
    pub environment: String,
    /// `{from}`: the commit that the environment runs before, or `None` when
    /// it runs no build of the project.
    pub from: Option<Commit>,
    /// The build to run.
    pub build: Build,
    /// The folder that holds the kept files of the build, at their paths from
    /// the root of the repository.
    pub files: PathBuf,
}

/// The answer to `run` and to `verify`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunAnswer {}

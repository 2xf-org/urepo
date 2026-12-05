//! The Deploy extension point: how to make a build of a project, and how to
//! make an environment run it.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use urepo_sys::{BoxFuture, Sys};

use crate::{Build, Commit, ExtensionError, Project, RegistryLogin, Tasks};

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

    /// The secrets of the environment that its commands need, such as
    /// `CLOUDFLARE_API_TOKEN`. Its commands get these and no other secret.
    fn secrets(&self) -> Vec<String> {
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

    /// `preview`: say what `run` would change in this environment, for
    /// `--dry-run` of a deploy, such as the plan that `pulumi preview`
    /// prints. An extension that answers nothing here is not built for it.
    fn preview<'a>(
        &'a self,
        _sys: &'a dyn Sys,
        _question: &'a RunQuestion,
    ) -> BoxFuture<'a, Result<String, ExtensionError>> {
        ExtensionError::later("the preview of this deploy extension")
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
    /// The outputs of each task of the project that has outputs, such as
    /// `dist` for `build`, as paths from the folder of the project, by task.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub outputs: BTreeMap<String, Vec<String>>,
    /// The secrets that `secrets` of `[project.<name>.deploy]` names. A
    /// deploy extension gives its programs these and its own, and no other
    /// variable.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub secrets: Vec<String>,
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
            outputs: project
                .tasks
                .iter()
                .filter(|task| !task.outputs.is_empty())
                .map(|task| (task.name.clone(), task.outputs.clone()))
                .collect(),
            secrets: project
                .deploy
                .as_ref()
                .map(|deploy| deploy.commands.secrets.clone())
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
    /// How docker logs in to `registry`, or `None` when urepo does not log
    /// it in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registry_login: Option<RegistryLogin>,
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
    /// `{context}` at the commit of the build, with the kept files of the
    /// build, each at its path from the root of the repository. It holds the
    /// project and its configuration as they were when the build was made,
    /// which `run` reads in place of the checkout.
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

#[cfg(test)]
mod tests {
    use urepo_sys::sim::World;

    use super::*;
    use crate::{Build, Commit};

    struct Bare;

    impl Deploy for Bare {
        fn name(&self) -> &str {
            "bare"
        }
    }

    #[test]
    fn a_deploy_extension_with_no_preview_says_that_it_is_not_built() {
        let commit: Commit = "3e1f0c2".parse().unwrap();
        let question = RunQuestion {
            root: PathBuf::from("/repo"),
            context: PathBuf::from("/context"),
            project: ProjectPlace {
                name: "c".to_owned(),
                path: "c".to_owned(),
                settings: BTreeMap::new(),
                outputs: BTreeMap::new(),
                secrets: Vec::new(),
            },
            environment: "qa".to_owned(),
            from: None,
            build: Build {
                project: "c".to_owned(),
                commit,
                digest: "5b0e".to_owned(),
                keep: Vec::new(),
                image: None,
            },
            files: PathBuf::from("/files"),
        };
        let mut world = World::new(1);
        let answer = world
            .run(async |sys| Bare.preview(sys, &question).await)
            .finished();
        assert_eq!(
            answer,
            Some(Err(ExtensionError::not_built(
                "the preview of this deploy extension"
            )))
        );
    }
}

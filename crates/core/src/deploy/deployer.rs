//! What a deploy reads: the projects, the forge, the deploy extensions, and
//! the commits of `main`.

use std::path::PathBuf;

use urepo_api::{
    Commit, Config, DeployState, Deployment, Environment, Extensions, History, Project, Tasks,
};
use urepo_sys::Sys;

use crate::deploy::error::DeployError;
use crate::links;

/// Everything that a deploy reads and uses.
pub struct Deployer<'deployer> {
    /// The world.
    pub sys: &'deployer dyn Sys,
    /// The root of the repository.
    pub root: PathBuf,
    /// The cache folder of this machine, `~/.urepo/cache`.
    pub cache: PathBuf,
    /// The file.
    pub config: &'deployer Config,
    /// The projects.
    pub projects: &'deployer [Project],
    /// The extensions.
    pub extensions: &'deployer Extensions,
    /// The commits of `main`.
    pub history: &'deployer dyn History,
    /// Runs the tasks that a build needs.
    pub tasks: &'deployer dyn Tasks,
}

/// What an environment runs of a project.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Live {
    /// The newest deploy that the environment ran to its end.
    pub(crate) deployment: Option<Deployment>,
    /// Whether a newer deploy failed.
    pub(crate) failed: bool,
    /// Whether a newer deploy runs now.
    pub(crate) running: bool,
}

impl Live {
    /// The commit that the environment runs.
    pub(crate) fn commit(&self) -> Option<&Commit> {
        self.deployment
            .as_ref()
            .map(|deployment| &deployment.commit)
    }
}

/// A commit of `main`, with the projects that it changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Changing {
    /// The commit.
    pub(crate) commit: Commit,
    /// The projects that it changes, by name.
    pub(crate) projects: Vec<String>,
}

impl Deployer<'_> {
    /// The project named `name`.
    pub(crate) fn project(&self, name: &str) -> Result<&Project, DeployError> {
        self.projects
            .iter()
            .find(|project| project.name == name)
            .ok_or_else(|| DeployError::NoProject {
                project: name.to_owned(),
            })
    }

    /// The projects that are deployed, each after the projects that it
    /// needs, by name among equals.
    pub(crate) fn deployed(&self) -> Vec<&Project> {
        let mut deployed: Vec<&Project> = self
            .projects
            .iter()
            .filter(|project| project.deploy.is_some())
            .collect();
        deployed.sort_by_key(|project| {
            (
                links::needed(self.projects, project).len(),
                project.name.clone(),
            )
        });
        deployed
    }

    /// The environment named `name`, with its place in the order.
    pub(crate) fn environment(&self, name: &str) -> Result<(usize, &Environment), DeployError> {
        self.config
            .environment(name)
            .ok_or_else(|| DeployError::NoEnvironment {
                environment: name.to_owned(),
                known: self
                    .config
                    .environments
                    .iter()
                    .map(|environment| environment.name.as_str())
                    .collect::<Vec<&str>>()
                    .join(", "),
            })
    }

    /// What `environment` runs of `project`.
    pub(crate) async fn live(&self, project: &str, environment: &str) -> Result<Live, DeployError> {
        let deployments = self
            .extensions
            .forge
            .deployments(self.sys, project, environment)
            .await?;
        let mut live = Live::default();
        for deployment in deployments {
            match deployment.state {
                DeployState::Succeeded => {
                    live.deployment = Some(deployment);
                    break;
                }
                DeployState::Failed => live.failed = true,
                DeployState::Running => live.running = true,
                DeployState::Waiting => {}
            }
        }
        Ok(live)
    }

    /// The commits of `main` after `since` and up to `until` that change
    /// `project` or a project that it needs, oldest first.
    pub(crate) async fn changes(
        &self,
        project: &Project,
        since: Option<&Commit>,
        until: &Commit,
    ) -> Result<Vec<Changing>, DeployError> {
        let mut watched: Vec<&str> = links::needed(self.projects, project)
            .iter()
            .map(|needed| needed.name.as_str())
            .collect();
        watched.push(&project.name);
        let mut changing = Vec::new();
        for change in self.history.changes(since, until).await? {
            let mut projects: Vec<String> = change
                .files
                .iter()
                .filter_map(|file| links::owner(self.projects, file))
                .map(|owner| owner.name.clone())
                .filter(|name| watched.contains(&name.as_str()))
                .collect();
            projects.sort();
            projects.dedup();
            if !projects.is_empty() {
                changing.push(Changing {
                    commit: change.commit,
                    projects,
                });
            }
        }
        Ok(changing)
    }
}

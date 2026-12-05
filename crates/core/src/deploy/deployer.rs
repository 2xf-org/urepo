//! What a deploy reads: the projects, the forge, the deploy extensions, and
//! the commits of `main`.

use std::path::PathBuf;

use urepo_api::path;
use urepo_api::{
    Commit, Config, DeployState, Deployment, Environment, Extensions, FILE, History, Project, Tasks,
};
use urepo_sys::Sys;

use crate::deploy::error::DeployError;
use crate::links;

/// Everything that a deploy reads and uses.
pub struct Deployer<'deployer> {
    /// What reads files and clocks, and starts processes.
    pub sys: &'deployer dyn Sys,
    /// The root of the repository.
    pub root: PathBuf,
    /// `~/.urepo/cache`, which keeps the files of each build in `builds/`.
    pub cache: PathBuf,
    /// What `urepo.toml` decides.
    pub config: &'deployer Config,
    /// Every project of the repository.
    pub projects: &'deployer [Project],
    /// The forge and the deploy extensions.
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
    /// Whether a deploy after it failed.
    pub(crate) failed: bool,
}

impl Live {
    /// The commit that the environment runs.
    pub(crate) fn commit(&self) -> Option<&Commit> {
        self.deployment
            .as_ref()
            .map(|deployment| &deployment.build.commit)
    }
}

/// A commit of `main`, with the projects that it changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Changing {
    /// A commit of `main`.
    pub(crate) commit: Commit,
    /// The names of the projects that it changes.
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
        let by_name = links::by_name(self.projects);
        deployed
            .sort_by_key(|project| (links::needed(&by_name, project).len(), project.name.clone()));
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
        let record = self
            .extensions
            .forge
            .record(self.sys, project, environment)
            .await?;
        let mut live = Live::default();
        for deployment in record {
            match deployment.state {
                DeployState::Succeeded => {
                    live.deployment = Some(deployment);
                    break;
                }
                DeployState::Failed => live.failed = true,
                DeployState::Running | DeployState::Waiting => {}
            }
        }
        Ok(live)
    }

    /// The commits of `main` after `since` and up to `until` that change
    /// `project` or a project that it needs, oldest first.
    ///
    /// A file changes the project whose folder holds it, and each project
    /// whose workspace has it as a root file. `urepo.toml` changes every
    /// project, because it holds their tasks.
    pub(crate) async fn changes(
        &self,
        project: &Project,
        since: Option<&Commit>,
        until: &Commit,
    ) -> Result<Vec<Changing>, DeployError> {
        let by_name = links::by_name(self.projects);
        let mut watched: Vec<&Project> = links::needed(&by_name, project);
        watched.push(project);
        let mut changing = Vec::new();
        for change in self.history.changes(since, until).await? {
            let mut projects: Vec<String> = Vec::new();
            for file in &change.files {
                let owner = links::owner(self.projects, file).map(|owner| owner.name.as_str());
                for watched in &watched {
                    let root = watched
                        .workspace
                        .files
                        .iter()
                        .any(|name| &path::join(&watched.workspace.path, name) == file);
                    if Some(watched.name.as_str()) == owner || root || file == FILE {
                        projects.push(watched.name.clone());
                    }
                }
            }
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

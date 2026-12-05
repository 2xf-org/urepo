//! What a deploy reads: the projects, the forge, the deploy extensions, and
//! the commits of `main`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use urepo_api::path;
use urepo_api::{
    Builds, Change, Commit, Config, DeployRecord, DeployState, Environment, Extensions, FILE,
    History, Project, Tasks, Tool,
};
use urepo_sys::Sys;

use crate::deploy::error::DeployError;
use crate::hash;
use crate::links;

/// Everything that a deploy reads and uses.
pub struct Deployer<'deployer> {
    /// What reads files and clocks, and starts processes.
    pub sys: &'deployer dyn Sys,
    /// The root of the repository.
    pub root: PathBuf,
    /// What `urepo.toml` decides.
    pub config: &'deployer Config,
    /// Every project of the repository.
    pub projects: &'deployer [Project],
    /// The forge and the deploy extensions.
    pub extensions: &'deployer Extensions,
    /// The commits of `main`.
    pub history: &'deployer dyn History,
    /// Installs the dependencies of a project before its deploy.
    pub tasks: &'deployer dyn Tasks,
    /// Makes, finds, and keeps builds.
    pub builds: &'deployer dyn Builds,
    /// Reads the text of a `urepo.toml`, or `None` when it breaks a rule, to
    /// compare it at two commits.
    pub parse: fn(&str) -> Option<Config>,
}

/// What an environment runs of a project.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Live {
    /// The newest deploy that the environment ran to its end.
    pub(crate) deployment: Option<DeployRecord>,
    /// Whether a deploy after it failed.
    pub(crate) failed: bool,
    /// Whether the newest deploy waits for an approval.
    pub(crate) waiting: bool,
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
        self.config.environment(name).ok_or_else(|| {
            let known: Vec<&str> = self
                .config
                .environments
                .iter()
                .map(|environment| environment.name.as_str())
                .collect();
            DeployError::NoEnvironment {
                environment: name.to_owned(),
                known: if known.is_empty() {
                    format!("add environments = [\"{name}\"] at the top of urepo.toml")
                } else {
                    format!("use one of {}", known.join(", "))
                },
            }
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
        for (place, deployment) in record.into_iter().enumerate() {
            match deployment.state {
                DeployState::Succeeded => {
                    live.deployment = Some(deployment);
                    break;
                }
                DeployState::Failed => live.failed = true,
                DeployState::Waiting => live.waiting |= place == 0,
                DeployState::Running => {}
            }
        }
        Ok(live)
    }

    /// The commits of `main` after `since` and up to `until` that change
    /// `project` or a project that it needs, oldest first.
    ///
    /// A file changes the project whose folder holds it, and each project
    /// whose workspace has it as a root file. `urepo.toml` changes a project
    /// only when what it says about that project changes: see
    /// [`part`](Self::part).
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
            let file_parts = if change.files.iter().any(|file| file == FILE) {
                Some(self.file_parts(&change, &watched).await?)
            } else {
                None
            };
            let mut projects: Vec<String> = Vec::new();
            for file in &change.files {
                let owner = links::owner(self.projects, file).map(|owner| owner.name.as_str());
                for watched in &watched {
                    let root = watched
                        .workspace
                        .files
                        .iter()
                        .any(|name| &path::join(&watched.workspace.path, name) == file);
                    let in_file = file == FILE
                        && file_parts
                            .as_ref()
                            .is_some_and(|changed| changed.contains(&watched.name));
                    if Some(watched.name.as_str()) == owner || root || in_file {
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

    /// The names of `watched` whose part of `urepo.toml` differs between
    /// `change` and the commit before it. When the file cannot be read at
    /// one of the two, each of them counts as changed.
    async fn file_parts(
        &self,
        change: &Change,
        watched: &[&Project],
    ) -> Result<BTreeSet<String>, DeployError> {
        let after = self.config_at(Some(&change.commit)).await?;
        let before = self.config_at(change.parent.as_ref()).await?;
        let (Some(before), Some(after)) = (before, after) else {
            return Ok(watched.iter().map(|project| project.name.clone()).collect());
        };
        Ok(watched
            .iter()
            .filter(|project| Self::part(&before, project) != Self::part(&after, project))
            .map(|project| project.name.clone())
            .collect())
    }

    /// `urepo.toml` at `commit`, or `None` when there is no commit, no file,
    /// or a file that breaks a rule.
    async fn config_at(&self, commit: Option<&Commit>) -> Result<Option<Config>, DeployError> {
        let Some(commit) = commit else {
            return Ok(None);
        };
        let bytes = self.history.read(commit, FILE).await?;
        Ok(bytes
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .and_then(|text| (self.parse)(&text)))
    }

    /// What `config` says about `project`: its own table, the tasks of its
    /// language, `[check]`, the pins and the sources of the tools that its
    /// tasks read, `[env]`, `passthrough`, `ignore`, and, when it is
    /// deployed, the environments and the deploy extension of the file that
    /// it uses.
    fn part(config: &Config, project: &Project) -> String {
        let own = config.projects.get(&project.name);
        let language = config.languages.get(&project.lang);
        let read: BTreeSet<&str> = project
            .tasks
            .iter()
            .flat_map(|task| task.tools.iter().map(String::as_str))
            .collect();
        let tools: Vec<&Tool> = config
            .tools
            .iter()
            .filter(|tool| read.contains(tool.name.as_str()))
            .collect();
        let sources: Vec<_> = config
            .sources
            .iter()
            .filter(|(name, _)| read.contains(name.as_str()))
            .collect();
        let every_task = (&config.env, &config.passthrough, &config.ignore);
        let deploy = own.and_then(|own| own.deploy.as_ref());
        let environments = deploy.map(|_| &config.environments);
        let commands: BTreeMap<&String, _> = deploy
            .and_then(|deploy| deploy.extension.as_ref())
            .and_then(|name| config.deploys.get_key_value(name))
            .into_iter()
            .collect();
        let check = (&config.check, &config.runner);
        hash::json(&(
            own,
            language,
            check,
            (tools, sources),
            every_task,
            environments,
            commands,
        ))
    }
}

//! A deploy of `all@<environment>`: each project that is behind, in waves.

use futures::future;
use urepo_api::{Commit, Job, Project, Request};

use crate::deploy::deployer::Deployer;
use crate::deploy::error::DeployError;
use crate::deploy::step::{Action, Asks, Deploys, Held, Options, Step, Why};
use crate::links;

/// What happened to each project of a request of `all`, by name.
type Decided = Vec<(String, Result<Step, Why>)>;

impl Deployer<'_> {
    /// Deploys each project that is behind in the environment at `index`,
    /// as [`deploy`](Self::deploy) says for `all`.
    pub(crate) async fn deploy_all(
        &self,
        index: usize,
        options: &Options,
        job: &Job,
    ) -> Result<Deploys, DeployError> {
        let environment = &self.config.environments[index].name;
        if options.commit.is_some() && !matches!(job, Job::Ci { deploys: true, .. }) {
            return Err(DeployError::AllCommit {
                environment: environment.clone(),
            });
        }
        let bound = options.commit.as_ref();
        let options = Options {
            commit: None,
            ..options.clone()
        };
        let mut decided = self.waves(index, &options, job, bound).await;
        let order: Vec<String> = self
            .deployed()
            .iter()
            .map(|project| project.name.clone())
            .collect();
        decided.sort_by_key(|(name, _)| order.iter().position(|ordered| ordered == name));
        let asked = decided.iter().any(|(_, result)| {
            result.as_ref().is_ok_and(|step| {
                matches!(
                    step.action,
                    Action::Requested | Action::Waiting | Action::Approved
                )
            })
        });
        if asked {
            let request = Request {
                project: "all".to_owned(),
                environment: environment.clone(),
                commit: self.history.main().await?,
                approve: options.approve,
                force: None,
                by: None,
            };
            self.extensions.forge.request(self.sys, &request).await?;
        }
        let mut deploys = Deploys::default();
        for (project, result) in decided {
            match result {
                Ok(step) if step.action == Action::Runs => {}
                Err(Why::Failed(DeployError::NothingToTake { .. })) => {}
                Ok(step) => deploys.steps.push(step),
                Err(why) => deploys.held.push(Held {
                    project,
                    environment: environment.clone(),
                    why,
                }),
            }
        }
        Ok(deploys)
    }

    /// Deploys each project that is deployed, in waves: a project goes
    /// after the projects that it needs and those that `after` names, and
    /// waits when one of them did not go. The projects of one wave go at
    /// the same time.
    async fn waves(
        &self,
        index: usize,
        options: &Options,
        job: &Job,
        bound: Option<&Commit>,
    ) -> Decided {
        let by_name = links::by_name(self.projects);
        let mut left: Vec<&Project> = self.deployed();
        let mut decided: Decided = Vec::new();
        while !left.is_empty() {
            let waits_for = |project: &Project| {
                first(&by_name, project)
                    .into_iter()
                    .any(|name| left.iter().any(|other| other.name == name))
            };
            let (mut wave, mut later): (Vec<&Project>, Vec<&Project>) =
                left.iter().partition(|project| !waits_for(project));
            if wave.is_empty() {
                wave = std::mem::take(&mut later);
            }
            let steps = wave.iter().map(|project| {
                let waits = first(&by_name, project)
                    .into_iter()
                    .find(|name| stopped(&decided, name));
                async move {
                    if let Some(waits) = waits {
                        return Err(Why::Waits(waits));
                    }
                    self.step(project, index, options, job, bound, Asks::Later)
                        .await
                        .map_err(|error| match error {
                            DeployError::Unchecked { commit, .. } if index == 0 => {
                                Why::Checking(commit)
                            }
                            error => Why::Failed(error),
                        })
                }
            });
            let results = future::join_all(steps).await;
            decided.extend(wave.iter().map(|project| project.name.clone()).zip(results));
            left = later;
        }
        decided
    }
}

/// Whether the project named `name` did not go: it failed, or a rule or
/// another project held it. A project that is new in the environment
/// before is not behind, and holds nothing.
fn stopped(decided: &Decided, name: &str) -> bool {
    decided.iter().any(|(decided, result)| {
        decided == name
            && match result {
                Ok(step) => step.action == Action::Failed,
                Err(Why::Failed(DeployError::NothingToTake { .. })) => false,
                Err(_) => true,
            }
    })
}

/// The names of the projects whose deploy goes before the deploy of
/// `project` in one wave: the projects that it needs, and those that
/// `after` of its deploy table names.
fn first(by_name: &links::ByName<'_>, project: &Project) -> Vec<String> {
    let mut names: Vec<String> = links::needed(by_name, project)
        .into_iter()
        .map(|needed| needed.name.clone())
        .collect();
    if let Some(deploy) = &project.deploy {
        names.extend(deploy.after.iter().cloned());
    }
    names
}

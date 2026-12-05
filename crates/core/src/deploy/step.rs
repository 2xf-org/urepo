//! One deploy of a project to an environment: requested from a laptop, and
//! run in the deploy job of the forge.

use std::time::Duration;

use serde::Serialize;
use urepo_api::{Build, Commit, Deploy, DeployState, Deployment, Project, Request, RunQuestion};
use urepo_sys::BoxFuture;

use crate::deploy::builds::place;
use crate::deploy::deployer::{Deployer, Live};
use crate::deploy::error::DeployError;
use crate::links;

/// How long a deploy waits between two looks at a deploy before it that
/// runs.
const PAUSE: Duration = Duration::from_secs(10);

/// How long a deploy waits for the deploy before it to end. It is the time
/// limit of a deploy job.
const WAIT: Duration = Duration::from_secs(60 * 60);

/// What a deploy of a project to an environment did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Step {
    /// The name of the project.
    pub project: String,
    /// The environment that it goes to.
    pub environment: String,
    /// The commit that the environment ran before, or `None` when it ran no
    /// build of the project.
    pub from: Option<Commit>,
    /// The commit of the build that it gets.
    pub to: Commit,
    /// The environment whose build it takes, or `None` for the first
    /// environment.
    pub source: Option<String>,
    /// The commits that change the project, or a project that it needs,
    /// between `from` and `to`, when there are two or more.
    pub carried: Vec<Commits>,
    /// What happened.
    pub action: Action,
}

/// A commit that a deploy carries.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Commits {
    /// A commit of `main` between the two.
    pub commit: Commit,
    /// The names of the projects that it changes.
    pub changes: Vec<String>,
}

/// What a deploy did.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// The environment already runs the build.
    Runs,
    /// The rules hold, and `--dry-run` stopped it.
    Allowed,
    /// The forge has the request, and its deploy job will run it.
    Requested,
    /// The environment runs the build now.
    Deployed,
}

/// A project of `all@<environment>` that did not go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Held {
    /// The name of the project.
    pub project: String,
    /// The name of the environment.
    pub environment: String,
    /// Why it did not go.
    pub why: Why,
}

/// Why a project of `all@<environment>` did not go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    /// Its deploy failed, or a rule refused it.
    Failed(DeployError),
    /// A project that it needs did not go, so it waits.
    Waits(String),
}

/// What a deploy did: the deploys that went, and the projects that did not.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Deploys {
    /// What went, in order.
    pub steps: Vec<Step>,
    /// What did not go, in order.
    pub held: Vec<Held>,
}

impl Deployer<'_> {
    /// Deploys `address`, `project@environment` or `all@environment`.
    ///
    /// On a laptop it checks the two rules and asks the forge to deploy the
    /// commit that it shows. In the deploy job of the forge it checks them
    /// again and deploys. With `commit`, it deploys that commit, or refuses.
    /// With `dry_run`, it only checks the rules.
    ///
    /// With `all`, it deploys each project that is behind in the
    /// environment, each after the projects that it needs. When one does not
    /// go, each project that needs it waits, and the others go on.
    ///
    /// # Errors
    ///
    /// When `address` names no project or environment, and, for one
    /// project, when a rule holds the deploy, and when the forge, the deploy
    /// extension, git, or a task fails.
    pub async fn deploy(
        &self,
        address: &str,
        commit: Option<&Commit>,
        dry_run: bool,
    ) -> Result<Deploys, DeployError> {
        let Some((project, environment)) = address.split_once('@') else {
            return Err(DeployError::Address {
                text: address.to_owned(),
            });
        };
        let (index, _) = self.environment(environment)?;
        let here = self.extensions.forge.deploys_here(self.sys);
        if project != "all" {
            let project = self.project(project)?;
            let steps = self.step(project, index, commit, dry_run, here).await?;
            return Ok(Deploys {
                steps,
                held: Vec::new(),
            });
        }
        if commit.is_some() {
            return Err(DeployError::Address {
                text: format!("{address} --commit"),
            });
        }
        let by_name = links::by_name(self.projects);
        let mut deploys = Deploys::default();
        for project in self.deployed() {
            let needed = links::needed(&by_name, project);
            let waits = deploys
                .held
                .iter()
                .find(|held| needed.iter().any(|needed| needed.name == held.project))
                .map(|held| held.project.clone());
            let why = match waits {
                Some(waits) => Why::Waits(waits),
                None => match self.step(project, index, None, dry_run, here).await {
                    Ok(steps) => {
                        deploys
                            .steps
                            .extend(steps.into_iter().filter(|step| step.action != Action::Runs));
                        continue;
                    }
                    Err(error) => Why::Failed(error),
                },
            };
            deploys.held.push(Held {
                project: project.name.clone(),
                environment: environment.to_owned(),
                why,
            });
        }
        Ok(deploys)
    }

    /// Deploys `project` to the environment at `index` when `here`, or else
    /// asks the forge to. A later environment that takes builds by itself
    /// gets a request for the same commit, so its own job deploys it.
    fn step<'a>(
        &'a self,
        project: &'a Project,
        index: usize,
        commit: Option<&'a Commit>,
        dry_run: bool,
        here: bool,
    ) -> BoxFuture<'a, Result<Vec<Step>, DeployError>> {
        Box::pin(async move {
            let environment = &self.config.environments[index];
            let live = self.live(&project.name, &environment.name).await?;
            let (to, source) = match commit {
                Some(commit) => self.named(project, index, commit, &live).await?,
                None => self.target(project, index, &live).await?,
            };
            let mut step = Step {
                project: project.name.clone(),
                environment: environment.name.clone(),
                from: live.commit().cloned(),
                to: to.clone(),
                source: (index > 0).then(|| self.config.environments[index - 1].name.clone()),
                carried: Vec::new(),
                action: Action::Runs,
            };
            if step.from.as_ref() == Some(&to) && !live.failed {
                return Ok(vec![step]);
            }
            let deploy = self.check_supported(project, &environment.name)?;
            if let Some(from) = &step.from {
                let carried = self.changes(project, Some(from), &to).await?;
                if carried.len() > 1 {
                    step.carried = carried
                        .into_iter()
                        .map(|changing| Commits {
                            commit: changing.commit,
                            changes: changing.projects,
                        })
                        .collect();
                }
            }
            self.check_rules(project, index, &to).await?;
            if dry_run {
                step.action = Action::Allowed;
                return Ok(vec![step]);
            }
            if !here {
                let request = Request {
                    project: project.name.clone(),
                    environment: environment.name.clone(),
                    commit: to.clone(),
                };
                self.extensions.forge.request(self.sys, &request).await?;
                step.action = Action::Requested;
                return Ok(vec![step]);
            }
            step.from = self.run_here(project, deploy, index, &to, source).await?;
            step.action = Action::Deployed;
            let mut steps = vec![step];
            let next = self.config.environments.get(index + 1);
            if next.is_some_and(|next| next.auto) {
                steps.extend(
                    self.step(
                        project,
                        index + 1,
                        Some(&to),
                        /* dry_run */ false,
                        /* here */ false,
                    )
                    .await?,
                );
            }
            Ok(steps)
        })
    }

    /// The commit that a request names, whole or by its first digits, with
    /// the deploy of the environment before that ran it. The first
    /// environment builds from the checkout of `main`, so it takes only the
    /// commit that it would take by itself.
    async fn named(
        &self,
        project: &Project,
        index: usize,
        commit: &Commit,
        live: &Live,
    ) -> Result<(Commit, Option<Deployment>), DeployError> {
        if index == 0 {
            let (to, source) = self.target(project, index, live).await?;
            if !to.as_str().starts_with(commit.as_str()) {
                let environment = &self.config.environments[index].name;
                return Err(DeployError::Refused {
                    project: project.name.clone(),
                    environment: environment.clone(),
                    commit: commit.short().to_owned(),
                    rule: format!("{environment} takes {} now", to.short()),
                    fix: format!("urepo deploy {}@{environment}", project.name),
                });
            }
            return Ok((to, source));
        }
        let before = &self.config.environments[index - 1].name;
        let source = self
            .extensions
            .forge
            .record(self.sys, &project.name, before)
            .await?
            .into_iter()
            .find(|deployment| {
                deployment
                    .build
                    .commit
                    .as_str()
                    .starts_with(commit.as_str())
                    && deployment.state == DeployState::Succeeded
            });
        let to = source
            .as_ref()
            .map_or_else(|| commit.clone(), |source| source.build.commit.clone());
        Ok((to, source))
    }

    /// The deploy extension of `project`, or why a deploy of it to
    /// `environment` needs something that this urepo does not have.
    fn check_supported(
        &self,
        project: &Project,
        environment: &str,
    ) -> Result<&dyn Deploy, DeployError> {
        let approve = format!("environment.{environment}.approve");
        let deploy = format!("project.{}.deploy.", project.name);
        let unsupported = self
            .config
            .unsupported
            .iter()
            .chain(&project.unsupported)
            .find(|key| **key == approve || key.starts_with(&deploy));
        if let Some(what) = unsupported {
            return Err(DeployError::Unsupported { what: what.clone() });
        }
        let Some(name) = &project.deploy else {
            return Err(DeployError::NotDeployed {
                project: project.name.clone(),
            });
        };
        self.extensions.deploy(name).ok_or_else(|| {
            let known: Vec<&str> = self
                .extensions
                .deploys
                .iter()
                .map(|deploy| deploy.name())
                .collect();
            DeployError::NoExtension {
                project: project.name.clone(),
                deploy: name.clone(),
                known: known.join(", "),
            }
        })
    }

    /// The commit that the environment at `index` should run, with the
    /// deploy of the environment before whose build it takes.
    ///
    /// The first environment takes the newest commit of `main`, which the
    /// build is made from and whose check marks it, when a commit since the
    /// one that it runs changes the project, or a project that it needs.
    /// Each later one takes what the one before it runs.
    async fn target(
        &self,
        project: &Project,
        index: usize,
        live: &Live,
    ) -> Result<(Commit, Option<Deployment>), DeployError> {
        if index > 0 {
            let before = &self.config.environments[index - 1].name;
            let source = self.live(&project.name, before).await?;
            return match source.deployment {
                Some(deployment) => Ok((deployment.build.commit.clone(), Some(deployment))),
                None => Err(DeployError::NothingToTake {
                    project: project.name.clone(),
                    environment: self.config.environments[index].name.clone(),
                    before: before.clone(),
                }),
            };
        }
        let main = self.history.main().await?;
        let changes = self.changes(project, live.commit(), &main).await?;
        match (changes.is_empty(), live.commit()) {
            (false, _) => Ok((main, None)),
            (true, Some(commit)) => Ok((commit.clone(), None)),
            (true, None) => Err(DeployError::NoChange {
                project: project.name.clone(),
                environment: self.config.environments[index].name.clone(),
            }),
        }
    }

    /// Makes or finds the build, waits for each older deploy of the project
    /// to the environment at `index` to end, and has the deploy extension run
    /// and verify the build, with the forge told of each state. It returns
    /// the commit that the environment ran before.
    async fn run_here(
        &self,
        project: &Project,
        deploy: &dyn Deploy,
        index: usize,
        commit: &Commit,
        source: Option<Deployment>,
    ) -> Result<Option<Commit>, DeployError> {
        let build = match source {
            Some(source) => source.build,
            None => {
                let checkout = self.history.checkout().await?;
                if &checkout != commit {
                    return Err(DeployError::Checkout {
                        project: project.name.clone(),
                        checkout: checkout.short().to_owned(),
                        commit: commit.short().to_owned(),
                    });
                }
                self.make_build(project, deploy, commit).await?
            }
        };
        if &build.commit != commit || build.project != project.name {
            return Err(DeployError::BuildCommit {
                project: project.name.clone(),
                built: build.commit.short().to_owned(),
                commit: commit.short().to_owned(),
                first: self.config.environments[0].name.clone(),
            });
        }
        let files = self.build_folder(&build.digest);
        self.check_files(project, &build)?;
        let environment = self.config.environments[index].name.clone();
        let forge = &self.extensions.forge;
        let id = forge
            .add_record(self.sys, &environment, &build, DeployState::Running)
            .await?;
        if let Err(error) = self.wait_turn(project, &environment, &id).await {
            forge.set_state(self.sys, &id, DeployState::Failed).await?;
            return Err(error);
        }
        let from = self
            .live(&project.name, &environment)
            .await?
            .commit()
            .cloned();
        let question = RunQuestion {
            root: self.root.clone(),
            context: self.root.clone(),
            project: place(project),
            environment: environment.clone(),
            from: from.clone(),
            build,
            files,
        };
        let ran = match deploy.run(self.sys, &question).await {
            Ok(_) => deploy.verify(self.sys, &question).await,
            Err(error) => Err(error),
        };
        match ran {
            Ok(_) => {
                forge
                    .set_state(self.sys, &id, DeployState::Succeeded)
                    .await?;
                Ok(from)
            }
            Err(source) => {
                forge.set_state(self.sys, &id, DeployState::Failed).await?;
                Err(DeployError::Run {
                    project: project.name.clone(),
                    environment,
                    source,
                })
            }
        }
    }

    /// Checks that the kept files of `build` are on this machine, and are
    /// the files of that build. A build that is an image keeps no files.
    fn check_files(&self, project: &Project, build: &Build) -> Result<(), DeployError> {
        if build.image.is_some() && build.keep.is_empty() {
            return Ok(());
        }
        let missing = || DeployError::NoBuild {
            project: project.name.clone(),
            commit: build.commit.short().to_owned(),
        };
        let named = !build.digest.is_empty() && build.digest.chars().all(|c| c.is_ascii_hexdigit());
        if !named || build.keep.is_empty() {
            return Err(missing());
        }
        let files = self.build_folder(&build.digest);
        if self.digest(&files, &build.keep)?.as_deref() != Some(build.digest.as_str()) {
            return Err(missing());
        }
        Ok(())
    }

    /// Waits until no deploy of `project` to `environment` that started
    /// before the one with the id `id` runs, so that one deploy of a project
    /// runs in an environment at a time.
    ///
    /// A deploy is in the record before it waits, and the forge gives each
    /// deploy a larger id than the one before. So of two deploys that start
    /// together, the older one goes first, and the newer one waits.
    async fn wait_turn(
        &self,
        project: &Project,
        environment: &str,
        id: &str,
    ) -> Result<(), DeployError> {
        let start = self.sys.now();
        loop {
            let record = self
                .extensions
                .forge
                .record(self.sys, &project.name, environment)
                .await?;
            let Some(position) = record.iter().position(|deployment| deployment.id == id) else {
                return Err(DeployError::Lost {
                    project: project.name.clone(),
                    environment: environment.to_owned(),
                });
            };
            let before_running = record[position + 1..]
                .iter()
                .any(|deployment| deployment.state == DeployState::Running);
            if !before_running {
                return Ok(());
            }
            if self.sys.now().duration_since(start) >= WAIT {
                return Err(DeployError::Busy {
                    project: project.name.clone(),
                    environment: environment.to_owned(),
                    minutes: WAIT.as_secs() / 60,
                });
            }
            self.sys.sleep(PAUSE).await;
        }
    }
}

//! One deploy of a project to an environment: requested from a laptop, and
//! run in the deploy job of the forge.

use serde::Serialize;
use urepo_api::{Build, Commit, Deploy, DeployState, Deployment, Project, Request, RunQuestion};
use urepo_sys::BoxFuture;

use crate::deploy::builds::place;
use crate::deploy::deployer::{Deployer, Live};
use crate::deploy::error::DeployError;

/// What a deploy of a project to an environment did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Step {
    /// The project.
    pub project: String,
    /// The environment.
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
    /// The commit.
    pub commit: Commit,
    /// The projects that it changes, by name.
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

impl Deployer<'_> {
    /// Deploys `address`, `project@environment` or `all@environment`.
    ///
    /// On a laptop it checks the two rules and asks the forge to deploy the
    /// commit that it shows. In the deploy job of the forge it checks them
    /// again and deploys. With `all`, it deploys each project that is behind
    /// in the environment, each after the projects that it needs. With
    /// `commit`, it deploys that commit, or refuses. With `dry_run`, it only
    /// checks the rules.
    ///
    /// # Errors
    ///
    /// When `address` names no project or environment, when a rule holds the
    /// deploy, and when the forge, the deploy extension, git, or a task
    /// fails.
    pub async fn deploy(
        &self,
        address: &str,
        commit: Option<&Commit>,
        dry_run: bool,
    ) -> Result<Vec<Step>, DeployError> {
        let Some((project, environment)) = address.split_once('@') else {
            return Err(DeployError::Address {
                text: address.to_owned(),
            });
        };
        let (index, _) = self.environment(environment)?;
        let here = self.extensions.forge.deploys_here(self.sys);
        if project != "all" {
            let project = self.project(project)?;
            return self.step(project, index, commit, dry_run, here).await;
        }
        if commit.is_some() {
            return Err(DeployError::Address {
                text: format!("{address} --commit"),
            });
        }
        let mut steps = Vec::new();
        for project in self.deployed() {
            let found = self.step(project, index, None, dry_run, here).await?;
            steps.extend(found.into_iter().filter(|step| step.action != Action::Runs));
        }
        Ok(steps)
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
            if step.from.as_ref() == Some(&to) && !live.running {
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
            if live.running {
                return Err(DeployError::Refused {
                    project: project.name.clone(),
                    environment: environment.name.clone(),
                    commit: to.short().to_owned(),
                    rule: format!(
                        "a deploy of {} to {} runs now",
                        project.name, environment.name
                    ),
                    fix: format!(
                        "wait until it ends, then urepo deploy {}@{}",
                        project.name, environment.name
                    ),
                });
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
            self.run_here(project, deploy, index, &to, step.from.clone(), source)
                .await?;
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
    /// the deploy of the environment before that ran it. The first environment builds from the checkout of
    /// `main`, so it takes only the commit that it would take by itself.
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
            .deployments(self.sys, &project.name, before)
            .await?
            .into_iter()
            .find(|deployment| {
                deployment.commit.as_str().starts_with(commit.as_str())
                    && deployment.state == DeployState::Succeeded
            });
        let to = source
            .as_ref()
            .map_or_else(|| commit.clone(), |source| source.commit.clone());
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
                Some(deployment) => Ok((deployment.commit.clone(), Some(deployment))),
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
            (true, None) => Err(DeployError::Failed(format!(
                "no commit of main changes {}",
                project.name
            ))),
        }
    }

    /// Makes or finds the build, and has the deploy extension run it in the
    /// environment at `index`, with the forge told of each state.
    async fn run_here(
        &self,
        project: &Project,
        deploy: &dyn Deploy,
        index: usize,
        commit: &Commit,
        from: Option<Commit>,
        source: Option<Deployment>,
    ) -> Result<(), DeployError> {
        let build = match source {
            Some(source) => Build {
                project: project.name.clone(),
                commit: source.commit,
                digest: source.build,
                keep: source.keep,
            },
            None => {
                let checkout = self.history.checkout().await?;
                if &checkout != commit {
                    return Err(DeployError::Failed(format!(
                        "the folder holds {}, and the build of {} must be made from {}, the commit that it deploys\n  fix: git checkout {}",
                        checkout.short(),
                        project.name,
                        commit.short(),
                        commit.short()
                    )));
                }
                self.make_build(project, deploy, commit).await?
            }
        };
        if &build.commit != commit {
            return Err(DeployError::Failed(format!(
                "the build of {} is of {}, and the deploy is of {}",
                project.name,
                build.commit.short(),
                commit.short()
            )));
        }
        let files = self.build_folder(&build.digest);
        let digest_is_a_name =
            !build.digest.is_empty() && build.digest.chars().all(|c| c.is_ascii_hexdigit());
        if !digest_is_a_name || self.sys.metadata(&files)?.is_none() {
            return Err(DeployError::NoBuild {
                project: project.name.clone(),
                commit: build.commit.short().to_owned(),
                first: self.config.environments[0].name.clone(),
            });
        }
        if self.digest(&files, &build.keep)? != build.digest {
            return Err(DeployError::Failed(format!(
                "the kept files of the build of {} at {} are not the files of that build\n  fix: urepo deploy {}@{} at a newer commit",
                project.name,
                build.commit.short(),
                project.name,
                self.config.environments[0].name
            )));
        }
        let environment = self.config.environments[index].name.clone();
        let forge = &self.extensions.forge;
        let deployment = Deployment {
            project: project.name.clone(),
            environment: environment.clone(),
            commit: build.commit.clone(),
            build: build.digest.clone(),
            keep: build.keep.clone(),
            state: DeployState::Running,
        };
        let id = forge.add_deployment(self.sys, &deployment).await?;
        let question = RunQuestion {
            root: self.root.clone(),
            project: place(project),
            environment,
            from,
            build,
            files,
        };
        match deploy.run(self.sys, &question).await {
            Ok(_) => {
                forge
                    .set_state(self.sys, &id, DeployState::Succeeded)
                    .await?;
                Ok(())
            }
            Err(error) => {
                forge.set_state(self.sys, &id, DeployState::Failed).await?;
                Err(error.into())
            }
        }
    }
}

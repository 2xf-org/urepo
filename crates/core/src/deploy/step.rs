//! One deploy of a project to an environment: requested from a laptop, and
//! run in the deploy job of the forge.

use std::time::Duration;

use serde::Serialize;
use urepo_api::{
    Commit, Deploy, DeployRecord, DeployState, Job, Project, ProjectPlace, Request, RunQuestion,
};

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
    /// The people who can approve a deploy that waits, or the person who
    /// approved it.
    pub by: Vec<String>,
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
    /// The deploy waits for the approval of one of the people of `by`.
    Waiting,
    /// The deploy ran with the approval of the person of `by`.
    Approved,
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
    /// The check of this commit on `main` left no marks yet, so the first
    /// environment keeps what it runs.
    Checking(String),
}

/// What a deploy did: the deploys that went, and the projects that did not.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Deploys {
    /// What went, in order.
    pub steps: Vec<Step>,
    /// What did not go, in order.
    pub held: Vec<Held>,
}

/// What a person asks of one deploy, beside its address.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// `--commit`: the commit to deploy, whole or by its first digits.
    pub commit: Option<Commit>,
    /// `--approve`: approve a deploy that waits for approval.
    pub approve: bool,
    /// `--force`: the reason to skip the second rule.
    pub force: Option<String>,
    /// `--dry-run`: only check the rules.
    pub dry_run: bool,
}

/// How a deploy in the deploy job ended.
enum Ran {
    /// The environment runs the build now. It ran this commit before.
    Deployed(Option<Commit>),
    /// The environment already ran the build when its turn came.
    Runs,
}

impl Deployer<'_> {
    /// Deploys `address`, `project@environment` or `all@environment`.
    ///
    /// On a laptop it checks the two rules and asks the forge to deploy the
    /// commit that it shows. In the deploy job of the forge it checks them
    /// again and deploys. With a commit, it deploys that commit, or refuses.
    /// With `dry_run`, it only checks the rules. A later environment with
    /// `auto` gets its deploy from its own job in the deploy workflow, so a
    /// deploy never asks for another.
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
    pub async fn deploy(&self, address: &str, options: &Options) -> Result<Deploys, DeployError> {
        for (set, option) in [
            (options.approve, "urepo deploy --approve"),
            (options.force.is_some(), "urepo deploy --force"),
        ] {
            if set {
                return Err(DeployError::NotBuilt {
                    what: option.to_owned(),
                });
            }
        }
        let commit = options.commit.as_ref();
        let dry_run = options.dry_run;
        let Some((project, environment)) = address.split_once('@') else {
            return Err(DeployError::Address {
                text: address.to_owned(),
            });
        };
        let (index, _) = self.environment(environment)?;
        let job = self.extensions.forge.job(self.sys);
        if project != "all" {
            let project = self.project(project)?;
            let step = self.step(project, index, commit, dry_run, &job).await?;
            return Ok(Deploys {
                steps: vec![step],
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
                None => match self.step(project, index, None, dry_run, &job).await {
                    Ok(step) => {
                        if step.action != Action::Runs {
                            deploys.steps.push(step);
                        }
                        continue;
                    }
                    Err(DeployError::Unchecked { commit, .. }) if index == 0 => {
                        Why::Checking(commit)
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

    /// Deploys `project` to the environment at `index` in the deploy job of
    /// `main`, or else asks the forge to. A job of the forge for another
    /// branch is refused, and a request goes only to an environment that
    /// accepts only `main`.
    async fn step(
        &self,
        project: &Project,
        index: usize,
        commit: Option<&Commit>,
        dry_run: bool,
        job: &Job,
    ) -> Result<Step, DeployError> {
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
            by: Vec::new(),
        };
        if step.from.as_ref() == Some(&to) && !live.failed {
            return Ok(step);
        }
        let deploy = self.check_supported(project, index)?;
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
        let here = match job {
            Job::Ci { branch, .. } if branch != "main" && !dry_run => {
                return Err(DeployError::Refused {
                    project: project.name.clone(),
                    environment: environment.name.clone(),
                    commit: format!("{} from the branch {branch}", to.short()),
                    rule: "only main deploys".to_owned(),
                    fix: format!(
                        "merge {branch} into main, and run urepo deploy {}@{}",
                        project.name, environment.name
                    ),
                });
            }
            Job::Ci { deploys, .. } => *deploys,
            Job::Laptop => false,
        };
        self.check_rules(project, index, &to).await?;
        if !here {
            self.extensions
                .forge
                .only_main(self.sys, &environment.name)
                .await?;
        }
        if dry_run {
            step.action = Action::Allowed;
            return Ok(step);
        }
        if !here {
            let request = Request {
                project: project.name.clone(),
                environment: environment.name.clone(),
                commit: to.clone(),
                approve: false,
                force: None,
                by: None,
            };
            self.extensions.forge.request(self.sys, &request).await?;
            step.action = Action::Requested;
            return Ok(step);
        }
        match self.run_here(project, deploy, index, &to, source).await? {
            Ran::Deployed(from) => {
                step.from = from;
                step.action = Action::Deployed;
            }
            Ran::Runs => step.action = Action::Runs,
        }
        Ok(step)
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
    ) -> Result<(Commit, Option<DeployRecord>), DeployError> {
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
        let to = match &source {
            Some(source) => source.build.commit.clone(),
            None => self.whole(commit).await?,
        };
        Ok((to, source))
    }

    /// The commit of `main` that `commit`, whole or by its first digits,
    /// names, or `commit` itself when no commit of `main` starts with it.
    async fn whole(&self, commit: &Commit) -> Result<Commit, DeployError> {
        let main = self.history.main().await?;
        let changes = self.history.changes(None, &main).await?;
        Ok(changes
            .into_iter()
            .map(|change| change.commit)
            .find(|found| found.as_str().starts_with(commit.as_str()))
            .unwrap_or_else(|| commit.clone()))
    }

    /// The deploy extension of `project`, or why a deploy of it to the
    /// environment at `index` needs something that this urepo does not
    /// have.
    fn check_supported(&self, project: &Project, index: usize) -> Result<&dyn Deploy, DeployError> {
        let environment = &self.config.environments[index];
        if !environment.approve.is_empty() {
            return Err(DeployError::NotBuilt {
                what: format!("environment.{}.approve", environment.name),
            });
        }
        let Some(written) = &project.deploy else {
            return Err(DeployError::NotDeployed {
                project: project.name.clone(),
            });
        };
        let commands = &written.commands;
        let own =
            !commands.build.is_empty() || !commands.run.is_empty() || !commands.keep.is_empty();
        let Some(name) = written.extension.as_deref().filter(|_| !own) else {
            return Err(DeployError::NotBuilt {
                what: format!("the commands of [project.{}.deploy]", project.name),
            });
        };
        if !commands.verify.is_empty() {
            return Err(DeployError::NotBuilt {
                what: format!("verify in [project.{}.deploy]", project.name),
            });
        }
        if self.config.deploys.contains_key(name) {
            return Err(DeployError::NotBuilt {
                what: format!("[deploy.{name}]"),
            });
        }
        self.extensions.deploy(name).ok_or_else(|| {
            let known: Vec<&str> = self
                .extensions
                .deploys
                .iter()
                .map(|deploy| deploy.name())
                .collect();
            DeployError::NoExtension {
                project: project.name.clone(),
                deploy: name.to_owned(),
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
    ) -> Result<(Commit, Option<DeployRecord>), DeployError> {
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

    /// Installs the dependencies of the project, makes or finds the build,
    /// waits for each older deploy of the project to the environment at
    /// `index` to end, and has the deploy extension run and verify the
    /// build, with the forge told of each state. When the environment runs
    /// the build once its turn comes, it does nothing more.
    async fn run_here(
        &self,
        project: &Project,
        deploy: &dyn Deploy,
        index: usize,
        commit: &Commit,
        source: Option<DeployRecord>,
    ) -> Result<Ran, DeployError> {
        let checkout = self.history.checkout().await?;
        if !self.history.on_main(&checkout).await? {
            return Err(DeployError::Refused {
                project: project.name.clone(),
                environment: self.config.environments[index].name.clone(),
                commit: format!("{} from the checkout {}", commit.short(), checkout.short()),
                rule: "only main deploys".to_owned(),
                fix: "run the deploy job on a checkout of main".to_owned(),
            });
        }
        self.tasks
            .install(&project.name)
            .await
            .map_err(|error| DeployError::Part(urepo_api::ExtensionError::new(error.message)))?;
        let build = match source {
            Some(source) => source.build,
            None => {
                if &checkout != commit {
                    return Err(DeployError::Checkout {
                        project: project.name.clone(),
                        checkout: checkout.short().to_owned(),
                        commit: commit.short().to_owned(),
                    });
                }
                self.builds.make(project, deploy, commit, None).await?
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
        let files = self.builds.files(&build).await?;
        let context = self.builds.context(project).await?;
        let environment = self.config.environments[index].name.clone();
        let forge = &self.extensions.forge;
        let entry = DeployRecord {
            id: String::new(),
            environment: environment.clone(),
            build: build.clone(),
            state: DeployState::Running,
            by: None,
            force: None,
        };
        let id = forge.add_record(self.sys, &entry).await?;
        if let Err(error) = self.wait_turn(project, &environment, &id).await {
            forge.set_state(self.sys, &id, DeployState::Failed).await?;
            return Err(error);
        }
        let live = self.live(&project.name, &environment).await?;
        let from = live.commit().cloned();
        if live
            .deployment
            .as_ref()
            .is_some_and(|running| running.build == build)
            && !live.failed
        {
            forge
                .set_state(self.sys, &id, DeployState::Succeeded)
                .await?;
            return Ok(Ran::Runs);
        }
        let question = RunQuestion {
            root: self.root.clone(),
            context,
            project: ProjectPlace::of(project),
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
                Ok(Ran::Deployed(from))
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

//! One deploy of a project to an environment: requested from a laptop, and
//! run in the deploy job of the forge, with approvals and `--force`.

use futures::future;
use serde::Serialize;
use urepo_api::{Commit, Deploy, DeployRecord, DeployState, Job, Person, Project, Request};

use crate::deploy::commands::Commands;
use crate::deploy::deployer::{Deployer, Live};
use crate::deploy::error::DeployError;
use crate::links;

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
    /// The environment before it, whose build it takes, or `None` for the
    /// first environment.
    pub before: Option<String>,
    /// Whether the environment before runs the build, ran it, or never ran
    /// it.
    pub source: Source,
    /// The commits that change the project, or a project that it needs,
    /// after `from` and up to `to`.
    pub carried: Vec<Commits>,
    /// What happened.
    pub action: Action,
    /// The people who can approve a deploy that waits, or the person who
    /// approved or forced it.
    pub by: Vec<String>,
    /// The reason of `--force`, or `None`.
    pub force: Option<String>,
    /// Whether `--commit` named the commit.
    pub named: bool,
    /// Whether the build was gone, so urepo made it again from its commit.
    pub remade: bool,
    /// What the deploy extension says that `run` would change, for
    /// `--dry-run`, or `None` when it does not say.
    pub preview: Option<String>,
    /// The end of what a `run` or a `verify` that failed printed, or `None`.
    pub failure: Option<String>,
}

/// How the environment before stands to the build of a deploy.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// It runs the build now, or there is no environment before.
    Runs,
    /// It ran the build at some time, and runs another now.
    Ran,
    /// It never ran the build, and `--force` sends it.
    Never,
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
    /// The person of `by` approved the deploy, and the forge has it.
    Approved,
    /// `run` or `verify` failed, so urepo does not claim to know what the
    /// environment runs.
    Failed,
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
    /// A rule refused its deploy, or a part of it failed before `run`.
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
    /// What went, in order, with each deploy whose `run` failed.
    pub steps: Vec<Step>,
    /// What did not go, in order.
    pub held: Vec<Held>,
}

impl Deploys {
    /// Whether a deploy failed, or a rule or a part of urepo held one. A
    /// project that waits for another is held by that one.
    #[must_use]
    pub fn failed(&self) -> bool {
        self.steps.iter().any(|step| step.action == Action::Failed)
            || self
                .held
                .iter()
                .any(|held| matches!(held.why, Why::Failed(_)))
    }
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

/// The deploy extension of a project: one that ships, the commands of the
/// file, and the `verify` of the file that follows either.
pub(crate) struct Using<'using> {
    /// What makes and runs the build.
    pub(crate) deploy: By<'using>,
    /// The `verify` of `[project.<name>.deploy]` beside a deploy extension.
    pub(crate) verify: &'using [String],
    /// The variables of the shell that the `verify` of the file gets.
    pub(crate) secrets: &'using [String],
    /// Whether each environment gets a build of its own.
    pub(crate) per_environment: bool,
}

/// What makes and runs the builds of a project.
pub(crate) enum By<'by> {
    /// A deploy extension that ships, or a program.
    Extension(&'by dyn Deploy),
    /// The commands of the file.
    Commands(Commands<'by>),
}

impl Using<'_> {
    /// The deploy extension.
    pub(crate) fn deploy(&self) -> &dyn Deploy {
        match &self.deploy {
            By::Extension(extension) => *extension,
            By::Commands(commands) => commands,
        }
    }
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
    /// environment, each after the projects that it needs, and the projects
    /// that do not need each other at the same time. A project that the
    /// environment before runs no build of is not behind. When one does not
    /// go, each project that needs it waits, and the others go on. A laptop
    /// asks the forge for one deploy of `all`, so its job keeps that order.
    /// In that job, the commit of the request is the newest of `main` when
    /// it was asked, and each project takes what the environment before
    /// runs, or is refused when that is a newer commit, which nobody was
    /// shown.
    ///
    /// # Errors
    ///
    /// When `address` names no project or environment, and, for one
    /// project, when a rule holds the deploy, and when the forge, the deploy
    /// extension, git, or a task fails before `run`.
    pub async fn deploy(&self, address: &str, options: &Options) -> Result<Deploys, DeployError> {
        let Some((project, environment)) = address.split_once('@') else {
            return Err(DeployError::Address {
                text: address.to_owned(),
            });
        };
        let (index, _) = self.environment(environment)?;
        if options
            .force
            .as_deref()
            .is_some_and(|reason| reason.trim().is_empty())
        {
            return Err(DeployError::NoReason {
                address: address.to_owned(),
            });
        }
        let job = self.extensions.forge.job(self.sys);
        if project != "all" {
            let project = self.project(project)?;
            let step = self.step(project, index, options, &job, None, true).await?;
            return Ok(Deploys {
                steps: vec![step],
                held: Vec::new(),
            });
        }
        if options.commit.is_some() && !matches!(job, Job::Ci { deploys: true, .. }) {
            return Err(DeployError::Address {
                text: format!("{address} --commit"),
            });
        }
        let bound = options.commit.as_ref();
        let options = &Options {
            commit: None,
            ..options.clone()
        };
        let by_name = links::by_name(self.projects);
        let mut left: Vec<&Project> = self.deployed();
        let mut decided: Vec<(String, Result<Step, Why>)> = Vec::new();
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
            let stopped = |name: &str| {
                decided.iter().any(|(decided, result)| {
                    decided == name
                        && match result {
                            Ok(step) => step.action == Action::Failed,
                            Err(Why::Failed(DeployError::NothingToTake { .. })) => false,
                            Err(_) => true,
                        }
                })
            };
            let job = &job;
            let steps = wave.iter().map(|project| {
                let waits = first(&by_name, project)
                    .into_iter()
                    .find(|name| stopped(name));
                async move {
                    if let Some(waits) = waits {
                        return Err(Why::Waits(waits));
                    }
                    self.step(project, index, options, job, bound, false)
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
        let order: Vec<String> = self
            .deployed()
            .iter()
            .map(|project| project.name.clone())
            .collect();
        decided.sort_by_key(|(name, _)| order.iter().position(|ordered| ordered == name));
        let mut deploys = Deploys::default();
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
                environment: environment.to_owned(),
                commit: self.history.main().await?,
                approve: options.approve,
                force: None,
                by: None,
            };
            self.extensions.forge.request(self.sys, &request).await?;
        }
        for (project, result) in decided {
            match result {
                Ok(step) if step.action == Action::Runs => {}
                Err(Why::Failed(DeployError::NothingToTake { .. })) => {}
                Ok(step) => deploys.steps.push(step),
                Err(why) => deploys.held.push(Held {
                    project,
                    environment: environment.to_owned(),
                    why,
                }),
            }
        }
        Ok(deploys)
    }

    /// Deploys `project` to the environment at `index` in the deploy job of
    /// `main`, or else asks the forge to, when `ask` says so. A job of the
    /// forge for another branch is refused, and a request goes only to an
    /// environment that accepts only `main`. In the job of a request of
    /// `all`, a later environment takes no commit after `bound`.
    async fn step(
        &self,
        project: &Project,
        index: usize,
        options: &Options,
        job: &Job,
        bound: Option<&Commit>,
        ask: bool,
    ) -> Result<Step, DeployError> {
        let using = self.using(project)?;
        let environment = &self.config.environments[index];
        let live = self.live(&project.name, &environment.name).await?;
        if let Job::Ci { branch, .. } = job
            && branch != "main"
            && !options.dry_run
        {
            let shown = match &options.commit {
                Some(commit) => commit.short().to_owned(),
                None => self
                    .target(project, index, &live)
                    .await?
                    .0
                    .short()
                    .to_owned(),
            };
            return Err(DeployError::Refused {
                project: project.name.clone(),
                environment: environment.name.clone(),
                commit: format!("{shown} from the branch {branch}"),
                rule: "only main deploys".to_owned(),
                fix: format!(
                    "merge {branch} into main, and run urepo deploy {}@{}",
                    project.name, environment.name
                ),
            });
        }
        let (to, source) = match &options.commit {
            Some(commit) => {
                let commit = self.whole(commit).await?;
                self.named(project, index, &commit, options.force.as_deref(), &live)
                    .await?
            }
            None => self.target(project, index, &live).await?,
        };
        if let Some(bound) = bound.filter(|_| index > 0)
            && !self.history.changes(Some(bound), &to).await?.is_empty()
        {
            let before = &self.config.environments[index - 1].name;
            return Err(DeployError::Refused {
                project: project.name.clone(),
                environment: environment.name.clone(),
                commit: to.short().to_owned(),
                rule: format!(
                    "the request showed what {before} ran at {}, and {before} runs a newer commit now",
                    bound.short()
                ),
                fix: format!("urepo deploy all@{}", environment.name),
            });
        }
        let mut step = Step {
            project: project.name.clone(),
            environment: environment.name.clone(),
            from: live.commit().cloned(),
            to: to.clone(),
            before: (index > 0).then(|| self.config.environments[index - 1].name.clone()),
            source: self.source(project, index, &to, source.as_ref()).await?,
            carried: Vec::new(),
            action: Action::Runs,
            by: Vec::new(),
            force: options.force.clone(),
            named: options.commit.is_some(),
            remade: false,
            preview: None,
            failure: None,
        };
        if step.from.as_ref() == Some(&to) && !live.failed {
            if index > 0 && options.commit.is_none() {
                let before = &self.config.environments[index - 1].name;
                if self.live(&project.name, before).await?.failed {
                    return Err(DeployError::BeforeFailed {
                        project: project.name.clone(),
                        environment: environment.name.clone(),
                        commit: to.short().to_owned(),
                        before: before.clone(),
                    });
                }
            }
            return Ok(step);
        }
        if let Some(from) = &step.from {
            step.carried = self
                .changes(project, Some(from), &to)
                .await?
                .into_iter()
                .map(|changing| Commits {
                    commit: changing.commit,
                    changes: changing.projects,
                })
                .collect();
        }
        let here = matches!(job, Job::Ci { deploys: true, .. });
        let person = self.person(project, index, options).await?;
        self.check_rules(project, index, &to, options.force.is_some())
            .await?;
        if !here {
            self.extensions
                .forge
                .only_main(self.sys, &environment.name)
                .await?;
        }
        if options.dry_run {
            step.action = Action::Allowed;
            step.preview = self
                .preview(project, &using, &step, source.as_ref())
                .await?;
            return Ok(step);
        }
        let login = person
            .as_ref()
            .map(|person| person.again.clone().unwrap_or_else(|| person.login.clone()));
        let waits = !environment.approve.is_empty()
            && !person
                .as_ref()
                .is_some_and(|person| person.is_one_of(&environment.approve));
        step.by = if waits {
            environment.approve.clone()
        } else if options.approve || options.force.is_some() {
            login.clone().into_iter().collect()
        } else {
            Vec::new()
        };
        if !here {
            let request = Request {
                project: project.name.clone(),
                environment: environment.name.clone(),
                commit: to.clone(),
                approve: options.approve,
                force: options.force.clone(),
                by: login,
            };
            if ask {
                self.extensions.forge.request(self.sys, &request).await?;
            }
            step.action = if waits {
                Action::Waiting
            } else if options.approve {
                Action::Approved
            } else {
                Action::Requested
            };
            return Ok(step);
        }
        let mark = Mark {
            by: login,
            force: options.force.clone(),
            waits,
        };
        self.run_here(project, &using, index, source, &mark, &mut step)
            .await?;
        Ok(step)
    }

    /// The person who asks, when the environment at `index` names people
    /// who approve, or the deploy is approved or forced. `--approve` from a
    /// person that `approve` does not name is refused.
    async fn person(
        &self,
        project: &Project,
        index: usize,
        options: &Options,
    ) -> Result<Option<Person>, DeployError> {
        let environment = &self.config.environments[index];
        if options.approve && environment.approve.is_empty() {
            return Err(DeployError::NoApproval {
                project: project.name.clone(),
                environment: environment.name.clone(),
            });
        }
        if environment.approve.is_empty() && options.force.is_none() {
            return Ok(None);
        }
        let person = self.extensions.forge.person(self.sys).await?;
        if options.approve && !person.is_one_of(&environment.approve) {
            let shown = match &person.again {
                Some(again) if environment.approve.contains(&person.login) => again.clone(),
                _ => person.login.clone(),
            };
            return Err(DeployError::Approver {
                person: shown,
                project: project.name.clone(),
                environment: environment.name.clone(),
                people: environment.approve.join(" or "),
            });
        }
        Ok(Some(person))
    }

    /// How the environment before the one at `index` stands to `to`.
    async fn source(
        &self,
        project: &Project,
        index: usize,
        to: &Commit,
        source: Option<&DeployRecord>,
    ) -> Result<Source, DeployError> {
        if index == 0 {
            return Ok(Source::Runs);
        }
        if source.is_none_or(|source| source.state != DeployState::Succeeded) {
            return Ok(Source::Never);
        }
        let before = &self.config.environments[index - 1].name;
        let live = self.live(&project.name, before).await?;
        Ok(if live.commit() == Some(to) {
            Source::Runs
        } else {
            Source::Ran
        })
    }

    /// The whole commit that `digits` names.
    async fn whole(&self, digits: &Commit) -> Result<Commit, DeployError> {
        let mut found = self.history.commits(digits.as_str()).await?;
        match found.len() {
            0 => Err(DeployError::NoCommit {
                commit: digits.as_str().to_owned(),
            }),
            1 => Ok(found.remove(0)),
            _ => {
                found.sort();
                Err(DeployError::Ambiguous {
                    commit: digits.as_str().to_owned(),
                    first: found[0].as_str().to_owned(),
                    found: found
                        .iter()
                        .map(Commit::as_str)
                        .collect::<Vec<&str>>()
                        .join(", "),
                })
            }
        }
    }

    /// The whole commit that a request names, with the deploy of the
    /// environment before whose build it takes: the one that ran it, or,
    /// with `force`, any deploy of that commit there or here. A commit that
    /// is not on `main` is refused. Without `force`, the second rule refuses
    /// a commit that the environment before never ran. The first
    /// environment builds from `main`, so it takes only the commit that it
    /// would take by itself.
    async fn named(
        &self,
        project: &Project,
        index: usize,
        commit: &Commit,
        force: Option<&str>,
        live: &Live,
    ) -> Result<(Commit, Option<DeployRecord>), DeployError> {
        let environment = &self.config.environments[index].name;
        if !self.history.on_main(commit).await? {
            return Err(self.not_on_main(project, index, commit));
        }
        if index == 0 {
            let (to, source) = self.target(project, index, live).await?;
            if &to != commit {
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
        let record = self
            .extensions
            .forge
            .record(self.sys, &project.name, before)
            .await?;
        let of_commit = |deployment: &&DeployRecord| {
            &deployment.build.commit == commit && !deployment.build.digest.is_empty()
        };
        if let Some(source) = record
            .iter()
            .filter(of_commit)
            .find(|deployment| deployment.state == DeployState::Succeeded)
        {
            return Ok((commit.clone(), Some(source.clone())));
        }
        if force.is_none() {
            self.second_rule(project, index, commit).await?;
        }
        let own = self
            .extensions
            .forge
            .record(self.sys, &project.name, environment)
            .await?;
        let found = record.iter().chain(&own).find(of_commit).cloned();
        Ok((commit.clone(), found))
    }

    /// The deploy extension of `project`: the commands of its own table, or
    /// of `[deploy.<name>]`, or a deploy extension that ships, with the
    /// `verify` of its table.
    pub(crate) fn using<'a>(&'a self, project: &'a Project) -> Result<Using<'a>, DeployError> {
        let Some(written) = &project.deploy else {
            return Err(DeployError::NotDeployed {
                project: project.name.clone(),
            });
        };
        let own = &written.commands;
        if !own.build.is_empty() || !own.run.is_empty() || !own.keep.is_empty() {
            return Ok(Using {
                deploy: By::Commands(Commands::new(&project.name, own, own.secrets.clone())),
                verify: &[],
                secrets: &[],
                per_environment: Commands::per_environment(own),
            });
        }
        let Some(name) = written.extension.as_deref() else {
            return Err(DeployError::NotDeployed {
                project: project.name.clone(),
            });
        };
        if let Some(commands) = self.config.deploys.get(name) {
            let mut secrets = commands.secrets.clone();
            secrets.extend(own.secrets.iter().cloned());
            return Ok(Using {
                deploy: By::Commands(Commands::new(name, commands, secrets)),
                verify: &own.verify,
                secrets: &own.secrets,
                per_environment: Commands::per_environment(commands),
            });
        }
        let extension = self.extensions.deploy(name).ok_or_else(|| {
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
        })?;
        Ok(Using {
            deploy: By::Extension(extension),
            verify: &own.verify,
            secrets: &own.secrets,
            per_environment: false,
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
                Some(deployment) => {
                    let commit = deployment.build.commit.clone();
                    if !self.history.on_main(&commit).await? {
                        return Err(DeployError::Behind {
                            project: project.name.clone(),
                            environment: before.clone(),
                            commit: commit.short().to_owned(),
                        });
                    }
                    Ok((commit, Some(deployment)))
                }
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

/// Who asked for a deploy, and the reason of `--force`, as the record
/// keeps them, and whether it waits for an approval.
pub(crate) struct Mark {
    /// Whether the deploy waits for an approval, so it is recorded and does
    /// not run.
    pub(crate) waits: bool,
    /// The login of the person who asked, or `None` when a check of `main`
    /// started it.
    pub(crate) by: Option<String>,
    /// The reason of `--force`, or `None`.
    pub(crate) force: Option<String>,
}

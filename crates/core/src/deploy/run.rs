//! A deploy in the deploy job: the build, `run`, `verify`, and the state
//! that the forge records. The queue of the forge gives each deploy to an
//! environment its turn. A `run` is never stopped halfway, because it can
//! hold a database migration.

use urepo_api::{
    Build, Commit, DeployRecord, DeployState, Entered, ExtensionError, Project, ProjectPlace,
    RunQuestion,
};

use crate::deploy::commands;
use crate::deploy::deployer::Deployer;
use crate::deploy::error::DeployError;
use crate::deploy::step::{Action, Mark, Source, Step, Using};

/// A build, and its folder.
struct Ready {
    build: Build,
    entered: Entered,
    /// Whether the build was gone, and urepo made it again.
    remade: bool,
}

impl Deployer<'_> {
    /// Deploys `step` in the deploy job: takes or makes the build, records
    /// the deploy, and has the deploy extension run and verify the build in
    /// the folder of the build. When the environment at `index` already
    /// runs the build, it does nothing more. A deploy that waits for an
    /// approval is recorded, and does not run.
    ///
    /// It sets the action of `step`: deployed, already running, waiting, or
    /// failed with the end of what `run` or `verify` printed.
    pub(crate) async fn run_here(
        &self,
        project: &Project,
        using: &Using<'_>,
        index: usize,
        source: Option<DeployRecord>,
        mark: &Mark,
        step: &mut Step,
    ) -> Result<(), DeployError> {
        let environment = self.config.environments[index].name.clone();
        let checkout = self.history.checkout().await?;
        if !self.history.on_main(&checkout).await? {
            return Err(DeployError::Refused {
                project: project.name.clone(),
                environment,
                commit: format!("{} from the checkout {}", step.to.short(), checkout.short()),
                rule: "only main deploys".to_owned(),
                fix: "run the deploy job on a checkout of main".to_owned(),
            });
        }
        let ready = match self
            .ready(project, using, index, step, source, &checkout)
            .await
        {
            Ok(ready) => ready,
            Err(error @ DeployError::Part(_)) => {
                self.record_failed(project, index, step, mark).await?;
                return Err(error);
            }
            Err(error) => return Err(error),
        };
        step.remade = ready.remade;
        let deployed = self.deploy_ready(project, using, &ready, mark, step).await;
        self.builds.leave(&ready.entered)?;
        deployed
    }

    /// Records a deploy of `step` whose build failed as failed, so the
    /// environment shows `failed`. A deploy that waits
    /// for an approval records nothing.
    async fn record_failed(
        &self,
        project: &Project,
        index: usize,
        step: &Step,
        mark: &Mark,
    ) -> Result<(), DeployError> {
        if mark.waits {
            return Ok(());
        }
        let entry = DeployRecord {
            id: String::new(),
            environment: self.config.environments[index].name.clone(),
            build: Build {
                project: project.name.clone(),
                commit: step.to.clone(),
                digest: String::new(),
                keep: Vec::new(),
                image: None,
            },
            state: DeployState::Failed,
            by: mark.by.clone(),
            force: mark.force.clone(),
        };
        let forge = &self.extensions.forge;
        let id = forge.add_record(self.sys, &entry).await?;
        forge.set_state(self.sys, &id, DeployState::Failed).await?;
        Ok(())
    }

    /// Records the deploy of `ready`, and runs and verifies it in its
    /// folder.
    async fn deploy_ready(
        &self,
        project: &Project,
        using: &Using<'_>,
        ready: &Ready,
        mark: &Mark,
        step: &mut Step,
    ) -> Result<(), DeployError> {
        let environment = step.environment.clone();
        let forge = &self.extensions.forge;
        let entry = DeployRecord {
            id: String::new(),
            environment: environment.clone(),
            build: ready.build.clone(),
            state: if mark.waits {
                DeployState::Waiting
            } else {
                DeployState::Running
            },
            by: mark.by.clone(),
            force: mark.force.clone(),
        };
        let id = forge.add_record(self.sys, &entry).await?;
        if mark.waits {
            step.action = Action::Waiting;
            return Ok(());
        }
        let live = self.live(&project.name, &environment).await?;
        step.from = live.commit().cloned();
        if live
            .deployment
            .as_ref()
            .is_some_and(|running| running.build == ready.build)
            && !live.failed
        {
            forge
                .set_state(self.sys, &id, DeployState::Succeeded)
                .await?;
            step.action = Action::Runs;
            return Ok(());
        }
        let question = question(project, &environment, step.from.clone(), ready);
        let deploy = using.deploy();
        let mut ran = deploy.run(self.sys, &question).await;
        if ran.is_ok() {
            ran = deploy.verify(self.sys, &question).await;
        }
        if ran.is_ok() {
            ran = commands::verify(self.sys, &question, using.verify, using.secrets).await;
        }
        match ran {
            Ok(_) => {
                forge
                    .set_state(self.sys, &id, DeployState::Succeeded)
                    .await?;
                step.action = Action::Deployed;
            }
            Err(error) => {
                forge.set_state(self.sys, &id, DeployState::Failed).await?;
                step.action = Action::Failed;
                step.failure = Some(failure(&error));
            }
        }
        Ok(())
    }

    /// What the deploy extension says that `run` of `step` would change,
    /// for `--dry-run`, in the folder of the build. It says nothing for a
    /// build that is not made yet, or when the extension has no preview.
    /// A build that is gone is refused, as the deploy would refuse it.
    pub(crate) async fn preview(
        &self,
        project: &Project,
        using: &Using<'_>,
        step: &Step,
        source: Option<&DeployRecord>,
    ) -> Result<Option<String>, DeployError> {
        let Some(source) = source.filter(|_| !using.per_environment) else {
            return Ok(None);
        };
        let Some(entered) = self.builds.enter(&project.name, &source.build).await? else {
            if remakes(step) {
                return Ok(None);
            }
            return Err(self.gone(project, step));
        };
        let ready = Ready {
            build: source.build.clone(),
            entered,
            remade: false,
        };
        let question = question(project, &step.environment, step.from.clone(), &ready);
        let previewed = using.deploy().preview(self.sys, &question).await;
        self.builds.leave(&ready.entered)?;
        match previewed {
            Ok(text) => Ok(Some(text.trim_end().to_owned()).filter(|text| !text.is_empty())),
            Err(ExtensionError::NotBuilt { .. }) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    /// The build that the environment at `index` runs for `step`, in its
    /// folder.
    ///
    /// A later environment takes exactly the build that the environment
    /// before runs, or ran: an image by its digest, kept files by their
    /// content. When that build is gone, it is refused, except for a deploy
    /// of a commit that the environment before ran at some time, such as a
    /// rollback: then it is made again from the files of its commit, as a
    /// new build. The first environment makes its build from the checkout,
    /// or from the files of the commit when the checkout is another. A
    /// project whose build names `{environment}` gets a build of its own in
    /// each environment, made the same way.
    async fn ready(
        &self,
        project: &Project,
        using: &Using<'_>,
        index: usize,
        step: &Step,
        source: Option<DeployRecord>,
        checkout: &Commit,
    ) -> Result<Ready, DeployError> {
        let to = &step.to;
        let mut remade = false;
        if let Some(source) = source.filter(|_| !using.per_environment) {
            let build = source.build;
            if &build.commit != to || build.project != project.name {
                return Err(DeployError::BuildCommit {
                    project: project.name.clone(),
                    built: build.commit.short().to_owned(),
                    commit: to.short().to_owned(),
                    first: self.config.environments[0].name.clone(),
                });
            }
            if let Some(entered) = self.builds.enter(&project.name, &build).await? {
                return Ok(Ready {
                    build,
                    entered,
                    remade,
                });
            }
            if !remakes(step) {
                return Err(self.gone(project, step));
            }
            remade = true;
        } else if index > 0 && !using.per_environment && !remakes(step) {
            return Err(DeployError::NothingToTake {
                project: project.name.clone(),
                environment: step.environment.clone(),
                before: self.config.environments[index - 1].name.clone(),
            });
        }
        let environment = using
            .per_environment
            .then(|| self.config.environments[index].name.as_str());
        let build = if checkout == to {
            self.tasks
                .install(&project.name)
                .await
                .map_err(|error| DeployError::Part(ExtensionError::new(error.message)))?;
            self.builds
                .make(project, using.deploy(), to, environment)
                .await?
        } else {
            self.builds
                .remake(&project.name, using.deploy(), to, environment)
                .await?
        };
        let entered = self
            .builds
            .enter(&project.name, &build)
            .await?
            .ok_or_else(|| {
                ExtensionError::new(format!(
                    "urepo cannot find the build of {} that it made at {}\n  fix: give urepo the right to write ~/.urepo/cache",
                    project.name,
                    to.short()
                ))
            })?;
        Ok(Ready {
            build,
            entered,
            remade,
        })
    }

    /// The refusal of a deploy of `step` whose build is gone.
    fn gone(&self, project: &Project, step: &Step) -> DeployError {
        let fix = if self.config.cache.is_none() {
            "add a bucket to [cache] in urepo.toml, so each machine finds the builds of the others"
        } else {
            "check bucket and endpoint in [cache] of urepo.toml"
        };
        DeployError::Gone {
            project: project.name.clone(),
            environment: step.environment.clone(),
            commit: step.to.short().to_owned(),
            before: step.before.clone().unwrap_or_default(),
            fix: fix.to_owned(),
        }
    }
}

/// Whether the build of `step` is made again when it is gone: for a commit
/// that the environment before ran at some time and runs no more, or never
/// ran, which `--commit` names.
fn remakes(step: &Step) -> bool {
    step.named && step.source != Source::Runs
}

/// The question `run` of `ready` in `environment`, in the folder of the
/// build.
fn question(
    project: &Project,
    environment: &str,
    from: Option<Commit>,
    ready: &Ready,
) -> RunQuestion {
    RunQuestion {
        root: ready.entered.root.clone(),
        context: ready.entered.root.clone(),
        project: ProjectPlace::of(project),
        environment: environment.to_owned(),
        from,
        build: ready.build.clone(),
        files: ready.entered.root.clone(),
    }
}

/// What a `run` or a `verify` that failed printed, from the error of the
/// deploy extension: its lines without its first line when that line is a
/// heading that ends with `:`, and without its fix, each line indented by
/// two spaces. The core gives its own fix.
pub(crate) fn failure(error: &ExtensionError) -> String {
    let text = error.to_string();
    let mut lines: Vec<&str> = text
        .lines()
        .filter(|line| !line.trim_start().starts_with("fix:"))
        .filter(|line| !line.trim().is_empty())
        .collect();
    if lines.len() > 1 && lines[0].ends_with(':') {
        lines.remove(0);
    }
    lines
        .iter()
        .map(|line| format!("  {}", line.trim_start()))
        .collect::<Vec<String>>()
        .join("\n")
}

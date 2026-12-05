//! A deploy in the deploy job: the build, the turn of the deploy, `run`,
//! `verify`, and the state that the forge records. A `run` is never
//! stopped halfway, because it can hold a database migration.

use std::path::PathBuf;
use std::time::Duration;

use urepo_api::{
    Build, Commit, DeployRecord, DeployState, ExtensionError, Project, ProjectPlace, RunQuestion,
};

use crate::deploy::commands;
use crate::deploy::deployer::Deployer;
use crate::deploy::error::DeployError;
use crate::deploy::step::{Action, Mark, Step, Using};

/// How long a deploy waits between two looks at a deploy before it that
/// runs.
const PAUSE: Duration = Duration::from_secs(10);

/// How long a deploy waits for the deploy before it to end. It is shorter
/// than the time limit of a deploy job, 60 minutes, so a deploy that waits
/// too long fails and says so before its job is stopped.
const WAIT: Duration = Duration::from_secs(45 * 60);

/// A build, and the folder of its kept files.
struct Ready {
    build: Build,
    files: PathBuf,
    /// Whether the build was gone, and urepo made it again.
    remade: bool,
}

impl Deployer<'_> {
    /// Deploys `step` in the deploy job: installs the dependencies of the
    /// project, takes or makes the build, records the deploy, waits for each
    /// older deploy of the project to the environment at `index` to end, and
    /// has the deploy extension run and verify the build. When the
    /// environment runs the build once its turn comes, it does nothing more.
    /// A deploy that waits for an approval is recorded, and does not run.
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
        self.tasks
            .install(&project.name)
            .await
            .map_err(|error| DeployError::Part(ExtensionError::new(error.message)))?;
        let ready = self
            .ready(project, using, index, &step.to, source, &checkout)
            .await?;
        step.remade = ready.remade;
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
        if let Err(error) = self.wait_turn(project, &environment, &id).await {
            forge.set_state(self.sys, &id, DeployState::Failed).await?;
            return Err(error);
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
        let question = RunQuestion {
            root: self.root.clone(),
            context: ready.files.clone(),
            project: ProjectPlace::of(project),
            environment,
            from: step.from.clone(),
            build: ready.build,
            files: ready.files,
        };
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
    /// for `--dry-run`. It says nothing when the build is not on a machine
    /// that urepo can reach, or when the extension has no preview.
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
        let Some(files) = self.builds.files(&source.build).await? else {
            return Ok(None);
        };
        let question = RunQuestion {
            root: self.root.clone(),
            context: files.clone(),
            project: ProjectPlace::of(project),
            environment: step.environment.clone(),
            from: step.from.clone(),
            build: source.build.clone(),
            files,
        };
        match using.deploy().preview(self.sys, &question).await {
            Ok(text) => Ok(Some(text.trim_end().to_owned()).filter(|text| !text.is_empty())),
            Err(ExtensionError::NotBuilt { .. }) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    /// The build that the environment at `index` runs for `to`: the build of
    /// the environment before, or a new build from the checkout, which must
    /// be `to`. A build whose kept files are on no machine that urepo can
    /// reach is gone, and is made again.
    async fn ready(
        &self,
        project: &Project,
        using: &Using<'_>,
        index: usize,
        to: &Commit,
        source: Option<DeployRecord>,
        checkout: &Commit,
    ) -> Result<Ready, DeployError> {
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
            if let Some(files) = self.builds.files(&build).await? {
                return Ok(Ready {
                    build,
                    files,
                    remade,
                });
            }
            remade = true;
        }
        if checkout != to {
            return Err(DeployError::Checkout {
                project: project.name.clone(),
                checkout: checkout.short().to_owned(),
                commit: to.short().to_owned(),
            });
        }
        let environment = using
            .per_environment
            .then(|| self.config.environments[index].name.as_str());
        let build = self
            .builds
            .make(project, using.deploy(), to, environment)
            .await?;
        let files = self.builds.files(&build).await?.ok_or_else(|| {
            ExtensionError::new(format!(
                "urepo cannot find the build of {} that it made at {}\n  fix: give urepo the right to write ~/.urepo/cache",
                project.name,
                to.short()
            ))
        })?;
        Ok(Ready {
            build,
            files,
            remade,
        })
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

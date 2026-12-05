//! `urepo deploy`: what each environment runs, and a deploy of a project to
//! an environment.

use std::path::{Path, PathBuf};

use serde::Serialize;
use urepo_api::{Bucket, Build, Builds, Commit, Deploy, Entered, ExtensionError, History};
use urepo_core::deploy::build::Local;
use urepo_core::deploy::{Action, Cell, Deployer, Deploys, Options, Row, Source, Step, Why};
use urepo_core::task::cache;
use urepo_core::{config, git};
use urepo_sys::{BoxFuture, Sys};

use crate::arguments::Arguments;
use crate::command::{Command, Opt};
use crate::failure::{FAILED, Failure};
use crate::render::report::{Outcome, Report};
use crate::render::table::Table;
use crate::repository::Repository;
use urepo_core::deploy::DeployError;

/// `urepo deploy`.
pub(crate) const COMMAND: Command = Command {
    name: "deploy",
    summary: "Deploy a project to an environment",
    help: HELP,
    options: &[
        Opt::value("--commit"),
        Opt::flag("--approve"),
        Opt::value("--force"),
        Opt::flag("--dry-run"),
        Opt::flag("--json"),
    ],
    run: start,
};

/// `urepo deploy --help`.
const HELP: &str = concat!(
    "Deploy a project to an environment.\n",
    "\n",
    "Usage: urepo deploy [what] [options]\n",
    "\n",
    "Arguments:\n",
    "  what   A project and an environment, such as a@qa\n",
    "         all and an environment, such as all@qa, for each project that is behind\n",
    "         Nothing, to show what each environment runs\n",
    "\n",
    "Options:\n",
    "  --commit <commit>   Deploy this commit, such as 8d2c7f0 to roll back\n",
    "  --approve           Approve a deploy that waits for approval\n",
    "  --force <reason>    Deploy a commit that the environment before never ran, and record why\n",
    "  --dry-run           Show what a deploy would do, and which rule holds it\n",
    "  --json              Print the result as JSON\n",
    "  -h, --help          Show help\n",
);

fn start<'a>(sys: &'a dyn Sys, arguments: &'a Arguments) -> BoxFuture<'a, Outcome> {
    Box::pin(deploy(sys, arguments))
}

/// What `urepo deploy` shows, which the text and `--json` both render.
#[derive(Serialize)]
#[serde(untagged)]
enum View {
    /// What each environment runs.
    Status(StatusView),
    /// One deploy.
    One(StepView),
    /// The deploys of `all@<environment>`.
    All(DeploysView),
}

/// What `urepo deploy` shows: one row for each project, and one cell for each
/// environment.
#[derive(Serialize)]
struct StatusView {
    /// The environments, in their order, which head the columns.
    #[serde(skip)]
    environments: Vec<String>,
    projects: Vec<StatusRow>,
}

#[derive(Serialize)]
struct StatusRow {
    project: String,
    environments: Vec<CellView>,
}

#[derive(Serialize)]
struct CellView {
    environment: String,
    commit: Option<String>,
    behind: usize,
    failed: bool,
    waiting: bool,
    /// Why urepo cannot tell what the environment runs.
    #[serde(skip_serializing_if = "Option::is_none")]
    unknown: Option<String>,
}

/// What `urepo deploy all@<environment>` shows: one sentence for each deploy
/// that went or failed, and each project that did not go.
#[derive(Serialize)]
struct DeploysView {
    /// The environment.
    #[serde(skip)]
    environment: String,
    deploys: Vec<StepView>,
    held: Vec<HeldView>,
}

/// One deploy, as one sentence with the commits that it carries.
#[derive(Serialize)]
struct StepView {
    deploy: String,
    from: Option<String>,
    to: String,
    /// The whole commit of `to`, which a program passes on to `--commit`.
    commit: String,
    before: Option<String>,
    /// How the environment before stands to the build, when it does not run
    /// it now.
    #[serde(skip_serializing_if = "Option::is_none")]
    source: Option<SourceView>,
    state: StateView,
    commits: Vec<CarriedView>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    by: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    force: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    remade: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    preview: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    failure: Option<String>,
}

/// How the environment before stands to the build of a deploy.
#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum SourceView {
    Ran,
    NeverRan,
}

/// What a deploy did.
#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum StateView {
    AlreadyRuns,
    CanGo,
    Requested,
    Deployed,
    Waiting,
    Approved,
    Failed,
}

#[derive(Serialize)]
struct CarriedView {
    commit: String,
    changes: Vec<String>,
}

#[derive(Serialize)]
struct HeldView {
    deploy: String,
    state: HeldState,
    reason: String,
}

/// Why a project of `all@<environment>` did not go.
#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum HeldState {
    Failed,
    Waits,
}

impl View {
    /// The text of the view, for standard output.
    fn text(&self) -> String {
        match self {
            Self::Status(view) => status_text(view),
            Self::One(step) => sentence(step),
            Self::All(view) if view.deploys.is_empty() && view.held.is_empty() => {
                format!("No project is behind in {}.\n", view.environment)
            }
            Self::All(view) => view.deploys.iter().map(sentence).collect(),
        }
    }

    /// What did not go, with its fix, for standard error.
    fn errors(&self) -> String {
        match self {
            Self::Status(view) => {
                let mut unknown: Vec<&str> = view
                    .projects
                    .iter()
                    .flat_map(|row| row.environments.iter())
                    .filter_map(|cell| cell.unknown.as_deref())
                    .collect();
                unknown.sort_unstable();
                unknown.dedup();
                unknown.iter().map(|error| format!("{error}\n")).collect()
            }
            Self::One(step) => failure(step).unwrap_or_default(),
            Self::All(view) => view
                .deploys
                .iter()
                .filter_map(failure)
                .chain(view.held.iter().map(held))
                .collect(),
        }
    }
}

/// Runs `urepo deploy`.
async fn deploy(sys: &dyn Sys, arguments: &Arguments) -> Outcome {
    let repository = Repository::open(sys).await?;
    let history = git::Repository::new(sys, repository.root.clone());
    if history.is_shallow().await? {
        return Err(Failure::failed(
            "this clone holds only a part of the history of main, and urepo deploy counts its commits\n  fix: git fetch --unshallow",
        ));
    }
    let commit = arguments
        .value("--commit")
        .map(str::parse)
        .transpose()
        .map_err(|error: urepo_api::CommitError| Failure::usage(error.to_string()))?;
    let options = Options {
        commit,
        approve: arguments.has("--approve"),
        force: arguments.value("--force").map(str::to_owned),
        dry_run: arguments.dry_run(),
    };
    if arguments.words.is_empty()
        && (options.commit.is_some()
            || options.approve
            || options.force.is_some()
            || options.dry_run)
    {
        return Err(Failure::usage(
            "--commit, --approve, --force, and --dry-run need a project and an environment\n  fix: urepo deploy a@qa --dry-run",
        ));
    }
    let json = arguments.json();
    let bucket = cache::bucket(sys, repository.config.cache.as_ref())
        .map_err(|error| Failure::usage(error.to_string()))?;
    let bucket = bucket.as_ref().map(|bucket| bucket as &dyn Bucket);
    repository
        .run_with(sys, async |runner| {
            let builds = Builder {
                sys,
                local: Local::new(&repository.checkout(sys), runner, bucket, &history),
                history: &history,
                home: &repository.home,
                bucket,
            };
            let deployer = Deployer {
                sys,
                root: repository.root.clone(),
                config: &repository.config,
                projects: &repository.projects,
                extensions: &repository.extensions,
                history: &history,
                tasks: runner,
                builds: &builds,
                parse: |text| config::parse(text).ok(),
            };
            let view = match arguments.words.as_slice() {
                [] => {
                    let view = status_view(&repository, &deployer.status().await?);
                    let failed = view
                        .projects
                        .iter()
                        .flat_map(|row| row.environments.iter())
                        .any(|cell| cell.unknown.is_some());
                    (View::Status(view), failed)
                }
                [address] => {
                    let deploys = deployer.deploy(address, &options).await?;
                    let failed = deploys.failed();
                    let view = match (address.split_once('@'), deploys.steps.as_slice()) {
                        (Some((project, _)), [step]) if project != "all" => {
                            View::One(step_view(step))
                        }
                        (_, _) => View::All(deploys_view(address, &deploys)),
                    };
                    (view, failed)
                }
                _ => {
                    return Err(Failure::usage(
                        "urepo deploy takes one project and environment at most\n  fix: urepo deploy a@qa",
                    ));
                }
            };
            let (view, failed) = view;
            let mut report = if json {
                Report::json(&view)
            } else {
                let mut report = Report::of(view.text());
                report.err = view.errors();
                report
            };
            if failed {
                report.status = FAILED;
            }
            Ok(report)
        })
        .await
}

fn status_view(repository: &Repository, rows: &[Row]) -> StatusView {
    StatusView {
        environments: repository
            .config
            .environments
            .iter()
            .map(|environment| environment.name.clone())
            .collect(),
        projects: rows
            .iter()
            .map(|row| StatusRow {
                project: row.project.clone(),
                environments: row.cells.iter().map(cell_view).collect(),
            })
            .collect(),
    }
}

fn cell_view(cell: &Cell) -> CellView {
    CellView {
        environment: cell.environment.clone(),
        commit: cell.commit.as_ref().map(|commit| commit.short().to_owned()),
        behind: cell.behind,
        failed: cell.failed,
        waiting: cell.waiting,
        unknown: cell.unknown.clone(),
    }
}

/// One row for each project, and one column for each environment: its
/// commit, and `failed` when the newest deploy failed, or else how far it
/// is behind.
fn status_text(view: &StatusView) -> String {
    let mut header = vec!["project"];
    header.extend(view.environments.iter().map(String::as_str));
    let mut table = Table::new(header);
    for row in &view.projects {
        let mut cells = vec![row.project.clone()];
        cells.extend(row.environments.iter().map(|cell| {
            let commit = cell.commit.as_deref().unwrap_or("none");
            if cell.unknown.is_some() {
                "unknown".to_owned()
            } else if cell.waiting {
                format!("{commit}   waiting for approval")
            } else if cell.failed {
                format!("{commit}   failed")
            } else if cell.behind > 0 {
                format!("{commit}   {} behind", cell.behind)
            } else {
                commit.to_owned()
            }
        }));
        table.push(cells);
    }
    table.render()
}

fn deploys_view(address: &str, deploys: &Deploys) -> DeploysView {
    DeploysView {
        environment: address
            .split_once('@')
            .map(|(_, environment)| environment.to_owned())
            .unwrap_or_default(),
        deploys: deploys.steps.iter().map(step_view).collect(),
        held: deploys
            .held
            .iter()
            .map(|held| {
                let deploy = format!("{}@{}", held.project, held.environment);
                let (state, reason) = match &held.why {
                    Why::Failed(error) => (HeldState::Failed, error.to_string()),
                    Why::Checking(commit) => (
                        HeldState::Waits,
                        format!("the check of {commit} on main has not passed yet"),
                    ),
                    Why::Waits(needed) => (
                        HeldState::Waits,
                        format!("{needed}@{} did not go", held.environment),
                    ),
                };
                HeldView {
                    deploy,
                    state,
                    reason,
                }
            })
            .collect(),
    }
}

fn step_view(step: &Step) -> StepView {
    StepView {
        deploy: format!("{}@{}", step.project, step.environment),
        from: step.from.as_ref().map(|from| from.short().to_owned()),
        to: step.to.short().to_owned(),
        commit: step.to.as_str().to_owned(),
        before: step.before.clone(),
        source: match step.source {
            Source::Runs => None,
            Source::Ran => Some(SourceView::Ran),
            Source::Never => Some(SourceView::NeverRan),
        },
        state: match step.action {
            Action::Runs => StateView::AlreadyRuns,
            Action::Allowed => StateView::CanGo,
            Action::Requested => StateView::Requested,
            Action::Deployed => StateView::Deployed,
            Action::Waiting => StateView::Waiting,
            Action::Approved => StateView::Approved,
            Action::Failed => StateView::Failed,
        },
        commits: step
            .carried
            .iter()
            .map(|commits| CarriedView {
                commit: commits.commit.short().to_owned(),
                changes: commits.changes.clone(),
            })
            .collect(),
        by: step.by.clone(),
        force: step.force.clone(),
        remade: step.remade,
        preview: step.preview.clone(),
        failure: step.failure.clone(),
    }
}

/// A deploy as one sentence, with the commits that it carries below it when
/// there are two or more, and the preview of `--dry-run`.
fn sentence(step: &StepView) -> String {
    let source = step
        .before
        .as_ref()
        .map(|before| match step.source {
            Some(SourceView::Ran) => format!(", which {before} ran"),
            Some(SourceView::NeverRan) => format!(", which {before} never ran"),
            None => format!(", which {before} runs"),
        })
        .unwrap_or_default();
    if step.state == StateView::AlreadyRuns {
        return format!("{} already runs {}{source}.\n", step.deploy, step.to);
    }
    let verb = if step.state == StateView::CanGo {
        "can go"
    } else {
        "goes"
    };
    let from = step
        .from
        .as_ref()
        .map(|from| format!(" from {from}"))
        .unwrap_or_default();
    let mut done = String::new();
    if let Some(reason) = &step.force {
        match step.by.first() {
            Some(person) => done.push_str(&format!(" Forced by {person}: {reason}.")),
            None => done.push_str(&format!(" Forced: {reason}.")),
        }
    }
    if step.remade {
        done.push_str(&format!(
            " The build of {} is gone, so urepo makes it again.",
            step.to
        ));
    }
    done.push_str(&match step.state {
        StateView::Requested => " Requested.".to_owned(),
        StateView::Waiting => format!(" Waiting for approval from {}.", step.by.join(" or ")),
        StateView::Approved => format!(" Approved by {}.", step.by.join(" ")),
        StateView::Deployed => " Deployed.".to_owned(),
        StateView::Failed => " Failed.".to_owned(),
        StateView::AlreadyRuns | StateView::CanGo => String::new(),
    });
    let mut text = format!(
        "{} {verb}{from} to {}{source}.{done}\n",
        step.deploy, step.to
    );
    if step.commits.len() > 1 {
        let mut carried = Table::default();
        for commits in &step.commits {
            carried.push([
                format!("  {}", commits.commit),
                format!("changes {}", commits.changes.join(" ")),
            ]);
        }
        text.push_str(&carried.render());
    }
    for line in step.preview.iter().flat_map(|preview| preview.lines()) {
        if !line.is_empty() {
            text.push_str("  ");
        }
        text.push_str(line);
        text.push('\n');
    }
    text
}

/// The builds of the repository: made from the checkout, or from the files
/// of an older commit in a folder of their own, which leaves the checkout as
/// it is, and kept in the bucket of `[cache]` when the file names one.
struct Builder<'a> {
    sys: &'a dyn Sys,
    local: Local<'a>,
    history: &'a dyn History,
    /// `~/.urepo`, which holds the folder of an older commit while its
    /// build is made.
    home: &'a Path,
    bucket: Option<&'a dyn Bucket>,
}

impl Builds for Builder<'_> {
    fn make<'a>(
        &'a self,
        project: &'a urepo_api::Project,
        deploy: &'a dyn Deploy,
        commit: &'a Commit,
        environment: Option<&'a str>,
    ) -> BoxFuture<'a, Result<Build, ExtensionError>> {
        self.local.make(project, deploy, commit, environment)
    }

    fn remake<'a>(
        &'a self,
        project: &'a str,
        deploy: &'a dyn Deploy,
        commit: &'a Commit,
        environment: Option<&'a str>,
    ) -> BoxFuture<'a, Result<Build, ExtensionError>> {
        Box::pin(async move {
            let folder = self
                .home
                .join("cache/trees")
                .join(format!("{:016x}", self.sys.random()));
            let made = self
                .make_in(&folder, project, deploy, commit, environment)
                .await;
            let removed = self.sys.remove(&folder).map_err(|error| {
                ExtensionError::new(format!(
                    "{error}\n  fix: give urepo the right to write ~/.urepo/cache"
                ))
            });
            let build = made?;
            removed?;
            Ok(build)
        })
    }

    fn files<'a>(
        &'a self,
        build: &'a Build,
    ) -> BoxFuture<'a, Result<Option<PathBuf>, ExtensionError>> {
        self.local.files(build)
    }

    /// The folder of `build`, with the dependencies of `project` installed
    /// there, as at the commit of the build.
    fn enter<'a>(
        &'a self,
        project: &'a str,
        build: &'a Build,
    ) -> BoxFuture<'a, Result<Option<Entered>, ExtensionError>> {
        Box::pin(async move {
            let Some(entered) = self.local.enter(project, build).await? else {
                return Ok(None);
            };
            if let Err(error) = self.install(&entered.root, project, &build.commit).await {
                self.local.leave(&entered)?;
                return Err(error);
            }
            Ok(Some(entered))
        })
    }

    fn leave(&self, entered: &Entered) -> Result<(), ExtensionError> {
        self.local.leave(entered)
    }
}

impl Builder<'_> {
    /// Installs the dependencies of `project` in the repository at `root`,
    /// the files of `commit`.
    async fn install(
        &self,
        root: &Path,
        project: &str,
        commit: &Commit,
    ) -> Result<(), ExtensionError> {
        let old = Repository::open_in(self.sys, root)
            .await
            .map_err(|failure| unreadable(commit, project, &failure))?;
        old.run_with(self.sys, async |runner| {
            urepo_api::Tasks::install(runner, project)
                .await
                .map_err(|error| ExtensionError::new(error.message))
        })
        .await
    }

    /// Writes the files of `commit` in `folder`, reads the repository there,
    /// and makes the build of `project` from it.
    async fn make_in(
        &self,
        folder: &Path,
        project: &str,
        deploy: &dyn Deploy,
        commit: &Commit,
        environment: Option<&str>,
    ) -> Result<Build, ExtensionError> {
        let root = self
            .history
            .tree(commit, folder)
            .await
            .map_err(|error| ExtensionError::new(error.message))?;
        let old = Repository::open_in(self.sys, &root)
            .await
            .map_err(|failure| unreadable(commit, project, &failure))?;
        let found = old
            .projects
            .iter()
            .find(|found| found.name == project)
            .ok_or_else(|| {
                ExtensionError::new(format!(
                    "{project} is no project at {commit}, so urepo cannot make its build again\n  fix: deploy a newer commit of {project}",
                    commit = commit.short()
                ))
            })?;
        let history = git::Repository::new(self.sys, root.clone());
        old.run_with(self.sys, async |runner| {
            let local = Local::new(&old.checkout(self.sys), runner, self.bucket, &history);
            local.make(found, deploy, commit, environment).await
        })
        .await
    }
}

/// The repository at `commit` cannot be read, so the deploy of `project`
/// cannot use it.
fn unreadable(commit: &Commit, project: &str, failure: &Failure) -> ExtensionError {
    ExtensionError::new(format!(
        "urepo cannot read the repository at {commit}: {reason}\n  fix: deploy a newer commit of {project}",
        commit = commit.short(),
        reason = failure.message.lines().next().unwrap_or_default(),
    ))
}

/// The end of what a deploy that failed printed, for standard error.
fn failure(step: &StepView) -> Option<String> {
    let output = step.failure.as_ref()?;
    Some(format!(
        "\n{deploy} failed:\n{output}\n  fix: correct what the output names, then urepo deploy {deploy} --commit {to}\n",
        deploy = step.deploy,
        to = step.to
    ))
}

/// A project that did not go, for standard error.
fn held(held: &HeldView) -> String {
    match held.state {
        HeldState::Waits => format!("{} waits, because {}.\n", held.deploy, held.reason),
        HeldState::Failed => format!("{}\n", held.reason),
    }
}

impl From<DeployError> for Failure {
    fn from(error: DeployError) -> Self {
        match error {
            DeployError::Address { .. }
            | DeployError::NoProject { .. }
            | DeployError::NoEnvironment { .. }
            | DeployError::NotDeployed { .. }
            | DeployError::NoExtension { .. }
            | DeployError::NoReason { .. }
            | DeployError::AllCommit { .. }
            | DeployError::Ambiguous { .. } => Self::usage(error.to_string()),
            DeployError::NothingToTake { .. }
            | DeployError::NoChange { .. }
            | DeployError::Refused { .. }
            | DeployError::Unchecked { .. }
            | DeployError::BuildCommit { .. }
            | DeployError::Approver { .. }
            | DeployError::NoApproval { .. }
            | DeployError::Gone { .. }
            | DeployError::BeforeFailed { .. }
            | DeployError::NoCommit { .. }
            | DeployError::Behind { .. }
            | DeployError::Part(_)
            | DeployError::History(_) => Self::failed(error.to_string()),
        }
    }
}

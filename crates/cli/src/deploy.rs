//! `urepo deploy`: what each environment runs, and a deploy of a project to
//! an environment.

use serde::Serialize;
use urepo_core::deploy::build::Local;
use urepo_core::deploy::{Action, Cell, Deployer, Deploys, Options, Row, Step, Why};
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

/// What `urepo deploy` shows: one row for each project, and one cell for each
/// environment.
#[derive(Serialize)]
struct StatusView {
    environments: Vec<String>,
    projects: Vec<StatusRow>,
}

#[derive(Serialize)]
struct StatusRow {
    project: String,
    cells: Vec<CellView>,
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

/// What a deploy shows: one sentence for each deploy that went, with the
/// commits that it carries, and each project that did not go.
#[derive(Serialize)]
struct DeploysView {
    deploys: Vec<StepView>,
    held: Vec<HeldView>,
}

#[derive(Serialize)]
struct StepView {
    deploy: String,
    action: &'static str,
    from: Option<String>,
    to: String,
    source: Option<String>,
    by: Vec<String>,
    carried: Vec<CarriedView>,
}

#[derive(Serialize)]
struct CarriedView {
    commit: String,
    changes: Vec<String>,
}

#[derive(Serialize)]
struct HeldView {
    deploy: String,
    state: &'static str,
    reason: String,
}

/// Runs `urepo deploy`.
async fn deploy(sys: &dyn Sys, arguments: &Arguments) -> Outcome {
    let repository = Repository::open(sys).await?;
    let history = git::Repository::new(sys, repository.root.clone());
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
    repository
        .run_with(sys, async |runner| {
            let builds = Local::new(
                sys,
                &repository.root,
                &repository.home.join("cache"),
                runner,
                repository.extensions.forge.as_ref(),
            );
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
            match arguments.words.as_slice() {
                [] => {
                    let view = status_view(&repository, &deployer.status().await?);
                    let mut unknown: Vec<&str> = view
                        .projects
                        .iter()
                        .flat_map(|row| row.cells.iter())
                        .filter_map(|cell| cell.unknown.as_deref())
                        .collect();
                    unknown.sort_unstable();
                    unknown.dedup();
                    let mut report = if json {
                        Report::json(&view)
                    } else {
                        let mut report = Report::of(status_text(&view));
                        report.err = unknown.iter().map(|error| format!("{error}\n")).collect();
                        report
                    };
                    if !unknown.is_empty() {
                        report.status = FAILED;
                    }
                    Ok(report)
                }
                [address] => {
                    let deploys = deployer.deploy(address, &options).await?;
                    let view = deploys_view(&deploys);
                    let mut report = if json {
                        Report::json(&view)
                    } else {
                        let mut out: String = view.deploys.iter().map(sentence).collect();
                        if let Some(environment) = address.strip_prefix("all@")
                            && view.deploys.is_empty()
                            && view.held.is_empty()
                        {
                            out = format!("No project is behind in {environment}.\n");
                        }
                        let mut report = Report::of(out);
                        report.err = view.held.iter().map(held).collect();
                        report
                    };
                    if view.held.iter().any(|held| held.state == "failed") {
                        report.status = FAILED;
                    }
                    Ok(report)
                }
                _ => Err(Failure::usage(
                    "urepo deploy takes one project and environment at most\n  fix: urepo deploy a@qa",
                )),
            }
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
                cells: row.cells.iter().map(cell_view).collect(),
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
        cells.extend(row.cells.iter().map(|cell| {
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

fn deploys_view(deploys: &Deploys) -> DeploysView {
    DeploysView {
        deploys: deploys.steps.iter().map(step_view).collect(),
        held: deploys
            .held
            .iter()
            .map(|held| {
                let deploy = format!("{}@{}", held.project, held.environment);
                let (state, reason) = match &held.why {
                    Why::Failed(error) => ("failed", error.to_string()),
                    Why::Checking(commit) => (
                        "waits",
                        format!("the check of {commit} on main has not passed yet"),
                    ),
                    Why::Waits(needed) => {
                        ("waits", format!("{needed}@{} did not go", held.environment))
                    }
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
        action: match step.action {
            Action::Runs => "already runs",
            Action::Allowed => "can go",
            Action::Requested => "requested",
            Action::Deployed => "deployed",
            Action::Waiting => "waiting",
            Action::Approved => "approved",
        },
        from: step.from.as_ref().map(|from| from.short().to_owned()),
        to: step.to.short().to_owned(),
        source: step.source.clone(),
        by: step.by.clone(),
        carried: step
            .carried
            .iter()
            .map(|commits| CarriedView {
                commit: commits.commit.short().to_owned(),
                changes: commits.changes.clone(),
            })
            .collect(),
    }
}

/// A deploy as one sentence, with the commits that it carries below it.
fn sentence(step: &StepView) -> String {
    if step.action == "already runs" {
        return format!("{} already runs {}.\n", step.deploy, step.to);
    }
    let verb = if step.action == "can go" {
        "can go"
    } else {
        "goes"
    };
    let from = step
        .from
        .as_ref()
        .map(|from| format!(" from {from}"))
        .unwrap_or_default();
    let source = step
        .source
        .as_ref()
        .map(|source| format!(", which {source} runs"))
        .unwrap_or_default();
    let done = match step.action {
        "requested" => " Requested.".to_owned(),
        "waiting" => format!(" Waiting for approval from {}.", step.by.join(" or ")),
        "approved" => format!(" Approved by {}.", step.by.join(" ")),
        "deployed" => " Deployed.".to_owned(),
        _ => String::new(),
    };
    let mut text = format!(
        "{} {verb}{from} to {}{source}.{done}\n",
        step.deploy, step.to
    );
    let mut carried = Table::default();
    for commits in &step.carried {
        carried.push([
            format!("  {}", commits.commit),
            format!("changes {}", commits.changes.join(" ")),
        ]);
    }
    text.push_str(&carried.render());
    text
}

/// A project that did not go, for standard error.
fn held(held: &HeldView) -> String {
    match held.state {
        "waits" => format!("{} waits, because {}.\n", held.deploy, held.reason),
        _ => format!("{}\n", held.reason),
    }
}

impl From<DeployError> for Failure {
    fn from(error: DeployError) -> Self {
        match error {
            DeployError::Address { .. }
            | DeployError::NoProject { .. }
            | DeployError::NoEnvironment { .. }
            | DeployError::NotDeployed { .. }
            | DeployError::NoExtension { .. } => Self::usage(error.to_string()),
            DeployError::NothingToTake { .. }
            | DeployError::NoChange { .. }
            | DeployError::Refused { .. }
            | DeployError::Unchecked { .. }
            | DeployError::Checkout { .. }
            | DeployError::BuildCommit { .. }
            | DeployError::Busy { .. }
            | DeployError::Lost { .. }
            | DeployError::Run { .. }
            | DeployError::Part(_)
            | DeployError::History(_)
            | DeployError::NotBuilt { .. } => Self::failed(error.to_string()),
        }
    }
}

//! `urepo deploy`: what each environment runs, and a deploy of a project to
//! an environment.

use serde::Serialize;
use urepo_core::deploy::{Action, Cell, Deployer, Deploys, Row, Step, Why};
use urepo_core::git;
use urepo_core::task::Runner;
use urepo_sys::Sys;

use crate::arguments::Arguments;
use crate::failure::{FAILED, Failure};
use crate::report::{Outcome, Report};
use crate::repository::Repository;
use crate::table::Table;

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
    commit: String,
    behind: usize,
    failed: bool,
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
pub(crate) async fn deploy(sys: &dyn Sys, arguments: &Arguments) -> Outcome {
    for (set, option) in [
        (arguments.approve, "--approve"),
        (arguments.force.is_some(), "--force"),
    ] {
        if set {
            return Err(Failure::usage(format!(
                "urepo deploy {option} is not built yet in this urepo\n  fix: urepo deploy without {option}"
            )));
        }
    }
    let repository = Repository::open(sys).await?;
    let history = git::Repository::new(sys, repository.root.clone());
    let runner = Runner::new(
        sys,
        &repository.root,
        repository.cache.clone(),
        &repository.config,
        &repository.projects,
        &repository.files,
    );
    let deployer = Deployer {
        sys,
        root: repository.root.clone(),
        cache: repository.cache.clone(),
        config: &repository.config,
        projects: &repository.projects,
        extensions: &repository.extensions,
        history: &history,
        tasks: &runner,
    };
    match arguments.words.as_slice() {
        [] => {
            let view = status_view(&repository, &deployer.status().await?);
            Ok(if arguments.json {
                Report::json(&view)
            } else {
                Report::of(status_text(&view))
            })
        }
        [address] => {
            let commit = arguments
                .commit
                .as_deref()
                .map(str::parse)
                .transpose()
                .map_err(|error: urepo_api::CommitError| Failure::usage(error.to_string()))?;
            let deploys = deployer
                .deploy(address, commit.as_ref(), arguments.dry_run)
                .await?;
            let view = deploys_view(&deploys);
            let mut report = if arguments.json {
                Report::json(&view)
            } else {
                let mut report = Report::of(view.deploys.iter().map(sentence).collect());
                report.err = view.held.iter().map(held).collect();
                report
            };
            if !view.held.is_empty() {
                report.status = FAILED;
            }
            Ok(report)
        }
        _ => Err(Failure::usage(
            "urepo deploy takes one project and environment at most\n  fix: urepo deploy a@qa",
        )),
    }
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
        commit: cell
            .commit
            .as_ref()
            .map_or_else(|| "none".to_owned(), |commit| commit.short().to_owned()),
        behind: cell.behind,
        failed: cell.failed,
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
            if cell.failed {
                format!("{}   failed", cell.commit)
            } else if cell.behind > 0 {
                format!("{}   {} behind", cell.commit, cell.behind)
            } else {
                cell.commit.clone()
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
        },
        from: step.from.as_ref().map(|from| from.short().to_owned()),
        to: step.to.short().to_owned(),
        source: step.source.clone(),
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
        "requested" => " Requested.",
        "deployed" => " Deployed.",
        _ => "",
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

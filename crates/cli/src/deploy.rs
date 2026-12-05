//! `urepo deploy`: what each environment runs, and a deploy of a project to
//! an environment.

use serde::Serialize;
use urepo_core::deploy::{Action, Cell, Deployer, Row, Step};
use urepo_core::git;
use urepo_core::task::Runner;
use urepo_sys::Sys;

use crate::arguments::Arguments;
use crate::failure::Failure;
use crate::report::{Outcome, Report};
use crate::repository::Repository;
use crate::table::Table;

/// The JSON of `urepo deploy`.
#[derive(Serialize)]
struct StatusView<'view> {
    projects: &'view [Row],
}

/// The JSON of a deploy.
#[derive(Serialize)]
struct StepsView<'view> {
    deploys: &'view [Step],
}

/// Runs `urepo deploy`.
pub(crate) async fn deploy(sys: &dyn Sys, arguments: &Arguments) -> Outcome {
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
            let rows = deployer.status().await?;
            Ok(if arguments.json {
                Report::json(&StatusView { projects: &rows })
            } else {
                Report::of(status(&repository, &rows))
            })
        }
        [address] => {
            let commit = arguments
                .commit
                .as_deref()
                .map(str::parse)
                .transpose()
                .map_err(|error: urepo_api::CommitError| Failure::usage(error.to_string()))?;
            let steps = deployer
                .deploy(address, commit.as_ref(), arguments.dry_run)
                .await?;
            Ok(if arguments.json {
                Report::json(&StepsView { deploys: &steps })
            } else {
                Report::of(steps.iter().map(sentence).collect())
            })
        }
        _ => Err(Failure::usage(
            "urepo deploy takes one project and environment at most\n  fix: urepo deploy a@qa",
        )),
    }
}

/// One row for each project, and one column for each environment.
fn status(repository: &Repository, rows: &[Row]) -> String {
    let mut header = vec!["project"];
    header.extend(
        repository
            .config
            .environments
            .iter()
            .map(|environment| environment.name.as_str()),
    );
    let mut table = Table::new(header);
    for row in rows {
        let mut cells = vec![row.project.clone()];
        cells.extend(row.cells.iter().map(cell));
        table.push(cells);
    }
    table.render()
}

/// What one environment runs: its commit, how far it is behind, and whether
/// the newest deploy failed.
fn cell(cell: &Cell) -> String {
    let mut parts = vec![
        cell.commit
            .as_ref()
            .map_or_else(|| "none".to_owned(), |commit| commit.short().to_owned()),
    ];
    if cell.behind > 0 {
        parts.push(format!("{} behind", cell.behind));
    }
    if cell.failed {
        parts.push("failed".to_owned());
    }
    parts.join("   ")
}

/// A deploy as one sentence, with the commits that it carries below it.
fn sentence(step: &Step) -> String {
    let address = format!("{}@{}", step.project, step.environment);
    let to = step.to.short();
    if step.action == Action::Runs {
        return format!("{address} already runs {to}.\n");
    }
    let verb = if step.action == Action::Allowed {
        "can go"
    } else {
        "goes"
    };
    let from = step
        .from
        .as_ref()
        .map(|from| format!(" from {}", from.short()))
        .unwrap_or_default();
    let source = step
        .source
        .as_ref()
        .map(|source| format!(", which {source} runs"))
        .unwrap_or_default();
    let done = match step.action {
        Action::Requested => " Requested.",
        Action::Deployed => " Deployed.",
        Action::Allowed | Action::Runs => "",
    };
    let mut text = format!("{address} {verb}{from} to {to}{source}.{done}\n");
    let mut carried = Table::default();
    for commits in &step.carried {
        carried.push([
            format!("  {}", commits.commit.short()),
            format!("changes {}", commits.changes.join(" ")),
        ]);
    }
    text.push_str(&carried.render());
    text
}

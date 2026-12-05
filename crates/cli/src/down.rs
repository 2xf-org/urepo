//! `urepo down`: stop the local services of this worktree.

use serde::Serialize;
use urepo_core::service;
use urepo_sys::{BoxFuture, Sys};

use crate::arguments::Arguments;
use crate::command::{Command, Opt};
use crate::failure::Failure;
use crate::render::report::{Outcome, Report};
use crate::render::table::Table;
use crate::repository::Repository;
use crate::up;

/// `urepo down`.
pub(crate) const COMMAND: Command = Command {
    name: "down",
    summary: "Stop local services",
    help: HELP,
    options: &[Opt::flag("--json")],
    run: start,
};

/// `urepo down --help`.
const HELP: &str = concat!(
    "Stop local services.\n",
    "\n",
    "Usage: urepo down [options]\n",
    "\n",
    "Options:\n",
    "  --json       Print the result as JSON\n",
    "  -h, --help   Show help\n",
);

fn start<'a>(sys: &'a dyn Sys, arguments: &'a Arguments) -> BoxFuture<'a, Outcome> {
    Box::pin(down(sys, arguments))
}

/// One row of `urepo down`.
#[derive(Serialize)]
struct DownRow {
    service: String,
    state: String,
}

/// Runs `urepo down`.
async fn down(sys: &dyn Sys, arguments: &Arguments) -> Outcome {
    if !arguments.words.is_empty() {
        return Err(Failure::usage(
            "urepo down takes no project, and stops each service of this worktree\n  fix: urepo down",
        ));
    }
    let repository = Repository::open(sys).await?;
    let checkout = repository.checkout(sys);
    let view = up::ServicesView {
        services: service::open(&checkout)
            .down()
            .await?
            .into_iter()
            .map(|service| DownRow {
                service: service.service,
                state: service.state.to_string(),
            })
            .collect(),
    };
    if arguments.json() {
        return Ok(Report::of(up::json(&view)));
    }
    if view.services.is_empty() {
        return Ok(Report::of("no service of this worktree runs\n".to_owned()));
    }
    let mut table = Table::default();
    for row in &view.services {
        table.push([row.service.clone(), row.state.clone()]);
    }
    Ok(Report::of(table.render()))
}

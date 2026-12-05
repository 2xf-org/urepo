//! `urepo run`: tasks, with what did not change skipped.

use std::fmt::Write as _;

use serde::Serialize;
use urepo_core::task::{self, Finished, Planned, Runner, State};
use urepo_sys::Sys;

use crate::arguments::Arguments;
use crate::failure::{FAILED, Failure};
use crate::report::{self, Outcome, Report};
use crate::repository::Repository;
use crate::table::Table;

/// The JSON of `urepo run --dry-run`.
#[derive(Serialize)]
struct PlanView {
    tasks: Vec<PlannedView>,
}

#[derive(Serialize)]
struct PlannedView {
    task: String,
    reason: Option<String>,
}

/// The JSON of `urepo run`.
#[derive(Serialize)]
struct RunView {
    tasks: Vec<FinishedView>,
}

#[derive(Serialize)]
struct FinishedView {
    task: String,
    #[serde(flatten)]
    state: State,
    seconds: Option<f64>,
    reason: Option<String>,
}

/// Runs `urepo run`.
pub(crate) async fn run(sys: &dyn Sys, arguments: &Arguments) -> Outcome {
    for (set, option) in [
        (arguments.watch, "--watch"),
        (arguments.all, "--all"),
        (!arguments.passed.is_empty(), "--"),
    ] {
        if set {
            return Err(Failure::usage(format!(
                "urepo run {option} is not built yet in this urepo\n  fix: urepo run without {option}"
            )));
        }
    }
    let repository = Repository::open(sys).await?;
    let selected = task::select(
        &repository.config,
        &repository.projects,
        &arguments.words,
        &repository.folder,
    )?;
    let runner = Runner::new(
        sys,
        &repository.root,
        repository.cache.clone(),
        &repository.config,
        &repository.projects,
        &repository.files,
    );
    if arguments.dry_run {
        let planned = runner.plan(&selected)?;
        return Ok(if arguments.json {
            Report::json(&plan_view(&planned))
        } else {
            Report::of(plan_table(&planned))
        });
    }
    let finished = runner.run(&selected).await?;
    let failed = finished
        .iter()
        .any(|finished| matches!(finished.state, State::Failed { .. } | State::Skipped { .. }));
    let mut report = if arguments.json {
        Report::json(&run_view(&finished))
    } else {
        Report::of(run_table(&finished))
    };
    if failed {
        report.status = FAILED;
    }
    Ok(report)
}

fn plan_table(planned: &[Planned]) -> String {
    let mut table = Table::default();
    for planned in planned {
        let (state, reason) = match &planned.reason {
            Some(reason) => ("would run", reason.to_string()),
            None => ("cached", String::new()),
        };
        table.push([planned.task.to_string(), state.to_owned(), reason]);
    }
    table.render()
}

fn plan_view(planned: &[Planned]) -> PlanView {
    PlanView {
        tasks: planned
            .iter()
            .map(|planned| PlannedView {
                task: planned.task.to_string(),
                reason: planned.reason.as_ref().map(ToString::to_string),
            })
            .collect(),
    }
}

/// One row for each task, then the end of the output of each task that
/// failed.
fn run_table(finished: &[Finished]) -> String {
    let mut table = Table::default();
    let mut failures = String::new();
    for finished in finished {
        let time = finished.time.map(report::time).unwrap_or_default();
        let reason = finished
            .reason
            .as_ref()
            .map(ToString::to_string)
            .unwrap_or_default();
        let (state, reason) = match &finished.state {
            State::Ran => ("ran", reason),
            State::Cached => ("cached", String::new()),
            State::Failed { output } => {
                let _ = write!(failures, "\n{} failed:\n", finished.task);
                for line in output.lines() {
                    let _ = writeln!(failures, "  {line}");
                }
                ("failed", reason)
            }
            State::Skipped { failed } => ("skipped", format!("{failed} failed")),
        };
        table.push([finished.task.to_string(), state.to_owned(), time, reason]);
    }
    let mut out = table.render();
    out.push_str(&failures);
    out
}

fn run_view(finished: &[Finished]) -> RunView {
    RunView {
        tasks: finished
            .iter()
            .map(|finished| FinishedView {
                task: finished.task.to_string(),
                state: finished.state.clone(),
                seconds: finished.time.map(|time| time.as_secs_f64()),
                reason: finished.reason.as_ref().map(ToString::to_string),
            })
            .collect(),
    }
}

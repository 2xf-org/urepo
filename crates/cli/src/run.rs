//! `urepo run`: tasks, with what did not change skipped.

use std::fmt::Write as _;

use serde::Serialize;
use urepo_core::task::run::{self, Finished, Options, Planned, State};
use urepo_sys::{BoxFuture, Sys};

use crate::arguments::Arguments;
use crate::command::{Command, Opt};
use crate::failure::{FAILED, Failure};
use crate::render::report::{self, Outcome, Report};
use crate::render::table::Table;
use crate::repository::Repository;
use urepo_core::task::run::TaskError;

/// `urepo run`.
pub(crate) const COMMAND: Command = Command {
    name: "run",
    summary: "Run tasks, and skip what did not change",
    help: HELP,
    options: &[
        Opt::flag("--watch"),
        Opt::flag("--all"),
        Opt::flag("--dry-run"),
        Opt::flag("--json"),
        Opt::flag("--"),
    ],
    run: start,
};

/// `urepo run --help`.
const HELP: &str = concat!(
    "Run tasks, and skip what did not change.\n",
    "\n",
    "Usage: urepo run [what] [options]\n",
    "\n",
    "Arguments:\n",
    "  what   A project's task, such as a:test\n",
    "         A project, such as a, for all of its check tasks\n",
    "         A task, such as test, in every project below this folder\n",
    "         Nothing, for every check task below this folder\n",
    "\n",
    "Options:\n",
    "  --watch      Run again when a file changes\n",
    "  --all        Run cached tasks too\n",
    "  --dry-run    Show what would run, and why\n",
    "  --json       Print the result as JSON\n",
    "  -h, --help   Show help\n",
);

fn start<'a>(sys: &'a dyn Sys, arguments: &'a Arguments) -> BoxFuture<'a, Outcome> {
    Box::pin(run(sys, arguments))
}

/// What `urepo run --dry-run` shows: one row for each task.
#[derive(Serialize)]
struct PlanView {
    tasks: Vec<PlanRow>,
}

#[derive(Serialize)]
struct PlanRow {
    task: String,
    state: &'static str,
    reason: Option<String>,
    /// The folder of the workspace of the project of the task, from the
    /// root. The check workflow plans one job for each workspace from it.
    /// The text has no column for it.
    workspace: String,
    /// The shard of the task, such as `1/2`, or `None`. The check workflow
    /// plans one job for each shard from it.
    shard: Option<String>,
    /// Why the task would fail before it runs, with the fix.
    #[serde(skip_serializing_if = "Option::is_none")]
    output: Option<String>,
}

/// What `urepo run` shows: one row for each task, then the end of the
/// output of each task that failed.
#[derive(Serialize)]
struct RunView {
    tasks: Vec<RunRow>,
}

#[derive(Serialize)]
struct RunRow {
    task: String,
    state: &'static str,
    /// The time in whole seconds, as the text shows it.
    seconds: Option<u64>,
    reason: Option<String>,
    /// The end of the output of a task that failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    output: Option<String>,
}

/// Runs `urepo run`.
async fn run(sys: &dyn Sys, arguments: &Arguments) -> Outcome {
    let repository = Repository::open(sys).await?;
    let selected = run::select(
        &repository.config,
        &repository.projects,
        &arguments.words,
        &repository.folder,
    )?;
    let dry_run = arguments.dry_run();
    let options = Options {
        all: arguments.has("--all"),
        watch: arguments.has("--watch"),
        passed: arguments.passed.clone(),
    };
    let ran = repository
        .run_with(sys, async |runner| {
            if dry_run {
                runner.plan(&selected).await.map(Ran::Planned)
            } else {
                runner.run(&selected, &options).await.map(Ran::Finished)
            }
        })
        .await?;
    let json = arguments.json();
    match ran {
        Ran::Planned(planned) => {
            let view = plan_view(&planned);
            let mut report = if json {
                Report::json(&view)
            } else {
                Report::of(plan_text(&view))
            };
            if view.tasks.iter().any(|row| row.output.is_some()) {
                report.status = FAILED;
            }
            Ok(report)
        }
        Ran::Finished(finished) => {
            let view = run_view(&finished);
            let failed = view
                .tasks
                .iter()
                .any(|row| row.state == "failed" || row.state == "skipped");
            let mut report = if json {
                Report::json(&view)
            } else {
                Report::of(run_text(&view))
            };
            if failed {
                report.status = FAILED;
            }
            Ok(report)
        }
    }
}

/// What a run did, or would do.
enum Ran {
    Planned(Vec<Planned>),
    Finished(Vec<Finished>),
}

fn plan_view(planned: &[Planned]) -> PlanView {
    PlanView {
        tasks: planned
            .iter()
            .map(|planned| PlanRow {
                task: planned.task.to_string(),
                state: if planned.fails.is_some() {
                    "would fail"
                } else if planned.reason.is_some() {
                    "would run"
                } else {
                    "cached"
                },
                reason: planned.reason.as_ref().map(ToString::to_string),
                workspace: planned.workspace.clone(),
                shard: planned.shard.map(|shard| shard.to_string()),
                output: planned.fails.clone(),
            })
            .collect(),
    }
}

fn plan_text(view: &PlanView) -> String {
    let mut table = Table::default();
    let mut failures = String::new();
    for row in &view.tasks {
        if let Some(output) = &row.output {
            push_failure(&mut failures, &row.task, "would fail", output);
        }
        table.push([
            row.task.clone(),
            row.state.to_owned(),
            row.reason.clone().unwrap_or_default(),
        ]);
    }
    let mut out = table.render();
    out.push_str(&failures);
    out
}

/// Adds the end of the output of a task that failed, or would fail, under
/// a line that names it.
fn push_failure(failures: &mut String, task: &str, state: &str, output: &str) {
    let _ = write!(failures, "\n{task} {state}:\n");
    for line in output.lines() {
        let _ = writeln!(failures, "  {line}");
    }
}

fn run_view(finished: &[Finished]) -> RunView {
    RunView {
        tasks: finished
            .iter()
            .map(|finished| {
                let reason = finished.reason.as_ref().map(ToString::to_string);
                let (state, reason, output) = match &finished.state {
                    State::Ran => ("ran", reason, None),
                    State::Cached => ("cached", None, None),
                    State::Failed { output } => ("failed", reason, Some(output.clone())),
                    State::Skipped { failed } => {
                        ("skipped", Some(format!("{failed} failed")), None)
                    }
                };
                RunRow {
                    task: finished.task.to_string(),
                    state,
                    seconds: finished.time.map(report::seconds),
                    reason,
                    output,
                }
            })
            .collect(),
    }
}

fn run_text(view: &RunView) -> String {
    let mut table = Table::default();
    let mut failures = String::new();
    for row in &view.tasks {
        if let Some(output) = &row.output {
            push_failure(&mut failures, &row.task, "failed", output);
        }
        table.push([
            row.task.clone(),
            row.state.to_owned(),
            row.seconds.map(report::time).unwrap_or_default(),
            row.reason.clone().unwrap_or_default(),
        ]);
    }
    let mut out = table.render();
    out.push_str(&failures);
    out
}

impl From<TaskError> for Failure {
    fn from(error: TaskError) -> Self {
        match error {
            TaskError::Machine(_)
            | TaskError::Part(_)
            | TaskError::NotBuilt { .. }
            | TaskError::Option { .. } => Self::failed(error.to_string()),
            TaskError::Ambiguous { .. }
            | TaskError::Unknown { .. }
            | TaskError::NoProject { .. }
            | TaskError::NoTask { .. }
            | TaskError::Circle { .. } => Self::usage(error.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use urepo_api::TaskName;

    use super::*;

    #[test]
    fn the_json_of_a_run_has_each_column_of_its_text() {
        let finished = [
            Finished {
                task: TaskName::new("d", "test"),
                state: State::Failed {
                    output: "assert 3 == 4".to_owned(),
                },
                time: Some(Duration::from_secs(4)),
                reason: None,
            },
            Finished {
                task: TaskName::new("a", "test"),
                state: State::Skipped {
                    failed: TaskName::new("d", "test"),
                },
                time: None,
                reason: None,
            },
        ];
        let view = run_view(&finished);
        let json = serde_json::to_value(&view).unwrap();
        assert_eq!(
            json["tasks"][1],
            serde_json::json!({"task": "a:test", "state": "skipped", "seconds": null, "reason": "d:test failed"})
        );
        assert_eq!(json["tasks"][0]["seconds"], 4);
        assert_eq!(
            run_text(&view),
            "d:test   failed    4s\na:test   skipped        d:test failed\n\nd:test failed:\n  assert 3 == 4\n"
        );
    }
}

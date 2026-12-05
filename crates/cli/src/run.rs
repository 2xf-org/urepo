//! `urepo run`: tasks, with what did not change skipped.

use std::fmt::Write as _;

use serde::Serialize;
use urepo_core::task::run::{self, Finished, Options, Planned, State};
use urepo_sys::{BoxFuture, Sys};

use crate::arguments::Arguments;
use crate::command::{Command, Opt};
use crate::failure::{FAILED, Failure};
use crate::list;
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
    "Usage: urepo run [what...] [options] [-- arguments]\n",
    "\n",
    "Arguments:\n",
    "  what   A project's task, such as a:test\n",
    "         A project, such as a or a:, for all of its check tasks\n",
    "         A task, such as test or :test, in every project below this folder\n",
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

/// What `urepo run --dry-run` shows: one row for each task, or for each
/// shard of a task with `shards`.
#[derive(Serialize)]
struct PlanView {
    tasks: Vec<PlanRow>,
}

#[derive(Serialize)]
struct PlanRow {
    task: String,
    state: PlanState,
    reason: Option<String>,
    /// The folder of the workspace of the project of the task, from the
    /// root. The text has no column for it.
    workspace: String,
    /// The shard of the task, such as `1/2`, or `None`.
    shard: Option<String>,
    /// Why the task would fail before it runs, with the fix.
    #[serde(skip_serializing_if = "Option::is_none")]
    output: Option<String>,
}

/// What a task of a plan would do.
#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum PlanState {
    #[serde(rename = "would run")]
    WouldRun,
    #[serde(rename = "would fail")]
    WouldFail,
    Cached,
}

impl PlanState {
    const fn text(self) -> &'static str {
        match self {
            Self::WouldRun => "would run",
            Self::WouldFail => "would fail",
            Self::Cached => "cached",
        }
    }
}

/// What `urepo run` shows: one row for each task, or for each shard of a
/// task with `shards`, then the end of the output of each task that failed.
#[derive(Serialize)]
struct RunView {
    tasks: Vec<RunRow>,
}

#[derive(Serialize)]
struct RunRow {
    task: String,
    /// The shard of the task, such as `1/2`, for a task with `shards`.
    #[serde(skip_serializing_if = "Option::is_none")]
    shard: Option<String>,
    state: RunState,
    /// The time in whole seconds, as the text shows it.
    seconds: Option<u64>,
    reason: Option<String>,
    /// The end of the output of a task that failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    output: Option<String>,
}

/// How a task of a run ended.
#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum RunState {
    Ran,
    Cached,
    Failed,
    Skipped,
}

impl RunState {
    const fn text(self) -> &'static str {
        match self {
            Self::Ran => "ran",
            Self::Cached => "cached",
            Self::Failed => "failed",
            Self::Skipped => "skipped",
        }
    }
}

/// Runs `urepo run`. Each round of `--watch` reads `urepo.toml`, the
/// manifests, the projects, and the tools again, and keeps nothing of the
/// round before it but the cache.
async fn run(sys: &dyn Sys, arguments: &Arguments) -> Outcome {
    let options = Options {
        all: arguments.has("--all"),
        passed: arguments.passed.clone(),
    };
    let json = arguments.json();
    let dry_run = arguments.dry_run();
    let watch = arguments.has("--watch");
    if watch && dry_run {
        return Err(Failure::usage(
            "--watch and --dry-run do not go together\n  fix: urepo run --dry-run",
        ));
    }
    loop {
        let repository = Repository::open(sys).await?;
        let words = list::expand(
            &repository.config.name,
            &repository.projects,
            &arguments.words,
        );
        let selected = run::select(
            &repository.config,
            &repository.projects,
            &words,
            &repository.folder,
        )?;
        let report = repository
            .run_with(sys, async |runner| {
                if dry_run {
                    let planned = runner.plan(&selected, &options).await?;
                    let view = plan_view(&planned);
                    return Ok(if json {
                        Report::json(&view)
                    } else {
                        Report::of(plan_text(&view))
                    });
                }
                let before = runner.look().await?;
                let finished = runner.run(&selected, &options).await?;
                let mut report = run_report(&finished, json, sys.terminal());
                for warning in runner.warnings() {
                    report.err.push_str(&warning);
                    report.err.push('\n');
                }
                if watch {
                    crate::print(urepo_sys::Stream::Out, report.out.as_bytes());
                    crate::print(urepo_sys::Stream::Error, report.err.as_bytes());
                    runner.wait_for_change(&before).await?;
                }
                Ok::<Report, Failure>(report)
            })
            .await?;
        if !watch {
            return Ok(report);
        }
    }
}

/// The report of a run that ended: as JSON or as text, with the exit
/// status 1 when a task failed or was skipped. The output of a task keeps
/// its terminal codes, such as colours, only in text on a `terminal`.
fn run_report(finished: &[Finished], json: bool, terminal: bool) -> Report {
    let view = run_view(finished, terminal && !json);
    let failed = view
        .tasks
        .iter()
        .any(|row| matches!(row.state, RunState::Failed | RunState::Skipped));
    let mut report = if json {
        Report::json(&view)
    } else {
        Report::of(run_text(&view))
    };
    if failed {
        report.status = FAILED;
    }
    report
}

fn plan_view(planned: &[Planned]) -> PlanView {
    PlanView {
        tasks: planned
            .iter()
            .map(|planned| PlanRow {
                task: planned.task.to_string(),
                state: if planned.fails.is_some() {
                    PlanState::WouldFail
                } else if planned.reason.is_some() {
                    PlanState::WouldRun
                } else {
                    PlanState::Cached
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
        let name = shown(&row.task, row.shard.as_deref());
        if let Some(output) = &row.output {
            push_failure(&mut failures, &name, "would fail", output);
        }
        table.push([
            name,
            row.state.text().to_owned(),
            row.reason.clone().unwrap_or_default(),
        ]);
    }
    let mut out = table.render();
    out.push_str(&failures);
    out
}

/// A task as a row shows it: `a:test`, or `a:test 1/2` for a shard.
fn shown(task: &str, shard: Option<&str>) -> String {
    match shard {
        Some(shard) => format!("{task} {shard}"),
        None => task.to_owned(),
    }
}

/// Adds the end of the output of a task that failed, or would fail, under
/// a line that names it.
fn push_failure(failures: &mut String, task: &str, state: &str, output: &str) {
    let _ = write!(failures, "\n{task} {state}:\n");
    for line in output.lines() {
        let _ = writeln!(failures, "  {line}");
    }
}

fn run_view(finished: &[Finished], codes: bool) -> RunView {
    RunView {
        tasks: finished
            .iter()
            .map(|finished| {
                let mut reason = finished.reason.as_ref().map(ToString::to_string);
                if let (Some(retry), Some(why)) = (finished.retry, reason.as_mut()) {
                    let _ = write!(why, ", passed on retry {retry}");
                }
                let (state, reason, output) = match &finished.state {
                    State::Ran => (RunState::Ran, reason, None),
                    State::Cached => (RunState::Cached, None, None),
                    State::Failed { output } if codes => {
                        (RunState::Failed, reason, Some(output.clone()))
                    }
                    State::Failed { output } => {
                        (RunState::Failed, reason, Some(run::plain(output)))
                    }
                    State::Skipped { failed } => {
                        (RunState::Skipped, Some(format!("{failed} failed")), None)
                    }
                };
                RunRow {
                    task: finished.task.to_string(),
                    shard: finished.shard.map(|shard| shard.to_string()),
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
        let name = shown(&row.task, row.shard.as_deref());
        if let Some(output) = &row.output {
            push_failure(&mut failures, &name, "failed", output);
        }
        table.push([
            name,
            row.state.text().to_owned(),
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
            TaskError::Stopped(signal) => Self {
                message: error.to_string(),
                status: signal.exit_status(),
            },
            TaskError::Machine(_) | TaskError::Part(_) | TaskError::History(_) => {
                Self::failed(error.to_string())
            }
            TaskError::Ambiguous { .. }
            | TaskError::Unknown { .. }
            | TaskError::NoProject { .. }
            | TaskError::NoTask { .. }
            | TaskError::After { .. }
            | TaskError::Circle { .. }
            | TaskError::LinkCircle { .. }
            | TaskError::CannotSplit { .. }
            | TaskError::Shard(_) => Self::usage(error.to_string()),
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
                shard: None,
                retry: None,
            },
            Finished {
                task: TaskName::new("a", "test"),
                state: State::Skipped {
                    failed: TaskName::new("d", "test"),
                },
                time: None,
                reason: None,
                shard: None,
                retry: None,
            },
        ];
        let view = run_view(&finished, false);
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

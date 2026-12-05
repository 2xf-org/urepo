//! `urepo ci run <runner> <group>`: one job of the check workflow's matrix.

use std::path::PathBuf;

use serde::Serialize;

use crate::actions;
use crate::ci::ci_error::CiError;
use crate::ci::ci_tasks;
use crate::error::{Error, ExitStatus, Exits};
use crate::model::{PlatformScope, TaskAddress};
use crate::run::{RunObserver, TaskRunRequest, TaskRunView, TaskState};
use crate::session::Session;

/// The view of `urepo ci run`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CiRunView {
    /// The version of the view.
    pub v: u32,
    /// The runner label.
    pub runner: String,
    /// The group: the first segment of the name of each task's project.
    pub group: String,
    /// The run of the job's tasks; its outcome decides the exit status.
    pub run: TaskRunView,
    /// The file `GITHUB_STEP_SUMMARY` names, to which the table of the
    /// run's tasks was appended, when the variable is set.
    pub step_summary: Option<PathBuf>,
}

/// Runs the job of `runner` and `group`: every task of the group that
/// continuous integration runs on that label and that is still stale, with
/// what it waits for, whatever its group. It resolves again
/// rather than trusting `urepo ci jobs`, because another job may have
/// recorded what it needed since. In GitHub Actions, a machine of another
/// platform than its tasks are keyed for is refused, since the planner
/// would never find what it records. When `GITHUB_STEP_SUMMARY` is set, the
/// table of the run's tasks is appended to it.
///
/// # Errors
///
/// When no task of `group` runs on `runner`, this job of GitHub Actions is not on the
/// platform its tasks are keyed for, a key cannot be computed, the scheduler
/// cannot run, or the summary cannot be written.
///
/// # Panics
///
/// Never: every task of continuous integration is in the graph.
pub async fn run(
    session: &Session<'_>,
    runner: &str,
    group: &str,
    observer: &dyn RunObserver,
) -> Result<CiRunView, Error> {
    let sys = session.sys();
    let scheduler = session.scheduler().await?;
    let owned: Vec<TaskAddress> = ci_tasks::ci_tasks(scheduler.graph)
        .into_iter()
        .filter(|(_, placement)| placement.runner == runner && placement.group == group)
        .map(|(task, _)| task)
        .collect();
    if owned.is_empty() {
        return Err(CiError::UnknownJob {
            runner: runner.to_owned(),
            group: group.to_owned(),
        }
        .into());
    }
    for address in &owned {
        let task = scheduler
            .graph
            .task(address)
            .expect("a task of continuous integration is in the graph");
        if actions::running(sys)
            && task.platform != PlatformScope::Any
            && let Some(expected) = task.ci_platform()
            && expected != sys.platform()
        {
            return Err(CiError::WrongPlatform {
                task: address.clone(),
                expected: expected.to_string(),
                found: sys.platform().to_string(),
            }
            .into());
        }
    }
    let keys = ci_tasks::resolve(sys, scheduler, &owned).await?;
    let stale: Vec<TaskAddress> = owned
        .into_iter()
        .filter(|task| keys.get(task).is_some_and(ci_tasks::is_stale))
        .collect();
    let ran = scheduler
        .run(sys, &stale, &TaskRunRequest::default(), observer)
        .await?;
    let step_summary = actions::append_summary(sys, &summary(runner, group, &ran))?;
    Ok(CiRunView {
        v: 1,
        runner: runner.to_owned(),
        group: group.to_owned(),
        run: ran,
        step_summary,
    })
}

/// The run's tasks as a Markdown table, under a heading that names the
/// group and the runner.
fn summary(runner: &str, group: &str, run: &TaskRunView) -> String {
    let mut text = format!("### {group} on {runner}\n\n");
    if run.tasks.is_empty() {
        text.push_str("Every task is current.\n");
        return text;
    }
    text.push_str("| task | state | time |\n| --- | --- | --- |\n");
    for report in &run.tasks {
        let time = report
            .milliseconds
            .map(|milliseconds| format!("{:.1} s", milliseconds as f64 / 1000.0))
            .unwrap_or_default();
        let state = match report.state {
            TaskState::Failed | TaskState::Blocked => format!("**{}**", report.state),
            _ => report.state.to_string(),
        };
        text.push_str(&format!("| `{}` | {state} | {time} |\n", report.task));
    }
    text
}

/// 1 when a task of the job failed.
impl Exits for CiRunView {
    fn exit_status(&self) -> ExitStatus {
        self.run.outcome.exit_status()
    }
}

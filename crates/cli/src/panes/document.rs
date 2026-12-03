//! The document: everything the full-screen view shows at one moment.

use urepo_core::model::TaskAddress;
use urepo_core::release::ReleaseStatusView;
use urepo_core::run::{RunOutcome, TaskRunView, TaskState};

use crate::panes::TaskRow;
use crate::view::View;

/// What the views show right now. It holds the core's views as they are, the
/// task rows with their states, the lines each task wrote as the scheduler's
/// observer delivered them, and the release status, computing no state,
/// staleness, or gate of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Document {
    /// The tasks of the selection, as `urepo task list` orders them.
    pub(crate) tasks: Vec<TaskRow>,
    /// Whether a run this view started is going on.
    pub(crate) run: RunState,
    /// What went wrong reading the states or starting a run, as a sentence.
    pub(crate) problem: Option<String>,
    /// The lines of the release pane, computed once each time it changes.
    release_lines: Vec<String>,
}

/// The run the full-screen view started, if any.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RunState {
    /// No run was started, or the last one could not start.
    Idle,
    /// A run is going on.
    Running,
    /// The last run ended with this outcome, which sets the exit of `urepo run`.
    Finished {
        /// Whether a task failed or was blocked.
        outcome: RunOutcome,
    },
}

/// The release pane: loaded after the other two, since GitHub answers later.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ReleasePane {
    /// The release status is being read.
    Loading,
    /// The view `urepo --json release status` prints.
    Available {
        /// The release status of every project.
        status: ReleaseStatusView,
    },
    /// The release status cannot be read, for the reason the core gives,
    /// such as a missing token.
    Unavailable {
        /// What is missing or wrong, as a sentence.
        reason: String,
    },
}

impl Document {
    /// A document of `tasks`, with no run and the release status loading.
    pub(crate) fn new(tasks: Vec<TaskRow>) -> Self {
        Self {
            tasks,
            run: RunState::Idle,
            problem: None,
            release_lines: render_release_lines(&ReleasePane::Loading),
        }
    }

    /// Shows `pane` in the release pane.
    pub(crate) fn set_release(&mut self, pane: ReleasePane) {
        self.release_lines = render_release_lines(&pane);
    }

    /// Replaces the rows with `rows`, which were read fresh. A row keeps
    /// what its task wrote, whether it is running, and an in-process `failed`
    /// or `blocked` state and reason while the store still reports `stale`
    /// (for instance a blocked task or an uncached failure).
    pub(crate) fn reload(&mut self, rows: Vec<TaskRow>) {
        let old = std::mem::take(&mut self.tasks);
        self.tasks = rows;
        for row in &mut self.tasks {
            let Some(before) = old.iter().find(|before| before.address() == row.address()) else {
                continue;
            };
            row.running = before.running;
            row.output.clone_from(&before.output);
            if before.keep_failure
                && matches!(before.state(), TaskState::Failed | TaskState::Blocked)
                && row.state() == TaskState::Stale
            {
                row.status.state = before.state();
                row.status.reason = before.status.reason.clone();
                row.keep_failure = true;
            }
        }
    }

    /// The row of `task`.
    pub(crate) fn row_mut(&mut self, task: &TaskAddress) -> Option<&mut TaskRow> {
        self.tasks.iter_mut().find(|row| row.address() == task)
    }

    /// Whether a run is going on.
    pub(crate) const fn running(&self) -> bool {
        matches!(self.run, RunState::Running)
    }

    /// A run starts.
    pub(crate) fn begin_run(&mut self) {
        self.run = RunState::Running;
        self.problem = None;
    }

    /// The run ended with `ended`: a view, whose tasks settled, or the
    /// sentence that says why it could not run.
    pub(crate) fn end_run(&mut self, ended: Result<&TaskRunView, String>) {
        for row in &mut self.tasks {
            row.running = false;
        }
        match ended {
            Ok(view) => {
                self.run = RunState::Finished {
                    outcome: view.outcome,
                }
            }
            Err(problem) => {
                self.run = RunState::Idle;
                self.problem = Some(problem);
            }
        }
    }

    /// The cached lines of the release pane, as text: the table of
    /// `urepo release status`, or the one line that says why there is none.
    pub(crate) fn release_lines(&self) -> &[String] {
        &self.release_lines
    }
}

fn render_release_lines(pane: &ReleasePane) -> Vec<String> {
    match pane {
        ReleasePane::Loading => vec!["reading the release status".to_owned()],
        ReleasePane::Available { status } => status.text().lines().map(str::to_owned).collect(),
        ReleasePane::Unavailable { reason } => {
            vec![format!("release status is not available: {reason}")]
        }
    }
}

#[cfg(test)]
mod tests {
    use urepo_core::run::TaskState;

    use super::*;
    use crate::panes::fixture;

    #[test]
    fn a_release_status_that_cannot_be_read_says_why_and_a_loading_one_says_so() {
        let mut document = fixture::document();
        document.set_release(ReleasePane::Unavailable {
            reason: "github: no token: set GITHUB_TOKEN or GH_TOKEN".to_owned(),
        });
        assert_eq!(
            document.release_lines(),
            ["release status is not available: github: no token: set GITHUB_TOKEN or GH_TOKEN"]
        );
        document.set_release(ReleasePane::Loading);
        assert_eq!(document.release_lines(), ["reading the release status"]);
    }

    #[test]
    fn the_release_pane_reads_as_urepo_release_status_does() {
        let document = fixture::document();
        let text = fixture::release().text();
        assert_eq!(document.release_lines().join("\n"), text);
    }

    #[test]
    fn a_reload_keeps_an_in_run_failure_while_stale_and_recovers_when_current() {
        let mut document = fixture::document();
        let reason = urepo_core::run::Reason::Exited { status: Some(7) };
        document.tasks[1].status.state = TaskState::Failed;
        document.tasks[1].status.reason = reason.clone();
        document.tasks[1].keep_failure = true;
        document.tasks[1].output = vec!["boom".to_owned()];
        document.reload(vec![
            fixture::row("hub/api:build", TaskState::Stale),
            fixture::row("hub/api:test", TaskState::Stale),
        ]);
        assert_eq!(document.tasks[0].state(), TaskState::Stale);
        assert_eq!(document.tasks[1].state(), TaskState::Failed);
        assert_eq!(document.tasks[1].status.reason, reason);
        assert_eq!(document.tasks[1].output, ["boom"]);

        // Once the task succeeds externally, reload updates it to current.
        document.reload(vec![
            fixture::row("hub/api:build", TaskState::Current),
            fixture::row("hub/api:test", TaskState::Current),
        ]);
        assert_eq!(document.tasks[1].state(), TaskState::Current);
        assert!(!document.tasks[1].keep_failure);

        // A failure loaded from the store (not from an in-process run) clears
        // as soon as inputs change and the store reports stale.
        document.tasks[1].status.state = TaskState::Failed;
        document.tasks[1].keep_failure = false;
        document.reload(vec![
            fixture::row("hub/api:build", TaskState::Current),
            fixture::row("hub/api:test", TaskState::Stale),
        ]);
        assert_eq!(document.tasks[1].state(), TaskState::Stale);
    }

    #[test]
    fn a_run_that_cannot_start_leaves_a_problem_and_no_running_task() {
        let mut document = fixture::document();
        document.begin_run();
        document.tasks[0].running = true;
        document.end_run(Err("a tool is not installed".to_owned()));
        assert_eq!(document.run, RunState::Idle);
        assert_eq!(document.problem.as_deref(), Some("a tool is not installed"));
        assert!(!document.tasks[0].running);
    }
}

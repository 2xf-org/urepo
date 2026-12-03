//! The task scheduler: walks the task graph in dependency order and in
//! parallel, checking the store, running stale tasks, recording results, and
//! restoring cached outputs.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use urepo_sys::Sys;

use crate::error::Error;
use crate::extension::Registry;
use crate::graph::Graph;
use crate::key::Key;
use crate::model::{DryRun, Hash, Task, TaskAddress};
use crate::run::commands::ci_canary_view::CanaryCheck;
use crate::run::commands::task_run_view::{RunOutcome, TaskReport, TaskRunView};
use crate::run::commands::task_state::{Reason, TaskState};
use crate::run::keys::keying::{self, Keying};
use crate::run::run_observer::RunObserver;
use crate::run::survey;
use crate::run::task_run_request::{StoreUse, TaskRunRequest};
use crate::run::walk::Walk;
use crate::store::{Sharing, WorkspaceStore};
use crate::tool::Toolbox;

/// What the scheduler reads and writes: the graph, the extensions that
/// answer `inputs`, the tools of this machine, and the store.
///
/// A run looks keys up in the local store, then the remote prefixes, and
/// writes through [`WorkspaceStore`]. A dry run, `why` and `list` read only
/// the local records, so that they write nothing.
#[derive(Clone, Copy)]
pub struct Scheduler<'call> {
    /// The resolved workspace.
    pub(crate) graph: &'call Graph,
    /// The enabled extensions.
    pub(crate) registry: &'call Registry,
    /// The tools of this machine.
    pub(crate) tools: &'call Toolbox,
    /// The store of the workspace: local, and remote when it has one.
    pub(crate) store: &'call WorkspaceStore<'call>,
}

/// What a walk does with each task.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    /// Run what is stale, or everything when the store is ignored.
    Run(StoreUse),
    /// Run everything and compare each result with its record.
    Canary,
}

/// Where a task ended in a walk.
#[derive(Clone, Debug)]
pub(crate) struct Settled {
    pub(crate) state: TaskState,
    pub(crate) reason: Reason,
    pub(crate) key: Option<Key>,
    /// The hash of its outputs, when it ran or its record holds them.
    pub(crate) outputs: Option<Hash>,
    pub(crate) duration: Option<Duration>,
    pub(crate) local: bool,
    pub(crate) log: Option<String>,
    pub(crate) canary: Option<CanaryCheck>,
}

impl Settled {
    pub(crate) fn new(state: TaskState, reason: Reason) -> Self {
        Self {
            state,
            reason,
            key: None,
            outputs: None,
            duration: None,
            local: false,
            log: None,
            canary: None,
        }
    }
}

impl<'call> Scheduler<'call> {
    /// A scheduler over `graph`, `registry`, `tools` and `store`.
    #[must_use]
    pub const fn new(
        graph: &'call Graph,
        registry: &'call Registry,
        tools: &'call Toolbox,
        store: &'call WorkspaceStore<'call>,
    ) -> Self {
        Self {
            graph,
            registry,
            tools,
            store,
        }
    }

    /// The resolved workspace graph this scheduler runs over.
    #[must_use]
    pub const fn graph(&self) -> &'call Graph {
        self.graph
    }

    /// `urepo task run <task> [target]`: the tasks
    /// [`Graph::select_tasks`] selects in `folder`, with what they wait for.
    ///
    /// # Errors
    ///
    /// As [`Scheduler::run`], and when the selection names nothing.
    pub async fn task_run(
        &self,
        sys: &dyn Sys,
        task: &str,
        target: Option<&str>,
        folder: &Path,
        options: &TaskRunRequest,
        observer: &dyn RunObserver,
    ) -> Result<TaskRunView, Error> {
        let tasks = self.graph.select_tasks(task, target, folder)?;
        self.run(sys, &tasks, options, observer).await
    }

    /// Runs `tasks` and every task they wait for, each where it is stale,
    /// and reports every one of them.
    ///
    /// # Errors
    ///
    /// When a key cannot be computed (an extension fails, an input cannot be
    /// read), the store cannot be read or written, ports cannot be leased,
    /// or an output is tracked by git. A task that fails is a state of the
    /// view, not an error, and so is a task whose tool is not locked: it
    /// fails with [`Reason::ToolNotLocked`], what waits for it is blocked,
    /// and the rest of the run goes on. A locked tool that is not installed is
    /// installed before a task that needs it runs, and a task whose tool
    /// cannot be installed fails with [`Reason::ToolNotInstalled`].
    pub async fn run(
        &self,
        sys: &dyn Sys,
        tasks: &[TaskAddress],
        options: &TaskRunRequest,
        observer: &dyn RunObserver,
    ) -> Result<TaskRunView, Error> {
        let partial = !options.arguments.is_empty();
        let reports = if options.dry_run == DryRun::On {
            self.dry_run(sys, tasks, options).await?
        } else {
            let walked = self
                .walk(sys, tasks, options, Mode::Run(options.store), observer)
                .await?;
            walked
                .into_iter()
                .map(|(task, settled)| report(task, settled))
                .collect()
        };
        let failed = reports
            .iter()
            .any(|report| matches!(report.state, TaskState::Failed | TaskState::Blocked));
        Ok(TaskRunView {
            v: 1,
            dry_run: options.dry_run,
            partial,
            tasks: reports,
            outcome: if failed {
                RunOutcome::Failed
            } else {
                RunOutcome::Succeeded
            },
            remote_problems: self.remote_problems(),
        })
    }

    /// The errors of the remote store that lookups turned into misses, as
    /// views carry them.
    pub(crate) fn remote_problems(&self) -> Vec<String> {
        self.store
            .remote_problems()
            .iter()
            .map(ToString::to_string)
            .collect()
    }

    pub(crate) const fn keying(&self) -> Keying<'call> {
        Keying {
            graph: self.graph,
            registry: self.registry,
            toolbox: self.tools,
        }
    }

    /// What a run of `tasks` would do, without running or writing anything.
    async fn dry_run(
        &self,
        sys: &dyn Sys,
        tasks: &[TaskAddress],
        options: &TaskRunRequest,
    ) -> Result<Vec<TaskReport>, Error> {
        let plan = self.graph.task_order(tasks);
        let partial = partial_tasks(tasks, options);
        let surveyed = survey::survey(
            sys,
            self.keying(),
            self.store.local().records(),
            &plan,
            options.store,
            &partial,
        )
        .await?;
        Ok(plan
            .into_iter()
            .zip(surveyed)
            .map(|(task, surveyed)| {
                let key = surveyed.key();
                let local = self.graph.task(&task).is_some_and(stays_local);
                let (state, reason) = surveyed.into_state_and_reason();
                TaskReport {
                    task,
                    state,
                    reason,
                    key,
                    milliseconds: None,
                    local,
                    output: None,
                }
            })
            .collect())
    }

    /// Walks `tasks` and what they wait for, and returns each task with
    /// where it settled, each after the tasks it waits for.
    pub(crate) async fn walk(
        &self,
        sys: &dyn Sys,
        tasks: &[TaskAddress],
        options: &TaskRunRequest,
        mode: Mode,
        observer: &dyn RunObserver,
    ) -> Result<Vec<(TaskAddress, Settled)>, Error> {
        let platform = sys.platform();
        let walk = Walk {
            scheduler: *self,
            keying: self.keying(),
            sys,
            options,
            mode,
            observer,
            plan: self.graph.task_order(tasks),
            partial: partial_tasks(tasks, options),
            runner: format!("{platform}-{}cpu", sys.processors()),
            cache: Mutex::new(keying::pass(self.registry)),
        };
        let slots = walk.run().await?;
        Ok(walk.plan.into_iter().zip(slots).collect())
    }
}

/// The tasks that the arguments of `options` make partial: those named, not
/// those they wait for.
fn partial_tasks(tasks: &[TaskAddress], options: &TaskRunRequest) -> BTreeSet<TaskAddress> {
    if options.arguments.is_empty() {
        BTreeSet::new()
    } else {
        tasks.iter().cloned().collect()
    }
}

/// Whether a task's result stays on this machine.
pub(crate) fn stays_local(task: &Task) -> bool {
    Sharing::of(task) == Sharing::Private
}

/// The report of a settled task.
pub(crate) fn report(task: TaskAddress, settled: Settled) -> TaskReport {
    TaskReport {
        task,
        state: settled.state,
        reason: settled.reason,
        key: settled.key,
        milliseconds: settled
            .duration
            .map(|duration| u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)),
        local: settled.local,
        output: settled.log,
    }
}

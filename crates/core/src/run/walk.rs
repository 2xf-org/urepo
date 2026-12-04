//! One concurrent walk over a planned task graph: evaluating keys,
//! scheduling ready tasks onto processors, running commands, and settling
//! outcomes.

use std::collections::{BTreeMap, BTreeSet};
use std::mem;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use futures::StreamExt;
use futures::future::{self, Either};
use futures::stream::FuturesUnordered;
use urepo_sys::{BoxFuture, Sys};

use crate::error::{Error, ExitStatus, Fault};
use crate::git::Tracked;
use crate::key::{InputCache, Key};
use crate::model::{TaskAddress, VariableName};
use crate::run::commands::task_state::{Reason, TaskState};
use crate::run::execution::execution::{self, Commands, Ending, Execution};
use crate::run::execution::mask::Mask;
use crate::run::execution::task_variables::{self, Defined};
use crate::run::keys::keying::{Earlier, Keyable, Predecessor, TaskDocument};
use crate::run::keys::last_key::LastKey;
use crate::run::run_error::RunError;
use crate::run::run_observer::RunObserver;
use crate::run::scheduler::{self, Scheduler, Settled};
use crate::run::survey::{self, Freshness};
use crate::run::task_run_request::{FailurePolicy, TaskRunRequest};
use crate::stack;
use crate::store::{Archive, Finished, Record, Sharing, StoreError};

/// How many lines of a failed task's output its report keeps.
const TAIL_LINES: usize = 20;

/// A task's place in a walk.
enum Slot {
    /// Some task it waits for has not settled.
    Waiting,
    /// Its key is being computed and looked up.
    Evaluating,
    /// Its key has no record; it waits for processors.
    Ready(Box<Ready>),
    /// Its commands run with this many processors.
    Running {
        cpus: usize,
    },
    Settled(Box<Settled>),
}

/// A task that will run.
struct Ready {
    document: TaskDocument,
    reason: Reason,
}

/// What a future of the walk reports.
enum Event {
    Evaluated {
        index: usize,
        result: Result<Evaluation, Error>,
    },
    Executed {
        index: usize,
        document: Box<TaskDocument>,
        result: Result<Settled, Error>,
    },
}

/// A task whose key is known.
enum Evaluation {
    /// A record satisfied it, and its outputs are restored.
    Hit {
        document: Box<TaskDocument>,
        record: Box<Record>,
    },
    /// It will run.
    Miss(Box<Ready>),
    /// It cannot run: a tool it needs cannot be installed.
    Refused {
        document: Box<TaskDocument>,
        reason: Reason,
    },
}

/// One walk over a plan.
pub(crate) struct Walk<'call> {
    pub(crate) scheduler: Scheduler<'call>,
    pub(crate) sys: &'call dyn Sys,
    pub(crate) options: &'call TaskRunRequest,
    pub(crate) observer: &'call dyn RunObserver,
    pub(crate) plan: Vec<TaskAddress>,
    /// The tasks that arguments after `--` make partial.
    pub(crate) partial: BTreeSet<TaskAddress>,
    /// The identity of this machine class, such as `linux-x86_64-8cpu`.
    pub(crate) runner: String,
    /// Shared input tree and file hash cache, cleared whenever a task finishes
    /// executing or restores outputs on disk.
    pub(crate) cache: Mutex<InputCache>,
}

impl Walk<'_> {
    /// Clears the shared input cache after a task mutates the workspace.
    fn clear_cache(&self) {
        self.cache
            .lock()
            .expect("input cache lock is only held for non-panicking map operations")
            .clear();
    }

    /// Settles every task of the plan, or stops with [`RunError::Stopped`]
    /// when a signal arrives, dropping the futures of the running tasks,
    /// which stops their processes.
    pub(crate) async fn run(&self) -> Result<Vec<Settled>, Error> {
        let processors = self.sys.processors().max(1);
        let positions: BTreeMap<&TaskAddress, usize> = self
            .plan
            .iter()
            .enumerate()
            .map(|(index, address)| (address, index))
            .collect();
        let mut slots: Vec<Slot> = self.plan.iter().map(|_| Slot::Waiting).collect();
        let mut pending: FuturesUnordered<BoxFuture<'_, Event>> = FuturesUnordered::new();
        let mut free = processors;
        let mut running = 0_usize;
        let mut ports: Option<BTreeMap<VariableName, String>> = None;
        let mut stopped: Option<TaskAddress> = None;
        let mut signal = self.sys.signal();
        loop {
            self.evaluate_waiting(&positions, &mut slots, &mut pending, running == 0);
            // A task refused before starting settles here, and what waits for
            // it is blocked on the next pass.
            let mut refused = false;
            for (index, address) in self.plan.iter().enumerate() {
                if !matches!(slots[index], Slot::Ready(_)) {
                    continue;
                }
                let (_, task) = self.scheduler.keying().task(address);
                let cpus = usize::try_from(task.cpus)
                    .unwrap_or(usize::MAX)
                    .clamp(1, processors);
                if cpus > free {
                    continue;
                }
                let Slot::Ready(ready) = mem::replace(&mut slots[index], Slot::Waiting) else {
                    unreachable!("the slot was checked to be ready")
                };
                let key = ready.document.key();
                if let Err(reason) = self.confirmed(index) {
                    if self.settle_refused(
                        index,
                        key,
                        scheduler::stays_local(task),
                        reason,
                        &mut slots,
                    ) {
                        stopped = Some(self.plan[index].clone());
                        break;
                    }
                    refused = true;
                    continue;
                }
                if ports.is_none() {
                    ports = Some(stack::port_variables(self.scheduler.graph)?);
                }
                let defined = Defined {
                    cpus,
                    ports: ports.as_ref().expect("the ports were just assigned"),
                };
                let started = match self.execute(index, *ready, &defined) {
                    Ok(started) => started,
                    Err(error) => {
                        if self.settle_lost(index, Some(key), error, &mut slots)? {
                            stopped = Some(self.plan[index].clone());
                            break;
                        }
                        refused = true;
                        continue;
                    }
                };
                pending.push(Box::pin(started));
                slots[index] = Slot::Running { cpus };
                free -= cpus;
                running += 1;
            }
            if stopped.is_some() {
                break;
            }
            if refused {
                continue;
            }
            let event = match future::select(pending.next(), &mut signal).await {
                Either::Left((Some(event), _)) => event,
                Either::Left((None, _)) => break,
                Either::Right((signal, _)) => {
                    let running = self
                        .plan
                        .iter()
                        .zip(&slots)
                        .filter(|(_, slot)| matches!(slot, Slot::Running { .. }))
                        .map(|(address, _)| address.clone())
                        .collect();
                    return Err(RunError::Stopped { signal, running }.into());
                }
            };
            match event {
                Event::Evaluated { index, result } => match result {
                    Err(error) => {
                        if self.settle_lost(index, None, error, &mut slots)? {
                            stopped = Some(self.plan[index].clone());
                            break;
                        }
                    }
                    Ok(Evaluation::Hit { document, record }) => {
                        LastKey::of(&document).write(
                            self.sys,
                            &self.scheduler.graph.workspace().folder,
                            &self.plan[index],
                        );
                        let (_, task) = self.scheduler.keying().task(&self.plan[index]);
                        let settled = Settled {
                            key: Some(document.key()),
                            outputs: Some(record.outputs),
                            local: scheduler::stays_local(task),
                            ..Settled::new(TaskState::Current, Reason::Recorded)
                        };
                        self.observer.settled(&scheduler::report(
                            self.plan[index].clone(),
                            settled.clone(),
                        ));
                        slots[index] = Slot::Settled(Box::new(settled));
                    }
                    Ok(Evaluation::Miss(ready)) => slots[index] = Slot::Ready(ready),
                    Ok(Evaluation::Refused { document, reason }) => {
                        let (_, task) = self.scheduler.keying().task(&self.plan[index]);
                        if self.settle_refused(
                            index,
                            document.key(),
                            scheduler::stays_local(task),
                            reason,
                            &mut slots,
                        ) {
                            stopped = Some(self.plan[index].clone());
                            break;
                        }
                    }
                },
                Event::Executed {
                    index,
                    document,
                    result,
                } => {
                    if let Slot::Running { cpus } = slots[index] {
                        free += cpus;
                    }
                    running = running.saturating_sub(1);
                    self.clear_cache();
                    let settled = match result {
                        Ok(settled) => settled,
                        Err(error) => {
                            if self.settle_lost(index, Some(document.key()), error, &mut slots)? {
                                stopped = Some(self.plan[index].clone());
                                break;
                            }
                            continue;
                        }
                    };
                    LastKey::of(&document).write(
                        self.sys,
                        &self.scheduler.graph.workspace().folder,
                        &self.plan[index],
                    );
                    let failed = settled.state == TaskState::Failed;
                    self.observer.settled(&scheduler::report(
                        self.plan[index].clone(),
                        settled.clone(),
                    ));
                    slots[index] = Slot::Settled(Box::new(settled));
                    if failed && self.options.failure == FailurePolicy::Stop {
                        stopped = Some(self.plan[index].clone());
                        break;
                    }
                }
            }
        }
        drop(pending);
        let mut settled = Vec::with_capacity(slots.len());
        for (index, slot) in slots.into_iter().enumerate() {
            settled.push(match slot {
                Slot::Settled(settled) => *settled,
                Slot::Waiting | Slot::Evaluating | Slot::Ready(_) | Slot::Running { .. } => {
                    let by = stopped
                        .clone()
                        .expect("only --fail-fast leaves a task unsettled");
                    let settled = Settled::new(TaskState::Blocked, Reason::Stopped { by });
                    self.observer.settled(&scheduler::report(
                        self.plan[index].clone(),
                        settled.clone(),
                    ));
                    settled
                }
            });
        }
        Ok(settled)
    }

    /// Settles a task that failed before starting, returning whether `--fail-fast` stops the walk.
    fn settle_refused(
        &self,
        index: usize,
        key: Key,
        local: bool,
        reason: Reason,
        slots: &mut [Slot],
    ) -> bool {
        let settled = Settled {
            key: Some(key),
            local,
            ..Settled::new(TaskState::Failed, reason)
        };
        self.observer.settled(&scheduler::report(
            self.plan[index].clone(),
            settled.clone(),
        ));
        slots[index] = Slot::Settled(Box::new(settled));
        self.options.failure == FailurePolicy::Stop
    }

    /// Fails the task at `index` with `error`, a failure of the world that
    /// stopped urepo from keying, restoring, running or recording it, and
    /// returns whether the run stops there. The tasks that wait for it are
    /// blocked; the others go on. An error of the configuration, which no
    /// task can get past, ends the run instead.
    fn settle_lost(
        &self,
        index: usize,
        key: Option<Key>,
        error: Error,
        slots: &mut [Slot],
    ) -> Result<bool, Error> {
        if error.exit_status() != ExitStatus::Failed {
            return Err(error);
        }
        let (_, task) = self.scheduler.keying().task(&self.plan[index]);
        let settled = Settled {
            key,
            local: scheduler::stays_local(task),
            ..Settled::new(
                TaskState::Failed,
                Reason::Lost {
                    reason: error.to_string(),
                },
            )
        };
        self.observer.settled(&scheduler::report(
            self.plan[index].clone(),
            settled.clone(),
        ));
        slots[index] = Slot::Settled(Box::new(settled));
        Ok(self.options.failure == FailurePolicy::Stop)
    }

    /// Settles or starts evaluating every waiting task whose predecessors
    /// have all settled, until none changes: a task that waits for a failed
    /// one is blocked, one that waits for a task not applicable here is not
    /// applicable either, and one whose tool is not locked fails, since its
    /// key cannot be computed.
    fn evaluate_waiting<'walk>(
        &'walk self,
        positions: &BTreeMap<&TaskAddress, usize>,
        slots: &mut [Slot],
        pending: &mut FuturesUnordered<BoxFuture<'walk, Event>>,
        quiescent: bool,
    ) {
        let keying = self.scheduler.keying();
        let mut changed = true;
        while changed {
            changed = false;
            for (index, address) in self.plan.iter().enumerate() {
                if !matches!(slots[index], Slot::Waiting) {
                    continue;
                }
                let predecessors = self
                    .scheduler
                    .graph
                    .predecessors(address)
                    .expect("a planned task is in the graph");
                let mut earlier: Vec<(&TaskAddress, &Settled)> = Vec::new();
                for first in predecessors {
                    match &slots[positions[first]] {
                        Slot::Settled(settled) => earlier.push((first, settled.as_ref())),
                        Slot::Waiting
                        | Slot::Evaluating
                        | Slot::Ready(_)
                        | Slot::Running { .. } => break,
                    }
                }
                if earlier.len() < predecessors.len() {
                    continue;
                }
                changed = true;
                let blocked = earlier.iter().find_map(|(first, settled)| {
                    match (&settled.state, &settled.reason) {
                        (TaskState::Failed, _) => Some((*first).clone()),
                        (TaskState::Blocked, Reason::Blocked { by }) => Some(by.clone()),
                        (TaskState::Blocked, _) => Some((*first).clone()),
                        _ => None,
                    }
                });
                let settled = if let Some(by) = blocked {
                    Settled::new(TaskState::Blocked, Reason::Blocked { by })
                } else {
                    let keyable = keying.keyable(address, |first| {
                        let Slot::Settled(settled) = &slots[positions[first]] else {
                            unreachable!("a task is keyed once its predecessors settled");
                        };
                        Predecessor {
                            not_applicable: settled.state == TaskState::NotApplicable,
                            key: settled.key,
                            outputs: settled.outputs,
                        }
                    });
                    match keyable {
                        Keyable::Ready(earlier) => {
                            pending.push(Box::pin(self.evaluate(index, earlier, quiescent)));
                            slots[index] = Slot::Evaluating;
                            continue;
                        }
                        Keyable::Waiting { .. } => {
                            unreachable!(
                                "a settled task that is not blocked has its key and outputs"
                            )
                        }
                        Keyable::NotApplicable { reason } => {
                            Settled::new(TaskState::NotApplicable, reason)
                        }
                        Keyable::KeyUnknown { reason } => Settled::new(TaskState::Failed, reason),
                    }
                };
                self.observer
                    .settled(&scheduler::report(address.clone(), settled.clone()));
                slots[index] = Slot::Settled(Box::new(settled));
            }
        }
    }

    /// Computes the key of the task at `index` and looks it up.
    async fn evaluate(&self, index: usize, earlier: Earlier, quiescent: bool) -> Event {
        let result = self.lookup(index, earlier, quiescent).await;
        Event::Evaluated { index, result }
    }

    async fn lookup(
        &self,
        index: usize,
        earlier: Earlier,
        quiescent: bool,
    ) -> Result<Evaluation, Error> {
        let address = &self.plan[index];
        let keying = self.scheduler.keying();
        let (project, task) = keying.task(address);
        let fresh = Mutex::default();
        let cache = if quiescent { &self.cache } else { &fresh };
        let document = keying.document(self.sys, address, earlier, cache).await?;
        let key = document.key();
        let store = self.scheduler.store;
        let partial = self.partial.contains(address);
        let use_store = self.options.store;
        let sharing = Sharing::of(task);
        let missing = document.missing_on_disk(self.sys, &self.scheduler.graph.workspace().folder);
        let reason = match survey::freshness(
            task,
            partial,
            use_store,
            missing,
            store.lookup_for(&key, sharing),
        )
        .await?
        {
            Freshness::Current(record) => {
                if !task.outputs.is_empty() {
                    let restored = store
                        .restore(&record, &self.folder(&project.folder))
                        .await?;
                    if !restored.written.is_empty() {
                        self.clear_cache();
                    }
                }
                return Ok(Evaluation::Hit {
                    document: Box::new(document),
                    record: Box::new(record),
                });
            }
            Freshness::Stale(reason) => reason,
        };
        if let Err(error) = self.scheduler.tools.install(self.sys, project).await {
            return Ok(Evaluation::Refused {
                document: Box::new(document),
                reason: Reason::ToolNotInstalled {
                    error: error.to_string(),
                },
            });
        }
        Ok(Evaluation::Miss(Box::new(Ready { document, reason })))
    }

    /// Asks for the confirmation of the task at `index`, when it has one.
    fn confirmed(&self, index: usize) -> Result<(), Reason> {
        let address = &self.plan[index];
        let (_, task) = self.scheduler.keying().task(address);
        let Some(text) = &task.confirm else {
            return Ok(());
        };
        self.options
            .confirmation
            .ask(self.sys, || self.observer.confirm(address, text))
    }

    /// Starts the commands of the ready task at `index`.
    fn execute(
        &self,
        index: usize,
        ready: Ready,
        defined: &Defined<'_>,
    ) -> Result<impl Future<Output = Event> + Send + '_, Error> {
        let address = &self.plan[index];
        let (project, task) = self.scheduler.keying().task(address);
        let workspace = self.scheduler.graph.workspace();
        let variables = task_variables::variables(
            self.sys,
            self.scheduler.tools,
            workspace,
            project,
            task,
            defined,
        )?;
        let mask = Mask::new(
            task.secrets
                .iter()
                .filter_map(|name| self.sys.variable(name.as_str())),
        );
        Ok(async move {
            let Ready { document, reason } = ready;
            let key = document.key();
            self.observer.started(address, &key);
            let result = self
                .finish(index, &document, reason, &variables, &mask)
                .await;
            Event::Executed {
                index,
                document: Box::new(document),
                result,
            }
        })
    }

    /// Runs the task at `index`, records its result, and settles it.
    async fn finish(
        &self,
        index: usize,
        document: &TaskDocument,
        reason: Reason,
        variables: &BTreeMap<String, String>,
        mask: &Mask,
    ) -> Result<Settled, Error> {
        let address = &self.plan[index];
        let (project, task) = self.scheduler.keying().task(address);
        let folder = self.folder(&project.folder);
        let partial = self.partial.contains(address);
        let mut commands = task.run.clone();
        if partial && let Some(last) = commands.last_mut() {
            *last = execution::with_arguments(last, &self.options.arguments);
        }
        let execution = execution::execute(
            self.sys,
            &Commands {
                task: address,
                commands: &commands,
                folder: &folder,
                variables,
                mask,
            },
            self.observer,
        )
        .await;
        let key = document.key();
        let store = self.scheduler.store;
        let finished = Finished {
            key,
            task: address,
            log: &execution.log,
            duration: execution.duration,
            runner: &self.runner,
            finished: self.sys.wall(),
        };
        let mut settled = Settled {
            key: Some(key),
            duration: Some(execution.duration),
            local: scheduler::stays_local(task),
            ..Settled::new(TaskState::Ran, reason)
        };
        let status = match &execution.ending {
            Ending::Succeeded => None,
            Ending::Exited(status) => Some(*status),
            Ending::Lost(_) => Some(None),
        };
        if let Some(status) = status {
            settled.state = TaskState::Failed;
            settled.log = Some(tail(&execution));
            settled.reason = match execution.ending {
                Ending::Lost(reason) => Reason::Lost { reason },
                Ending::Succeeded | Ending::Exited(_) => Reason::Exited { status },
            };
            if !partial {
                store.record_failure(&finished, status).await?;
            }
            return Ok(settled);
        }
        if task.outputs.is_empty() && !task.cache {
            return Ok(settled);
        }
        let tracked = if task.cache && !task.outputs.is_empty() {
            Tracked::ask_git(self.sys, &folder)
                .await
                .map_err(|error| StoreError::tracked(&folder, error))?
        } else {
            Tracked::default()
        };
        let archive = Archive::pack(self.sys, &folder, &task.outputs, &tracked)?;
        settled.outputs = Some(archive.hash());
        if !task.cache || partial {
            return Ok(settled);
        }
        store
            .record_success(&finished, &archive, Sharing::of(task))
            .await?;
        Ok(settled)
    }

    /// The absolute folder of a project.
    fn folder(&self, project: &Path) -> PathBuf {
        self.scheduler.graph.workspace().folder.join(project)
    }
}

/// The last lines of a task's output.
fn tail(execution: &Execution) -> String {
    let text = String::from_utf8_lossy(&execution.log);
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(TAIL_LINES);
    lines[start..].join("\n")
}

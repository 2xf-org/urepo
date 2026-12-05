//! Runs tasks in order, and skips what is cached.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};

use futures::StreamExt;
use futures::future::{self, Either};
use futures::stream::FuturesUnordered;
use urepo_api::{
    Config, ExtensionError, FoundLink, FoundProject, History, Key, Keys, Language, Listing, Port,
    Ports, Project, Reason, Restore, Results, Shard, ShardAnswer, ShardQuestion, Task, TaskName,
    TaskNow, TaskOutcome, TaskResult, Tasks, TasksError, Tools,
};
use urepo_sys::{BoxFuture, Sys};

use crate::files;
use crate::hash;
use crate::links::{self, ByName};
use crate::output::{self, Against};
use crate::task::command;
use crate::task::run::error::TaskError;
use crate::task::run::install::{Installs, Refused};
use crate::task::run::lock::{Held, Locks};
use crate::task::run::order::{self, Order};
use crate::task::run::outcome::{Finished, Planned, Row, State};
use crate::task::run::process::{self, Ended, Logs};
use crate::task::run::units::{self, Unit};
use crate::task::variables::{self, Asked, SHARD};

/// What a person asks of a run, beside its tasks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// `--all`: run cached tasks too.
    pub all: bool,
    /// The words after `--`, for the command of each task that was named.
    pub passed: Vec<String>,
}

/// The parts of the core that a run asks, each through its seam.
#[derive(Clone, Copy)]
pub struct Parts<'parts> {
    /// What each task reads, its key, and why it runs again.
    pub keys: &'parts dyn Keys,
    /// The results of tasks that passed.
    pub results: &'parts dyn Results,
    /// The programs that each task gets.
    pub tools: &'parts dyn Tools,
    /// The ports of this worktree.
    pub ports: &'parts dyn Ports,
    /// The files of the checkout at each moment.
    pub history: &'parts dyn History,
    /// The languages, which say how a task runs one shard.
    pub languages: &'parts [Box<dyn Language>],
}

/// Runs the tasks of the projects of one repository.
pub struct Runner<'runner> {
    sys: &'runner dyn Sys,
    root: PathBuf,
    config: &'runner Config,
    all: &'runner [Project],
    projects: ByName<'runner>,
    folders: Vec<&'runner str>,
    tracked: &'runner [String],
    parts: Parts<'runner>,
    cached: BTreeSet<TaskName>,
    checks: BTreeSet<TaskName>,
    locks: Locks<'runner>,
    logs: Logs<'runner>,
}

/// What one run asks of each of its units.
struct Asking<'asking, 'installs> {
    options: &'asking Options,
    order: &'asking Order,
    selected: &'asking BTreeSet<TaskName>,
    ports: &'asking [Port],
    installs: &'asking Installs<'installs>,
    /// The commands of each shard, as the language of its project gives
    /// them.
    shards: &'asking BTreeMap<Row, Vec<String>>,
}

/// A row that will run, with its key and why it runs.
struct Due<'due> {
    row: Row,
    key: Key,
    reason: Reason,
    /// The files of its outputs before it runs, when it is cached.
    before: Option<Listing>,
    held: Option<Held<'due>>,
}

/// How a row of a unit ended, with its key when it has one.
struct Done {
    finished: Finished,
    key: Option<String>,
}

impl<'runner> Runner<'runner> {
    /// A runner for the repository at `root`, with the projects that it
    /// holds, the files that git tracks in it, and the parts that it asks.
    /// It keeps its locks and the logs of its tasks below `home`.
    #[must_use]
    pub fn new(
        sys: &'runner dyn Sys,
        root: &Path,
        home: &Path,
        config: &'runner Config,
        projects: &'runner [Project],
        tracked: &'runner [String],
        parts: Parts<'runner>,
    ) -> Self {
        let all = projects;
        let folders = projects
            .iter()
            .map(|project| project.path.as_str())
            .collect();
        let projects = links::by_name(projects);
        let checks: Vec<TaskName> = projects
            .values()
            .flat_map(|project| {
                config
                    .check
                    .iter()
                    .filter(|task| project.task(task).is_some())
                    .map(|task| TaskName::new(&project.name, task))
            })
            .collect();
        let mut cached = order::closure(&projects, checks.clone());
        let checks: BTreeSet<TaskName> = checks.into_iter().collect();
        for project in projects.values() {
            for task in &project.tasks {
                if !task.outputs.is_empty() {
                    cached.insert(TaskName::new(&project.name, &task.name));
                }
            }
        }
        Self {
            sys,
            root: root.to_path_buf(),
            config,
            all,
            projects,
            folders,
            tracked,
            parts,
            cached,
            checks,
            locks: Locks::new(sys, home, root),
            logs: Logs::new(sys, home, root),
        }
    }

    /// Whether urepo caches `task`: a check task, a task that a check task
    /// waits for, or a task with `outputs`.
    pub(crate) fn caches(&self, task: &TaskName) -> bool {
        self.cached.contains(task)
    }

    /// What a person should know about the cache after a run, each as one
    /// line.
    #[must_use]
    pub fn warnings(&self) -> Vec<String> {
        self.parts.results.warnings()
    }

    /// The log of the last run of `row`, such as `a:test`.
    #[must_use]
    pub fn log(&self, row: &Row) -> PathBuf {
        self.logs.path(&row.to_string())
    }

    /// What a run of `selected` with `options` would do: for each row, of
    /// each task and of each task that it waits for, whether it is cached,
    /// or why it would run. It keys and orders the rows as [`run`](Self::run)
    /// does, with `--all`, the words after `--`, and `UREPO_SHARD`. A task
    /// with `shards` has one row for each shard. The rows that would run
    /// come first, in the order of the run, then the cached rows by name.
    ///
    /// # Errors
    ///
    /// When the tasks cannot be ordered, when `UREPO_SHARD` is not a shard,
    /// or when a part of the core that the run asks does not answer.
    pub async fn plan(
        &self,
        selected: &[TaskName],
        options: &Options,
    ) -> Result<Vec<Planned>, TaskError> {
        let layout = self.layout(selected, options)?;
        let files = self.parts.history.files().await?;
        let mut keys: BTreeMap<Row, String> = BTreeMap::new();
        let mut planned = Vec::new();
        for row in layout.units.iter().flat_map(|unit| &unit.rows) {
            let waits = waits_of(&self.projects, &layout.order, &keys, &row.task);
            let key = self
                .parts
                .keys
                .key(TaskNow {
                    task: &row.task,
                    shard: row.shard,
                    passed: passed_to(&layout.named, options, &row.task),
                    waits: &waits,
                    files: &files,
                    planned: true,
                })
                .await?;
            let reason = match self.restore(row, &key, false).await? {
                Restore::Done if options.all => Some(Reason::All),
                Restore::Done => None,
                Restore::Blocked { path } => Some(Reason::Foreign(path)),
                Restore::Missing => Some(self.why(row, &key).await),
            };
            keys.insert(row.clone(), key.key);
            let fails = match self.shard(row).await {
                Err(error @ TaskError::CannotSplit { .. }) => Some(error.to_string()),
                Err(error) => return Err(error),
                Ok(_) => None,
            };
            let fails = match fails {
                Some(fails) => Some(fails),
                None => self.output_problem(&row.task)?,
            };
            planned.push(Planned {
                workspace: self.project_of(&row.task)?.workspace.path.clone(),
                task: row.task.clone(),
                shard: row.shard,
                reason: if fails.is_some() { None } else { reason },
                fails,
            });
        }
        let (mut shown, mut cached): (Vec<Planned>, Vec<Planned>) = planned
            .into_iter()
            .partition(|planned| planned.reason.is_some() || planned.fails.is_some());
        cached.sort_by(|left, right| (&left.task, left.shard).cmp(&(&right.task, right.shard)));
        shown.append(&mut cached);
        Ok(shown)
    }

    /// The order and the units of a run of `selected` with `options`, and
    /// the tasks that get the words after `--`.
    fn layout(&self, selected: &[TaskName], options: &Options) -> Result<Layout, TaskError> {
        let only = match self.sys.variable(SHARD).filter(|shard| !shard.is_empty()) {
            Some(shard) => Some(shard.parse::<Shard>()?),
            None => None,
        };
        let order = order::order(&self.projects, selected)?;
        let named: BTreeSet<TaskName> = selected.iter().cloned().collect();
        let alone = if options.passed.is_empty() {
            BTreeSet::new()
        } else {
            named.clone()
        };
        let units = units::units(&self.projects, &order, only, &named, &alone);
        Ok(Layout {
            order,
            units,
            named: alone,
        })
    }

    /// Runs `selected` and each task that they wait for.
    ///
    /// A task is keyed when each task that it waits for has ended, from what
    /// it reads at that moment. A cached task is not run, and its outputs
    /// are put back, unless they hold a file that urepo did not put there:
    /// then the task runs. A task that waits for a task that failed is
    /// skipped. Before a task runs, the dependencies of the workspace of its
    /// project, and of each project that it needs, are installed, when what
    /// they come from changed. A task fails before it runs, and after it
    /// ran, when a symbolic link is on the way to an output, or when an
    /// output holds a file that git tracks. The result of a task that passed
    /// is kept only when what it reads is the same at its end as at its
    /// start.
    ///
    /// A task with `shards` runs each shard as its own row, with the shard
    /// in `UREPO_SHARD`. When `UREPO_SHARD` of urepo itself names a shard,
    /// such as in a CI job, only that shard of each named task runs, after
    /// every shard of each task that it waits for. A run of a task waits
    /// while another run of this checkout runs it. The first signal to stop
    /// stops every task with its processes, keeps nothing of them, and ends
    /// the run.
    ///
    /// The rows of one process for several projects end each with its own
    /// state, as the language reads the output. A row that waits for a row
    /// of the same process that failed is skipped, and keeps nothing.
    ///
    /// The result lists the rows that ran, failed, or were skipped, in the
    /// order of the run, then the cached rows by name.
    ///
    /// # Errors
    ///
    /// When the tasks cannot be ordered, when `UREPO_SHARD` is not a shard,
    /// when a part of the core that the run asks does not answer, and when a
    /// signal stopped the run.
    pub async fn run(
        &self,
        selected: &[TaskName],
        options: &Options,
    ) -> Result<Vec<Finished>, TaskError> {
        let layout = self.layout(selected, options)?;
        let work = Box::pin(self.run_rows(layout, options));
        let stop = Box::pin(async {
            match future::select(Box::pin(self.sys.signal()), Box::pin(self.locks.beat())).await {
                Either::Left((signal, _)) => signal,
                Either::Right(((), signal)) => signal.await,
            }
        });
        match future::select(work, stop).await {
            Either::Left((finished, _)) => finished,
            Either::Right((signal, _)) => Err(TaskError::Stopped(signal)),
        }
    }

    async fn run_rows(
        &self,
        layout: Layout,
        options: &Options,
    ) -> Result<Vec<Finished>, TaskError> {
        let Layout {
            order,
            units,
            named,
        } = layout;
        let mut shards = BTreeMap::new();
        for row in units.iter().flat_map(|unit| &unit.rows) {
            if let Some(lines) = self.shard(row).await? {
                shards.insert(row.clone(), lines);
            }
        }
        let ports = self.parts.ports.ports(self.all).await?;
        let installs = Installs::new();
        let asking = Asking {
            options,
            order: &order,
            selected: &named,
            ports: &ports,
            installs: &installs,
            shards: &shards,
        };
        let mut finished = self.schedule(&units, &asking).await;
        let rows: Vec<Row> = units
            .iter()
            .flat_map(|unit| unit.rows.iter().cloned())
            .collect();
        let (mut shown, mut cached): (Vec<Finished>, Vec<Finished>) = rows
            .iter()
            .filter_map(|row| finished.remove(row))
            .partition(|finished| finished.state != State::Cached);
        cached.sort_by_key(Finished::row);
        shown.append(&mut cached);
        Ok(shown)
    }

    /// Runs `units`, each when the units that it waits for ended, at most
    /// as many at a time as the machine has processors, and says how each
    /// row ended.
    async fn schedule<'installs>(
        &'installs self,
        units: &[Unit],
        asking: &Asking<'_, 'installs>,
    ) -> BTreeMap<Row, Finished> {
        let order = asking.order;
        let limit = self.sys.processors().max(1);
        let mut waiting: Vec<usize> = units.iter().map(|unit| unit.waits.len()).collect();
        let mut dependents: Vec<Vec<usize>> = vec![Vec::new(); units.len()];
        for (index, unit) in units.iter().enumerate() {
            for wait in &unit.waits {
                dependents[*wait].push(index);
            }
        }
        let mut ready: VecDeque<usize> = (0..units.len())
            .filter(|index| waiting[*index] == 0)
            .collect();
        let mut finished: BTreeMap<Row, Finished> = BTreeMap::new();
        let mut keys: BTreeMap<Row, String> = BTreeMap::new();
        let mut running: FuturesUnordered<BoxFuture<'_, (usize, Vec<Done>)>> =
            FuturesUnordered::new();
        loop {
            while let Some(index) = ready.pop_front() {
                let unit = &units[index];
                let (skipped, rows) = self.skipped(order, unit, &finished);
                if rows.is_empty() || running.len() < limit {
                    for done in skipped {
                        finished.insert(done.row(), done);
                    }
                    if rows.is_empty() {
                        unblock(index, &dependents, &mut waiting, &mut ready);
                        continue;
                    }
                    let keys = keys.clone();
                    running.push(Box::pin(async move {
                        (index, self.unit(rows, keys, asking).await)
                    }));
                } else {
                    ready.push_front(index);
                    break;
                }
            }
            let Some((index, done)) = running.next().await else {
                break;
            };
            for done in done {
                let row = done.finished.row();
                if let Some(key) = done.key {
                    keys.insert(row.clone(), key);
                }
                finished.insert(row, done.finished);
            }
            unblock(index, &dependents, &mut waiting, &mut ready);
        }
        finished
    }

    /// The rows of `unit` that are skipped, because their project needs a
    /// project whose manifest cannot be read, or because a task that they
    /// wait for failed, and the rows that are not.
    fn skipped(
        &self,
        order: &Order,
        unit: &Unit,
        finished: &BTreeMap<Row, Finished>,
    ) -> (Vec<Finished>, Vec<Row>) {
        let mut skipped = Vec::new();
        let mut rows = Vec::new();
        for row in &unit.rows {
            let failed = self.unreadable_need(&row.task).or_else(|| {
                order.waits[&row.task].iter().find_map(|wait| {
                    finished
                        .values()
                        .filter(|done| &done.task == wait)
                        .find_map(|done| done.state.failure(&done.task))
                })
            });
            match failed {
                Some(failed) => {
                    skipped.push(Finished::quiet(row.clone(), State::Skipped { failed }))
                }
                None => rows.push(row.clone()),
            }
        }
        (skipped, rows)
    }

    /// Runs the rows of one unit: each is cached, fails before it runs, or
    /// runs, with the others of the unit in one process. Each row is keyed
    /// in order, after the rows of the unit that it waits for, with `keys`
    /// of the rows that ended before the unit.
    async fn unit<'installs>(
        &'installs self,
        rows: Vec<Row>,
        keys: BTreeMap<Row, String>,
        asking: &Asking<'_, 'installs>,
    ) -> Vec<Done> {
        let Keyed {
            mut done,
            due,
            waits,
        } = self.keyed(rows, keys, asking).await;
        let mut ready = Vec::new();
        for found in due {
            match self.install(&found, asking).await {
                Ok(()) => ready.push(found),
                Err(refused) => done.push(refused),
            }
        }
        if ready.is_empty() {
            return done;
        }
        for found in &mut ready {
            if self.caches(&found.row.task)
                && let Ok(result) = self.result(&found.row.task, &found.key.key)
            {
                found.before = self.parts.results.list(&result).await;
            }
        }
        let services = self.services(&ready).await;
        if let Some(error) = services.as_ref().err() {
            for found in ready {
                let reason = Some(found.reason.clone());
                done.push(failed(found.row, error.clone(), reason));
            }
            return done;
        }
        let ended = self.start(&ready, asking).await;
        if services.is_ok_and(|started| started)
            && self.sys.variable("CI").is_some_and(|ci| !ci.is_empty())
        {
            // The services of a job end with it; a failure to stop them
            // fails no task.
            let _ = self.parts.ports.down().await;
        }
        let failing = self.failing(&ready, &ended);
        for found in ready {
            if let Some(failed) = failed_wait(asking.order, &found.row.task, &done) {
                self.logs.keep(&found.row.to_string(), &ended.output);
                done.push(Done {
                    finished: Finished::quiet(found.row, State::Skipped { failed }),
                    key: None,
                });
                continue;
            }
            let passed = !failing.contains(&found.row);
            done.push(self.ended(found, &ended, passed, &waits, asking).await);
        }
        done
    }

    /// Keys `rows` of one unit in order, each after the rows of the unit
    /// that it waits for, from `keys` of the rows that ended before the
    /// unit: each row is cached, skipped, failed before it runs, or due.
    async fn keyed<'installs>(
        &'installs self,
        rows: Vec<Row>,
        mut keys: BTreeMap<Row, String>,
        asking: &Asking<'_, 'installs>,
    ) -> Keyed<'installs> {
        let mut done = Vec::new();
        let mut due = Vec::new();
        let mut waits: BTreeMap<Row, BTreeMap<TaskName, String>> = BTreeMap::new();
        for row in rows {
            let row_waits = waits_of(&self.projects, asking.order, &keys, &row.task);
            if let Some(failed) = failed_wait(asking.order, &row.task, &done) {
                done.push(Done {
                    finished: Finished::quiet(row, State::Skipped { failed }),
                    key: None,
                });
                continue;
            }
            if let Some(output) = self
                .output_problem(&row.task)
                .unwrap_or_else(|error| Some(error.to_string()))
            {
                // The failure says what holds the task, so the row has no reason.
                done.push(failed(row, output, None));
                continue;
            }
            let held = if self.caches(&row.task) {
                self.locks.take(&row.to_string()).await
            } else {
                None
            };
            match self.due(row.clone(), &row_waits, asking, held).await {
                Ok(Either::Left(cached)) => {
                    if let Some(key) = &cached.key {
                        keys.insert(row.clone(), key.clone());
                    }
                    done.push(cached);
                }
                Ok(Either::Right(found)) => {
                    keys.insert(row.clone(), found.key.key.clone());
                    due.push(found);
                }
                Err(error) => done.push(failed(row.clone(), error.to_string(), None)),
            }
            waits.insert(row, row_waits);
        }
        Keyed { done, due, waits }
    }

    /// The rows of `due` that failed, after their one process `ended`.
    /// When the process failed for several projects, the language says
    /// which of them failed from its output. When it cannot tell, each row
    /// failed.
    fn failing(&self, due: &[Due<'_>], ended: &Ended) -> BTreeSet<Row> {
        let every = || due.iter().map(|found| found.row.clone()).collect();
        if ended.passed {
            return BTreeSet::new();
        }
        if due.len() < 2 {
            return every();
        }
        let mut failing = BTreeSet::new();
        for found in due {
            let Some(marker) = self
                .task(&found.row.task)
                .ok()
                .and_then(|(_, task)| task.together.as_ref())
                .and_then(|together| together.failed.as_deref())
            else {
                return every();
            };
            if ended
                .output
                .lines()
                .any(|line| line.trim_start().starts_with(marker))
            {
                failing.insert(found.row.clone());
            }
        }
        if failing.is_empty() { every() } else { failing }
    }

    /// Starts the services of the project of each of `due` whose task has
    /// `services = true`, and waits until they are ready. It says whether
    /// it started any, or why they did not start.
    async fn services(&self, due: &[Due<'_>]) -> Result<bool, String> {
        let mut started = false;
        for found in due {
            let Ok((project, task)) = self.task(&found.row.task) else {
                continue;
            };
            if task.services {
                self.parts
                    .ports
                    .up(&project.name)
                    .await
                    .map_err(|error| error.to_string())?;
                started = true;
            }
        }
        Ok(started)
    }

    /// The key of `row` now, and whether it is cached: its outputs are put
    /// back, unless `--all` asks to run it. When it is not cached, why it
    /// runs.
    async fn due<'held>(
        &self,
        row: Row,
        waits: &BTreeMap<TaskName, String>,
        asking: &Asking<'_, '_>,
        held: Option<Held<'held>>,
    ) -> Result<Either<Done, Due<'held>>, TaskError> {
        let key = self.key(&row, waits, asking).await?;
        let reason = if !self.caches(&row.task) {
            Reason::Always
        } else {
            match self.restore(&row, &key, !asking.options.all).await? {
                Restore::Done if asking.options.all => Reason::All,
                Restore::Done => {
                    self.parts
                        .results
                        .set_last(&last_name(&row, true), &key.inputs)
                        .await;
                    return Ok(Either::Left(Done {
                        finished: Finished::quiet(row, State::Cached),
                        key: Some(key.key),
                    }));
                }
                Restore::Blocked { path } => Reason::Foreign(path),
                Restore::Missing => self.why(&row, &key).await,
            }
        };
        Ok(Either::Right(Due {
            row,
            key,
            reason,
            before: None,
            held,
        }))
    }

    /// The key of `row` from what it reads now.
    async fn key(
        &self,
        row: &Row,
        waits: &BTreeMap<TaskName, String>,
        asking: &Asking<'_, '_>,
    ) -> Result<Key, TaskError> {
        let files = self.parts.history.files().await?;
        let passed = passed_to(asking.selected, asking.options, &row.task);
        Ok(self
            .parts
            .keys
            .key(TaskNow {
                task: &row.task,
                shard: row.shard,
                passed,
                waits,
                files: &files,
                planned: false,
            })
            .await?)
    }

    /// Installs the dependencies of the workspaces that `due` reads, or how
    /// its row ends when an install failed.
    async fn install<'installs>(
        &'installs self,
        due: &Due<'_>,
        asking: &Asking<'_, 'installs>,
    ) -> Result<(), Done> {
        let Ok(project) = self.project_of(&due.row.task) else {
            return Ok(());
        };
        let mut read = vec![project];
        read.extend(links::needed(&self.projects, project));
        for project in read {
            match asking.installs.ensure(self, project, &due.row.task).await {
                Ok(()) => {}
                Err(Refused::First(ended)) => {
                    self.logs.keep(&due.row.to_string(), &ended.output);
                    let mut done = failed(due.row.clone(), ended.output, Some(due.reason.clone()));
                    done.finished.time = Some(ended.time);
                    return Err(done);
                }
                Err(Refused::After(first)) => {
                    return Err(Done {
                        finished: Finished::quiet(
                            due.row.clone(),
                            State::Skipped { failed: first },
                        ),
                        key: None,
                    });
                }
            }
        }
        Ok(())
    }

    /// Runs the commands of `due`: of one task, or of the tasks of one
    /// workspace in one command, as `together` says.
    async fn start(&self, due: &[Due<'_>], asking: &Asking<'_, '_>) -> Ended {
        let Some(first) = due.first() else {
            return Ended::not_started(String::new());
        };
        let Ok((project, task)) = self.task(&first.row.task) else {
            return Ended::not_started(format!(
                "{} is not a task\n  fix: urepo list",
                first.row.task
            ));
        };
        let programs = match self.parts.tools.programs(project, task).await {
            Ok(programs) => programs,
            Err(error) => return Ended::not_started(error.to_string()),
        };
        let given = variables::given(
            self.sys,
            self.config,
            Asked {
                task: Some(task),
                shard: first.row.shard,
                programs: &programs,
                ports: asking.ports,
            },
        );
        let (lines, folder) = match (&task.together, due.len()) {
            (Some(together), 2..) => {
                let each: Vec<&str> = due
                    .iter()
                    .filter_map(|found| self.task(&found.row.task).ok())
                    .filter_map(|(_, task)| task.together.as_ref())
                    .map(|together| together.each.as_str())
                    .collect();
                let each = each.join(" ");
                let lines = together
                    .run
                    .iter()
                    .map(|line| line.replace("{each}", &each))
                    .collect();
                (lines, self.root.join(&project.workspace.path))
            }
            _ => {
                let passed = passed_to(asking.selected, asking.options, &first.row.task);
                let mut shown = task.clone();
                if let Some(lines) = asking.shards.get(&first.row) {
                    shown.run.clone_from(lines);
                }
                (
                    command::lines(&shown, passed),
                    self.root.join(&project.path),
                )
            }
        };
        let secrets: Vec<&str> = task
            .secrets
            .iter()
            .filter_map(|name| given.values.get(name).map(String::as_str))
            .collect();
        process::run(self.sys, &lines, &folder, &given.values, task.retries)
            .await
            .hiding(&secrets)
    }

    /// How `due` ended after its command `ended`, in which it `passed`. Its
    /// result is kept when it passed, it is cached, and what it reads is the
    /// same as at its start. What it read is noted for the reason of its
    /// next run, whether it passed or not.
    async fn ended(
        &self,
        due: Due<'_>,
        ended: &Ended,
        mut passed: bool,
        waits: &BTreeMap<Row, BTreeMap<TaskName, String>>,
        asking: &Asking<'_, '_>,
    ) -> Done {
        self.logs.keep(&due.row.to_string(), &ended.output);
        let mut output = ended.tail();
        if passed {
            let problem = match self.output_problem(&due.row.task) {
                Ok(problem) => problem.or_else(|| self.leaving_output(&due.row.task)),
                Err(error) => Some(error.to_string()),
            };
            if let Some(problem) = problem {
                passed = false;
                output = problem;
            }
        }
        // The time of a task holds the save of its outputs.
        let saving = self.sys.now();
        if let Some(before) = &due.before
            && let Ok(result) = self.result(&due.row.task, &due.key.key)
        {
            let results = self.parts.results;
            // A run that lost its lock to another run keeps nothing.
            let ours = due.held.as_ref().is_none_or(Held::refresh);
            let same = passed
                && ours
                && self
                    .key(&due.row, &waits[&due.row], asking)
                    .await
                    .is_ok_and(|after| after.key == due.key.key);
            if same {
                results.save(&result, before).await;
            } else {
                results.claim(&result, before).await;
            }
        }
        if self.caches(&due.row.task) {
            self.parts
                .results
                .set_last(&last_name(&due.row, passed), &due.key.inputs)
                .await;
        }
        let state = if passed {
            State::Ran
        } else {
            State::Failed { output }
        };
        Done {
            finished: Finished {
                task: due.row.task,
                shard: due.row.shard,
                state,
                time: Some(ended.time + self.sys.now().duration_since(saving)),
                reason: Some(due.reason),
                retry: if passed { ended.retry } else { None },
            },
            key: Some(due.key.key),
        }
    }

    /// The commands of the shard of `row`, as the language of its project
    /// gives them, or `None` when `row` is a whole task, or when its
    /// language does not split tasks: then the task gets its shard only in
    /// `UREPO_SHARD`.
    ///
    /// # Errors
    ///
    /// [`TaskError::CannotSplit`] when the language says that the task
    /// cannot split, with why and the fix.
    async fn shard(&self, row: &Row) -> Result<Option<Vec<String>>, TaskError> {
        let Some(shard) = row.shard else {
            return Ok(None);
        };
        let (project, task) = self.task(&row.task)?;
        let Some(language) = self
            .parts
            .languages
            .iter()
            .find(|language| language.name() == project.lang)
        else {
            return Ok(None);
        };
        let question = ShardQuestion {
            root: self.root.clone(),
            project: FoundProject {
                path: project.path.clone(),
                workspace: project.workspace.path.clone(),
                needs: project
                    .needs
                    .iter()
                    .filter_map(|link| {
                        let needed = self.projects.get(link.project.as_str())?;
                        Some(FoundLink {
                            path: needed.path.clone(),
                            from: link.from.clone(),
                            only_tests: link.only_tests,
                        })
                    })
                    .collect(),
                locked: project.locked.clone(),
                failure: None,
            },
            run: task.run.clone(),
            shard: shard.index,
            shards: shard.count,
        };
        match language.shard(self.sys, &question).await {
            Ok(ShardAnswer::Run(lines)) => Ok(Some(lines)),
            Ok(ShardAnswer::CannotSplit { reason, fix }) => Err(TaskError::CannotSplit {
                task: row.task.to_string(),
                shards: shard.count,
                reason,
                fix,
                table: format!("project.{}.task.{}", project.name, task.name),
            }),
            Err(ExtensionError::NotBuilt { .. }) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    /// The result of `task` under `key`, in the folder of its project.
    fn result<'a>(&'a self, task: &'a TaskName, key: &'a str) -> Result<TaskResult<'a>, TaskError> {
        let (project, found) = self.task(task)?;
        Ok(TaskResult {
            task,
            key,
            machine: self.machine_only(task),
            project: &project.path,
            outputs: &found.outputs,
        })
    }

    /// What a restore of the result of `row` with `key` did, or would do
    /// when `write` is false. A task that urepo does not cache has no
    /// result.
    async fn restore(&self, row: &Row, key: &Key, write: bool) -> Result<Restore, TaskError> {
        if !self.caches(&row.task) {
            return Ok(Restore::Missing);
        }
        let result = self.result(&row.task, &key.key)?;
        Ok(self.parts.results.restore(&result, write).await)
    }

    /// Why `row` with `key` runs: it is not cached, or what changed since
    /// its last run that passed, or else since its last run that failed.
    async fn why(&self, row: &Row, key: &Key) -> Reason {
        if !self.caches(&row.task) {
            return Reason::Always;
        }
        let results = self.parts.results;
        let last = match results.last(&last_name(row, true)).await {
            Some(last) => Some(last),
            None => results.last(&last_name(row, false)).await,
        };
        self.parts.keys.reason(&row.task, key, last.as_ref())
    }

    /// Why `task` fails before it runs, or after it ran, or `None` when it
    /// can run: the manifest of its project cannot be read, or an output
    /// breaks the rule of outputs on the disk as it is
    /// now. A symbolic link on the way to an output would let urepo write
    /// outside the project, and an output that holds a file that git tracks
    /// would let urepo change a file of the repository.
    fn output_problem(&self, name: &TaskName) -> Result<Option<String>, TaskError> {
        let (project, task) = self.task(name)?;
        if let Some(failure) = &project.failure {
            return Ok(Some(failure.to_string()));
        }
        let against = Against {
            folders: &self.folders,
            tracked: self.tracked,
            disk: Some((self.sys, &self.root)),
            ..Against::default()
        };
        Ok(task.outputs.iter().find_map(|written| {
            output::check(&against, &project.path, written)
                .err()
                .map(|refusal| refusal.explain(&name.to_string(), written))
        }))
    }

    /// The same task of the first project, by name, whose manifest cannot
    /// be read and that the project of `task` needs, directly or through
    /// another. `None` when it needs no such project.
    fn unreadable_need(&self, task: &TaskName) -> Option<TaskName> {
        let project = self.projects.get(task.project.as_str())?;
        links::needed(&self.projects, project)
            .into_iter()
            .find(|needed| needed.failure.is_some())
            .map(|needed| TaskName::new(needed.name.clone(), task.task.clone()))
    }

    /// Why `task`, which ran and passed, fails all the same: a symbolic link
    /// in an output points out of it, so its result cannot be kept. `None`
    /// when no link does.
    fn leaving_output(&self, name: &TaskName) -> Option<String> {
        let (project, task) = self.task(name).ok()?;
        let folder = self.root.join(&project.path);
        task.outputs.iter().find_map(|output| {
            match files::leaving_link(self.sys, &folder, output) {
                Ok(Some((link, target))) => Some(format!(
                    "{name} wrote {link}, a symbolic link to {target}, which is not in {output}\n  fix: make {link} a link to a file in {output}, or a copy of the file"
                )),
                Ok(None) => None,
                Err(error) => Some(error.to_string()),
            }
        })
    }

    /// Whether the result of `task` stays on this machine: a task with
    /// `secrets`, and a task that is not a check task and has no `outputs`.
    /// The effect of such a task, such as an installed browser, stays on the
    /// machine where it ran, and no result can put it back.
    fn machine_only(&self, task: &TaskName) -> bool {
        self.task(task).is_ok_and(|(_, found)| {
            !found.secrets.is_empty() || (found.outputs.is_empty() && !self.checks.contains(task))
        })
    }

    pub(crate) fn task(
        &self,
        name: &TaskName,
    ) -> Result<(&'runner Project, &'runner Task), TaskError> {
        let project = self.project_of(name)?;
        let task = project.task(&name.task).ok_or_else(|| TaskError::NoTask {
            project: name.project.clone(),
            task: name.task.clone(),
            fix: format!("urepo list {}", name.project),
        })?;
        Ok((project, task))
    }

    pub(crate) fn project_of(&self, name: &TaskName) -> Result<&'runner Project, TaskError> {
        self.projects
            .get(name.project.as_str())
            .copied()
            .ok_or_else(|| TaskError::NoProject {
                project: name.project.clone(),
                fix: "urepo list".to_owned(),
            })
    }

    pub(crate) fn sys(&self) -> &'runner dyn Sys {
        self.sys
    }

    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    pub(crate) fn config(&self) -> &'runner Config {
        self.config
    }

    pub(crate) fn projects(&self) -> &ByName<'runner> {
        &self.projects
    }

    pub(crate) fn history(&self) -> &'runner dyn History {
        self.parts.history
    }

    pub(crate) fn results(&self) -> &'runner dyn Results {
        self.parts.results
    }

    pub(crate) fn tools(&self) -> &'runner dyn Tools {
        self.parts.tools
    }

    pub(crate) fn locks(&self) -> &Locks<'runner> {
        &self.locks
    }
}

/// The key of each task that `task` waits for, from the keys of the rows
/// that ended. A task with shards stands for the keys of all of its shards.
fn waits_of(
    projects: &ByName<'_>,
    order: &Order,
    keys: &BTreeMap<Row, String>,
    task: &TaskName,
) -> BTreeMap<TaskName, String> {
    order.waits[task]
        .iter()
        .filter_map(|wait| {
            let shards: Vec<&String> = units::rows(projects, wait, None)
                .iter()
                .filter_map(|row| keys.get(row))
                .collect();
            match shards.as_slice() {
                [] => None,
                [one] => Some((wait.clone(), (*one).clone())),
                many => Some((wait.clone(), hash::json(&many))),
            }
        })
        .collect()
}

/// Marks unit `index` as ended, and makes each unit ready that waited only
/// for it.
fn unblock(
    index: usize,
    dependents: &[Vec<usize>],
    waiting: &mut [usize],
    ready: &mut VecDeque<usize>,
) {
    for dependent in &dependents[index] {
        waiting[*dependent] -= 1;
        if waiting[*dependent] == 0 {
            ready.push_back(*dependent);
        }
    }
}

/// The rows of one unit after they were keyed.
struct Keyed<'held> {
    /// The rows that ended before they run.
    done: Vec<Done>,
    /// The rows that run.
    due: Vec<Due<'held>>,
    /// What each row waits for, with the keys that it was keyed with.
    waits: BTreeMap<Row, BTreeMap<TaskName, String>>,
}

/// The order and the units of one run.
struct Layout {
    order: Order,
    units: Vec<Unit>,
    /// The tasks that get the words after `--`.
    named: BTreeSet<TaskName>,
}

/// The words after `--` that `task` gets: those of `options` when it is one
/// of `named`.
fn passed_to<'a>(
    named: &BTreeSet<TaskName>,
    options: &'a Options,
    task: &TaskName,
) -> &'a [String] {
    if named.contains(task) {
        &options.passed
    } else {
        &[]
    }
}

/// The task that failed, of the rows of `done`, that `task` waits for.
fn failed_wait(order: &Order, task: &TaskName, done: &[Done]) -> Option<TaskName> {
    order.waits[task].iter().find_map(|wait| {
        done.iter()
            .filter(|ended| &ended.finished.task == wait)
            .find_map(|ended| ended.finished.state.failure(wait))
    })
}

/// The name under which the cache notes what the last run of `row` that
/// `passed`, or that failed, read: the task, or for a shard, the task with
/// its shard, so each shard has its own.
fn last_name(row: &Row, passed: bool) -> TaskName {
    let mut task = row.task.task.clone();
    if let Some(shard) = row.shard {
        task = format!("{task} {shard}");
    }
    if !passed {
        task.push_str(" failed");
    }
    TaskName::new(&row.task.project, task)
}

/// `row` failed with `output`, for `reason`.
fn failed(row: Row, output: String, reason: Option<Reason>) -> Done {
    let mut finished = Finished::quiet(row, State::Failed { output });
    finished.reason = reason;
    Done {
        finished,
        key: None,
    }
}

impl Tasks for Runner<'_> {
    fn run<'a>(&'a self, task: &'a TaskName) -> BoxFuture<'a, Result<TaskOutcome, TasksError>> {
        Box::pin(async move {
            let failed = |message: String| TasksError { message };
            let finished = Runner::run(self, std::slice::from_ref(task), &Options::default())
                .await
                .map_err(|error| failed(error.to_string()))?;
            let mut outcome = None;
            for done in finished.into_iter().filter(|done| &done.task == task) {
                outcome = Some(match done.state {
                    State::Failed { output } => return Ok(TaskOutcome::Failed { output }),
                    State::Skipped { failed } => return Ok(TaskOutcome::Skipped { failed }),
                    State::Ran => TaskOutcome::Ran,
                    State::Cached => outcome.unwrap_or(TaskOutcome::Cached),
                });
            }
            outcome.ok_or_else(|| {
                failed(format!(
                    "{task} did not run\n  fix: report it with the command that you ran"
                ))
            })
        })
    }

    fn install<'a>(&'a self, project: &'a str) -> BoxFuture<'a, Result<(), TasksError>> {
        Box::pin(async move {
            let failed = |message: String| TasksError { message };
            let found =
                self.projects.get(project).copied().ok_or_else(|| {
                    failed(format!("{project} is not a project\n  fix: urepo list"))
                })?;
            match Installs::new().ensure_alone(self, found).await {
                Ok(()) => Ok(()),
                Err(ended) => Err(failed(format!(
                    "{}\n  fix: correct what the install reports, then deploy again",
                    ended.tail().trim_end()
                ))),
            }
        })
    }
}

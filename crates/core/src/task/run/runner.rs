//! Runs tasks in order, and skips what is cached.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::time::Duration;

use futures::StreamExt;
use futures::stream::FuturesUnordered;
use urepo_api::path::join;
use urepo_api::{
    Config, Key, Keys, Listing, Port, Ports, Project, Reason, Restore, Results, Task, TaskName,
    TaskOutcome, TaskResult, Tasks, TasksError, Tools, Waits,
};
use urepo_sys::{BoxFuture, Command, Sys, Variables};

use crate::files;
use crate::hash;
use crate::links::{self, ByName};
use crate::output::{self, Against};
use crate::task::run::error::TaskError;
use crate::task::run::order::{self, Order};
use crate::task::run::outcome::{Finished, Planned, State};

/// The variables of the shell that every task gets.
const BASE_VARIABLES: [&str; 8] = [
    "PATH",
    "HOME",
    "USERPROFILE",
    "TMPDIR",
    "TEMP",
    "TMP",
    "LANG",
    "TERM",
];

/// How many lines of the output of a failed task a run shows.
const TAIL: usize = 10;

/// How a command that ran ended.
struct Ended {
    passed: bool,
    output: String,
    time: Duration,
}

/// What ends in a run: a task, or the install of the dependencies of a
/// workspace.
enum Work {
    Task(TaskName, Ended, Option<Listing>),
    Install(String, Ended),
}

/// Work that runs, as a future that the runner polls with the others.
type Running<'runner> = Pin<Box<dyn Future<Output = Work> + Send + 'runner>>;

/// Where the install of the dependencies of a workspace is in a run.
enum Install {
    /// It runs, and these tasks wait for it.
    Running(Vec<TaskName>),
    /// The dependencies are there.
    Done,
    /// It failed with this output, after this time. The first task of the
    /// workspace fails with it, and each later one is skipped for that task.
    Failed {
        output: String,
        time: Duration,
        first: Option<TaskName>,
    },
}

/// The tasks of a run, in order, with the key of each.
struct Prepared {
    order: Order,
    keys: BTreeMap<TaskName, Key>,
    ports: Vec<Port>,
}

/// What a person asks of a run, beside its tasks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// `--all`: run cached tasks too.
    pub all: bool,
    /// `--watch`: run again when a file changes.
    pub watch: bool,
    /// The words after `--`, for the command of each task.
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
}

impl<'runner> Runner<'runner> {
    /// A runner for the repository at `root`, with the projects that it
    /// holds, the files that git tracks in it, and the parts that it asks.
    #[must_use]
    pub fn new(
        sys: &'runner dyn Sys,
        root: &Path,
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
        }
    }

    /// Whether urepo caches `task`: a check task, a task that a check task
    /// waits for, or a task with `outputs`.
    #[must_use]
    pub fn caches(&self, task: &TaskName) -> bool {
        self.cached.contains(task)
    }

    /// What a run of `selected` would do: for each task, and each task that
    /// it waits for, whether it is cached, or why it would run. The tasks
    /// that would run come first, in the order of the run, then the cached
    /// tasks by name.
    ///
    /// # Errors
    ///
    /// When the tasks cannot be ordered, when one of them sets something
    /// that this urepo does not run, or when a part of the core that the run
    /// asks does not answer.
    pub async fn plan(&self, selected: &[TaskName]) -> Result<Vec<Planned>, TaskError> {
        let prepared = self.prepare(selected).await?;
        let mut planned = Vec::with_capacity(prepared.order.tasks.len());
        for task in &prepared.order.tasks {
            let reason = match self.restore(&prepared, task, /* write */ false).await? {
                Restore::Done => None,
                Restore::Blocked { path } => Some(Reason::Foreign(path)),
                Restore::Missing => Some(self.why(&prepared, task).await),
            };
            let fails = self.output_problem(task)?;
            planned.push(Planned {
                task: task.clone(),
                workspace: self.project_of(task)?.workspace.path.clone(),
                shard: None,
                reason: if fails.is_some() { None } else { reason },
                fails,
            });
        }
        let (mut shown, mut cached): (Vec<Planned>, Vec<Planned>) = planned
            .into_iter()
            .partition(|planned| planned.reason.is_some());
        cached.sort_by(|left, right| left.task.cmp(&right.task));
        shown.append(&mut cached);
        Ok(shown)
    }

    /// Runs `selected` and each task that they wait for. A cached task is
    /// not run, and its outputs are put back, unless they hold a file that
    /// urepo did not put there: then the task runs. A task that waits for a
    /// task that failed is skipped. Before a task runs, the dependencies of
    /// the workspace of its project, and of each project that it needs, are
    /// installed, when what they come from changed. A task fails before it
    /// runs, and after it ran, when a symbolic link is on the way to an
    /// output, or when an output holds a file that git tracks.
    ///
    /// The result lists the tasks that ran, failed, or were skipped, in the
    /// order of the run, then the cached tasks by name.
    ///
    /// # Errors
    ///
    /// When the tasks cannot be ordered, when one of them sets something
    /// that this urepo does not run, or when a part of the core that the run
    /// asks does not answer.
    pub async fn run(
        &self,
        selected: &[TaskName],
        options: &Options,
    ) -> Result<Vec<Finished>, TaskError> {
        for (set, option) in [
            (options.watch, "--watch"),
            (options.all, "--all"),
            (!options.passed.is_empty(), "--"),
        ] {
            if set {
                return Err(TaskError::Option {
                    option: option.to_owned(),
                });
            }
        }
        let prepared = self.prepare(selected).await?;
        let limit = self.sys.processors().max(1);
        let mut finished: BTreeMap<TaskName, Finished> = BTreeMap::new();
        let mut waiting: BTreeMap<TaskName, usize> = BTreeMap::new();
        let mut dependents: BTreeMap<TaskName, Vec<TaskName>> = BTreeMap::new();
        for (task, waits) in &prepared.order.waits {
            waiting.insert(task.clone(), waits.len());
            for wait in waits {
                dependents
                    .entry(wait.clone())
                    .or_default()
                    .push(task.clone());
            }
        }
        let mut ready: VecDeque<TaskName> = prepared
            .order
            .tasks
            .iter()
            .filter(|task| waiting[*task] == 0)
            .cloned()
            .collect();
        let mut installs: BTreeMap<String, Install> = BTreeMap::new();
        let mut blocked: BTreeMap<TaskName, Reason> = BTreeMap::new();
        let mut running: FuturesUnordered<Running<'_>> = FuturesUnordered::new();
        let mut done = |finished: &mut BTreeMap<TaskName, Finished>,
                        ready: &mut VecDeque<TaskName>,
                        result: Finished| {
            for dependent in dependents.remove(&result.task).unwrap_or_default() {
                if let Some(count) = waiting.get_mut(&dependent) {
                    *count -= 1;
                    if *count == 0 {
                        ready.push_back(dependent);
                    }
                }
            }
            finished.insert(result.task.clone(), result);
        };
        loop {
            'ready: while let Some(task) = ready.pop_front() {
                let waits = &prepared.order.waits[&task];
                if let Some(failed) = waits.iter().find_map(|wait| failure(&finished[wait])) {
                    done(
                        &mut finished,
                        &mut ready,
                        quiet(task, State::Skipped { failed }),
                    );
                    continue;
                }
                if let Some(output) = self.output_problem(&task)? {
                    // The failure says what holds the task, so the row has no reason.
                    let result = Finished {
                        reason: None,
                        task,
                        state: State::Failed { output },
                        time: None,
                    };
                    done(&mut finished, &mut ready, result);
                    continue;
                }
                match self.restore(&prepared, &task, /* write */ true).await? {
                    Restore::Done => {
                        done(&mut finished, &mut ready, quiet(task, State::Cached));
                        continue;
                    }
                    Restore::Blocked { path } => {
                        blocked.insert(task.clone(), Reason::Foreign(path));
                    }
                    Restore::Missing => {}
                }
                let project = self.project_of(&task)?;
                let mut read = vec![project];
                read.extend(links::needed(&self.projects, project));
                for project in read {
                    let workspace = workspace_id(project);
                    match installs.get_mut(&workspace) {
                        Some(Install::Running(parked)) => {
                            parked.push(task);
                            continue 'ready;
                        }
                        Some(Install::Failed {
                            output,
                            time,
                            first,
                        }) => {
                            let result = match first {
                                Some(failed) => quiet(
                                    task,
                                    State::Skipped {
                                        failed: failed.clone(),
                                    },
                                ),
                                None => {
                                    *first = Some(task.clone());
                                    let output = output.clone();
                                    let time = *time;
                                    Finished {
                                        reason: Some(self.why(&prepared, &task).await),
                                        task,
                                        state: State::Failed { output },
                                        time: Some(time),
                                    }
                                }
                            };
                            done(&mut finished, &mut ready, result);
                            continue 'ready;
                        }
                        Some(Install::Done) => {}
                        None => {
                            if let Some(install) = self.install(project).await? {
                                installs.insert(workspace, Install::Running(vec![task]));
                                running.push(Box::pin(install));
                                continue 'ready;
                            }
                            installs.insert(workspace, Install::Done);
                        }
                    }
                }
                if running.len() >= limit {
                    ready.push_front(task);
                    break;
                }
                running.push(Box::pin(self.start(&prepared, task)?));
            }
            let Some(work) = running.next().await else {
                break;
            };
            match work {
                Work::Install(workspace, ended) => {
                    let parked = match installs.remove(&workspace) {
                        Some(Install::Running(parked)) => parked,
                        _ => Vec::new(),
                    };
                    let state = if ended.passed {
                        Install::Done
                    } else {
                        Install::Failed {
                            output: ended.output,
                            time: ended.time,
                            first: None,
                        }
                    };
                    installs.insert(workspace, state);
                    for task in parked.into_iter().rev() {
                        ready.push_front(task);
                    }
                }
                Work::Task(task, ended, before) => {
                    let reason = blocked.remove(&task);
                    let result = self.ended(&prepared, task, ended, before, reason).await;
                    done(&mut finished, &mut ready, result);
                }
            }
        }
        let (mut shown, mut cached): (Vec<Finished>, Vec<Finished>) = prepared
            .order
            .tasks
            .iter()
            .filter_map(|task| finished.remove(task))
            .partition(|finished| finished.state != State::Cached);
        cached.sort_by(|left, right| left.task.cmp(&right.task));
        shown.append(&mut cached);
        Ok(shown)
    }

    /// Why `task` fails before it runs, or after it ran, or `None` when it
    /// can run: an output breaks the rule of outputs on the disk as it is
    /// now. A symbolic link on the way to an output would let urepo write
    /// outside the project, and an output that holds a file that git tracks
    /// would let urepo change a file of the repository.
    fn output_problem(&self, name: &TaskName) -> Result<Option<String>, TaskError> {
        let (project, task) = self.task(name)?;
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

    /// What a restore of the result of `task` did, or would do when
    /// `write` is false. A task that urepo does not cache has no result.
    async fn restore(
        &self,
        prepared: &Prepared,
        name: &TaskName,
        write: bool,
    ) -> Result<Restore, TaskError> {
        if !self.cached.contains(name) {
            return Ok(Restore::Missing);
        }
        let result = self.result(name, &prepared.keys[name].key)?;
        Ok(self.parts.results.restore(&result, write).await)
    }

    /// The result of `name` under `key`, in the folder of its project.
    fn result<'a>(&'a self, name: &'a TaskName, key: &'a str) -> Result<TaskResult<'a>, TaskError> {
        let (project, task) = self.task(name)?;
        Ok(TaskResult {
            task: name,
            key,
            machine: self.machine_only(name),
            project: &project.path,
            outputs: &task.outputs,
        })
    }

    /// Why `task` runs: it is not cached, or what changed since its last run
    /// that passed.
    async fn why(&self, prepared: &Prepared, task: &TaskName) -> Reason {
        if !self.cached.contains(task) {
            return Reason::Always;
        }
        let last = self.parts.results.last(task).await;
        self.parts
            .keys
            .reason(task, &prepared.keys[task], last.as_ref())
    }

    /// The result of `task`, which ran and ended, kept when it passed and is
    /// cached. It ran for `reason`, or for what changed since its last run.
    /// When it is cached, the files that it made or changed in its outputs
    /// since `before` are urepo's, also when it failed.
    async fn ended(
        &self,
        prepared: &Prepared,
        name: TaskName,
        mut ended: Ended,
        before: Option<Listing>,
        reason: Option<Reason>,
    ) -> Finished {
        let reason = match reason {
            Some(reason) => reason,
            None => self.why(prepared, &name).await,
        };
        if ended.passed {
            let problem = match self.output_problem(&name) {
                Ok(problem) => problem.or_else(|| self.leaving_output(&name)),
                Err(error) => Some(error.to_string()),
            };
            if let Some(output) = problem {
                ended.passed = false;
                ended.output = output;
            }
        }
        let key = &prepared.keys[&name];
        if self.cached.contains(&name)
            && let Some(before) = &before
            && let Ok(result) = self.result(&name, &key.key)
        {
            let results = self.parts.results;
            if ended.passed {
                results.save(&result, before).await;
                results.set_last(&name, &key.inputs).await;
            } else {
                results.claim(&result, before).await;
            }
        }
        let state = if ended.passed {
            State::Ran
        } else {
            State::Failed {
                output: ended.output,
            }
        };
        Finished {
            task: name,
            state,
            time: Some(ended.time),
            reason: Some(reason),
        }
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

    /// Orders `selected` with what they wait for, checks that this urepo
    /// runs each of them, and asks the key of each and the ports of the
    /// worktree.
    async fn prepare(&self, selected: &[TaskName]) -> Result<Prepared, TaskError> {
        let order = order::order(&self.projects, selected)?;
        for name in &order.tasks {
            let (_, task) = self.task(name)?;
            let unbuilt = [
                ("inputs", !task.inputs.is_empty()),
                ("services", task.services),
                ("shards", task.shards > 1),
                ("retries", task.retries > 0),
                ("together", task.together.is_some()),
            ];
            if let Some((key, _)) = unbuilt.iter().find(|(_, set)| *set) {
                return Err(TaskError::NotBuilt {
                    task: name.to_string(),
                    key: (*key).to_owned(),
                });
            }
        }
        let waits: Vec<Waits> = order
            .tasks
            .iter()
            .map(|task| Waits {
                task: task.clone(),
                waits: order.waits[task].clone(),
            })
            .collect();
        let keys = self.parts.keys.keys(&waits).await?;
        let ports = self.parts.ports.ports(self.all).await?;
        Ok(Prepared { order, keys, ports })
    }

    fn task(&self, name: &TaskName) -> Result<(&'runner Project, &'runner Task), TaskError> {
        let project = self.project_of(name)?;
        let task = project.task(&name.task).ok_or_else(|| TaskError::NoTask {
            project: name.project.clone(),
            task: name.task.clone(),
            fix: format!("urepo list {}", name.project),
        })?;
        Ok((project, task))
    }

    fn project_of(&self, name: &TaskName) -> Result<&'runner Project, TaskError> {
        self.projects
            .get(name.project.as_str())
            .copied()
            .ok_or_else(|| TaskError::NoProject {
                project: name.project.clone(),
                fix: "urepo list".to_owned(),
            })
    }

    /// The variables that a command gets: the base variables, the
    /// `passthrough` of the file, and `[env]`, with the `env` and `secrets`
    /// of `task`, the folders of its pinned tools first on `PATH`, and a
    /// variable for each port of the worktree.
    fn variables(
        &self,
        task: Option<&Task>,
        tools: &[PathBuf],
        ports: &[Port],
    ) -> BTreeMap<String, String> {
        let mut names: Vec<&str> = BASE_VARIABLES.to_vec();
        if let Some(task) = task {
            names.extend(task.env.iter().map(String::as_str));
            names.extend(task.secrets.iter().map(String::as_str));
        }
        names.extend(self.config.passthrough.iter().map(String::as_str));
        let mut variables = Variables::none(self.sys).with_caller(self.sys, &names);
        for (name, value) in &self.config.env {
            variables = variables.with(name, value);
        }
        for port in ports {
            variables = variables.with(port_variable(port), port.port.to_string());
        }
        let mut variables: BTreeMap<String, String> = variables.into();
        if !tools.is_empty() {
            let separator = self.sys.platform().operating_system.path_separator();
            let mut path: Vec<String> = tools
                .iter()
                .map(|folder| folder.to_string_lossy().into_owned())
                .collect();
            path.extend(variables.get("PATH").cloned());
            variables.insert("PATH".to_owned(), path.join(separator));
        }
        variables
    }

    /// The install of the dependencies of the workspace of `project`, or
    /// `None` when its language installs nothing, or when they were
    /// installed from the manifests and the lockfile that it has now and
    /// each folder that the install makes is there.
    async fn install(
        &self,
        project: &'runner Project,
    ) -> Result<Option<impl Future<Output = Work> + Send + '_>, TaskError> {
        let workspace = &project.workspace;
        let Some(command) = workspace.install.clone() else {
            return Ok(None);
        };
        let mut read: BTreeMap<String, Option<String>> = BTreeMap::new();
        for name in &workspace.files {
            let path = join(&workspace.path, name);
            read.insert(path.clone(), self.file(&path)?);
        }
        for member in self.projects.values() {
            if member.lang == project.lang && member.workspace.path == workspace.path {
                for name in &workspace.stub {
                    let path = join(&member.path, name);
                    read.insert(path.clone(), self.file(&path)?);
                }
            }
        }
        let id = workspace_id(project);
        let key = hash::json(&(&command, &read));
        let made = workspace.made.iter().try_fold(true, |all, folder| {
            let path = self.root.join(join(&workspace.path, folder));
            Ok::<bool, urepo_sys::Error>(all && self.sys.metadata(&path)?.is_some())
        })?;
        if made && self.parts.results.installed(&id).await.as_deref() == Some(key.as_str()) {
            return Ok(None);
        }
        let folder = self.root.join(&workspace.path);
        let variables = self.variables(None, &[], &[]);
        let sys = self.sys;
        let results = self.parts.results;
        Ok(Some(async move {
            let mut ended =
                commands(sys, std::slice::from_ref(&command), &folder, &variables).await;
            if ended.passed {
                // An install that cannot be noted runs again next time.
                results.set_installed(&id, &key).await;
            } else {
                let place = if workspace.path == "." {
                    "at the root".to_owned()
                } else {
                    format!("in {}", workspace.path)
                };
                ended.output = format!("{command} failed {place}:\n{}", ended.output);
            }
            Work::Install(id, ended)
        }))
    }

    /// The hash of the bytes of the file `path`, from the root, or `None`
    /// when no file is there.
    fn file(&self, path: &str) -> Result<Option<String>, TaskError> {
        match self.sys.read(&self.root.join(path)) {
            Ok(bytes) => Ok(Some(hash::bytes(&bytes))),
            Err(urepo_sys::Error::NotFound { .. }) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    /// The commands of `name`, one after another, in the folder of its
    /// project. When it is cached, the files of its outputs are listed
    /// first, so that its result holds only what the run made or changed.
    fn start(
        &self,
        prepared: &Prepared,
        name: TaskName,
    ) -> Result<impl Future<Output = Work> + Send + '_, TaskError> {
        let (project, task) = self.task(&name)?;
        let folder = self.root.join(&project.path);
        let ports = prepared.ports.clone();
        let key = prepared.keys[&name].key.clone();
        Ok(async move {
            let before = match self.result(&name, &key) {
                Ok(result) if self.cached.contains(&name) => self.parts.results.list(&result).await,
                Ok(_) | Err(_) => None,
            };
            let ended = match self.parts.tools.programs(project, task).await {
                Ok(programs) => {
                    let variables = self.variables(Some(task), &programs.path, &ports);
                    commands(self.sys, &task.run, &folder, &variables).await
                }
                Err(error) => Ended {
                    passed: false,
                    output: error.to_string(),
                    time: Duration::ZERO,
                },
            };
            Work::Task(name, ended, before)
        })
    }
}

/// The variable of a port, such as `UREPO_PORT_A_DB`.
fn port_variable(port: &Port) -> String {
    let name = format!("UREPO_PORT_{}_{}", port.project, port.name);
    name.chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() {
                character.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect()
}

/// Runs `lines` one after another in `folder`, and stops at the first that
/// fails.
async fn commands(
    sys: &dyn Sys,
    lines: &[String],
    folder: &Path,
    variables: &BTreeMap<String, String>,
) -> Ended {
    let start = sys.now();
    let mut output = Vec::new();
    let mut passed = true;
    for line in lines {
        let mut command = Command::shell(line, folder.to_path_buf());
        command.variables.clone_from(variables);
        let ended = match sys.spawn(command) {
            Ok(mut child) => child.finish().await,
            Err(error) => Err(error),
        };
        match ended {
            Ok(ended) => {
                let printed = ended.interleaved();
                if !ended.exit.success() {
                    passed = false;
                    if printed.iter().all(u8::is_ascii_whitespace) {
                        output.extend(format!("`{line}` {}\n", ended.exit).into_bytes());
                    }
                }
                output.extend(printed);
            }
            Err(error) => {
                output.extend(format!("{error}\n").into_bytes());
                passed = false;
            }
        }
        if !passed {
            break;
        }
    }
    Ended {
        passed,
        output: tail(&String::from_utf8_lossy(&output)),
        time: sys.now().duration_since(start),
    }
}

impl Tasks for Runner<'_> {
    fn run<'a>(&'a self, task: &'a TaskName) -> BoxFuture<'a, Result<TaskOutcome, TasksError>> {
        Box::pin(async move {
            let failed = |message: String| TasksError { message };
            let finished = Runner::run(self, std::slice::from_ref(task), &Options::default())
                .await
                .map_err(|error| failed(error.to_string()))?;
            let state = finished
                .into_iter()
                .find(|finished| &finished.task == task)
                .map(|finished| finished.state)
                .ok_or_else(|| {
                    failed(format!(
                        "{task} did not run\n  fix: report it with the command that you ran"
                    ))
                })?;
            Ok(match state {
                State::Ran => TaskOutcome::Ran,
                State::Cached => TaskOutcome::Cached,
                State::Failed { output } => TaskOutcome::Failed { output },
                State::Skipped { failed } => TaskOutcome::Skipped { failed },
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
            let Some(install) = self
                .install(found)
                .await
                .map_err(|error| failed(error.to_string()))?
            else {
                return Ok(());
            };
            match install.await {
                Work::Install(_, ended) if !ended.passed => Err(failed(format!(
                    "{}\n  fix: correct what the install reports, then deploy again",
                    ended.output
                ))),
                Work::Install(..) | Work::Task(..) => Ok(()),
            }
        })
    }
}

/// What names the workspace of `project` among those of every language.
fn workspace_id(project: &Project) -> String {
    format!("{} {}", project.lang, project.workspace.path)
}

/// The task that failed, when `finished` failed or was skipped for it.
fn failure(finished: &Finished) -> Option<TaskName> {
    match &finished.state {
        State::Failed { .. } => Some(finished.task.clone()),
        State::Skipped { failed } => Some(failed.clone()),
        State::Ran | State::Cached => None,
    }
}

/// `task` in `state`, with no time and no reason.
fn quiet(task: TaskName, state: State) -> Finished {
    Finished {
        task,
        state,
        time: None,
        reason: None,
    }
}

/// The last lines of `output` that are not empty.
fn tail(output: &str) -> String {
    let lines: Vec<&str> = output
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    lines[lines.len().saturating_sub(TAIL)..].join("\n")
}

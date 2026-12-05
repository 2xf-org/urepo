//! Runs tasks in order, and skips what is cached.

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::time::Duration;

use futures::StreamExt;
use futures::stream::FuturesUnordered;
use urepo_api::{Config, ExtensionError, Project, Task, TaskName, TaskOutcome, TaskRequest, Tasks};
use urepo_sys::{BoxFuture, Command, Sys, Variables};

use crate::hash;
use crate::links;
use crate::path;
use crate::task::cache::Cache;
use crate::task::error::TaskError;
use crate::task::inputs::Inputs;
use crate::task::order::{self, Order};
use crate::task::outcome::{Finished, Planned, State};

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

/// How a task that ran ended.
struct Ended {
    passed: bool,
    output: String,
    time: Duration,
}

/// A task that runs, as a future that the runner polls with the others.
type Running<'runner> = Pin<Box<dyn Future<Output = (TaskName, Ended)> + Send + 'runner>>;

/// The tasks of a run, in order, with the inputs of each.
struct Prepared {
    order: Order,
    inputs: BTreeMap<TaskName, Inputs>,
}

/// Runs the tasks of the projects of one repository.
pub struct Runner<'runner> {
    sys: &'runner dyn Sys,
    root: PathBuf,
    config: &'runner Config,
    projects: &'runner [Project],
    files: &'runner [String],
    cache: Cache<'runner>,
}

impl<'runner> Runner<'runner> {
    /// A runner for the repository at `root`, with the projects that it
    /// holds and its `files`, that keeps results in `cache`.
    #[must_use]
    pub fn new(
        sys: &'runner dyn Sys,
        root: &Path,
        cache: PathBuf,
        config: &'runner Config,
        projects: &'runner [Project],
        files: &'runner [String],
    ) -> Self {
        Self {
            sys,
            root: root.to_path_buf(),
            config,
            projects,
            files,
            cache: Cache::new(sys, cache, root),
        }
    }

    /// What a run of `selected` would do: for each task, and each task that
    /// it waits for, whether it is cached, or why it would run. The tasks
    /// that would run come first, in the order of the run, then the cached
    /// tasks by name.
    ///
    /// # Errors
    ///
    /// When the tasks cannot be ordered, or when one of them sets something
    /// that this urepo does not run.
    pub fn plan(&self, selected: &[TaskName]) -> Result<Vec<Planned>, TaskError> {
        let prepared = self.prepare(selected, &BTreeMap::new())?;
        let planned: Vec<Planned> = prepared
            .order
            .tasks
            .iter()
            .map(|task| {
                let inputs = &prepared.inputs[task];
                let reason = self
                    .cache
                    .entry(&inputs.key())
                    .is_none()
                    .then(|| inputs.reason(self.cache.last(task).as_ref()));
                Planned {
                    task: task.clone(),
                    reason,
                }
            })
            .collect();
        let (mut shown, mut cached): (Vec<Planned>, Vec<Planned>) = planned
            .into_iter()
            .partition(|planned| planned.reason.is_some());
        cached.sort_by(|left, right| left.task.cmp(&right.task));
        shown.append(&mut cached);
        Ok(shown)
    }

    /// Runs `selected` and each task that they wait for. A cached task is
    /// not run, and its outputs are put back. A task that waits for a task
    /// that failed is skipped.
    ///
    /// The result lists the tasks that ran, failed, or were skipped, in the
    /// order of the run, then the cached tasks by name.
    ///
    /// # Errors
    ///
    /// When the tasks cannot be ordered, when one of them sets something
    /// that this urepo does not run, or when a cached result cannot be put
    /// back.
    pub async fn run(&self, selected: &[TaskName]) -> Result<Vec<Finished>, TaskError> {
        self.run_with(selected, &BTreeMap::new()).await
    }

    async fn run_with(
        &self,
        selected: &[TaskName],
        outputs: &BTreeMap<TaskName, Vec<String>>,
    ) -> Result<Vec<Finished>, TaskError> {
        let prepared = self.prepare(selected, outputs)?;
        let limit = self.sys.processors().max(1);
        let mut finished: BTreeMap<TaskName, Finished> = BTreeMap::new();
        let mut pending: Vec<TaskName> = prepared.order.tasks.clone();
        let mut running: FuturesUnordered<Running<'_>> = FuturesUnordered::new();
        loop {
            let mut index = 0;
            while index < pending.len() {
                let task = &pending[index];
                let waits = &prepared.order.waits[task];
                if !waits.iter().all(|wait| finished.contains_key(wait)) {
                    index += 1;
                    continue;
                }
                let inputs = &prepared.inputs[task];
                let key = inputs.key();
                if let Some(failed) = waits.iter().find_map(|wait| failure(&finished[wait])) {
                    let task = pending.remove(index);
                    finished.insert(task.clone(), skipped(task, failed));
                    index = 0;
                } else if let Some(entry) = self.cache.entry(&key) {
                    let task = pending.remove(index);
                    self.cache.restore(&key, &entry, &self.folder(&task)?)?;
                    finished.insert(task.clone(), cached(task));
                    index = 0;
                } else if running.len() < limit {
                    let task = pending.remove(index);
                    running.push(Box::pin(self.execute(task)?));
                } else {
                    index += 1;
                }
            }
            let Some((task, ended)) = running.next().await else {
                break;
            };
            let inputs = &prepared.inputs[&task];
            let reason = inputs.reason(self.cache.last(&task).as_ref());
            if ended.passed {
                // A cache that cannot be written never fails a run.
                let folder = self.folder(&task)?;
                let _saved = self.cache.save(&inputs.key(), &folder, &inputs.outputs);
                let _kept = self.cache.set_last(&task, inputs);
            }
            let state = if ended.passed {
                State::Ran
            } else {
                State::Failed {
                    output: ended.output,
                }
            };
            finished.insert(
                task.clone(),
                Finished {
                    task,
                    state,
                    time: Some(ended.time),
                    reason: Some(reason),
                },
            );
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

    /// Orders `selected` with what they wait for, and works out the inputs
    /// of each.
    fn prepare(
        &self,
        selected: &[TaskName],
        outputs: &BTreeMap<TaskName, Vec<String>>,
    ) -> Result<Prepared, TaskError> {
        let order = order::order(self.projects, selected)?;
        let mut files: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
        let mut inputs: BTreeMap<TaskName, Inputs> = BTreeMap::new();
        for task_name in &order.tasks {
            let (project, task) = self.task(task_name)?;
            if let Some(what) = project.unsupported.first().or(task.unsupported.first()) {
                return Err(TaskError::Unsupported { what: what.clone() });
            }
            let mut task_outputs = task.outputs.clone();
            task_outputs.extend(outputs.get(task_name).into_iter().flatten().cloned());
            let mut needs = BTreeMap::new();
            for needed in links::needed(self.projects, project) {
                let waited: BTreeMap<&str, String> = order.waits[task_name]
                    .iter()
                    .filter(|wait| wait.project == needed.name)
                    .map(|wait| (wait.task.as_str(), inputs[wait].key()))
                    .collect();
                let needed_files = hash::json(self.project_files(&mut files, needed)?);
                needs.insert(needed.name.clone(), hash::json(&(needed_files, waited)));
            }
            let mut env: BTreeMap<String, String> = self
                .config
                .env
                .iter()
                .map(|(name, value)| (name.clone(), hash::bytes(value.as_bytes())))
                .collect();
            for name in &task.env {
                let value = self.sys.variable(name);
                env.insert(name.clone(), hash::json(&value));
            }
            let found = Inputs {
                command: task.run.clone(),
                files: self.project_files(&mut files, project)?.clone(),
                needs,
                tools: self
                    .config
                    .tools
                    .iter()
                    .map(|tool| (tool.name.clone(), tool.version.clone()))
                    .collect(),
                env,
                outputs: task_outputs,
                platform: self.sys.platform().to_string(),
            };
            inputs.insert(task_name.clone(), found);
        }
        Ok(Prepared { order, inputs })
    }

    /// The hash of each file of `project`, from its folder, without the files
    /// of a project in a folder below it and without the outputs of its
    /// tasks. Each project is read once, into `known`.
    fn project_files<'known>(
        &self,
        known: &'known mut BTreeMap<String, BTreeMap<String, String>>,
        project: &Project,
    ) -> Result<&'known BTreeMap<String, String>, TaskError> {
        if !known.contains_key(&project.name) {
            let inner: Vec<&str> = self
                .projects
                .iter()
                .filter(|other| {
                    other.path != project.path && path::inside(&other.path, &project.path)
                })
                .map(|other| other.path.as_str())
                .collect();
            let outputs: BTreeSet<&str> = project
                .tasks
                .iter()
                .flat_map(|task| task.outputs.iter().map(String::as_str))
                .collect();
            let mut hashes = BTreeMap::new();
            for file in self.files {
                let Some(relative) = path::below(file, &project.path) else {
                    continue;
                };
                let excluded = inner.iter().any(|inner| path::inside(file, inner))
                    || outputs.iter().any(|output| path::inside(relative, output));
                if excluded {
                    continue;
                }
                match self.sys.read(&self.root.join(file)) {
                    Ok(bytes) => {
                        hashes.insert(relative.to_owned(), hash::bytes(&bytes));
                    }
                    Err(urepo_sys::Error::NotFound { .. }) => {}
                    Err(error) => return Err(error.into()),
                }
            }
            known.insert(project.name.clone(), hashes);
        }
        Ok(&known[&project.name])
    }

    fn task(&self, name: &TaskName) -> Result<(&'runner Project, &'runner Task), TaskError> {
        let project = self
            .projects
            .iter()
            .find(|project| project.name == name.project)
            .ok_or_else(|| TaskError::Unknown {
                word: name.project.clone(),
            })?;
        let task = project.task(&name.task).ok_or_else(|| TaskError::NoTask {
            project: name.project.clone(),
            task: name.task.clone(),
        })?;
        Ok((project, task))
    }

    fn folder(&self, name: &TaskName) -> Result<PathBuf, TaskError> {
        let (project, _) = self.task(name)?;
        Ok(self.root.join(&project.path))
    }

    /// The variables that `task` gets.
    fn variables(&self, task: &Task) -> BTreeMap<String, String> {
        let mut names: Vec<&str> = BASE_VARIABLES.to_vec();
        names.extend(task.env.iter().map(String::as_str));
        names.extend(task.secrets.iter().map(String::as_str));
        names.extend(self.config.passthrough.iter().map(String::as_str));
        let mut variables = Variables::none(self.sys).with_caller(self.sys, &names);
        for (name, value) in &self.config.env {
            variables = variables.with(name, value);
        }
        variables.into()
    }

    /// The commands of `name`, one after another, in the folder of its
    /// project.
    fn execute(
        &self,
        name: TaskName,
    ) -> Result<impl Future<Output = (TaskName, Ended)> + Send + '_, TaskError> {
        let (project, task) = self.task(&name)?;
        let folder = self.root.join(&project.path);
        let variables = self.variables(task);
        Ok(async move {
            let start = self.sys.now();
            let mut output = Vec::new();
            let mut passed = true;
            for line in &task.run {
                let mut command = Command::shell(line, folder.clone());
                command.variables.clone_from(&variables);
                let ended = match self.sys.spawn(command) {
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
            let time = self.sys.now().duration_since(start);
            let output = tail(&String::from_utf8_lossy(&output));
            (
                name,
                Ended {
                    passed,
                    output,
                    time,
                },
            )
        })
    }
}

impl Tasks for Runner<'_> {
    fn run<'a>(
        &'a self,
        request: &'a TaskRequest,
    ) -> BoxFuture<'a, Result<TaskOutcome, ExtensionError>> {
        Box::pin(async move {
            let outputs = BTreeMap::from([(request.task.clone(), request.outputs.clone())]);
            let finished = self
                .run_with(std::slice::from_ref(&request.task), &outputs)
                .await
                .map_err(|error| ExtensionError::new(error.to_string()))?;
            let state = finished
                .into_iter()
                .find(|finished| finished.task == request.task)
                .map(|finished| finished.state)
                .ok_or_else(|| ExtensionError::new(format!("{} did not run", request.task)))?;
            Ok(match state {
                State::Ran => TaskOutcome::Ran,
                State::Cached => TaskOutcome::Cached,
                State::Failed { output } => TaskOutcome::Failed { output },
                State::Skipped { failed } => TaskOutcome::Skipped { failed },
            })
        })
    }
}

/// The task that failed, when `finished` failed or was skipped for it.
fn failure(finished: &Finished) -> Option<TaskName> {
    match &finished.state {
        State::Failed { .. } => Some(finished.task.clone()),
        State::Skipped { failed } => Some(failed.clone()),
        State::Ran | State::Cached => None,
    }
}

fn skipped(task: TaskName, failed: TaskName) -> Finished {
    Finished {
        task,
        state: State::Skipped { failed },
        time: None,
        reason: None,
    }
}

fn cached(task: TaskName) -> Finished {
    Finished {
        task,
        state: State::Cached,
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

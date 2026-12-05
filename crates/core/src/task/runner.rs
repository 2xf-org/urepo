//! Runs tasks in order, and skips what is cached.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::time::Duration;

use futures::StreamExt;
use futures::stream::FuturesUnordered;
use urepo_api::path::{below, inside, join};
use urepo_api::{Config, Project, Task, TaskName, TaskOutcome, Tasks, TasksError};
use urepo_sys::{BoxFuture, Command, Kind, Sys, Variables};

use crate::hash;
use crate::links;
use crate::task::cache::Cache;
use crate::task::error::TaskError;
use crate::task::inputs::{Inputs, Pinned};
use crate::task::order::{self, ByName, Order};
use crate::task::outcome::{Finished, Planned, State};
use crate::task::reason::Reason;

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

/// How many symbolic links the search for the program of a tool follows.
const MOST_LINKS: usize = 16;

/// How a command that ran ended.
struct Ended {
    passed: bool,
    output: String,
    time: Duration,
}

/// What ends in a run: a task, or the install of the dependencies of a
/// workspace.
enum Work {
    Task(TaskName, Ended),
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

/// The tasks of a run, in order, with the inputs and the key of each.
struct Prepared {
    order: Order,
    inputs: BTreeMap<TaskName, Inputs>,
    keys: BTreeMap<TaskName, String>,
}

/// What a project gives each task that reads it.
struct Read {
    files: BTreeMap<String, String>,
    root: BTreeMap<String, String>,
    digest: String,
}

/// Runs the tasks of the projects of one repository.
pub struct Runner<'runner> {
    sys: &'runner dyn Sys,
    root: PathBuf,
    config: &'runner Config,
    projects: ByName<'runner>,
    files: &'runner [String],
    cache: Cache<'runner>,
    cached: BTreeSet<TaskName>,
}

impl<'runner> Runner<'runner> {
    /// A runner for the repository at `root`, with the projects that it
    /// holds and its `files`, that keeps results in the folder `cache`.
    #[must_use]
    pub fn new(
        sys: &'runner dyn Sys,
        root: &Path,
        cache: PathBuf,
        config: &'runner Config,
        projects: &'runner [Project],
        files: &'runner [String],
    ) -> Self {
        let projects = order::by_name(projects);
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
        let mut cached = order::closure(&projects, checks);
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
            projects,
            files,
            cache: Cache::new(sys, cache, root),
            cached,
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
    /// When the tasks cannot be ordered, or when one of them sets something
    /// that this urepo does not run.
    pub fn plan(&self, selected: &[TaskName]) -> Result<Vec<Planned>, TaskError> {
        let prepared = self.prepare(selected)?;
        let planned: Vec<Planned> = prepared
            .order
            .tasks
            .iter()
            .map(|task| {
                let cached = self.cached.contains(task)
                    && self
                        .cache
                        .entry(&prepared.keys[task], self.machine_only(task))
                        .is_some();
                Planned {
                    task: task.clone(),
                    reason: (!cached).then(|| self.why(&prepared, task)),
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
    /// that failed is skipped. Before the first task of a workspace runs,
    /// the dependencies of the workspace are installed, when what they come
    /// from changed.
    ///
    /// The result lists the tasks that ran, failed, or were skipped, in the
    /// order of the run, then the cached tasks by name.
    ///
    /// # Errors
    ///
    /// When the tasks cannot be ordered, when one of them sets something
    /// that this urepo does not run, or when a file that a task reads cannot
    /// be read.
    pub async fn run(&self, selected: &[TaskName]) -> Result<Vec<Finished>, TaskError> {
        let prepared = self.prepare(selected)?;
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
            while let Some(task) = ready.pop_front() {
                let waits = &prepared.order.waits[&task];
                if let Some(failed) = waits.iter().find_map(|wait| failure(&finished[wait])) {
                    done(
                        &mut finished,
                        &mut ready,
                        quiet(task, State::Skipped { failed }),
                    );
                    continue;
                }
                if self.restore(&prepared, &task) {
                    done(&mut finished, &mut ready, quiet(task, State::Cached));
                    continue;
                }
                let project = self.project_of(&task)?;
                let workspace = workspace_id(project);
                match installs.get_mut(&workspace) {
                    Some(Install::Running(parked)) => {
                        parked.push(task);
                        continue;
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
                                Finished {
                                    reason: Some(self.why(&prepared, &task)),
                                    task,
                                    state: State::Failed {
                                        output: output.clone(),
                                    },
                                    time: Some(*time),
                                }
                            }
                        };
                        done(&mut finished, &mut ready, result);
                        continue;
                    }
                    Some(Install::Done) => {}
                    None => {
                        if let Some(install) = self.install(project)? {
                            installs.insert(workspace, Install::Running(vec![task]));
                            running.push(Box::pin(install));
                            continue;
                        }
                        installs.insert(workspace, Install::Done);
                    }
                }
                if running.len() >= limit {
                    ready.push_front(task);
                    break;
                }
                running.push(Box::pin(self.start(task)?));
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
                Work::Task(task, ended) => {
                    let result = self.ended(&prepared, task, ended);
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

    /// Whether the result of `task` came back from the cache, with its
    /// outputs. An entry whose outputs cannot be put back counts as none.
    fn restore(&self, prepared: &Prepared, task: &TaskName) -> bool {
        if !self.cached.contains(task) {
            return false;
        }
        let machine = self.machine_only(task);
        let key = &prepared.keys[task];
        self.cache.entry(key, machine).is_some_and(|entry| {
            self.project_of(task).is_ok_and(|project| {
                self.cache
                    .restore(key, machine, &entry, &self.root.join(&project.path))
                    .is_ok()
            })
        })
    }

    /// Why `task` runs: it is not cached, or what changed since its last run
    /// that passed.
    fn why(&self, prepared: &Prepared, task: &TaskName) -> Reason {
        if !self.cached.contains(task) {
            return Reason::Always;
        }
        let needs: Vec<String> = self
            .projects
            .get(task.project.as_str())
            .map(|project| {
                links::needed(&self.projects, project)
                    .iter()
                    .map(|needed| needed.name.clone())
                    .collect()
            })
            .unwrap_or_default();
        prepared.inputs[task].reason(self.cache.last(task).as_ref(), &needs)
    }

    /// The result of `task`, which ran and ended, kept when it passed and is
    /// cached.
    fn ended(&self, prepared: &Prepared, task: TaskName, ended: Ended) -> Finished {
        let reason = self.why(prepared, &task);
        if ended.passed && self.cached.contains(&task) {
            let inputs = &prepared.inputs[&task];
            let outputs = self
                .projects
                .get(task.project.as_str())
                .and_then(|project| project.task(&task.task))
                .map(|found| found.outputs.clone())
                .unwrap_or_default();
            if let Ok(project) = self.project_of(&task) {
                // A cache that cannot be written never fails a run.
                let folder = self.root.join(&project.path);
                let machine = self.machine_only(&task);
                let _saved = self
                    .cache
                    .save(&prepared.keys[&task], machine, &folder, &outputs);
                let _kept = self.cache.set_last(&task, inputs);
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
            task,
            state,
            time: Some(ended.time),
            reason: Some(reason),
        }
    }

    /// Whether the result of `task` stays on this machine: a task with
    /// `secrets`.
    fn machine_only(&self, task: &TaskName) -> bool {
        self.projects
            .get(task.project.as_str())
            .and_then(|project| project.task(&task.task))
            .is_some_and(|found| !found.secrets.is_empty())
    }

    /// Orders `selected` with what they wait for, and works out the inputs
    /// and the key of each.
    fn prepare(&self, selected: &[TaskName]) -> Result<Prepared, TaskError> {
        let order = order::order(&self.projects, selected)?;
        let owned = self.owned();
        let path_hash = hash::json(&self.sys.variable("PATH"));
        let mut read: BTreeMap<String, Read> = BTreeMap::new();
        let mut queue: Vec<&Project> = order
            .tasks
            .iter()
            .filter_map(|task| self.projects.get(task.project.as_str()).copied())
            .collect();
        while let Some(project) = queue.pop() {
            if read.contains_key(&project.name) {
                continue;
            }
            let files = owned
                .get(project.path.as_str())
                .map_or(&[][..], Vec::as_slice);
            read.insert(project.name.clone(), self.read(project, files)?);
            queue.extend(
                project
                    .needs
                    .iter()
                    .filter_map(|link| self.projects.get(link.project.as_str()).copied()),
            );
        }
        let mut deeps: BTreeMap<String, String> = BTreeMap::new();
        let mut inputs: BTreeMap<TaskName, Inputs> = BTreeMap::new();
        let mut keys: BTreeMap<TaskName, String> = BTreeMap::new();
        for name in &order.tasks {
            let (project, task) = self.task(name)?;
            if let Some(what) = project.unsupported.first().or(task.unsupported.first()) {
                return Err(TaskError::Unsupported { what: what.clone() });
            }
            let needs = project
                .needs
                .iter()
                .filter_map(|link| {
                    let deep = deep(&self.projects, &read, &mut deeps, &link.project)?;
                    Some((link.project.clone(), deep))
                })
                .collect();
            let waits = order.waits[name]
                .iter()
                .map(|wait| (wait.to_string(), keys[wait].clone()))
                .collect();
            let mut env: BTreeMap<String, String> = self
                .config
                .env
                .iter()
                .map(|(variable, value)| (variable.clone(), hash::bytes(value.as_bytes())))
                .collect();
            for variable in &task.env {
                env.insert(variable.clone(), hash::json(&self.sys.variable(variable)));
            }
            env.insert("PATH".to_owned(), path_hash.clone());
            let own = &read[&project.name];
            let found = Inputs {
                command: task.run.clone(),
                keys: BTreeMap::from([
                    ("after".to_owned(), task.after.clone()),
                    ("outputs".to_owned(), task.outputs.clone()),
                    ("env".to_owned(), task.env.clone()),
                    ("secrets".to_owned(), task.secrets.clone()),
                ]),
                files: own.files.clone(),
                root: own.root.clone(),
                needs,
                waits,
                tools: self.tools(task),
                env,
                platform: self.sys.platform().to_string(),
            };
            keys.insert(name.clone(), found.key());
            inputs.insert(name.clone(), found);
        }
        Ok(Prepared {
            order,
            inputs,
            keys,
        })
    }

    /// The files of the repository by the folder of the project that holds
    /// them: the deepest project above each file.
    fn owned(&self) -> BTreeMap<&'runner str, Vec<&'runner str>> {
        let folders: BTreeSet<&str> = self
            .projects
            .values()
            .map(|project| project.path.as_str())
            .collect();
        let mut owned: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for file in self.files {
            let mut folder = file.as_str();
            let owner = loop {
                match folder.rsplit_once('/') {
                    Some((parent, _)) => {
                        folder = parent;
                        if folders.contains(folder) {
                            break Some(folder);
                        }
                    }
                    None => break folders.contains(".").then_some("."),
                }
            };
            if let Some(owner) = owner {
                owned.entry(owner).or_default().push(file);
            }
        }
        owned
    }

    /// The files of `project`, which `files` holds, and the root files of
    /// its workspace, each with its hash, and one hash of both.
    ///
    /// The outputs of the tasks of the project are left out. A lockfile is
    /// what stands for the locked packages of the project, when its language
    /// gives that.
    fn read(&self, project: &Project, files: &[&str]) -> Result<Read, TaskError> {
        let outputs: BTreeSet<&str> = project
            .tasks
            .iter()
            .flat_map(|task| task.outputs.iter().map(String::as_str))
            .collect();
        let mut hashes = BTreeMap::new();
        for file in files {
            let Some(relative) = below(file, &project.path) else {
                continue;
            };
            if !outputs.iter().any(|output| inside(relative, output))
                && let Some(found) = self.file(file)?
            {
                hashes.insert(relative.to_owned(), found);
            }
        }
        let files = hashes;
        let workspace = &project.workspace;
        let mut root = BTreeMap::new();
        for name in &workspace.files {
            let path = join(&workspace.path, name);
            let found = match (&workspace.lockfile, &project.locked) {
                (Some(lockfile), Some(locked)) if lockfile == name => {
                    Some(format!("locked {locked}"))
                }
                _ => self.file(&path)?,
            };
            if let Some(found) = found {
                root.insert(path, found);
            }
        }
        let digest = hash::json(&(&files, &root));
        Ok(Read {
            files,
            root,
            digest,
        })
    }

    /// The hash of the file `path`, from the root, or `None` when nothing is
    /// there. A file is its bytes and its executable bit. A symbolic link is
    /// its target, which is never followed. A folder, such as a submodule,
    /// is only a folder.
    fn file(&self, path: &str) -> Result<Option<String>, TaskError> {
        let full = self.root.join(path);
        let Some(metadata) = self.sys.metadata(&full)? else {
            return Ok(None);
        };
        Ok(Some(match metadata.kind {
            Kind::Link => {
                let target = self.sys.read_link(&full)?;
                format!("link {}", target.to_string_lossy())
            }
            Kind::Folder => "folder".to_owned(),
            Kind::File => {
                let bytes = match self.sys.read(&full) {
                    Ok(bytes) => bytes,
                    Err(urepo_sys::Error::NotFound { .. }) => return Ok(None),
                    Err(error) => return Err(error.into()),
                };
                let mode = if metadata.executable { "x" } else { "-" };
                format!("{mode} {}", hash::bytes(&bytes))
            }
        }))
    }

    /// For each pinned tool that `task` reads, its version and the program
    /// that `PATH` gives, after symbolic links, or `none`. A task runs the
    /// programs of `PATH`, so its key holds the programs too.
    fn tools(&self, task: &Task) -> BTreeMap<String, Pinned> {
        let separator = self.sys.platform().operating_system.path_separator();
        let path = self.sys.variable("PATH").unwrap_or_default();
        self.config
            .tools
            .iter()
            .filter(|tool| task.tools.contains(&tool.name))
            .map(|tool| {
                let program = path
                    .split(separator)
                    .filter(|folder| !folder.is_empty())
                    .find_map(|folder| self.program(&Path::new(folder).join(&tool.name)))
                    .unwrap_or_else(|| "none".to_owned());
                let pinned = Pinned {
                    version: tool.version.clone(),
                    program,
                };
                (tool.name.clone(), pinned)
            })
            .collect()
    }

    /// The program at `path` after its symbolic links, or `None` when no
    /// file is there.
    fn program(&self, path: &Path) -> Option<String> {
        let mut path = path.to_path_buf();
        for _ in 0..MOST_LINKS {
            match self.sys.metadata(&path).ok()?? {
                metadata if metadata.kind == Kind::Link => {
                    let target = self.sys.read_link(&path).ok()?;
                    path = path
                        .parent()
                        .map_or(target.clone(), |folder| folder.join(target));
                }
                metadata if metadata.kind == Kind::File => {
                    return Some(path.to_string_lossy().into_owned());
                }
                _ => return None,
            }
        }
        None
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
    /// of `task`.
    fn variables(&self, task: Option<&Task>) -> BTreeMap<String, String> {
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
        variables.into()
    }

    /// The install of the dependencies of the workspace of `project`, or
    /// `None` when its language installs nothing, or when they were
    /// installed from the manifests and the lockfile that it has now.
    fn install(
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
        if self.cache.installed(&id).as_deref() == Some(key.as_str()) {
            return Ok(None);
        }
        let folder = self.root.join(&workspace.path);
        let variables = self.variables(None);
        let sys = self.sys;
        let cache = &self.cache;
        Ok(Some(async move {
            let mut ended =
                commands(sys, std::slice::from_ref(&command), &folder, &variables).await;
            if ended.passed {
                // An install that cannot be noted runs again next time.
                let _kept = cache.set_installed(&id, &key);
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

    /// The commands of `name`, one after another, in the folder of its
    /// project.
    fn start(&self, name: TaskName) -> Result<impl Future<Output = Work> + Send + '_, TaskError> {
        let (project, task) = self.task(&name)?;
        let folder = self.root.join(&project.path);
        let variables = self.variables(Some(task));
        Ok(async move {
            let ended = commands(self.sys, &task.run, &folder, &variables).await;
            Work::Task(name, ended)
        })
    }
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
            let finished = Runner::run(self, std::slice::from_ref(task))
                .await
                .map_err(|error| failed(error.to_string()))?;
            let state = finished
                .into_iter()
                .find(|finished| &finished.task == task)
                .map(|finished| finished.state)
                .ok_or_else(|| failed(format!("{task} did not run")))?;
            Ok(match state {
                State::Ran => TaskOutcome::Ran,
                State::Cached => TaskOutcome::Cached,
                State::Failed { output } => TaskOutcome::Failed { output },
                State::Skipped { failed } => TaskOutcome::Skipped { failed },
            })
        })
    }
}

/// The hash of the files of the project `name`, of the root files of its
/// workspace, and of the same of each project that it needs, directly or
/// through another, kept in `deeps`. Each project of `read` that `name`
/// needs is there.
///
/// Projects that need each other in a circle share one hash, of all of their
/// files. So the hash of a project changes when a file of a project that it
/// needs changes, and each project is hashed one time.
fn deep(
    projects: &ByName<'_>,
    read: &BTreeMap<String, Read>,
    deeps: &mut BTreeMap<String, String>,
    name: &str,
) -> Option<String> {
    if !deeps.contains_key(name) {
        read.get(name)?;
        let mut circles = Circles {
            projects,
            read,
            deeps,
            index: BTreeMap::new(),
            low: BTreeMap::new(),
            open: Vec::new(),
            calls: Vec::new(),
        };
        circles.walk(name);
    }
    deeps.get(name).cloned()
}

/// A walk of the links between projects that finds the projects that need
/// each other in a circle, and hashes each circle after the circles that it
/// needs, as Tarjan's algorithm does.
struct Circles<'walk, 'projects> {
    projects: &'walk ByName<'projects>,
    read: &'walk BTreeMap<String, Read>,
    deeps: &'walk mut BTreeMap<String, String>,
    index: BTreeMap<String, usize>,
    low: BTreeMap<String, usize>,
    open: Vec<String>,
    calls: Vec<(String, Vec<String>, usize)>,
}

impl Circles<'_, '_> {
    /// The projects that `name` needs directly, among those that were read.
    fn next(&self, name: &str) -> Vec<String> {
        self.projects.get(name).map_or_else(Vec::new, |project| {
            project
                .needs
                .iter()
                .filter(|link| self.read.contains_key(&link.project))
                .map(|link| link.project.clone())
                .collect()
        })
    }

    fn visit(&mut self, name: String) {
        let count = self.index.len();
        self.index.insert(name.clone(), count);
        self.low.insert(name.clone(), count);
        self.open.push(name.clone());
        let children = self.next(&name);
        self.calls.push((name, children, 0));
    }

    fn walk(&mut self, name: &str) {
        self.visit(name.to_owned());
        while let Some((top, children, position)) = self.calls.last_mut() {
            let top = top.clone();
            if let Some(child) = children.get(*position).cloned() {
                *position += 1;
                if self.deeps.contains_key(&child) {
                    continue;
                }
                match self.index.get(&child).copied() {
                    None => self.visit(child),
                    Some(child_index) if self.open.contains(&child) => {
                        let lowest = self.low[&top].min(child_index);
                        self.low.insert(top, lowest);
                    }
                    Some(_) => {}
                }
                continue;
            }
            self.calls.pop();
            if let Some((parent, _, _)) = self.calls.last() {
                let lowest = self.low[parent].min(self.low[&top]);
                self.low.insert(parent.clone(), lowest);
            }
            if self.low[&top] == self.index[&top] {
                self.close(&top);
            }
        }
    }

    /// Hashes the circle whose first project is `first`, now that each
    /// circle that it needs has its hash.
    fn close(&mut self, first: &str) {
        let mut members = Vec::new();
        while let Some(member) = self.open.pop() {
            let done = member == first;
            members.push(member);
            if done {
                break;
            }
        }
        members.sort();
        let own: Vec<&str> = members
            .iter()
            .map(|member| self.read[member].digest.as_str())
            .collect();
        let mut needed: Vec<String> = members
            .iter()
            .flat_map(|member| self.next(member))
            .filter(|child| !members.contains(child))
            .filter_map(|child| self.deeps.get(&child).cloned())
            .collect();
        needed.sort_unstable();
        needed.dedup();
        let digest = hash::json(&(own, needed));
        for member in members {
            self.deeps.insert(member, digest.clone());
        }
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

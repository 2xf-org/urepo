//! The key of each task of a run, from what it reads.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use urepo_api::path::{below, inside, join};
use urepo_api::{Config, ExtensionError, Key, Keys, Project, Reason, Task, TaskName, Tools, Waits};
use urepo_sys::{BoxFuture, Kind, Sys};

use crate::hash;
use crate::links::{self, ByName};
use crate::task::change::inputs::{Inputs, Pinned};

/// What a project gives each task that reads it.
struct Read {
    files: BTreeMap<String, String>,
    root: BTreeMap<String, String>,
    digest: String,
}

/// What the tasks of one repository read, and the key of each.
pub struct Change<'change> {
    sys: &'change dyn Sys,
    root: PathBuf,
    config: &'change Config,
    projects: ByName<'change>,
    files: &'change [String],
    tools: &'change dyn Tools,
}

impl<'change> Change<'change> {
    /// What the tasks of `projects` read, in the repository at `root` that
    /// holds `files`, with the programs that `tools` gives.
    #[must_use]
    pub fn new(
        sys: &'change dyn Sys,
        root: &Path,
        config: &'change Config,
        projects: &'change [Project],
        files: &'change [String],
        tools: &'change dyn Tools,
    ) -> Self {
        Self {
            sys,
            root: root.to_path_buf(),
            config,
            projects: links::by_name(projects),
            files,
            tools,
        }
    }

    /// The inputs of each task of `order`, each after the tasks that it
    /// waits for.
    async fn inputs(
        &self,
        order: &[Waits],
    ) -> Result<BTreeMap<TaskName, (Inputs, String)>, ExtensionError> {
        let owned = self.owned();
        let mut read: BTreeMap<String, Read> = BTreeMap::new();
        let mut queue: Vec<&Project> = order
            .iter()
            .filter_map(|waits| self.projects.get(waits.task.project.as_str()).copied())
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
        let mut found: BTreeMap<TaskName, (Inputs, String)> = BTreeMap::new();
        for waits in order {
            let name = &waits.task;
            let (project, task) = self.task(name)?;
            let needs = project
                .needs
                .iter()
                .filter_map(|link| {
                    let deep = deep(&self.projects, &read, &mut deeps, &link.project)?;
                    Some((link.project.clone(), deep))
                })
                .collect();
            let mut waited = BTreeMap::new();
            for wait in &waits.waits {
                let key = found.get(wait).map(|(_, key)| key.clone()).ok_or_else(|| {
                    ExtensionError::new(format!(
                        "{name} waits for {wait}, which comes after it\n  fix: report it with the command that you ran"
                    ))
                })?;
                waited.insert(wait.to_string(), key);
            }
            let mut env: BTreeMap<String, String> = self
                .config
                .env
                .iter()
                .map(|(variable, value)| (variable.clone(), hash::bytes(value.as_bytes())))
                .collect();
            for variable in &task.env {
                env.insert(variable.clone(), hash::json(&self.sys.variable(variable)));
            }
            let programs = self.tools.programs(project, task).await?;
            env.insert(
                "PATH".to_owned(),
                hash::json(&(&programs.path, hash::bytes(programs.shell.as_bytes()))),
            );
            let own = &read[&project.name];
            let inputs = Inputs {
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
                waits: waited,
                tools: programs
                    .pinned
                    .into_iter()
                    .map(|pinned| {
                        let read = Pinned {
                            version: pinned.version,
                            program: pinned.program,
                        };
                        (pinned.name, read)
                    })
                    .collect(),
                env,
                platform: self.sys.platform().to_string(),
            };
            let key = inputs.key();
            found.insert(name.clone(), (inputs, key));
        }
        Ok(found)
    }

    /// The files of the repository by the folder of the project that holds
    /// them: the deepest project above each file.
    fn owned(&self) -> BTreeMap<&'change str, Vec<&'change str>> {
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
    /// The outputs of the tasks of the project are left out, by their exact
    /// names: a task reads the outputs of a task of its project only through
    /// the key of a task that it waits for. A lockfile is what stands for the locked packages
    /// of the project, when its language gives that.
    fn read(&self, project: &Project, files: &[&str]) -> Result<Read, ExtensionError> {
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
    fn file(&self, path: &str) -> Result<Option<String>, ExtensionError> {
        let full = self.root.join(path);
        let unreadable = |error: urepo_sys::Error| {
            ExtensionError::new(format!(
                "cannot read {path}: {error}\n  fix: give urepo the right to read {path}"
            ))
        };
        let Some(metadata) = self.sys.metadata(&full).map_err(unreadable)? else {
            return Ok(None);
        };
        Ok(Some(match metadata.kind {
            Kind::Link => {
                let target = self.sys.read_link(&full).map_err(unreadable)?;
                format!("link {}", target.to_string_lossy())
            }
            Kind::Folder => "folder".to_owned(),
            Kind::File => {
                let bytes = match self.sys.read(&full) {
                    Ok(bytes) => bytes,
                    Err(urepo_sys::Error::NotFound { .. }) => return Ok(None),
                    Err(error) => return Err(unreadable(error)),
                };
                let mode = if metadata.executable { "x" } else { "-" };
                format!("{mode} {}", hash::bytes(&bytes))
            }
        }))
    }

    fn task(&self, name: &TaskName) -> Result<(&'change Project, &'change Task), ExtensionError> {
        let missing = || {
            ExtensionError::new(format!(
                "{name} is not a task\n  fix: urepo list {}",
                name.project
            ))
        };
        let project = self
            .projects
            .get(name.project.as_str())
            .copied()
            .ok_or_else(missing)?;
        let task = project.task(&name.task).ok_or_else(missing)?;
        Ok((project, task))
    }
}

impl Keys for Change<'_> {
    fn keys<'a>(
        &'a self,
        order: &'a [Waits],
    ) -> BoxFuture<'a, Result<BTreeMap<TaskName, Key>, ExtensionError>> {
        Box::pin(async move {
            let found = self.inputs(order).await?;
            Ok(found
                .into_iter()
                .map(|(task, (inputs, key))| {
                    let inputs = serde_json::to_value(&inputs).expect("inputs are JSON");
                    (task, Key { key, inputs })
                })
                .collect())
        })
    }

    fn reason(&self, task: &TaskName, now: &Key, last: Option<&serde_json::Value>) -> Reason {
        let Ok(now) = serde_json::from_value::<Inputs>(now.inputs.clone()) else {
            return Reason::FirstRun;
        };
        let last = last.and_then(|last| serde_json::from_value::<Inputs>(last.clone()).ok());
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
        now.reason(last.as_ref(), &needs)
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

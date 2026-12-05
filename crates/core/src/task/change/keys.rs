//! The key of a task, from what it reads at the moment that it starts.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use urepo_api::path::{below, inside, join, resolve};
use urepo_api::{
    Config, ExtensionError, FILE, Key, Keys, Project, Reason, Task, TaskName, TaskNow, Tools,
};
use urepo_sys::{BoxFuture, Kind, Sys};

use crate::hash;
use crate::links::{self, ByName};
use crate::task::change::inputs::{Inputs, Pinned};
use crate::task::command;
use crate::task::variables::{self, Asked};

/// The name of the folder of a git repository, which no task reads.
const GIT: &str = ".git";

/// What a folder reads as.
const FOLDER: &str = "folder";

/// What an entry of `inputs` names, as paths from the root.
enum Named {
    /// A file, or each file below a folder.
    Path(String),
    /// Each file below `folder` that `matcher` matches.
    Pattern {
        folder: String,
        matcher: globset::GlobMatcher,
    },
}

impl Named {
    /// Whether `file`, from the root, is among what it names.
    fn holds(&self, file: &str) -> bool {
        match self {
            Self::Path(path) => inside(file, path),
            Self::Pattern { matcher, .. } => matcher.is_match(file),
        }
    }
}

/// What a project gives each task that reads it.
#[derive(Clone)]
struct Read {
    files: BTreeMap<String, String>,
    root: BTreeMap<String, String>,
    digest: String,
}

/// What the tasks of one repository read, and the key of each.
pub struct Reader<'reader> {
    sys: &'reader dyn Sys,
    root: PathBuf,
    config: &'reader Config,
    projects: ByName<'reader>,
    tracked: BTreeSet<&'reader str>,
    outputs: Vec<String>,
    tools: &'reader dyn Tools,
    /// What each project gave a plan, which keys every task at one moment,
    /// by the list of files that it was read from, so a plan reads each
    /// project one time.
    planned: Mutex<(Vec<String>, BTreeMap<String, Read>)>,
}

impl<'reader> Reader<'reader> {
    /// What the tasks of `projects` read, in the repository at `root`, where
    /// git tracks `tracked`, with the programs that `tools` gives.
    #[must_use]
    pub fn new(
        sys: &'reader dyn Sys,
        root: &Path,
        config: &'reader Config,
        projects: &'reader [Project],
        tracked: &'reader [String],
        tools: &'reader dyn Tools,
    ) -> Self {
        let outputs = projects
            .iter()
            .flat_map(|project| {
                project.tasks.iter().flat_map(|task| {
                    task.outputs
                        .iter()
                        .map(|output| join(&project.path, output))
                })
            })
            .collect();
        Self {
            sys,
            root: root.to_path_buf(),
            config,
            projects: links::by_name(projects),
            tracked: tracked.iter().map(String::as_str).collect(),
            outputs,
            tools,
            planned: Mutex::default(),
        }
    }

    /// What `now` reads.
    async fn inputs(&self, now: TaskNow<'_>) -> Result<Inputs, ExtensionError> {
        let (project, task) = self.task(now.task)?;
        let mut read: BTreeMap<String, Read> = BTreeMap::new();
        read.insert(
            project.name.clone(),
            self.read_now(project, Some(task), &now)?,
        );
        for needed in links::needed(&self.projects, project) {
            read.insert(needed.name.clone(), self.read_now(needed, None, &now)?);
        }
        let mut deeps: BTreeMap<String, String> = BTreeMap::new();
        let needs = project
            .needs
            .iter()
            .filter_map(|link| {
                let deep = deep(&self.projects, &read, &mut deeps, &link.project)?;
                Some((link.project.clone(), deep))
            })
            .collect();
        let programs = if now.planned {
            self.tools.planned(project, task).await?
        } else {
            self.tools.programs(project, task).await?
        };
        let given = variables::given(
            self.sys,
            self.config,
            Asked {
                task: Some(task),
                shard: now.shard,
                programs: &programs,
                ports: &[],
            },
        );
        let own = read.remove(&project.name).unwrap_or(Read {
            files: BTreeMap::new(),
            root: BTreeMap::new(),
            digest: String::new(),
        });
        Ok(Inputs {
            urepo: env!("CARGO_PKG_VERSION").to_owned(),
            project: project.path.clone(),
            task: task.name.clone(),
            command: command::lines(task, now.passed),
            keys: keys_of(task),
            shard: now.shard.map(|shard| shard.to_string()),
            files: own.files,
            root: own.root,
            needs,
            waits: now
                .waits
                .iter()
                .map(|(task, key)| (task.to_string(), key.clone()))
                .collect(),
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
            env: given
                .read
                .into_iter()
                .map(|(name, value)| (name, hash::bytes(value.as_bytes())))
                .collect(),
            platform: self.sys.platform().to_string(),
        })
    }

    /// [`read`](Self::read) of `project` for `task` in the files of `now`,
    /// one time for each project in a plan.
    fn read_now(
        &self,
        project: &Project,
        task: Option<&Task>,
        now: &TaskNow<'_>,
    ) -> Result<Read, ExtensionError> {
        if !now.planned {
            return self.read(project, task, now.files);
        }
        let name = format!("{}\0{:?}", project.name, task.map(|task| &task.inputs));
        {
            let mut planned = self.planned.lock().unwrap_or_else(PoisonError::into_inner);
            if planned.0 != now.files {
                *planned = (now.files.to_vec(), BTreeMap::new());
            }
            if let Some(found) = planned.1.get(&name) {
                return Ok(found.clone());
            }
        }
        let found = self.read(project, task, now.files)?;
        self.planned
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .1
            .insert(name, found.clone());
        Ok(found)
    }

    /// The files of `project` in `files`, the root files of its workspace,
    /// each with its hash, and one hash of both. `task`, when given, adds
    /// and leaves out the files of its `inputs`.
    ///
    /// A project reads each file below its folder, also in the folder of a
    /// project inside it. A file that git does not track, in an output of a
    /// task by its exact name, is left out: a task reads the outputs of another task only
    /// through the key of a task that it waits for. A folder in `files`,
    /// such as a submodule, is read as the files in it. A manifest link to a
    /// folder that is no project, written with a `/` at its end, adds each
    /// file of that folder.
    fn read(
        &self,
        project: &Project,
        task: Option<&Task>,
        files: &[String],
    ) -> Result<Read, ExtensionError> {
        let mut paths: BTreeSet<String> = BTreeSet::new();
        let mut left_out: Vec<Named> = Vec::new();
        for file in below_folder(files, &project.path) {
            if !self.tracked.contains(file.as_str())
                && self.outputs.iter().any(|output| inside(file, output))
            {
                continue;
            }
            paths.extend(self.walk(file)?);
        }
        for link in &project.needs {
            if let Some(folder) = link.project.strip_suffix('/') {
                for file in below_folder(files, folder) {
                    paths.extend(self.walk(file)?);
                }
            }
        }
        if let Some(task) = task {
            for input in &task.inputs {
                let (leaves, entry) = match input.strip_prefix('!') {
                    Some(entry) => (true, entry),
                    None => (false, input.as_str()),
                };
                let named = self.input(project, task, input, entry)?;
                if leaves {
                    left_out.push(named);
                    continue;
                }
                let found = match &named {
                    Named::Path(path) => self.walk(path)?,
                    Named::Pattern { folder, matcher } => self
                        .walk(folder)?
                        .into_iter()
                        .filter(|file| matcher.is_match(file))
                        .collect(),
                };
                if let Named::Path(path) = &named
                    && found.len() == 1
                    && self.file(path)?.is_none()
                {
                    return Err(self.bad_input(
                        project,
                        task,
                        &format!("names {input}, which is not there"),
                        "write a file or folder that is there, or a pattern with *",
                    ));
                }
                paths.extend(found);
            }
        }
        paths.retain(|file| !left_out.iter().any(|left| left.holds(file)));
        let mut hashes = BTreeMap::new();
        for file in &paths {
            if let Some(found) = self.file(file)? {
                hashes.insert(relative(file, &project.path), found);
            }
        }
        let mut root = self.root_files(project, files)?;
        root.retain(|file, _| !left_out.iter().any(|left| left.holds(file)));
        let digest = hash::json(&(&hashes, &root));
        Ok(Read {
            files: hashes,
            root,
            digest,
        })
    }

    /// The root files of the workspace of `project`, each with its hash:
    /// each file that its language names, and each other file at the top of
    /// the folder of the workspace, but `urepo.toml`. The lockfile is what
    /// stands for the locked packages of the project, when its language
    /// gives that.
    fn root_files(
        &self,
        project: &Project,
        files: &[String],
    ) -> Result<BTreeMap<String, String>, ExtensionError> {
        let workspace = &project.workspace;
        let mut names: BTreeSet<String> = workspace
            .files
            .iter()
            .map(|name| join(&workspace.path, name))
            .collect();
        for file in below_folder(files, &workspace.path) {
            let top = below(file, &workspace.path).is_some_and(|name| !name.contains('/'));
            if top && file != FILE {
                names.insert(file.clone());
            }
        }
        let lockfile = workspace
            .lockfile
            .as_ref()
            .map(|name| join(&workspace.path, name));
        let mut root = BTreeMap::new();
        for path in names {
            let found = match &project.locked {
                Some(locked) if lockfile.as_ref() == Some(&path) => {
                    Some(format!("locked {locked}"))
                }
                _ => self.file(&path)?,
            };
            if let Some(found) = found.filter(|found| found != FOLDER) {
                root.insert(path, found);
            }
        }
        Ok(root)
    }

    /// What the entry `input` of `inputs` of `task` of `project`, written
    /// `entry` with no `!`, names: a path from the folder of the project,
    /// or from the root with a leading `/`, or a pattern with `*` and `**`.
    fn input(
        &self,
        project: &Project,
        task: &Task,
        input: &str,
        entry: &str,
    ) -> Result<Named, ExtensionError> {
        let resolved = match entry.strip_prefix('/') {
            Some(entry) => resolve(".", entry),
            None => resolve(&project.path, entry),
        };
        let outside = || {
            self.bad_input(
                project,
                task,
                &format!("names {input}, which is outside the repository"),
                "write a path inside the repository, from the folder of the project, or from the root with a leading /",
            )
        };
        let path = resolved.ok_or_else(outside)?;
        if !entry.contains('*') {
            return Ok(Named::Path(path));
        }
        let folder = path
            .split('/')
            .take_while(|part| !part.contains('*'))
            .collect::<Vec<_>>()
            .join("/");
        let matcher = globset::GlobBuilder::new(&path)
            .literal_separator(true)
            .build()
            .map_err(|error| {
                self.bad_input(
                    project,
                    task,
                    &format!("names {input}, which is not a pattern: {error}"),
                    "write * for any name, and ** for any folders",
                )
            })?
            .compile_matcher();
        Ok(Named::Pattern {
            folder: if folder.is_empty() {
                ".".to_owned()
            } else {
                folder
            },
            matcher,
        })
    }

    /// The error of an entry of `inputs` of `task` of `project`, at its line
    /// of the file.
    fn bad_input(
        &self,
        project: &Project,
        task: &Task,
        problem: &str,
        fix: &str,
    ) -> ExtensionError {
        let keys = [
            format!("project.{}.task.{}.inputs", project.name, task.name),
            format!("lang.{}.task.{}.inputs", project.lang, task.name),
        ];
        let place = keys
            .iter()
            .find_map(|key| Some((key, self.config.line(key)?)))
            .map_or_else(|| FILE.to_owned(), |(_, line)| format!("{FILE}:{line}"));
        ExtensionError::new(format!(
            "{place}: inputs of {}:{} {problem}\n  fix: {fix}",
            project.name, task.name
        ))
    }

    /// `path`, from the root, when it is not a folder, or else each file
    /// below it. No symbolic link is followed, and no folder `.git` is read.
    fn walk(&self, path: &str) -> Result<Vec<String>, ExtensionError> {
        let mut found = Vec::new();
        let mut queue = vec![path.to_owned()];
        while let Some(path) = queue.pop() {
            let full = self.root.join(&path);
            let metadata = self
                .sys
                .metadata(&full)
                .map_err(|error| unreadable(&path, &error))?;
            match metadata.map(|metadata| metadata.kind) {
                Some(Kind::Folder) => {
                    let entries = self
                        .sys
                        .list(&full)
                        .map_err(|error| unreadable(&path, &error))?;
                    queue.extend(
                        entries
                            .into_iter()
                            .filter(|entry| entry.name != GIT)
                            .map(|entry| join(&path, &entry.name)),
                    );
                }
                Some(Kind::File | Kind::Link) | None => found.push(path),
            }
        }
        Ok(found)
    }

    /// The hash of the file `path`, from the root, or `None` when nothing is
    /// there. A name that is not UTF-8 is an error. A file is its bytes and
    /// its executable bit. A symbolic link is its target, which is never
    /// followed.
    fn file(&self, path: &str) -> Result<Option<String>, ExtensionError> {
        if path.contains(char::REPLACEMENT_CHARACTER) {
            // git gave a name that is not UTF-8 with a replacement in it, so
            // the file on the disk is not this path.
            return Err(ExtensionError::new(format!(
                "cannot read {path}: its name is not UTF-8\n  fix: rename the file to a name in UTF-8"
            )));
        }
        let full = self.root.join(path);
        let unreadable = |error: urepo_sys::Error| unreadable(path, &error);
        let Some(metadata) = self.sys.metadata(&full).map_err(unreadable)? else {
            return Ok(None);
        };
        Ok(Some(match metadata.kind {
            Kind::Link => {
                let target = self.sys.read_link(&full).map_err(unreadable)?;
                format!(
                    "link {}",
                    hash::bytes(target.as_os_str().as_encoded_bytes())
                )
            }
            Kind::Folder => FOLDER.to_owned(),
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

    fn task(&self, name: &TaskName) -> Result<(&'reader Project, &'reader Task), ExtensionError> {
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

impl Keys for Reader<'_> {
    fn key<'a>(&'a self, now: TaskNow<'a>) -> BoxFuture<'a, Result<Key, ExtensionError>> {
        Box::pin(async move {
            let inputs = self.inputs(now).await?;
            let key = inputs.key();
            let inputs = serde_json::to_value(&inputs).expect("inputs are JSON");
            Ok(Key { key, inputs })
        })
    }

    fn reason(&self, task: &TaskName, now: &Key, last: Option<&serde_json::Value>) -> Reason {
        let Ok(now) = serde_json::from_value::<Inputs>(now.inputs.clone()) else {
            return Reason::FirstRun;
        };
        let last = match last.map(|last| serde_json::from_value::<Inputs>(last.clone())) {
            None => None,
            Some(Ok(last)) => Some(last),
            // What another urepo noted, in a form that this one cannot read.
            Some(Err(_)) => return Reason::Urepo,
        };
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

/// Every key of `task` beside its command, by key.
fn keys_of(task: &Task) -> BTreeMap<String, Vec<String>> {
    let one = |value: String| vec![value];
    let mut keys = BTreeMap::from([
        ("after".to_owned(), task.after.clone()),
        ("outputs".to_owned(), task.outputs.clone()),
        ("env".to_owned(), task.env.clone()),
        ("secrets".to_owned(), task.secrets.clone()),
        ("inputs".to_owned(), task.inputs.clone()),
        ("services".to_owned(), one(task.services.to_string())),
        ("shards".to_owned(), one(task.shards.to_string())),
        ("retries".to_owned(), one(task.retries.to_string())),
        ("runner".to_owned(), task.runner.iter().cloned().collect()),
    ]);
    if let Some(together) = &task.together {
        let mut run = together.run.clone();
        run.push(together.each.clone());
        keys.insert("together".to_owned(), run);
    }
    keys
}

/// The paths of `files`, which is sorted, that are `folder` or below it.
fn below_folder<'files>(files: &'files [String], folder: &str) -> Vec<&'files String> {
    if folder == "." {
        return files.iter().collect();
    }
    let itself = files
        .binary_search_by(|file| file.as_str().cmp(folder))
        .ok()
        .map(|found| &files[found]);
    let first = format!("{folder}/");
    let after = format!("{folder}0");
    let start = files.partition_point(|file| file.as_str() < first.as_str());
    let end = files.partition_point(|file| file.as_str() < after.as_str());
    itself.into_iter().chain(&files[start..end]).collect()
}

/// `file`, from the root, as a path from `folder`, with `..` for a file
/// outside it.
fn relative(file: &str, folder: &str) -> String {
    if let Some(inside) = below(file, folder) {
        return inside.to_owned();
    }
    let up = folder.split('/').filter(|name| *name != ".").count();
    format!("{}{file}", "../".repeat(up))
}

fn unreadable(path: &str, error: &urepo_sys::Error) -> ExtensionError {
    ExtensionError::new(format!(
        "cannot read {path}: {error}\n  fix: give urepo the right to read {path}"
    ))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_files_of_a_folder_are_a_range_of_the_sorted_list() {
        let files: Vec<String> = [
            "a.txt", "ab/x", "ab0", "b/x", "b/y/z", "b0/x", "b-c/x", "v", "v.txt", "v/w",
        ]
        .map(str::to_owned)
        .to_vec();
        let mut sorted = files.clone();
        sorted.sort();
        assert_eq!(below_folder(&sorted, "b"), ["b/x", "b/y/z"]);
        assert_eq!(below_folder(&sorted, "ab"), ["ab/x"]);
        assert_eq!(below_folder(&sorted, "v"), ["v", "v/w"]);
        assert_eq!(below_folder(&sorted, ".").len(), files.len());
    }

    #[test]
    fn a_file_outside_the_folder_reads_with_dots() {
        assert_eq!(relative("a/x.py", "a"), "x.py");
        assert_eq!(relative("shared/s.txt", "a/b"), "../../shared/s.txt");
        assert_eq!(relative("x", "."), "x");
    }
}

//! The resolved graph of a workspace: its projects, the edges between them,
//! and the task graph.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::error::Error;
use crate::graph::graph_error::GraphError;
use crate::graph::order;
use crate::model::relative_path;
use crate::model::{
    Contract, ExtensionName, ImageName, Origin, Project, ProjectName, ReleaseAddress, Task,
    TaskAddress, TaskName, TaskReference, Workspace,
};

/// The workspace with every project resolved, the edges between projects,
/// and the edges between tasks. Everything after discovery reads the
/// workspace through this value.
///
/// Folders are relative to the workspace root. A project in the root folder
/// itself takes the workspace's name unless its `[project]` table names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Graph {
    workspace: Workspace,
    projects: BTreeMap<ProjectName, Project>,
    /// Each project's folder written with `/`, the root as the empty string.
    folders: BTreeMap<String, ProjectName>,
    /// The extensions that detect each project, in the order of the root file.
    detected_by: BTreeMap<ProjectName, Vec<ExtensionName>>,
    /// The projects that depend on each project directly.
    dependents: BTreeMap<ProjectName, BTreeSet<ProjectName>>,
    /// The project that declares each image; image names are unique across
    /// the workspace.
    images: BTreeMap<ImageName, ProjectName>,
    /// Every project, each after the projects it depends on.
    order: Vec<ProjectName>,
    /// The tasks each task waits for directly.
    predecessors: BTreeMap<TaskAddress, BTreeSet<TaskAddress>>,
    /// The tasks that wait for each task directly.
    successors: BTreeMap<TaskAddress, BTreeSet<TaskAddress>>,
}

impl Graph {
    /// Constructs a graph before task edges are linked.
    pub(super) fn from_parts(
        workspace: Workspace,
        projects: BTreeMap<ProjectName, Project>,
        folders: BTreeMap<String, ProjectName>,
        detected_by: BTreeMap<ProjectName, Vec<ExtensionName>>,
        dependents: BTreeMap<ProjectName, BTreeSet<ProjectName>>,
        images: BTreeMap<ImageName, ProjectName>,
        order: Vec<ProjectName>,
    ) -> Self {
        Self {
            workspace,
            projects,
            folders,
            detected_by,
            dependents,
            images,
            order,
            predecessors: BTreeMap::new(),
            successors: BTreeMap::new(),
        }
    }

    pub(super) fn set_task_edges(
        &mut self,
        predecessors: BTreeMap<TaskAddress, BTreeSet<TaskAddress>>,
        successors: BTreeMap<TaskAddress, BTreeSet<TaskAddress>>,
    ) {
        self.predecessors = predecessors;
        self.successors = successors;
    }

    pub(super) fn image_owner(&self, image: &ImageName) -> Option<&ProjectName> {
        self.images.get(image)
    }

    /// The name of the task that builds `image` in the project that declares
    /// it, as the `docker` extension supplies it: `image-` and the image's
    /// name.
    ///
    /// # Panics
    ///
    /// Never: `image-` followed by an image name is a task name.
    #[must_use]
    pub fn image_task_name(image: &ImageName) -> TaskName {
        format!("image-{image}")
            .parse()
            .expect("`image-` and an image name is a task name")
    }

    /// The task that builds `image`, or `None` when no project declares it
    /// or the project has no such task.
    #[must_use]
    pub fn image_task(&self, image: &ImageName) -> Option<TaskAddress> {
        let builder = TaskAddress {
            project: self.images.get(image)?.clone(),
            task: Self::image_task_name(image),
        };
        self.task(&builder).map(|_| builder)
    }

    /// The workspace, with the defaults of its root file applied.
    #[must_use]
    pub fn workspace(&self) -> &Workspace {
        &self.workspace
    }

    /// Every project, by name.
    pub fn projects(&self) -> impl Iterator<Item = &Project> {
        self.projects.values()
    }

    /// The project named `name`.
    #[must_use]
    pub fn project(&self, name: &ProjectName) -> Option<&Project> {
        self.projects.get(name)
    }

    /// The project that owns `path`: the project whose folder is the nearest
    /// at or above it. `path` is relative to the workspace root, or absolute
    /// inside it; `None` when no project encloses it.
    #[must_use]
    pub fn project_at(&self, path: &Path) -> Option<&Project> {
        let relative = self.relative(path)?;
        let mut folder = relative.as_str();
        loop {
            if let Some(name) = self.folders.get(folder) {
                return self.projects.get(name);
            }
            if folder.is_empty() {
                return None;
            }
            folder = folder.rsplit_once('/').map_or("", |(parent, _)| parent);
        }
    }

    /// The project that owns `folder`, as [`Graph::project_at`] finds it, for
    /// a command that acts on the project of the folder it starts in.
    ///
    /// # Errors
    ///
    /// [`GraphError::OutsideWorkspace`] when `folder` is not in the workspace,
    /// and [`GraphError::NoOwner`] when no project encloses it.
    pub fn project_of(&self, folder: &Path) -> Result<&Project, Error> {
        if self.relative(folder).is_none() {
            return Err(GraphError::OutsideWorkspace {
                folder: folder.to_path_buf(),
                workspace: self.workspace.folder.clone(),
            }
            .into());
        }
        self.project_at(folder).ok_or_else(|| {
            GraphError::NoOwner {
                folder: folder.to_path_buf(),
            }
            .into()
        })
    }

    /// The project whose tools a command in `folder` uses: the project that
    /// owns the folder, or, where no project does, the workspace root with
    /// no tools of its own, so the root file's `[tools]` apply.
    ///
    /// # Errors
    ///
    /// [`GraphError::OutsideWorkspace`] when `folder` is outside the
    /// workspace.
    ///
    /// # Panics
    ///
    /// Never: a workspace name is one segment of a project name.
    pub fn tools_owner(&self, folder: &Path) -> Result<Cow<'_, Project>, Error> {
        match self.project_of(folder) {
            Ok(project) => Ok(Cow::Borrowed(project)),
            Err(Error::Graph(GraphError::NoOwner { .. })) => Ok(Cow::Owned(Project {
                name: self
                    .workspace
                    .name
                    .as_str()
                    .parse()
                    .expect("a workspace name is a valid project name"),
                folder: PathBuf::new(),
                origin: Origin::Explicit,
                depends: Vec::new(),
                requires: Vec::new(),
                tools: BTreeMap::new(),
                variables: BTreeMap::new(),
                tasks: BTreeMap::new(),
                images: BTreeMap::new(),
                stack: None,
                releases: BTreeMap::new(),
            })),
            Err(error) => Err(error),
        }
    }

    /// The projects whose folders lie inside the folder of `name`, at any
    /// depth, by name. The tree of a project (the pattern `.`) is every file
    /// under its folder that is not under one of these.
    #[must_use]
    pub fn nested(&self, name: &ProjectName) -> Vec<&Project> {
        let Some(project) = self.projects.get(name) else {
            return Vec::new();
        };
        let folder = relative_path::slashed(&project.folder);
        self.projects
            .values()
            .filter(|other| {
                other.name != *name
                    && relative_path::inside(&relative_path::slashed(&other.folder), &folder)
            })
            .collect()
    }

    /// The extensions that detect the project named `name`, in the order of
    /// the root file; empty when only its file makes it a project.
    #[must_use]
    pub fn extensions_of(&self, name: &ProjectName) -> &[ExtensionName] {
        self.detected_by.get(name).map_or(&[], Vec::as_slice)
    }

    /// Every project that `name` depends on, directly or not, without itself.
    #[must_use]
    pub fn dependencies(&self, name: &ProjectName) -> BTreeSet<&ProjectName> {
        closure(name, |project| {
            self.projects
                .get(project)
                .map(|project| project.depends.iter())
                .into_iter()
                .flatten()
        })
    }

    /// Every project that depends on `name`, directly or not, without itself:
    /// what a change to it affects.
    #[must_use]
    pub fn dependents(&self, name: &ProjectName) -> BTreeSet<&ProjectName> {
        closure(name, |project| {
            self.dependents.get(project).into_iter().flatten()
        })
    }

    /// Every project, each after the projects it depends on, and otherwise
    /// by name.
    #[must_use]
    pub fn order(&self) -> &[ProjectName] {
        &self.order
    }

    /// The task at `address`.
    #[must_use]
    pub fn task(&self, address: &TaskAddress) -> Option<&Task> {
        self.projects
            .get(&address.project)?
            .tasks
            .get(&address.task)
    }

    /// [`GraphError::CheckWithoutPeer`] for every contract whose `check`
    /// task does not name `UREPO_PEER_COMMIT` in `pass`: the rule
    /// `urepo ci jobs` refuses and `urepo config check` reports.
    #[must_use]
    pub fn checks_without_peer(&self) -> Vec<GraphError> {
        self.workspace
            .contracts
            .values()
            .filter_map(|contract| {
                let check = contract.check.as_ref()?;
                let passes = self.task(check).is_some_and(|task| {
                    task.pass
                        .iter()
                        .any(|name| name.as_str() == Contract::PEER_COMMIT)
                });
                (!passes).then(|| GraphError::CheckWithoutPeer {
                    contract: contract.name.clone(),
                    task: check.clone(),
                })
            })
            .collect()
    }

    /// The address of every task, sorted.
    pub fn task_addresses(&self) -> impl Iterator<Item = &TaskAddress> {
        self.predecessors.keys()
    }

    /// The tasks that `address` waits for directly, from its `after`; `None`
    /// when there is no such task.
    #[must_use]
    pub fn predecessors(&self, address: &TaskAddress) -> Option<&BTreeSet<TaskAddress>> {
        self.predecessors.get(address)
    }

    /// The tasks that wait for `address` directly; `None` when there is no
    /// such task.
    #[must_use]
    pub fn task_dependents(&self, address: &TaskAddress) -> Option<&BTreeSet<TaskAddress>> {
        self.successors.get(address)
    }

    /// `tasks` and every task they wait for, directly or not, each after the
    /// tasks it waits for and otherwise by address. Unknown addresses are
    /// left out.
    ///
    /// # Panics
    ///
    /// Never: [`Graph::load`] refuses a task graph with a cycle.
    #[must_use]
    pub fn task_order<'task>(
        &self,
        tasks: impl IntoIterator<Item = &'task TaskAddress>,
    ) -> Vec<TaskAddress> {
        let mut included: BTreeMap<&TaskAddress, &BTreeSet<TaskAddress>> = BTreeMap::new();
        let mut pending: Vec<&TaskAddress> = tasks.into_iter().collect();
        while let Some(address) = pending.pop() {
            let Some((stored, before)) = self.predecessors.get_key_value(address) else {
                continue;
            };
            if included.insert(stored, before).is_none() {
                pending.extend(before);
            }
        }
        order::sort(&included).expect("the task graph was checked to be acyclic")
    }

    /// The tasks `reference` names when the project `project` states it:
    /// `build` is that project's task, `core:pyext` one task of another
    /// project, and `^build` the task named `build` in every project
    /// `project` depends on, directly or not, that has one, which may be none.
    ///
    /// # Errors
    ///
    /// [`GraphError::UnknownAddress`] when `build` or `core:pyext` names no
    /// task.
    pub fn resolve(
        &self,
        project: &ProjectName,
        reference: &TaskReference,
    ) -> Result<Vec<TaskAddress>, Error> {
        let named = |address: TaskAddress| match self.task(&address) {
            Some(_) => Ok(vec![address]),
            None => Err(GraphError::UnknownAddress { address }),
        };
        match reference {
            TaskReference::Local(task) => Ok(named(address(project, task))?),
            TaskReference::Address(address) => Ok(named(address.clone())?),
            TaskReference::Dependencies(task) => Ok(self
                .dependencies(project)
                .into_iter()
                .filter(|dependency| self.projects[*dependency].tasks.contains_key(task))
                .map(|dependency| address(dependency, task))
                .collect()),
        }
    }

    /// The projects a command covers: with a `target`, the project of that
    /// name and every project below it by name, and with a trailing `+`, such
    /// as `hub+`, every project those depend on too; without one, the project
    /// that owns `current` and every project whose folder lies inside its
    /// folder, or every project inside `current` when no project owns it.
    ///
    /// # Errors
    ///
    /// When the target is not a project name, selects nothing, or `current`
    /// is outside the workspace.
    pub fn select_projects(
        &self,
        target: Option<&str>,
        current: &Path,
    ) -> Result<Vec<&Project>, Error> {
        let Some(target) = target else {
            let folder = self.scope(current)?;
            return Ok(self
                .projects
                .values()
                .filter(|project| {
                    relative_path::inside(&relative_path::slashed(&project.folder), &folder)
                })
                .collect());
        };
        let (named, with_dependencies) = match target.strip_suffix('+') {
            Some(named) => (named, true),
            None => (target, false),
        };
        let name: ProjectName = named
            .parse()
            .map_err(|source| GraphError::Target { source })?;
        let mut selected: BTreeSet<&ProjectName> = self
            .projects
            .keys()
            .filter(|project| name.selects(project))
            .collect();
        if selected.is_empty() {
            return Err(GraphError::NoProject {
                target: target.to_owned(),
            }
            .into());
        }
        if with_dependencies {
            let named: Vec<&ProjectName> = selected.iter().copied().collect();
            for project in named {
                selected.extend(self.dependencies(project));
            }
        }
        Ok(self
            .projects
            .values()
            .filter(|project| selected.contains(&project.name))
            .collect())
    }

    /// The tasks `urepo task run <task> [target]` runs: when `task` is an
    /// address such as `hub/api:test`, that task, which `target` must
    /// select when given; otherwise the task of that name in every project
    /// [`Graph::select_projects`] selects that has one. Names or addresses
    /// joined by commas, such as `format,lint,test`, select the tasks of each
    /// in turn, once each.
    ///
    /// # Errors
    ///
    /// When a name is not valid, the projects cannot be selected, or no
    /// selected project has one of the tasks.
    pub fn select_tasks(
        &self,
        task: &str,
        target: Option<&str>,
        current: &Path,
    ) -> Result<Vec<TaskAddress>, Error> {
        if task.contains(',') {
            let mut selected: Vec<TaskAddress> = Vec::new();
            for part in task.split(',') {
                for address in self.select_tasks(part, target, current)? {
                    if !selected.contains(&address) {
                        selected.push(address);
                    }
                }
            }
            return Ok(selected);
        }
        if task.contains(':') {
            let address = self.task_address(task)?;
            if let Some(target) = target
                && !self
                    .select_projects(Some(target), current)?
                    .iter()
                    .any(|project| project.name == address.project)
            {
                return Err(GraphError::NoTask {
                    task: address.task,
                    target: target.to_owned(),
                }
                .into());
            }
            return Ok(vec![address]);
        }
        let name: TaskName = task
            .parse()
            .map_err(|source| GraphError::Target { source })?;
        let selected: Vec<TaskAddress> = self
            .select_projects(target, current)?
            .into_iter()
            .filter(|project| project.tasks.contains_key(&name))
            .map(|project| address(&project.name, &name))
            .collect();
        if selected.is_empty() {
            let target = match target {
                Some(target) => target.to_owned(),
                None => relative_path::shown(&self.scope(current)?).to_owned(),
            };
            return Err(GraphError::NoTask { task: name, target }.into());
        }
        Ok(selected)
    }

    /// The task that `text`, such as `hub/api:test`, names.
    ///
    /// # Errors
    ///
    /// When `text` is not an address or names no task.
    pub fn task_address(&self, text: &str) -> Result<TaskAddress, Error> {
        let address: TaskAddress = text
            .parse()
            .map_err(|source| GraphError::Target { source })?;
        if self.task(&address).is_none() {
            return Err(GraphError::UnknownAddress { address }.into());
        }
        Ok(address)
    }

    /// The release that `text`, such as `hub@prod`, names.
    ///
    /// # Errors
    ///
    /// When `text` is not a release address, names no project, or the
    /// project has no release table for the environment.
    pub fn release_address(&self, text: &str) -> Result<ReleaseAddress, Error> {
        let address: ReleaseAddress = text
            .parse()
            .map_err(|source| GraphError::Target { source })?;
        let Some(project) = self.projects.get(&address.project) else {
            return Err(GraphError::NoProject {
                target: address.project.to_string(),
            }
            .into());
        };
        if !project.releases.contains_key(&address.environment) {
            return Err(GraphError::NoRelease { address }.into());
        }
        Ok(address)
    }

    /// The folder of `project` as views show it, `.` for the root.
    pub(crate) fn path_of(project: &Project) -> String {
        relative_path::shown(&relative_path::slashed(&project.folder)).to_owned()
    }

    /// The folder a command without a target covers: that of the project
    /// owning `current`, or `current` itself when no project owns it.
    fn scope(&self, current: &Path) -> Result<String, GraphError> {
        let outside = || GraphError::OutsideWorkspace {
            folder: current.to_path_buf(),
            workspace: self.workspace.folder.clone(),
        };
        let relative = self.relative(current).ok_or_else(outside)?;
        Ok(self
            .project_at(Path::new(&relative))
            .map_or(relative, |project| relative_path::slashed(&project.folder)))
    }

    /// `path` relative to the workspace root, written with `/`, or `None`
    /// when it is outside.
    fn relative(&self, path: &Path) -> Option<String> {
        let relative = if path.has_root() {
            path.strip_prefix(&self.workspace.folder).ok()?
        } else {
            path
        };
        let safe = relative_path::safe_relative(relative)?;
        safe.to_str()?;
        Some(relative_path::slashed(&safe))
    }
}

/// The address of `task` in `project`.
pub(super) fn address(project: &ProjectName, task: &TaskName) -> TaskAddress {
    TaskAddress {
        project: project.clone(),
        task: task.clone(),
    }
}

/// Every node reachable from `start` through `next`, without `start`.
fn closure<'graph, I>(
    start: &ProjectName,
    next: impl Fn(&ProjectName) -> I,
) -> BTreeSet<&'graph ProjectName>
where
    I: Iterator<Item = &'graph ProjectName>,
{
    let mut reached: BTreeSet<&'graph ProjectName> = BTreeSet::new();
    let mut pending: Vec<&'graph ProjectName> = next(start).collect();
    while let Some(name) = pending.pop() {
        if name != start && reached.insert(name) {
            pending.extend(next(name));
        }
    }
    reached
}

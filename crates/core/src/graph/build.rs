//! Building a [`Graph`] from configuration files, workspace discovery, and
//! extension inferences.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use urepo_sys::Sys;

use crate::config::{ConfigError, Configuration, FileProblems, ProjectFile, TaskEntry};
use crate::error::Error;
use crate::extension::Registry;
use crate::graph::discovery::discovery::{self, Inferences};
use crate::graph::discovery::walk;
use crate::graph::graph::{self, Graph};
use crate::graph::graph_error::GraphError;
use crate::graph::order;
use crate::model::relative_path;
use crate::model::{
    ExtensionName, ImageName, Origin, Project, ProjectName, Supplier, Task, TaskAddress, TaskName,
    TaskReference, VariableName, Workspace,
};

impl Graph {
    /// Resolves the graph of `configuration`: walks the workspace for project
    /// files, asks the extensions of `registry` for projects, edges and tasks
    /// (or reuses their cached answers), and merges and checks the result.
    ///
    /// # Errors
    ///
    /// Problems of project files as [`ConfigError::Problems`], a failing
    /// extension as an [`ExtensionError`](crate::extension::ExtensionError), and every
    /// rule of the graph as a [`GraphError`].
    pub async fn load(
        sys: &dyn Sys,
        configuration: &Configuration,
        registry: &Registry,
    ) -> Result<Self, Error> {
        let detect: BTreeMap<ExtensionName, String> = configuration
            .extensions
            .iter()
            .filter(|file| registry.get(&file.name).is_some() && file.commands.discover.is_none())
            .filter_map(|file| Some((file.name.clone(), file.detect.as_ref()?.file.clone())))
            .collect();
        let watch: BTreeMap<ExtensionName, Vec<String>> = registry
            .iter()
            .filter_map(|extension| {
                let files = extension.detect_files();
                (!files.is_empty()).then(|| {
                    (
                        extension.name().clone(),
                        files.iter().map(|file| (*file).to_owned()).collect(),
                    )
                })
            })
            .collect();
        let walk = walk::walk(sys, &configuration.folder, &detect, &watch)?;
        let files = read_project_files(sys, configuration, &walk.project_files)?;
        let inferences = discovery::discover(sys, configuration, registry, &walk, &files).await?;
        Ok(Self::build(
            configuration.workspace(),
            &configuration.root.ambient,
            files,
            inferences,
        )?)
    }

    /// Merges project files with what the extensions inferred, and checks
    /// names, edges and task references.
    fn build(
        workspace: Workspace,
        ambient: &[VariableName],
        mut files: BTreeMap<String, ProjectFile>,
        inferences: Inferences,
    ) -> Result<Self, GraphError> {
        for (folder, file) in &files {
            // The root's project tables are in `files` only when it has some,
            // and any of them makes the root a project.
            let detected = inferences
                .get(folder)
                .is_some_and(|list| list.iter().any(|inference| inference.detected));
            if !folder.is_empty() && file.project.is_none() && !detected {
                return Err(GraphError::StrayProjectFile {
                    path: Configuration::project_file_path(Path::new(folder)),
                });
            }
        }
        let mut folders: BTreeMap<String, ProjectName> = BTreeMap::new();
        let mut names: BTreeMap<ProjectName, String> = BTreeMap::new();
        let candidates: BTreeSet<&String> = files.keys().chain(inferences.keys()).collect();
        for folder in candidates {
            let stated = files
                .get(folder)
                .and_then(|file| file.project.as_ref())
                .and_then(|table| table.name.clone());
            let name = match stated {
                Some(name) => name,
                None => folder_name(&workspace, folder)?,
            };
            if let Some(first) = names.insert(name.clone(), folder.clone()) {
                return Err(GraphError::DuplicateProject {
                    name,
                    first: relative_path::shown(&first).to_owned(),
                    second: relative_path::shown(folder).to_owned(),
                });
            }
            folders.insert(folder.clone(), name);
        }

        let mut projects: BTreeMap<ProjectName, Project> = BTreeMap::new();
        let mut detected_by: BTreeMap<ProjectName, Vec<ExtensionName>> = BTreeMap::new();
        for (folder, name) in &folders {
            let file = files.remove(folder).unwrap_or_default();
            let inferred = inferences.get(folder).map_or(&[][..], Vec::as_slice);
            let mut project =
                resolve_project(&workspace, &folders, &names, name, folder, file, inferred)?;
            for task in project.tasks.values_mut() {
                add_ambient(task, ambient);
            }
            detected_by.insert(
                name.clone(),
                inferred
                    .iter()
                    .filter(|inference| inference.detected)
                    .map(|inference| inference.extension.clone())
                    .collect(),
            );
            projects.insert(name.clone(), project);
        }

        let mut dependents: BTreeMap<ProjectName, BTreeSet<ProjectName>> = projects
            .keys()
            .map(|name| (name.clone(), BTreeSet::new()))
            .collect();
        let mut depends: BTreeMap<ProjectName, BTreeSet<ProjectName>> = BTreeMap::new();
        for project in projects.values() {
            for dependency in &project.depends {
                dependents
                    .get_mut(dependency)
                    .expect("each dependency was checked to be a project")
                    .insert(project.name.clone());
            }
            depends.insert(
                project.name.clone(),
                project.depends.iter().cloned().collect(),
            );
        }
        let order = order::sort(&depends).map_err(|cycle| GraphError::ProjectCycle { cycle })?;

        let mut images: BTreeMap<ImageName, ProjectName> = BTreeMap::new();
        for project in projects.values() {
            for image in project.images.keys() {
                if let Some(first) = images.insert(image.clone(), project.name.clone()) {
                    return Err(GraphError::DuplicateImage {
                        image: image.clone(),
                        first,
                        second: project.name.clone(),
                    });
                }
            }
        }

        let mut graph = Self::from_parts(
            workspace,
            projects,
            folders,
            detected_by,
            dependents,
            images,
            order,
        );
        graph.link_tasks()?;
        Ok(graph)
    }

    /// Resolves every `after` and every image into the task graph, checks it
    /// is acyclic, and checks the task references of every release table.
    fn link_tasks(&mut self) -> Result<(), GraphError> {
        let mut predecessors: BTreeMap<TaskAddress, BTreeSet<TaskAddress>> = BTreeMap::new();
        for project in self.projects() {
            for task in project.tasks.values() {
                let address = graph::address(&project.name, &task.name);
                let mut before = BTreeSet::new();
                for reference in &task.after {
                    let resolved = self.resolve(&project.name, reference).map_err(|_| {
                        GraphError::UnknownTask {
                            referrer: address.to_string(),
                            key: "after".to_owned(),
                            reference: reference.clone(),
                        }
                    })?;
                    before.extend(resolved);
                }
                for image in &task.images {
                    before.insert(self.builder(&address, image)?);
                }
                predecessors.insert(address, before);
            }
            for release in project.releases.values() {
                let keys = [
                    ("prepare", &release.prepare),
                    ("before", &release.before),
                    ("finally", &release.finally),
                ];
                for (key, references) in keys {
                    for reference in references {
                        self.resolve(&project.name, reference).map_err(|_| {
                            GraphError::UnknownTask {
                                referrer: project.name.to_string(),
                                key: format!("release.{}.{key}", release.environment),
                                reference: reference.clone(),
                            }
                        })?;
                    }
                }
            }
        }
        order::sort(&predecessors).map_err(|cycle| GraphError::TaskCycle { cycle })?;
        let mut successors: BTreeMap<TaskAddress, BTreeSet<TaskAddress>> = predecessors
            .keys()
            .map(|address| (address.clone(), BTreeSet::new()))
            .collect();
        for (address, before) in &predecessors {
            for first in before {
                successors
                    .get_mut(first)
                    .expect("each predecessor is a task")
                    .insert(address.clone());
            }
        }
        self.set_task_edges(predecessors, successors);
        Ok(())
    }

    /// The task that builds `image`, which a task naming the image in
    /// `images` waits for.
    fn builder(&self, task: &TaskAddress, image: &ImageName) -> Result<TaskAddress, GraphError> {
        let Some(project) = self.image_owner(image) else {
            return Err(GraphError::UnknownImage {
                task: task.clone(),
                image: image.clone(),
            });
        };
        let builder = TaskAddress {
            project: project.clone(),
            task: Self::image_task_name(image),
        };
        if self.task(&builder).is_none() {
            return Err(GraphError::NoImageTask {
                image: image.clone(),
                builder,
            });
        }
        Ok(builder)
    }
}

/// Merges the project file and the inferences of one folder into a project.
fn resolve_project(
    workspace: &Workspace,
    folders: &BTreeMap<String, ProjectName>,
    names: &BTreeMap<ProjectName, String>,
    name: &ProjectName,
    folder: &str,
    file: ProjectFile,
    inferred: &[discovery::Inference],
) -> Result<Project, GraphError> {
    let origin = match inferred.iter().find(|inference| inference.detected) {
        Some(first) if file.project.is_none() => Origin::Extension(first.extension.clone()),
        _ => Origin::Explicit,
    };
    let table = file.project.unwrap_or_default();

    let mut depends: BTreeSet<ProjectName> = BTreeSet::new();
    for inference in inferred {
        for dependency in &inference.depends {
            let Some(dependency) = folders.get(dependency) else {
                return Err(GraphError::UnknownEdge {
                    extension: inference.extension.clone(),
                    project: name.clone(),
                    folder: relative_path::shown(dependency).to_owned(),
                });
            };
            depends.insert(dependency.clone());
        }
    }
    let stated = table.depends.unwrap_or_default();
    let requires = table.requires.unwrap_or_default();
    check_names(name, "project.depends", &stated, names)?;
    check_names(name, "project.requires", &requires, names)?;
    depends.extend(stated);

    let mut tasks: BTreeMap<TaskName, Task> = BTreeMap::new();
    for inference in inferred {
        let mut prerequisites: Vec<TaskReference> = Vec::with_capacity(inference.after.len());
        for prerequisite in &inference.after {
            let Some(target) = folders.get(&prerequisite.project) else {
                return Err(GraphError::UnknownEdge {
                    extension: inference.extension.clone(),
                    project: name.clone(),
                    folder: relative_path::shown(&prerequisite.project).to_owned(),
                });
            };
            prerequisites.push(TaskReference::Address(TaskAddress {
                project: target.clone(),
                task: prerequisite.task.clone(),
            }));
        }
        for (task_name, task) in &inference.tasks {
            tasks.entry(task_name.clone()).or_insert_with(|| {
                let mut task = task.clone();
                if !prerequisites.is_empty() {
                    let mut after = Vec::with_capacity(prerequisites.len() + task.after.len());
                    for reference in &prerequisites {
                        let self_reference = matches!(
                            reference,
                            TaskReference::Address(target)
                                if target.project == *name && target.task == *task_name
                        );
                        if !self_reference && !after.contains(reference) {
                            after.push(reference.clone());
                        }
                    }
                    for reference in task.after {
                        if !after.contains(&reference) {
                            after.push(reference);
                        }
                    }
                    task.after = after;
                }
                task
            });
        }
    }
    for (task_name, entry) in file.tasks {
        match entry {
            TaskEntry::Defined(table) => {
                let task = table.to_task(task_name.clone(), Supplier::Explicit);
                tasks.insert(task_name, task);
            }
            TaskEntry::Extended(table) => {
                let Some(inferred) = tasks.remove(&task_name) else {
                    return Err(GraphError::NothingToExtend {
                        project: name.clone(),
                        task: task_name,
                    });
                };
                tasks.insert(task_name, table.extend(inferred));
            }
            TaskEntry::Removed => {
                tasks.remove(&task_name);
            }
        }
    }

    for task in tasks.values_mut() {
        add_ambient(task, &file.ambient);
    }
    let releases = file
        .releases
        .iter()
        .map(|release| {
            let environment = workspace
                .environment(&release.environment)
                .expect("the project file was checked against the root file's environments");
            (
                release.environment.clone(),
                release.to_release_table(environment),
            )
        })
        .collect();
    Ok(Project {
        name: name.clone(),
        folder: folder.into(),
        origin,
        depends: depends.into_iter().collect(),
        requires,
        tools: file.tools,
        variables: file.variables,
        tasks,
        images: file
            .images
            .iter()
            .map(|(image, table)| (image.clone(), table.to_image(image.clone())))
            .collect(),
        stack: file.stack.as_ref().map(|stack| stack.to_stack()),
        releases,
    })
}

/// Adds each of `ambient`, a file's `ambient` list, to the task's own.
fn add_ambient(task: &mut Task, ambient: &[VariableName]) {
    for name in ambient {
        if !task.ambient.contains(name) {
            task.ambient.push(name.clone());
        }
    }
}

/// Checks that each of `listed`, which `key` of the file of `project`
/// states, names a project.
fn check_names(
    project: &ProjectName,
    key: &'static str,
    listed: &[ProjectName],
    names: &BTreeMap<ProjectName, String>,
) -> Result<(), GraphError> {
    match listed.iter().find(|listed| !names.contains_key(*listed)) {
        Some(missing) => Err(GraphError::UnknownProject {
            project: project.clone(),
            key,
            name: missing.clone(),
        }),
        None => Ok(()),
    }
}

/// Reads the project file in each of `folders`, keeping every problem of
/// every file.
///
/// # Errors
///
/// Every problem of every file in one [`ConfigError::Problems`], or why a
/// file cannot be read.
fn read_project_files(
    sys: &dyn Sys,
    configuration: &Configuration,
    folders: &[String],
) -> Result<BTreeMap<String, ProjectFile>, ConfigError> {
    let mut files = BTreeMap::new();
    let mut problems: Vec<FileProblems> = Vec::new();
    for folder in folders {
        match configuration.load_project(sys, Path::new(folder)) {
            Ok(Some(file)) => {
                files.insert(folder.clone(), file);
            }
            Ok(None) => {}
            Err(ConfigError::Problems { files }) => problems.extend(files),
            Err(error) => return Err(error),
        }
    }
    if problems.is_empty() {
        Ok(files)
    } else {
        Err(ConfigError::Problems { files: problems })
    }
}

/// The name of the project in `folder` when its file sets none: the folder
/// without the longest of the workspace's `roots` that prefixes it, or the
/// workspace's name for the root folder.
fn folder_name(workspace: &Workspace, folder: &str) -> Result<ProjectName, GraphError> {
    let text = if folder.is_empty() {
        workspace.name.as_str()
    } else {
        folder
    };
    ProjectName::from_folder(text, &workspace.roots).map_err(|source| GraphError::FolderName {
        folder: relative_path::shown(folder).to_owned(),
        source,
    })
}

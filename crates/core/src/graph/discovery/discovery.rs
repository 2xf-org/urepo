//! Asking the extensions which folders are projects, what they depend on,
//! and which tasks they have.

use std::collections::{BTreeMap, BTreeSet};

use futures::future;
use urepo_sys::Sys;

use crate::config::ProjectFile;
use crate::error::Error;
use crate::extension::{
    DiscoverAnswer, DiscoverRequest, Extension, ExtensionError, ProjectTask, Question, Registry,
    TasksAnswer, TasksRequest,
};
use crate::graph::discovery::walk::Walk;
use crate::model::relative_path;
use crate::model::{ExtensionName, Supplier, Task, TaskName};

/// What one extension inferred about one folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Inference {
    /// The extension.
    pub(crate) extension: ExtensionName,
    /// Whether this extension detected the folder as a project, as opposed to
    /// only supplying tasks (such as `docker` for projects with `[image.*]`).
    pub(crate) detected: bool,
    /// The folders of the projects this one depends on, from its manifest.
    pub(crate) depends: BTreeSet<String>,
    /// Tasks of other projects, by normalized folder, that every task this
    /// extension supplies for this folder waits for.
    pub(crate) after: Vec<ProjectTask>,
    /// The tasks the extension supplies, from its `tasks` answer.
    pub(crate) tasks: BTreeMap<TaskName, Task>,
}

/// Project edges and task prerequisites discovered for one folder.
#[derive(Default)]
struct DetectedFolder {
    depends: BTreeSet<String>,
    after: BTreeSet<ProjectTask>,
}

/// For each folder that an extension covers, what each extension inferred, in
/// the order of the registry. Folders are relative to the workspace root and
/// written with `/`; the root is the empty string.
pub(crate) type Inferences = BTreeMap<String, Vec<Inference>>;

/// Asks each extension `discover` with the folders of `walk`, and `tasks`
/// for each folder it detects, or for every project folder when it does not
/// answer `discover`, such as `docker`. Questions to different extensions,
/// and `tasks` questions to one, are polled together.
///
/// # Errors
///
/// When an extension fails or answers with a path outside the workspace.
pub(crate) async fn discover(
    sys: &dyn Sys,
    registry: &Registry,
    walk: &Walk,
    files: &BTreeMap<String, ProjectFile>,
) -> Result<Inferences, Error> {
    let extensions: Vec<&dyn Extension> = registry.iter().collect();
    let request = DiscoverRequest {
        folders: walk.folders.clone(),
    };
    let answers: Vec<Option<DiscoverAnswer>> = future::try_join_all(
        extensions
            .iter()
            .map(|extension| extension.discover(sys, &request)),
    )
    .await?;
    let mut detected: Vec<Option<BTreeMap<String, DetectedFolder>>> =
        Vec::with_capacity(extensions.len());
    for (extension, answer) in extensions.iter().zip(&answers) {
        detected.push(match answer {
            Some(answer) => Some(folders(extension.name(), answer, walk)?),
            None => None,
        });
    }
    let all_projects: BTreeSet<String> = files
        .keys()
        .chain(detected.iter().flatten().flat_map(BTreeMap::keys))
        .cloned()
        .collect();

    let questions: Vec<(usize, String, TasksRequest)> = detected
        .iter()
        .enumerate()
        .flat_map(|(index, found)| {
            let targets: Vec<&String> = match found {
                Some(found) => found.keys().collect(),
                None => all_projects.iter().collect(),
            };
            targets.into_iter().map(move |folder| {
                let request = TasksRequest {
                    project: relative_path::shown(folder).to_owned(),
                };
                (index, folder.clone(), request)
            })
        })
        .collect();
    let replies: Vec<Option<TasksAnswer>> = future::try_join_all(
        questions
            .iter()
            .map(|(index, _, request)| extensions[*index].tasks(sys, request)),
    )
    .await?;

    let mut inferences = Inferences::new();
    for ((index, folder, _), reply) in questions.into_iter().zip(replies) {
        let extension = extensions[index];
        let supplier = Supplier::Extension {
            name: extension.name().clone(),
            schema: extension.schema(),
        };
        let tasks: BTreeMap<TaskName, Task> = reply
            .into_iter()
            .flat_map(|answer| answer.tasks)
            .map(|(name, table)| (name.clone(), table.to_task(name, supplier.clone())))
            .collect();
        let inference = match &detected[index] {
            Some(found) => {
                let found = &found[&folder];
                Inference {
                    extension: extension.name().clone(),
                    detected: true,
                    depends: found.depends.clone(),
                    after: found.after.iter().cloned().collect(),
                    tasks,
                }
            }
            None if tasks.is_empty() => continue,
            None => Inference {
                extension: extension.name().clone(),
                detected: false,
                depends: BTreeSet::new(),
                after: Vec::new(),
                tasks,
            },
        };
        inferences.entry(folder).or_default().push(inference);
    }
    for list in inferences.values_mut() {
        list.sort_by_key(|inference| registry_position(&extensions, &inference.extension));
    }
    Ok(inferences)
}

/// Where `name` stands among `extensions`.
fn registry_position(extensions: &[&dyn Extension], name: &ExtensionName) -> usize {
    extensions
        .iter()
        .position(|extension| extension.name() == name)
        .unwrap_or(usize::MAX)
}

/// The folders `extension` detects in its `discover` answer, each with the
/// folders its manifest says it depends on and any cross-project task
/// prerequisites. A project the answer places inside a nested workspace
/// belongs to that workspace and is left out.
///
/// # Errors
///
/// When the answer names a path that is not a folder inside the workspace.
fn folders(
    extension: &ExtensionName,
    answer: &DiscoverAnswer,
    walk: &Walk,
) -> Result<BTreeMap<String, DetectedFolder>, ExtensionError> {
    let mut folders: BTreeMap<String, DetectedFolder> = BTreeMap::new();
    for project in &answer.projects {
        let folder = normal_folder(extension, &project.path)?;
        if walk.in_nested_workspace(&folder) {
            continue;
        }
        let entry = folders.entry(folder).or_default();
        for folder in &project.depends {
            let folder = normal_folder(extension, folder)?;
            if !walk.in_nested_workspace(&folder) {
                entry.depends.insert(folder);
            }
        }
        for prerequisite in &project.after {
            let target = normal_folder(extension, &prerequisite.project)?;
            if !walk.in_nested_workspace(&target) {
                entry.after.insert(ProjectTask {
                    project: target,
                    task: prerequisite.task.clone(),
                });
            }
        }
    }
    Ok(folders)
}

/// A folder of a `discover` answer without `./` or a trailing `/`, and the
/// empty string for the root.
///
/// # Errors
///
/// When the path is absolute or leaves the workspace.
fn normal_folder(extension: &ExtensionName, path: &str) -> Result<String, ExtensionError> {
    let trimmed = path.strip_prefix("./").unwrap_or(path);
    let trimmed = trimmed.strip_suffix('/').unwrap_or(trimmed);
    if relative_path::is_root(trimmed) {
        return Ok(String::new());
    }
    if relative_path::check(trimmed).is_ok() {
        Ok(trimmed.to_owned())
    } else {
        Err(ExtensionError::Failed {
            extension: extension.clone(),
            question: Question::Discover,
            reason: format!("`{path}` is not a folder inside the workspace"),
        })
    }
}

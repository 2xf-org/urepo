//! Asking the enabled extensions which folders are projects, what they
//! depend on, and which tasks they have, or reusing their last answers.

use std::collections::{BTreeMap, BTreeSet};

use futures::future;
use urepo_sys::Sys;

use crate::config::{Configuration, ExtensionFile, ProjectFile};
use crate::error::Error;
use crate::extension::{
    DiscoverAnswer, DiscoverRequest, Extension, ExtensionError, MessageVersion, ProjectTask,
    Question, Registry, TasksAnswer, TasksRequest,
};
use crate::graph::discovery::answer_cache::{self, AnswerCache, Answers, Stamp};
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
    /// The tasks the extension supplies, from its `tasks` answer and, for a
    /// local extension, its file's `[task.N]` tables.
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

/// Asks each enabled extension `discover`, and `tasks` for each folder it
/// detects (or for every project folder when the extension does not answer
/// `discover` and has no `[detect]` table, such as `docker`), reusing the
/// cached answers of an extension while the files they depend on are
/// unchanged. Questions to different extensions, and `tasks` questions to
/// one, are polled together. The cache is written only when an extension
/// was asked.
///
/// # Errors
///
/// When an extension fails or answers with a path outside the workspace,
/// or a file cannot be read or the cache written.
pub(crate) async fn discover(
    sys: &dyn Sys,
    configuration: &Configuration,
    registry: &Registry,
    walk: &Walk,
    files: &BTreeMap<String, ProjectFile>,
) -> Result<Inferences, Error> {
    let root = configuration.folder.as_path();
    let extensions: Vec<&dyn Extension> = registry.iter().collect();
    let stamps: Vec<Stamp> = extensions
        .iter()
        .map(|extension| Stamp {
            name: extension.name().clone(),
            schema: extension.schema(),
        })
        .collect();
    let mut cache = AnswerCache::read(sys, root, stamps)?;

    let local_files: Vec<Option<&ExtensionFile>> = extensions
        .iter()
        .map(|extension| {
            configuration
                .extensions
                .iter()
                .find(|file| file.name == *extension.name())
        })
        .collect();
    let file_detected: Vec<bool> = local_files
        .iter()
        .map(|local| {
            local.is_some_and(|file| file.commands.discover.is_none() && file.detect.is_some())
        })
        .collect();
    let project_configs = project_config_files(files);
    let empty_set = BTreeSet::new();

    let mut fixed: Vec<BTreeSet<String>> = Vec::with_capacity(extensions.len());
    let mut answers: Vec<Option<Answers>> = Vec::with_capacity(extensions.len());
    for (index, extension) in extensions.iter().enumerate() {
        let fixed_set = fixed_files(local_files[index], walk, extension.name());
        let when_no_discover = if file_detected[index] {
            &empty_set
        } else {
            &project_configs
        };
        answers.push(
            cache
                .fresh(sys, root, extension.name(), &fixed_set, when_no_discover)?
                .cloned(),
        );
        fixed.push(fixed_set);
    }
    let mut stale: Vec<usize> = (0..extensions.len())
        .filter(|index| answers[*index].is_none())
        .collect();

    // Local extensions with `[detect]` and no `discover` command were already
    // scanned by `walk::walk`; skipping `extension.discover` avoids walking
    // the workspace a second time.
    let to_discover: Vec<usize> = stale
        .iter()
        .copied()
        .filter(|index| !file_detected[*index])
        .collect();
    let request = DiscoverRequest {
        v: MessageVersion,
        root: root.display().to_string(),
    };
    let discovered: Vec<Option<DiscoverAnswer>> = future::try_join_all(
        to_discover
            .iter()
            .map(|index| extensions[*index].discover(sys, &request)),
    )
    .await?;
    for index in &stale {
        answers[*index] = Some(Answers::default());
    }
    for (index, discover) in to_discover.into_iter().zip(discovered) {
        answers[index]
            .as_mut()
            .expect("stale extension has an answers slot")
            .discover = discover;
    }
    let mut answers: Vec<Answers> = answers
        .into_iter()
        .map(|entry| entry.expect("every stale extension was asked"))
        .collect();

    let mut detected: Vec<BTreeMap<String, DetectedFolder>> = Vec::with_capacity(extensions.len());
    for (extension, entry) in extensions.iter().zip(&answers) {
        detected.push(folders(extension.name(), entry.discover.as_ref(), walk)?);
    }

    let all_projects: BTreeSet<String> = files
        .keys()
        .chain(detected.iter().flat_map(BTreeMap::keys))
        .cloned()
        .collect();
    let is_task_only = |index: usize, answers: &[Answers]| {
        !file_detected[index] && answers[index].discover.is_none()
    };

    // If another extension discovered a new project folder, re-ask cached
    // task-only extensions so they see it too.
    for index in 0..extensions.len() {
        if is_task_only(index, &answers)
            && !stale.contains(&index)
            && all_projects
                .iter()
                .any(|folder| !answers[index].tasks.contains_key(folder))
        {
            answers[index].tasks.clear();
            stale.push(index);
        }
    }

    let questions: Vec<(usize, String, TasksRequest)> = stale
        .iter()
        .flat_map(|index| {
            let targets: Vec<&String> = if is_task_only(*index, &answers) {
                all_projects.iter().collect()
            } else {
                detected[*index].keys().collect()
            };
            targets.into_iter().map(move |folder| {
                let request = TasksRequest {
                    v: MessageVersion,
                    project: relative_path::shown(folder).to_owned(),
                };
                (*index, folder.clone(), request)
            })
        })
        .collect();
    let replies: Vec<Option<TasksAnswer>> = future::try_join_all(
        questions
            .iter()
            .map(|(index, _, request)| extensions[*index].tasks(sys, request)),
    )
    .await?;
    for ((index, folder, _), reply) in questions.into_iter().zip(replies) {
        answers[index].tasks.insert(folder, reply);
    }

    if !stale.is_empty() {
        for index in &stale {
            let task_only = is_task_only(*index, &answers);
            let entry = &mut answers[*index];
            let tracked: BTreeSet<&String> = if task_only {
                project_configs.iter().chain(&fixed[*index]).collect()
            } else {
                entry
                    .discover
                    .iter()
                    .flat_map(|answer| &answer.read)
                    .chain(&fixed[*index])
                    .collect()
            };
            entry.files = answer_cache::hash_files(sys, root, tracked)?;
        }
        for (extension, entry) in extensions.iter().zip(&answers) {
            cache.insert(extension.name().clone(), entry.clone());
        }
        cache.write(sys, root)?;
    }

    let mut inferences = Inferences::new();
    for (index, extension) in extensions.iter().enumerate() {
        let local = local_files[index];
        let supplier = Supplier::Extension {
            name: extension.name().clone(),
            schema: extension.schema(),
        };
        if is_task_only(index, &answers) {
            for folder in &all_projects {
                let tasks = collect_tasks(local, answers[index].tasks.get(folder), &supplier);
                if !tasks.is_empty() {
                    inferences
                        .entry(folder.clone())
                        .or_default()
                        .push(Inference {
                            extension: extension.name().clone(),
                            detected: false,
                            depends: BTreeSet::new(),
                            after: Vec::new(),
                            tasks,
                        });
                }
            }
        } else {
            for (folder, found) in &detected[index] {
                let tasks = collect_tasks(local, answers[index].tasks.get(folder), &supplier);
                inferences
                    .entry(folder.clone())
                    .or_default()
                    .push(Inference {
                        extension: extension.name().clone(),
                        detected: true,
                        depends: found.depends.clone(),
                        after: found.after.iter().cloned().collect(),
                        tasks,
                    });
            }
        }
    }
    Ok(inferences)
}

/// Merges a local extension's static `[task.N]` tables with the `tasks` answer
/// for one folder.
fn collect_tasks(
    local: Option<&ExtensionFile>,
    answer: Option<&Option<TasksAnswer>>,
    supplier: &Supplier,
) -> BTreeMap<TaskName, Task> {
    let mut tasks = BTreeMap::new();
    let stated = local.iter().flat_map(|file| &file.tasks);
    let answered = answer
        .and_then(Option::as_ref)
        .into_iter()
        .flat_map(|answer| &answer.tasks);
    for (name, table) in stated.chain(answered) {
        tasks.insert(name.clone(), table.to_task(name.clone(), supplier.clone()));
    }
    tasks
}

/// The root file and every project file read by the graph, which task-only
/// extensions (such as `docker`) may read to supply tasks.
fn project_config_files(files: &BTreeMap<String, ProjectFile>) -> BTreeSet<String> {
    let mut paths = BTreeSet::from([Configuration::ROOT_FILE.to_owned()]);
    for folder in files.keys() {
        if !folder.is_empty() {
            paths.insert(relative_path::join(folder, Configuration::FILE_NAME));
        }
    }
    paths
}

/// The files an extension's entry depends on besides what its `discover`
/// answer read: every manifest the walk found for its `detect_files`, plus
/// for a local extension its own file and the file of its `[detect]` table in
/// each folder the walk found it in.
fn fixed_files(
    local: Option<&ExtensionFile>,
    walk: &Walk,
    extension: &ExtensionName,
) -> BTreeSet<String> {
    let mut files = BTreeSet::new();
    for path in walk.watched.get(extension).into_iter().flatten() {
        files.insert(path.clone());
    }
    let Some(local) = local else {
        return files;
    };
    files.insert(relative_path::slashed(&ExtensionFile::path(extension)));
    if let Some(detect) = &local.detect {
        for folder in walk.detected.get(extension).into_iter().flatten() {
            files.insert(relative_path::join(folder, &detect.file));
        }
    }
    files
}

/// The folders `extension` detects, each with the folders its manifest says
/// it depends on and any cross-project task prerequisites: those of its
/// `discover` answer and those the walk found its `[detect]` file in. A
/// project the answer places inside a nested workspace belongs to that
/// workspace and is left out.
///
/// # Errors
///
/// When the answer names a path that is not a folder inside the workspace.
fn folders(
    extension: &ExtensionName,
    answer: Option<&DiscoverAnswer>,
    walk: &Walk,
) -> Result<BTreeMap<String, DetectedFolder>, ExtensionError> {
    let mut folders: BTreeMap<String, DetectedFolder> = BTreeMap::new();
    for folder in walk.detected.get(extension).into_iter().flatten() {
        folders.entry(folder.clone()).or_default();
    }
    for project in answer.iter().flat_map(|answer| &answer.projects) {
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
        Err(ExtensionError::Malformed {
            extension: extension.clone(),
            question: Question::Discover,
            reason: format!("`{path}` is not a folder inside the workspace"),
        })
    }
}

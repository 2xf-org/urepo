//! Joining the graph, the tools and the extensions into a task's key
//! document.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Mutex;

use serde::Serialize;
use urepo_sys::{Platform, Sys};

use crate::error::Error;
use crate::extension::{InputsRequest, MessageVersion, Registry};
use crate::graph::Graph;
use crate::key::{After, InputCache, InputFile, InputFiles, Key, KeyDocument, KeyPlatform};
use crate::model::{Hash, ImageName, Project, Supplier, Task, TaskAddress, ToolName, Version};
use crate::run::commands::task_state::{MissingTool, Reason};
use crate::tool::{Catalog, ToolError, Toolbox};

/// What computing a key reads besides the workspace's files: the graph, the
/// extensions that answer `inputs`, and the tools of this machine.
#[derive(Clone, Copy)]
pub(crate) struct Keying<'call> {
    pub(crate) graph: &'call Graph,
    pub(crate) registry: &'call Registry,
    pub(crate) toolbox: &'call Toolbox,
}

/// A task's key document with its cached key, hashed input files, and any
/// paths that must exist on disk for a store record to satisfy it.
#[derive(Clone, Debug)]
pub(crate) struct TaskDocument {
    pub(crate) document: KeyDocument,
    key: Key,
    pub(crate) files: Vec<InputFile>,
    pub(crate) values: BTreeMap<String, String>,
    pub(crate) present: Vec<String>,
}

impl TaskDocument {
    /// Builds a [`TaskDocument`] and computes its [`Key`] once.
    fn new(
        document: KeyDocument,
        files: Vec<InputFile>,
        values: BTreeMap<String, String>,
        present: Vec<String>,
    ) -> Self {
        let key = document.key();
        Self {
            document,
            key,
            files,
            values,
            present,
        }
    }

    /// The key: the BLAKE3 hash of the canonical JSON document.
    pub(crate) const fn key(&self) -> Key {
        self.key
    }

    /// The first path in `present` that does not exist under `root`, or `None`
    /// when every required path exists on disk.
    pub(crate) fn missing_on_disk(&self, sys: &dyn Sys, root: &std::path::Path) -> Option<&str> {
        self.present
            .iter()
            .find(|path| !matches!(sys.metadata(&root.join(path)), Ok(Some(_))))
            .map(String::as_str)
    }
}

/// A tool that has no archive for this platform, which makes the tasks of
/// its project not applicable here.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Unsupported {
    /// The tool.
    pub tool: ToolName,
    /// The version the project resolves.
    pub version: Version,
    /// This machine's platform, such as `windows-x86_64`.
    pub platform: String,
}

/// The first of `tools` that `catalog` has no archive of for `platform`.
/// Any other refusal of the catalog is left to the tool's pin, which reports
/// it as an error.
fn unsupported(
    catalog: &Catalog,
    tools: BTreeMap<ToolName, Version>,
    platform: Platform,
) -> Option<Unsupported> {
    tools.into_iter().find_map(
        |(tool, version)| match catalog.source(&tool, &version, platform) {
            Err(ToolError::UnsupportedPlatform { .. }) => Some(Unsupported {
                tool,
                version,
                platform: platform.to_string(),
            }),
            _ => None,
        },
    )
}

/// What a task takes from the tasks it waits for: for each task of its
/// `after`, its key or outputs hash, and for each image, the key of the task
/// that builds it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Earlier {
    pub(crate) after: BTreeMap<TaskAddress, After>,
    pub(crate) images: BTreeMap<ImageName, Key>,
}

/// What a later task's key takes from an earlier one.
enum Contribution {
    /// Nothing: the earlier task declares no outputs and sets `cache = false`
    /// or `local = true`, so the edge only orders the two without putting a
    /// machine-local key into portable downstream keys.
    Nothing,
    /// This value.
    Value(After),
    /// A value not known until the earlier task runs.
    Unknown,
}

/// What `task`, whose key is `key` and whose outputs hash to `outputs`
/// when known, gives the keys of the tasks that list it in `after`: the hash
/// of its outputs when it declares outputs, and otherwise its key unless the
/// task is uncached or local-only.
fn contribution(task: &Task, key: Option<Key>, outputs: Option<Hash>) -> Contribution {
    let value = if task.outputs.is_empty() {
        if !task.cache || task.local {
            return Contribution::Nothing;
        }
        key.map(After::Key)
    } else {
        outputs.map(After::Outputs)
    };
    value.map_or(Contribution::Unknown, Contribution::Value)
}

/// Collects what the key of `address` takes from its predecessors and image
/// builders, returning the known values alongside any predecessors whose
/// contribution is not yet known.
pub(crate) fn earlier(
    graph: &Graph,
    address: &TaskAddress,
    lookup: impl Fn(&TaskAddress) -> (Option<Key>, Option<Hash>),
) -> (Earlier, Vec<TaskAddress>) {
    let project = graph
        .project(&address.project)
        .expect("a planned task's project is in the graph");
    let task = project
        .tasks
        .get(&address.task)
        .expect("a planned task is in its project");
    let after: BTreeSet<TaskAddress> = task
        .after
        .iter()
        .filter_map(|reference| graph.resolve(&project.name, reference).ok())
        .flatten()
        .collect();
    let image_tasks: BTreeMap<ImageName, TaskAddress> = task
        .images
        .iter()
        .filter_map(|image| Some((image.clone(), graph.image_task(image)?)))
        .collect();
    let mut earlier = Earlier::default();
    let mut waiting = Vec::new();
    for first in after {
        let earlier_task = graph
            .task(&first)
            .expect("a predecessor task is in the graph");
        let (key, outputs) = lookup(&first);
        match contribution(earlier_task, key, outputs) {
            Contribution::Nothing => {}
            Contribution::Value(value) => {
                earlier.after.insert(first, value);
            }
            Contribution::Unknown => waiting.push(first),
        }
    }
    for (image, builder) in image_tasks {
        let (key, _) = lookup(&builder);
        match key {
            Some(key) => {
                earlier.images.insert(image, key);
            }
            None => waiting.push(builder),
        }
    }
    (earlier, waiting)
}

impl<'call> Keying<'call> {
    /// The project and the task at `address`.
    ///
    /// # Panics
    ///
    /// When `address` is not a task of the graph, which every caller takes
    /// from the graph.
    pub(crate) fn task(&self, address: &TaskAddress) -> (&'call Project, &'call Task) {
        let project = self
            .graph
            .project(&address.project)
            .expect("a planned task's project is in the graph");
        let task = project
            .tasks
            .get(&address.task)
            .expect("a planned task is in its project");
        (project, task)
    }

    /// What the key of `address` takes from its predecessors, alongside any
    /// whose contribution is not yet known.
    pub(crate) fn earlier(
        &self,
        address: &TaskAddress,
        lookup: impl Fn(&TaskAddress) -> (Option<Key>, Option<Hash>),
    ) -> (Earlier, Vec<TaskAddress>) {
        earlier(self.graph, address, lookup)
    }

    /// The first tool of the project of `address` that the catalog has no
    /// archive of for this platform, or `None` when the task can run here.
    pub(crate) fn unsupported(
        &self,
        catalog: &Catalog,
        address: &TaskAddress,
    ) -> Option<Unsupported> {
        let (project, _) = self.task(address);
        unsupported(
            catalog,
            self.toolbox.resolve(project),
            self.toolbox.platform(),
        )
    }

    /// Why the key of `address` cannot be computed on this machine: the
    /// first tool of its project that the lock file has no archive of, or
    /// `None` when every tool is locked. Other refusals of the lock are left
    /// to [`Keying::document`], which reports them as errors.
    pub(crate) fn unlocked(&self, address: &TaskAddress) -> Option<Reason> {
        let (project, task) = self.task(address);
        match self.toolbox.pins(project, task.platform) {
            Err(ToolError::NotLocked { tool, version }) => Some(Reason::ToolMissing {
                tool,
                version,
                missing: MissingTool::NotLocked,
            }),
            Ok(_) | Err(_) => None,
        }
    }

    /// The key document of `address`, given what it takes from the tasks it
    /// waits for.
    ///
    /// # Errors
    ///
    /// When a tool is not locked, the extension that supplied the task fails
    /// to answer `inputs`, or an input cannot be read.
    pub(crate) async fn document(
        &self,
        sys: &dyn Sys,
        address: &TaskAddress,
        earlier: Earlier,
    ) -> Result<TaskDocument, Error> {
        let mut cache = pass(self.registry);
        self.document_cached(sys, address, earlier, &mut cache)
            .await
    }

    /// As [`Keying::document`], reusing walked trees and file hashes in
    /// `cache`.
    ///
    /// # Errors
    ///
    /// As [`Keying::document`].
    pub(crate) async fn document_cached(
        &self,
        sys: &dyn Sys,
        address: &TaskAddress,
        earlier: Earlier,
        cache: &mut InputCache,
    ) -> Result<TaskDocument, Error> {
        let (project, task) = self.task(address);
        let extra = self.extension_inputs(sys, address, task).await?;
        let files = self.collect_inputs(sys, project, task, &extra.files, &extra.values, cache)?;
        self.assemble(sys, address, earlier, files, extra.values, extra.present)
    }

    /// As [`Keying::document_cached`], acquiring `cache` only for synchronous
    /// file collection so no lock is ever held across an `.await`.
    ///
    /// # Errors
    ///
    /// As [`Keying::document`].
    pub(crate) async fn document_shared(
        &self,
        sys: &dyn Sys,
        address: &TaskAddress,
        earlier: Earlier,
        cache: Option<&Mutex<InputCache>>,
    ) -> Result<TaskDocument, Error> {
        let (project, task) = self.task(address);
        let extra = self.extension_inputs(sys, address, task).await?;
        let files = match cache {
            Some(shared) => {
                let mut guard = shared
                    .lock()
                    .expect("input cache lock is only held for non-panicking map operations");
                self.collect_inputs(sys, project, task, &extra.files, &extra.values, &mut guard)?
            }
            None => self.collect_inputs(
                sys,
                project,
                task,
                &extra.files,
                &extra.values,
                &mut pass(self.registry),
            )?,
        };
        self.assemble(sys, address, earlier, files, extra.values, extra.present)
    }

    /// Collects and hashes `task`'s input files using `cache`.
    fn collect_inputs(
        &self,
        sys: &dyn Sys,
        project: &Project,
        task: &Task,
        extension_files: &[String],
        values: &BTreeMap<String, String>,
        cache: &mut InputCache,
    ) -> Result<Vec<InputFile>, Error> {
        let workspace = self.graph.workspace();
        let dependencies: Vec<PathBuf> = self
            .graph
            .dependencies(&project.name)
            .into_iter()
            .filter_map(|name| self.graph.project(name))
            .map(|dependency| dependency.folder.clone())
            .collect();
        let projects: Vec<PathBuf> = self
            .graph
            .projects()
            .map(|other| other.folder.clone())
            .collect();
        let inputs = InputFiles {
            workspace: &workspace.folder,
            project: &project.folder,
            dependencies: &dependencies,
            projects: &projects,
            patterns: &task.inputs,
            outputs: &task.outputs,
            files: extension_files,
            values,
        };
        Ok(inputs.collect_cached(sys, cache)?)
    }

    /// Assembles a [`TaskDocument`] from already collected input files,
    /// extension values, and paths required on disk.
    fn assemble(
        &self,
        sys: &dyn Sys,
        address: &TaskAddress,
        earlier: Earlier,
        files: Vec<InputFile>,
        values: BTreeMap<String, String>,
        present: Vec<String>,
    ) -> Result<TaskDocument, Error> {
        let (project, task) = self.task(address);
        let workspace = self.graph.workspace();
        let env = workspace.variables_of(project);
        let document = KeyDocument {
            v: KeyDocument::VERSION,
            task: address.clone(),
            ext: task.supplier.clone(),
            run: task.run.clone(),
            env,
            pass: task
                .pass
                .iter()
                .map(|name| (name.clone(), sys.variable(name.as_str())))
                .collect(),
            secrets: task.secrets.iter().cloned().collect(),
            tools: self.toolbox.pins(project, task.platform)?,
            platform: KeyPlatform::of(task.platform, self.toolbox.platform()),
            inputs: InputFiles::digest(&files, &values),
            after: earlier.after,
            images: earlier.images,
        };
        Ok(TaskDocument::new(document, files, values, present))
    }

    /// The files, values, and required on-disk paths the extension that
    /// supplied `task` adds; empty for an explicit task or an extension that
    /// does not answer.
    async fn extension_inputs(
        &self,
        sys: &dyn Sys,
        address: &TaskAddress,
        task: &Task,
    ) -> Result<ExtraInputs, Error> {
        let Supplier::Extension { name, .. } = &task.supplier else {
            return Ok(ExtraInputs::default());
        };
        let Some(extension) = self.registry.get(name) else {
            return Ok(ExtraInputs::default());
        };
        let (project, _) = self.task(address);
        let request = InputsRequest {
            v: MessageVersion,
            task: address.clone(),
            project: Graph::path_of(project),
        };
        Ok(match extension.inputs(sys, &request).await? {
            Some(answer) => ExtraInputs {
                files: answer.files,
                values: answer.values,
                present: answer.present,
            },
            None => ExtraInputs::default(),
        })
    }
}

/// The cache of one pass over keys, which begins with every extension
/// checking its cached answers again.
pub(crate) fn pass(registry: &Registry) -> InputCache {
    for extension in registry.iter() {
        extension.recheck();
    }
    InputCache::default()
}

/// Extension-supplied input files, values, and required on-disk paths.
#[derive(Default)]
struct ExtraInputs {
    files: Vec<String>,
    values: BTreeMap<String, String>,
    present: Vec<String>,
}

#[cfg(test)]
mod tests {
    use urepo_sys::{Architecture, OperatingSystem};

    use super::*;

    #[test]
    fn a_tool_without_an_archive_for_the_platform_makes_its_tasks_not_applicable() {
        let catalog: Catalog = toml_edit::de::from_str(
            r#"
            [duckdb]
            url = "https://example.test/duckdb-{version}-{target}.{format}"

            [duckdb.platform.linux-x86_64]
            target = "linux-amd64"
            format = "zip"
            bin = ["."]
            "#,
        )
        .unwrap();
        let tools = BTreeMap::from([("duckdb".parse().unwrap(), "1.4.1".parse().unwrap())]);
        let linux = Platform {
            operating_system: OperatingSystem::Linux,
            architecture: Architecture::X86_64,
        };
        let windows = Platform {
            operating_system: OperatingSystem::Windows,
            architecture: Architecture::Aarch64,
        };
        assert_eq!(unsupported(&catalog, tools.clone(), linux), None);
        let found = unsupported(&catalog, tools, windows).expect("windows has no archive");
        assert_eq!(found.tool.as_str(), "duckdb");
        assert_eq!(found.platform, "windows-aarch64");
    }
}

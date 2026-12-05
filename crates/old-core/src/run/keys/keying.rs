//! Joining the graph, the tools and the extensions into a task's key
//! document.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Mutex;

use serde::Serialize;
use urepo_sys::{Platform, Sys};

use crate::error::Error;
use crate::extension::{InputsRequest, Registry};
use crate::graph::Graph;
use crate::key::{After, InputCache, InputFile, InputFiles, Key, KeyDocument, KeyPlatform};
use crate::model::{Hash, Project, Supplier, Task, TaskAddress, ToolName, Version};
use crate::run::commands::task_state::Reason;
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
    tools.into_iter().find_map(|(tool, version)| {
        match catalog.source(&tool, &version, None, platform) {
            Err(ToolError::UnsupportedPlatform { .. }) => Some(Unsupported {
                tool,
                version,
                platform: platform.to_string(),
            }),
            _ => None,
        }
    })
}

/// What a task takes from the tasks it waits for: for each task of its
/// `after`, its key or outputs hash.
#[derive(Clone, Debug, Default)]
pub(crate) struct Earlier {
    pub(crate) after: BTreeMap<TaskAddress, After>,
}

/// What keying reads of a task that another task waits for.
#[derive(Clone, Copy)]
pub(crate) struct Predecessor {
    /// Whether it cannot run on this platform.
    pub(crate) not_applicable: bool,
    /// Its key, when known.
    pub(crate) key: Option<Key>,
    /// The hash of its outputs, when known.
    pub(crate) outputs: Option<Hash>,
}

/// Whether the key of a task can be computed now.
pub(crate) enum Keyable {
    /// It can, from what it takes from the tasks it waits for.
    Ready(Earlier),
    /// It depends on values from these tasks that are not known yet.
    Waiting { on: Vec<TaskAddress> },
    /// The task cannot run on this platform.
    NotApplicable { reason: Reason },
    /// It cannot be computed: a tool its project needs is not locked.
    KeyUnknown { reason: Reason },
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

    /// Whether the key of `address` can be computed, given what
    /// `predecessor` knows of each task it waits for. The task is not
    /// applicable when a task it waits for is not, or when its project
    /// resolves a tool that the catalog has no archive of for this platform.
    /// Otherwise it waits while a value its key takes from such a task is
    /// unknown, and its key is unknown while a tool of its project is not
    /// locked.
    pub(crate) fn keyable(
        &self,
        address: &TaskAddress,
        predecessor: impl Fn(&TaskAddress) -> Predecessor,
    ) -> Keyable {
        let predecessors = self
            .graph
            .predecessors(address)
            .expect("a planned task is in the graph");
        if let Some(from) = predecessors
            .iter()
            .find(|first| predecessor(first).not_applicable)
        {
            let reason = Reason::Inherited { from: from.clone() };
            return Keyable::NotApplicable { reason };
        }
        let (project, task) = self.task(address);
        let tools = self.toolbox.resolve(project);
        if let Some(missing) = unsupported(self.toolbox.catalog(), tools, self.toolbox.platform()) {
            let reason = Reason::Unsupported(missing);
            return Keyable::NotApplicable { reason };
        }
        let after: BTreeSet<TaskAddress> = task
            .after
            .iter()
            .filter_map(|reference| self.graph.resolve(&project.name, reference).ok())
            .flatten()
            .collect();
        let mut earlier = Earlier::default();
        let mut on = Vec::new();
        for first in after {
            let earlier_task = self
                .graph
                .task(&first)
                .expect("a predecessor task is in the graph");
            let Predecessor { key, outputs, .. } = predecessor(&first);
            match contribution(earlier_task, key, outputs) {
                Contribution::Nothing => {}
                Contribution::Value(value) => {
                    earlier.after.insert(first, value);
                }
                Contribution::Unknown => on.push(first),
            }
        }
        if !on.is_empty() {
            return Keyable::Waiting { on };
        }
        if let Some(reason) = self.unlocked(address) {
            return Keyable::KeyUnknown { reason };
        }
        Keyable::Ready(earlier)
    }

    /// Why the key of `address` cannot be computed on this machine: the
    /// first tool of its project that the lock file has no archive of, or
    /// `None` when every tool is locked. Other refusals of the lock are left
    /// to [`Keying::document`], which reports them as errors.
    pub(crate) fn unlocked(&self, address: &TaskAddress) -> Option<Reason> {
        let (project, task) = self.task(address);
        match self.toolbox.pins(project, task.platform) {
            Err(ToolError::NotLocked { tool, version }) => {
                Some(Reason::ToolNotLocked { tool, version })
            }
            Ok(_) | Err(_) => None,
        }
    }

    /// The key document of `address`, given what it takes from the tasks it
    /// waits for, reusing walked trees and file hashes in `cache`. The lock
    /// on `cache` is held only while files are collected, never across an
    /// `.await`.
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
        cache: &Mutex<InputCache>,
    ) -> Result<TaskDocument, Error> {
        let (project, task) = self.task(address);
        let extra = self.extension_inputs(sys, address, task).await?;
        let mut guard = cache
            .lock()
            .expect("input cache lock is only held for non-panicking map operations");
        let files =
            self.collect_inputs(sys, project, task, &extra.files, &extra.values, &mut guard)?;
        drop(guard);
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

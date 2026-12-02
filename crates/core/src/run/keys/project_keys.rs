//! The keys of a project's cached tasks, computed without running anything, for the gate *checks* of a release.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use urepo_sys::Sys;

use crate::error::Error;
use crate::extension::Registry;
use crate::graph::Graph;
use crate::key::{InputCache, Key, KeyDocument, KeyPlatform};
use crate::model::{ProjectName, TaskAddress};
use crate::run::commands::task_state::{MissingTool, Reason};
use crate::run::keys::keying::{self, Keying};
use crate::run::survey::{self, Freshness, Surveyed};
use crate::run::task_run_request::StoreUse;
use crate::store::{Record, Records};
use crate::tool::{Catalog, ToolError, Toolbox};

/// What the walk knows of one task's key without running anything.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum TaskKey {
    /// The key has a record in the store that was searched.
    Recorded {
        /// The key.
        key: Key,
        /// Its record.
        record: Record,
    },
    /// The key is known and has no record there.
    Unrecorded {
        /// The key.
        key: Key,
    },
    /// The key depends on the outputs of these tasks, which have no record.
    Waiting {
        /// The tasks.
        on: Vec<TaskAddress>,
    },
    /// The task cannot run on this platform.
    NotApplicable {
        /// Why.
        reason: Reason,
    },
}

/// Every key of `project`'s cached tasks, by task, from the workspace's
/// files as they are on disk. The tasks they wait for, in any project, are
/// looked up in `records`, and a hit supplies the hash of its outputs for
/// downstream keys; nothing runs and nothing is written.
///
/// The gate *checks* calls this with the records under `trusted`, on a
/// worktree of the target commit.
///
/// # Errors
///
/// When `project` names no project, a key cannot be computed, or the store
/// cannot be read.
pub async fn project_keys(
    sys: &dyn Sys,
    graph: &Graph,
    registry: &Registry,
    tools: &Toolbox,
    records: Records<'_>,
    project: &ProjectName,
) -> Result<BTreeMap<TaskAddress, TaskKey>, Error> {
    let cached: Vec<TaskAddress> = graph
        .select_projects(Some(project.as_str()), &graph.workspace().folder)?
        .into_iter()
        .filter(|selected| selected.name == *project)
        .flat_map(|selected| {
            selected
                .tasks
                .values()
                .filter(|task| task.cache)
                .map(|task| TaskAddress {
                    project: selected.name.clone(),
                    task: task.name.clone(),
                })
        })
        .collect();
    let mut keys = task_keys(sys, graph, registry, tools, records, &cached).await?;
    keys.retain(|task, _| cached.contains(task));
    Ok(keys)
}

/// What the walk knows of the key of each of `tasks` and of every task they
/// wait for, by task, with `records` as the store; nothing runs and nothing
/// is written. A task with `cache = false` is always
/// [`Unrecorded`](TaskKey::Unrecorded).
///
/// `urepo ci jobs` and `urepo ci result` call this over every task with the
/// records of the store and the prefixes of continuous integration.
///
/// # Errors
///
/// When a key cannot be computed, among them
/// [`ToolError::NotLockedForTasks`] naming every task whose tools are not
/// locked, or the store cannot be read.
pub(crate) async fn task_keys(
    sys: &dyn Sys,
    graph: &Graph,
    registry: &Registry,
    tools: &Toolbox,
    records: Records<'_>,
    tasks: &[TaskAddress],
) -> Result<BTreeMap<TaskAddress, TaskKey>, Error> {
    let keying = Keying {
        graph,
        registry,
        toolbox: tools,
    };
    let plan = graph.task_order(tasks);
    let surveyed =
        survey::survey(sys, keying, records, &plan, StoreUse::Use, &BTreeSet::new()).await?;
    let mut keys = BTreeMap::new();
    let mut unlocked = Unlocked::default();
    for (task, surveyed) in plan.into_iter().zip(surveyed) {
        let key = match surveyed {
            Surveyed::Current { document, record } => TaskKey::Recorded {
                key: document.key(),
                record,
            },
            Surveyed::Stale { document, .. } => TaskKey::Unrecorded {
                key: document.key(),
            },
            Surveyed::Waiting { on } => TaskKey::Waiting { on },
            Surveyed::NotApplicable { reason } => TaskKey::NotApplicable { reason },
            Surveyed::KeyUnknown { reason } => {
                unlocked.add(task, &reason);
                continue;
            }
        };
        keys.insert(task, key);
    }
    unlocked.check()?;
    Ok(keys)
}

/// The tasks whose keys cannot be computed because a tool they need is not
/// locked, gathered so that one error names all of them.
#[derive(Default)]
struct Unlocked {
    tools: BTreeSet<String>,
    tasks: Vec<TaskAddress>,
}

impl Unlocked {
    fn add(&mut self, task: TaskAddress, reason: &Reason) {
        if let Reason::ToolMissing { tool, version, .. } = reason {
            self.tools.insert(format!("{tool} {version}"));
        }
        self.tasks.push(task);
    }

    /// [`ToolError::NotLockedForTasks`] when a task was added.
    fn check(self) -> Result<(), ToolError> {
        if self.tasks.is_empty() {
            return Ok(());
        }
        Err(ToolError::NotLockedForTasks {
            tools: self.tools.into_iter().collect(),
            tasks: self.tasks,
        })
    }
}

/// As [`task_keys`], with a key computed for each platform of `tools`, one
/// toolbox per platform, and any recorded key counting: the key for the
/// platform a task really runs on in continuous integration, which this
/// machine cannot know from a runner label.
///
/// For each task, the toolboxes are tried in order; one whose lock lacks a
/// pin of a tool the task's project resolves, or whose platform the catalog
/// has no archive for, is skipped. The first recorded key wins, and the
/// tasks that wait for it take their values from that record. A task
/// recorded on no platform reports the first platform's key. Only the
/// planner of continuous integration and the trusted lookups of a release
/// read keys this way; a run on a laptop asks for this machine's platform
/// alone.
///
/// # Errors
///
/// When a key cannot be computed, tasks' tools are pinned for none of the
/// platforms ([`ToolError::NotLockedForTasks`], which names every such task),
/// or the store cannot be read.
///
/// # Panics
///
/// Never: every planned task is in the graph.
pub(crate) async fn task_keys_on_any_platform(
    sys: &dyn Sys,
    graph: &Graph,
    registry: &Registry,
    tools: &[Toolbox],
    records: Records<'_>,
    tasks: &[TaskAddress],
) -> Result<BTreeMap<TaskAddress, TaskKey>, Error> {
    let catalog = Catalog::bundled();
    let plan = graph.task_order(tasks);
    let mut found: BTreeMap<TaskAddress, TaskKey> = BTreeMap::new();
    let mut unlocked = Unlocked::default();
    let mut cache = InputCache::default();
    for address in &plan {
        let predecessors = graph
            .predecessors(address)
            .expect("a planned task is in the graph");
        if let Some(from) = predecessors
            .iter()
            .find(|earlier| matches!(found.get(*earlier), Some(TaskKey::NotApplicable { .. })))
        {
            let reason = Reason::Inherited { from: from.clone() };
            found.insert(address.clone(), TaskKey::NotApplicable { reason });
            continue;
        }
        let (earlier, on) = keying::earlier(graph, address, |first| match found.get(first) {
            Some(TaskKey::Recorded { key, record }) => (Some(*key), Some(record.outputs)),
            Some(TaskKey::Unrecorded { key }) => (Some(*key), None),
            _ => (None, None),
        });
        let mut settled: Option<TaskKey> = None;
        let mut unsupported: Option<Reason> = None;
        let mut unpinned: Option<Reason> = None;
        let mut refused: Option<ToolError> = None;
        // Built once on the first eligible platform; later platforms only swap
        // `tools` and `platform`, avoiding repeated file walks and hashing.
        let mut base_document: Option<KeyDocument> = None;
        for toolbox in tools {
            let keying = Keying {
                graph,
                registry,
                toolbox,
            };
            let (project, task) = keying.task(address);
            if let Some(missing) = keying.unsupported(catalog, address) {
                unsupported.get_or_insert(Reason::Unsupported(missing));
                continue;
            }
            let pins = match toolbox.pins(project, task.platform) {
                Ok(pins) => pins,
                Err(ToolError::NotLocked { tool, version }) => {
                    unpinned.get_or_insert(Reason::ToolMissing {
                        tool,
                        version,
                        missing: MissingTool::NotLocked,
                    });
                    continue;
                }
                Err(other) => {
                    refused.get_or_insert(other);
                    continue;
                }
            };
            if !on.is_empty() {
                settled = Some(TaskKey::Waiting { on: on.clone() });
                break;
            }
            let key = match &mut base_document {
                Some(document) => {
                    document.tools = pins;
                    document.platform = KeyPlatform::of(task.platform, toolbox.platform());
                    document.key()
                }
                None => {
                    let computed = keying
                        .document_cached(sys, address, earlier.clone(), &mut cache)
                        .await?;
                    let key = computed.key();
                    base_document = Some(computed.document);
                    key
                }
            };
            let lookup = records.lookup(&key);
            if let Freshness::Current(record) =
                survey::freshness(task, false, StoreUse::Use, None, lookup).await?
            {
                settled = Some(TaskKey::Recorded { key, record });
                break;
            }
            settled.get_or_insert(TaskKey::Unrecorded { key });
        }
        let key = match (settled, unsupported, unpinned, refused) {
            (Some(key), _, _, _) => key,
            (None, Some(reason), _, _) => TaskKey::NotApplicable { reason },
            (None, None, Some(reason), _) => {
                unlocked.add(address.clone(), &reason);
                continue;
            }
            (None, None, None, Some(error)) => return Err(error.into()),
            (None, None, None, None) => continue,
        };
        found.insert(address.clone(), key);
    }
    unlocked.check()?;
    Ok(found)
}

//! The keys of tasks as continuous integration runs them, computed without
//! running anything: for `urepo ci jobs`, `urepo ci run` and the gate
//! *checks* of a release.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Mutex;

use futures::future;
use serde::Serialize;
use urepo_sys::{Platform, Sys};

use crate::ci::CiError;
use crate::error::Error;
use crate::extension::Registry;
use crate::graph::Graph;
use crate::key::{InputCache, Key};
use crate::model::TaskAddress;
use crate::run::commands::task_state::Reason;
use crate::run::keys::keying::{self, Keying};
use crate::run::survey::{self, Freshness};
use crate::run::task_run_request::StoreUse;
use crate::store::{Record, Records};
use crate::tool::{ToolError, Toolbox};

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
    /// The task cannot run on its platform.
    NotApplicable {
        /// Why.
        reason: Reason,
    },
}

/// What the walk knows of the key of each of `tasks` and of every task they
/// wait for, by task, with `records` as the store; nothing runs and nothing
/// is written. Each task is keyed for the platform it runs on in continuous
/// integration ([`Task::ci_platform`](crate::model::Task::ci_platform)), with
/// the tools `home` holds as the lock pins them there. The tasks whose
/// predecessors are known are keyed and looked up together.
///
/// # Errors
///
/// [`CiError::NoPlatform`] for a task whose platform is not known, and
/// otherwise when a key cannot be computed, among them [`ToolError::NotLockedForTasks`]
/// naming every task whose tools are not locked for its platform, or the
/// store cannot be read.
///
/// # Panics
///
/// Never: every planned task is in the graph.
pub(crate) async fn ci_task_keys(
    sys: &dyn Sys,
    graph: &Graph,
    registry: &Registry,
    home: &Toolbox,
    records: Records<'_>,
    tasks: &[TaskAddress],
) -> Result<BTreeMap<TaskAddress, TaskKey>, Error> {
    let plan = graph.task_order(tasks);
    let mut platforms: HashMap<&TaskAddress, Platform> = HashMap::new();
    let mut toolboxes: HashMap<Platform, Toolbox> = HashMap::new();
    for address in &plan {
        let task = graph.task(address).expect("a planned task is in the graph");
        let Some(platform) = task.ci_platform() else {
            return Err(CiError::NoPlatform {
                task: address.clone(),
                runner: task.runner.clone().unwrap_or_default(),
            }
            .into());
        };
        platforms.insert(address, platform);
        toolboxes
            .entry(platform)
            .or_insert_with(|| home.for_platform(platform));
    }
    let cache = Mutex::new(keying::pass(registry));
    let mut found: BTreeMap<TaskAddress, TaskKey> = BTreeMap::new();
    let mut settled: BTreeSet<&TaskAddress> = BTreeSet::new();
    let mut unlocked = Unlocked::default();
    let mut left: Vec<&TaskAddress> = plan.iter().collect();
    while !left.is_empty() {
        let (ready, later): (Vec<&TaskAddress>, Vec<&TaskAddress>) =
            left.into_iter().partition(|address| {
                graph
                    .predecessors(address)
                    .expect("a planned task is in the graph")
                    .iter()
                    .all(|earlier| settled.contains(earlier))
            });
        let keyed = future::join_all(ready.iter().map(|address| {
            let keying = Keying {
                graph,
                registry,
                toolbox: &toolboxes[&platforms[*address]],
            };
            key_of(sys, keying, records, address, &found, &cache)
        }))
        .await;
        for (address, outcome) in ready.into_iter().zip(keyed) {
            match outcome? {
                Outcome::Key(key) => {
                    found.insert(address.clone(), key);
                }
                Outcome::Unlocked(reason) => unlocked.add(address.clone(), &reason),
            }
            settled.insert(address);
        }
        left = later;
    }
    unlocked.check()?;
    Ok(found)
}

/// What keying one task found.
enum Outcome {
    Key(TaskKey),
    /// A tool its project needs is not locked for its platform.
    Unlocked(Reason),
}

/// The key of `address`, whose predecessors are in `found` or have no key.
async fn key_of(
    sys: &dyn Sys,
    keying: Keying<'_>,
    records: Records<'_>,
    address: &TaskAddress,
    found: &BTreeMap<TaskAddress, TaskKey>,
    cache: &Mutex<InputCache>,
) -> Result<Outcome, Error> {
    let predecessors = keying
        .graph
        .predecessors(address)
        .expect("a planned task is in the graph");
    if let Some(from) = predecessors
        .iter()
        .find(|earlier| matches!(found.get(*earlier), Some(TaskKey::NotApplicable { .. })))
    {
        let reason = Reason::Inherited { from: from.clone() };
        return Ok(Outcome::Key(TaskKey::NotApplicable { reason }));
    }
    if let Some(missing) = keying.unsupported(keying.toolbox.catalog(), address) {
        let reason = Reason::Unsupported(missing);
        return Ok(Outcome::Key(TaskKey::NotApplicable { reason }));
    }
    let (earlier, on) = keying.earlier(address, |first| match found.get(first) {
        Some(TaskKey::Recorded { key, record }) => (Some(*key), Some(record.outputs)),
        Some(TaskKey::Unrecorded { key }) => (Some(*key), None),
        _ => (None, None),
    });
    if !on.is_empty() {
        return Ok(Outcome::Key(TaskKey::Waiting { on }));
    }
    if let Some(reason) = keying.unlocked(address) {
        return Ok(Outcome::Unlocked(reason));
    }
    let document = keying
        .document_shared(sys, address, earlier, Some(cache))
        .await?;
    let key = document.key();
    let (_, task) = keying.task(address);
    let lookup = records.lookup(&key);
    Ok(Outcome::Key(
        match survey::freshness(task, false, StoreUse::Use, None, lookup).await? {
            Freshness::Current(record) => TaskKey::Recorded { key, record },
            Freshness::Stale(_) => TaskKey::Unrecorded { key },
        },
    ))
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

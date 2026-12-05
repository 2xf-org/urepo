//! The keys of tasks as continuous integration runs them, computed without
//! running anything: for `urepo ci jobs`, `urepo ci run` and the gate
//! *checks* of a release.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Mutex;

use futures::future;
use urepo_sys::{Platform, Sys};

use crate::ci::CiError;
use crate::error::Error;
use crate::extension::Registry;
use crate::graph::Graph;
use crate::key::InputCache;
use crate::model::TaskAddress;
use crate::run::commands::task_state::Reason;
use crate::run::keys::keying::Keying;
use crate::run::survey::{self, Lookup, Surveyed};
use crate::run::task_run_request::StoreUse;
use crate::store::Records;
use crate::tool::{ToolError, Toolbox};

/// What is known of the key of each of `tasks` and of every task they wait
/// for, by task, with `records` as the store; nothing runs and nothing is
/// written. Each task is keyed for the platform it runs on in continuous
/// integration ([`Task::ci_platform`](crate::model::Task::ci_platform)), with
/// the tools `home` holds as the lock pins them there, and no path an
/// extension requires is checked on this disk. The tasks whose predecessors
/// are known are keyed and looked up together.
///
/// # Errors
///
/// [`CiError::NoPlatform`] naming every task whose platform is not known, and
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
) -> Result<BTreeMap<TaskAddress, Surveyed>, Error> {
    let plan = graph.task_order(tasks);
    let mut platforms: HashMap<&TaskAddress, Platform> = HashMap::new();
    let mut toolboxes: HashMap<Platform, Toolbox> = HashMap::new();
    let mut unknown: BTreeMap<TaskAddress, String> = BTreeMap::new();
    for address in &plan {
        let task = graph.task(address).expect("a planned task is in the graph");
        let Some(platform) = task.ci_platform() else {
            unknown.insert(address.clone(), task.runner.clone().unwrap_or_default());
            continue;
        };
        platforms.insert(address, platform);
        toolboxes
            .entry(platform)
            .or_insert_with(|| home.for_platform(platform));
    }
    if !unknown.is_empty() {
        return Err(CiError::NoPlatform { tasks: unknown }.into());
    }
    let cache = Mutex::new(InputCache::default());
    let lookup = Lookup {
        records,
        store: StoreUse::Use,
        partial: false,
        workspace: None,
    };
    let mut found: BTreeMap<TaskAddress, Surveyed> = BTreeMap::new();
    let mut unlocked = Unlocked::default();
    let mut left: Vec<&TaskAddress> = plan.iter().collect();
    while !left.is_empty() {
        let (ready, later): (Vec<&TaskAddress>, Vec<&TaskAddress>) =
            left.into_iter().partition(|address| {
                graph
                    .predecessors(address)
                    .expect("a planned task is in the graph")
                    .iter()
                    .all(|earlier| found.contains_key(earlier))
            });
        let keyed = future::join_all(ready.iter().map(|address| {
            let keying = Keying {
                graph,
                registry,
                toolbox: &toolboxes[&platforms[*address]],
            };
            let predecessor = |first: &TaskAddress| found[first].predecessor();
            survey::task(sys, keying, address, predecessor, lookup, &cache)
        }))
        .await;
        for (address, surveyed) in ready.into_iter().zip(keyed) {
            let surveyed = surveyed?;
            if let Surveyed::KeyUnknown { reason } = &surveyed {
                unlocked.add(address.clone(), reason);
            }
            found.insert(address.clone(), surveyed);
        }
        left = later;
    }
    unlocked.check()?;
    Ok(found)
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
        if let Reason::ToolNotLocked { tool, version } = reason {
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

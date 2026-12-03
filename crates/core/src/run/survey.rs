//! Read-only task graph survey: computes task keys and checks store records
//! without running anything. Dry runs, `urepo task why`, `urepo task list`, and
//! release check verification all inspect the store this way.

use std::collections::{BTreeMap, BTreeSet};
use std::future;
use std::task::Poll;

use urepo_sys::Sys;

use crate::error::Error;
use crate::key::Key;
use crate::model::{Hash, Task, TaskAddress};
use crate::run::commands::task_state::{Reason, TaskState};
use crate::run::keys::keying::{self, Keying, TaskDocument};
use crate::run::task_run_request::StoreUse;
use crate::store::{Record, Records, StoreError};
use crate::tool::Catalog;

/// What the walk knows of one task without running it.
#[derive(Clone, Debug)]
pub(crate) enum Surveyed {
    /// Its key has a record.
    Current {
        document: Box<TaskDocument>,
        record: Record,
    },
    /// Its key is known and would run: it has no record, or the store is
    /// ignored, or the task always runs.
    Stale {
        document: Box<TaskDocument>,
        reason: Reason,
    },
    /// Its key depends on outputs of these tasks, which would run first.
    Waiting { on: Vec<TaskAddress> },
    /// It cannot run on this platform.
    NotApplicable { reason: Reason },
    /// Its key cannot be computed: a tool its project needs is not locked.
    KeyUnknown { reason: Reason },
}

/// Whether a task's key is current: a record under it satisfies the task,
/// or the task would run, and why.
pub(crate) enum Freshness {
    /// A record under its key satisfies it.
    Current(Record),
    /// It would run.
    Stale(Reason),
}

/// Decides whether `task`, whose key is known, is current. A task with
/// `cache = false` always runs; so does one that arguments after `--` make
/// `partial`, and every task when the store is ignored. Any other task is
/// current when `lookup`, the lookup of its key in whichever store the
/// caller reads, finds a record and `missing` is `None`; `lookup` is awaited
/// only then.
///
/// # Errors
///
/// When the store cannot be read.
pub(crate) async fn freshness(
    task: &Task,
    partial: bool,
    store: StoreUse,
    missing: Option<&str>,
    lookup: impl Future<Output = Result<Option<Record>, StoreError>>,
) -> Result<Freshness, StoreError> {
    let reason = if !task.cache {
        Reason::Uncached
    } else if partial {
        Reason::Partial
    } else if store == StoreUse::Ignore {
        Reason::StoreIgnored
    } else if let Some(record) = lookup.await? {
        if let Some(path) = missing {
            Reason::Missing {
                path: path.to_owned(),
            }
        } else {
            return Ok(Freshness::Current(record));
        }
    } else {
        Reason::Unrecorded
    };
    Ok(Freshness::Stale(reason))
}

impl Surveyed {
    /// The key, when it is known.
    pub(crate) fn key(&self) -> Option<Key> {
        match self {
            Self::Current { document, .. } | Self::Stale { document, .. } => Some(document.key()),
            Self::Waiting { .. } | Self::NotApplicable { .. } | Self::KeyUnknown { .. } => None,
        }
    }

    /// The hash of the outputs, when a record holds it.
    fn outputs(&self) -> Option<Hash> {
        match self {
            Self::Current { record, .. } => Some(record.outputs),
            Self::Stale { .. }
            | Self::Waiting { .. }
            | Self::NotApplicable { .. }
            | Self::KeyUnknown { .. } => None,
        }
    }

    /// The task's reported state and reason without consulting local failures.
    pub(crate) fn into_state_and_reason(self) -> (TaskState, Reason) {
        match self {
            Self::Current { .. } => (TaskState::Current, Reason::Recorded),
            Self::Stale { reason, .. } => (TaskState::Stale, reason),
            Self::Waiting { on } => (TaskState::Waiting, Reason::Waiting { on }),
            Self::NotApplicable { reason } => (TaskState::NotApplicable, reason),
            Self::KeyUnknown { reason } => (TaskState::KeyUnknown, reason),
        }
    }
}

/// Surveys `plan`, which holds each task after the tasks it waits for, and
/// returns what is known of each, in the same order.
///
/// `partial` holds the tasks that arguments after `--` would make partial.
///
/// # Errors
///
/// When a key cannot be computed or the store cannot be read.
pub(crate) async fn survey(
    sys: &dyn Sys,
    keying: Keying<'_>,
    records: Records<'_>,
    plan: &[TaskAddress],
    store: StoreUse,
    partial: &BTreeSet<TaskAddress>,
) -> Result<Vec<Surveyed>, Error> {
    let catalog = Catalog::bundled();
    let workspace_root = &keying.graph.workspace().folder;
    let positions: BTreeMap<&TaskAddress, usize> = plan
        .iter()
        .enumerate()
        .map(|(index, address)| (address, index))
        .collect();
    let mut surveyed: Vec<Surveyed> = Vec::with_capacity(plan.len());
    let mut cache = keying::pass(keying.registry);
    for address in plan {
        give_way().await;
        let found = |earlier: &TaskAddress| -> &Surveyed { &surveyed[positions[earlier]] };
        let predecessors = keying
            .graph
            .predecessors(address)
            .expect("a planned task is in the graph");
        if let Some(from) = predecessors
            .iter()
            .find(|earlier| matches!(found(earlier), Surveyed::NotApplicable { .. }))
        {
            surveyed.push(Surveyed::NotApplicable {
                reason: Reason::Inherited { from: from.clone() },
            });
            continue;
        }
        if let Some(unsupported) = keying.unsupported(catalog, address) {
            surveyed.push(Surveyed::NotApplicable {
                reason: Reason::Unsupported(unsupported),
            });
            continue;
        }
        let (earlier, on) = keying.earlier(address, |first| {
            let state = found(first);
            (state.key(), state.outputs())
        });
        if !on.is_empty() {
            surveyed.push(Surveyed::Waiting { on });
            continue;
        }
        if let Some(reason) = keying.unlocked(address) {
            surveyed.push(Surveyed::KeyUnknown { reason });
            continue;
        }
        let document = Box::new(
            keying
                .document_cached(sys, address, earlier, &mut cache)
                .await?,
        );
        let (_, task) = keying.task(address);
        let key = document.key();
        let missing = document.missing_on_disk(sys, workspace_root);
        let lookup = records.lookup(&key);
        surveyed.push(
            match freshness(task, partial.contains(address), store, missing, lookup).await? {
                Freshness::Current(record) => Surveyed::Current { document, record },
                Freshness::Stale(reason) => Surveyed::Stale { document, reason },
            },
        );
    }
    Ok(surveyed)
}

/// Lets whatever is polled with the survey, such as the keys of the
/// full-screen view, go once before the next task.
async fn give_way() {
    let mut given = false;
    future::poll_fn(|context| {
        if given {
            Poll::Ready(())
        } else {
            given = true;
            context.waker().wake_by_ref();
            Poll::Pending
        }
    })
    .await;
}

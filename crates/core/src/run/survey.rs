//! Read-only task graph survey: computes task keys and checks store records
//! without running anything. Dry runs, `urepo task why`, `urepo task list`, and
//! release check verification all inspect the store this way.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Mutex;

use urepo_sys::Sys;

use crate::error::Error;
use crate::key::InputCache;
use crate::key::Key;
use crate::model::{Task, TaskAddress};
use crate::run::commands::task_state::{Reason, TaskState};
use crate::run::keys::keying::{Keyable, Keying, Predecessor, TaskDocument};
use crate::run::task_run_request::StoreUse;
use crate::store::{Record, Records, StoreError};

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

/// Where and how a survey looks a task's key up.
#[derive(Clone, Copy)]
pub(crate) struct Lookup<'call> {
    /// The records searched.
    pub(crate) records: Records<'call>,
    pub(crate) store: StoreUse,
    /// Whether arguments after `--` make the task partial.
    pub(crate) partial: bool,
    /// The folder under which the paths an extension requires must exist,
    /// or `None` when the task is keyed for another machine.
    pub(crate) workspace: Option<&'call Path>,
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

    /// What keying a task that waits for this one reads of it.
    pub(crate) fn predecessor(&self) -> Predecessor {
        Predecessor {
            not_applicable: matches!(self, Self::NotApplicable { .. }),
            key: self.key(),
            outputs: match self {
                Self::Current { record, .. } => Some(record.outputs),
                Self::Stale { .. }
                | Self::Waiting { .. }
                | Self::NotApplicable { .. }
                | Self::KeyUnknown { .. } => None,
            },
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
    cache: &Mutex<InputCache>,
) -> Result<Vec<Surveyed>, Error> {
    let positions: BTreeMap<&TaskAddress, usize> = plan
        .iter()
        .enumerate()
        .map(|(index, address)| (address, index))
        .collect();
    let mut surveyed: Vec<Surveyed> = Vec::with_capacity(plan.len());
    for address in plan {
        let lookup = Lookup {
            records,
            store,
            partial: partial.contains(address),
            workspace: Some(&keying.graph.workspace().folder),
        };
        let found = |first: &TaskAddress| surveyed[positions[first]].predecessor();
        let task = task(sys, keying, address, found, lookup, cache).await?;
        surveyed.push(task);
    }
    Ok(surveyed)
}

/// What is known of `address` without running it, given what `predecessor`
/// knows of each task it waits for.
///
/// # Errors
///
/// When a key cannot be computed or the store cannot be read.
pub(crate) async fn task(
    sys: &dyn Sys,
    keying: Keying<'_>,
    address: &TaskAddress,
    predecessor: impl Fn(&TaskAddress) -> Predecessor,
    lookup: Lookup<'_>,
    cache: &Mutex<InputCache>,
) -> Result<Surveyed, Error> {
    let earlier = match keying.keyable(address, predecessor) {
        Keyable::Ready(earlier) => earlier,
        Keyable::Waiting { on } => return Ok(Surveyed::Waiting { on }),
        Keyable::NotApplicable { reason } => return Ok(Surveyed::NotApplicable { reason }),
        Keyable::KeyUnknown { reason } => return Ok(Surveyed::KeyUnknown { reason }),
    };
    let document = Box::new(keying.document(sys, address, earlier, cache).await?);
    let (_, task) = keying.task(address);
    let key = document.key();
    let missing = lookup
        .workspace
        .and_then(|root| document.missing_on_disk(sys, root));
    let records = lookup.records.lookup(&key);
    Ok(
        match freshness(task, lookup.partial, lookup.store, missing, records).await? {
            Freshness::Current(record) => Surveyed::Current { document, record },
            Freshness::Stale(reason) => Surveyed::Stale { document, reason },
        },
    )
}

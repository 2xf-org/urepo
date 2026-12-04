//! The view of `urepo task why <project:task>`: why a task is stale or current.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;
use std::time::Duration;

use serde::{Serialize, Serializer};
use serde_json::{Map, Value};
use urepo_sys::{Sys, Timestamp};

use crate::error::{Error, Exits};
use crate::key::InputCache;
use crate::key::{InputFile, Key};
use crate::model::Hash;
use crate::model::{TaskAddress, Version};
use crate::run::commands::task_state::{Reason, TaskState};
use crate::run::keys::keying::{Earlier, TaskDocument};
use crate::run::keys::last_key::LastKey;
use crate::run::scheduler::Scheduler;
use crate::run::survey::{self, Surveyed};
use crate::run::task_run_request::StoreUse;
use crate::store::{Failure, Record};

/// Why one task is current or stale.
///
/// A current task names the record that satisfied it. A stale one lists
/// what changed since the key document this machine last saw for the task,
/// when it last ran or was current here: the fields of the key, and the
/// input files added, removed or changed. A waiting one lists the same for
/// every field but `after`, which the outputs of the tasks it waits for
/// decide.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TaskWhyView {
    /// The version of the view.
    pub v: u32,
    /// The task.
    pub task: TaskAddress,
    /// `current`, `stale`, `waiting` or `not_applicable`.
    pub state: TaskState,
    /// Why it is in that state.
    pub reason: Reason,
    /// Its key, when the tasks it waits for let it be known.
    pub key: Option<Key>,
    /// The record that satisfied it, with its duration in `milliseconds`
    /// as every view writes one.
    #[serde(serialize_with = "record_in_milliseconds")]
    pub record: Option<Record>,
    /// The last failure of its key on this machine, with its duration in
    /// `milliseconds`.
    #[serde(serialize_with = "failure_in_milliseconds")]
    pub failure: Option<Failure>,
    /// The key this machine last saw for the task, or `None` when it never
    /// ran or was current here.
    pub previous: Option<Key>,
    /// The fields of the key document that differ from that last key's.
    /// For a waiting task, only the fields known before the tasks it waits
    /// for run.
    pub changes: Vec<KeyChange>,
    /// The input files that differ from that last key's.
    pub files: Vec<InputChange>,
}

/// A store record formatted for command views, expressing duration in
/// `milliseconds` instead of `seconds`.
#[derive(Serialize)]
struct RecordShown<'record> {
    v: u32,
    key: &'record Key,
    task: &'record TaskAddress,
    outputs: &'record Hash,
    log: &'record Hash,
    milliseconds: u64,
    urepo: &'record Version,
    runner: &'record str,
    finished: &'record Timestamp,
}

/// A failure as a view shows it, with the duration in `milliseconds`.
#[derive(Serialize)]
struct FailureShown<'failure> {
    v: u32,
    key: &'failure Key,
    task: &'failure TaskAddress,
    status: Option<i32>,
    log: &'failure Hash,
    milliseconds: u64,
    urepo: &'failure Version,
    runner: &'failure str,
    finished: &'failure Timestamp,
}

/// Writes [`TaskWhyView::record`] as [`RecordShown`].
#[expect(
    clippy::ref_option,
    reason = "serde passes the field by reference to `serialize_with`"
)]
fn record_in_milliseconds<S: Serializer>(
    record: &Option<Record>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    record
        .as_ref()
        .map(|record| RecordShown {
            v: record.v,
            key: &record.key,
            task: &record.task,
            outputs: &record.outputs,
            log: &record.log,
            milliseconds: milliseconds(record.seconds),
            urepo: &record.urepo,
            runner: &record.runner,
            finished: &record.finished,
        })
        .serialize(serializer)
}

/// Writes [`TaskWhyView::failure`] as [`FailureShown`].
#[expect(
    clippy::ref_option,
    reason = "serde passes the field by reference to `serialize_with`"
)]
fn failure_in_milliseconds<S: Serializer>(
    failure: &Option<Failure>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    failure
        .as_ref()
        .map(|failure| FailureShown {
            v: failure.v,
            key: &failure.key,
            task: &failure.task,
            status: failure.status,
            log: &failure.log,
            milliseconds: milliseconds(failure.seconds),
            urepo: &failure.urepo,
            runner: &failure.runner,
            finished: &failure.finished,
        })
        .serialize(serializer)
}

/// A duration in whole milliseconds, as views write one.
fn milliseconds(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

/// One field of the key document that changed, such as `run`,
/// `env.HUB_ENVIRONMENT` or `after.core:pyext`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct KeyChange {
    /// The field, with the entry of a table after a dot.
    pub field: String,
    /// The value before, or `None` when the entry is new.
    pub before: Option<Value>,
    /// The value now, or `None` when the entry is gone.
    pub after: Option<Value>,
}

/// One input file that changed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct InputChange {
    /// The path relative to the workspace root.
    pub path: String,
    /// What happened to it.
    pub change: InputChangeKind,
}

/// What happened to an input file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InputChangeKind {
    /// It is an input now and was not.
    Added,
    /// It was an input and is not.
    Removed,
    /// Its contents or its executable bit changed.
    Modified,
}

/// The fields whose values are tables, which are compared entry by entry.
const TABLES: [&str; 4] = ["env", "pass", "tools", "after"];

/// The field the outputs of the tasks a task waits for decide.
const DECIDED_LATER: &str = "after";

impl Scheduler<'_> {
    /// `urepo task why <project:task>`: the task's state, the record that
    /// satisfies it, the last failure of its key here, and what changed
    /// since this machine last saw it. Nothing runs and nothing is written.
    ///
    /// # Errors
    ///
    /// When `address` names no task, a key cannot be computed for a reason
    /// other than a tool missing from the lock file, or the store cannot be
    /// read.
    ///
    /// # Panics
    ///
    /// Never: the plan holds the task itself.
    pub async fn task_why(&self, sys: &dyn Sys, address: &str) -> Result<TaskWhyView, Error> {
        let address = self.graph.task_address(address)?;
        let plan = self.graph.task_order([&address]);
        let keying = self.keying();
        let cache = Mutex::new(InputCache::load(sys, &self.graph.workspace().folder));
        let surveyed = survey::survey(
            sys,
            keying,
            self.store.local().records(),
            &plan,
            StoreUse::Use,
            &BTreeSet::new(),
            &cache,
        )
        .await?;
        cache
            .lock()
            .expect("input cache lock is only held for non-panicking map operations")
            .save(sys, &self.graph.workspace().folder);
        let target = surveyed
            .into_iter()
            .zip(&plan)
            .find_map(|(surveyed, planned)| (*planned == address).then_some(surveyed))
            .expect("a plan holds its own task");
        let key = target.key();
        let failure = match key {
            Some(key) => self.store.failure(&key).await?,
            None => None,
        };
        let last = LastKey::read(sys, &self.graph.workspace().folder, &address);
        let mut view = TaskWhyView {
            v: 1,
            task: address,
            state: TaskState::Waiting,
            reason: Reason::Unrecorded,
            key,
            record: None,
            failure,
            previous: last.as_ref().map(|last| last.key),
            changes: Vec::new(),
            files: Vec::new(),
        };
        let document = match target {
            Surveyed::Current { document, record } => {
                view.state = TaskState::Current;
                view.reason = Reason::Recorded;
                view.record = Some(record);
                Some(document)
            }
            Surveyed::Stale { document, reason } => {
                view.state = TaskState::Stale;
                view.reason = reason;
                Some(document)
            }
            Surveyed::Waiting { on } => {
                view.reason = Reason::Waiting { on };
                if last.is_some() && keying.unlocked(&view.task).is_none() {
                    let fresh = Mutex::default();
                    let known = keying
                        .document(sys, &view.task, Earlier::default(), &fresh)
                        .await?;
                    Some(Box::new(known))
                } else {
                    None
                }
            }
            Surveyed::NotApplicable { reason } => {
                view.state = TaskState::NotApplicable;
                view.reason = reason;
                None
            }
            Surveyed::KeyUnknown { reason } => {
                view.state = TaskState::KeyUnknown;
                view.reason = reason;
                None
            }
        };
        if let (Some(document), Some(last)) = (document, last) {
            view.changes = key_changes(&last, &document);
            if view.state == TaskState::Waiting {
                view.changes.retain(|change| {
                    let field = change.field.split('.').next().unwrap_or_default();
                    field != DECIDED_LATER
                });
            }
            view.files = file_changes(&last.files, &document);
        }
        Ok(view)
    }
}

/// The fields of `document` that differ from `last`'s.
///
/// # Panics
///
/// Never: a key document is JSON.
fn key_changes(last: &LastKey, document: &TaskDocument) -> Vec<KeyChange> {
    let now = serde_json::to_value(&document.document).expect("a key document is JSON");
    let empty = Map::new();
    let before = last.document.as_object().unwrap_or(&empty);
    let after = now.as_object().unwrap_or(&empty);
    let mut changes = Vec::new();
    let fields: BTreeSet<&String> = before.keys().chain(after.keys()).collect();
    for field in fields {
        let (old, new) = (before.get(field), after.get(field));
        if TABLES.contains(&field.as_str()) {
            let old = old.and_then(Value::as_object).unwrap_or(&empty);
            let new = new.and_then(Value::as_object).unwrap_or(&empty);
            let entries: BTreeSet<&String> = old.keys().chain(new.keys()).collect();
            for entry in entries {
                push_change(
                    &mut changes,
                    format!("{field}.{entry}"),
                    old.get(entry),
                    new.get(entry),
                );
            }
        } else {
            push_change(&mut changes, field.clone(), old, new);
        }
    }
    changes
}

fn push_change(
    changes: &mut Vec<KeyChange>,
    field: String,
    before: Option<&Value>,
    after: Option<&Value>,
) {
    if before != after {
        changes.push(KeyChange {
            field,
            before: before.cloned(),
            after: after.cloned(),
        });
    }
}

/// The input files of `document` that differ from `last`.
fn file_changes(last: &[InputFile], document: &TaskDocument) -> Vec<InputChange> {
    let before: BTreeMap<&str, (bool, Hash)> = last
        .iter()
        .map(|file| (file.path.as_str(), (file.executable, file.hash)))
        .collect();
    let after: BTreeMap<&str, (bool, Hash)> = document
        .files
        .iter()
        .map(|file| (file.path.as_str(), (file.executable, file.hash)))
        .collect();
    let paths: BTreeSet<&str> = before.keys().chain(after.keys()).copied().collect();
    paths
        .into_iter()
        .filter_map(|path| {
            let change = match (before.get(path), after.get(path)) {
                (None, Some(_)) => InputChangeKind::Added,
                (Some(_), None) => InputChangeKind::Removed,
                (Some(old), Some(new)) if old != new => InputChangeKind::Modified,
                _ => return None,
            };
            Some(InputChange {
                path: path.to_owned(),
                change,
            })
        })
        .collect()
}

impl Exits for TaskWhyView {}

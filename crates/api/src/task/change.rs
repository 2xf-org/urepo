//! The seam between `task/change/` and `task/run/`: what a task reads, its
//! key, and why it runs again.

use std::collections::BTreeMap;
use std::fmt::{self, Display};

use serde::{Deserialize, Serialize, Serializer};
use serde_json::Value;
use urepo_sys::BoxFuture;

use crate::{ExtensionError, TaskName};

/// One task of a run, with the tasks that it waits for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Waits {
    /// The task.
    pub task: TaskName,
    /// The tasks that it waits for, which come before it in the run.
    pub waits: Vec<TaskName>,
}

/// What a task reads, and the key that stands for it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Key {
    /// The key of the result of the task: two runs with one key give one
    /// result.
    pub key: String,
    /// What the task reads, as [`Keys`] writes it. The cache keeps it, so a
    /// later run can say why it runs.
    pub inputs: Value,
}

/// What a task reads, its key, and why it runs again.
pub trait Keys: Send + Sync {
    /// The key of each task of `order`, which lists each task after the
    /// tasks that it waits for.
    fn keys<'a>(
        &'a self,
        order: &'a [Waits],
    ) -> BoxFuture<'a, Result<BTreeMap<TaskName, Key>, ExtensionError>>;

    /// Why `task` with the key `now` runs, when its last run that passed
    /// read `last`, or `None` when it never passed.
    fn reason(&self, task: &TaskName, now: &Key, last: Option<&Value>) -> Reason;
}

/// Why a task must run, as `urepo run` shows it beside the task.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reason {
    /// A file that the task reads changed: `prices.py changed`. A file of
    /// the project is shown from its folder, a root file of its workspace
    /// from the root of the repository.
    File(String),
    /// The command changed.
    Command,
    /// Another key of the task in the file changed, such as `outputs`:
    /// `outputs changed`. A pin that the task no longer reads is `tools
    /// changed`.
    Key(String),
    /// The version of a pinned tool that the task reads changed, or the
    /// program that it runs: `node 24.18.0 is new`.
    Tool {
        /// The name of the tool.
        name: String,
        /// The version that the file pins now.
        version: String,
    },
    /// A variable that the task reads changed: `CI changed`.
    Variable(String),
    /// The files, or the result of a task, of a project that it needs
    /// changed: `needs d`.
    Needs(String),
    /// The result of a task that it waits for, in its own project or in a
    /// project that it does not need, changed: `needs c:build`.
    Waits(String),
    /// An output holds a file that urepo did not put there for the task,
    /// so its result is not put back: `dist/notes.txt is not from this
    /// task`.
    Foreign(String),
    /// It never ran on this machine.
    FirstRun,
    /// It ran with these inputs, and its result is no longer in the cache.
    Lost,
    /// It is not cached, so it runs each time.
    Always,
}

impl Display for Reason {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File(path) => write!(formatter, "{path} changed"),
            Self::Command => formatter.write_str("command changed"),
            Self::Key(key) => write!(formatter, "{key} changed"),
            Self::Tool { name, version } => write!(formatter, "{name} {version} is new"),
            Self::Variable(name) => write!(formatter, "{name} changed"),
            Self::Needs(name) | Self::Waits(name) => write!(formatter, "needs {name}"),
            Self::Foreign(path) => write!(formatter, "{path} is not from this task"),
            Self::FirstRun => formatter.write_str("first run"),
            Self::Lost => formatter.write_str("no cached result"),
            Self::Always => formatter.write_str("runs each time"),
        }
    }
}

impl Serialize for Reason {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

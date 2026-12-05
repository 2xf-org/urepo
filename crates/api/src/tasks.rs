//! The seams of `task/`: between `task/` and the folders that run a task of
//! a project, such as `deploy/`, and between the three parts of `task/`.
//!
//! - `task/run/` orders and runs tasks, as [`Tasks`].
//! - `task/change/` knows what a task reads, its key, and why it runs again,
//!   as [`Keys`].
//! - `task/cache/` keeps the results of tasks, as [`Results`].

use std::collections::BTreeMap;
use std::fmt::{self, Display};
use std::path::Path;

use serde::{Deserialize, Serialize, Serializer};
use serde_json::Value;
use thiserror::Error;
use urepo_sys::BoxFuture;

use crate::error::ExtensionError;
use crate::task::TaskName;

/// Runs one task, with the tasks that it waits for, and skips what is
/// cached.
pub trait Tasks: Send + Sync {
    /// Runs `task`, or puts back its result and its outputs from the cache.
    fn run<'a>(&'a self, task: &'a TaskName) -> BoxFuture<'a, Result<TaskOutcome, TasksError>>;

    /// Installs the dependencies of the workspace of `project`, as before
    /// its first task, when what they come from changed.
    fn install<'a>(&'a self, project: &'a str) -> BoxFuture<'a, Result<(), TasksError>>;
}

/// How a task ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum TaskOutcome {
    /// It ran and passed.
    Ran,
    /// Its result came from the cache, with its outputs put back.
    Cached,
    /// It ran and failed.
    Failed {
        /// The end of what it printed.
        output: String,
    },
    /// It did not run, because a task that it waits for failed.
    Skipped {
        /// The task that failed.
        failed: TaskName,
    },
}

/// Why a task cannot be run at all, such as a task that does not exist. A
/// task that runs and fails is a [`TaskOutcome::Failed`].
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("{message}")]
pub struct TasksError {
    /// What is wrong, and what corrects it.
    pub message: String,
}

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

/// The results of tasks that passed, on this machine and where it shares
/// them.
pub trait Results: Send + Sync {
    /// Whether a result with `key` is kept. With `machine`, it is the result
    /// of a task that stays on this machine.
    fn has<'a>(&'a self, key: &'a str, machine: bool) -> BoxFuture<'a, bool>;

    /// Puts back the outputs of the result with `key` in `folder`, the
    /// folder of the project. Each of `outputs` becomes exactly what the
    /// result holds. It answers `false` when no result is kept, or when it
    /// cannot be put back.
    fn restore<'a>(
        &'a self,
        key: &'a str,
        machine: bool,
        folder: &'a Path,
        outputs: &'a [String],
    ) -> BoxFuture<'a, bool>;

    /// Keeps that the task with `key` passed, with `outputs` from `folder`.
    /// A result that cannot be kept never fails a run.
    fn save<'a>(
        &'a self,
        key: &'a str,
        machine: bool,
        folder: &'a Path,
        outputs: &'a [String],
    ) -> BoxFuture<'a, ()>;

    /// What the last run of `task` that passed read.
    fn last<'a>(&'a self, task: &'a TaskName) -> BoxFuture<'a, Option<Value>>;

    /// Keeps `inputs` as what the last run of `task` that passed read.
    fn set_last<'a>(&'a self, task: &'a TaskName, inputs: &'a Value) -> BoxFuture<'a, ()>;

    /// What the dependencies of `workspace` were last installed from on this
    /// machine.
    fn installed<'a>(&'a self, workspace: &'a str) -> BoxFuture<'a, Option<String>>;

    /// Keeps that the dependencies of `workspace` were installed from `key`.
    fn set_installed<'a>(&'a self, workspace: &'a str, key: &'a str) -> BoxFuture<'a, ()>;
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

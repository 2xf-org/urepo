//! The seam between `task/change/` and `task/run/`: what a task reads, its
//! key, and why it runs again.

use std::collections::BTreeMap;
use std::fmt::{self, Display};

use serde::{Deserialize, Serialize, Serializer};
use serde_json::Value;
use urepo_sys::BoxFuture;

use crate::{ExtensionError, Shard, TaskName};

/// One task as it is about to start, after each task that it waits for
/// ended: what its key is computed from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TaskNow<'now> {
    /// The task.
    pub task: &'now TaskName,
    /// The shard of the task that runs, or `None` for the whole task.
    pub shard: Option<Shard>,
    /// The words after `--` that its command gets.
    pub passed: &'now [String],
    /// The key of each task that it waits for, by name. For a task with
    /// shards, it stands for the keys of all of its shards.
    pub waits: &'now BTreeMap<TaskName, String>,
    /// The files of the repository at this moment, from the root, as
    /// [`History::files`](crate::History::files) lists them.
    pub files: &'now [String],
    /// Whether the key is for a plan, which installs no tool and writes no
    /// file.
    pub planned: bool,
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
    /// The key of `now`, from what it reads at this moment.
    fn key<'a>(&'a self, now: TaskNow<'a>) -> BoxFuture<'a, Result<Key, ExtensionError>>;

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
    /// The version of a pinned tool that the task reads changed: `node
    /// 24.18.0 is new`.
    Tool {
        /// The name of the tool.
        name: String,
        /// The version that the file pins now.
        version: String,
    },
    /// The program of a pinned tool changed, at the same version: `node
    /// changed`.
    Program(String),
    /// The operating system or the processor changed: `linux-x86_64 is
    /// new`.
    Platform(String),
    /// A variable that the task reads changed: `DATABASE_URL changed`.
    Variable(String),
    /// The files, or the result of a task, of a project that it needs
    /// changed: `needs d`.
    Needs(String),
    /// The result of a task that it waits for, in its own project or in a
    /// project that it does not need, changed: `after c:build`.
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
    /// It is cached, and `--all` asked to run it.
    All,
    /// Nothing that it reads changed, but its last run was of another
    /// version of urepo, which reads tasks in another way: `urepo is new`.
    Urepo,
}

impl Display for Reason {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File(path) => write!(formatter, "{path} changed"),
            Self::Command => formatter.write_str("command changed"),
            Self::Key(key) => write!(formatter, "{key} changed"),
            Self::Tool { name, version } => write!(formatter, "{name} {version} is new"),
            Self::Program(name) | Self::Variable(name) => write!(formatter, "{name} changed"),
            Self::Platform(platform) => write!(formatter, "{platform} is new"),
            Self::Needs(name) => write!(formatter, "needs {name}"),
            Self::Waits(name) => write!(formatter, "after {name}"),
            Self::Foreign(path) => write!(formatter, "{path} is not from this task"),
            Self::FirstRun => formatter.write_str("first run"),
            Self::Lost => formatter.write_str("no cached result"),
            Self::Always => formatter.write_str("runs each time"),
            Self::Urepo => formatter.write_str("urepo is new"),
            Self::All => formatter.write_str("--all"),
        }
    }
}

impl Serialize for Reason {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

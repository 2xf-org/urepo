//! Why a task runs again.

use std::fmt::{self, Display};

use serde::{Serialize, Serializer};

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
    /// `outputs changed`.
    Key(String),
    /// The program of a pinned tool that the task finds changed: `node
    /// changed`.
    Tool(String),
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
            Self::Tool(name) | Self::Variable(name) => write!(formatter, "{name} changed"),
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

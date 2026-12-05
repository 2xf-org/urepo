//! Why a task runs again.

use std::fmt::{self, Display};

use serde::{Serialize, Serializer};

/// Why a task must run, as `urepo run` shows it beside the task.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reason {
    /// A file that the task reads changed: `prices.py changed`. The path is
    /// from the folder of the project.
    File(String),
    /// The files or a task result of a project that it needs changed:
    /// `needs d`.
    Needs(String),
    /// The command changed.
    Command,
    /// A pinned tool has a new version: `node 24.18.0 is new`.
    Tool {
        /// The tool.
        name: String,
        /// Its version now.
        version: String,
    },
    /// A variable in `env` changed: `CI changed`.
    Variable(String),
    /// Nothing changed, but it never ran.
    FirstRun,
}

impl Display for Reason {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File(path) => write!(formatter, "{path} changed"),
            Self::Needs(project) => write!(formatter, "needs {project}"),
            Self::Command => formatter.write_str("command changed"),
            Self::Tool { name, version } => write!(formatter, "{name} {version} is new"),
            Self::Variable(name) => write!(formatter, "{name} changed"),
            Self::FirstRun => formatter.write_str("first run"),
        }
    }
}

impl Serialize for Reason {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

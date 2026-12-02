//! A project with its tasks, images, stack and release tables resolved.

use std::collections::BTreeMap;
use std::fmt::{self, Display};
use std::path::PathBuf;

use serde::{Serialize, Serializer};

use crate::model::names::name::{
    EnvironmentName, ExtensionName, ImageName, ProjectName, TaskName, ToolName, VariableName,
};
use crate::model::relative_path;
use crate::model::values::version::Version;
use crate::model::workspace::image::Image;
use crate::model::workspace::release_table::ReleaseTable;
use crate::model::workspace::stack::Stack;
use crate::model::workspace::task::Task;

/// A folder that owns files, as the graph resolved it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Project {
    /// The project's name.
    pub name: ProjectName,
    /// Its folder, relative to the workspace root.
    #[serde(serialize_with = "relative_path::serialize")]
    pub folder: PathBuf,
    /// Whether a project file or an extension made it a project.
    pub origin: Origin,
    /// The projects it depends on, from manifests and from `depends`.
    pub depends: Vec<ProjectName>,
    /// The projects whose stacks must run with its own.
    pub requires: Vec<ProjectName>,
    /// The tool versions its file states in place of the root's.
    pub tools: BTreeMap<ToolName, Version>,
    /// The variables of its `[env]` table, given to its tasks.
    pub variables: BTreeMap<VariableName, String>,
    /// Its tasks, inferred and explicit.
    pub tasks: BTreeMap<TaskName, Task>,
    /// Its images.
    pub images: BTreeMap<ImageName, Image>,
    /// Its stack, when it has one.
    pub stack: Option<Stack>,
    /// Its release tables, by environment.
    pub releases: BTreeMap<EnvironmentName, ReleaseTable>,
}

/// What made a folder a project.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Origin {
    /// A project file with a `[project]` table.
    Explicit,
    /// An extension that detected it.
    Extension(ExtensionName),
}

/// Writes `explicit` or the extension's name.
impl Display for Origin {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Explicit => formatter.write_str("explicit"),
            Self::Extension(name) => write!(formatter, "{name}"),
        }
    }
}

impl Serialize for Origin {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

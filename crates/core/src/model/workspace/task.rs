//! A task with every key of `[task.N]` resolved.

use std::fmt::{self, Display};
use std::str::FromStr;

use serde::ser::SerializeStruct;
use serde::{Serialize, Serializer};

use crate::model::names::address::TaskReference;
use crate::model::names::name::{ExtensionName, ImageName, NameError, TaskName, VariableName};
use crate::model::text::text_serde;
use crate::model::workspace::pattern::Pattern;

/// A command a project can run, with its declared inputs and outputs, and
/// with every default applied.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Task {
    /// The name of the task in its project.
    pub name: TaskName,
    /// The commands, run in order by `sh -c` in the project folder.
    pub run: Vec<String>,
    /// One line for `urepo task list`.
    pub description: Option<String>,
    /// The tasks that finish first.
    pub after: Vec<TaskReference>,
    /// The input patterns, relative to the project folder.
    pub inputs: Vec<Pattern>,
    /// The globs of files to store and restore, relative to the project folder.
    pub outputs: Vec<String>,
    /// Variables copied from the caller and hashed by value.
    pub pass: Vec<VariableName>,
    /// Variables copied from the caller, hashed by name, never printed; they
    /// keep the result off the shared store.
    pub secrets: Vec<VariableName>,
    /// Variables copied from the caller and kept out of the key: the task's
    /// own `ambient`, its project file's and the root file's.
    pub ambient: Vec<VariableName>,
    /// The images whose keys join this task's key.
    pub images: Vec<ImageName>,
    /// When false, the task always runs and is never recorded.
    pub cache: bool,
    /// When true, the result is never written to the shared store.
    pub local: bool,
    /// Text a person confirms before the task runs.
    pub confirm: Option<String>,
    /// Which platforms share one key.
    pub platform: PlatformScope,
    /// The runner label for continuous integration.
    pub runner: Option<String>,
    /// How many processors the task uses.
    pub cpus: u32,
    /// When true, the task runs with nothing else.
    pub exclusive: bool,
    /// Who supplied the task, which the key records.
    pub supplier: Supplier,
}

/// Which platforms share one result of a task.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PlatformScope {
    /// `"host"`: each operating system and processor has its own key.
    #[default]
    Host,
    /// `"any"`: one key serves every platform.
    Any,
}

impl PlatformScope {
    /// The scope as `platform` writes it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Host => "host",
            Self::Any => "any",
        }
    }
}

impl FromStr for PlatformScope {
    type Err = NameError;

    fn from_str(text: &str) -> Result<Self, NameError> {
        match text {
            "host" => Ok(Self::Host),
            "any" => Ok(Self::Any),
            _ => Err(NameError::new(
                text,
                "platform",
                "it is \"host\" or \"any\"",
            )),
        }
    }
}

impl Display for PlatformScope {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

text_serde!(PlatformScope);

/// What supplied a task: a project file, or an extension at a key schema.
/// The key document writes it as `{"id": .., "schema": ..}`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Supplier {
    /// A `[task.N]` table of a project file, with id `explicit`.
    Explicit,
    /// An extension, with the key schema number from its file or its code.
    Extension {
        /// The extension's name, which is its id.
        name: ExtensionName,
        /// Its key schema version.
        schema: u32,
    },
}

impl Supplier {
    /// The id the key document records.
    pub const EXPLICIT_ID: &'static str = "explicit";

    /// The key schema of explicit tasks.
    pub const EXPLICIT_SCHEMA: u32 = 1;

    /// The id: `explicit`, or the extension's name.
    #[must_use]
    pub fn id(&self) -> &str {
        match self {
            Self::Explicit => Self::EXPLICIT_ID,
            Self::Extension { name, .. } => name.as_str(),
        }
    }

    /// The key schema version.
    #[must_use]
    pub const fn schema(&self) -> u32 {
        match self {
            Self::Explicit => Self::EXPLICIT_SCHEMA,
            Self::Extension { schema, .. } => *schema,
        }
    }
}

impl Serialize for Supplier {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut fields = serializer.serialize_struct("Supplier", 2)?;
        fields.serialize_field("id", self.id())?;
        fields.serialize_field("schema", &self.schema())?;
        fields.end()
    }
}

//! A task with every key of `[task.N]` resolved.

use std::fmt::{self, Display};
use std::str::FromStr;

use serde::ser::SerializeStruct;
use serde::{Serialize, Serializer};
use urepo_sys::Platform;

use crate::model::names::address::TaskReference;
use crate::model::names::name::{ExtensionName, NameError, TaskName, VariableName};
use crate::model::runner_label;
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
    /// own `ambient` and the root file's.
    pub ambient: Vec<VariableName>,
    /// When false, the task always runs and is never recorded.
    pub cache: bool,
    /// When true, the result is never written to the shared store.
    pub local: bool,
    /// Text a person confirms before the task runs.
    pub confirm: Option<String>,
    /// Which platforms share one key, or the platform of a `runner` GitHub
    /// does not host.
    pub platform: PlatformScope,
    /// The runner label for continuous integration.
    pub runner: Option<String>,
    /// The name of a CI job of its own, which puts the task in the group
    /// `<project group>/<job>`.
    pub job: Option<String>,
    /// How many processors the task uses.
    pub cpus: u32,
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
    /// A platform such as `"linux-aarch64"`: each platform has its own key,
    /// as with `"host"`, and the task's `runner` is this platform.
    Runner(Platform),
}

impl Task {
    /// Whether continuous integration runs the task for itself: every task
    /// but one with `confirm`, which needs a person, and a local task
    /// without outputs, such as a dependency install, which runs only
    /// before a task that waits for it. `urepo ci jobs` plans these tasks,
    /// and `urepo task list` shows the same answer.
    #[must_use]
    pub const fn in_ci(&self) -> bool {
        self.confirm.is_none() && !(self.local && self.outputs.is_empty())
    }

    /// The platform the task runs on in continuous integration: the one
    /// `platform` names, or the one its runner label names. A label of a
    /// runner GitHub hosts names one: `ubuntu-*` is Linux, `macos-*` macOS
    /// and `windows-*` Windows; a label ending in `-arm` is ARM, as is every
    /// macOS label but one ending in `-intel`, and any other is x86-64. A
    /// task with `platform = "any"` on a label that names none is keyed as
    /// on the default runner, since its key is the same everywhere. `None`
    /// when neither names one.
    #[must_use]
    pub fn ci_platform(&self) -> Option<Platform> {
        let label = self.runner.as_deref().unwrap_or(runner_label::DEFAULT);
        match self.platform {
            PlatformScope::Runner(platform) => Some(platform),
            PlatformScope::Host => runner_label::platform(label),
            PlatformScope::Any => runner_label::platform(label)
                .or_else(|| runner_label::platform(runner_label::DEFAULT)),
        }
    }
}

impl FromStr for PlatformScope {
    type Err = NameError;

    fn from_str(text: &str) -> Result<Self, NameError> {
        match text {
            "host" => Ok(Self::Host),
            "any" => Ok(Self::Any),
            _ => text.parse().map(Self::Runner).map_err(|_| {
                NameError::new(
                    text,
                    "platform",
                    "it is \"host\", \"any\", or a platform such as \"linux-aarch64\"",
                )
            }),
        }
    }
}

impl Display for PlatformScope {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Host => formatter.write_str("host"),
            Self::Any => formatter.write_str("any"),
            Self::Runner(platform) => Display::fmt(platform, formatter),
        }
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

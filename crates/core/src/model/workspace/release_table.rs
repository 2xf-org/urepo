//! How a project is released to one environment.

use std::fmt::{self, Display};
use std::path::PathBuf;
use std::str::FromStr;

use serde::Serialize;

use crate::model::names::address::TaskReference;
use crate::model::names::name::{EnvironmentName, ExtensionName, InstanceName, NameError};
use crate::model::relative_path;
use crate::model::text::text_serde;
use crate::model::workspace::environment::Gates;

/// The `[release.N]` table of a project, with every default applied and the
/// environment's gate settings replaced where the table states its own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReleaseTable {
    /// The environment the table releases to.
    pub environment: EnvironmentName,
    /// The extension named by `use`, whose `current`, `plan` and `apply`
    /// commands replace the inline ones.
    pub extension: Option<ExtensionName>,
    /// The command that releases one instance, run in the workspace root
    /// after its placeholders are replaced; `None` only when `extension` is
    /// set.
    pub apply: Option<String>,
    /// The command that prints the live commit of one instance.
    pub current: Option<String>,
    /// The command that prints the steps a release would take.
    pub plan: Option<String>,
    /// The tasks run in the checkout of the commit a release deploys, before
    /// its `plan` and `apply` commands, so that they find what the tasks make.
    pub prepare: Vec<TaskReference>,
    /// The tasks run before the first wave.
    pub before: Vec<TaskReference>,
    /// The tasks run after the release, whether it succeeded or failed.
    pub finally: Vec<TaskReference>,
    /// The instances of the project in the environment.
    pub instances: Instances,
    /// The waves the instances are applied in, in order.
    pub rollout: Vec<Wave>,
    /// The runner label of the job that applies the release.
    pub runner: String,
    /// The gate settings that apply to this project in this environment.
    pub gates: Gates,
}

/// The instances of a project in an environment.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Instances {
    /// One unnamed instance, which messages write as `""`.
    #[default]
    Unnamed,
    /// The instances named in the table.
    Names(Vec<InstanceName>),
    /// A JSON file that holds a list of names, relative to the project folder.
    File(#[serde(serialize_with = "relative_path::serialize")] PathBuf),
}

/// One wave of a rollout: instances applied together, after the previous
/// wave succeeded.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Wave {
    /// The instances of the wave.
    pub instances: Vec<RolloutEntry>,
}

impl Wave {
    /// The rollout when a table sets none: one wave of every instance.
    #[must_use]
    pub fn single() -> Vec<Self> {
        vec![Self {
            instances: vec![RolloutEntry::Rest],
        }]
    }
}

/// An entry of a wave.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RolloutEntry {
    /// One named instance.
    Instance(InstanceName),
    /// `*`: every instance not named in any wave.
    Rest,
}

impl FromStr for RolloutEntry {
    type Err = NameError;

    fn from_str(text: &str) -> Result<Self, NameError> {
        if text == "*" {
            Ok(Self::Rest)
        } else {
            Ok(Self::Instance(text.parse()?))
        }
    }
}

impl Display for RolloutEntry {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Instance(name) => write!(formatter, "{name}"),
            Self::Rest => formatter.write_str("*"),
        }
    }
}

text_serde!(RolloutEntry);

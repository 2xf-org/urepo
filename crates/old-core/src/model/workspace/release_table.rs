//! How a project is released to one environment.

use serde::Serialize;

use crate::model::names::address::TaskReference;
use crate::model::names::name::{EnvironmentName, ExtensionName};

/// The `[release.N]` table of a project, with every default applied and the
/// environment's `after` replaced when the table states its own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReleaseTable {
    /// The environment the table releases to.
    pub environment: EnvironmentName,
    /// The extension named by `use`, whose `plan` and `apply` replace the
    /// inline commands.
    pub extension: Option<ExtensionName>,
    /// The command that releases the project, run in the workspace root
    /// after its placeholders are replaced; `None` only when `extension` is
    /// set.
    pub apply: Option<String>,
    /// The command that prints the steps a release would take.
    pub plan: Option<String>,
    /// The tasks run in the checkout of the commit a release deploys, before
    /// its `plan` and `apply` commands, so that they find what the tasks make.
    pub prepare: Vec<TaskReference>,
    /// The runner label of the job that applies the release.
    pub runner: String,
    /// The environment whose live commit the gate *after* compares with, or
    /// `None` when the release follows no environment.
    pub after: Option<EnvironmentName>,
}

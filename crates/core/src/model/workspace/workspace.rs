//! The workspace as urepo resolved it from its root file.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::Serialize;
use urepo_sys::Platform;

use crate::model::names::name::{
    EnvironmentName, ExtensionName, ToolName, VariableName, WorkspaceName,
};
use crate::model::values::size::Size;
use crate::model::values::version::Version;
use crate::model::workspace::environment::Environment;
use crate::model::workspace::project::Project;

/// The repository, with every default of its root file applied.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Workspace {
    /// The workspace's name.
    pub name: WorkspaceName,
    /// The absolute folder that holds the root file.
    pub folder: PathBuf,
    /// The exact version of `urepo` the workspace pins.
    pub urepo: Version,
    /// The extensions `[workspace] skip` names, which look for no projects.
    pub skip: Vec<ExtensionName>,
    /// The path prefixes removed from project names, without a trailing `/`.
    pub roots: Vec<String>,
    /// The CI runner label of every task that names none, when the root file
    /// sets one; otherwise such a task runs on `ubuntu-latest`.
    pub runner: Option<String>,
    /// The platform of each runner label GitHub does not host, from the
    /// root file's `[runner.<label>]` tables.
    pub runners: BTreeMap<String, Platform>,
    /// The tool versions every project uses unless its file replaces one.
    pub tools: BTreeMap<ToolName, Version>,
    /// The variables of the root `[env]` table, given to every task.
    pub variables: BTreeMap<VariableName, String>,
    /// Where results live.
    pub store: StoreSettings,
    /// The environments in chain order, from the one with `source`.
    pub environments: Vec<Environment>,
}

impl Workspace {
    /// The branch the first environment takes commits from, `main` when the
    /// workspace has no environment.
    #[must_use]
    pub fn main_branch(&self) -> &str {
        self.environments
            .first()
            .and_then(|environment| environment.source.as_deref())
            .unwrap_or("main")
    }

    /// The environment named `name`.
    #[must_use]
    pub fn environment(&self, name: &EnvironmentName) -> Option<&Environment> {
        self.environments
            .iter()
            .find(|environment| environment.name == *name)
    }

    /// The `[env]` values of `project`'s tasks: the workspace's table,
    /// with each entry the project's own file replaces, and any it adds.
    #[must_use]
    pub fn variables_of(&self, project: &Project) -> BTreeMap<VariableName, String> {
        let mut variables = self.variables.clone();
        variables.extend(
            project
                .variables
                .iter()
                .map(|(name, value)| (name.clone(), value.clone())),
        );
        variables
    }

    /// The version of each tool `project` uses: the root's `[tools]`
    /// table, with each entry the project's own file replaces, and any tool
    /// the project's file adds.
    #[must_use]
    pub fn tools_of(&self, project: &Project) -> BTreeMap<ToolName, Version> {
        let mut tools = self.tools.clone();
        tools.extend(
            project
                .tools
                .iter()
                .map(|(tool, version)| (tool.clone(), version.clone())),
        );
        tools
    }
}

/// The `[store]` table with its defaults applied.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StoreSettings {
    /// The address of the bucket, such as `s3://acme-urepo`.
    pub remote: Option<String>,
    /// The size limit of the local store.
    pub keep: Size,
}

impl StoreSettings {
    /// The size limit when `keep` is not set: 20 GB.
    pub const DEFAULT_KEEP: Size = Size::from_bytes(20_000_000_000);
}

impl Default for StoreSettings {
    fn default() -> Self {
        Self {
            remote: None,
            keep: Self::DEFAULT_KEEP,
        }
    }
}

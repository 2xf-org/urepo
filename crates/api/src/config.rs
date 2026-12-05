//! What `urepo.toml` decides: the seam between `config/` and the rest of
//! the core.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::environment::Environment;
use crate::tool::Tool;

/// The name of the file that holds what a repository decides. Only the one
/// at the root of the repository is read.
pub const FILE: &str = "urepo.toml";

/// The root `urepo.toml` of a repository, read.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    /// The name of the repository.
    pub name: String,
    /// The exact version of urepo that the repository uses.
    pub urepo: String,
    /// Where projects are deployed, in order.
    pub environments: Vec<Environment>,
    /// The tools that `[tools]` pins, by name.
    pub tools: Vec<Tool>,
    /// The tasks that a pull request must pass, from `[check]`.
    pub check: Vec<String>,
    /// The CI runner of every job, from `runner` in `[check]`, or `None`
    /// for the default runner of the forge.
    pub runner: Option<String>,
    /// Folders where urepo does not look for projects.
    pub ignore: Vec<String>,
    /// The variables that every task gets, from `[env]`.
    pub env: BTreeMap<String, String>,
    /// The variables of the shell that every task gets, and whose values are
    /// not part of what it reads.
    pub passthrough: Vec<String>,
    /// What the file decides for each language, by name, from `[lang.<name>]`.
    pub languages: BTreeMap<String, LanguageConfig>,
    /// What the file decides for each project, by name, from
    /// `[project.<name>]`.
    pub projects: BTreeMap<String, ProjectConfig>,
    /// The keys that the file sets and that this urepo cannot run, such as
    /// `cache`.
    pub unsupported: Vec<String>,
}

impl Config {
    /// The environment named `name`, with its place in the order.
    #[must_use]
    pub fn environment(&self, name: &str) -> Option<(usize, &Environment)> {
        self.environments
            .iter()
            .enumerate()
            .find(|(_, environment)| environment.name == name)
    }
}

/// What the file decides for one language, from `[lang.<name>]`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LanguageConfig {
    /// Tasks that every project of the language gets, or that replace its
    /// own, by name.
    pub tasks: BTreeMap<String, TaskConfig>,
    /// The keys that the file sets and that this urepo cannot run, such as
    /// `lang.go.detect`.
    pub unsupported: Vec<String>,
}

/// What the file decides for one project, from `[project.<name>]`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectConfig {
    /// The deploy extension, from `deploy` or from `use` in
    /// `[project.<name>.deploy]`.
    pub deploy: Option<String>,
    /// Links that no manifest states.
    pub needs: Vec<String>,
    /// Links that urepo found and that the file does not want.
    pub without: Vec<String>,
    /// The language, when urepo cannot tell, or when two fit.
    pub lang: Option<String>,
    /// Tasks that only this project has, or that replace its own, by name.
    pub tasks: BTreeMap<String, TaskConfig>,
    /// The keys that the file sets and that this urepo cannot run, such as
    /// `project.a.services`.
    pub unsupported: Vec<String>,
}

/// A task as the file writes it. A key that the file leaves out is `None`,
/// so a task of the file can change one key of a task that a language
/// gives.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskConfig {
    /// The commands.
    pub run: Option<Vec<String>>,
    /// The tasks that finish first.
    pub after: Option<Vec<String>>,
    /// The files that the task writes, from the folder of the project.
    pub outputs: Option<Vec<String>>,
    /// The variables of the shell whose values the task reads.
    pub env: Option<Vec<String>>,
    /// The variables of the shell that the task gets, hidden in the output.
    pub secrets: Option<Vec<String>>,
    /// The keys that the file sets and that this urepo cannot run, such as
    /// `project.a.task.test.shards`.
    pub unsupported: Vec<String>,
}

//! What `urepo.toml` decides: the seam between `config/` and the rest of
//! the core.
//!
//! Every key of the design has a typed field here.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{Environment, Tool};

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
    /// Where projects are deployed, in order, with what `[environment.<name>]`
    /// decides of each.
    pub environments: Vec<Environment>,
    /// The tools that `[tools]` pins, by name.
    pub tools: Vec<Tool>,
    /// The tools that urepo does not know, from `[tool.<name>]`, by name.
    pub sources: BTreeMap<String, ToolSource>,
    /// The tasks that a pull request must pass, from `tasks` in `[check]`.
    pub check: Vec<String>,
    /// The CI runner of every job, from `runner` in `[check]`, or `None`
    /// for the default runner of the forge.
    pub runner: Option<String>,
    /// The bucket that shares task results, from `[cache]`, or `None`.
    pub cache: Option<CacheConfig>,
    /// Folders where urepo does not look for projects.
    pub ignore: Vec<String>,
    /// The variables that every task gets, from `[env]`.
    pub env: BTreeMap<String, String>,
    /// The variables of the shell that every task gets, and whose values are
    /// not part of what it reads.
    pub passthrough: Vec<String>,
    /// What the file decides for each language, by name, from `[lang.<name>]`.
    pub languages: BTreeMap<String, LanguageConfig>,
    /// The deploy extensions of the file, by name, from `[deploy.<name>]`.
    pub deploys: BTreeMap<String, DeployCommands>,
    /// What the file decides for each project, by name, from
    /// `[project.<name>]`.
    pub projects: BTreeMap<String, ProjectConfig>,
    /// The line of each key and table of the file, from 1, by its dotted
    /// path, such as `project.a.needs`, for an error that names its line.
    #[serde(skip)]
    pub lines: BTreeMap<String, usize>,
}

impl Config {
    /// The line of the key or table at the dotted `path`, such as
    /// `project.a.needs`, or `None` when the file does not write it.
    #[must_use]
    pub fn line(&self, path: &str) -> Option<usize> {
        self.lines.get(path).copied()
    }

    /// The environment named `name`, with its place in the order.
    #[must_use]
    pub fn environment(&self, name: &str) -> Option<(usize, &Environment)> {
        self.environments
            .iter()
            .enumerate()
            .find(|(_, environment)| environment.name == name)
    }
}

/// A tool that urepo does not know, from `[tool.<name>]`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolSource {
    /// The address of its archive, from `url`.
    pub url: String,
    /// The names of its programs, from `programs`.
    pub programs: Vec<String>,
    /// The name of each platform in the address, from `targets`, by the
    /// name of the platform in urepo's words, such as `macos-aarch64`. Empty
    /// when `{target}` is the name of the platform in urepo's words.
    #[serde(default)]
    pub targets: BTreeMap<String, String>,
}

/// The bucket that shares task results with every laptop, from `[cache]`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CacheConfig {
    /// Its `s3://` address, from `bucket`.
    pub bucket: String,
    /// The address of its S3 service, from `endpoint`, or `None` for the
    /// default service of the address.
    pub endpoint: Option<String>,
}

/// What the file decides for one language, from `[lang.<name>]`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LanguageConfig {
    /// The file that makes a folder a project of a language that urepo does
    /// not ship, from `detect`, such as `go.mod`.
    pub detect: Option<String>,
    /// Tasks that every project of the language gets, or that replace its
    /// own, by name, from `[lang.<name>.task]`.
    pub tasks: BTreeMap<String, TaskConfig>,
}

/// What the file decides for one project, from `[project.<name>]`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectConfig {
    /// How it is deployed, from `deploy`, or `None` when it is not deployed.
    pub deploy: Option<DeployConfig>,
    /// Links that no manifest states.
    pub needs: Vec<String>,
    /// Links that urepo found and that the file does not want.
    pub without: Vec<String>,
    /// The language, when urepo cannot tell, or when two fit.
    pub lang: Option<String>,
    /// Tasks that only this project has, or that replace its own, by name.
    pub tasks: BTreeMap<String, TaskConfig>,
    /// Its local services, from `[project.<name>.services]`.
    pub services: Option<ServicesConfig>,
    /// The tool versions that only this project has, from
    /// `[project.<name>.tools]`.
    pub tools: Vec<Tool>,
    /// The folder of the project, from the root, when its name is not the
    /// name of its folder, from `folder`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// The tasks that the project does not have, though its language or
    /// `[lang.<name>.task]` gives them, from `<task> = false` in
    /// `[project.<name>.task]`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<String>,
}

/// How a project is deployed: `deploy = "<extension>"`, or the table
/// `[project.<name>.deploy]`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeployConfig {
    /// The deploy extension, from the string `deploy` or from `use`, or
    /// `None` when the table gives its own commands.
    pub extension: Option<String>,
    /// The other keys of the table, which the deploy extension reads, such
    /// as `service`, by key.
    pub settings: BTreeMap<String, String>,
    /// The commands of the table. With an extension, only `verify` and
    /// `secrets` can be set: an extra check, and secrets beside those that
    /// the extension names.
    pub commands: DeployCommands,
    /// `after`: the projects whose deploy to an environment ends before the
    /// deploy of this project to that environment starts, in one request or
    /// wave. It orders the deploys and makes no link: no task runs again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub after: Vec<String>,
}

/// A deploy given as commands, in `[deploy.<name>]` or in
/// `[project.<name>.deploy]`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeployCommands {
    /// What makes a build, once per commit.
    pub build: Vec<String>,
    /// The files that `build` makes and `run` needs, from the root of the
    /// repository.
    pub keep: Vec<String>,
    /// What puts the build in one environment.
    pub run: Vec<String>,
    /// What checks that the environment works, after each `run`.
    pub verify: Vec<String>,
    /// The secrets of the environment in the forge that the deploy commands
    /// get, by name, as `secrets` of a task.
    #[serde(default)]
    pub secrets: Vec<String>,
}

/// The local services of a project, from `[project.<name>.services]`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServicesConfig {
    /// The Compose file, from the folder of the project.
    pub compose: Option<String>,
    /// The names that get a host port each.
    pub ports: Vec<String>,
    /// The projects whose services start with these.
    pub with: Vec<String>,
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
    /// Files to add to what the task reads, or to leave out with a leading
    /// `!`.
    pub inputs: Option<Vec<String>>,
    /// The files that the task writes, from the folder of the project.
    pub outputs: Option<Vec<String>>,
    /// The variables of the shell whose values the task reads.
    pub env: Option<Vec<String>>,
    /// The variables of the shell that the task gets, hidden in the output.
    pub secrets: Option<Vec<String>>,
    /// Whether the local services of the project start before the task.
    pub services: Option<bool>,
    /// How many CI jobs the task is split over.
    pub shards: Option<u32>,
    /// How many times the task runs again when it fails.
    pub retries: Option<u32>,
    /// The CI runner of the task.
    pub runner: Option<String>,
}

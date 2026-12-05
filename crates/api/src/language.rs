//! The Language extension point: which folders are projects, what each one
//! needs, and which tasks it has.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use urepo_sys::{BoxFuture, Sys};

use crate::ExtensionError;

/// An extension that knows one language, such as `urepo-lang-python-uv`.
///
/// The core asks [`find`](Self::find) one time for the whole repository, and
/// [`tasks`](Self::tasks) for each project that it found.
pub trait Language: Send + Sync {
    /// The name that `lang` writes, such as `python`.
    fn name(&self) -> &str;

    /// `find`: which folders are projects, and what does each one need?
    fn find<'a>(
        &'a self,
        sys: &'a dyn Sys,
        question: &'a FindQuestion,
    ) -> BoxFuture<'a, Result<FindAnswer, ExtensionError>>;

    /// `tasks`: which tasks does this project have?
    fn tasks<'a>(
        &'a self,
        sys: &'a dyn Sys,
        question: &'a TasksQuestion,
    ) -> BoxFuture<'a, Result<TasksAnswer, ExtensionError>>;

    /// `shard`: how does a task of this project run one shard of its tests,
    /// or why can it not split?
    fn shard<'a>(
        &'a self,
        _sys: &'a dyn Sys,
        _question: &'a ShardQuestion,
    ) -> BoxFuture<'a, Result<ShardAnswer, ExtensionError>> {
        ExtensionError::later("shards of a task of this language")
    }
}

/// The question `shard`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShardQuestion {
    /// The root of the repository.
    pub root: PathBuf,
    /// The project, as `find` gave it.
    pub project: FoundProject,
    /// The commands of the task, from the language or from the file.
    pub run: Vec<String>,
    /// Which shard, from 1.
    pub shard: u32,
    /// How many shards the task has.
    pub shards: u32,
}

/// The answer to `shard`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShardAnswer {
    /// The commands that run only the tests of the shard.
    Run(Vec<String>),
    /// The task cannot split. urepo fails it, and never runs all of its
    /// tests in one shard.
    CannotSplit {
        /// Why, such as `pytest-split is not in uv.lock`.
        reason: String,
        /// What makes it split, such as `uv add --dev pytest-split`.
        fix: String,
    },
}

/// The question `find`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FindQuestion {
    /// The root of the repository.
    pub root: PathBuf,
    /// Each folder where the extension can look, from the root, with `/`
    /// between names and `.` for the root. It leaves out the folders that
    /// git ignores and that `ignore` names.
    pub folders: Vec<String>,
}

/// The answer to `find`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FindAnswer {
    /// The workspaces that hold the projects.
    pub workspaces: Vec<Workspace>,
    /// The projects that it found.
    pub projects: Vec<FoundProject>,
    /// The files that the answer came from. The answer holds until one of
    /// them changes.
    pub read: Vec<String>,
}

/// A group of projects that share their root files, such as a uv workspace.
/// A project that is in no workspace is its own.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workspace {
    /// The folder, from the root of the repository.
    pub path: String,
    /// The root files that `{context}` holds, and that each task of a
    /// member reads, from the folder, such as `pyproject.toml` and
    /// `uv.lock`.
    pub files: Vec<String>,
    /// The one of `files` that locks the versions of the packages, or `None`
    /// when the workspace has no lockfile. A member whose `locked` is given
    /// reads that in place of the whole lockfile.
    pub lockfile: Option<String>,
    /// The files that `{context}` holds of each other member, from the
    /// folder of the member, such as `package.json`.
    pub stub: Vec<String>,
    /// The files that `{context}` writes empty beside the stub of each
    /// other member, from the folder of the member, such as `src/lib.rs`.
    #[serde(default)]
    pub empty: Vec<String>,
    /// The folders that a CI job keeps between runs, such as `~/.npm`.
    pub keep: Vec<String>,
    /// The command that installs the dependencies of the workspace in its
    /// folder, such as `npm ci`, or `None` when the tasks install what they
    /// need.
    pub install: Option<String>,
    /// The folders that `install` makes in the folder of the workspace,
    /// such as `node_modules`. The install runs again when one is gone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub made: Vec<String>,
}

impl Workspace {
    /// The files of `names`, from the folder `path` of the repository at
    /// `root`, that are there. A file that urepo cannot look at counts as
    /// there, so the read of it fails with its own error.
    #[must_use]
    pub fn present(sys: &dyn Sys, root: &Path, path: &str, names: &[&str]) -> Vec<String> {
        names
            .iter()
            .filter(|name| {
                sys.metadata(&root.join(crate::path::join(path, name)))
                    .map_or(true, |metadata| metadata.is_some())
            })
            .map(|name| (*name).to_owned())
            .collect()
    }
}

/// A project that a language extension found. The core names it by its
/// folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoundProject {
    /// The folder, from the root of the repository.
    pub path: String,
    /// The folder of its workspace, one of the [`Workspace::path`] of the
    /// answer.
    pub workspace: String,
    /// The projects that its manifest says it needs, and each other folder
    /// that its manifest names as a dependency.
    pub needs: Vec<FoundLink>,
    /// What stands for the locked packages that it uses, or `None` when the
    /// extension cannot tell. Then each task of the project reads the whole
    /// lockfile.
    pub locked: Option<String>,
    /// Why its manifest cannot be read, or `None` when it can. Such a
    /// project is found with no links, and urepo fails its tasks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<ManifestFailure>,
}

/// Why the manifest of a project cannot be read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestFailure {
    /// What is wrong, such as `a/pyproject.toml cannot be read: ...`.
    pub error: String,
    /// What corrects it, such as `correct a/pyproject.toml`.
    pub fix: String,
}

impl ManifestFailure {
    /// The failure that `error` says, where a line `  fix: ` ends the
    /// message of an [`ExtensionError`] and gives the fix.
    #[must_use]
    pub fn from_message(error: &str) -> Self {
        match error.split_once("\n  fix: ") {
            Some((error, fix)) => Self {
                error: error.trim_end().to_owned(),
                fix: fix.to_owned(),
            },
            None => Self {
                error: error.trim_end().to_owned(),
                fix: "report it to the makers of the extension of this language".to_owned(),
            },
        }
    }
}

impl std::fmt::Display for ManifestFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}\n  fix: {}", self.error, self.fix)
    }
}

/// A link that a manifest states.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoundLink {
    /// The folder that is needed, from the root of the repository. It is
    /// the folder of a project, or a folder that is no project, such as one
    /// that `ignore` hides. Each task of the project reads its files.
    pub path: String,
    /// The manifest that states it, from the root of the repository.
    pub from: String,
    /// Whether the project needs it only to run its tests, such as a Cargo
    /// dev-dependency, and not to build. A ring of links is legal when one
    /// of its links is such a link.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub only_tests: bool,
}

/// The question `tasks`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TasksQuestion {
    /// The root of the repository.
    pub root: PathBuf,
    /// The project, as `find` gave it.
    pub project: FoundProject,
}

/// The answer to `tasks`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TasksAnswer {
    /// The tasks of the project.
    pub tasks: Vec<FoundTask>,
}

/// A task that a language gives a project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoundTask {
    /// The name, such as `test`.
    pub name: String,
    /// The commands, which run one after another in the folder of the
    /// project.
    pub run: Vec<String>,
    /// The tasks that finish first, as [`Task::after`](crate::Task::after)
    /// writes them, such as `^build`.
    pub after: Vec<String>,
    /// The files that the task writes, from the folder of the project, such
    /// as `dist`.
    pub outputs: Vec<String>,
    /// Where it comes from: a file, such as `c/package.json`, or the
    /// language, such as `python`.
    pub from: String,
    /// The tools that the task reads, by name, such as `python` and `uv`.
    /// A pinned tool among them is part of what the task reads.
    pub tools: Vec<String>,
    /// How one command runs this task for several projects of the
    /// workspace, such as `cargo test -p a -p b`, or `None` when each project
    /// runs its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub together: Option<Together>,
}

/// One command that runs a task for several projects of a workspace. urepo
/// starts it one time in the folder of the workspace, for the projects of
/// that workspace that have work, and still shows one row for each project.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Together {
    /// The commands, with `{each}` where the part of each project goes, such
    /// as `cargo test {each}`.
    pub run: Vec<String>,
    /// The part of this project, such as `-p a`. urepo joins the parts of the
    /// projects with a space.
    pub each: String,
    /// The start of a line of the output of the one command that says this
    /// project failed, after leading spaces, such as `` `-p b `` for Cargo.
    /// `None` when the language cannot tell: then a failed command fails
    /// every project of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<String>,
}

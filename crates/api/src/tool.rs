//! The Tool primitive, and the seam between `tool/` and the folders that run
//! a program.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use urepo_sys::BoxFuture;

use crate::{ExtensionError, Project, Task};

/// A program at an exact version, as `[tools]` pins it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Tool {
    /// The name of the program, such as `node`.
    pub name: String,
    /// The exact version, such as `24.18.0`.
    pub version: String,
}

/// The pinned tools of a repository, as a task gets them.
pub trait Tools: Send + Sync {
    /// The programs that `task` of `project` gets: the folders to put first
    /// on its `PATH`, and what stands for each pinned tool that it reads.
    fn programs<'a>(
        &'a self,
        project: &'a Project,
        task: &'a Task,
    ) -> BoxFuture<'a, Result<Programs, ExtensionError>>;

    /// The programs that `task` of `project` would get, from the lock as it
    /// is, for a plan: it installs no tool and writes no file.
    fn planned<'a>(
        &'a self,
        _project: &'a Project,
        _task: &'a Task,
    ) -> BoxFuture<'a, Result<Programs, ExtensionError>> {
        ExtensionError::later("the programs of a task for a plan")
    }
}

/// The programs of one task.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Programs {
    /// The folders that come first on the `PATH` of the task, in order.
    pub path: Vec<PathBuf>,
    /// For each pinned tool that the task reads, by name, its version and
    /// what stands for the program that the task runs. A new value runs the
    /// task again.
    pub pinned: Vec<Pinned>,
    /// What stands for the other programs that the task can run, beside its
    /// pinned tools, such as the `PATH` of the shell. A new value runs the
    /// task again.
    pub shell: String,
}

/// One pinned tool, as a task reads it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pinned {
    /// The name of the tool, such as `node`.
    pub name: String,
    /// The version that the file pins.
    pub version: String,
    /// What stands for the program that the task runs, such as its path, or
    /// `none`.
    pub program: String,
}

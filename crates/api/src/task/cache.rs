//! The seam between `task/cache/` and `task/run/`, and the bucket of
//! `[cache]` that `deploy/` uses too.

use serde_json::Value;
use urepo_sys::BoxFuture;

use crate::{ExtensionError, TaskName};

/// The results of tasks that passed, on this machine and where it shares
/// them.
pub trait Results: Send + Sync {
    /// Whether a result with `key` is kept. With `machine`, it is the result
    /// of a task that stays on this machine.
    fn has<'a>(&'a self, key: &'a str, machine: bool) -> BoxFuture<'a, bool>;

    /// Puts back the outputs of the result of `result`, when `write` says
    /// so, or says only whether it would. A file is written only where
    /// nothing is, or where the file is what urepo last put there for that
    /// task. A file is removed only when urepo put it there and the result
    /// does not have it. Anything else in the outputs blocks the restore.
    fn restore<'a>(&'a self, result: &'a TaskResult<'a>, write: bool) -> BoxFuture<'a, Restore>;

    /// Keeps that the task of `result` passed, with its outputs, and notes
    /// each file of the outputs as what urepo put there. A result that
    /// cannot be kept never fails a run.
    fn save<'a>(&'a self, result: &'a TaskResult<'a>) -> BoxFuture<'a, ()>;

    /// What the last run of `task` that passed read.
    fn last<'a>(&'a self, task: &'a TaskName) -> BoxFuture<'a, Option<Value>>;

    /// Keeps `inputs` as what the last run of `task` that passed read.
    fn set_last<'a>(&'a self, task: &'a TaskName, inputs: &'a Value) -> BoxFuture<'a, ()>;

    /// What the dependencies of `workspace` were last installed from on this
    /// machine.
    fn installed<'a>(&'a self, workspace: &'a str) -> BoxFuture<'a, Option<String>>;

    /// Keeps that the dependencies of `workspace` were installed from `key`.
    fn set_installed<'a>(&'a self, workspace: &'a str, key: &'a str) -> BoxFuture<'a, ()>;
}

/// The result of one task, in the folder of its project.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TaskResult<'result> {
    /// The task.
    pub task: &'result TaskName,
    /// The key of its result.
    pub key: &'result str,
    /// Whether the result stays on this machine.
    pub machine: bool,
    /// The folder of its project, from the root of the repository.
    pub project: &'result str,
    /// Its outputs, each a path from the folder of the project in the normal
    /// form of the core.
    pub outputs: &'result [String],
}

/// What a restore did, or would do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Restore {
    /// The outputs are what the result holds.
    Done,
    /// No result is kept.
    Missing,
    /// A result is kept, and the outputs hold something that urepo did not
    /// put there, so it is not put back.
    Blocked {
        /// The first such path, from the folder of the project.
        path: String,
    },
}

/// The bucket of `[cache]`, which every machine of the repository shares.
/// It holds files by name. Task results and the kept files of builds live
/// in it.
pub trait Bucket: Send + Sync {
    /// The bytes of the file `name`, or `None` when the bucket has no such
    /// file.
    fn get<'a>(&'a self, _name: &'a str) -> BoxFuture<'a, Result<Option<Vec<u8>>, ExtensionError>> {
        ExtensionError::later("the bucket of [cache]")
    }

    /// Keeps `bytes` as the file `name`.
    fn put<'a>(
        &'a self,
        _name: &'a str,
        _bytes: &'a [u8],
    ) -> BoxFuture<'a, Result<(), ExtensionError>> {
        ExtensionError::later("the bucket of [cache]")
    }
}

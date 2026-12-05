//! The seam between `task/cache/` and `task/run/`, and the bucket of
//! `[cache]` that `deploy/` uses too.

use std::collections::BTreeMap;

use serde_json::Value;
use urepo_sys::BoxFuture;

use crate::{ExtensionError, TaskName};

/// The results of tasks that passed, on this machine and where it shares
/// them.
pub trait Results: Send + Sync {
    /// Puts back the outputs of the result of `result`, when `write` says
    /// so, or says only whether it would. It puts them back only when each
    /// file in the outputs is one that urepo put there for that task, with
    /// the content that urepo put there. Anything else blocks the restore.
    fn restore<'a>(&'a self, result: &'a TaskResult<'a>, write: bool) -> BoxFuture<'a, Restore>;

    /// The files of the outputs of `result` before its task runs, or `None`
    /// when they cannot be read.
    fn list<'a>(&'a self, result: &'a TaskResult<'a>) -> BoxFuture<'a, Option<Listing>>;

    /// Notes which files of the outputs of `result` urepo put there, after
    /// its task ran and failed: each file that is new or changed since
    /// `before`, and each file that urepo put there before and that is
    /// unchanged. Every other file is not urepo's, and urepo never removes
    /// or replaces it.
    fn claim<'a>(&'a self, result: &'a TaskResult<'a>, before: &'a Listing) -> BoxFuture<'a, ()>;

    /// Notes the files of the outputs of `result` as [`Results::claim`]
    /// does, after its task ran and passed, and keeps that it passed, with
    /// those files. A result that cannot be kept never fails a run.
    fn save<'a>(&'a self, result: &'a TaskResult<'a>, before: &'a Listing) -> BoxFuture<'a, ()>;

    /// What a person should know about the cache after a run, such as a
    /// bucket that does not answer, each as one line.
    fn warnings(&self) -> Vec<String> {
        Vec::new()
    }

    /// What the last run of `task` that passed read.
    fn last<'a>(&'a self, task: &'a TaskName) -> BoxFuture<'a, Option<Value>>;

    /// Keeps `inputs` as what the last run of `task` that passed read.
    fn set_last<'a>(&'a self, task: &'a TaskName, inputs: &'a Value) -> BoxFuture<'a, ()>;

    /// What the dependencies of `workspace` were last installed from on this
    /// machine.
    fn installed<'a>(&'a self, workspace: &'a str) -> BoxFuture<'a, Option<String>>;

    /// Keeps that the dependencies of `workspace` were installed from `key`.
    fn set_installed<'a>(&'a self, workspace: &'a str, key: &'a str) -> BoxFuture<'a, ()>;

    /// What a person should know after the run, each one time, such as a
    /// bucket that does not answer. A run never fails for one.
    fn warnings(&self) -> Vec<String> {
        Vec::new()
    }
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

/// The files of the outputs of a task, as they were before it ran.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listing {
    /// What the cache knows of each file and link, by its path from the
    /// folder of the project.
    pub files: BTreeMap<String, String>,
}

/// What a restore did, or would do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Restore {
    /// The outputs are what the result holds.
    Done,
    /// No result is kept.
    Missing,
    /// A result is kept, and the outputs hold a file that urepo did not
    /// put there for the task, or not with that content, so it is not put
    /// back.
    Blocked {
        /// The first such path, from the folder of the project.
        path: String,
    },
}

/// The bucket of `[cache]`, which every machine of the repository shares.
/// It holds files by name, a path of names joined with `/`. Task results
/// live in it under `tasks/` and `files/`, and the kept files of builds
/// under other names.
pub trait Bucket: Send + Sync {
    /// The bytes of the file `name`, or `None` when the bucket has no such
    /// file.
    fn get<'a>(&'a self, name: &'a str) -> BoxFuture<'a, Result<Option<Vec<u8>>, ExtensionError>>;

    /// Keeps `bytes` as the file `name`.
    fn put<'a>(
        &'a self,
        name: &'a str,
        bytes: &'a [u8],
    ) -> BoxFuture<'a, Result<(), ExtensionError>>;
}

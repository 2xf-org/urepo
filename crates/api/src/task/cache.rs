//! The seam between `task/cache/` and `task/run/`, and the bucket of
//! `[cache]` that `deploy/` uses too.

use std::path::Path;

use serde_json::Value;
use urepo_sys::BoxFuture;

use crate::{ExtensionError, TaskName};

/// The results of tasks that passed, on this machine and where it shares
/// them.
pub trait Results: Send + Sync {
    /// Whether a result with `key` is kept. With `machine`, it is the result
    /// of a task that stays on this machine.
    fn has<'a>(&'a self, key: &'a str, machine: bool) -> BoxFuture<'a, bool>;

    /// Puts back the outputs of the result with `key` in `folder`, the
    /// folder of the project. Each of `outputs` becomes exactly what the
    /// result holds. It answers `false` when no result is kept, or when it
    /// cannot be put back.
    fn restore<'a>(
        &'a self,
        key: &'a str,
        machine: bool,
        folder: &'a Path,
        outputs: &'a [String],
    ) -> BoxFuture<'a, bool>;

    /// Keeps that the task with `key` passed, with `outputs` from `folder`.
    /// A result that cannot be kept never fails a run.
    fn save<'a>(
        &'a self,
        key: &'a str,
        machine: bool,
        folder: &'a Path,
        outputs: &'a [String],
    ) -> BoxFuture<'a, ()>;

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

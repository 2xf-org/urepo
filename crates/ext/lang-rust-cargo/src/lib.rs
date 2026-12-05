//! The language extension of urepo for Cargo workspaces: `lang = "rust"`.
//!
//! Each crate is a project, in the workspace whose root has it as a member.
//! A `[workspace]` has the crates that `members` names, less those that
//! `exclude` names, and each crate below its root that a member names by
//! `path`. A crate in no workspace is its own. A link is a folder that a
//! dependency of any kind names by `path`, directly or through
//! `[workspace.dependencies]`; a file outside the folder of the crate that
//! its manifest names, such as a build script; a crate of `[patch]`,
//! `[replace]`, or `paths` of `.cargo/config.toml` that the crate reaches in
//! `Cargo.lock`, or that every crate reads when the lock cannot tell; and
//! the config of Cargo and of rustup in each folder above the workspace. A
//! link to a folder that is no crate, such as one that `ignore` hides, is
//! kept. `Cargo.lock` tells which locked crates each project uses. Every
//! crate has the tasks `build`, `test`, `lint`, and `format`, each for that
//! crate alone, and its `test` runs one shard with `cargo nextest` when
//! `UREPO_SHARD` is set.

mod find;
mod lock;
mod manifest;
mod tasks;

use urepo_api::{ExtensionError, FindAnswer, FindQuestion, Language, TasksAnswer, TasksQuestion};
use urepo_sys::{BoxFuture, Sys};

/// The language extension for Cargo.
#[derive(Clone, Copy, Debug, Default)]
pub struct Cargo;

impl Language for Cargo {
    fn name(&self) -> &str {
        "rust"
    }

    fn find<'a>(
        &'a self,
        sys: &'a dyn Sys,
        question: &'a FindQuestion,
    ) -> BoxFuture<'a, Result<FindAnswer, ExtensionError>> {
        Box::pin(async move { find::find(sys, question) })
    }

    fn tasks<'a>(
        &'a self,
        sys: &'a dyn Sys,
        question: &'a TasksQuestion,
    ) -> BoxFuture<'a, Result<TasksAnswer, ExtensionError>> {
        Box::pin(async move { tasks::tasks(sys, question) })
    }
}

#[cfg(test)]
mod tests;

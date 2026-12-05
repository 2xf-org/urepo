//! The language extension of urepo for JavaScript with npm, pnpm, Yarn, and
//! Bun: `lang = "js"`.
//!
//! A folder with a `package.json` is a project, with the name of the folder.
//! The `workspaces` of a `package.json`, or the `packages` of a
//! `pnpm-workspace.yaml`, make the folders that their globs name members of
//! one workspace, and the root itself is no project. A link is a dependency
//! on another member by its name or by `workspace:`, or a dependency on the
//! folder of a project by `file:`, `link:`, or `portal:`. Every script of
//! `package.json` whose name is a task name is a task, with each `:` of its
//! name written as `.`, so `test:unit` is the task `test.unit`. The script `build` writes `dist`, and waits for
//! the `build` of each project that it needs. The script `test` waits for
//! the `test` of each project that it needs. A test of vitest, jest, or
//! Playwright takes one shard with `--shard`. The lockfile of the workspace says
//! which locked packages each member uses.

mod find;
mod locked;
mod manager;
mod package;
mod shard;
mod tasks;
mod tree;

use urepo_api::{
    ExtensionError, FindAnswer, FindQuestion, Language, ShardAnswer, ShardQuestion, TasksAnswer,
    TasksQuestion,
};
use urepo_sys::{BoxFuture, Sys};

/// The language extension for npm, pnpm, Yarn, and Bun.
#[derive(Clone, Copy, Debug, Default)]
pub struct Npm;

impl Language for Npm {
    fn name(&self) -> &str {
        "js"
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

    fn shard<'a>(
        &'a self,
        sys: &'a dyn Sys,
        question: &'a ShardQuestion,
    ) -> BoxFuture<'a, Result<ShardAnswer, ExtensionError>> {
        Box::pin(async move { shard::shard(sys, question) })
    }
}

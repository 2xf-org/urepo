//! The language extension of urepo for uv workspaces: `lang = "python"`.
//!
//! A folder with a `pyproject.toml` that has a `[project]` table is a
//! project. A `[tool.uv.workspace]` makes the folders that its globs name
//! members of one workspace. A link is a requirement, of any table of the
//! manifest, whose `[tool.uv.sources]` entry is `workspace = true` or a
//! `path` to another project. Every project has the tasks `test`, which
//! waits for the `test` of each project that it needs, and `lint`. `uv sync
//! --frozen` installs the dependencies of a workspace. `uv.lock` tells which
//! locked packages each project uses: those of its own entry and of the root
//! of its workspace. A task that runs pytest splits into shards with
//! pytest-split.

mod find;
mod lock;
mod pyproject;
mod shard;

use urepo_api::{
    ExtensionError, FindAnswer, FindQuestion, FoundTask, Language, ShardAnswer, ShardQuestion,
    TasksAnswer, TasksQuestion,
};
use urepo_sys::{BoxFuture, Sys};

/// The tools that each task of a Python project reads.
const TOOLS: [&str; 2] = ["python", "uv"];

/// The tasks that every Python project has, with what each waits for.
const TASKS: [(&str, &str, &str); 2] = [
    ("test", "uv run --locked pytest {passed}", "^test"),
    ("lint", "uv run --locked ruff check .", ""),
];

/// The language extension for uv.
#[derive(Clone, Copy, Debug, Default)]
pub struct Uv;

impl Language for Uv {
    fn name(&self) -> &str {
        "python"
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
        _sys: &'a dyn Sys,
        _question: &'a TasksQuestion,
    ) -> BoxFuture<'a, Result<TasksAnswer, ExtensionError>> {
        Box::pin(async move {
            let tasks = TASKS
                .iter()
                .map(|(name, run, after)| FoundTask {
                    name: (*name).to_owned(),
                    run: vec![(*run).to_owned()],
                    after: [*after]
                        .into_iter()
                        .filter(|after| !after.is_empty())
                        .map(str::to_owned)
                        .collect(),
                    outputs: Vec::new(),
                    from: self.name().to_owned(),
                    tools: TOOLS.map(str::to_owned).to_vec(),
                    together: None,
                })
                .collect();
            Ok(TasksAnswer { tasks })
        })
    }

    fn shard<'a>(
        &'a self,
        sys: &'a dyn Sys,
        question: &'a ShardQuestion,
    ) -> BoxFuture<'a, Result<ShardAnswer, ExtensionError>> {
        Box::pin(async move { shard::shard(sys, question) })
    }
}

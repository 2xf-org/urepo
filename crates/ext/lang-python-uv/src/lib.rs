//! The language extension of urepo for uv workspaces: `lang = "python"`.
//!
//! A folder with a `pyproject.toml` that has a `[project]` table is a
//! project. A `[tool.uv.workspace]` makes the folders that its globs name
//! members of one workspace. A link is a requirement whose
//! `[tool.uv.sources]` entry is `workspace = true` or a `path` to another
//! project. Every project has the tasks `test` and `lint`.

mod find;
mod folder;
mod pyproject;

use urepo_api::{
    ExtensionError, FindAnswer, FindQuestion, FoundTask, Language, TasksAnswer, TasksQuestion,
};
use urepo_sys::{BoxFuture, Sys};

/// The tasks that every Python project has.
const TASKS: [(&str, &str); 2] = [
    ("test", "uv run --locked pytest"),
    ("lint", "uv run --locked ruff check ."),
];

/// The language extension for uv.
#[derive(Clone, Copy, Debug, Default)]
pub struct Uv;

impl Language for Uv {
    fn name(&self) -> &'static str {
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
                .map(|(name, run)| FoundTask {
                    name: (*name).to_owned(),
                    run: vec![(*run).to_owned()],
                    from: self.name().to_owned(),
                })
                .collect();
            Ok(TasksAnswer { tasks })
        })
    }
}

//! The language extension of urepo for JavaScript with npm: `lang = "js"`.
//!
//! A folder with a `package.json` is a project, with the name of the folder. The
//! `workspaces` of a root `package.json` make the folders that its globs name
//! members of one workspace, and the root itself is no project. A link is a
//! dependency of any kind on another member, or a `file:` dependency on a
//! project. Every script of `package.json` is a task.

mod find;
mod folder;
mod package;

use urepo_api::{
    ExtensionError, FindAnswer, FindQuestion, FoundTask, Language, TasksAnswer, TasksQuestion,
};
use urepo_sys::{BoxFuture, Sys};

use crate::package::Package;

/// The language extension for npm.
#[derive(Clone, Copy, Debug, Default)]
pub struct Npm;

impl Language for Npm {
    fn name(&self) -> &'static str {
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
        Box::pin(async move {
            let path = folder::join(&question.project.path, package::MANIFEST);
            let Some(package) = Package::read(sys, &question.root, &path)? else {
                return Err(ExtensionError::new(format!("{path} is gone")));
            };
            let tasks = package
                .scripts
                .keys()
                .map(|script| FoundTask {
                    name: script.clone(),
                    run: vec![format!("npm run {script}")],
                    from: path.clone(),
                })
                .collect();
            Ok(TasksAnswer { tasks })
        })
    }
}

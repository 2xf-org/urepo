//! The language extension of urepo for JavaScript with npm: `lang = "js"`.
//!
//! A folder with a `package.json` is a project, with the name of the folder. The
//! `workspaces` of a root `package.json` make the folders that its globs name
//! members of one workspace, and the root itself is no project. A link is a
//! dependency of any kind on another member, or a `file:` dependency on a
//! project. Every script of `package.json` is a task. The script `build`
//! writes `dist`, and waits for the `build` of each project that it needs.
//! The script `test` waits for the `test` of each project that it needs.
//! `npm ci` installs the dependencies of a workspace with a
//! `package-lock.json`, and `npm install` the dependencies of one without.

mod find;
mod package;

use urepo_api::{
    ExtensionError, FindAnswer, FindQuestion, FoundTask, Language, TasksAnswer, TasksQuestion,
};
use urepo_sys::{BoxFuture, Sys};

use urepo_api::path as folder;

use crate::package::Package;

/// The tools that each script reads: Node and its package manager.
const TOOLS: [&str; 2] = ["node", "npm"];

/// The script that makes the files of a project.
const BUILD: &str = "build";

/// The folder that the script `build` writes.
const BUILD_OUTPUT: &str = "dist";

/// The script that runs the tests of a project.
const TEST: &str = "test";

/// The language extension for npm.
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
        Box::pin(async move {
            let path = folder::join(&question.project.path, package::MANIFEST);
            let Some(package) = Package::read(sys, &question.root, &path)? else {
                return Err(ExtensionError::new(format!(
                    "{path} is gone\n  fix: run the command again, so urepo finds the projects again"
                )));
            };
            let tasks = package
                .scripts
                .keys()
                .map(|script| FoundTask {
                    name: script.clone(),
                    run: vec![format!("npm run {script}")],
                    after: if script == BUILD || script == TEST {
                        vec![format!("^{script}")]
                    } else {
                        Vec::new()
                    },
                    outputs: if script == BUILD {
                        vec![BUILD_OUTPUT.to_owned()]
                    } else {
                        Vec::new()
                    },
                    from: path.clone(),
                    tools: TOOLS.map(str::to_owned).to_vec(),
                    together: None,
                })
                .collect();
            Ok(TasksAnswer { tasks })
        })
    }
}

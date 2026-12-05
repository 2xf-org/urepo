//! The deploy extension of urepo for Cloudflare Workers: `deploy = "wrangler"`.
//!
//! - `build` runs the `build` task of the project, and keeps the folder that
//!   `assets.directory` of its wrangler config names.
//! - `run` runs `wrangler deploy --env <environment>` in the folder of the
//!   project, with the kept files as its assets. It does not build again.
//!
//! The wrangler config of the project names the Worker of each environment.

mod config;

use std::path::Path;

use urepo_api::{
    BuildAnswer, BuildQuestion, Deploy, ExtensionError, RunAnswer, RunQuestion, TaskName,
    TaskOutcome, TaskRequest, Tasks,
};
use urepo_sys::{BoxFuture, Command, Input, Output, Sys, Variables};

use crate::config::WranglerConfig;

/// The task that makes the files of the site.
const BUILD_TASK: &str = "build";

/// The deploy extension for Cloudflare Workers.
#[derive(Clone, Copy, Debug, Default)]
pub struct Wrangler;

impl Deploy for Wrangler {
    fn name(&self) -> &'static str {
        "wrangler"
    }

    fn build<'a>(
        &'a self,
        sys: &'a dyn Sys,
        question: &'a BuildQuestion,
        tasks: &'a dyn Tasks,
    ) -> BoxFuture<'a, Result<BuildAnswer, ExtensionError>> {
        Box::pin(async move {
            let folder = question.root.join(&question.project.path);
            let config = WranglerConfig::read(sys, &folder, &question.project.path)?;
            let request = TaskRequest {
                task: TaskName::new(&question.project.name, BUILD_TASK),
                outputs: vec![config.assets.clone()],
            };
            match tasks.run(&request).await? {
                TaskOutcome::Ran | TaskOutcome::Cached => {}
                TaskOutcome::Failed { output } => {
                    return Err(ExtensionError::new(format!(
                        "{} failed:\n{output}",
                        request.task
                    )));
                }
                TaskOutcome::Skipped { failed } => {
                    return Err(ExtensionError::new(format!(
                        "{} did not run, because {failed} failed",
                        request.task
                    )));
                }
            }
            Ok(BuildAnswer {
                keep: vec![join(&question.project.path, &config.assets)],
            })
        })
    }

    fn run<'a>(
        &'a self,
        sys: &'a dyn Sys,
        question: &'a RunQuestion,
    ) -> BoxFuture<'a, Result<RunAnswer, ExtensionError>> {
        Box::pin(async move {
            let [kept] = question.build.keep.as_slice() else {
                return Err(ExtensionError::new(format!(
                    "the build of {} keeps {} folders, and wrangler deploys one",
                    question.project.name,
                    question.build.keep.len()
                )));
            };
            let command = deploy_command(
                &question.root.join(&question.project.path),
                &question.environment,
                &question.files.join(kept),
                question.build.commit.short(),
                Variables::all(sys),
            );
            let mut child = sys
                .spawn(command)
                .map_err(|error| ExtensionError::new(error.to_string()))?;
            let finished = child
                .finish()
                .await
                .map_err(|error| ExtensionError::new(error.to_string()))?;
            if finished.exit.success() {
                return Ok(RunAnswer {});
            }
            let output = String::from_utf8_lossy(&finished.interleaved())
                .trim()
                .to_owned();
            Err(ExtensionError::new(format!(
                "wrangler deploy --env {} {}:\n{output}",
                question.environment, finished.exit
            )))
        })
    }
}

/// `wrangler deploy` of `assets` to the Worker of `environment`, in the
/// folder of the project.
fn deploy_command(
    folder: &Path,
    environment: &str,
    assets: &Path,
    commit: &str,
    variables: Variables,
) -> Command {
    let arguments = [
        "deploy",
        "--env",
        environment,
        "--assets",
        &assets.to_string_lossy(),
        "--message",
        &format!("urepo deploys {commit}"),
    ];
    Command {
        program: "wrangler".to_owned(),
        arguments: arguments
            .iter()
            .map(|argument| (*argument).to_owned())
            .collect(),
        folder: folder.to_path_buf(),
        variables: variables.into(),
        input: Input::Closed,
        output: Output::Captured,
    }
}

/// `path` below the folder of a project.
fn join(project: &str, path: &str) -> String {
    if project == "." {
        path.to_owned()
    } else {
        format!("{project}/{path}")
    }
}

#[cfg(test)]
mod tests;

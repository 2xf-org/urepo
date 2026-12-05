//! The deploy extension of urepo for Cloudflare Workers: `deploy = "wrangler"`.
//!
//! - `build` runs the `build` task of the project, or puts back its cached
//!   outputs, and keeps the folder that `assets.directory` of its wrangler
//!   config names and the script that `main` names, for a Worker with a
//!   script. Each must lie in an output of the task, or the build is
//!   refused. A build for one environment is made the same way, and the
//!   core keeps it for that environment.
//! - `run` runs `wrangler deploy --env <environment>` in the folder of the
//!   project in the folder of the build: the repository at the commit of
//!   the build, with the kept files and the dependencies of the project. It
//!   reads the wrangler config there, and never in the checkout. It does
//!   not run `build.command`, which the config must not have. It then waits
//!   until each host of the routes of the environment answers `GET /` with
//!   a success.
//! - `verify` checks one time that each of those hosts answers.
//! - `preview` runs `wrangler deploy --dry-run`, which changes nothing, and
//!   answers with what it prints.
//!
//! The wrangler config of the project names the Worker of each environment.
//! The program is the `wrangler` that npm installed for the project, in the
//! `node_modules/.bin` of its folder or of a folder above it, in the folder
//! of the build, or else the `wrangler` of `PATH`. It gets `PATH`, `HOME`,
//! `CLOUDFLARE_API_TOKEN`, `CLOUDFLARE_ACCOUNT_ID`, and the secrets that
//! the deploy table of the project names, and no other variable.

mod config;
mod hosts;
mod program;

use std::path::Path;
use urepo_api::path::join;
use urepo_api::{
    BuildAnswer, BuildQuestion, Deploy, ExtensionError, ProjectPlace, RunAnswer, RunQuestion,
    TaskName, TaskOutcome, Tasks,
};

use urepo_sys::{BoxFuture, Found, Sys};

use crate::config::WranglerConfig;

/// The task that makes the files of the site.
const BUILD_TASK: &str = "build";

/// The key of the script of a Worker in a wrangler config.
const MAIN: &str = "main";

/// The deploy extension for Cloudflare Workers.
#[derive(Clone, Copy, Debug, Default)]
pub struct Wrangler;

impl Deploy for Wrangler {
    fn name(&self) -> &str {
        "wrangler"
    }

    fn secrets(&self) -> Vec<String> {
        program::SECRETS.map(str::to_owned).to_vec()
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
            let task = TaskName::new(&question.project.name, BUILD_TASK);
            let kept = config.kept();
            for (what, path) in &kept {
                if !is_output(path, &question.project) {
                    return Err(ExtensionError::new(format!(
                        "{task} does not name {}, the {what} of the wrangler config, in its outputs\n  fix: add outputs = [\"{}\"] to [project.{}.task.{BUILD_TASK}] in urepo.toml",
                        join(&question.project.path, path),
                        output_of(what, path),
                        question.project.name
                    )));
                }
            }
            let outcome = tasks
                .run(&task)
                .await
                .map_err(|error| ExtensionError::new(error.message))?;
            match outcome {
                TaskOutcome::Ran | TaskOutcome::Cached => {}
                TaskOutcome::Failed { output } => {
                    return Err(ExtensionError::new(format!(
                        "{task} failed:\n{output}\n  fix: urepo run {task}, and correct what fails"
                    )));
                }
                TaskOutcome::Skipped { failed } => {
                    return Err(ExtensionError::new(format!(
                        "{task} did not run, because {failed} failed\n  fix: urepo run {failed}, and correct what fails"
                    )));
                }
            }
            let mut keep = Vec::new();
            for (what, path) in kept {
                let path = join(&question.project.path, path);
                check_written(sys, question, &task, what, &path)?;
                keep.push(path);
            }
            Ok(BuildAnswer { keep, image: None })
        })
    }

    fn run<'a>(
        &'a self,
        sys: &'a dyn Sys,
        question: &'a RunQuestion,
    ) -> BoxFuture<'a, Result<RunAnswer, ExtensionError>> {
        Box::pin(async move {
            let config = read_config(sys, question)?;
            program::deploy(sys, question, config.assets.as_deref(), &[]).await?;
            for host in hosts(&config, question) {
                hosts::wait_for(sys, host, &question.environment).await?;
            }
            Ok(RunAnswer {})
        })
    }

    fn preview<'a>(
        &'a self,
        sys: &'a dyn Sys,
        question: &'a RunQuestion,
    ) -> BoxFuture<'a, Result<String, ExtensionError>> {
        Box::pin(async move {
            let config = read_config(sys, question)?;
            program::deploy(sys, question, config.assets.as_deref(), &["--dry-run"]).await
        })
    }

    fn verify<'a>(
        &'a self,
        sys: &'a dyn Sys,
        question: &'a RunQuestion,
    ) -> BoxFuture<'a, Result<RunAnswer, ExtensionError>> {
        Box::pin(async move {
            let config = read_config(sys, question)?;
            for host in hosts(&config, question) {
                hosts::check(sys, host, &question.environment).await?;
            }
            Ok(RunAnswer {})
        })
    }
}

/// Whether `assets` is an output of the build task of `project`, or lies in
/// one, so the build keeps only what that task made.
fn is_output(assets: &str, project: &ProjectPlace) -> bool {
    let assets: Vec<&str> = assets.split('/').collect();
    project
        .outputs
        .get(BUILD_TASK)
        .into_iter()
        .flatten()
        .filter_map(|output| config::inside(output))
        .any(|output| {
            let output: Vec<&str> = output.split('/').collect();
            assets.starts_with(&output)
        })
}

/// The wrangler config of the project of `question`, at the commit of the
/// build: from `{context}`, and never from the checkout.
fn read_config(sys: &dyn Sys, question: &RunQuestion) -> Result<WranglerConfig, ExtensionError> {
    let folder = question.context.join(&question.project.path);
    WranglerConfig::read(sys, &folder, &question.project.path)
}

/// The output that holds `path`, the `what` of a wrangler config: the
/// assets folder itself, or the folder of the script.
fn output_of<'a>(what: &str, path: &'a str) -> &'a str {
    match path.rsplit_once('/') {
        Some((folder, _)) if what == MAIN => folder,
        _ => path,
    }
}

/// Checks that `task` wrote `path`, the `what` of the wrangler config: a
/// folder for the assets, a file for the script.
fn check_written(
    sys: &dyn Sys,
    question: &BuildQuestion,
    task: &TaskName,
    what: &str,
    path: &str,
) -> Result<(), ExtensionError> {
    let fix = format!(
        "make {task} write {path}, or set {what} in the wrangler config of {} to what {task} writes",
        question.project.name
    );
    match sys.look_below(&question.root, Path::new(path)) {
        Ok(Some(Found::Folder { .. })) if what != MAIN => Ok(()),
        Ok(Some(Found::File { .. })) if what == MAIN => Ok(()),
        Ok(Some(Found::Link { .. })) => Err(ExtensionError::new(format!(
            "{path}, the {what} of the wrangler config, is a symbolic link\n  fix: make {task} write {path} itself"
        ))),
        Ok(_) => Err(ExtensionError::new(format!(
            "{task} wrote no {path}, the {what} of the wrangler config\n  fix: {fix}"
        ))),
        Err(error) => Err(ExtensionError::new(format!(
            "{path}, the {what} of the wrangler config, cannot be read: {error}\n  fix: {fix}, with no symbolic link on its way"
        ))),
    }
}

/// The hosts of the routes of the environment of `question`.
fn hosts<'a>(config: &'a WranglerConfig, question: &RunQuestion) -> &'a [String] {
    config
        .hosts
        .get(&question.environment)
        .map_or(&[], Vec::as_slice)
}

#[cfg(test)]
mod tests;

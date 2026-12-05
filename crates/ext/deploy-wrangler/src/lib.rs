//! The deploy extension of urepo for Cloudflare Workers: `deploy = "wrangler"`.
//!
//! - `build` runs the `build` task of the project, or puts back its cached
//!   outputs, and keeps the folder that `assets.directory` of its wrangler
//!   config names. That folder must be one of the outputs of the task, or
//!   lie in one, or the build is refused. A
//!   build for one environment is made the same way, and the core keeps it
//!   for that environment.
//! - `run` runs `wrangler deploy --env <environment>` in the folder of the
//!   project in `{context}`, which holds the project at the commit of the
//!   build, with the kept files as its assets. It reads the wrangler config
//!   there, and never in the checkout. It does not build again.
//!   It then waits until each host of the routes of the environment answers
//!   `GET /` with a success.
//! - `verify` checks one time that each of those hosts answers.
//! - `preview` runs `wrangler deploy --dry-run`, which changes nothing, and
//!   answers with what it prints.
//!
//! The wrangler config of the project names the Worker of each environment.
//! The program is the `wrangler` that npm installed for the project, in the
//! `node_modules/.bin` of its folder or of a folder above it, in `{context}`
//! or in the repository, or else the `wrangler` of `PATH`. It gets `PATH`, `HOME`,
//! `CLOUDFLARE_API_TOKEN`, and `CLOUDFLARE_ACCOUNT_ID`, and no other variable.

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
            if !is_output(&config.assets, &question.project) {
                return Err(ExtensionError::new(format!(
                    "{task} does not name {}, the assets.directory of the wrangler config, in its outputs\n  fix: add outputs = [\"{}\"] to [project.{}.task.{BUILD_TASK}] in urepo.toml",
                    join(&question.project.path, &config.assets),
                    config.assets,
                    question.project.name
                )));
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
            let kept = join(&question.project.path, &config.assets);
            match sys.look_below(&question.root, Path::new(&kept)) {
                Ok(Some(Found::Folder { .. })) => {}
                Ok(Some(Found::Link { .. })) => {
                    return Err(ExtensionError::new(format!(
                        "{kept}, the assets.directory of the wrangler config, is a symbolic link\n  fix: make {task} write the files in {kept} itself"
                    )));
                }
                Ok(Some(Found::File { .. } | Found::Other) | None) => {
                    return Err(ExtensionError::new(format!(
                        "{task} wrote no {kept}, the assets.directory of the wrangler config\n  fix: add outputs = [\"{}\"] to [project.{}.task.{BUILD_TASK}] in urepo.toml",
                        config.assets, question.project.name
                    )));
                }
                Err(error) => {
                    return Err(ExtensionError::new(format!(
                        "{kept}, the assets.directory of the wrangler config, cannot be read: {error}\n  fix: make {task} write the files in {kept}, with no symbolic link on its way"
                    )));
                }
            }
            Ok(BuildAnswer {
                keep: vec![kept],
                image: None,
            })
        })
    }

    fn run<'a>(
        &'a self,
        sys: &'a dyn Sys,
        question: &'a RunQuestion,
    ) -> BoxFuture<'a, Result<RunAnswer, ExtensionError>> {
        Box::pin(async move {
            let config = read_config(sys, question)?;
            program::deploy(sys, question, kept(question)?, &[]).await?;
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
            read_config(sys, question)?;
            program::deploy(sys, question, kept(question)?, &["--dry-run"]).await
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

/// The one folder that the build of `question` keeps.
fn kept(question: &RunQuestion) -> Result<&str, ExtensionError> {
    let [kept] = question.build.keep.as_slice() else {
        return Err(ExtensionError::new(format!(
            "the build of {} keeps {} folders, and wrangler deploys one\n  fix: urepo deploy {}@{} again, so a new build is made",
            question.project.name,
            question.build.keep.len(),
            question.project.name,
            question.environment
        )));
    };
    Ok(kept)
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

//! The deploy extension of urepo for Pulumi: `deploy = "pulumi"`.
//!
//! - `build` runs the `build` task of the project, or puts back its cached
//!   outputs, when the project has a `build` task with outputs, and keeps
//!   those outputs, such as a `dist` that the program reads. With no such
//!   task it makes nothing, and each environment runs the program of the
//!   commit.
//! - `run` runs in the folder of the project in the folder of the build,
//!   which holds the project at the commit of the build with its
//!   `Pulumi.yaml` and the kept outputs, and never in the checkout. It runs `pulumi install`, selects the Pulumi state with the name of the
//!   environment, and makes it the first time. Then it runs `pulumi up
//!   --refresh`, so a change made outside Pulumi is seen too.
//! - `preview` runs `pulumi preview --refresh` the same way, for
//!   `--dry-run`, and makes nothing.
//!
//! The program is the `pulumi` of `PATH`, which is the pinned tool. Each
//! call gets `PATH`, `HOME`, the secrets that the extension names (the
//! backend, `PULUMI_BACKEND_URL`, the passphrase, `PULUMI_CONFIG_PASSPHRASE`,
//! and `PULUMI_ACCESS_TOKEN`), and the secrets that `secrets` of the project
//! names, and no other variable of urepo, such as the token of the forge.

use std::path::{Path, PathBuf};

use serde::Deserialize;
use urepo_api::path::join;
use urepo_api::{
    BuildAnswer, BuildQuestion, Deploy, ExtensionError, RunAnswer, RunQuestion, TaskName,
    TaskOutcome, Tasks,
};
use urepo_sys::{BoxFuture, Command, Finished, Input, Output, Sys, Variables};

/// The program.
const PROGRAM: &str = "pulumi";

/// The variables that every call of `pulumi` gets from urepo.
const NEEDED: [&str; 2] = ["PATH", "HOME"];

/// The secrets of the environment that `pulumi` reads.
const SECRETS: [&str; 3] = [
    "PULUMI_BACKEND_URL",
    "PULUMI_CONFIG_PASSPHRASE",
    "PULUMI_ACCESS_TOKEN",
];

/// The task whose outputs the program reads.
const BUILD_TASK: &str = "build";

/// The command of `pulumi` that selects, makes, and lists the states of a
/// program, one for each environment.
const STATES: &str = "stack";

/// The deploy extension for Pulumi.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pulumi;

impl Deploy for Pulumi {
    fn name(&self) -> &str {
        "pulumi"
    }

    fn secrets(&self) -> Vec<String> {
        SECRETS.map(str::to_owned).to_vec()
    }

    fn build<'a>(
        &'a self,
        _sys: &'a dyn Sys,
        question: &'a BuildQuestion,
        tasks: &'a dyn Tasks,
    ) -> BoxFuture<'a, Result<BuildAnswer, ExtensionError>> {
        Box::pin(build(question, tasks))
    }

    fn run<'a>(
        &'a self,
        sys: &'a dyn Sys,
        question: &'a RunQuestion,
    ) -> BoxFuture<'a, Result<RunAnswer, ExtensionError>> {
        Box::pin(async move {
            let folder = folder_of(question);
            let environment = question.environment.as_str();
            pulumi(sys, question, &folder, &["install"], "pulumi install").await?;
            pulumi(
                sys,
                question,
                &folder,
                &[STATES, "select", environment, "--create"],
                &format!("pulumi select {environment}"),
            )
            .await?;
            let message = format!("urepo deploys {}", question.build.commit.short());
            pulumi(
                sys,
                question,
                &folder,
                &[
                    "up",
                    "-s",
                    environment,
                    "--refresh",
                    "--yes",
                    "--skip-preview",
                    "--message",
                    &message,
                ],
                &format!("pulumi up in {environment}"),
            )
            .await?;
            Ok(RunAnswer {})
        })
    }

    fn preview<'a>(
        &'a self,
        sys: &'a dyn Sys,
        question: &'a RunQuestion,
    ) -> BoxFuture<'a, Result<String, ExtensionError>> {
        Box::pin(async move {
            let folder = folder_of(question);
            let environment = question.environment.as_str();
            pulumi(sys, question, &folder, &["install"], "pulumi install").await?;
            let listed = pulumi(
                sys,
                question,
                &folder,
                &[STATES, "ls", "--json"],
                "the list of the Pulumi states",
            )
            .await?;
            if !has_state(&listed, environment)? {
                return Ok(format!(
                    "Pulumi has no state for {environment} yet. pulumi up makes it, with each resource of the program."
                ));
            }
            let printed = pulumi(
                sys,
                question,
                &folder,
                &["preview", "-s", environment, "--refresh"],
                &format!("pulumi preview in {environment}"),
            )
            .await?;
            Ok(printed.trim_end().to_owned())
        })
    }
}

/// The folder of the project in `{context}` of the build: the program at
/// the commit of the build, whatever commit the checkout is at.
fn folder_of(question: &RunQuestion) -> PathBuf {
    question.context.join(&question.project.path)
}

/// The variables of `pulumi`: [`NEEDED`], [`SECRETS`], and the secrets that
/// the project names, and no other variable of urepo.
fn variables(sys: &dyn Sys, question: &RunQuestion) -> Variables {
    let named: Vec<&str> = question
        .project
        .secrets
        .iter()
        .map(String::as_str)
        .collect();
    Variables::only(sys, &NEEDED)
        .with_caller(sys, &SECRETS)
        .with_caller(sys, &named)
        .with("PULUMI_SKIP_UPDATE_CHECK", "true")
}

/// The outputs of the `build` task of the project, after the task ran or
/// its outputs were put back, or nothing when the project has no `build`
/// task with outputs.
async fn build(question: &BuildQuestion, tasks: &dyn Tasks) -> Result<BuildAnswer, ExtensionError> {
    let project = &question.project;
    let Some(outputs) = project.outputs.get(BUILD_TASK) else {
        return Ok(BuildAnswer::default());
    };
    let task = TaskName::new(&project.name, BUILD_TASK);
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
    Ok(BuildAnswer {
        keep: outputs
            .iter()
            .map(|output| join(&project.path, output))
            .collect(),
        image: None,
    })
}

/// Runs `pulumi` with `arguments` and `--non-interactive` in `folder`, and
/// answers with what it printed. `shown` names the call in an error.
async fn pulumi(
    sys: &dyn Sys,
    question: &RunQuestion,
    folder: &Path,
    arguments: &[&str],
    shown: &str,
) -> Result<String, ExtensionError> {
    let command = Command {
        program: PROGRAM.to_owned(),
        arguments: arguments
            .iter()
            .copied()
            .chain(["--non-interactive"])
            .map(str::to_owned)
            .collect(),
        folder: folder.to_path_buf(),
        variables: variables(sys, question).into(),
        input: Input::Closed,
        output: Output::Captured,
    };
    let finished = finish(sys, command).await?;
    if finished.exit.success() {
        return Ok(String::from_utf8_lossy(&finished.stdout()).into_owned());
    }
    let output = String::from_utf8_lossy(&finished.interleaved())
        .trim()
        .to_owned();
    Err(ExtensionError::new(format!(
        "{shown} {}:\n{output}\n  fix: correct what pulumi reports, then deploy again",
        finished.exit
    )))
}

/// Starts `command` and waits until it ends.
async fn finish(sys: &dyn Sys, command: Command) -> Result<Finished, ExtensionError> {
    let program = command.program.clone();
    let mut child = sys.spawn(command).map_err(|error| {
        ExtensionError::new(format!(
            "{program} does not start: {error}\n  fix: run urepo install, so the pinned {program} is there"
        ))
    })?;
    child
        .finish()
        .await
        .map_err(|error| ExtensionError::new(format!("{error}\n  fix: deploy again")))
}

/// One state in the list that `pulumi` prints as JSON.
#[derive(Deserialize)]
struct Listed {
    name: String,
}

/// Whether `listed`, the list of states that `pulumi` printed as JSON,
/// names the state of `environment`. A name can carry its organization and project before
/// a `/`.
fn has_state(listed: &str, environment: &str) -> Result<bool, ExtensionError> {
    let entries: Vec<Listed> = serde_json::from_str(listed).map_err(|error| {
        ExtensionError::new(format!(
            "pulumi printed a list of states that urepo cannot read: {error}\n  fix: pin a version of pulumi that prints JSON, then deploy again"
        ))
    })?;
    Ok(entries
        .iter()
        .any(|entry| entry.name.rsplit('/').next() == Some(environment)))
}

#[cfg(test)]
mod tests;

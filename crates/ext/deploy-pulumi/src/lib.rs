//! The deploy extension of urepo for Pulumi: `deploy = "pulumi"`.
//!
//! - `build` makes nothing. Pulumi has no build, so each environment runs
//!   the program of the commit.
//! - `run` runs in the folder of the project, which holds `Pulumi.yaml`. It
//!   runs `pulumi install`, selects the Pulumi state with the name of the
//!   environment, and makes it the first time. Then it runs `pulumi up
//!   --refresh`, so a change made outside Pulumi is seen too.
//! - `preview` runs `pulumi preview --refresh` the same way, for
//!   `--dry-run`, and makes nothing.
//!
//! `run` and `preview` refuse a checkout that is not at the commit of the
//! build, because Pulumi would apply the program of another commit.
//!
//! The program is the `pulumi` of `PATH`, which is the pinned tool. Each
//! call gets the variables of urepo, where the deploy job puts the secrets
//! of the environment: the backend, `PULUMI_BACKEND_URL`, and the
//! passphrase, `PULUMI_CONFIG_PASSPHRASE`.

use std::path::{Path, PathBuf};

use serde::Deserialize;
use urepo_api::{
    BuildAnswer, BuildQuestion, Deploy, ExtensionError, RunAnswer, RunQuestion, Tasks,
};
use urepo_sys::{BoxFuture, Command, Finished, Input, Output, Sys, Variables};

/// The program.
const PROGRAM: &str = "pulumi";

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

    fn build<'a>(
        &'a self,
        _sys: &'a dyn Sys,
        _question: &'a BuildQuestion,
        _tasks: &'a dyn Tasks,
    ) -> BoxFuture<'a, Result<BuildAnswer, ExtensionError>> {
        Box::pin(async { Ok(BuildAnswer::default()) })
    }

    fn run<'a>(
        &'a self,
        sys: &'a dyn Sys,
        question: &'a RunQuestion,
    ) -> BoxFuture<'a, Result<RunAnswer, ExtensionError>> {
        Box::pin(async move {
            let folder = at_commit(sys, question).await?;
            let environment = question.environment.as_str();
            pulumi(sys, &folder, &["install"], "pulumi install").await?;
            pulumi(
                sys,
                &folder,
                &[STATES, "select", environment, "--create"],
                &format!("pulumi select {environment}"),
            )
            .await?;
            let message = format!("urepo deploys {}", question.build.commit.short());
            pulumi(
                sys,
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
            let folder = at_commit(sys, question).await?;
            let environment = question.environment.as_str();
            pulumi(sys, &folder, &["install"], "pulumi install").await?;
            let listed = pulumi(
                sys,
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
                &folder,
                &["preview", "-s", environment, "--refresh"],
                &format!("pulumi preview in {environment}"),
            )
            .await?;
            Ok(printed.trim_end().to_owned())
        })
    }
}

/// The folder of the project, after a check that the checkout at the root
/// of the repository is at the commit of the build.
async fn at_commit(sys: &dyn Sys, question: &RunQuestion) -> Result<PathBuf, ExtensionError> {
    let commit = &question.build.commit;
    let deploy = format!("{}@{}", question.project.name, question.environment);
    let command = Command {
        program: "git".to_owned(),
        arguments: ["rev-parse", "HEAD"].map(str::to_owned).to_vec(),
        folder: question.root.clone(),
        variables: Variables::all(sys).into(),
        input: Input::Closed,
        output: Output::Captured,
    };
    let finished = finish(sys, command).await?;
    let head = String::from_utf8_lossy(&finished.stdout())
        .trim()
        .to_owned();
    if !finished.exit.success() {
        return Err(ExtensionError::new(format!(
            "{deploy} cannot read the commit of the checkout: git rev-parse HEAD {}\n  fix: run the deploy in a git checkout of {}",
            finished.exit,
            commit.short()
        )));
    }
    if !head.starts_with(commit.as_str()) {
        return Err(ExtensionError::new(format!(
            "{deploy} runs the Pulumi program of {}, and the checkout is at {}\n  fix: run the deploy in a checkout of {}",
            commit.short(),
            head.get(..7).unwrap_or(&head),
            commit.short()
        )));
    }
    Ok(question.root.join(&question.project.path))
}

/// Runs `pulumi` with `arguments` and `--non-interactive` in `folder`, and
/// answers with what it printed. `shown` names the call in an error.
async fn pulumi(
    sys: &dyn Sys,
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
        variables: Variables::all(sys)
            .with("PULUMI_SKIP_UPDATE_CHECK", "true")
            .into(),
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

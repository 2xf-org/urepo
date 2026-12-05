//! The deploy extension of urepo for Cloudflare Workers: `deploy = "wrangler"`.
//!
//! - `build` runs the `build` task of the project, and keeps the folder that
//!   `assets.directory` of its wrangler config names.
//! - `run` runs `wrangler deploy --env <environment>` in the folder of the
//!   project, with the kept files as its assets. It does not build again.
//!   It then waits until each host of the routes of the environment answers
//!   `GET /` with a success.
//!
//! The wrangler config of the project names the Worker of each environment.
//! The program is the `wrangler` that npm installed for the project, in the
//! `node_modules/.bin` of its folder or of a folder above it in the
//! repository, or else the `wrangler` of `PATH`.

mod config;

use std::path::{Path, PathBuf};
use std::pin::pin;
use std::time::Duration;

use futures::future::{self, Either};
use urepo_api::{
    BuildAnswer, BuildQuestion, Deploy, ExtensionError, RunAnswer, RunQuestion, TaskName,
    TaskOutcome, TaskRequest, Tasks,
};
use urepo_sys::{BoxFuture, Command, Input, Method, Output, Request, Sys, Variables};

use crate::config::WranglerConfig;

/// The task that makes the files of the site.
const BUILD_TASK: &str = "build";

/// How long a host of the environment has to answer after the deploy.
const ANSWER_TIME: Duration = Duration::from_secs(90);

/// How long one request to a host may wait.
const REQUEST_TIME: Duration = Duration::from_secs(10);

/// The pause between two requests to a host that did not answer.
const PAUSE: Duration = Duration::from_secs(3);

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
            let folder = question.root.join(&question.project.path);
            let config = WranglerConfig::read(sys, &folder, &question.project.path)?;
            let command = deploy_command(
                &program(sys, &question.root, &folder),
                &folder,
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
                let hosts = config.hosts.get(&question.environment);
                for host in hosts.into_iter().flatten() {
                    wait_for(sys, host, &question.environment).await?;
                }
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

/// The `wrangler` that npm installed for the project in `folder`, in it or
/// in a folder above it up to `root`, or else `wrangler` from `PATH`.
fn program(sys: &dyn Sys, root: &Path, folder: &Path) -> PathBuf {
    folder
        .ancestors()
        .take_while(|above| above.starts_with(root))
        .map(|above| above.join("node_modules").join(".bin").join("wrangler"))
        .find(|installed| sys.metadata(installed).is_ok_and(|found| found.is_some()))
        .unwrap_or_else(|| PathBuf::from("wrangler"))
}

/// Waits until `https://<host>/` answers with a success, for at most
/// [`ANSWER_TIME`].
async fn wait_for(sys: &dyn Sys, host: &str, environment: &str) -> Result<(), ExtensionError> {
    let url = format!("https://{host}/");
    let start = sys.now();
    loop {
        let request = Request {
            method: Method::Get,
            url: url.clone(),
            headers: vec![("User-Agent".to_owned(), "urepo".to_owned())],
            body: Vec::new(),
        };
        let answer = match future::select(pin!(sys.http(request)), pin!(sys.sleep(REQUEST_TIME)))
            .await
        {
            Either::Left((Ok(response), _)) if (200..300).contains(&response.status) => {
                return Ok(());
            }
            Either::Left((Ok(response), _)) => format!("status {}", response.status),
            Either::Left((Err(error), _)) => error.to_string(),
            Either::Right(((), _)) => format!("no answer in {} seconds", REQUEST_TIME.as_secs()),
        };
        if sys.now().duration_since(start) >= ANSWER_TIME {
            return Err(ExtensionError::new(format!(
                "{environment} does not answer at {url} after the deploy: {answer}"
            )));
        }
        sys.sleep(PAUSE).await;
    }
}

/// `wrangler deploy` of `assets` to the Worker of `environment`, in the
/// folder of the project.
fn deploy_command(
    program: &Path,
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
        program: program.to_string_lossy().into_owned(),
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

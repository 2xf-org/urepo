//! The services extension of urepo for Docker Compose.
//!
//! The services of one worktree are one Compose project, named by
//! [`ServicesQuestion::worktree`]. Each command names that project and the
//! Compose file of each project, and gives Docker the variables of the
//! caller with the variable of each port. Compose makes one service of two
//! services of one name in two files, so `up` refuses two files that name
//! one service.

mod listing;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use urepo_api::{ExtensionError, ServiceStatus, Services, ServicesQuestion, path};
use urepo_sys::{BoxFuture, Child, Command, Finished, Input, Output, Sys, Variables};

use crate::listing::Container;

/// The services extension for Docker Compose.
#[derive(Clone, Copy, Debug, Default)]
pub struct Compose;

impl Services for Compose {
    fn name(&self) -> &str {
        "compose"
    }

    fn up<'a>(
        &'a self,
        sys: &'a dyn Sys,
        question: &'a ServicesQuestion,
    ) -> BoxFuture<'a, Result<(), ExtensionError>> {
        Box::pin(async move {
            one_owner(sys, question).await?;
            let up = run(sys, question, &["up", "--wait"]).await?;
            if up.exit.success() {
                return Ok(());
            }
            // `--wait` fails when a service that runs one time, such as a
            // migration, ends. The services are up when each one runs, or
            // ended with status 0.
            let listed = run(sys, question, &["ps", "--all", "--format", "json"]).await?;
            if listed.exit.success()
                && listing::finished(&String::from_utf8_lossy(&listed.stdout()))
            {
                return Ok(());
            }
            Err(failed("up", &up))
        })
    }

    fn down<'a>(
        &'a self,
        sys: &'a dyn Sys,
        question: &'a ServicesQuestion,
    ) -> BoxFuture<'a, Result<(), ExtensionError>> {
        Box::pin(async move {
            let down = run(sys, question, &["down"]).await?;
            if down.exit.success() {
                Ok(())
            } else {
                Err(failed("down", &down))
            }
        })
    }

    fn status<'a>(
        &'a self,
        sys: &'a dyn Sys,
        question: &'a ServicesQuestion,
    ) -> BoxFuture<'a, Result<Vec<ServiceStatus>, ExtensionError>> {
        Box::pin(async move {
            let names = output(sys, question, &["config", "--services"]).await?;
            let listed = output(sys, question, &["ps", "--all", "--format", "json"]).await?;
            let containers = listing::containers(&listed).map_err(|error| {
                ExtensionError::new(format!(
                    "urepo cannot read what docker compose ps prints: {error}\n  fix: use Docker Compose 2.21 or newer"
                ))
            })?;
            Ok(names
                .lines()
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(|name| {
                    let container = containers
                        .iter()
                        .find(|container| container.service == name);
                    ServiceStatus {
                        service: name.to_owned(),
                        port: container.and_then(Container::port),
                        state: container.map_or(urepo_api::ServiceState::Stopped, Container::state),
                    }
                })
                .collect())
        })
    }

    fn logs(
        &self,
        sys: &dyn Sys,
        question: &ServicesQuestion,
    ) -> Result<Box<dyn Child>, ExtensionError> {
        sys.spawn(command(sys, question, &["logs", "--follow"]))
            .map_err(cannot_start)
    }
}

/// Refuses two files of `question` that name one service, so that two
/// projects never share a service by chance.
async fn one_owner(sys: &dyn Sys, question: &ServicesQuestion) -> Result<(), ExtensionError> {
    if question.files.len() < 2 {
        return Ok(());
    }
    let mut owners: BTreeMap<String, String> = BTreeMap::new();
    for file in &question.files {
        let alone = ServicesQuestion {
            files: vec![file.clone()],
            ..question.clone()
        };
        let names = output(sys, &alone, &["config", "--services"]).await?;
        for name in names.lines().map(str::trim).filter(|name| !name.is_empty()) {
            if let Some(first) = owners.insert(name.to_owned(), file.clone()) {
                return Err(ExtensionError::new(format!(
                    "{first} and {file} both have a service {name}, and Compose would run them as one\n  fix: rename {name} in one of them"
                )));
            }
        }
    }
    Ok(())
}

/// `docker compose` with the project of the worktree, each file, and
/// `words`, at the root, with the variables of the caller and of each port.
/// The services are the caller's own, and Docker reads its host, its
/// context, and its login from these variables.
fn command(sys: &dyn Sys, question: &ServicesQuestion, words: &[&str]) -> Command {
    let mut arguments = vec![
        "compose".to_owned(),
        "--project-name".to_owned(),
        question.worktree.clone(),
    ];
    for file in &question.files {
        arguments.push("--file".to_owned());
        arguments.push(path::join(&question.root.to_string_lossy(), file));
    }
    arguments.extend(words.iter().map(|word| (*word).to_owned()));
    let mut variables: BTreeMap<String, String> = Variables::all(sys).into();
    for port in &question.ports {
        variables.insert(port.variable(), port.port.to_string());
    }
    Command {
        program: "docker".to_owned(),
        arguments,
        folder: question.root.clone(),
        variables,
        input: Input::Closed,
        output: Output::Captured,
    }
}

/// Runs `docker compose` with `words` to its end.
async fn run(
    sys: &dyn Sys,
    question: &ServicesQuestion,
    words: &[&str],
) -> Result<Finished, ExtensionError> {
    let mut child = sys
        .spawn(command(sys, question, words))
        .map_err(cannot_start)?;
    child.finish().await.map_err(cannot_start)
}

/// What `docker compose` with `words` prints, when it succeeds.
async fn output(
    sys: &dyn Sys,
    question: &ServicesQuestion,
    words: &[&str],
) -> Result<String, ExtensionError> {
    let finished = run(sys, question, words).await?;
    if finished.exit.success() {
        Ok(String::from_utf8_lossy(&finished.stdout()).into_owned())
    } else {
        Err(failed(words[0], &finished))
    }
}

/// The error of `docker compose <word>` that ended with `finished`.
fn failed(word: &str, finished: &Finished) -> ExtensionError {
    let printed = String::from_utf8_lossy(&finished.interleaved()).into_owned();
    ExtensionError::new(format!(
        "docker compose {word} {}:\n{}\n  fix: correct what docker compose reports, then run the command again",
        finished.exit,
        printed.trim_end()
    ))
}

/// The error of a `docker` that does not start.
fn cannot_start(error: urepo_sys::Error) -> ExtensionError {
    ExtensionError::new(format!(
        "docker does not start: {error}\n  fix: install Docker, and put docker on PATH"
    ))
}

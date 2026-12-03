//! The built-in `compose` extension: stacks run with Docker Compose.
//!
//! It answers no [`Extension`] questions, since stacks are declared in project
//! `[stack]` tables. What it supplies is the [`StackDriver`] that translates
//! each core stack action into a `docker compose` process through the seam.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use urepo_core::extension::Extension;
use urepo_core::model::ExtensionName;
use urepo_core::stack::{DriverError, StackAction, StackDriver, StackService, StackSpec, Volumes};
use urepo_sys::{BoxFuture, Chunk, Command, Finished, Input, Output, Sys, Variables};

use crate::asking;

/// Formats the Compose override YAML passed on stdin to `up`, joining the
/// stack to the worktree's external network as its default network.
fn network_override(network: &str) -> String {
    format!("networks:\n  default:\n    name: {network}\n    external: true\n")
}

/// Drives stacks with `docker compose`.
pub struct Compose {
    name: ExtensionName,
}

impl Compose {
    /// The extension.
    #[must_use]
    pub fn new() -> Self {
        Self {
            name: asking::name("compose"),
        }
    }
}

impl Default for Compose {
    fn default() -> Self {
        Self::new()
    }
}

impl Extension for Compose {
    fn name(&self) -> &ExtensionName {
        &self.name
    }

    fn schema(&self) -> u32 {
        1
    }
}

impl StackDriver for Compose {
    fn command(&self, stack: &StackSpec, action: StackAction) -> Vec<String> {
        match action {
            StackAction::FindNetwork => words(&["docker", "network", "inspect", &stack.network]),
            StackAction::Network => words(&["docker", "network", "create", &stack.network]),
            StackAction::Up => {
                let mut command = compose(stack);
                command.extend(words(&["--file", "-", "up", "--wait"]));
                if stack.build {
                    command.push("--build".to_owned());
                }
                command
            }
            StackAction::Down(volumes) => {
                let mut command = compose(stack);
                command.push("down".to_owned());
                if volumes == Volumes::DeleteConfirmed {
                    command.push("--volumes".to_owned());
                }
                command
            }
            StackAction::Follow => {
                let mut command = compose(stack);
                command.extend(words(&["logs", "--follow"]));
                command
            }
        }
    }

    fn network<'call>(
        &'call self,
        sys: &'call dyn Sys,
        stack: &'call StackSpec,
    ) -> BoxFuture<'call, Result<(), DriverError>> {
        Box::pin(async move {
            let inspect = self.command(stack, StackAction::FindNetwork);
            if run(sys, stack, inspect.clone(), Input::Closed)
                .await?
                .success()
            {
                return Ok(());
            }
            let create = run(
                sys,
                stack,
                self.command(stack, StackAction::Network),
                Input::Closed,
            )
            .await?;
            if create.success() || run(sys, stack, inspect, Input::Closed).await?.success() {
                return Ok(());
            }
            Err(create.into_error())
        })
    }

    fn up<'call>(
        &'call self,
        sys: &'call dyn Sys,
        stack: &'call StackSpec,
    ) -> BoxFuture<'call, Result<(), DriverError>> {
        Box::pin(async move {
            let override_file = network_override(&stack.network);
            let command = self.command(stack, StackAction::Up);
            let finished = run(
                sys,
                stack,
                command,
                Input::Bytes(override_file.into_bytes()),
            )
            .await?;
            if finished.success() {
                return Ok(());
            }
            // `--wait` fails when a one-shot service, such as one that makes a bucket or runs a
            // migration, exits; the stack is up when every service runs or exited with status 0.
            let mut listing = compose(stack);
            listing.extend(words(&["ps", "--all", "--format", "json"]));
            let listed = run(sys, stack, listing, Input::Closed).await?;
            if let Ok(text) = listed.into_result_with_output()
                && one_shots_finished(&text)
            {
                return Ok(());
            }
            finished.into_result()
        })
    }

    fn down<'call>(
        &'call self,
        sys: &'call dyn Sys,
        stack: &'call StackSpec,
        volumes: Volumes,
    ) -> BoxFuture<'call, Result<(), DriverError>> {
        Box::pin(async move {
            let command = self.command(stack, StackAction::Down(volumes));
            run(sys, stack, command, Input::Closed).await?.into_result()
        })
    }

    fn services<'call>(
        &'call self,
        sys: &'call dyn Sys,
        stack: &'call StackSpec,
    ) -> BoxFuture<'call, Result<Vec<StackService>, DriverError>> {
        Box::pin(async move {
            let mut command = compose(stack);
            command.extend(words(&["ps", "--format", "json"]));
            let finished = run(sys, stack, command, Input::Closed).await?;
            let listing = finished.into_result_with_output()?;
            let mut services = parse_services(&listing)?;
            // `ps` lists every container of the compose project, whatever the
            // profiles, and stacks that share a compose file share its project, so
            // the stack keeps the services its own profiles turn on.
            if !stack.profiles.is_empty() {
                let mut command = compose(stack);
                command.extend(words(&["config", "--services"]));
                let finished = run(sys, stack, command, Input::Closed).await?;
                let enabled = finished.into_result_with_output()?;
                let enabled: BTreeSet<&str> = enabled.lines().map(str::trim).collect();
                services.retain(|service| enabled.contains(service.name.as_str()));
            }
            Ok(services)
        })
    }

    fn follow<'call>(
        &'call self,
        sys: &'call dyn Sys,
        stack: &'call StackSpec,
        sink: &'call (dyn Fn(Chunk) + Send + Sync),
    ) -> BoxFuture<'call, Result<(), DriverError>> {
        Box::pin(async move {
            let command = self.command(stack, StackAction::Follow);
            let mut child = sys.spawn(process(sys, stack, &command, Input::Closed))?;
            let exit = child.follow(sink).await?;
            if exit.success() {
                return Ok(());
            }
            Err(DriverError::Exited {
                command: command.join(" "),
                status: exit.status,
                output: String::new(),
            })
        })
    }
}

/// The start of every `docker compose` command of a stack: the compose
/// project, the files in order, and the profiles.
fn compose(stack: &StackSpec) -> Vec<String> {
    let mut command = words(&["docker", "compose", "--project-name", &stack.name]);
    for file in &stack.files {
        command.push("--file".to_owned());
        command.push(file.to_string_lossy().into_owned());
    }
    for profile in &stack.profiles {
        command.push("--profile".to_owned());
        command.push(profile.clone());
    }
    command
}

fn words(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| (*word).to_owned()).collect()
}

/// What a command printed and how it ended.
struct Ran {
    command: String,
    finished: Finished,
}

impl Ran {
    const fn success(&self) -> bool {
        self.finished.exit.success()
    }

    fn into_error(self) -> DriverError {
        DriverError::Exited {
            command: self.command,
            status: self.finished.exit.status,
            output: String::from_utf8_lossy(&self.finished.interleaved()).into_owned(),
        }
    }

    fn into_result(self) -> Result<(), DriverError> {
        if self.success() {
            Ok(())
        } else {
            Err(self.into_error())
        }
    }

    /// What the command wrote to its standard output, when it succeeded.
    fn into_result_with_output(self) -> Result<String, DriverError> {
        if self.success() {
            Ok(String::from_utf8_lossy(&self.finished.stdout()).into_owned())
        } else {
            Err(self.into_error())
        }
    }
}

/// The process for `command` in the folder of the stack, which sees the
/// caller's whole environment and the ports of the worktree. A stack is the
/// caller's own, never stored under a key, and its compose file reads
/// whatever variables it names, as Docker reads its daemon, context and
/// credentials from them.
fn process(sys: &dyn Sys, stack: &StackSpec, command: &[String], input: Input) -> Command {
    let mut variables: BTreeMap<String, String> = Variables::all(sys).into();
    variables.extend(
        stack
            .variables
            .iter()
            .map(|(name, value)| (name.clone(), value.clone())),
    );
    Command {
        program: command[0].clone(),
        arguments: command[1..].to_vec(),
        folder: stack.folder.clone(),
        variables,
        input,
        output: Output::Captured,
    }
}

/// Runs `command` to its end, and keeps what it printed.
async fn run(
    sys: &dyn Sys,
    stack: &StackSpec,
    command: Vec<String>,
    input: Input,
) -> Result<Ran, DriverError> {
    let mut child = sys.spawn(process(sys, stack, &command, input))?;
    let finished = child.finish().await?;
    Ok(Ran {
        command: command.join(" "),
        finished,
    })
}

/// One line of `docker compose ps --format json`.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Container {
    #[serde(default)]
    service: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    health: String,
    #[serde(default)]
    exit_code: i32,
    #[serde(default)]
    publishers: Option<Vec<Publisher>>,
}

/// A port of a container that is published on the host.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Publisher {
    #[serde(rename = "URL", default)]
    url: String,
    #[serde(default)]
    published_port: u16,
}

/// Whether the containers of `docker compose ps --all --format json` are all
/// up: each runs, healthy when it has a health check, or exited with status
/// 0, and at least one runs.
fn one_shots_finished(text: &str) -> bool {
    let Ok(containers) = containers(text) else {
        return false;
    };
    let running = |container: &Container| {
        container.state == "running" && matches!(container.health.as_str(), "" | "healthy")
    };
    containers.iter().any(running)
        && containers.iter().all(|container| {
            running(container) || (container.state == "exited" && container.exit_code == 0)
        })
}

/// The containers in the output of `docker compose ps --format json`, which is
/// one JSON object per line from Compose 2.21 and one array before that.
fn containers(text: &str) -> Result<Vec<Container>, serde_json::Error> {
    let trimmed = text.trim();
    if trimmed.starts_with('[') {
        serde_json::from_str(trimmed)
    } else {
        trimmed
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(serde_json::from_str)
            .collect()
    }
}

/// The services in the output of `docker compose ps --format json`, which is
/// one JSON object per line from Compose 2.21 and one array before that.
fn parse_services(text: &str) -> Result<Vec<StackService>, DriverError> {
    let unreadable = |error: serde_json::Error| DriverError::Unreadable {
        reason: format!("cannot read the output of `docker compose ps`: {error}"),
    };
    Ok(containers(text)
        .map_err(unreadable)?
        .into_iter()
        .map(|container| {
            let mut addresses: Vec<String> = Vec::new();
            for publisher in container.publishers.unwrap_or_default() {
                if publisher.published_port == 0 {
                    continue;
                }
                let host = match publisher.url.as_str() {
                    "" | "0.0.0.0" | "::" => "localhost",
                    other => other,
                };
                let address = format!("{host}:{}", publisher.published_port);
                if !addresses.contains(&address) {
                    addresses.push(address);
                }
            }
            StackService {
                name: container.service,
                state: container.state,
                health: Some(container.health).filter(|health| !health.is_empty()),
                addresses,
            }
        })
        .collect())
}

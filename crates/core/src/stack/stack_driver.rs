//! What the core needs from whatever runs a stack.
//!
//! The core decides the names, the order, and the ports; the driver, which
//! `urepo-ext` implements for Docker Compose, turns each decision into
//! processes. The stacks one command covers are one [`StackSpec`]: every
//! stack of a worktree belongs to one compose project, and one call reads all
//! their files.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::Serialize;
use thiserror::Error;
use urepo_sys::{BoxFuture, Chunk, Exit, Sys};

use crate::model::ProjectName;

/// The stacks of some projects, with everything the core computed for them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StackSpec {
    /// The projects whose stacks these are, each after the projects it
    /// requires.
    pub projects: Vec<ProjectName>,
    /// The worktree's compose project, which keeps its containers and
    /// volumes apart from every other worktree's.
    pub name: String,
    /// The workspace root, where compose starts.
    pub folder: PathBuf,
    /// The absolute paths of the compose files of every stack, each once, in
    /// the order compose reads them.
    pub files: Vec<PathBuf>,
    /// The profiles of every stack, each once.
    pub profiles: Vec<String>,
    /// Whether starting the stacks builds their images first.
    pub build: bool,
    /// The `UREPO_PORT_` variables of the worktree, which the compose file
    /// publishes ports with.
    pub variables: BTreeMap<String, String>,
}

/// Whether stopping a stack deletes its data.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Volumes {
    /// Stop the services and keep the volumes.
    Keep,
    /// Delete the volumes too. The caller has asked the person to confirm
    /// before passing this.
    DeleteConfirmed,
}

/// A step of the stacks that the driver can describe before it runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StackAction {
    /// Start the services and wait until they are healthy.
    Up,
    /// Stop the services.
    Down(Volumes),
    /// Follow the output of the services.
    Follow,
}

/// Why the driver could not do what it was asked.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum DriverError {
    /// The world refused, such as a program that is not installed.
    #[error(transparent)]
    World(#[from] urepo_sys::Error),
    /// A command ended without success.
    #[error("`{command}` {}{}", Exit { status: *status }, shown(output))]
    Exited {
        /// The command, as the driver ran it.
        command: String,
        /// Its exit status, or `None` when a signal ended it.
        status: Option<i32>,
        /// What it printed, in the order it printed it.
        output: String,
    },
    /// The driver ran, and its answer cannot be read.
    #[error("{reason}")]
    Unreadable {
        /// What is wrong with the answer.
        reason: String,
    },
}

/// One service of a running stack.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StackService {
    /// The service's name in the compose file.
    pub name: String,
    /// Its state, such as `running`.
    pub state: String,
    /// Its health, when it has a health check.
    pub health: Option<String>,
    /// The host addresses it publishes, such as `localhost:20003`.
    pub addresses: Vec<String>,
}

/// Where the output of followed stacks goes. The command implements it.
pub trait StackObserver: Send + Sync {
    /// Some output of the stacks, each line prefixed by its service.
    fn output(&self, chunk: Chunk);
}

/// Drives the stacks of one machine.
///
/// The core holds it as `&dyn StackDriver`. Every method that runs something
/// uses the same command that [`StackDriver::command`] describes for it, so
/// a dry run lists what a real run would start.
pub trait StackDriver: Send + Sync {
    /// The command that does `action`, as its program followed by its
    /// arguments.
    fn command(&self, stack: &StackSpec, action: StackAction) -> Vec<String>;

    /// Starts the stacks and returns once their services are healthy.
    fn up<'call>(
        &'call self,
        sys: &'call dyn Sys,
        stack: &'call StackSpec,
    ) -> BoxFuture<'call, Result<(), DriverError>>;

    /// Stops the stacks.
    fn down<'call>(
        &'call self,
        sys: &'call dyn Sys,
        stack: &'call StackSpec,
        volumes: Volumes,
    ) -> BoxFuture<'call, Result<(), DriverError>>;

    /// The running services of the stacks.
    fn services<'call>(
        &'call self,
        sys: &'call dyn Sys,
        stack: &'call StackSpec,
    ) -> BoxFuture<'call, Result<Vec<StackService>, DriverError>>;

    /// Passes the output of the stacks to `sink` until it ends, or until the
    /// caller drops the future.
    fn follow<'call>(
        &'call self,
        sys: &'call dyn Sys,
        stack: &'call StackSpec,
        sink: &'call (dyn Fn(Chunk) + Send + Sync),
    ) -> BoxFuture<'call, Result<(), DriverError>>;
}

/// What a command printed, set after its ending, or nothing.
fn shown(output: &str) -> String {
    let output = output.trim();
    if output.is_empty() {
        String::new()
    } else {
        format!(": {output}")
    }
}

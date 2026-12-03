//! What the core needs from whatever runs a stack.
//!
//! The core decides the names, the order, and the ports; the driver, which
//! `urepo-ext` implements for Docker Compose, turns each decision into
//! processes. Each project's stack is one [`StackSpec`].

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::Serialize;
use thiserror::Error;
use urepo_sys::{BoxFuture, Chunk, Exit, Sys};

use crate::model::ProjectName;

/// One project's stack, with everything the core computed for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StackSpec {
    /// The project that owns the stack.
    pub project: ProjectName,
    /// The name of the compose project, which keeps its containers and
    /// volumes apart from every other worktree's.
    pub name: String,
    /// The name of the network that every stack of the worktree joins.
    pub network: String,
    /// The absolute folder of the project, where compose starts.
    pub folder: PathBuf,
    /// The absolute paths of the compose files, in the order compose reads
    /// them: the stack's own, then compose's override file beside the first.
    pub files: Vec<PathBuf>,
    /// The profiles the project owns in a shared file.
    pub profiles: Vec<String>,
    /// Whether starting the stack builds its images first.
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

/// A step of a stack that the driver can describe before it runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StackAction {
    /// Look for the worktree's network, which succeeds when it exists.
    FindNetwork,
    /// Create the worktree's network, which runs only when it is missing.
    Network,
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
    /// Some output of the stack of `project`.
    fn output(&self, project: &ProjectName, chunk: Chunk);
}

/// Drives the stacks of one machine, one compose project at a time.
///
/// The core holds it as `&dyn StackDriver`. Every method that runs something
/// uses the same command that [`StackDriver::command`] describes for it, so
/// a dry run lists what a real run would start.
pub trait StackDriver: Send + Sync {
    /// The command that does `action`, as its program followed by its
    /// arguments.
    fn command(&self, stack: &StackSpec, action: StackAction) -> Vec<String>;

    /// Creates the worktree's network unless it exists.
    fn network<'call>(
        &'call self,
        sys: &'call dyn Sys,
        stack: &'call StackSpec,
    ) -> BoxFuture<'call, Result<(), DriverError>>;

    /// Starts the stack and returns once its services are healthy.
    fn up<'call>(
        &'call self,
        sys: &'call dyn Sys,
        stack: &'call StackSpec,
    ) -> BoxFuture<'call, Result<(), DriverError>>;

    /// Stops the stack.
    fn down<'call>(
        &'call self,
        sys: &'call dyn Sys,
        stack: &'call StackSpec,
        volumes: Volumes,
    ) -> BoxFuture<'call, Result<(), DriverError>>;

    /// The running services of the stack.
    fn services<'call>(
        &'call self,
        sys: &'call dyn Sys,
        stack: &'call StackSpec,
    ) -> BoxFuture<'call, Result<Vec<StackService>, DriverError>>;

    /// Passes the output of the stack to `sink` until it ends, or until the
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

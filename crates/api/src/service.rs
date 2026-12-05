//! The Service primitive, the Services extension point, and the seam between
//! `service/` and the folders that start a task.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use urepo_sys::{BoxFuture, Sys};

use crate::error::ExtensionError;
use crate::project::Project;

/// Something that a project needs running on your machine, such as a
/// database.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Service {
    /// The name that the Compose file gives it, such as `db`.
    pub name: String,
}

/// An extension that starts and stops local services, such as
/// `urepo-services-compose`.
pub trait Services: Send + Sync {
    /// The name of the extension, such as `compose`.
    fn name(&self) -> &str;

    /// `up`: start the services of the projects, and wait until they are
    /// ready.
    fn up<'a>(
        &'a self,
        _sys: &'a dyn Sys,
        _question: &'a ServicesQuestion,
    ) -> BoxFuture<'a, Result<ServicesAnswer, ExtensionError>> {
        ExtensionError::later("urepo up")
    }

    /// `down`: stop the services of this worktree.
    fn down<'a>(
        &'a self,
        _sys: &'a dyn Sys,
        _question: &'a ServicesQuestion,
    ) -> BoxFuture<'a, Result<ServicesAnswer, ExtensionError>> {
        ExtensionError::later("urepo down")
    }

    /// `status`: whether each service of the projects is up, and where.
    fn status<'a>(
        &'a self,
        _sys: &'a dyn Sys,
        _question: &'a ServicesQuestion,
    ) -> BoxFuture<'a, Result<ServicesAnswer, ExtensionError>> {
        ExtensionError::later("the state of local services")
    }
}

/// The question `up`, `down`, or `status`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServicesQuestion {
    /// The root of the worktree.
    pub root: PathBuf,
    /// What names the containers and volumes of this worktree, so two
    /// worktrees never share one.
    pub worktree: String,
    /// The services of each project, in the order that they start.
    pub projects: Vec<ServicesOf>,
}

/// The services of one project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServicesOf {
    /// The name of the project.
    pub project: String,
    /// The folder of the project, from the root.
    pub path: String,
    /// The Compose file, from the folder of the project.
    pub compose: String,
    /// The ports of this worktree.
    pub ports: Vec<Port>,
}

/// The answer to `up`, `down`, and `status`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServicesAnswer {
    /// Each service, in the order of the question.
    pub services: Vec<ServiceState>,
}

/// One service of one project, and where it is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceState {
    /// The name of the project.
    pub project: String,
    /// The service.
    pub service: Service,
    /// Where it answers, such as `localhost:20418`, or `None` when it has no
    /// port.
    pub address: Option<String>,
    /// Whether it is up.
    pub state: ServiceStatus,
}

/// Whether a service is up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceStatus {
    /// It runs and is ready.
    Ready,
    /// It runs and is not ready yet.
    Starting,
    /// It does not run.
    Down,
}

/// The host port of one name of `ports`, in one worktree.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Port {
    /// The name of the project.
    pub project: String,
    /// The name in `ports`, such as `db`.
    pub name: String,
    /// The port on the host.
    pub port: u16,
}

/// The ports of one worktree.
pub trait Ports: Send + Sync {
    /// The host port of each name in `ports` of each of `projects`, for
    /// this worktree. A worktree keeps its ports until it is gone.
    fn ports<'a>(
        &'a self,
        projects: &'a [Project],
    ) -> BoxFuture<'a, Result<Vec<Port>, ExtensionError>>;
}

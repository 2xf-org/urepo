//! The Services extension point, and the seam between `service/` and the
//! folders that start a task.

use std::fmt::{self, Display};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use urepo_sys::{BoxFuture, Child, Sys};

use crate::{ExtensionError, Project};

/// An extension that starts and stops local services, such as
/// `urepo-services-compose`. A method that an extension does not answer is
/// not built in it.
///
/// All the services of one worktree belong to one group, which
/// [`ServicesQuestion::worktree`] names. So two worktrees run the same
/// services side by side.
pub trait Services: Send + Sync {
    /// The name of the extension, such as `compose`.
    fn name(&self) -> &str;

    /// `up`: start the services of the files of `question`, and wait until
    /// they are ready.
    fn up<'a>(
        &'a self,
        _sys: &'a dyn Sys,
        _question: &'a ServicesQuestion,
    ) -> BoxFuture<'a, Result<(), ExtensionError>> {
        ExtensionError::later("urepo up")
    }

    /// `down`: stop every service of the worktree.
    fn down<'a>(
        &'a self,
        _sys: &'a dyn Sys,
        _question: &'a ServicesQuestion,
    ) -> BoxFuture<'a, Result<(), ExtensionError>> {
        ExtensionError::later("urepo down")
    }

    /// `status`: the state of each service of the files of `question`, with
    /// the host port where it answers.
    fn status<'a>(
        &'a self,
        _sys: &'a dyn Sys,
        _question: &'a ServicesQuestion,
    ) -> BoxFuture<'a, Result<Vec<ServiceStatus>, ExtensionError>> {
        ExtensionError::later("the state of local services")
    }

    /// Starts to follow the logs of the services of the files of
    /// `question`. The process writes them until it is stopped.
    ///
    /// # Errors
    ///
    /// When the process cannot start.
    fn logs(
        &self,
        _sys: &dyn Sys,
        _question: &ServicesQuestion,
    ) -> Result<Box<dyn Child>, ExtensionError> {
        Err(ExtensionError::not_built("the logs of local services"))
    }
}

/// The question of each method of [`Services`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServicesQuestion {
    /// The root of the repository.
    pub root: PathBuf,
    /// The name of the group of the services of this worktree, such as
    /// `urepo-acme-1a2b3c4d`. It is the same each time, and no other
    /// worktree has it.
    pub worktree: String,
    /// The files that describe the services, from the root, such as
    /// `a/compose.yaml`.
    pub files: Vec<String>,
    /// The ports of the worktree. Each one goes to the services as the
    /// variable of [`Port::variable`].
    pub ports: Vec<Port>,
}

/// One service and its state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceStatus {
    /// The name of the service, such as `db`.
    pub service: String,
    /// The port on the host where it answers, or `None`.
    pub port: Option<u16>,
    /// Its state.
    pub state: ServiceState,
}

/// The state of one service.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ServiceState {
    /// It runs, and passes its health check when it has one.
    Ready,
    /// It runs, and its health check has not passed yet.
    Starting,
    /// It does not run.
    Stopped,
    /// It stopped with an error, or fails its health check.
    Failed,
}

/// The state as `urepo up` shows it, such as `ready`.
impl Display for ServiceState {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Ready => "ready",
            Self::Starting => "starting",
            Self::Stopped => "stopped",
            Self::Failed => "failed",
        })
    }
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

impl Port {
    /// The variable that gives the port to the services and to each task:
    /// `UREPO_PORT_`, the project, `_`, and the name, in upper case, with
    /// `_` for each character that is not a letter or a digit. The name `db`
    /// of `a` gives `UREPO_PORT_A_DB`.
    #[must_use]
    pub fn variable(&self) -> String {
        format!("UREPO_PORT_{}_{}", self.project, self.name)
            .chars()
            .map(|character| {
                if character.is_ascii_alphanumeric() {
                    character.to_ascii_uppercase()
                } else {
                    '_'
                }
            })
            .collect()
    }
}

/// The ports of one worktree.
pub trait Ports: Send + Sync {
    /// The host port of each name in `ports` of each of `projects`, for
    /// this worktree. A worktree keeps its ports until it is gone.
    fn ports<'a>(
        &'a self,
        projects: &'a [Project],
    ) -> BoxFuture<'a, Result<Vec<Port>, ExtensionError>>;

    /// Starts the services of the project `project` and of the projects
    /// that it runs with, and waits until they are ready, before a task
    /// with `services = true`.
    fn up<'a>(&'a self, _project: &'a str) -> BoxFuture<'a, Result<(), ExtensionError>> {
        ExtensionError::later("services = true on a task")
    }

    /// Stops every service of the worktree, after a task with
    /// `services = true` in CI.
    fn down(&self) -> BoxFuture<'_, Result<(), ExtensionError>> {
        ExtensionError::later("services = true on a task")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_variable_is_the_project_and_the_name_in_upper_case() {
        let port = |project: &str, name: &str| Port {
            project: project.to_owned(),
            name: name.to_owned(),
            port: 20_000,
        };
        assert_eq!(port("a", "db").variable(), "UREPO_PORT_A_DB");
        assert_eq!(
            port("service/web", "api-v2").variable(),
            "UREPO_PORT_SERVICE_WEB_API_V2"
        );
    }

    #[test]
    fn a_state_reads_as_one_word() {
        assert_eq!(ServiceState::Ready.to_string(), "ready");
        assert_eq!(
            serde_json::to_string(&ServiceState::Stopped).ok(),
            Some("\"stopped\"".to_owned())
        );
    }
}

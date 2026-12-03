//! Addresses of tasks and releases, and the references `after` holds.

use std::fmt::{self, Display};
use std::str::FromStr;

use crate::model::names::name::{EnvironmentName, NameError, ProjectName, TaskName};
use crate::model::text::text_serde;

/// A task of a project, written `project:task`, such as `hub/api:test`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TaskAddress {
    /// The project that owns the task.
    pub project: ProjectName,
    /// The task's name in that project.
    pub task: TaskName,
}

impl FromStr for TaskAddress {
    type Err = NameError;

    fn from_str(text: &str) -> Result<Self, NameError> {
        let Some((project, task)) = text.split_once(':') else {
            return Err(NameError::new(
                text,
                "task address",
                "it has the form `project:task`",
            ));
        };
        Ok(Self {
            project: project
                .parse()
                .map_err(|error| within(error, text, "task address"))?,
            task: task
                .parse()
                .map_err(|error| within(error, text, "task address"))?,
        })
    }
}

impl Display for TaskAddress {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}:{}", self.project, self.task)
    }
}

/// A project in an environment, written `project@environment`, such as
/// `hub@prod`. An instance is chosen with `--instance`, not in the address.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ReleaseAddress {
    /// The project released.
    pub project: ProjectName,
    /// The environment it is released to.
    pub environment: EnvironmentName,
}

impl ReleaseAddress {
    /// The variable that names the project being released to the tasks of
    /// `before` and `finally`.
    pub const PROJECT: &'static str = "UREPO_RELEASE_PROJECT";
    /// The variable that names the environment it is released to.
    pub const ENVIRONMENT: &'static str = "UREPO_RELEASE_ENVIRONMENT";
    /// The variable that holds the commit being released.
    pub const COMMIT: &'static str = "UREPO_RELEASE_COMMIT";
    /// The variable that holds the commit live before the release, empty
    /// when none is.
    pub const FROM: &'static str = "UREPO_RELEASE_FROM";
}

impl FromStr for ReleaseAddress {
    type Err = NameError;

    fn from_str(text: &str) -> Result<Self, NameError> {
        let Some((project, environment)) = text.split_once('@') else {
            return Err(NameError::new(
                text,
                "release address",
                "it has the form `project@environment`",
            ));
        };
        Ok(Self {
            project: project
                .parse()
                .map_err(|error| within(error, text, "release address"))?,
            environment: environment
                .parse()
                .map_err(|error| within(error, text, "release address"))?,
        })
    }
}

impl Display for ReleaseAddress {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}@{}", self.project, self.environment)
    }
}

/// A task named in `after`, `before` or `finally`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TaskReference {
    /// `build`: the task of that name in the same project.
    Local(TaskName),
    /// `^build`: the task of that name in every project this project depends
    /// on, directly or not, that has one.
    Dependencies(TaskName),
    /// `core:pyext`: one task of one project.
    Address(TaskAddress),
}

impl FromStr for TaskReference {
    type Err = NameError;

    fn from_str(text: &str) -> Result<Self, NameError> {
        let reference = if let Some(task) = text.strip_prefix('^') {
            Self::Dependencies(
                task.parse()
                    .map_err(|error| within(error, text, "task reference"))?,
            )
        } else if text.contains(':') {
            Self::Address(
                text.parse()
                    .map_err(|error| within(error, text, "task reference"))?,
            )
        } else {
            Self::Local(
                text.parse()
                    .map_err(|error| within(error, text, "task reference"))?,
            )
        };
        Ok(reference)
    }
}

impl Display for TaskReference {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Local(task) => write!(formatter, "{task}"),
            Self::Dependencies(task) => write!(formatter, "^{task}"),
            Self::Address(address) => write!(formatter, "{address}"),
        }
    }
}

text_serde!(TaskAddress, ReleaseAddress, TaskReference);

/// Reports a refused part as a refusal of the whole `text`.
fn within(error: NameError, text: &str, what: &'static str) -> NameError {
    NameError::new(text, what, error.reason)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_task_address_splits_at_the_colon() {
        let address: TaskAddress = "hub/api:test".parse().unwrap();
        assert_eq!(address.project.as_str(), "hub/api");
        assert_eq!(address.task.as_str(), "test");
        assert_eq!(address.to_string(), "hub/api:test");
    }

    #[test]
    fn a_task_address_needs_both_parts() {
        for text in ["hub/api", ":test", "hub:", "hub:a:b", "hub:a/b"] {
            assert!(
                text.parse::<TaskAddress>().is_err(),
                "{text:?} was accepted"
            );
        }
    }

    #[test]
    fn a_release_address_splits_at_the_at_sign() {
        let address: ReleaseAddress = "hub@prod".parse().unwrap();
        assert_eq!(address.project.as_str(), "hub");
        assert_eq!(address.environment.as_str(), "prod");
        assert_eq!(address.to_string(), "hub@prod");
        assert!("hub@prod/eu".parse::<ReleaseAddress>().is_err());
        assert!("hub".parse::<ReleaseAddress>().is_err());
    }

    #[test]
    fn a_reference_is_local_upstream_or_an_address() {
        let local: TaskReference = "build".parse().unwrap();
        let upstream: TaskReference = "^build".parse().unwrap();
        let address: TaskReference = "core:pyext".parse().unwrap();
        assert!(matches!(local, TaskReference::Local(_)));
        assert!(matches!(upstream, TaskReference::Dependencies(_)));
        assert!(matches!(address, TaskReference::Address(_)));
        for reference in [local, upstream, address] {
            assert_eq!(
                reference.to_string().parse::<TaskReference>().unwrap(),
                reference
            );
        }
        assert!("^core:pyext".parse::<TaskReference>().is_err());
    }
}

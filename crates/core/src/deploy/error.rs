//! Why a deploy does not happen.

use thiserror::Error;

/// Why a deploy is refused, or cannot happen.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum DeployError {
    /// The words are not `project@environment`.
    #[error("{text} is not a deploy\n  fix: write it as project@environment, such as a@qa")]
    Address {
        /// The text as given.
        text: String,
    },
    /// No project has the name.
    #[error("{project} is not a project\n  fix: urepo list")]
    NoProject {
        /// The name.
        project: String,
    },
    /// No environment has the name.
    #[error("{environment} is not an environment\n  fix: use one of {known}")]
    NoEnvironment {
        /// The name.
        environment: String,
        /// The environments of the file.
        known: String,
    },
    /// The project is not deployed.
    #[error(
        "{project} is not deployed\n  fix: add deploy = \"<extension>\" to [project.{project}] in urepo.toml"
    )]
    NotDeployed {
        /// The project.
        project: String,
    },
    /// No deploy extension has the name.
    #[error(
        "{project} is deployed with {deploy}, and this urepo has no such deploy extension\n  fix: use one of {known}"
    )]
    NoExtension {
        /// The project.
        project: String,
        /// The name that `deploy` gives.
        deploy: String,
        /// The deploy extensions of this urepo.
        known: String,
    },
    /// The environment before runs no build of the project.
    #[error(
        "{project}@{environment} takes the build that {before} runs, and {before} runs no build of {project}\n  fix: urepo deploy {project}@{before}"
    )]
    NothingToTake {
        /// The project.
        project: String,
        /// The environment.
        environment: String,
        /// The environment before it.
        before: String,
    },
    /// A rule of a deploy holds it.
    #[error("{project}@{environment} cannot take {commit}: {rule}\n  fix: {fix}")]
    Refused {
        /// The project.
        project: String,
        /// The environment.
        environment: String,
        /// The commit, short.
        commit: String,
        /// The rule that holds it.
        rule: String,
        /// What corrects it.
        fix: String,
    },
    /// The kept files of the build are not on this machine.
    #[error(
        "the build of {project} at {commit} is not in the cache of this machine\n  fix: urepo deploy {project}@{first} on this machine, at a newer commit"
    )]
    NoBuild {
        /// The project.
        project: String,
        /// The commit, short.
        commit: String,
        /// The first environment.
        first: String,
    },
    /// The deploy extension, the forge, git, or a task failed.
    #[error("{0}")]
    Failed(String),
    /// The repository sets something that this urepo does not run.
    #[error(
        "{what} is not built yet in this urepo\n  fix: remove {what}, or use a urepo that runs it"
    )]
    Unsupported {
        /// What the repository sets, such as `environment.prod.approve`.
        what: String,
    },
}

impl From<urepo_api::ExtensionError> for DeployError {
    fn from(error: urepo_api::ExtensionError) -> Self {
        Self::Failed(error.message)
    }
}

impl From<urepo_api::HistoryError> for DeployError {
    fn from(error: urepo_api::HistoryError) -> Self {
        Self::Failed(error.message)
    }
}

impl From<urepo_sys::Error> for DeployError {
    fn from(error: urepo_sys::Error) -> Self {
        Self::Failed(error.to_string())
    }
}

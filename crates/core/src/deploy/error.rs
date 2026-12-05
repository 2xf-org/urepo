//! Why a deploy does not happen.

use thiserror::Error;
use urepo_api::{ExtensionError, HistoryError};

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
        /// The name as given.
        project: String,
    },
    /// No environment has the name.
    #[error("{environment} is not an environment\n  fix: use one of {known}")]
    NoEnvironment {
        /// The name as given.
        environment: String,
        /// The environments of the file.
        known: String,
    },
    /// The project is not deployed.
    #[error(
        "{project} is not deployed\n  fix: add deploy = \"<extension>\" to [project.{project}] in urepo.toml"
    )]
    NotDeployed {
        /// The name of the project.
        project: String,
    },
    /// No deploy extension has the name.
    #[error(
        "{project} is deployed with {deploy}, and this urepo has no such deploy extension\n  fix: use one of {known}"
    )]
    NoExtension {
        /// The name of the project.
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
        /// The name of the project.
        project: String,
        /// The name of the environment.
        environment: String,
        /// The environment before it.
        before: String,
    },
    /// No commit of `main` changes the project.
    #[error(
        "no commit of main changes {project}, so {project}@{environment} has nothing to take\n  fix: commit the files of {project} to main"
    )]
    NoChange {
        /// The name of the project.
        project: String,
        /// The name of the first environment, which takes each merge.
        environment: String,
    },
    /// A rule of a deploy holds it.
    #[error("{project}@{environment} cannot take {commit}: {rule}\n  fix: {fix}")]
    Refused {
        /// The name of the project.
        project: String,
        /// The name of the environment.
        environment: String,
        /// The commit, short.
        commit: String,
        /// The rule that holds it.
        rule: String,
        /// What corrects it.
        fix: String,
    },
    /// The folder holds another commit than the one that the build is of.
    #[error(
        "the folder holds {checkout}, and the build of {project} must be made from {commit}, the commit that it deploys\n  fix: git checkout {commit}"
    )]
    Checkout {
        /// The name of the project.
        project: String,
        /// The commit of the folder, short.
        checkout: String,
        /// The commit to build, short.
        commit: String,
    },
    /// The build that the environment before runs is of another commit.
    #[error(
        "the build of {project} that the record names is of {built}, and the deploy is of {commit}\n  fix: urepo deploy {project}@{first}"
    )]
    BuildCommit {
        /// The name of the project.
        project: String,
        /// The commit of the build, short.
        built: String,
        /// The commit of the deploy, short.
        commit: String,
        /// The name of the first environment, which takes each merge.
        first: String,
    },
    /// A deploy extension made a build that holds nothing.
    #[error(
        "the {deploy} build of {project} keeps no files and pushed no image\n  fix: make the build task of {project} write the files that {deploy} deploys"
    )]
    EmptyBuild {
        /// The name of the project.
        project: String,
        /// The name that `deploy` gives the deploy extension.
        deploy: String,
    },
    /// A build names files that are not there, or that are not those of the
    /// build.
    #[error(
        "the files of the build of {project} at {commit} are not on this machine, or are not the files of that build: urepo keeps the files of a build only on the machine that made it\n  fix: run each deploy job on one machine that keeps ~/.urepo/cache, with runner in [check] of urepo.toml"
    )]
    NoBuild {
        /// The name of the project.
        project: String,
        /// The commit, short.
        commit: String,
    },
    /// An older deploy of the project to the environment runs for too long.
    #[error(
        "{project}@{environment} waited {minutes} minutes for the deploy before it to end\n  fix: wait until the deploy before it ends, then urepo deploy {project}@{environment}"
    )]
    Busy {
        /// The name of the project.
        project: String,
        /// The name of the environment.
        environment: String,
        /// How long it waited.
        minutes: u64,
    },
    /// The record of the forge lost the deploy that urepo added.
    #[error(
        "the record of {project}@{environment} does not hold the deploy that urepo added\n  fix: urepo deploy {project}@{environment} again"
    )]
    Lost {
        /// The name of the project.
        project: String,
        /// The name of the environment.
        environment: String,
    },
    /// The build of the project failed.
    #[error("the build of {project} failed: {source}")]
    Build {
        /// The name of the project.
        project: String,
        /// What the deploy extension reported.
        source: ExtensionError,
    },
    /// The deploy extension did not make the environment run the build, or
    /// its `verify` failed.
    #[error("{project}@{environment} failed: {source}")]
    Run {
        /// The name of the project.
        project: String,
        /// The name of the environment.
        environment: String,
        /// What the deploy extension reported.
        source: ExtensionError,
    },
    /// The forge did not answer.
    #[error("{0}")]
    Forge(#[from] ExtensionError),
    /// Git did not answer.
    #[error("{0}")]
    History(#[from] HistoryError),
    /// A file of the cache cannot be read or written.
    #[error("{0}")]
    Machine(#[from] urepo_sys::Error),
    /// The repository sets something that this urepo does not run.
    #[error(
        "{what} is not built yet in this urepo\n  fix: remove {what}, or use a urepo that runs it"
    )]
    Unsupported {
        /// What the repository sets, such as `environment.prod.approve`.
        what: String,
    },
}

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
    #[error("{environment} is not an environment\n  fix: {known}")]
    NoEnvironment {
        /// The name as given.
        environment: String,
        /// What corrects it: the environments of the file, or the line that
        /// adds them.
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
        "{project}@{environment} cannot take a build: {before} runs no build of {project}\n  fix: urepo deploy {project}@{before}, and wait for that deploy"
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
    /// The check of the commit on `main` left no marks yet: it runs, or it
    /// did not run.
    #[error(
        "{project}@{environment} cannot take {commit}: the check of {commit} on main has not passed yet\n  fix: wait for the check of {commit} on main, or run it again"
    )]
    Unchecked {
        /// The name of the project.
        project: String,
        /// The name of the environment.
        environment: String,
        /// The commit, short.
        commit: String,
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
        "the build of {project} is of {built}, and the deploy is of {commit}\n  fix: urepo deploy {project}@{first}"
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
    /// The person who approves is not one that `approve` names.
    #[error(
        "{person} cannot approve a deploy to {environment}\n  fix: ask {people} to run urepo deploy {project}@{environment} --approve"
    )]
    Approver {
        /// The login of the person who approves.
        person: String,
        /// The name of the project.
        project: String,
        /// The name of the environment.
        environment: String,
        /// The people that `approve` names, joined with `or`.
        people: String,
    },
    /// `--approve` names an environment that needs no approval.
    #[error(
        "{environment} needs no approval, because [environment.{environment}] names no one in approve\n  fix: urepo deploy {project}@{environment}"
    )]
    NoApproval {
        /// The name of the project.
        project: String,
        /// The name of the environment.
        environment: String,
    },
    /// The first digits of a commit name no commit that urepo can see.
    #[error(
        "{commit} names no commit that {project}@{environment} or the environment before it ran\n  fix: give the whole commit, as git rev-parse {commit} prints it"
    )]
    WholeCommit {
        /// The name of the project.
        project: String,
        /// The name of the environment.
        environment: String,
        /// The digits as given.
        commit: String,
    },
    /// The forge, a deploy extension, or a part of the core did not answer,
    /// or answered that it is not built yet.
    #[error("{0}")]
    Part(#[from] ExtensionError),
    /// Git did not answer.
    #[error("{0}")]
    History(#[from] HistoryError),
}

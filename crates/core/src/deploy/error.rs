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
    /// The build that the environment before runs is on no machine and in
    /// no bucket that urepo can reach.
    #[error(
        "{project}@{environment} cannot take {commit}: the build of {project} that {before} runs is gone\n  fix: {fix}"
    )]
    Gone {
        /// The name of the project.
        project: String,
        /// The name of the environment.
        environment: String,
        /// The commit of the build, short.
        commit: String,
        /// The environment before it.
        before: String,
        /// What corrects it.
        fix: String,
    },
    /// The environment runs what the one before it runs, and the newest
    /// deploy to the one before failed.
    #[error(
        "{project}@{environment} runs {commit}, which {before} runs, and the newest deploy of {project} to {before} failed\n  fix: correct {project}, and merge the fix"
    )]
    BeforeFailed {
        /// The name of the project.
        project: String,
        /// The name of the environment.
        environment: String,
        /// The commit that both run, short.
        commit: String,
        /// The environment before it.
        before: String,
    },
    /// The digits of `--commit` name no commit of the repository.
    #[error(
        "{commit} names no commit of this repository\n  fix: git fetch origin main, and give a commit of main"
    )]
    NoCommit {
        /// The digits as given.
        commit: String,
    },
    /// The digits of `--commit` name more than one commit.
    #[error(
        "{commit} names more than one commit: {found}\n  fix: give more digits, such as {first}"
    )]
    Ambiguous {
        /// The digits as given.
        commit: String,
        /// The whole commits that they name, joined with commas.
        found: String,
        /// The first of them, whole.
        first: String,
    },
    /// The forge says that an environment runs a commit that `main` of this
    /// clone does not hold.
    #[error(
        "{environment} runs {commit} of {project}, and main of this clone does not hold {commit}\n  fix: git fetch origin main"
    )]
    Behind {
        /// The name of the project.
        project: String,
        /// The name of the environment.
        environment: String,
        /// The commit, short.
        commit: String,
    },
    /// `--commit` with `all`, outside the deploy job.
    #[error(
        "all@{environment} takes no --commit: urepo chooses the commit of each project\n  fix: urepo deploy all@{environment}"
    )]
    AllCommit {
        /// The name of the environment.
        environment: String,
    },
    /// `--force` with no reason.
    #[error(
        "--force needs a reason, which the record keeps\n  fix: urepo deploy {address} --force \"the reason\""
    )]
    NoReason {
        /// The deploy, such as `c@prod`.
        address: String,
    },
    /// The forge, a deploy extension, or a part of the core did not answer,
    /// or answered that it is not built yet.
    #[error("{0}")]
    Part(#[from] ExtensionError),
    /// Git did not answer.
    #[error("{0}")]
    History(#[from] HistoryError),
}

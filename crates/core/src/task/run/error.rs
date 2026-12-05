//! Why tasks cannot run.

use thiserror::Error;

/// Why tasks cannot be chosen, ordered, or run.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum TaskError {
    /// A word names both a project and a task.
    #[error(
        "{word} is a project and a task. Which one?\n  urepo run {word}:   every check task of the project {word}\n  urepo run :{word}   the task {word} in every project"
    )]
    Ambiguous {
        /// The word as given.
        word: String,
    },
    /// A word names no project and no task.
    #[error("{word} is not a project or a task\n  fix: {fix}")]
    Unknown {
        /// The word as given.
        word: String,
        /// The close names to run, or `urepo list`.
        fix: String,
    },
    /// A name before a colon names no project.
    #[error("{project} is not a project\n  fix: {fix}")]
    NoProject {
        /// The name as given.
        project: String,
        /// The close names to run, or `urepo list`.
        fix: String,
    },
    /// A project has no task of that name.
    #[error("{project} has no task {task}\n  fix: {fix}")]
    NoTask {
        /// The name of the project.
        project: String,
        /// The name of the task.
        task: String,
        /// The close names to run, or `urepo list <project>`.
        fix: String,
    },
    /// An `after` names a task that does not exist.
    #[error(
        "{task} waits for {after}, and {missing}\n  fix: write after = [{rest}] in [{table}] of urepo.toml"
    )]
    After {
        /// The task.
        task: String,
        /// The word of `after`.
        after: String,
        /// What is not there, such as `q is not a project`.
        missing: String,
        /// The table of the task in the file, such as `project.a.task.test`.
        table: String,
        /// The other words of its `after`, each quoted.
        rest: String,
    },
    /// Tasks wait for each other in a circle of their `after`.
    #[error(
        "{tasks} wait for each other\n  fix: remove one of them from the after of another in urepo.toml"
    )]
    Circle {
        /// The tasks of the circle, such as `a:build, b:build`.
        tasks: String,
    },
    /// Tasks wait for each other through `^`, because their projects need
    /// each other in a circle.
    #[error(
        "{tasks} wait for each other, because {links}\n  fix: write without = [\"{needed}\"] in [project.{project}] of urepo.toml, or remove the link from the manifest of {project}"
    )]
    LinkCircle {
        /// The tasks of the circle, such as `a:test, d:test`.
        tasks: String,
        /// The links, such as `a needs d, d needs a`.
        links: String,
        /// The project of the first link.
        project: String,
        /// The project that it needs.
        needed: String,
    },
    /// A task with `shards` cannot split, as the language of its project
    /// says. It never runs all of its tests in one shard.
    #[error(
        "{task} has shards = {shards}, and {reason}\n  fix: {fix}, or remove shards from [{table}]"
    )]
    CannotSplit {
        /// The task.
        task: String,
        /// How many shards it has.
        shards: u32,
        /// Why it cannot split.
        reason: String,
        /// What makes it split.
        fix: String,
        /// The table of the task in the file, such as `project.a.task.test`.
        table: String,
    },
    /// `UREPO_SHARD` is not a shard.
    #[error("{0}")]
    Shard(#[from] urepo_api::ShardError),
    /// A part of the core that the run asks did not answer, such as the
    /// pinned tools or the files of the checkout.
    #[error("{0}")]
    Part(#[from] urepo_api::ExtensionError),
    /// The files of the checkout cannot be listed.
    #[error("{0}")]
    History(#[from] urepo_api::HistoryError),
    /// A file of the repository or of the cache cannot be read or written.
    #[error(
        "{0}\n  fix: give urepo the right to read and write that path, then run the command again"
    )]
    Machine(#[from] urepo_sys::Error),
    /// Something outside asked the run to stop. Each task that ran was
    /// stopped with its processes, and no result of it is kept.
    #[error(
        "the run stopped at {0}, and no task that it stopped is cached\n  fix: run the command again"
    )]
    Stopped(urepo_sys::Signal),
}

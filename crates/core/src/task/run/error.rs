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
    /// Tasks wait for each other in a circle.
    #[error("{tasks} wait for each other\n  fix: remove one of them from the after of another")]
    Circle {
        /// The tasks of the circle, such as `a:build, b:build`.
        tasks: String,
    },
    /// A task sets a key that this urepo does not run yet.
    #[error(
        "{task} sets {key}, which is not built yet in this urepo\n  fix: remove {key} from {task} in urepo.toml, or use a urepo that runs it"
    )]
    NotBuilt {
        /// The task.
        task: String,
        /// The key, such as `shards`.
        key: String,
    },
    /// An option of `urepo run` that this urepo does not run yet.
    #[error("urepo run {option} is not built yet in this urepo\n  fix: urepo run without {option}")]
    Option {
        /// The option, such as `--watch`.
        option: String,
    },
    /// An output of a task is not a path below the folder of its project.
    #[error(
        "{task} writes {output}, which is not below the folder of its project\n  fix: write outputs of {task} as paths in the folder of its project, such as dist"
    )]
    Output {
        /// The task.
        task: String,
        /// The output as the task gives it.
        output: String,
    },
    /// A part of the core that the run asks did not answer, such as the key
    /// of a task or the pinned tools.
    #[error("{0}")]
    Part(#[from] urepo_api::ExtensionError),
    /// A file of the repository or of the cache cannot be read or written.
    #[error("{0}")]
    Machine(#[from] urepo_sys::Error),
}

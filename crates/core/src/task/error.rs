//! Why tasks cannot run.

use thiserror::Error;

/// Why tasks cannot be chosen, ordered, or run.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum TaskError {
    /// A word names both a project and a task.
    #[error(
        "{word} is a project and a task. Which one?\n  urepo run {word}:    every check task of the project {word}\n  urepo run :{word}    the task {word} in every project"
    )]
    Ambiguous {
        /// The word.
        word: String,
    },
    /// A word names no project and no task.
    #[error("{word} is not a project or a task\n  fix: urepo list")]
    Unknown {
        /// The word.
        word: String,
    },
    /// A project has no task of that name.
    #[error("{project} has no task {task}\n  fix: urepo list {project}")]
    NoTask {
        /// The project.
        project: String,
        /// The task.
        task: String,
    },
    /// Tasks wait for each other in a circle.
    #[error("{tasks} wait for each other\n  fix: remove one of them from the after of another")]
    Circle {
        /// The tasks of the circle, such as `a:build, b:build`.
        tasks: String,
    },
    /// The repository sets something that this urepo does not run.
    #[error(
        "{what} is not built yet in this urepo\n  fix: remove {what}, or use a urepo that runs it"
    )]
    Unsupported {
        /// What the repository sets, such as `project.a.task.test.shards`.
        what: String,
    },
    /// A file, the cache, or a process refused.
    #[error("{0}")]
    Machine(String),
}

impl From<urepo_sys::Error> for TaskError {
    fn from(error: urepo_sys::Error) -> Self {
        Self::Machine(error.to_string())
    }
}

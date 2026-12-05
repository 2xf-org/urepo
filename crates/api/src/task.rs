//! The Task primitive.

use std::fmt::{self, Display};
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// A command of a project.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Task {
    /// The name, such as `test`.
    pub name: String,
    /// The commands, which run one after another in the folder of the
    /// project.
    pub run: Vec<String>,
    /// The tasks that finish first: `build` in the same project, `^build`
    /// in each project that it needs, or `d:build`.
    pub after: Vec<String>,
    /// The files that the task writes, as paths from the folder of the
    /// project. urepo keeps them and puts them back.
    pub outputs: Vec<String>,
    /// The variables of the shell that the task gets, and whose values are
    /// part of what it reads.
    pub env: Vec<String>,
    /// The variables of the shell that the task gets, and whose values are
    /// not part of what it reads.
    pub secrets: Vec<String>,
    /// Where the task comes from: a file, such as `c/package.json`, or a
    /// language, such as `python`.
    pub from: String,
    /// The tools that the task reads, by name: the ones that its language
    /// names, or every tool of its project when the file gives its command.
    pub tools: Vec<String>,
    /// The keys that the file sets for the task and that this urepo cannot
    /// run, such as `project.a.task.test.shards`.
    pub unsupported: Vec<String>,
}

/// The name of a task of one project, written `project:task`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct TaskName {
    /// The name of the project.
    pub project: String,
    /// The name of the task in the project.
    pub task: String,
}

/// Text that is not `project:task`.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("{text:?} is not a task: write it as project:task, such as a:test")]
pub struct TaskNameError {
    /// The text as given.
    pub text: String,
}

impl TaskName {
    /// The task `task` of `project`.
    #[must_use]
    pub fn new(project: impl Into<String>, task: impl Into<String>) -> Self {
        Self {
            project: project.into(),
            task: task.into(),
        }
    }
}

impl Display for TaskName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}:{}", self.project, self.task)
    }
}

impl FromStr for TaskName {
    type Err = TaskNameError;

    fn from_str(text: &str) -> Result<Self, TaskNameError> {
        match text.split_once(':') {
            Some((project, task))
                if !project.is_empty() && !task.is_empty() && !task.contains(':') =>
            {
                Ok(Self::new(project, task))
            }
            _ => Err(TaskNameError {
                text: text.to_owned(),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_task_name_reads_and_prints_as_project_colon_task() {
        let name: TaskName = "a:test".parse().unwrap();
        assert_eq!(name, TaskName::new("a", "test"));
        assert_eq!(name.to_string(), "a:test");
    }

    #[test]
    fn a_task_name_needs_both_halves() {
        for text in ["a", "a:", ":test", "a:b:c"] {
            assert!(text.parse::<TaskName>().is_err(), "{text:?} was accepted");
        }
    }
}

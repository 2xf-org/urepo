//! The commands that one stack's step runs, which the views of `up` and
//! `down` list.

use serde::Serialize;

use crate::model::ProjectName;

/// What a command did to one stack, or would do in a dry run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StackCommands {
    /// The project that owns the stack.
    pub project: ProjectName,
    /// The compose project name of the stack.
    pub compose_project: String,
    /// The commands, in the order they run, each as its program followed by
    /// its arguments.
    pub commands: Vec<Vec<String>>,
}

//! The view of `urepo stack status`.

use serde::Serialize;

use crate::error::Exits;
use crate::model::ProjectName;
use crate::stack::stack_driver::StackService;
use crate::stack::worktree::Worktree;

/// The running services of one stack.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StackStatus {
    /// The project that owns the stack.
    pub project: ProjectName,
    /// The compose project name of the stack.
    pub compose_project: String,
    /// Its running services; empty when the stack is not up.
    pub services: Vec<StackService>,
}

/// The services of every stack of this worktree.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StackStatusView {
    /// The version of this view, 1.
    pub v: u32,
    /// The worktree the stacks belong to.
    pub worktree: Worktree,
    /// Every project that has a stack, by name.
    pub stacks: Vec<StackStatus>,
}

impl Exits for StackStatusView {}

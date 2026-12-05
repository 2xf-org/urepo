//! The view of `urepo stack status`.

use serde::Serialize;

use crate::error::Exits;
use crate::stack::stack_driver::StackService;
use crate::stack::worktree::Worktree;

/// The running services of every stack of this worktree.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StackStatusView {
    /// The version of this view, 1.
    pub v: u32,
    /// The worktree the stacks belong to, with its compose project.
    pub worktree: Worktree,
    /// The running services; empty when no stack is up.
    pub services: Vec<StackService>,
}

impl Exits for StackStatusView {}

//! The view of `urepo stack down`.

use serde::Serialize;

use crate::error::Exits;
use crate::model::DryRun;
use crate::stack::commands::stack_commands::StackCommands;
use crate::stack::stack_driver::Volumes;
use crate::stack::worktree::Worktree;

/// The stacks that `urepo stack down` stopped, requirers first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StackDownView {
    /// The version of this view, 1.
    pub v: u32,
    /// Whether nothing was stopped.
    pub dry_run: DryRun,
    /// The worktree the stacks belong to.
    pub worktree: Worktree,
    /// Whether the data of the stacks was deleted.
    pub volumes: Volumes,
    /// The stacks, each before the stacks it requires.
    pub stacks: Vec<StackCommands>,
}

impl Exits for StackDownView {}

//! The argument tree: `urepo <group> <action> [target] [flags] [-- arguments]`.
//!
//! These types describe accepted input only. A group is one variant of
//! [`Group`] and one file of this crate; a shortcut is a variant of [`Command`]
//! that exists only when its target does.

use clap::{Parser, Subcommand};

use crate::flags::Flags;
use crate::{ci, config, project, release, stack, store, task, tool, ui};

/// The `urepo` command.
#[derive(Debug, Parser)]
#[command(
    name = "urepo",
    bin_name = "urepo",
    version,
    about = "Run the tasks of a repository, install its tools, start its stacks and release its projects"
)]
pub(crate) struct Cli {
    #[command(flatten)]
    pub(crate) flags: Flags,
    /// Without one, `urepo` opens the full-screen view on a terminal.
    #[command(subcommand)]
    pub(crate) command: Option<Command>,
}

/// What `urepo` is asked to do: a group, or one of the two shortcuts.
#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Run a task and what it waits for, each where it is stale: `urepo task run`.
    Run(task::RunArguments),
    /// Start the stack of a project and the projects it requires, then follow their output: `urepo stack up`.
    Up(stack::UpArguments),
    /// Serve the tasks, their output and the release status, read only, to a browser on this machine.
    Ui(ui::Arguments),
    #[command(flatten)]
    Group(Group),
}

/// Top-level command groups of `urepo`.
#[derive(Debug, Subcommand)]
pub(crate) enum Group {
    /// Run the jobs of the check workflow and the release workflow.
    Ci(ci::Arguments),
    /// Show and check the configuration.
    Config(config::Arguments),
    /// List and show the projects of the workspace.
    Project(project::Arguments),
    /// Print the status and the plan of releases, request one, and list past ones.
    Release(release::Arguments),
    /// Start, stop and follow the stacks of the projects.
    Stack(stack::Arguments),
    /// Print and clean the store.
    Store(store::Arguments),
    /// Run tasks, say why one is stale, and list the tasks and the graph between them.
    Task(task::Arguments),
    /// List, lock, install and run the tools of the workspace.
    Tool(tool::Arguments),
}

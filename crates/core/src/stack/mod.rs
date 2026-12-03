//! Stacks: the services of a project on one machine, started with their
//! requirements, isolated from the other worktrees of the workspace.
//!
//! Worktree isolation and port rules:
//!
//! - The worktree is the folder of the root file. Its identifier is the first
//!   eight hexadecimal characters of the BLAKE3 hash of that absolute path.
//! - A compose project is named `urepo`, the workspace name, the identifier and
//!   the project name, joined by hyphens, and the network is the same without
//!   the project name. A name is written so that compose accepts it: a
//!   character other than a lowercase letter, a digit or `-`, such as the `/`
//!   of `hub/api`, becomes `_` and two hexadecimal digits, so no two names
//!   give one compose project.
//! - A worktree has a block of 64 host ports between 20000 and 32735, which
//!   its worktree hash picks. Port names take its ports in the order the
//!   projects declare them, and `up` refuses a port another program holds.
//! - A port is exported as `UREPO_PORT_`, the project's name and the port's name
//!   in upper case, with `/`, `-` and `.` written as `_`. Two names that give
//!   one variable are an error.
//! - Stacks whose first compose file is one file share one compose project,
//!   named after the network and the file's folder joined by `_`, each
//!   starting and stopping with its own profiles.
//! - After the listed compose files, compose's own override file beside the
//!   first one is read too, since naming files turns off compose's search.
//! - Every stack of a worktree joins one network, which the driver creates
//!   before the first stack comes up.
//! - The core never names the program that runs a stack. A [`StackDriver`]
//!   does, and `urepo-ext` implements it for Docker Compose.
//!
//! `ports/` holds port assignments and the variables that carry them, `commands/` the views
//! of `urepo stack up`, `down`, `status` and `logs`, and the folder itself `Stacks`, the `StackDriver`
//! trait, selection, shared compose projects and worktrees.

mod commands;
mod ports;
mod selection;
mod sharing;
mod stack_driver;
mod stack_error;
mod stacks;
mod worktree;

// Views.
pub use commands::stack_down_view::StackDownView;
pub use commands::stack_logs_view::StackLogsView;
pub use commands::stack_status_view::StackStatusView;
pub use commands::stack_up_view::StackUpView;

// The types the views and the requests carry.
pub use commands::follow_ending::FollowEnding;
pub use commands::stack_commands::StackCommands;
pub use stack_driver::{DriverError, StackAction, StackService, StackSpec, Volumes};

// Capability traits.
pub use stack_driver::{StackDriver, StackObserver};

// Exported for the suite, which tests these below the commands.
pub use stack_error::StackError;
pub use stacks::{Stacks, port_variables};

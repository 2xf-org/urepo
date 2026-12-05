//! `urepo down`: stop the local services of this worktree.
//!
//! It is not built yet: its help prints, and the command refuses to run.

use urepo_sys::{BoxFuture, Sys};

use crate::arguments::Arguments;
use crate::command::{self, Command, Opt};
use crate::render::report::Outcome;

/// `urepo down`.
pub(crate) const COMMAND: Command = Command {
    name: "down",
    summary: "Stop local services",
    help: HELP,
    options: &[Opt::flag("--json")],
    run,
};

/// `urepo down --help`.
const HELP: &str = concat!(
    "Stop local services.\n",
    "\n",
    "Usage: urepo down [options]\n",
    "\n",
    "Options:\n",
    "  --json       Print the result as JSON\n",
    "  -h, --help   Show help\n",
);

fn run<'a>(_sys: &'a dyn Sys, _arguments: &'a Arguments) -> BoxFuture<'a, Outcome> {
    Box::pin(async { command::not_built("down") })
}

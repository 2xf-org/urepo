//! `urepo check`: check that the file, the lock, and the workflows agree.
//!
//! It is not built yet: its help prints, and the command refuses to run.

use urepo_sys::{BoxFuture, Sys};

use crate::arguments::Arguments;
use crate::command::{self, Command, Opt};
use crate::render::report::Outcome;

/// `urepo check`.
pub(crate) const COMMAND: Command = Command {
    name: "check",
    summary: "Check the configuration",
    help: HELP,
    options: &[Opt::flag("--json")],
    run,
};

/// `urepo check --help`.
const HELP: &str = concat!(
    "Check the configuration.\n",
    "\n",
    "Usage: urepo check [options]\n",
    "\n",
    "Options:\n",
    "  --json       Print the result as JSON\n",
    "  -h, --help   Show help\n",
);

fn run<'a>(_sys: &'a dyn Sys, _arguments: &'a Arguments) -> BoxFuture<'a, Outcome> {
    Box::pin(async { command::not_built("check") })
}

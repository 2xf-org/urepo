//! `urepo install`: install the pinned tools.
//!
//! It is not built yet: its help prints, and the command refuses to run.

use urepo_sys::{BoxFuture, Sys};

use crate::arguments::Arguments;
use crate::command::{self, Command, Opt};
use crate::render::report::Outcome;

/// `urepo install`.
pub(crate) const COMMAND: Command = Command {
    name: "install",
    summary: "Install the pinned tools",
    help: HELP,
    options: &[Opt::flag("--json")],
    run,
};

/// `urepo install --help`.
const HELP: &str = concat!(
    "Install the pinned tools.\n",
    "\n",
    "Usage: urepo install [options]\n",
    "\n",
    "Options:\n",
    "  --json       Print the result as JSON\n",
    "  -h, --help   Show help\n",
);

fn run<'a>(_sys: &'a dyn Sys, _arguments: &'a Arguments) -> BoxFuture<'a, Outcome> {
    Box::pin(async { command::not_built("install") })
}

//! `urepo up`: start the local services of a project, and wait until they
//! are ready.
//!
//! It is not built yet: its help prints, and the command refuses to run.

use urepo_sys::{BoxFuture, Sys};

use crate::arguments::Arguments;
use crate::command::{self, Command, Opt};
use crate::render::report::Outcome;

/// `urepo up`.
pub(crate) const COMMAND: Command = Command {
    name: "up",
    summary: "Start local services",
    help: HELP,
    options: &[Opt::flag("--json")],
    run,
};

/// `urepo up --help`.
const HELP: &str = concat!(
    "Start local services.\n",
    "\n",
    "Usage: urepo up [project] [options]\n",
    "\n",
    "Arguments:\n",
    "  project   A project, such as a, for its services and the services that it runs with\n",
    "            Nothing, for the services of every project below this folder\n",
    "\n",
    "Options:\n",
    "  --json       Print the result as JSON\n",
    "  -h, --help   Show help\n",
);

fn run<'a>(_sys: &'a dyn Sys, _arguments: &'a Arguments) -> BoxFuture<'a, Outcome> {
    Box::pin(async { command::not_built("up") })
}

//! `urepo init`: write `urepo.toml` and the workflows of the forge.
//!
//! It is not built yet: its help prints, and the command refuses to run.

use urepo_sys::{BoxFuture, Sys};

use crate::arguments::Arguments;
use crate::command::{self, Command, Opt};
use crate::render::report::Outcome;

/// `urepo init`.
pub(crate) const COMMAND: Command = Command {
    name: "init",
    summary: "Set up urepo in a repository",
    help: HELP,
    options: &[Opt::flag("--json")],
    run,
};

/// `urepo init --help`.
const HELP: &str = concat!(
    "Set up urepo in a repository.\n",
    "\n",
    "Usage: urepo init [options]\n",
    "\n",
    "Options:\n",
    "  --json       Print the result as JSON\n",
    "  -h, --help   Show help\n",
);

fn run<'a>(_sys: &'a dyn Sys, _arguments: &'a Arguments) -> BoxFuture<'a, Outcome> {
    Box::pin(async { command::not_built("init") })
}

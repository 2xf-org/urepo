//! `urepo install`: install the pinned tools.
//!
//! It is not built yet: its help prints, and the command refuses to run.

use urepo_sys::{BoxFuture, Sys};

use crate::arguments::Arguments;
use crate::command::{self, Command, Opt};
use crate::failure::Failure;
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

/// What urepo does when it was started by the name of a program, such as
/// `node` from an entry of `~/.urepo/bin`, or `None` when it was started as
/// `urepo`. This urepo makes no such entry, so it refuses each other name.
pub(crate) fn as_tool(sys: &dyn Sys) -> Option<Outcome> {
    let name = sys.program();
    (name != "urepo").then(|| {
        Err(Failure::failed(format!(
            "{name} starts urepo, and this urepo runs no tool by its name\n  fix: run urepo by its own name"
        )))
    })
}

#[cfg(test)]
mod tests {
    use urepo_sys::sim::World;

    use super::*;

    #[test]
    fn urepo_by_another_name_is_asked_as_a_tool() {
        let mut world = World::new(1);
        assert_eq!(world.run(async |sys| as_tool(sys)).finished(), Some(None));
        world.set_program("node");
        let refused: Option<Outcome> = world.run(async |sys| as_tool(sys)).finished().flatten();
        assert_eq!(
            refused.map(|outcome| outcome.err().map(|failure| failure.message)),
            Some(Some(
                "node starts urepo, and this urepo runs no tool by its name\n  fix: run urepo by its own name"
                    .to_owned()
            ))
        );
    }
}

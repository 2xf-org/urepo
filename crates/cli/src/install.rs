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

/// What urepo does when it was started by the name of an entry of
/// `~/.urepo/bin`, such as `node`, or `None` when it was started by any
/// other name, such as `urepo` or the name of a renamed binary. This urepo
/// runs no tool by its name, so it refuses such an entry.
pub(crate) fn as_tool(sys: &dyn Sys) -> Option<Outcome> {
    let name = sys.program();
    let entry = sys
        .home_folder()
        .ok()?
        .join(".urepo")
        .join("bin")
        .join(&name);
    (name != "urepo" && sys.metadata(&entry).ok().flatten().is_some()).then(|| {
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
    fn urepo_by_the_name_of_an_entry_of_its_bin_folder_is_asked_as_a_tool() {
        let mut world = World::new(1);
        assert_eq!(world.run(async |sys| as_tool(sys)).finished(), Some(None));
        world.set_program("urepo-202612");
        assert_eq!(world.run(async |sys| as_tool(sys)).finished(), Some(None));
        world.set_program("node");
        assert_eq!(world.run(async |sys| as_tool(sys)).finished(), Some(None));
        world
            .files_mut()
            .write("/home/user/.urepo/bin/node", "urepo");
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

//! The help of `urepo`, made from the commands that it registers.

use std::fmt::Write as _;

use crate::command::Command;

/// `urepo help`: one line for each command of `commands`, in their order.
pub(crate) fn top(commands: &[&Command]) -> String {
    let mut text = String::from(
        "Test and deploy the projects of a repository.\n\nUsage: urepo <command> [options]\n\nCommands:\n",
    );
    let width = commands
        .iter()
        .map(|command| command.name.len())
        .max()
        .unwrap_or(0);
    for command in commands {
        let _ = writeln!(
            text,
            "  {:width$}   {}",
            command.name,
            command.summary,
            width = width
        );
    }
    text.push_str(concat!(
        "\n",
        "Options:\n",
        "  --json       Print the result as JSON\n",
        "  --dry-run    Show what would happen\n",
        "  -h, --help   Show help\n",
        "  --version    Show the version\n",
        "\n",
        "Run 'urepo <command> --help' for one command.\n",
    ));
    text
}

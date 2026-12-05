//! The `urepo` command: it reads the words that a person typed, runs one
//! command, and prints what the design shows.
//!
//! Each command lives in its own file and builds one view, which it prints
//! as text or as JSON. `COMMANDS` registers each command with one line.

mod arguments;
mod check;
mod command;
mod deploy;
mod down;
mod extensions;
mod failure;
mod help;
mod init;
mod install;
mod list;
mod render;
mod repository;
mod run;
mod up;

use std::io::Write as _;

use urepo_sys::Sys;

use crate::command::Command;
use crate::failure::Failure;
use crate::render::report::{Outcome, Report};

/// The commands, in the order of `urepo help`.
const COMMANDS: [&Command; 8] = [
    &run::COMMAND,
    &list::COMMAND,
    &up::COMMAND,
    &down::COMMAND,
    &deploy::COMMAND,
    &init::COMMAND,
    &install::COMMAND,
    &check::COMMAND,
];

/// Runs the command that `sys` was started with, prints its output on
/// standard output and its failure on standard error, and returns its exit
/// status. With `--json`, a failure prints as JSON on standard output.
#[expect(
    clippy::disallowed_methods,
    reason = "the command writes its own standard streams, the one exception to the seam"
)]
pub async fn main(sys: &dyn Sys) -> u8 {
    let (outcome, json) = match install::as_tool(sys).await {
        Some(outcome) => (outcome, false),
        None => (command(sys).await, wants_json(&sys.arguments())),
    };
    let (out, error, status) = match outcome {
        Ok(report) => (report.out, report.err, report.status),
        Err(failure) if json => (failure.json(), String::new(), failure.status),
        Err(failure) => (
            String::new(),
            format!("{}\n", failure.message),
            failure.status,
        ),
    };
    let _ = std::io::stdout().write_all(out.as_bytes());
    let _ = std::io::stderr().write_all(error.as_bytes());
    status
}

/// Whether `words` hold `--json` before `--`, even when the rest of the
/// command line is wrong.
fn wants_json(words: &[String]) -> bool {
    words
        .iter()
        .take_while(|word| *word != "--")
        .any(|word| word == "--json")
}

/// Writes `bytes` to the standard stream `stream` at once, for a command
/// that prints while it runs, such as `up`, which follows logs.
#[expect(
    clippy::disallowed_methods,
    reason = "the command writes its own standard streams, the one exception to the seam"
)]
pub(crate) fn print(stream: urepo_sys::Stream, bytes: &[u8]) {
    let _ = match stream {
        urepo_sys::Stream::Out => {
            let mut out = std::io::stdout();
            out.write_all(bytes).and_then(|()| out.flush())
        }
        urepo_sys::Stream::Error => {
            let mut error = std::io::stderr();
            error.write_all(bytes).and_then(|()| error.flush())
        }
    };
}

async fn command(sys: &dyn Sys) -> Outcome {
    let arguments = arguments::parse(&sys.arguments(), &COMMANDS)?;
    if arguments.has("--version") {
        if let Some(name) = &arguments.command {
            return Err(Failure::usage(format!(
                "urepo --version takes no command, and {name} is one\n  fix: urepo --version"
            )));
        }
        return Ok(Report::of(format!("urepo {}\n", env!("CARGO_PKG_VERSION"))));
    }
    let Some(name) = arguments.command.as_deref() else {
        if arguments.json() {
            return Err(Failure::usage(
                "--json needs a command\n  fix: urepo help".to_owned(),
            ));
        }
        return Ok(Report::of(help::top(&COMMANDS)));
    };
    if name == "help" {
        if let [first, _, ..] = arguments.words.as_slice() {
            return Err(Failure::usage(format!(
                "urepo help takes one command at most\n  fix: urepo help {first}"
            )));
        }
        return help_of(arguments.words.first().map(String::as_str));
    }
    let command = find(name)?;
    if arguments.help() {
        return Ok(Report::of(command.help.to_owned()));
    }
    arguments.only(command)?;
    (command.run)(sys, &arguments).await
}

/// The help of the command `name`, or of urepo when it is `None`.
fn help_of(name: Option<&str>) -> Outcome {
    match name {
        None => Ok(Report::of(help::top(&COMMANDS))),
        Some(name) => Ok(Report::of(find(name)?.help.to_owned())),
    }
}

/// The command named `name`.
fn find(name: &str) -> Result<&'static Command, Failure> {
    COMMANDS
        .iter()
        .copied()
        .find(|command| command.name == name)
        .ok_or_else(|| Failure::usage(format!("{name} is not a command\n  fix: urepo help")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_command_has_its_help_and_a_line_in_the_help_of_urepo() {
        let top = help::top(&COMMANDS);
        for command in COMMANDS {
            assert!(
                command
                    .help
                    .contains(&format!("Usage: urepo {} ", command.name)),
                "{}",
                command.help
            );
            assert!(
                top.contains(&format!("{}   {}\n", command.name, command.summary))
                    || top.contains(&format!("{} ", command.name)),
                "{top}"
            );
        }
        assert!(top.starts_with("Test and deploy the projects of a repository.\n"));
    }

    #[test]
    fn json_is_asked_for_only_before_the_words_of_a_task() {
        let words = |text: &str| text.split(' ').map(str::to_owned).collect::<Vec<_>>();
        assert!(wants_json(&words("run --bogus --json")));
        assert!(!wants_json(&words("run a:test -- --json")));
    }

    #[test]
    fn a_word_that_is_no_command_names_the_fix() {
        assert_eq!(
            find("build").err().map(|failure| failure.message),
            Some("build is not a command\n  fix: urepo help".to_owned())
        );
    }
}

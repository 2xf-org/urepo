//! The `urepo` command: it reads the words that a person typed, runs one
//! command, and prints what the design shows.

mod arguments;
mod deploy;
mod extensions;
mod failure;
mod help;
mod list;
mod report;
mod repository;
mod run;
mod table;

use std::io::Write as _;

use urepo_sys::Sys;

use crate::failure::Failure;
use crate::report::{Outcome, Report};

/// The commands that the help lists and that this urepo does not run.
const NOT_BUILT: [&str; 5] = ["up", "down", "init", "install", "check"];

/// Runs the command that `sys` was started with, prints its output on
/// standard output and its failure on standard error, and returns its exit
/// status.
#[expect(
    clippy::disallowed_methods,
    reason = "the command writes its own standard streams, the one exception to the seam"
)]
pub async fn main(sys: &dyn Sys) -> u8 {
    let (out, error, status) = match command(sys).await {
        Ok(report) => (report.out, report.err, report.status),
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

async fn command(sys: &dyn Sys) -> Outcome {
    let arguments = arguments::parse(&sys.arguments())?;
    if arguments.version {
        return Ok(Report::of(format!("urepo {}\n", env!("CARGO_PKG_VERSION"))));
    }
    let Some(command) = arguments.command.as_deref() else {
        return Ok(Report::of(help::COMMAND.to_owned()));
    };
    match command {
        "help" => help_of(arguments.words.first().map(String::as_str)),
        _ if arguments.help => help_of(Some(command)),
        "run" => {
            arguments.only("run", &["--watch", "--all", "--dry-run", "--json", "--"])?;
            run::run(sys, &arguments).await
        }
        "list" => {
            arguments.only("list", &["--json"])?;
            list::list(sys, &arguments).await
        }
        "deploy" => {
            arguments.only(
                "deploy",
                &["--commit", "--approve", "--force", "--dry-run", "--json"],
            )?;
            deploy::deploy(sys, &arguments).await
        }
        other => Err(unknown(other)),
    }
}

/// The help of `command`, or of urepo when it is `None`.
fn help_of(command: Option<&str>) -> Outcome {
    let text = match command {
        None => help::COMMAND,
        Some("run") => help::RUN,
        Some("list") => help::LIST,
        Some("deploy") => help::DEPLOY,
        Some(other) => return Err(unknown(other)),
    };
    Ok(Report::of(text.to_owned()))
}

/// The failure of a word that is no command that this urepo runs.
fn unknown(command: &str) -> Failure {
    if NOT_BUILT.contains(&command) {
        Failure::usage(format!(
            "urepo {command} is not built yet in this urepo\n  fix: use a urepo that has urepo {command}"
        ))
    } else {
        Failure::usage(format!("{command} is not a command\n  fix: urepo help"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_of_the_help_that_is_not_built_says_so() {
        assert_eq!(
            unknown("up").message,
            "urepo up is not built yet in this urepo\n  fix: use a urepo that has urepo up"
        );
        assert_eq!(
            unknown("build").message,
            "build is not a command\n  fix: urepo help"
        );
    }

    #[test]
    fn each_built_command_has_its_help() {
        for command in ["run", "list", "deploy"] {
            let help = help_of(Some(command)).unwrap().out;
            assert!(help.contains(&format!("Usage: urepo {command}")), "{help}");
        }
        assert_eq!(help_of(None).unwrap().out, help::COMMAND);
    }
}

//! The `urepo` command: it parses arguments, builds the world, calls one function
//! of the core, and renders the view that comes back. It holds no rule.
//!
//! - `cli` is the argument tree, one variant for each command group, and
//!   `ci`, `config`, `project`, `release`, `stack`, `store`, `task` and `tool`
//!   are the groups: one file for each group, which holds the group's
//!   arguments, its `run` and the rendering of its views (`release_view` holds
//!   those of the releases);
//! - `context` is what every command receives, `capabilities` builds the shared
//!   release capabilities, `view` is what a view implements, and `exit` maps
//!   outcomes and errors to exit codes 0 through 4;
//! - `panes` and `screen` are the full-screen view of `urepo` with no
//!   arguments: `screen` draws the document that `panes` builds from the
//!   core's views;
//! - `table`, `names` and `progress` are the shared rendering and streaming
//!   helpers.

use std::io::{self, Write};

use clap::{CommandFactory as _, Parser};
use urepo_core::model::Version;
use urepo_sys::{Input, Output, Sys, Variables};

#[cfg(test)]
mod acceptance;
mod capabilities;
mod ci;
mod cli;
mod config;
mod context;
mod exit;
mod flags;
mod names;
mod panes;
mod progress;
mod project;
mod release;
mod release_view;
mod screen;
mod stack;
mod store;
mod table;
mod task;
mod tool;
mod view;

use cli::{Cli, Command, Group};
use context::Context;
use exit::Exit;
use flags::Flags;
use view::Report;

/// Parses the process arguments, runs the command in `sys`, prints its view,
/// and returns the process exit status.
///
/// A view goes to standard output, as text or with `--json` as one JSON
/// document. An error goes to standard error as `error: <chain>`; with
/// `--json` it is also a JSON document on standard output.
#[expect(
    clippy::disallowed_methods,
    reason = "the command writes its own standard streams, the one exception to the seam"
)]
pub async fn main(sys: &dyn Sys) -> u8 {
    let arguments = sys.arguments();
    match switch(sys, &arguments).await {
        Ok(None) => {}
        result => {
            return finish(
                result.map(|exit| Report {
                    body: String::new(),
                    exit: exit.unwrap_or(Exit::FAILED),
                    silent: true,
                }),
                arguments.iter().any(|argument| argument == "--json"),
                &mut io::stdout().lock(),
                &mut io::stderr().lock(),
            )
            .code();
        }
    }
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => return refuse(&error),
    };
    let json = cli.flags.json;
    let result = match cli.command {
        Some(command) => run(sys, cli.flags, command).await,
        None if sys.terminal() => open_screen(sys, cli.flags).await,
        None => return refuse(&missing_command()),
    };
    finish(
        result,
        json,
        &mut io::stdout().lock(),
        &mut io::stderr().lock(),
    )
    .code()
}

/// Runs the `urepo` that the workspace pins in place of this one, with the
/// same `arguments`, when the versions differ, and returns its exit status.
/// `None` when this `urepo` is the one to run.
async fn switch(sys: &dyn Sys, arguments: &[String]) -> anyhow::Result<Option<Exit>> {
    let current = sys.current_folder()?;
    let folder = match folder_argument(arguments) {
        Some(folder) => current.join(folder),
        None => current.clone(),
    };
    let Some(program) = urepo_core::tool::pinned_urepo(sys, &folder, &Version::urepo()).await?
    else {
        return Ok(None);
    };
    let command = urepo_sys::Command {
        program: program.display().to_string(),
        arguments: arguments.to_vec(),
        folder: current,
        variables: Variables::all(sys).into(),
        input: Input::Inherited,
        output: Output::Inherited,
    };
    let ended = sys.spawn(command)?.finish().await?;
    Ok(Some(Exit::of_program(ended.exit)))
}

/// The folder `-C` names among `arguments`, read before clap parses them,
/// since the pinned `urepo` may take arguments this one does not know.
fn folder_argument(arguments: &[String]) -> Option<&str> {
    let mut arguments = arguments.iter().take_while(|argument| *argument != "--");
    while let Some(argument) = arguments.next() {
        if argument == "-C" {
            return arguments.next().map(String::as_str);
        }
        if let Some(folder) = argument.strip_prefix("-C") {
            return Some(folder.strip_prefix('=').unwrap_or(folder));
        }
    }
    None
}

/// Prints what clap says of arguments it rejects, or of `--help` and
/// `--version`, and returns the exit status. With `--json`, a rejection is
/// also a failure document on standard output, as any other failure is.
#[expect(
    clippy::disallowed_methods,
    reason = "the command writes its own standard streams, the one exception to the seam"
)]
fn refuse(error: &clap::Error) -> u8 {
    let _ = error.print();
    if !error.use_stderr() {
        return Exit::SUCCESS.code();
    }
    if asked_for_json() {
        let text = error.render().to_string();
        let failure = view::FailureView::of(text.trim_end().to_owned());
        if let Ok(document) = serde_json::to_string_pretty(&failure) {
            let _ = writeln!(io::stdout().lock(), "{document}");
        }
    }
    Exit::INVALID.code()
}

/// Whether `--json` is among the arguments, found by a parser that accepts
/// everything else, since the one that failed has no flags to give.
fn asked_for_json() -> bool {
    clap::Command::new("urepo")
        .ignore_errors(true)
        .disable_help_flag(true)
        .disable_version_flag(true)
        .arg(clap::Arg::new("words").num_args(0..))
        .arg(
            clap::Arg::new("json")
                .long("json")
                .action(clap::ArgAction::SetTrue),
        )
        .get_matches()
        .get_flag("json")
}

/// What clap says of `urepo` run with no command where no person can answer: its
/// help, and status 2.
fn missing_command() -> clap::Error {
    Cli::command()
        .arg_required_else_help(true)
        .try_get_matches_from(["urepo"])
        .expect_err("a command that requires an argument refuses none")
}

/// Opens the full-screen view, which `urepo` with no command does on a terminal.
async fn open_screen(sys: &dyn Sys, flags: Flags) -> anyhow::Result<Report> {
    screen::run(&Context::new(sys, flags)?).await
}

/// Builds the context and runs the command.
async fn run(sys: &dyn Sys, flags: Flags, command: Command) -> anyhow::Result<Report> {
    let context = Context::new(sys, flags)?;
    match command {
        Command::Run(arguments) => task::run_task(arguments, &context).await,
        Command::Up(arguments) => stack::up(arguments, &context).await,
        Command::Group(Group::Ci(arguments)) => ci::run(arguments, &context).await,
        Command::Group(Group::Config(arguments)) => config::run(arguments, &context).await,
        Command::Group(Group::Project(arguments)) => project::run(arguments, &context).await,
        Command::Group(Group::Release(arguments)) => release::run(arguments, &context).await,
        Command::Group(Group::Stack(arguments)) => stack::run(arguments, &context).await,
        Command::Group(Group::Store(arguments)) => store::run(arguments, &context).await,
        Command::Group(Group::Task(arguments)) => task::run(arguments, &context).await,
        Command::Group(Group::Tool(arguments)) => tool::run(arguments, &context).await,
    }
}

/// Prints the report on `stdout`, or the error on `stderr` and, with `--json`,
/// on `stdout` as well, and returns the exit status.
fn finish(
    result: anyhow::Result<Report>,
    json: bool,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> Exit {
    match result {
        Ok(report) => {
            if !report.silent && writeln!(stdout, "{}", report.body).is_err() {
                return Exit::FAILED;
            }
            report.exit
        }
        Err(error) => {
            if json
                && let Ok(document) = serde_json::to_string_pretty(&view::FailureView::new(&error))
            {
                let _ = writeln!(stdout, "{document}");
            }
            let _ = writeln!(stderr, "error: {}", view::message(&error));
            view::exit_of(&error)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_argument_is_read_in_each_form_and_not_after_two_dashes() {
        let read = |arguments: &[&str]| {
            let arguments: Vec<String> = arguments.iter().map(|&text| text.to_owned()).collect();
            folder_argument(&arguments).map(str::to_owned)
        };
        assert_eq!(
            read(&["-C", "apps", "task", "list"]),
            Some("apps".to_owned())
        );
        assert_eq!(read(&["task", "list", "-Capps"]), Some("apps".to_owned()));
        assert_eq!(read(&["-C=apps"]), Some("apps".to_owned()));
        assert_eq!(read(&["tool", "run", "--", "tar", "-C", "x"]), None);
        assert_eq!(read(&["task", "list"]), None);
    }

    fn report(exit: Exit, silent: bool) -> Report {
        Report {
            body: "body".to_owned(),
            exit,
            silent,
        }
    }

    #[test]
    fn a_report_prints_its_body_and_ends_with_its_exit() {
        let held = Exit::from(urepo_core::ExitStatus::Held);
        let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
        let exit = finish(Ok(report(held, false)), false, &mut stdout, &mut stderr);
        assert_eq!(
            (exit, stdout, stderr),
            (held, b"body\n".to_vec(), Vec::new())
        );
    }

    #[test]
    fn a_silent_report_prints_nothing() {
        let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
        let exit = finish(
            Ok(report(Exit::SUCCESS, true)),
            false,
            &mut stdout,
            &mut stderr,
        );
        assert_eq!((exit, stdout), (Exit::SUCCESS, Vec::new()));
    }

    #[test]
    fn an_error_prints_on_standard_error_and_with_json_on_standard_output() {
        let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
        let exit = finish(
            Err(anyhow::anyhow!("broken")),
            true,
            &mut stdout,
            &mut stderr,
        );
        assert_eq!(exit, Exit::FAILED);
        assert_eq!(String::from_utf8(stderr).unwrap(), "error: broken\n");
        let document: serde_json::Value = serde_json::from_slice(&stdout).unwrap();
        assert_eq!(document["v"], 1);
        assert_eq!(document["error"], "broken");
    }
}

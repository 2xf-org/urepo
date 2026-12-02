//! Running a task's commands and capturing what they write.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use urepo_sys::{Command, Lines, Stream, Sys};

use crate::model::TaskAddress;
use crate::run::execution::mask::Mask;
use crate::run::run_observer::RunObserver;

/// How a task's commands ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Ending {
    /// Every command exited with status zero.
    Succeeded,
    /// A command exited with this status, or a signal ended it.
    Exited(Option<i32>),
    /// A command could not be started or followed.
    Lost(String),
}

/// What running a task's commands gave.
#[derive(Clone, Debug)]
pub(crate) struct Execution {
    pub(crate) ending: Ending,
    /// The captured output of every command, both streams in the order whole
    /// lines arrived, with secrets masked.
    pub(crate) log: Vec<u8>,
    pub(crate) duration: Duration,
}

/// What to run for one task.
pub(crate) struct Commands<'call> {
    pub(crate) task: &'call TaskAddress,
    /// Each runs by `sh -c` in turn.
    pub(crate) commands: &'call [String],
    /// The absolute project folder.
    pub(crate) folder: &'call Path,
    pub(crate) variables: &'call BTreeMap<String, String>,
    pub(crate) mask: &'call Mask,
}

/// Runs `commands` in order by `sh -c` in the project folder, until one
/// fails, and streams their output to `observer` line by line.
pub(crate) async fn execute(
    sys: &dyn Sys,
    commands: &Commands<'_>,
    observer: &dyn RunObserver,
) -> Execution {
    let started = sys.now();
    let mut log = Vec::new();
    let mut ending = Ending::Succeeded;
    for script in commands.commands {
        let command = Command {
            variables: commands.variables.clone(),
            ..Command::shell(script, commands.folder.to_path_buf())
        };
        let mut child = match sys.spawn(command) {
            Ok(child) => child,
            Err(error) => {
                ending = Ending::Lost(error.to_string());
                break;
            }
        };
        // Whole lines per stream, so that a secret split across two chunks
        // is still masked.
        let (mut out, mut error) = (Lines::default(), Lines::default());
        let mut deliver = |stream: Stream, bytes: Vec<u8>| {
            if !bytes.is_empty() {
                let masked = commands.mask.apply(&bytes);
                observer.output(commands.task, stream, &masked);
                log.extend_from_slice(&masked);
            }
        };
        let exit = child
            .follow(|chunk| {
                let lines = match chunk.stream {
                    Stream::Out => &mut out,
                    Stream::Error => &mut error,
                };
                deliver(chunk.stream, lines.push(&chunk.bytes));
            })
            .await;
        deliver(Stream::Out, out.rest());
        deliver(Stream::Error, error.rest());
        match exit {
            Ok(exit) if exit.success() => {}
            Ok(exit) => {
                ending = Ending::Exited(exit.status);
                break;
            }
            Err(error) => {
                ending = Ending::Lost(error.to_string());
                break;
            }
        }
    }
    Execution {
        ending,
        log,
        duration: sys.now().duration_since(started),
    }
}

/// `script` with `arguments` appended, each quoted for `sh`.
pub(crate) fn with_arguments(script: &str, arguments: &[String]) -> String {
    let mut line = script.to_owned();
    for argument in arguments {
        line.push(' ');
        line.push_str(&Command::quote(argument));
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_are_quoted_for_the_shell() {
        let arguments = ["-k".to_owned(), "it's".to_owned()];
        assert_eq!(
            with_arguments("pytest", &arguments),
            r"pytest '-k' 'it'\''s'"
        );
    }
}

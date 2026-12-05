//! A command of `urepo`: its name, its help, the options that it takes, and
//! what runs it. `lib.rs` registers each command with one line.

use urepo_sys::{BoxFuture, Sys};

use crate::arguments::Arguments;
use crate::failure::Failure;
use crate::render::report::Outcome;

/// One command of `urepo`.
pub(crate) struct Command {
    /// The name that a person types, such as `run`.
    pub(crate) name: &'static str,
    /// The line of the command in `urepo help`, such as `Run tasks, and skip
    /// what did not change`.
    pub(crate) summary: &'static str,
    /// `urepo <name> --help`.
    pub(crate) help: &'static str,
    /// The options that the command takes, beside `-h`, `--help`, and
    /// `--version`.
    pub(crate) options: &'static [Opt],
    /// What runs the command.
    pub(crate) run: for<'a> fn(&'a dyn Sys, &'a Arguments) -> BoxFuture<'a, Outcome>,
}

/// One option of a command.
pub(crate) struct Opt {
    /// The option as a person types it, such as `--commit`.
    pub(crate) name: &'static str,
    /// Whether the word after it is its value, such as the commit of
    /// `--commit`.
    pub(crate) takes_value: bool,
}

impl Opt {
    /// An option that takes no value, such as `--json`.
    pub(crate) const fn flag(name: &'static str) -> Self {
        Self {
            name,
            takes_value: false,
        }
    }

    /// An option whose value is the word after it, such as `--commit`.
    pub(crate) const fn value(name: &'static str) -> Self {
        Self {
            name,
            takes_value: true,
        }
    }
}

/// What a command that is not built yet answers.
pub(crate) fn not_built(name: &str) -> Outcome {
    Err(Failure::failed(format!(
        "urepo {name} is not built yet in this urepo\n  fix: use a urepo that has urepo {name}"
    )))
}

//! The crate's error, and the exit status each failure maps to.
//!
//! Each folder has its own error type, which implements [`Fault`] to say
//! whether the command or the configuration is wrong (exit status 2) or
//! urepo itself failed, the world included (exit status 4). [`Error`] wraps
//! them all, so a function that calls into several folders returns it and
//! `?` converts. To add a folder's error, implement [`Fault`] for it and add
//! one line to the `errors!` list below: its variant name and its type.
//! Exit statuses 1 (a task failed) and 3 (a gate held a release) are states
//! in a view, not errors: the view says them through [`Exits`]. A run that a
//! signal stopped ends with the signal's status, 130 or 143.

use thiserror::Error;
use urepo_sys::Signal;

use crate::ci::CiError;
use crate::config::ConfigError;
use crate::extension::ExtensionError;
use crate::graph::GraphError;
use crate::init::InitError;
use crate::key::KeyError;
use crate::release::ReleaseError;
use crate::run::RunError;
use crate::stack::StackError;
use crate::store::StoreError;
use crate::tool::ToolError;

/// How a command ends: each status and its process exit code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ExitStatus {
    /// 0: the command did what it was asked.
    Success,
    /// 1: a task failed.
    TaskFailed,
    /// 2: the command or the configuration is wrong.
    Invalid,
    /// 3: a gate holds a release.
    Held,
    /// 4: urepo itself failed, or the world did.
    Failed,
    /// 130 or 143: a signal stopped the run, and the status is its own.
    Stopped(Signal),
}

impl ExitStatus {
    /// The process exit code.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Success => 0,
            Self::TaskFailed => 1,
            Self::Invalid => 2,
            Self::Held => 3,
            Self::Failed => 4,
            Self::Stopped(signal) => signal.exit_status(),
        }
    }
}

/// A view that says how the command that returns it ends: every view
/// implements it, and only a view whose state can fail the command, such
/// as a task that failed or a gate that holds a release, says more than
/// success.
pub trait Exits {
    /// The status the command ends with when it returns this view.
    fn exit_status(&self) -> ExitStatus {
        ExitStatus::Success
    }
}

/// An error that knows who is at fault.
pub trait Fault {
    /// The exit status the command ends with when this error reaches it.
    fn exit_status(&self) -> ExitStatus;
}

/// A refusal of the world is urepo's failure, never the configuration's.
impl Fault for urepo_sys::Error {
    fn exit_status(&self) -> ExitStatus {
        ExitStatus::Failed
    }
}

/// Defines [`Error`] with one variant per folder error, its `From`
/// conversion, and its exit status.
macro_rules! errors {
    ($($(#[$doc:meta])* $variant:ident($error:ty),)+) => {
        /// Any error of the core.
        #[derive(Clone, Debug, PartialEq, Eq, Error)]
        pub enum Error {
            $(
                $(#[$doc])*
                #[error(transparent)]
                $variant(#[from] $error),
            )+
        }

        impl Fault for Error {
            fn exit_status(&self) -> ExitStatus {
                match self {
                    $(Self::$variant(error) => error.exit_status(),)+
                }
            }
        }
    };
}

errors! {
    /// A command of the check workflow cannot start.
    Ci(CiError),
    /// The configuration cannot be loaded.
    Config(ConfigError),
    /// An extension did not answer.
    Extension(ExtensionError),
    /// The graph cannot be resolved, or a target names nothing in it.
    Graph(GraphError),
    /// `urepo config init` refused or failed.
    Init(InitError),
    /// The inputs of a key cannot be read.
    Key(KeyError),
    /// A release cannot be planned, requested or applied.
    Release(ReleaseError),
    /// A run of tasks was stopped.
    Run(RunError),
    /// A stack cannot be started, stopped or inspected.
    Stack(StackError),
    /// The store cannot do what was asked.
    Store(StoreError),
    /// A tool cannot be resolved, installed or used.
    Tool(ToolError),
    /// The world refused a call.
    Sys(urepo_sys::Error),
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn a_wrong_configuration_exits_2_and_a_refusing_world_4() {
        let configuration = Error::from(ConfigError::NoWorkspace {
            start: PathBuf::from("/work"),
        });
        let world = Error::from(urepo_sys::Error::Host {
            reason: "no home folder".to_owned(),
        });
        assert_eq!(configuration.exit_status().code(), 2);
        assert_eq!(world.exit_status().code(), 4);
    }
}

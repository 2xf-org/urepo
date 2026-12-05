//! What a person chooses about one run of tasks.

use urepo_sys::Sys;

use crate::model::DryRun;
use crate::run::commands::task_state::Reason;

/// The flags of `urepo task run` that change what the scheduler does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskRunRequest {
    /// Whether results come from the store: `--all` ignores it.
    pub store: StoreUse,
    /// Whether anything runs: a dry run reports what would run and why.
    pub dry_run: DryRun,
    /// The arguments after `--`, which go to the named tasks' last command
    /// and make the run partial, so that nothing it does is recorded.
    pub arguments: Vec<String>,
    /// Whether `--yes` answered every confirmation.
    pub confirmation: Confirmation,
    /// What a failure does to the rest of the run.
    pub failure: FailurePolicy,
}

impl Default for TaskRunRequest {
    fn default() -> Self {
        Self {
            store: StoreUse::Use,
            dry_run: DryRun::Off,
            arguments: Vec::new(),
            confirmation: Confirmation::Ask,
            failure: FailurePolicy::Continue,
        }
    }
}

/// Whether a run looks up keys in the store.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoreUse {
    /// A task whose key has a record is current and does not run.
    Use,
    /// `--all`: every task runs, and each success is still recorded.
    Ignore,
}

/// How a task with `confirm` gets its answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Confirmation {
    /// Print the text and wait for `yes` on a terminal; without a terminal
    /// the task fails.
    Ask,
    /// `--yes`: every confirmation is answered.
    Given,
}

impl Confirmation {
    /// Asks a person for a confirmation, unless `--yes` gave it:
    /// `show` puts the question where the person reads it, and only the
    /// word `yes` on the terminal goes on. A command that deletes data and a
    /// task with `confirm` ask through this one function.
    ///
    /// # Errors
    ///
    /// [`Reason::NoTerminal`] when there is no terminal to ask on, and
    /// [`Reason::NotConfirmed`] for any other answer, or none.
    pub fn ask(self, sys: &dyn Sys, show: impl FnOnce()) -> Result<(), Reason> {
        if self == Self::Given {
            return Ok(());
        }
        if !sys.terminal() {
            return Err(Reason::NoTerminal);
        }
        show();
        match sys.read_line() {
            Ok(Some(line)) if line.trim() == "yes" => Ok(()),
            Ok(_) | Err(_) => Err(Reason::NotConfirmed),
        }
    }
}

/// What the run does once a task fails.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailurePolicy {
    /// Tasks that wait for the failed one are blocked, and the rest go on.
    Continue,
    /// `--fail-fast`: the run stops, and every task not yet finished is
    /// blocked.
    Stop,
}

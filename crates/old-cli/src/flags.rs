//! Command-line flags: the global ones, accepted before or after any
//! subcommand, and the ones a command that changes something or asks a
//! person takes.

use std::path::PathBuf;

use clap::Args;
use urepo_old_core::model::DryRun;
use urepo_old_core::run::Confirmation;

/// The flags every command takes, before or after its target.
#[derive(Args, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Flags {
    /// Print one JSON document on standard output and everything else on standard error.
    #[arg(long, global = true)]
    pub(crate) json: bool,
    /// Act in this folder instead of the current one.
    #[arg(short = 'C', value_name = "FOLDER", global = true)]
    pub(crate) folder: Option<PathBuf>,
}

/// `--dry-run`, which every command that changes something takes.
#[derive(Args, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct DryRunFlag {
    /// Print what would happen and change nothing.
    #[arg(long)]
    dry_run: bool,
}

impl DryRunFlag {
    /// Whether the command changes anything.
    #[must_use]
    pub(crate) fn get(self) -> DryRun {
        DryRun::from(self.dry_run)
    }
}

/// `--yes`, which every command that may ask a person takes.
#[derive(Args, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct YesFlag {
    /// Answer every confirmation with yes.
    #[arg(long)]
    yes: bool,
}

impl YesFlag {
    /// How actions that ask a person get an answer.
    #[must_use]
    pub(crate) const fn confirmation(self) -> Confirmation {
        if self.yes {
            Confirmation::Given
        } else {
            Confirmation::Ask
        }
    }
}

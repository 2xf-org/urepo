//! Global command-line flags accepted before or after any subcommand.

use std::path::PathBuf;

use clap::Args;

/// The flags every command takes, before or after its target.
#[derive(Args, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Flags {
    /// Print one JSON document on standard output and everything else on standard error.
    #[arg(long, global = true)]
    pub(crate) json: bool,
    /// Print what would happen and change nothing.
    #[arg(long, global = true)]
    pub(crate) dry_run: bool,
    /// Act in this folder instead of the current one.
    #[arg(short = 'C', value_name = "FOLDER", global = true)]
    pub(crate) folder: Option<PathBuf>,
    /// Print only failures.
    #[arg(long, global = true)]
    pub(crate) quiet: bool,
    /// Answer every confirmation with yes.
    #[arg(long, global = true)]
    pub(crate) yes: bool,
}

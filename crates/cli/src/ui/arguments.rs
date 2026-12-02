//! The arguments of `urepo ui`.

use clap::Args;

/// The arguments of `urepo ui`.
#[derive(Args, Debug)]
pub(crate) struct Arguments {
    /// The port to listen on, on the loopback address only; any free port by default.
    #[arg(long)]
    pub(crate) port: Option<u16>,
}

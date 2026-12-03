//! The entry point of the `urepo` binary.

use std::pin::pin;
use std::process::ExitCode;

use futures::future::{self, Either};

use crate::real::machine::Real;
use crate::sys::Sys as _;

/// Builds the real world, runs `main` on it to the end, and returns its exit
/// status, so that a binary's whole `main` is one call:
///
/// ```no_run
/// use urepo_sys::Sys;
/// use urepo_sys::real::{self, ExitCode};
///
/// fn main() -> ExitCode {
///     real::run(async |sys| u8::from(!sys.terminal()))
/// }
/// ```
///
/// It follows the signals that ask the process to stop (see
/// [`Real::follow_signals`]). `main` sees the first through
/// [`Sys::signal`](crate::Sys::signal) and may stop on its own; if it is
/// still waiting on something else when it is next polled, it is dropped,
/// which stops every process it started, and the run ends with the signal's
/// exit status after saying so on standard error.
///
/// When the runtime or the HTTP client cannot start, it prints why to
/// standard error and returns a failure without calling `main`.
pub fn run(main: impl AsyncFnOnce(&Real) -> u8) -> ExitCode {
    let real = match Real::new() {
        Ok(real) => real,
        Err(error) => {
            eprintln!("urepo: {error}");
            return ExitCode::FAILURE;
        }
    };
    real.follow_signals();
    let status = real.block_on(async {
        match future::select(pin!(main(&real)), real.signal()).await {
            Either::Left((status, _)) => status,
            Either::Right((signal, _)) => {
                eprintln!("urepo: stopped by {signal}");
                signal.exit_status()
            }
        }
    });
    ExitCode::from(status)
}

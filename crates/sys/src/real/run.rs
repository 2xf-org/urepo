//! The entry point of the `urepo` binary.

use std::process::ExitCode;

use crate::real::machine::Real;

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
/// When the runtime or the HTTP client cannot start, it prints why to
/// standard error and returns a failure without calling `main`.
pub fn run(main: impl AsyncFnOnce(&Real) -> u8) -> ExitCode {
    match Real::new() {
        Ok(real) => ExitCode::from(real.block_on(main(&real))),
        Err(error) => {
            eprintln!("urepo: {error}");
            ExitCode::FAILURE
        }
    }
}

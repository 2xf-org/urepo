//! Process entry point for the `urepo-import` executable.

use urepo_sys::real::{self, ExitCode};

fn main() -> ExitCode {
    real::run(async |sys| urepo_import::main(sys).await)
}

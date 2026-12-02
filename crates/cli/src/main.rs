//! Process entry point for the `urepo` executable.

use urepo_sys::real::{self, ExitCode};

fn main() -> ExitCode {
    real::run(async |sys| urepo_cli::main(sys).await)
}

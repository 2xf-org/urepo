//! The `urepo` binary.

use urepo_sys::real::{self, ExitCode};

fn main() -> ExitCode {
    real::run(async |_| 0)
}

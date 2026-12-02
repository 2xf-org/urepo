//! The `urepo` command's tests. Each runs the built binary on a temporary
//! workspace, or reads the docs and examples beside the code.
#![allow(
    clippy::disallowed_macros,
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "every test of the command runs the real `urepo`, or reads the docs, on a real disk"
)]

mod command;
mod contracts;
mod docs;
mod examples;
mod support;

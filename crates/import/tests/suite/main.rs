//! The tests of `urepo-import`: the translation in the simulator, the
//! contracts of its view and errors, and the built binary on a real disk.
#![allow(
    clippy::disallowed_macros,
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "goldens and the runs of the binary use a real disk, and `UREPO_BLESS` is read from the real environment"
)]

mod command;
mod contracts;
mod mise;
mod support;

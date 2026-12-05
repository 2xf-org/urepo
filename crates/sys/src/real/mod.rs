//! The real world: the standard library for files, Tokio for processes and
//! timers, and an HTTP client on rustls.

mod below;
mod child;
mod files;
mod machine;
mod network;
mod run;
mod signals;

pub use machine::Real;
pub use run::run;
pub use std::process::ExitCode;

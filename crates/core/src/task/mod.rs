//! Tasks: what changed, the order of tasks, and the cache of their results.

mod cache;
mod error;
mod inputs;
mod order;
mod outcome;
mod reason;
mod runner;
mod select;

pub use error::TaskError;
pub use outcome::{Finished, Planned, State};
pub use reason::Reason;
pub use runner::Runner;
pub use select::select;

#[cfg(test)]
mod tests;

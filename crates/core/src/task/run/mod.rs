//! Running tasks: the words of `urepo run`, the order of `after` and `^`,
//! the install of each workspace, and the run, with tasks as futures polled
//! together.

mod error;
pub(crate) mod order;
mod outcome;
mod runner;
mod select;

pub use error::TaskError;
pub use outcome::{Finished, Planned, Shard, State};
pub use runner::{Options, Parts, Runner};
pub use select::select;

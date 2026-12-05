//! Running tasks: the words of `urepo run`, the order of `after` and `^`,
//! the units that start one process each, the install of each workspace,
//! and the run, with tasks as futures polled together.

mod error;
mod install;
mod lock;
pub(crate) mod order;
mod outcome;
mod process;
mod runner;
mod select;
mod units;
mod watch;

pub use error::TaskError;
pub use outcome::{Finished, Planned, Row, State};
pub use process::plain;
pub use runner::{Options, Parts, Runner};
pub use select::select;
pub use watch::Picture;

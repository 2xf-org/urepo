//! The Task primitive, and the seams of `task/` and `git/`.
//!
//! - `task/run/` orders and runs tasks, as [`Tasks`](crate::Tasks).
//! - `task/change/` knows what a task reads, its key, and why it runs again,
//!   as [`Keys`](crate::Keys).
//! - `task/cache/` keeps the results of tasks, as
//!   [`Results`](crate::Results), and shares them through a
//!   [`Bucket`](crate::Bucket).
//! - `git/` reads the commits of `main`, as [`History`](crate::History).

mod cache;
mod change;
mod history;
mod name;
mod run;

pub use cache::*;
pub use change::*;
pub use history::*;
pub use name::*;
pub use run::*;

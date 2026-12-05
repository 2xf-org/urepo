//! Tasks, in three parts that meet only through the seams of `urepo-api`:
//!
//! - [`change`] knows what a task reads, its key, and why it runs again, as
//!   [`Keys`](urepo_api::Keys).
//! - [`run`] chooses, orders, and runs tasks, as
//!   [`Tasks`](urepo_api::Tasks).
//! - [`cache`] keeps the results of tasks, as
//!   [`Results`](urepo_api::Results).

pub mod cache;
pub mod change;
pub mod run;

#[cfg(test)]
mod tests;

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

use urepo_api::{Ports, Tools};

use crate::checkout::Checkout;
use crate::task::cache::Cache;
use crate::task::change::Change;
use crate::task::run::{Parts, Runner};

/// Calls `body` with the runner of the tasks of `checkout`, joined from the
/// parts of `task/`, with `tools` and `ports`.
pub async fn run_with<T>(
    checkout: &Checkout<'_>,
    tools: &dyn Tools,
    ports: &dyn Ports,
    body: impl AsyncFnOnce(&Runner<'_>) -> T,
) -> T {
    let sys = checkout.sys;
    let keys = Change::new(
        sys,
        checkout.root,
        checkout.config,
        checkout.projects,
        checkout.files,
        tools,
    );
    let results = Cache::new(sys, checkout.home.join("cache"), checkout.root);
    let parts = Parts {
        keys: &keys,
        results: &results,
        tools,
        ports,
    };
    let runner = Runner::new(
        sys,
        checkout.root,
        checkout.config,
        checkout.projects,
        checkout.tracked,
        parts,
    );
    body(&runner).await
}

#[cfg(test)]
mod tests;

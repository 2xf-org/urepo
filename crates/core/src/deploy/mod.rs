//! Deploys: what each environment runs, the two rules, the order of a
//! deploy of several projects, and one deploy of a project to an
//! environment at a time. [`build`] makes, finds, and keeps the builds, as
//! [`Builds`](urepo_api::Builds), and the rest of `deploy/` reaches it only
//! through that seam.

pub mod build;
mod deployer;
mod error;
mod rules;
mod status;
mod step;

pub use deployer::Deployer;
pub use error::DeployError;
pub use status::{Cell, Row};
pub use step::{Action, Commits, Deploys, Held, Options, Step, Why};

#[cfg(test)]
mod tests;

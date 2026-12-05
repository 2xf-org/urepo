//! Deploys: what each environment runs, the two rules, the order of a
//! deploy of several projects, and one deploy of a project to an
//! environment at a time. [`build`] makes, finds, and keeps the builds, as
//! [`Builds`](urepo_api::Builds), and the rest of `deploy/` reaches it only
//! through that seam.

mod all;
pub mod build;
mod commands;
mod deployer;
mod error;
mod rules;
mod run;
mod status;
mod step;

pub use deployer::Deployer;
pub use error::DeployError;
pub use status::{Cell, Row};
pub use step::{Action, Commits, Deploys, Held, Options, Source, Step, Why};

use urepo_api::{Config, Project};

/// Whether `project` gets one build for each environment: the `build` of
/// the commands that deploy it names `{environment}`.
#[must_use]
pub fn builds_for_each_environment(config: &Config, project: &Project) -> bool {
    let Some(written) = &project.deploy else {
        return false;
    };
    let own = &written.commands;
    if !own.build.is_empty() || !own.run.is_empty() || !own.keep.is_empty() {
        return commands::Commands::per_environment(own);
    }
    written
        .extension
        .as_deref()
        .and_then(|name| config.deploys.get(name))
        .is_some_and(commands::Commands::per_environment)
}

#[cfg(test)]
mod tests;

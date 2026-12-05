//! The checks: the check workflow, and the marks that its runs on `main`
//! leave.

mod marks;
mod workflow;

use urepo_api::{Commit, Config, ExtensionError, ForgeChecks, ForgeFile, Marks, Project};
use urepo_sys::{BoxFuture, Sys};

use crate::{GitHub, deploy};

impl ForgeChecks for GitHub {
    fn checks(
        &self,
        _sys: &dyn Sys,
        config: &Config,
        projects: &[Project],
    ) -> Result<Vec<ForgeFile>, ExtensionError> {
        Ok(vec![
            workflow::file(config, projects),
            deploy::file(config, projects),
        ])
    }

    fn marks<'a>(
        &'a self,
        sys: &'a dyn Sys,
        commit: &'a Commit,
    ) -> BoxFuture<'a, Result<Option<Marks>, ExtensionError>> {
        Box::pin(async move { marks::read(&self.api(sys).await?, commit).await })
    }
}

#[cfg(test)]
mod tests;

//! The checks: the check workflow, the marks that its runs on `main` leave,
//! and the rules of GitHub that let only `main` deploy.

mod marks;
mod rules;
mod workflow;

use urepo_api::{
    Commit, Config, ExtensionError, ForgeChecks, ForgeFile, ForgeRules, Marks, Project,
};
use urepo_sys::{BoxFuture, Sys};

use crate::{GitHub, deploy};

impl ForgeChecks for GitHub {
    /// The check workflow, and the deploy workflow when the file names
    /// environments.
    fn checks(
        &self,
        _sys: &dyn Sys,
        config: &Config,
        projects: &[Project],
    ) -> Result<Vec<ForgeFile>, ExtensionError> {
        let mut files = vec![workflow::file(config, projects)];
        if !config.environments.is_empty() {
            deploy::check_secrets(config, projects)?;
            files.push(deploy::file(config, projects));
        }
        Ok(files)
    }

    fn marks<'a>(
        &'a self,
        sys: &'a dyn Sys,
        commit: &'a Commit,
    ) -> BoxFuture<'a, Result<Option<Marks>, ExtensionError>> {
        Box::pin(async move { marks::read(&self.api(sys).await?, commit).await })
    }

    fn rules(&self, config: &Config) -> Option<ForgeRules> {
        rules::of(config)
    }
}

#[cfg(test)]
mod tests;

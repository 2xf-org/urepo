//! The checks an extension offers for one project.

use urepo_sys::Sys;

use crate::extension::ExtensionError;
use crate::model::Project;

/// Extra checks of `urepo config check` that an extension answers for a
/// project, such as the base images of the `docker` extension.
pub trait ProjectChecks: Send + Sync {
    /// What the extension found in the files of `project`, which is nothing
    /// when the project has nothing of the extension's.
    ///
    /// # Errors
    ///
    /// When the extension cannot read what it checks.
    fn check(&self, sys: &dyn Sys, project: &Project) -> Result<ProjectFindings, ExtensionError>;
}

/// What an extension found in one project's files, each sentence written
/// `path:line: sentence`, or `path: sentence` when it has no line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectFindings {
    /// What does not hold, which fails the check.
    pub problems: Vec<String>,
    /// What a person should know, which does not fail it.
    pub notes: Vec<String>,
}

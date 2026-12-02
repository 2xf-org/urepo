//! The checks an extension offers for one project.

use urepo_sys::Sys;

use crate::config::FileCheck;
use crate::extension::ExtensionError;
use crate::model::Project;

/// Extra checks of `urepo config check` that an extension answers for a
/// project, such as the floating base images of the `docker` extension.
pub trait ProjectChecks: Send + Sync {
    /// The files of `project` that the extension checked, each with its
    /// problems, or none when the project has nothing of the extension's.
    ///
    /// # Errors
    ///
    /// When the extension cannot read what it checks.
    fn check(&self, sys: &dyn Sys, project: &Project) -> Result<Vec<FileCheck>, ExtensionError>;
}

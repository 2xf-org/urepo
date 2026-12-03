//! The extensions `urepo` can build, which `urepo-ext` provides.

use crate::config::Configuration;
use crate::extension::extension::Extension;
use crate::model::ExtensionName;

/// The extensions `urepo` can build: the names of the built-in ones, which no local extension may
/// take, and every extension of a configuration.
#[derive(Clone, Copy)]
pub struct ExtensionCatalog<'call> {
    /// The names of the built-in extensions.
    pub built_in_names: &'call [ExtensionName],
    /// Every extension of the configuration given: the built-in ones, then one per local
    /// extension file.
    pub available: &'call (dyn Fn(&Configuration) -> Vec<Box<dyn Extension>> + Send + Sync),
}

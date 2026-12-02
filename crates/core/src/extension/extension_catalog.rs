//! The extensions `urepo` can build, which `urepo-ext` provides.

use std::path::Path;

use crate::config::Configuration;
use crate::extension::extension::Extension;
use crate::model::ExtensionName;

/// The extensions `urepo` can build: the names of the built-in ones, which no local extension may
/// take, the built-in ones for a folder, which `urepo config init` asks, and every extension
/// available to a configuration, from which the root file enables some.
#[derive(Clone, Copy)]
pub struct ExtensionCatalog<'call> {
    /// The names of the built-in extensions.
    pub built_in_names: &'call [ExtensionName],
    /// The built-in extensions, for the folder given.
    pub built_in: &'call (dyn Fn(&Path) -> Vec<Box<dyn Extension>> + Send + Sync),
    /// Every extension available to the configuration given: the built-in ones, then one per
    /// local extension file.
    pub available: &'call (dyn Fn(&Configuration) -> Vec<Box<dyn Extension>> + Send + Sync),
}

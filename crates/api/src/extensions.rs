//! The extensions that a urepo has.

use crate::deploy::Deploy;
use crate::forge::Forge;
use crate::language::Language;
use crate::services::Services;

/// The extensions that the command gives the core.
pub struct Extensions {
    /// The language extensions.
    pub languages: Vec<Box<dyn Language>>,
    /// The deploy extensions.
    pub deploys: Vec<Box<dyn Deploy>>,
    /// The forge.
    pub forge: Box<dyn Forge>,
    /// The extensions that start and stop local services.
    pub services: Vec<Box<dyn Services>>,
}

impl Extensions {
    /// The deploy extension named `name`, as `deploy = "<name>"` writes it.
    #[must_use]
    pub fn deploy(&self, name: &str) -> Option<&dyn Deploy> {
        self.deploys
            .iter()
            .find(|deploy| deploy.name() == name)
            .map(Box::as_ref)
    }
}

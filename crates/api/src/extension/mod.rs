//! The extensions that a urepo has, and the JSON of the questions of
//! Language and Deploy for an extension that is a program, in [`question`].

pub mod question;

use crate::{Deploy, Forge, Language, Services};

/// The extensions that the command gives the core.
pub struct Extensions {
    /// Each language extension, in the order that `find` asks them.
    pub languages: Vec<Box<dyn Language>>,
    /// Each deploy extension, by the name that `deploy` writes.
    pub deploys: Vec<Box<dyn Deploy>>,
    /// The one forge of the repository.
    pub forge: Box<dyn Forge>,
    /// The one way to start local services.
    pub services: Box<dyn Services>,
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

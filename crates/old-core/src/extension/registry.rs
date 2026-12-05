//! The extensions of a workspace.

use std::fmt;

use crate::extension::extension::Extension;
use crate::model::ExtensionName;

/// The extensions of a workspace: the built-in ones, then one per local
/// extension file, less those the root file skips.
pub struct Registry {
    extensions: Vec<Box<dyn Extension>>,
}

impl Registry {
    /// The registry of `extensions`, in their order.
    #[must_use]
    pub fn new(extensions: Vec<Box<dyn Extension>>) -> Self {
        Self { extensions }
    }

    /// The extensions, in order.
    pub fn iter(&self) -> impl Iterator<Item = &dyn Extension> {
        self.extensions.iter().map(Box::as_ref)
    }

    /// The extension named `name`.
    #[must_use]
    pub fn get(&self, name: &ExtensionName) -> Option<&dyn Extension> {
        self.iter().find(|extension| extension.name() == name)
    }

    /// How many extensions there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.extensions.len()
    }

    /// Whether there is no extension.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.extensions.is_empty()
    }
}

/// Writes the names of the extensions.
impl fmt::Debug for Registry {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_list()
            .entries(self.iter().map(|extension| extension.name().as_str()))
            .finish()
    }
}

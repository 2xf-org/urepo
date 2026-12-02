//! The enabled extensions, in the order the root file names them.

use std::fmt;

use crate::error::Error;
use crate::extension::extension::Extension;
use crate::extension::extension_error::ExtensionError;
use crate::model::ExtensionName;

/// The extensions the root file enables. The command builds every built-in
/// extension and one per local extension file, and the registry keeps the
/// enabled ones in the order of `extensions`.
pub struct Registry {
    extensions: Vec<Box<dyn Extension>>,
}

impl Registry {
    /// The registry of the extensions named in `enabled`, taken from
    /// `available`, in the order of `enabled`. Extensions not enabled are
    /// dropped.
    ///
    /// # Errors
    ///
    /// [`ExtensionError::Unavailable`] for the first enabled name that
    /// `available` lacks.
    pub fn new(
        enabled: &[ExtensionName],
        available: Vec<Box<dyn Extension>>,
    ) -> Result<Self, Error> {
        let mut available: Vec<Option<Box<dyn Extension>>> =
            available.into_iter().map(Some).collect();
        let mut extensions = Vec::with_capacity(enabled.len());
        for name in enabled {
            let found = available
                .iter_mut()
                .find(|candidate| {
                    candidate
                        .as_ref()
                        .is_some_and(|extension| extension.name() == name)
                })
                .and_then(Option::take);
            let extension =
                found.ok_or_else(|| ExtensionError::Unavailable { name: name.clone() })?;
            extensions.push(extension);
        }
        Ok(Self { extensions })
    }

    /// The enabled extensions, in order.
    pub fn iter(&self) -> impl Iterator<Item = &dyn Extension> {
        self.extensions.iter().map(Box::as_ref)
    }

    /// The enabled extension named `name`.
    #[must_use]
    pub fn get(&self, name: &ExtensionName) -> Option<&dyn Extension> {
        self.iter().find(|extension| extension.name() == name)
    }

    /// How many extensions are enabled.
    #[must_use]
    pub fn len(&self) -> usize {
        self.extensions.len()
    }

    /// Whether no extension is enabled.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.extensions.is_empty()
    }
}

/// Writes the names of the enabled extensions.
impl fmt::Debug for Registry {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_list()
            .entries(self.iter().map(|extension| extension.name().as_str()))
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use urepo_sys::Sys;

    use super::*;
    use crate::extension::extension::Reply;
    use crate::extension::message::{InstancesAnswer, InstancesRequest, MessageVersion};

    /// An extension that answers only `instances`, with its own name.
    struct Named(ExtensionName);

    impl Extension for Named {
        fn name(&self) -> &ExtensionName {
            &self.0
        }

        fn schema(&self) -> u32 {
            1
        }

        fn instances<'call>(
            &'call self,
            _: &'call dyn Sys,
            _: &'call InstancesRequest,
        ) -> Reply<'call, InstancesAnswer> {
            let answer = InstancesAnswer {
                v: MessageVersion,
                instances: vec![self.0.as_str().parse().unwrap()],
            };
            Box::pin(async move { Ok(Some(answer)) })
        }
    }

    fn named(name: &str) -> Box<dyn Extension> {
        Box::new(Named(name.parse().unwrap()))
    }

    fn names(names: &[&str]) -> Vec<ExtensionName> {
        names.iter().map(|name| name.parse().unwrap()).collect()
    }

    #[test]
    fn the_registry_keeps_the_root_files_order() {
        let available = vec![named("js"), named("cargo"), named("uv")];
        let registry = Registry::new(&names(&["uv", "cargo"]), available).unwrap();
        let order: Vec<&str> = registry
            .iter()
            .map(|extension| extension.name().as_str())
            .collect();
        assert_eq!(order, ["uv", "cargo"]);
        assert!(registry.get(&"js".parse().unwrap()).is_none());
    }

    #[test]
    fn an_enabled_extension_that_is_missing_is_an_error() {
        let error = Registry::new(&names(&["cmake"]), vec![named("cargo")]).unwrap_err();
        assert_eq!(
            error,
            Error::Extension(ExtensionError::Unavailable {
                name: "cmake".parse().unwrap()
            })
        );
    }

    #[test]
    fn the_registry_prints_its_names() {
        let registry = Registry::new(&names(&["cargo"]), vec![named("cargo")]).unwrap();
        assert_eq!(format!("{registry:?}"), r#"["cargo"]"#);
    }
}

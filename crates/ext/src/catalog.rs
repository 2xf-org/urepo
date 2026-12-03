//! The extensions compiled into `urepo`, and the ones a workspace adds.

use urepo_core::config::Configuration;
use urepo_core::extension::Extension;
use urepo_core::model::ExtensionName;

use crate::asking;
use crate::{Cargo, Docker, Js, Local, Pulumi, Uv};

/// The names of the built-in extensions, in the order a workspace asks them.
const BUILT_IN: [&str; 5] = ["cargo", "uv", "js", "docker", "pulumi"];

/// The names of every built-in extension, which a local extension may not
/// take. Pass them to `Configuration::load`.
#[must_use]
pub fn built_in_names() -> Vec<ExtensionName> {
    BUILT_IN.iter().map(|text| asking::name(text)).collect()
}

/// Every extension of `configuration`: the built-in ones, then one local
/// extension per extension file. The session leaves out those
/// `[workspace] skip` names.
#[must_use]
pub fn available(configuration: &Configuration) -> Vec<Box<dyn Extension>> {
    let root = &configuration.folder;
    let registry = configuration.workspace().store.images;
    let built_in: [Box<dyn Extension>; 5] = [
        Box::new(Cargo::new(root)),
        Box::new(Uv::new(root)),
        Box::new(Js::new(root)),
        Box::new(Docker::new(root, registry.as_deref())),
        Box::new(Pulumi::new()),
    ];
    let local = configuration
        .extensions
        .iter()
        .map(|file| Box::new(Local::new(file.clone(), root)) as Box<dyn Extension>);
    built_in.into_iter().chain(local).collect()
}

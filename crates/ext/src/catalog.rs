//! The extensions compiled into `urepo`, and the ones a workspace adds.

use std::path::Path;

use urepo_core::config::Configuration;
use urepo_core::extension::Extension;
use urepo_core::model::ExtensionName;

use crate::asking;
use crate::{Cargo, Compose, Docker, Github, Js, Local, Pulumi, Uv};

/// Builds a built-in extension for the workspace at a root.
type Build = fn(&Path) -> Box<dyn Extension>;

/// Built-in extensions compiled into `urepo`. Adding an extension is one line here.
const BUILT_IN: [(&str, Build); 7] = [
    ("cargo", |root| Box::new(Cargo::new(root))),
    ("uv", |root| Box::new(Uv::new(root))),
    ("js", |root| Box::new(Js::new(root))),
    ("docker", |root| Box::new(Docker::new(root))),
    ("compose", |_| Box::new(Compose::new())),
    ("github", |root| Box::new(Github::new(root))),
    ("pulumi", |_| Box::new(Pulumi::new())),
];

/// The names of every built-in extension, which a local extension may not
/// take. Pass them to `Configuration::load`.
#[must_use]
pub fn built_in_names() -> Vec<ExtensionName> {
    BUILT_IN
        .iter()
        .map(|(text, _)| asking::name(text))
        .collect()
}

/// The built-in extensions for the folder `root`, which need no
/// configuration. `urepo config init` asks them what the folder holds before a
/// root file exists.
#[must_use]
pub fn built_in(root: &Path) -> Vec<Box<dyn Extension>> {
    BUILT_IN.iter().map(|(_, build)| build(root)).collect()
}

/// Every extension available to `configuration`: the built-in ones, then one
/// local extension per extension file. The root file enables some of them
/// through `Registry::new`.
#[must_use]
pub fn available(configuration: &Configuration) -> Vec<Box<dyn Extension>> {
    let local = configuration.extensions.iter().map(|file| {
        Box::new(Local::new(file.clone(), &configuration.folder)) as Box<dyn Extension>
    });
    built_in(&configuration.folder)
        .into_iter()
        .chain(local)
        .collect()
}

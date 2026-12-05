//! The view of `urepo config show`: the header of the workspace.

use serde::Serialize;

use crate::config::configuration::Configuration;
use crate::error::Exits;
use crate::model::{Environment, StoreSettings, Version, WorkspaceName};

/// The workspace's name, the `urepo` it pins, its store, and its
/// environments. `urepo project list` and `urepo task list` show the rest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ConfigShowView {
    /// The version of the view.
    pub v: u32,
    /// The workspace's name.
    pub name: WorkspaceName,
    /// The version of `urepo` the workspace pins.
    pub urepo: Version,
    /// Where results live.
    pub store: StoreSettings,
    /// The environments in chain order.
    pub environments: Vec<Environment>,
}

impl Configuration {
    /// The view of `urepo config show`.
    #[must_use]
    pub fn config_show(&self) -> ConfigShowView {
        let workspace = self.workspace();
        ConfigShowView {
            v: 1,
            name: workspace.name,
            urepo: workspace.urepo,
            store: workspace.store,
            environments: workspace.environments,
        }
    }
}

impl Exits for ConfigShowView {}

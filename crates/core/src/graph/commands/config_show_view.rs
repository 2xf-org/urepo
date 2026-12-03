//! The view of `urepo config show`: the configuration as urepo resolved it.

use serde::Serialize;

use crate::config::{Configuration, ExtensionFile};
use crate::error::Exits;
use crate::graph::graph::Graph;
use crate::model::{Project, Workspace};

/// The workspace with its defaults applied, its local extensions, and its
/// projects.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ConfigShowView {
    /// The version of the view.
    pub v: u32,
    /// The workspace, with environments in chain order.
    pub workspace: Workspace,
    /// The local extensions, as written.
    pub extensions: Vec<ExtensionFile>,
    /// The projects, as the graph resolved them.
    pub projects: Vec<Project>,
}

impl Graph {
    /// The view of `urepo config show`: the workspace of `configuration`, its
    /// local extensions, and the projects of this graph.
    #[must_use]
    pub fn config_show(&self, configuration: &Configuration) -> ConfigShowView {
        ConfigShowView {
            v: 1,
            workspace: configuration.workspace(),
            extensions: configuration.extensions.clone(),
            projects: self.projects().cloned().collect(),
        }
    }
}

impl Exits for ConfigShowView {}

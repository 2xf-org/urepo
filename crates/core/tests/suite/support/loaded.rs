//! A workspace loaded as the command loads it: its configuration, graph,
//! extensions and tools, and the scheduler over its store.

use std::path::Path;

use urepo_core::Error;
use urepo_core::config::Configuration;
use urepo_core::extension::{Extension, Registry};
use urepo_core::graph::Graph;
use urepo_core::model::ExtensionName;
use urepo_core::run::Scheduler;
use urepo_core::store::WorkspaceStore;
use urepo_core::tool::{Catalog, Toolbox};
use urepo_sys::Sys;

use super::world::ROOT;

/// The configuration, graph, extensions and tools of the workspace at `ROOT`.
pub(crate) struct Loaded {
    pub(crate) configuration: Configuration,
    pub(crate) graph: Graph,
    pub(crate) registry: Registry,
    pub(crate) tools: Toolbox,
}

impl Loaded {
    /// Loads the workspace, with `available` as the extensions the root
    /// file may enable.
    pub(crate) async fn new(
        sys: &dyn Sys,
        available: Vec<Box<dyn Extension>>,
    ) -> Result<Self, Error> {
        Self::at(sys, Path::new(ROOT), available).await
    }

    /// Loads the workspace whose root is `root`.
    pub(crate) async fn at(
        sys: &dyn Sys,
        root: &Path,
        available: Vec<Box<dyn Extension>>,
    ) -> Result<Self, Error> {
        let names: Vec<ExtensionName> = available
            .iter()
            .map(|extension| extension.name().clone())
            .collect();
        let configuration = Configuration::load(sys, root, &names)?;
        let registry = Registry::new(&configuration.workspace().extensions, available)?;
        let graph = Graph::load(sys, &configuration, &registry).await?;
        let tools = Toolbox::load(
            sys,
            graph.workspace(),
            &configuration.lock,
            &Catalog::with_local(&configuration.tools),
            sys.platform(),
        )?;
        Ok(Self {
            configuration,
            graph,
            registry,
            tools,
        })
    }

    /// The store of the workspace.
    pub(crate) fn store<'sys>(&self, sys: &'sys dyn Sys) -> Result<WorkspaceStore<'sys>, Error> {
        WorkspaceStore::open(
            sys,
            &self.graph.workspace().store,
            self.graph.workspace().main_branch(),
        )
    }

    /// The scheduler over `store`.
    pub(crate) fn scheduler<'call>(
        &'call self,
        store: &'call WorkspaceStore<'call>,
    ) -> Scheduler<'call> {
        Scheduler::new(&self.graph, &self.registry, &self.tools, store)
    }
}

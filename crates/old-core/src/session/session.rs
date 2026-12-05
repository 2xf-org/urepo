//! A workspace opened once: each stage of loading it is built the first time a command asks,
//! and kept.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use urepo_sys::Sys;

use crate::config::{Configuration, FileCheck};
use crate::error::Error;
use crate::extension::{Extension, ExtensionCatalog, Registry};
use crate::graph::Graph;
use crate::run::Scheduler;
use crate::session::outside::Outside;
use crate::stack::Stacks;
use crate::store::WorkspaceStore;
use crate::tool::{Catalog, Toolbox};

/// The workspace that holds a folder, loaded in stages: its configuration, its extensions, its
/// graph, the tools of this machine and its store, with the scheduler
/// and the stacks over them. Each stage is built the first time it is asked for, and a stage
/// that fails is asked again the next time.
pub struct Session<'call> {
    sys: &'call dyn Sys,
    folder: PathBuf,
    catalog: ExtensionCatalog<'call>,
    outside: Outside<'call>,
    configuration: OnceLock<Configuration>,
    registry: OnceLock<Registry>,
    graph: OnceLock<Graph>,
    tool_catalog: OnceLock<Catalog>,
    toolbox: OnceLock<Toolbox>,
    store: OnceLock<WorkspaceStore<'call>>,
}

impl<'call> Session<'call> {
    /// The session of the workspace that holds `folder`, building extensions from `catalog`
    /// and reaching the world beyond the files through `outside`. Nothing is read yet.
    #[must_use]
    pub fn open(
        sys: &'call dyn Sys,
        folder: &Path,
        catalog: ExtensionCatalog<'call>,
        outside: Outside<'call>,
    ) -> Self {
        Self {
            sys,
            folder: folder.to_path_buf(),
            catalog,
            outside,
            configuration: OnceLock::new(),
            registry: OnceLock::new(),
            graph: OnceLock::new(),
            tool_catalog: OnceLock::new(),
            toolbox: OnceLock::new(),
            store: OnceLock::new(),
        }
    }

    /// A session over `graph`, resolved elsewhere, whose extensions are
    /// `registry`; it builds no other extension. Exported for the suite: the
    /// release simulation resolves one graph for every simulated machine.
    #[must_use]
    pub fn resolved(
        sys: &'call dyn Sys,
        graph: Graph,
        registry: Registry,
        outside: Outside<'call>,
    ) -> Self {
        let session = Self::open(
            sys,
            &graph.workspace().folder,
            ExtensionCatalog {
                built_in_names: &[],
                available: &no_available,
            },
            outside,
        );
        session.registry.get_or_init(|| registry);
        session.graph.get_or_init(|| graph);
        session
    }

    /// The session with `store` as the workspace's store. Exported for the
    /// suite: two simulated machines share one world and keep their stores
    /// apart.
    #[must_use]
    pub fn with_store(self, store: WorkspaceStore<'call>) -> Self {
        self.store.get_or_init(|| store);
        self
    }

    /// The world.
    #[must_use]
    pub fn sys(&self) -> &'call dyn Sys {
        self.sys
    }

    /// The folder the session was opened in, which a workspace holds.
    #[must_use]
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// The extensions `urepo` can build.
    #[must_use]
    pub const fn catalog(&self) -> ExtensionCatalog<'call> {
        self.catalog
    }

    /// The capabilities beyond the files that the session holds.
    #[must_use]
    pub const fn outside(&self) -> Outside<'call> {
        self.outside
    }

    /// The configuration of the workspace that holds the folder.
    ///
    /// # Errors
    ///
    /// When there is no workspace, or a file is wrong or unreadable.
    pub fn configuration(&self) -> Result<&Configuration, Error> {
        if let Some(configuration) = self.configuration.get() {
            return Ok(configuration);
        }
        let loaded = Configuration::load(self.sys, &self.folder, self.catalog.built_in_names)?;
        Ok(self.configuration.get_or_init(|| loaded))
    }

    /// The configuration as [`Session::configuration`] loads it, for
    /// `urepo tool lock`, which replaces the lock file: the lock file's
    /// problems are left out, and one with problems counts as empty. The
    /// session keeps it for every later stage.
    ///
    /// # Errors
    ///
    /// When there is no workspace, or a file other than the lock file is
    /// wrong or unreadable.
    pub fn configuration_to_replace_lock(&self) -> Result<&Configuration, Error> {
        if let Some(configuration) = self.configuration.get() {
            return Ok(configuration);
        }
        let loaded = Configuration::load_to_replace_lock(
            self.sys,
            &self.folder,
            self.catalog.built_in_names,
        )?;
        Ok(self.configuration.get_or_init(|| loaded))
    }

    /// Every file of the configuration checked, each with its problems, and the configuration
    /// when the root file has none, which the session then keeps.
    ///
    /// # Errors
    ///
    /// When there is no workspace or a file cannot be read.
    pub(crate) fn checked_configuration(
        &self,
    ) -> Result<(Vec<FileCheck>, Option<&Configuration>), Error> {
        let (files, configuration) =
            Configuration::check_and_load(self.sys, &self.folder, self.catalog.built_in_names)?;
        let kept = configuration.map(|loaded| self.configuration.get_or_init(|| loaded));
        Ok((files, kept))
    }

    /// Every extension of the workspace: the built-in ones and one per local
    /// extension file, less those `[workspace] skip` names.
    ///
    /// # Errors
    ///
    /// When the configuration cannot be loaded.
    pub fn registry(&self) -> Result<&Registry, Error> {
        if let Some(registry) = self.registry.get() {
            return Ok(registry);
        }
        let configuration = self.configuration()?;
        let skip = configuration.workspace().skip;
        let built = Registry::new(
            (self.catalog.available)(configuration)
                .into_iter()
                .filter(|extension| !skip.contains(extension.name()))
                .collect(),
        );
        Ok(self.registry.get_or_init(|| built))
    }

    /// The graph of the workspace, resolved through its extensions.
    ///
    /// # Errors
    ///
    /// When the configuration cannot be loaded, or project discovery and graph validation fail.
    pub async fn graph(&self) -> Result<&Graph, Error> {
        if let Some(graph) = self.graph.get() {
            return Ok(graph);
        }
        let loaded = Graph::load(self.sys, self.configuration()?, self.registry()?).await?;
        Ok(self.graph.get_or_init(|| loaded))
    }

    /// The catalog of the workspace's tools: the bundled one and its tool files.
    ///
    /// # Errors
    ///
    /// When the configuration cannot be loaded.
    pub fn tool_catalog(&self) -> Result<&Catalog, Error> {
        if let Some(catalog) = self.tool_catalog.get() {
            return Ok(catalog);
        }
        let built = Catalog::with_local(&self.configuration()?.tools);
        Ok(self.tool_catalog.get_or_init(|| built))
    }

    /// The tools of the workspace on this machine, as the lock pins them for its platform.
    ///
    /// # Errors
    ///
    /// When the configuration cannot be loaded or the machine has no home folder.
    pub fn toolbox(&self) -> Result<&Toolbox, Error> {
        if let Some(toolbox) = self.toolbox.get() {
            return Ok(toolbox);
        }
        let configuration = self.configuration()?;
        let loaded = Toolbox::load(
            self.sys,
            &configuration.workspace(),
            &configuration.lock,
            self.tool_catalog()?,
            self.sys.platform(),
        )?;
        Ok(self.toolbox.get_or_init(|| loaded))
    }

    /// The store of the workspace: the local store, and the remote one when `[store] remote`
    /// names it.
    ///
    /// # Errors
    ///
    /// When the configuration cannot be loaded or the store cannot be opened.
    pub fn store(&self) -> Result<&WorkspaceStore<'call>, Error> {
        if let Some(store) = self.store.get() {
            return Ok(store);
        }
        let workspace = self.configuration()?.workspace();
        let opened = WorkspaceStore::open(self.sys, &workspace.store, workspace.main_branch())?;
        Ok(self.store.get_or_init(|| opened))
    }

    /// The scheduler over the graph, the registry, the toolbox and the store.
    ///
    /// # Errors
    ///
    /// When one of them cannot be built.
    pub async fn scheduler(&self) -> Result<Scheduler<'_>, Error> {
        let graph = self.graph().await?;
        Ok(Scheduler::new(
            graph,
            self.registry()?,
            self.toolbox()?,
            self.store()?,
        ))
    }

    /// The stacks of the workspace's worktree, run by the session's stack driver.
    ///
    /// # Errors
    ///
    /// When the graph cannot be resolved.
    pub async fn stacks(&self) -> Result<Stacks<'_>, Error> {
        Ok(Stacks::new(
            self.sys,
            self.graph().await?,
            self.outside.stacks,
        ))
    }
}

/// No available extension, for a session over a resolved graph.
fn no_available(_: &Configuration) -> Vec<Box<dyn Extension>> {
    Vec::new()
}

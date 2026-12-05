//! The repository that the command works on, read once for each command.

use std::path::{Path, PathBuf};

use urepo_api::{Config, Extensions, FILE, Project};
use urepo_core::config::{self, ConfigError};
use urepo_core::task::cache::Cache;
use urepo_core::task::change::Change;
use urepo_core::task::run::{Parts, Runner};
use urepo_core::{extension, git, project, service, tool};
use urepo_sys::Sys;

use crate::extensions;
use crate::failure::Failure;

/// A repository, with what urepo found in it.
pub(crate) struct Repository {
    /// The folder of `urepo.toml`.
    pub(crate) root: PathBuf,
    /// The folder that the command was started in, from the root.
    pub(crate) folder: String,
    /// `~/.urepo/cache`.
    pub(crate) cache: PathBuf,
    /// The file.
    pub(crate) config: Config,
    /// The files of the repository, from the root.
    pub(crate) files: Vec<String>,
    /// The files that git tracks, from the root.
    pub(crate) tracked: Vec<String>,
    /// The projects.
    pub(crate) projects: Vec<Project>,
    /// The extensions that ship with urepo.
    pub(crate) extensions: Extensions,
}

impl Repository {
    /// Reads the repository that holds the folder that the command was
    /// started in.
    ///
    /// # Errors
    ///
    /// When the folder is not in a git repository, when no `urepo.toml` is
    /// there or above, when the file breaks a rule, when a `urepo.toml` is
    /// below the root, and when the projects cannot be found.
    pub(crate) async fn open(sys: &dyn Sys) -> Result<Self, Failure> {
        let started = sys.current_folder()?;
        let top = git::Repository::top(sys, &started).await.map_err(|_| {
            Failure::usage("this folder is not in a git repository\n  fix: git init")
        })?;
        let root = root(sys, &started, &top)?;
        let config = config::read(sys, &root)?;
        let git = git::Repository::new(sys, root.clone());
        let files = git.files().await?;
        let tracked = git.tracked().await?;
        config::check_files(&files)?;
        let extensions = extension::load(&config, extensions::shipped(&root))
            .map_err(|error| Failure::usage(error.to_string()))?;
        let projects = project::find(sys, &root, &config, &extensions.languages, &files).await?;
        let folder = started
            .strip_prefix(&root)
            .ok()
            .map(|folder| folder.to_string_lossy().replace('\\', "/"))
            .filter(|folder| !folder.is_empty())
            .unwrap_or_else(|| ".".to_owned());
        Ok(Self {
            cache: sys.home_folder()?.join(".urepo").join("cache"),
            root,
            folder,
            config,
            files,
            tracked,
            projects,
            extensions,
        })
    }

    /// Calls `body` with the runner of the tasks of the repository, joined
    /// from the parts of the core.
    pub(crate) async fn run_with<T>(
        &self,
        sys: &dyn Sys,
        body: impl AsyncFnOnce(&Runner<'_>) -> T,
    ) -> T {
        let tools = tool::Shell::new(sys, &self.config);
        let keys = Change::new(
            sys,
            &self.root,
            &self.config,
            &self.projects,
            &self.files,
            &tools,
        );
        let results = Cache::new(sys, self.cache.clone(), &self.root);
        let parts = Parts {
            keys: &keys,
            results: &results,
            tools: &tools,
            ports: &service::Unclaimed,
            services: self.extensions.services.as_ref(),
        };
        let runner = Runner::new(
            sys,
            &self.root,
            &self.config,
            &self.projects,
            &self.tracked,
            parts,
        );
        body(&runner).await
    }
}

/// The highest folder from `started` up to `top` that holds `urepo.toml`.
fn root(sys: &dyn Sys, started: &Path, top: &Path) -> Result<PathBuf, Failure> {
    let mut found = None;
    for folder in started.ancestors() {
        if sys.metadata(&folder.join(FILE))?.is_some() {
            found = Some(folder.to_path_buf());
        }
        if folder == top {
            break;
        }
    }
    found.ok_or_else(|| ConfigError::Missing.into())
}

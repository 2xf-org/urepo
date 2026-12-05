//! The repository that the command works on, read once for each command.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use urepo_api::{Config, ExtensionError, Extensions, FILE, Job, Project};
use urepo_core::checkout::Checkout;
use urepo_core::config::{self, ConfigError};
use urepo_core::task::run::Runner;
use urepo_core::{extension, git, project, service, task, tool};
use urepo_sys::{BoxFuture, Sys};

use crate::extensions;
use crate::failure::Failure;

/// A repository, with what urepo found in it.
pub(crate) struct Repository {
    /// The folder of `urepo.toml`.
    pub(crate) root: PathBuf,
    /// The folder that the command was started in, from the root.
    pub(crate) folder: String,
    /// `~/.urepo`.
    pub(crate) home: PathBuf,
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
        Self::open_in(sys, &sys.current_folder()?).await
    }

    /// Reads the repository that holds the folder `started`.
    ///
    /// # Errors
    ///
    /// As [`open`](Self::open).
    pub(crate) async fn open_in(sys: &dyn Sys, started: &Path) -> Result<Self, Failure> {
        let started = started.to_path_buf();
        let top = git::Repository::top(sys, &started).await.map_err(|_| {
            Failure::usage("this folder is not in a git repository\n  fix: cd into the repository, or git init")
        })?;
        let root = root(sys, &started, &top)?;
        let home = sys.home_folder()?.join(".urepo");
        if real_path(sys, &home).starts_with(real_path(sys, &root)) {
            return Err(Failure::usage(format!(
                "the home folder {} is inside the repository, so urepo would read its own files as files of projects\n  fix: give urepo a HOME outside {}",
                home.display(),
                root.display()
            )));
        }
        let shipped = extensions::shipped(&root);
        let config = config::read(sys, &root, &extensions::known_to(&shipped))?;
        let git = git::Repository::new(sys, root.clone());
        let files = git.files().await?;
        let tracked = git.tracked().await?;
        let pinned = pinned_programs(sys, &root, &config, &shipped)?;
        let extensions = extension::load(sys, &root, &files, &config, shipped, &pinned)
            .map_err(|error| Failure::usage(error.to_string()))?;
        let projects = project::find(sys, &root, &config, &extensions.languages, &files).await?;
        config::check_files(&files, &projects)?;
        let folder = started
            .strip_prefix(&root)
            .ok()
            .map(|folder| folder.to_string_lossy().replace('\\', "/"))
            .filter(|folder| !folder.is_empty())
            .unwrap_or_else(|| ".".to_owned());
        Ok(Self {
            home,
            root,
            folder,
            config,
            files,
            tracked,
            projects,
            extensions,
        })
    }

    /// What the command read, for each part of the core to open its parts
    /// from.
    pub(crate) fn checkout<'a>(&'a self, sys: &'a dyn Sys) -> Checkout<'a> {
        Checkout {
            sys,
            root: &self.root,
            home: &self.home,
            config: &self.config,
            files: &self.files,
            tracked: &self.tracked,
            projects: &self.projects,
            extensions: &self.extensions,
        }
    }

    /// Calls `body` with the runner of the tasks of the repository, joined
    /// from the parts of the core.
    pub(crate) async fn run_with<T>(
        &self,
        sys: &dyn Sys,
        body: impl AsyncFnOnce(&Runner<'_>) -> T,
    ) -> T {
        let checkout = self.checkout(sys);
        let tools = tool::open(&checkout);
        let ports = service::open(&checkout);
        let history = git::Repository::new(sys, self.root.clone());
        task::run_with(&checkout, &tools, &ports, &history, body).await
    }
}

/// The highest folder from `started` up to `top` that holds `urepo.toml`.
pub(crate) fn root(sys: &dyn Sys, started: &Path, top: &Path) -> Result<PathBuf, Failure> {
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

/// The pinned tools of one repository, as its extension programs get them.
struct PinnedTools {
    root: PathBuf,
    home: PathBuf,
    config: Config,
    ci: bool,
    /// The path of each program that was asked for in this command.
    found: Mutex<BTreeMap<String, PathBuf>>,
}

impl extension::PinnedPrograms for PinnedTools {
    fn program<'a>(
        &'a self,
        sys: &'a dyn Sys,
        name: &'a str,
    ) -> BoxFuture<'a, Result<PathBuf, ExtensionError>> {
        Box::pin(async move {
            let found = || self.found.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(path) = found().get(name) {
                return Ok(path.clone());
            }
            let path =
                tool::program(sys, &self.root, &self.home, &self.config, self.ci, name).await?;
            found().insert(name.to_owned(), path.clone());
            Ok(path)
        })
    }
}

/// `path` as the disk names it: its nearest folder that is there, with no
/// link on its way, and the names below that folder, with no `.` or `..`.
fn real_path(sys: &dyn Sys, path: &Path) -> PathBuf {
    let mut plain = PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::ParentDir => {
                plain.pop();
            }
            std::path::Component::CurDir => {}
            other => plain.push(other),
        }
    }
    let mut rest = Vec::new();
    let mut at = plain.as_path();
    loop {
        if let Ok(real) = sys.real_path(at) {
            return rest.iter().rev().fold(real, |path, name| path.join(name));
        }
        match (at.parent(), at.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name.to_owned());
                at = parent;
            }
            _ => return plain,
        }
    }
}

/// The pinned tools of the repository at `root`, for the extension programs
/// that `config` pins.
pub(crate) fn pinned_programs(
    sys: &dyn Sys,
    root: &Path,
    config: &Config,
    shipped: &Extensions,
) -> Result<Arc<dyn extension::PinnedPrograms>, Failure> {
    Ok(Arc::new(PinnedTools {
        root: root.to_path_buf(),
        home: sys.home_folder()?.join(".urepo"),
        config: config.clone(),
        ci: matches!(shipped.forge.job(sys), Job::Ci { .. }),
        found: Mutex::new(BTreeMap::new()),
    }))
}

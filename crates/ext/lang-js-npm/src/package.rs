//! The parts of a `package.json` that the extension reads.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Deserialize;
use urepo_api::ExtensionError;
use urepo_sys::{Error, Sys};

/// The manifest of a project.
pub(crate) const MANIFEST: &str = "package.json";

/// A `package.json`.
#[derive(Clone, Debug, Default, Deserialize)]
pub(crate) struct Package {
    /// `name`.
    pub(crate) name: Option<String>,
    /// `workspaces`: a list of globs, or a table with `packages`.
    pub(crate) workspaces: Option<Workspaces>,
    /// `packageManager`, such as `pnpm@9.15.0`.
    #[serde(rename = "packageManager")]
    pub(crate) package_manager: Option<String>,
    /// `scripts`.
    #[serde(default)]
    pub(crate) scripts: BTreeMap<String, String>,
    /// `dependencies`.
    #[serde(default)]
    pub(crate) dependencies: BTreeMap<String, String>,
    /// `devDependencies`.
    #[serde(default, rename = "devDependencies")]
    pub(crate) dev_dependencies: BTreeMap<String, String>,
    /// `optionalDependencies`.
    #[serde(default, rename = "optionalDependencies")]
    pub(crate) optional_dependencies: BTreeMap<String, String>,
    /// `peerDependencies`.
    #[serde(default, rename = "peerDependencies")]
    pub(crate) peer_dependencies: BTreeMap<String, String>,
}

/// `workspaces`.
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub(crate) enum Workspaces {
    /// A list of globs.
    Globs(Vec<String>),
    /// A table whose `packages` are the globs.
    Table {
        /// `packages`.
        #[serde(default)]
        packages: Vec<String>,
    },
}

impl Workspaces {
    /// The globs.
    pub(crate) fn globs(&self) -> &[String] {
        match self {
            Self::Globs(globs) | Self::Table { packages: globs } => globs,
        }
    }
}

impl Package {
    /// The `package.json` at `path` from `root`, or `None` when there is none.
    ///
    /// # Errors
    ///
    /// When the file cannot be read, or is not the JSON of a package.
    pub(crate) fn read(
        sys: &dyn Sys,
        root: &Path,
        path: &str,
    ) -> Result<Option<Self>, ExtensionError> {
        let bytes = match sys.read(&root.join(path)) {
            Ok(bytes) => bytes,
            Err(Error::NotFound { .. }) => return Ok(None),
            Err(error) => {
                return Err(ExtensionError::new(format!(
                    "cannot read {path}: {error}\n  fix: give urepo the right to read {path}"
                )));
            }
        };
        serde_json::from_slice(&bytes).map(Some).map_err(|error| {
            ExtensionError::new(format!(
                "{path} cannot be read: {error}\n  fix: correct {path}"
            ))
        })
    }

    /// Each dependency of every kind, with what it asks for.
    pub(crate) fn every_dependency(&self) -> impl Iterator<Item = (&String, &String)> {
        self.dependencies
            .iter()
            .chain(&self.dev_dependencies)
            .chain(&self.optional_dependencies)
            .chain(&self.peer_dependencies)
    }
}

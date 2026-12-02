//! The workspace as `cargo metadata` describes it.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;

/// The workspace's packages and its root.
#[derive(Debug, Deserialize)]
pub struct Metadata {
    /// The folder of the root `Cargo.toml`.
    pub workspace_root: PathBuf,
    /// Every member of the workspace.
    pub packages: Vec<Package>,
}

/// One workspace package.
#[derive(Debug, Deserialize)]
pub struct Package {
    /// The name in the package's manifest, such as `urepo-core`.
    pub name: String,
    /// The absolute path of the package's `Cargo.toml`.
    pub manifest_path: PathBuf,
    /// Every dependency the manifest declares, of every kind.
    pub dependencies: Vec<Dependency>,
}

/// One declared dependency.
#[derive(Debug, Deserialize)]
pub struct Dependency {
    /// The name of the package depended on.
    pub name: String,
    /// `dev` or `build`, or `None` for a normal dependency.
    pub kind: Option<String>,
    /// The features the dependency turns on.
    #[serde(default)]
    pub features: Vec<String>,
}

impl Metadata {
    /// Runs `cargo metadata --no-deps` in the workspace.
    ///
    /// # Panics
    ///
    /// If `cargo metadata` fails, or its output does not parse.
    #[must_use]
    pub fn read() -> Self {
        let output = Command::new(env!("CARGO"))
            .args(["metadata", "--format-version", "1", "--no-deps"])
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .output()
            .expect("cargo metadata must run");
        assert!(
            output.status.success(),
            "cargo metadata failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).expect("cargo metadata output must parse")
    }
}

impl Package {
    /// The package's folder relative to `root`.
    ///
    /// # Panics
    ///
    /// If the manifest is not under `root`.
    #[must_use]
    pub fn folder(&self, root: &Path) -> &Path {
        self.manifest_path
            .parent()
            .expect("a manifest is in a folder")
            .strip_prefix(root)
            .expect("members are inside the workspace")
    }

    /// Whether the manifest declares a dependency on `name` of any kind.
    #[must_use]
    pub fn depends_on(&self, name: &str) -> bool {
        self.dependencies
            .iter()
            .any(|dependency| dependency.name == name)
    }
}

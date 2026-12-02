//! The layer policy: which workspace packages may depend on which.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::metadata::Package;

/// The contents of `layers.toml`.
#[derive(Debug, Deserialize)]
pub struct Layers {
    /// A file with no group leaves every package in no group, and the check reports each one.
    #[serde(default)]
    pub group: Vec<Group>,
}

/// A set of packages that share what they may depend on.
#[derive(Debug, Deserialize)]
pub struct Group {
    /// The name other groups use in `may_use`.
    pub name: String,
    /// Folders relative to the workspace root; a package belongs to the first group that has a
    /// folder containing its manifest.
    pub paths: Vec<PathBuf>,
    /// The groups whose packages this group may depend on, in every dependency kind.
    pub may_use: Vec<String>,
}

impl Layers {
    /// Reads the text of a `layers.toml`.
    ///
    /// # Panics
    ///
    /// If the text is not a valid `layers.toml`.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        toml_edit::de::from_str(text).expect("layers.toml must parse")
    }

    /// The group of the package whose manifest is at `manifest`, an absolute path under `root`.
    fn group_of(&self, root: &Path, manifest: &Path) -> Option<&Group> {
        let relative = manifest.strip_prefix(root).ok()?;
        self.group
            .iter()
            .find(|group| group.paths.iter().any(|path| relative.starts_with(path)))
    }

    /// One line for each way `packages` break the policy: a group that may use a group that does
    /// not exist, a package in no group, and a dependency between packages that the groups do not
    /// allow. Dependencies on packages outside the workspace are not the policy's business.
    #[must_use]
    pub fn violations(&self, root: &Path, packages: &[Package]) -> Vec<String> {
        let mut violations = Vec::new();
        for group in &self.group {
            for used in &group.may_use {
                if !self.group.iter().any(|other| &other.name == used) {
                    violations.push(format!(
                        "group '{}' may use unknown group '{used}'",
                        group.name
                    ));
                }
            }
        }

        let mut groups: BTreeMap<&str, &Group> = BTreeMap::new();
        for package in packages {
            match self.group_of(root, &package.manifest_path) {
                Some(group) => {
                    groups.insert(package.name.as_str(), group);
                }
                None => violations.push(format!(
                    "{} ({}) is in no group",
                    package.name,
                    package.manifest_path.display()
                )),
            }
        }

        for package in packages {
            let Some(group) = groups.get(package.name.as_str()) else {
                continue;
            };
            for dependency in &package.dependencies {
                let Some(used) = groups.get(dependency.name.as_str()) else {
                    continue;
                };
                if !group.may_use.contains(&used.name) {
                    violations.push(format!(
                        "{} ({}) depends on {} ({})",
                        package.name, group.name, dependency.name, used.name
                    ));
                }
            }
        }
        violations
    }
}

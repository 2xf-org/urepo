//! The parts of a `Cargo.toml` that the extension reads.

use std::collections::BTreeMap;
use std::iter;

use serde::Deserialize;
use serde::de::IgnoredAny;

/// A `Cargo.toml`.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct Manifest {
    /// `[package]`.
    pub(crate) package: Option<Package>,
    /// `[workspace]`.
    pub(crate) workspace: Option<WorkspaceTable>,
    /// `[lib]`.
    pub(crate) lib: Option<Target>,
    /// `[[bin]]`.
    #[serde(default)]
    pub(crate) bin: Vec<Target>,
    /// `[[test]]`.
    #[serde(default)]
    pub(crate) test: Vec<Target>,
    /// `[[bench]]`.
    #[serde(default)]
    pub(crate) bench: Vec<Target>,
    /// `[[example]]`.
    #[serde(default)]
    pub(crate) example: Vec<Target>,
    /// `[patch.<registry>]`: the crates that replace those of a registry or
    /// of git, by the name of the registry.
    #[serde(default)]
    pub(crate) patch: BTreeMap<String, BTreeMap<String, Dependency>>,
    /// `[replace]`: the crates that replace others, by `name:version`.
    #[serde(default)]
    pub(crate) replace: BTreeMap<String, Dependency>,
    /// `[dependencies]`, `[dev-dependencies]`, and `[build-dependencies]`.
    #[serde(flatten)]
    pub(crate) tables: DependencyTables,
    /// `[target.<platform>]`, each with its own dependency tables.
    #[serde(default)]
    pub(crate) target: BTreeMap<String, DependencyTables>,
}

/// `[package]`.
#[derive(Debug, Deserialize)]
pub(crate) struct Package {
    /// `name`.
    pub(crate) name: String,
    /// `version`, when it is written as a string.
    #[serde(default)]
    pub(crate) version: Option<Inheritable>,
    /// `workspace`: the folder of the workspace root, for a member that is
    /// not below it.
    pub(crate) workspace: Option<String>,
    /// `build`: the build script, or `false` for none.
    pub(crate) build: Option<FileOrSwitch>,
    /// `readme`.
    pub(crate) readme: Option<FileOrSwitch>,
    /// `license-file`.
    #[serde(rename = "license-file")]
    pub(crate) license_file: Option<FileOrSwitch>,
}

/// A key of `[package]` that names a file, turns a file off, or comes from
/// the workspace.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub(crate) enum FileOrSwitch {
    /// A path, from the folder of the manifest.
    File(String),
    /// `{ workspace = true }`: the value of `[workspace.package]`.
    Inherited {
        /// `workspace`.
        workspace: bool,
    },
    /// `true` or `false`.
    Switch(bool),
}

/// `[lib]`, or one entry of `[[bin]]`, `[[test]]`, `[[bench]]`, or
/// `[[example]]`.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct Target {
    /// `path`: the root file of the target, from the folder of the manifest.
    pub(crate) path: Option<String>,
}

/// `[workspace.package]`: the values that a member takes with
/// `{ workspace = true }`.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct WorkspacePackage {
    /// `readme`.
    pub(crate) readme: Option<FileOrSwitch>,
    /// `license-file`.
    #[serde(rename = "license-file")]
    pub(crate) license_file: Option<FileOrSwitch>,
}

/// A value of `[package]` that can come from the workspace.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub(crate) enum Inheritable {
    /// The value itself.
    Value(String),
    /// `{ workspace = true }`.
    Inherited(IgnoredAny),
}

/// `[workspace]`.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct WorkspaceTable {
    /// `members`: paths and globs from the folder of the root.
    #[serde(default)]
    pub(crate) members: Vec<String>,
    /// `exclude`: paths from the folder of the root.
    #[serde(default)]
    pub(crate) exclude: Vec<String>,
    /// `default-members`: paths from the folder of the root.
    #[serde(default, rename = "default-members")]
    pub(crate) default_members: Vec<String>,
    /// `[workspace.package]`.
    #[serde(default)]
    pub(crate) package: WorkspacePackage,
    /// `[workspace.dependencies]`, which a member takes with
    /// `{ workspace = true }`.
    #[serde(default)]
    pub(crate) dependencies: BTreeMap<String, Dependency>,
}

/// The three dependency tables of a manifest or of one platform.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct DependencyTables {
    /// `[dependencies]`.
    #[serde(default)]
    pub(crate) dependencies: BTreeMap<String, Dependency>,
    /// `[dev-dependencies]`.
    #[serde(default, rename = "dev-dependencies", alias = "dev_dependencies")]
    pub(crate) dev_dependencies: BTreeMap<String, Dependency>,
    /// `[build-dependencies]`.
    #[serde(default, rename = "build-dependencies", alias = "build_dependencies")]
    pub(crate) build_dependencies: BTreeMap<String, Dependency>,
}

/// One dependency: a table, or a version. A table comes first, because a
/// version takes any value.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub(crate) enum Dependency {
    /// A table, such as `{ path = "../d" }`.
    Table(DependencyTable),
    /// A version, such as `"1.0"`, which names no folder.
    Version(IgnoredAny),
}

/// The keys of a dependency table that can name a folder.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct DependencyTable {
    /// `path`, from the folder of the manifest.
    pub(crate) path: Option<String>,
    /// `package`: the name of the crate, when the key is another name.
    pub(crate) package: Option<String>,
    /// `workspace = true`: the entry of `[workspace.dependencies]` with the
    /// same name.
    #[serde(default)]
    pub(crate) workspace: bool,
}

impl Dependency {
    /// `path`, when the dependency writes one.
    pub(crate) fn path(&self) -> Option<&str> {
        match self {
            Self::Version(_) => None,
            Self::Table(table) => table.path.as_deref(),
        }
    }

    /// The name of the crate that the dependency at the key `key` names.
    pub(crate) fn crate_name<'a>(&'a self, key: &'a str) -> &'a str {
        match self {
            Self::Table(DependencyTable {
                package: Some(name),
                ..
            }) => name,
            Self::Table(_) | Self::Version(_) => key,
        }
    }

    /// Whether the dependency comes from `[workspace.dependencies]`.
    pub(crate) fn inherited(&self) -> bool {
        matches!(self, Self::Table(table) if table.workspace)
    }
}

impl Manifest {
    /// The path of each target that writes one: `[lib]`, `[[bin]]`,
    /// `[[test]]`, `[[bench]]`, and `[[example]]`.
    pub(crate) fn target_paths(&self) -> impl Iterator<Item = &str> {
        self.lib
            .iter()
            .chain(&self.bin)
            .chain(&self.test)
            .chain(&self.bench)
            .chain(&self.example)
            .filter_map(|target| target.path.as_deref())
    }

    /// Each crate of `[patch.<registry>]` and `[replace]`, by the name of
    /// the crate that it replaces.
    pub(crate) fn patches(&self) -> Vec<(&str, &Dependency)> {
        let patched = self
            .patch
            .values()
            .flatten()
            .map(|(key, dependency)| (dependency.crate_name(key), dependency));
        let replaced = self.replace.iter().map(|(key, dependency)| {
            let name = key.split_once(':').map_or(key.as_str(), |(name, _)| name);
            (name, dependency)
        });
        patched.chain(replaced).collect()
    }

    /// Each dependency of every table and every platform, by its name in the
    /// manifest, with whether it is of `[dev-dependencies]`, which only the
    /// tests, examples, and benches use.
    pub(crate) fn kinds(&self) -> Vec<(&str, &Dependency, bool)> {
        let mut all = Vec::new();
        let platforms = self.target.values();
        for tables in iter::once(&self.tables).chain(platforms) {
            for (table, only_tests) in [
                (&tables.dependencies, false),
                (&tables.dev_dependencies, true),
                (&tables.build_dependencies, false),
            ] {
                all.extend(
                    table
                        .iter()
                        .map(|(name, entry)| (name.as_str(), entry, only_tests)),
                );
            }
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Manifest {
        toml_edit::de::from_str(text).unwrap()
    }

    #[test]
    fn every_table_and_platform_gives_its_dependencies() {
        let manifest = parse(
            r#"
[package]
name = "app"
version.workspace = true

[dependencies]
serde = "1"
core = { path = "../core" }
renamed = { package = "util", path = "../util" }

[dev-dependencies]
testkit = { path = "../testkit" }

[build-dependencies]
gen = { workspace = true }

[target.'cfg(unix)'.dependencies]
unix = { path = "../unix" }
"#,
        );
        let mut names: Vec<&str> = manifest.kinds().iter().map(|(name, _, _)| *name).collect();
        names.sort_unstable();
        assert_eq!(
            names,
            ["core", "gen", "renamed", "serde", "testkit", "unix"]
        );
        let paths: Vec<&str> = manifest
            .kinds()
            .iter()
            .filter_map(|(_, dependency, _)| dependency.path())
            .collect();
        assert_eq!(paths, ["../core", "../util", "../testkit", "../unix"]);
        assert!(
            manifest
                .kinds()
                .iter()
                .any(|(name, dependency, _)| *name == "gen" && dependency.inherited())
        );
    }

    #[test]
    fn a_virtual_manifest_has_a_workspace_and_no_package() {
        let manifest = parse(
            "[workspace]\nmembers = [\"crates/*\"]\nexclude = [\"crates/old\"]\n\n[workspace.dependencies]\ncore = { path = \"crates/core\" }\n",
        );
        assert!(manifest.package.is_none());
        let workspace = manifest.workspace.unwrap();
        assert_eq!(workspace.members, ["crates/*"]);
        assert_eq!(workspace.exclude, ["crates/old"]);
        assert_eq!(workspace.dependencies["core"].path(), Some("crates/core"));
    }
}

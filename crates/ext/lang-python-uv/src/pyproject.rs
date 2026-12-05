//! The parts of a `pyproject.toml` that the extension reads.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Deserialize;
use serde::de::IgnoredAny;
use urepo_api::ExtensionError;
use urepo_api::path as folder;
use urepo_sys::{Error, Sys};

/// The manifest of a project.
pub(crate) const MANIFEST: &str = "pyproject.toml";

/// Reads the manifest of `folder` below `root`, or `None` when it has none.
pub(crate) fn read(
    sys: &dyn Sys,
    root: &Path,
    folder: &str,
) -> Result<Option<Pyproject>, ExtensionError> {
    let path = folder::join(folder, MANIFEST);
    let bytes = match sys.read(&root.join(&path)) {
        Ok(bytes) => bytes,
        Err(Error::NotFound { .. }) => return Ok(None),
        Err(error) => {
            return Err(ExtensionError::new(format!(
                "cannot read {path}: {error}\n  fix: give urepo the right to read {path}"
            )));
        }
    };
    let text = String::from_utf8_lossy(&bytes);
    toml_edit::de::from_str(&text).map(Some).map_err(|error| {
        ExtensionError::new(format!(
            "{path} cannot be read: {error}\n  fix: correct {path}"
        ))
    })
}

/// A `pyproject.toml`.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct Pyproject {
    /// `[project]`.
    pub(crate) project: Option<PythonProject>,
    /// `[dependency-groups]`: each group is a list of requirements and of
    /// tables such as `{include-group = "test"}`.
    #[serde(default, rename = "dependency-groups")]
    pub(crate) dependency_groups: BTreeMap<String, Vec<GroupEntry>>,
    /// `[tool]`.
    #[serde(default)]
    pub(crate) tool: ToolTable,
    /// `[build-system]`.
    #[serde(default, rename = "build-system")]
    pub(crate) build_system: BuildSystem,
}

/// `[build-system]`.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct BuildSystem {
    /// `requires`.
    #[serde(default)]
    pub(crate) requires: Vec<String>,
}

/// `readme` or `license` of `[project]`: a text, or a table that can name a
/// file.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub(crate) enum FileField {
    /// A table, such as `{ file = "README.md" }`.
    Table {
        /// `file`.
        file: Option<String>,
    },
    /// A text: the file of `readme`, or the name of a license.
    Text(String),
}

/// One entry of a dependency group.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub(crate) enum GroupEntry {
    /// A requirement.
    Requirement(String),
    /// A table, such as `{include-group = "test"}`, which names no package.
    Other(IgnoredAny),
}

/// `[project]`.
#[derive(Debug, Deserialize)]
pub(crate) struct PythonProject {
    /// `name`.
    pub(crate) name: String,
    /// `dependencies`.
    #[serde(default)]
    pub(crate) dependencies: Vec<String>,
    /// `[project.optional-dependencies]`.
    #[serde(default, rename = "optional-dependencies")]
    pub(crate) optional_dependencies: BTreeMap<String, Vec<String>>,
    /// `readme`.
    pub(crate) readme: Option<FileField>,
    /// `license`.
    pub(crate) license: Option<FileField>,
}

/// `[tool]`.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct ToolTable {
    /// `[tool.uv]`.
    #[serde(default)]
    pub(crate) uv: UvTable,
}

/// `[tool.uv]`, or a `uv.toml`.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct UvTable {
    /// `constraint-dependencies`.
    #[serde(default, rename = "constraint-dependencies")]
    pub(crate) constraint_dependencies: Vec<String>,
    /// `override-dependencies`.
    #[serde(default, rename = "override-dependencies")]
    pub(crate) override_dependencies: Vec<String>,
    /// `build-constraint-dependencies`.
    #[serde(default, rename = "build-constraint-dependencies")]
    pub(crate) build_constraint_dependencies: Vec<String>,
    /// `[[tool.uv.index]]`.
    #[serde(default)]
    pub(crate) index: Vec<Index>,
    /// `find-links`: folders and pages of packages.
    #[serde(default, rename = "find-links")]
    pub(crate) find_links: Vec<String>,
    /// `[tool.uv.workspace]`.
    pub(crate) workspace: Option<WorkspaceTable>,
    /// `[tool.uv.sources]`.
    #[serde(default)]
    pub(crate) sources: BTreeMap<String, Source>,
    /// `dev-dependencies`, the older form of the group `dev`.
    #[serde(default, rename = "dev-dependencies")]
    pub(crate) dev_dependencies: Vec<String>,
}

/// One `[[tool.uv.index]]`.
#[derive(Debug, Deserialize)]
pub(crate) struct Index {
    /// `url`: a web page, or a folder of the repository.
    pub(crate) url: Option<String>,
}

/// `[tool.uv.workspace]`.
#[derive(Debug, Deserialize)]
pub(crate) struct WorkspaceTable {
    /// `members`.
    #[serde(default)]
    pub(crate) members: Vec<String>,
    /// `exclude`.
    #[serde(default)]
    pub(crate) exclude: Vec<String>,
}

/// One entry of `[tool.uv.sources]`: a table, or a list of tables.
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub(crate) enum Source {
    /// A table.
    Entry {
        /// `workspace`.
        #[serde(default)]
        workspace: Option<bool>,
        /// `path`.
        #[serde(default)]
        path: Option<String>,
    },
    /// A list of tables, each for some platforms.
    List(Vec<Self>),
    /// A source of another kind, such as `git`.
    Other(IgnoredAny),
}

impl Source {
    /// Whether this entry, or one of its list, is `workspace = true`.
    pub(crate) fn is_workspace(&self) -> bool {
        match self {
            Self::Entry { workspace, .. } => *workspace == Some(true),
            Self::List(list) => list.iter().any(Self::is_workspace),
            Self::Other(_) => false,
        }
    }

    /// Each `path` of this entry and of its list.
    pub(crate) fn paths(&self) -> Vec<&str> {
        match self {
            Self::Entry {
                path: Some(path), ..
            } => vec![path.as_str()],
            Self::Entry { path: None, .. } | Self::Other(_) => Vec::new(),
            Self::List(list) => list.iter().flat_map(Self::paths).collect(),
        }
    }
}

impl Pyproject {
    /// The normalized names that `[dependency-groups]` and
    /// `dev-dependencies` require.
    pub(crate) fn group_requirements(&self) -> Vec<String> {
        self.dependency_groups
            .values()
            .flatten()
            .filter_map(|entry| match entry {
                GroupEntry::Requirement(requirement) => Some(requirement.as_str()),
                GroupEntry::Other(_) => None,
            })
            .chain(self.tool.uv.dev_dependencies.iter().map(String::as_str))
            .map(|requirement| normalized(requirement_name(requirement)))
            .collect()
    }

    /// What the root of a workspace makes every member reach: its own
    /// project, and each package of its groups.
    pub(crate) fn root_requirements(&self) -> Vec<String> {
        let mut requirements = self.group_requirements();
        requirements.extend(self.project.iter().map(|project| normalized(&project.name)));
        requirements
    }
}

impl UvTable {
    /// Each folder or file of the repository that these settings name, as
    /// written, from the folder of the file: the direct references of the
    /// constraints and overrides, the indexes that are folders, and
    /// `find-links`.
    pub(crate) fn paths(&self) -> Vec<&str> {
        let requirements = self
            .constraint_dependencies
            .iter()
            .chain(&self.override_dependencies)
            .chain(&self.build_constraint_dependencies)
            .filter_map(|requirement| reference(requirement));
        let indexes = self
            .index
            .iter()
            .filter_map(|index| index.url.as_deref())
            .chain(self.find_links.iter().map(String::as_str))
            .filter_map(local);
        requirements.chain(indexes).collect()
    }
}

impl Pyproject {
    /// Each folder or file of the repository that this manifest names, as
    /// written, from its folder: `readme` and `license` files, the direct
    /// references of its requirements, and the paths of [`UvTable::paths`].
    pub(crate) fn paths(&self) -> Vec<&str> {
        let mut paths: Vec<&str> = Vec::new();
        if let Some(project) = &self.project {
            if let Some(readme) = &project.readme {
                paths.extend(match readme {
                    FileField::Table { file } => file.as_deref(),
                    FileField::Text(file) => Some(file.as_str()),
                });
            }
            if let Some(FileField::Table { file: Some(file) }) = &project.license {
                paths.push(file);
            }
            let requirements = project
                .dependencies
                .iter()
                .chain(project.optional_dependencies.values().flatten());
            paths.extend(requirements.filter_map(|requirement| reference(requirement)));
        }
        let groups = self
            .dependency_groups
            .values()
            .flatten()
            .filter_map(|entry| match entry {
                GroupEntry::Requirement(requirement) => Some(requirement.as_str()),
                GroupEntry::Other(_) => None,
            })
            .chain(self.tool.uv.dev_dependencies.iter().map(String::as_str))
            .chain(self.build_system.requires.iter().map(String::as_str));
        paths.extend(groups.filter_map(reference));
        paths.extend(self.tool.uv.paths());
        paths
    }
}

/// The path of the repository that the direct reference of `requirement`
/// names, such as `../d` for `d @ file:///${PROJECT_ROOT}/../d`.
fn reference(requirement: &str) -> Option<&str> {
    let (_, url) = requirement.split_once('@')?;
    let url = url.split(';').next()?.trim();
    local(url)
}

/// The path that `url` names when it is a relative path: one with no scheme,
/// a `file:` URL of a relative path, or a `file:` URL from
/// `${PROJECT_ROOT}`. An absolute path names no folder of the repository.
fn local(url: &str) -> Option<&str> {
    let url = url.trim();
    let path = match url.strip_prefix("file:") {
        Some(rest) => {
            let rest = rest.strip_prefix("//").unwrap_or(rest);
            match rest.trim_start_matches('/').strip_prefix("${PROJECT_ROOT}") {
                Some(relative) => relative.trim_start_matches('/'),
                None => rest,
            }
        }
        None if url.contains("://") => return None,
        None => url,
    };
    (!path.is_empty() && !path.starts_with('/')).then_some(path)
}

impl PythonProject {
    /// The normalized names of `dependencies` and of each group of
    /// `optional-dependencies`.
    pub(crate) fn requirements(&self) -> Vec<String> {
        self.dependencies
            .iter()
            .chain(self.optional_dependencies.values().flatten())
            .map(|requirement| normalized(requirement_name(requirement)))
            .collect()
    }
}

/// The name that a requirement such as `core[extra]>=1; python_version>'3.9'`
/// asks for.
pub(crate) fn requirement_name(requirement: &str) -> &str {
    let requirement = requirement.trim();
    let end = requirement
        .find(|character: char| {
            !(character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.'))
        })
        .unwrap_or(requirement.len());
    &requirement[..end]
}

/// A name as Python compares it: lower case, with each run of `-`, `_`, and
/// `.` as one `-`.
pub(crate) fn normalized(name: &str) -> String {
    let mut normalized = String::with_capacity(name.len());
    let mut separated = false;
    for character in name.chars() {
        if matches!(character, '-' | '_' | '.') {
            separated = true;
        } else {
            if separated && !normalized.is_empty() {
                normalized.push('-');
            }
            separated = false;
            normalized.push(character.to_ascii_lowercase());
        }
    }
    normalized
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_requirement_names_its_package() {
        assert_eq!(
            requirement_name("core[extra]>=1; python_version>'3.9'"),
            "core"
        );
        assert_eq!(requirement_name(" d "), "d");
        assert_eq!(normalized("My__Package.x"), "my-package-x");
    }

    #[test]
    fn groups_require_their_packages_and_include_others() {
        let text = "[dependency-groups]\ndev = [\"Models>=1\", {include-group = \"test\"}]\ntest = [\"pytest\"]\n\n[tool.uv]\ndev-dependencies = [\"core\"]\n";
        let pyproject: Pyproject = toml_edit::de::from_str(text).unwrap();
        assert_eq!(pyproject.group_requirements(), ["models", "pytest", "core"]);
    }

    #[test]
    fn a_manifest_names_the_paths_of_its_files_references_and_indexes() {
        let text = r#"
[project]
name = "a"
readme = "../README.md"
license = { file = "../LICENSE" }
dependencies = ["d @ file:///${PROJECT_ROOT}/../d", "web @ https://example.com/w.whl", "x>=1"]

[project.optional-dependencies]
extra = ["e @ file:../e ; python_version > '3.9'"]

[dependency-groups]
dev = ["f @ ./f", "g @ file:///abs/g"]

[build-system]
requires = ["hatchling", "b @ file:../b"]

[tool.uv]
constraint-dependencies = ["c @ ../c"]
override-dependencies = ["o @ file:../o"]
find-links = ["../wheels", "https://example.com/links"]

[[tool.uv.index]]
url = "file://../index"

[[tool.uv.index]]
url = "https://example.com/simple"
"#;
        let pyproject: Pyproject = toml_edit::de::from_str(text).unwrap();
        let mut paths = pyproject.paths();
        paths.sort_unstable();
        assert_eq!(
            paths,
            [
                "../LICENSE",
                "../README.md",
                "../b",
                "../c",
                "../d",
                "../e",
                "../index",
                "../o",
                "../wheels",
                "./f"
            ]
        );
    }

    #[test]
    fn sources_read_as_tables_and_lists() {
        let text = "[tool.uv.sources]\nd = { path = \"../d\" }\ne = { workspace = true }\nf = [{ path = \"../f\" }, { git = \"x\" }]\ng = { git = \"x\" }\n";
        let pyproject: Pyproject = toml_edit::de::from_str(text).unwrap();
        let sources = &pyproject.tool.uv.sources;
        assert_eq!(sources["d"].paths(), ["../d"]);
        assert!(sources["e"].is_workspace());
        assert_eq!(sources["f"].paths(), ["../f"]);
        assert!(sources["g"].paths().is_empty());
    }
}

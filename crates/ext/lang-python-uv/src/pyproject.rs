//! The parts of a `pyproject.toml` that the extension reads.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde::de::IgnoredAny;

/// A `pyproject.toml`.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct Pyproject {
    /// `[project]`.
    pub(crate) project: Option<PythonProject>,
    /// `[tool]`.
    #[serde(default)]
    pub(crate) tool: ToolTable,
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
}

/// `[tool]`.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct ToolTable {
    /// `[tool.uv]`.
    #[serde(default)]
    pub(crate) uv: UvTable,
}

/// `[tool.uv]`.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct UvTable {
    /// `[tool.uv.workspace]`.
    pub(crate) workspace: Option<WorkspaceTable>,
    /// `[tool.uv.sources]`.
    #[serde(default)]
    pub(crate) sources: BTreeMap<String, Source>,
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

//! The view of `urepo project list`: every project with its extension and path.

use serde::Serialize;

use crate::error::Exits;
use crate::graph::graph::Graph;
use crate::model::{ExtensionName, Origin, ProjectName};

/// Every project, by name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ProjectListView {
    /// The version of the view.
    pub v: u32,
    /// The projects, by name.
    pub projects: Vec<ProjectListEntry>,
}

/// One project of `urepo project list`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ProjectListEntry {
    /// The project's name.
    pub name: ProjectName,
    /// What makes it a project: `explicit` when its file has a `[project]`
    /// table, whether or not an extension detects it too, and otherwise the
    /// first extension that detects it, which is then `extensions[0]`.
    pub origin: Origin,
    /// Every extension that detects it, in the order of the root file's
    /// `extensions`, whatever its origin: the extensions whose tasks and
    /// edges it takes. Empty for an explicit project that nothing detects.
    pub extensions: Vec<ExtensionName>,
    /// Its folder relative to the workspace root, `.` for the root.
    pub path: String,
}

impl Graph {
    /// The view of `urepo project list`.
    #[must_use]
    pub fn project_list(&self) -> ProjectListView {
        let projects = self
            .projects()
            .map(|project| ProjectListEntry {
                name: project.name.clone(),
                origin: project.origin.clone(),
                extensions: self.extensions_of(&project.name).to_vec(),
                path: Self::path_of(project),
            })
            .collect();
        ProjectListView { v: 1, projects }
    }
}

impl Exits for ProjectListView {}

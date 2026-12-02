//! The view of `urepo project show <project>`: its dependencies, tasks, tools,
//! stack and release tables.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::error::{Error, Exits};
use crate::graph::graph::Graph;
use crate::graph::graph_error::GraphError;
use crate::model::{ExtensionName, Project, ProjectName, ToolName, Version};

/// One project as the graph resolved it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ProjectShowView {
    /// The version of the view.
    pub v: u32,
    /// Its folder relative to the workspace root, `.` for the root.
    pub path: String,
    /// Every extension that detects it, in the order of the root file.
    pub extensions: Vec<ExtensionName>,
    /// The project, with its direct dependencies, `requires`, tasks, images,
    /// stack and release tables.
    pub project: Project,
    /// Every project it depends on, directly or not, by name.
    pub dependencies: Vec<ProjectName>,
    /// Every project that depends on it, directly or not, by name.
    pub dependents: Vec<ProjectName>,
    /// The version of each tool its tasks use: the root's pins with its own
    /// file's in their place.
    pub tools: BTreeMap<ToolName, Version>,
}

impl Graph {
    /// The view of `urepo project show <project>`.
    ///
    /// # Errors
    ///
    /// When `target` is not a project name or names no project.
    pub fn project_show(&self, target: &str) -> Result<ProjectShowView, Error> {
        let name: ProjectName = target
            .parse()
            .map_err(|source| GraphError::Target { source })?;
        let Some(project) = self.project(&name) else {
            return Err(GraphError::NoProject {
                target: target.to_owned(),
            }
            .into());
        };
        let tools = self.workspace().tools_of(project);
        Ok(ProjectShowView {
            v: 1,
            path: Self::path_of(project),
            extensions: self.extensions_of(&name).to_vec(),
            project: project.clone(),
            dependencies: self.dependencies(&name).into_iter().cloned().collect(),
            dependents: self.dependents(&name).into_iter().cloned().collect(),
            tools,
        })
    }
}

impl Exits for ProjectShowView {}

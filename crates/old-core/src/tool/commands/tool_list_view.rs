//! The view of `urepo tool list`: the version each project resolves.

use serde::Serialize;

use crate::error::Exits;
use crate::model::{Project, ProjectName, ToolName, Version, Workspace};

/// The tools each project resolves, with those that differ from the root marked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ToolListView {
    /// The version of this view, 1.
    pub v: u32,
    /// The root's `[tools]` table, sorted by tool.
    pub root: Vec<RootTool>,
    /// Each project, in the order given.
    pub projects: Vec<ProjectTools>,
    /// When neither the root nor any project names a tool, the line text
    /// prints instead of the tables, and `null` otherwise.
    pub empty: Option<String>,
}

/// One entry of the root's `[tools]` table.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RootTool {
    /// The tool.
    pub tool: ToolName,
    /// Its version.
    pub version: Version,
}

/// The tools of one project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ProjectTools {
    /// The project.
    pub project: ProjectName,
    /// Its tools, sorted by tool.
    pub tools: Vec<ResolvedTool>,
}

/// One tool as a project resolves it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ResolvedTool {
    /// The tool.
    pub tool: ToolName,
    /// The version the project uses.
    pub version: Version,
    /// The root's version, or `None` when the root does not name the tool.
    pub root: Option<Version>,
    /// Whether the project's version is not the root's.
    pub differs: bool,
}

/// Resolves the tools of each of `projects`.
#[must_use]
pub fn list(workspace: &Workspace, projects: &[&Project]) -> ToolListView {
    let root = workspace
        .tools
        .iter()
        .map(|(tool, version)| RootTool {
            tool: tool.clone(),
            version: version.clone(),
        })
        .collect();
    let projects: Vec<ProjectTools> = projects
        .iter()
        .map(|project| ProjectTools {
            project: project.name.clone(),
            tools: workspace
                .tools_of(project)
                .into_iter()
                .map(|(tool, version)| {
                    let root = workspace.tools.get(&tool).cloned();
                    ResolvedTool {
                        differs: root.as_ref() != Some(&version),
                        tool,
                        version,
                        root,
                    }
                })
                .collect(),
        })
        .collect();
    let empty = (workspace.tools.is_empty()
        && projects.iter().all(|project| project.tools.is_empty()))
    .then(|| "the workspace names no tools".to_owned());
    ToolListView {
        v: 1,
        root,
        projects,
        empty,
    }
}

impl Exits for ToolListView {}

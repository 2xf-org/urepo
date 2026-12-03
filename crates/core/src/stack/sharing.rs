//! The compose project of each stack: its own, or one it shares with every
//! stack whose first compose file is the same file.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use crate::graph::Graph;
use crate::model::{Project, ProjectName};
use crate::stack::worktree::Worktree;

/// The compose project name of the stack of each project of `graph` that has
/// one. Stacks whose first compose file is one file share the name
/// [`Worktree::shared_compose_project`] gives its folder, so that compose
/// sees one project, as `depends_on` and services in several profiles need;
/// any other stack has [`Worktree::compose_project`].
pub(crate) fn compose_projects(
    graph: &Graph,
    worktree: &Worktree,
) -> BTreeMap<ProjectName, String> {
    let mut by_file: BTreeMap<PathBuf, Vec<&ProjectName>> = BTreeMap::new();
    for project in graph.projects() {
        if let Some(file) = first_file(project) {
            by_file.entry(file).or_default().push(&project.name);
        }
    }
    let mut names = BTreeMap::new();
    for (file, projects) in by_file {
        if let [only] = projects.as_slice() {
            names.insert((*only).clone(), worktree.compose_project(only));
            continue;
        }
        let folder = file.parent().unwrap_or_else(|| Path::new(""));
        let shared = worktree.shared_compose_project(folder);
        for project in projects {
            names.insert(project.clone(), shared.clone());
        }
    }
    names
}

/// The first compose file of the stack of `project`, relative to the
/// workspace root with `.` and `..` resolved, or `None` without a stack.
fn first_file(project: &Project) -> Option<PathBuf> {
    let stack = project.stack.as_ref()?;
    let file = project.folder.join(stack.compose.first()?);
    let mut resolved = PathBuf::new();
    for component in file.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir if resolved.file_name().is_some() => {
                resolved.pop();
            }
            other => resolved.push(other),
        }
    }
    Some(resolved)
}

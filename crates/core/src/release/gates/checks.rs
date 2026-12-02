//! The gate *checks*: every cached task of the project and of the projects it depends on has a
//! trusted record for the target.

use urepo_sys::Sys;

use crate::graph::Graph;
use crate::model::{Commit, ProjectName};
use crate::release::capabilities::capabilities::Reach;
use crate::release::release_error::ReleaseError;
use crate::release::subject::Subject;

/// The projects among `subject`'s project and those it depends on that lack
/// trusted records for `commit`: the gate *checks*.
pub(crate) async fn untested(
    sys: &dyn Sys,
    graph: &Graph,
    capabilities: Reach<'_>,
    subject: &Subject<'_>,
    commit: &Commit,
) -> Result<Vec<ProjectName>, ReleaseError> {
    let mut projects: Vec<&ProjectName> = vec![&subject.project.name];
    projects.extend(graph.dependencies(&subject.project.name));
    let mut untested = Vec::new();
    for project in projects {
        if !capabilities.trusted.tested(sys, project, commit).await? {
            untested.push(project.clone());
        }
    }
    Ok(untested)
}

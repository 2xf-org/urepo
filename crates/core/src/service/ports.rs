//! The port of each name of `ports`, in the block of a worktree.

use std::collections::BTreeMap;
use std::ops::Range;

use urepo_api::{Port, Project};

use crate::service::error::ServiceError;

/// Each name of `ports` of each of `projects`, as its project and its name,
/// in the order of the projects and of their names.
pub(crate) fn named(projects: &[Project]) -> Vec<(&str, &str)> {
    let mut named: Vec<(&str, &str)> = Vec::new();
    for project in projects {
        for name in project.services.iter().flat_map(|services| &services.ports) {
            let pair = (project.name.as_str(), name.as_str());
            if !named.contains(&pair) {
                named.push(pair);
            }
        }
    }
    named
}

/// Gives each of `named`, in order, the next port of `block`.
///
/// # Errors
///
/// When the names are more than the block holds, or when two names give
/// one variable.
pub(crate) fn assign(named: &[(&str, &str)], block: Range<u16>) -> Result<Vec<Port>, ServiceError> {
    let limit = block.len();
    if named.len() > limit {
        return Err(ServiceError::TooManyPorts {
            count: named.len(),
            limit,
        });
    }
    let mut variables: BTreeMap<String, String> = BTreeMap::new();
    let mut ports = Vec::with_capacity(named.len());
    for ((project, name), port) in named.iter().zip(block) {
        let port = Port {
            project: (*project).to_owned(),
            name: (*name).to_owned(),
            port,
        };
        let shown = format!("{name} of {project}");
        if let Some(first) = variables.insert(port.variable(), shown.clone()) {
            return Err(ServiceError::SameVariable {
                variable: port.variable(),
                first,
                second: shown,
            });
        }
        ports.push(port);
    }
    Ok(ports)
}

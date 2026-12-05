//! Which stacks a command covers, and in which order.

use std::collections::BTreeSet;

use crate::graph::Graph;
use crate::model::{Project, ProjectName};
use crate::stack::stack_error::StackError;

/// `roots` and every project they require, directly or not, each after the
/// projects it requires, and otherwise by name.
///
/// # Errors
///
/// [`StackError::RequiresCycle`] when projects require each other in a cycle.
pub(crate) fn closure<'graph>(
    graph: &'graph Graph,
    roots: &[&Project],
) -> Result<Vec<&'graph Project>, StackError> {
    let mut names: Vec<&ProjectName> = roots.iter().map(|project| &project.name).collect();
    names.sort();
    let mut order: Vec<&Project> = Vec::new();
    let mut done: BTreeSet<&ProjectName> = BTreeSet::new();
    let mut path: Vec<&ProjectName> = Vec::new();
    for name in names {
        visit(graph, name, &mut done, &mut path, &mut order)?;
    }
    Ok(order)
}

/// Appends `name` after what it requires, unless it is already there.
fn visit<'graph>(
    graph: &'graph Graph,
    name: &ProjectName,
    done: &mut BTreeSet<&'graph ProjectName>,
    path: &mut Vec<&'graph ProjectName>,
    order: &mut Vec<&'graph Project>,
) -> Result<(), StackError> {
    let project = graph
        .project(name)
        .expect("the graph checked that every required project exists");
    if done.contains(&project.name) {
        return Ok(());
    }
    if let Some(start) = path.iter().position(|seen| **seen == project.name) {
        let mut cycle: Vec<ProjectName> =
            path[start..].iter().map(|name| (*name).clone()).collect();
        cycle.push(project.name.clone());
        return Err(StackError::RequiresCycle { cycle });
    }
    path.push(&project.name);
    let mut required: Vec<&ProjectName> = project.requires.iter().collect();
    required.sort();
    for next in required {
        visit(graph, next, done, path, order)?;
    }
    path.pop();
    done.insert(&project.name);
    order.push(project);
    Ok(())
}

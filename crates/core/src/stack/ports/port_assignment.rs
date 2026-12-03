//! The names of ports, and the port each one has in a worktree's block.
//!
//! A worktree's block is 64 host ports between 20000 and 32735, picked by its
//! worktree hash, so it needs no record and two worktrees rarely share one.
//! That range lies above the registered services that developers run and
//! below 32768, where Linux starts handing out ports to outgoing
//! connections. The names take the block's ports in the order the projects
//! and their `[stack]` tables declare them.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::graph::Graph;
use crate::model::{PortName, ProjectName};
use crate::stack::ports::naming;
use crate::stack::stack_error::StackError;
use crate::stack::worktree::Worktree;

/// The first port of the first block.
const FIRST_PORT: u16 = 20_000;

/// How many ports a block holds.
const BLOCK_SIZE: u16 = 64;

/// How many blocks the range holds.
const BLOCKS: u16 = 199;

/// The port of one name, and the variable that carries it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PortAssignment {
    /// The variable compose and tasks see, such as `UREPO_PORT_HUB_API_DB`.
    pub variable: String,
    /// The project whose stack publishes the port.
    pub project: ProjectName,
    /// The port's name in the project's `[stack]` table.
    pub name: PortName,
    /// The host port.
    pub port: u16,
}

/// A worktree's block of host ports.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct PortBlock {
    /// The first port of the block.
    pub first: u16,
    /// The last port of the block.
    pub last: u16,
}

/// A block and what its ports are assigned to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Ports {
    pub(crate) block: PortBlock,
    pub(crate) assignments: Vec<PortAssignment>,
}

impl Ports {
    /// The variables that export the assignments.
    pub(crate) fn variables(&self) -> BTreeMap<String, String> {
        self.assignments
            .iter()
            .map(|assignment| (assignment.variable.clone(), assignment.port.to_string()))
            .collect()
    }
}

/// The block of `worktree`, and a port of it for every name that a
/// project's `[stack]` table declares. `None` when no stack declares a port.
///
/// # Errors
///
/// When the names are more than a block holds, or two give one variable.
pub(crate) fn assign(graph: &Graph, worktree: &Worktree) -> Result<Option<Ports>, StackError> {
    let wanted = declared(graph);
    if wanted.is_empty() {
        return Ok(None);
    }
    let block = block(worktree);
    Ok(Some(Ports {
        block,
        assignments: choose(&wanted, block.first)?,
    }))
}

/// The block that the worktree hash of `worktree` picks.
fn block(worktree: &Worktree) -> PortBlock {
    let hash = u32::from_str_radix(&worktree.identifier, 16)
        .expect("a worktree's identifier is eight hexadecimal digits");
    let index = u16::try_from(hash % u32::from(BLOCKS)).expect("an index below 199 is a u16");
    let first = FIRST_PORT + index * BLOCK_SIZE;
    PortBlock {
        first,
        last: first + BLOCK_SIZE - 1,
    }
}

/// Every port name of every stack, by project and in the order the project
/// file lists them.
fn declared(graph: &Graph) -> Vec<(ProjectName, PortName)> {
    let mut wanted: Vec<(ProjectName, PortName)> = Vec::new();
    for project in graph.projects() {
        let Some(stack) = &project.stack else {
            continue;
        };
        for name in &stack.ports {
            let pair = (project.name.clone(), name.clone());
            if !wanted.contains(&pair) {
                wanted.push(pair);
            }
        }
    }
    wanted
}

/// Gives each of `wanted`, in order, the next port of the block that starts
/// at `first`.
fn choose(
    wanted: &[(ProjectName, PortName)],
    first: u16,
) -> Result<Vec<PortAssignment>, StackError> {
    let limit = usize::from(BLOCK_SIZE);
    if wanted.len() > limit {
        return Err(StackError::TooManyPorts {
            count: wanted.len(),
            limit,
        });
    }
    let mut variables: BTreeMap<String, String> = BTreeMap::new();
    let mut assignments = Vec::with_capacity(wanted.len());
    for ((project, name), port) in wanted.iter().zip(first..) {
        let shown = format!("{project}:{name}");
        let variable = naming::variable(project, name);
        if let Some(other) = variables.insert(variable.clone(), shown.clone()) {
            return Err(StackError::VariableCollision {
                variable,
                first: other,
                second: shown,
            });
        }
        assignments.push(PortAssignment {
            variable,
            project: project.clone(),
            name: name.clone(),
            port,
        });
    }
    Ok(assignments)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wanted(pairs: &[(&str, &str)]) -> Vec<(ProjectName, PortName)> {
        pairs
            .iter()
            .map(|(project, name)| (project.parse().unwrap(), name.parse().unwrap()))
            .collect()
    }

    fn ports(assignments: &[PortAssignment]) -> Vec<u16> {
        assignments
            .iter()
            .map(|assignment| assignment.port)
            .collect()
    }

    #[test]
    fn names_take_the_block_in_order() {
        let wanted = wanted(&[("portal", "web"), ("hub", "api"), ("hub", "db")]);
        let assignments = choose(&wanted, 20_064).unwrap();
        assert_eq!(ports(&assignments), [20_064, 20_065, 20_066]);
        assert_eq!(assignments[0].variable, "UREPO_PORT_PORTAL_WEB");
    }

    #[test]
    fn the_worktree_hash_picks_an_aligned_block_in_the_range() {
        for identifier in ["00000000", "000000c6", "000000c7", "ffffffff", "1a2b3c4d"] {
            let worktree = Worktree {
                workspace: "cloud".parse().unwrap(),
                folder: "/work".into(),
                identifier: identifier.to_owned(),
                compose_project: String::new(),
            };
            let block = block(&worktree);
            assert!((20_000..=32_672).contains(&block.first), "{identifier}");
            assert_eq!((block.first - 20_000) % 64, 0);
            assert_eq!(block.last, block.first + 63);
        }
        let at = |identifier: &str| {
            block(&Worktree {
                workspace: "cloud".parse().unwrap(),
                folder: "/work".into(),
                identifier: identifier.to_owned(),
                compose_project: String::new(),
            })
            .first
        };
        assert_eq!(at("00000000"), 20_000);
        assert_eq!(at("000000c6"), 20_000 + 198 * 64);
        assert_eq!(at("000000c7"), 20_000);
    }

    #[test]
    fn sixty_five_names_are_an_error() {
        let names: Vec<String> = (0..65).map(|index| format!("p{index}")).collect();
        let pairs: Vec<(&str, &str)> = names.iter().map(|name| ("hub", name.as_str())).collect();
        let error = choose(&wanted(&pairs), 20_000).unwrap_err();
        assert!(matches!(
            error,
            StackError::TooManyPorts {
                count: 65,
                limit: 64
            }
        ));
    }

    #[test]
    fn sixty_four_names_fill_the_block() {
        let names: Vec<String> = (0..64).map(|index| format!("p{index}")).collect();
        let pairs: Vec<(&str, &str)> = names.iter().map(|name| ("hub", name.as_str())).collect();
        let assignments = choose(&wanted(&pairs), 20_000).unwrap();
        assert_eq!(assignments.last().unwrap().port, 20_063);
    }

    #[test]
    fn two_names_that_export_one_variable_are_an_error() {
        let wanted = wanted(&[("hub/api", "db"), ("hub-api", "db")]);
        let error = choose(&wanted, 20_000).unwrap_err();
        assert!(matches!(error, StackError::VariableCollision { .. }));
    }
}

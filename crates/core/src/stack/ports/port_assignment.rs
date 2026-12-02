//! The names of ports, and the port each one has in a worktree's block.
//!
//! `.urepo/local/ports.toml` records the assignment:
//!
//! ```toml
//! block = 20000
//!
//! [ports]
//! "hub/api:db" = 20001
//! ```
//!
//! A name keeps its port from run to run. A new name takes the lowest port of
//! the block that no name has, and a name that no project declares any more
//! gives its port back.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::Serialize;
use toml_edit::{DocumentMut, Item, Table, value};
use urepo_sys::{Error, Sys};

use crate::graph::Graph;
use crate::machine_state;
use crate::model::{PortName, ProjectName};
use crate::stack::ports::naming;
use crate::stack::ports::port_lease::{self, BLOCK_SIZE};
use crate::stack::stack_error::StackError;
use crate::stack::worktree::Worktree;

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
        variables(&self.assignments)
    }
}

/// The variables that export `assignments`.
pub(crate) fn variables(assignments: &[PortAssignment]) -> BTreeMap<String, String> {
    assignments
        .iter()
        .map(|assignment| (assignment.variable.clone(), assignment.port.to_string()))
        .collect()
}

/// Leases the worktree's block when it has none, assigns a port to every name
/// that a project's `[stack]` table declares, and records the assignment.
/// `None` when no stack declares a port, which leases nothing.
pub(crate) fn assign(
    sys: &dyn Sys,
    graph: &Graph,
    worktree: &Worktree,
) -> Result<Option<Ports>, StackError> {
    let wanted = declared(graph);
    if wanted.is_empty() {
        return Ok(None);
    }
    let first = port_lease::acquire(sys, worktree)?;
    let path = file(worktree);
    let previous = match read(sys, &path)? {
        Some(recorded) if recorded.block == first => recorded.ports,
        _ => BTreeMap::new(),
    };
    let assignments = choose(&wanted, &previous, first)?;
    write(sys, &path, first, &assignments)?;
    Ok(Some(Ports {
        block: PortBlock {
            first,
            last: first + BLOCK_SIZE - 1,
        },
        assignments,
    }))
}

/// What `.urepo/local/ports.toml` records, which is nothing before the
/// first `assign`.
pub(crate) fn recorded(
    sys: &dyn Sys,
    worktree: &Worktree,
) -> Result<Vec<PortAssignment>, StackError> {
    let path = file(worktree);
    let Some(recorded) = read(sys, &path)? else {
        return Ok(Vec::new());
    };
    recorded
        .ports
        .iter()
        .map(|(key, port)| {
            let (project, name) = split(key).ok_or_else(|| StackError::PortsFile {
                path: path.clone(),
                reason: format!("`{key}` is not `project:port`"),
            })?;
            Ok(PortAssignment {
                variable: naming::variable(&project, &name),
                project,
                name,
                port: *port,
            })
        })
        .collect()
}

/// The path of the worktree's record, which no one else reads.
fn file(worktree: &Worktree) -> PathBuf {
    machine_state::port_assignments(&worktree.folder)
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

/// Gives each of `wanted` the port it had in `previous` when that port is in
/// the block and no other name has it, and otherwise the lowest port no name
/// has.
fn choose(
    wanted: &[(ProjectName, PortName)],
    previous: &BTreeMap<String, u16>,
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
    let mut kept: BTreeMap<usize, u16> = BTreeMap::new();
    let mut taken: BTreeSet<u16> = BTreeSet::new();
    for (index, (project, name)) in wanted.iter().enumerate() {
        let shown = format!("{project}:{name}");
        let variable = naming::variable(project, name);
        if let Some(other) = variables.insert(variable.clone(), shown.clone()) {
            return Err(StackError::VariableCollision {
                variable,
                first: other,
                second: shown,
            });
        }
        let port = previous.get(&shown).copied();
        if let Some(port) = port
            && (first..first + BLOCK_SIZE).contains(&port)
            && taken.insert(port)
        {
            kept.insert(index, port);
        }
    }
    let mut free = (first..first + BLOCK_SIZE).filter(|port| !taken.contains(port));
    let mut assignments = Vec::with_capacity(wanted.len());
    for (index, (project, name)) in wanted.iter().enumerate() {
        let port = match kept.get(&index) {
            Some(port) => *port,
            None => free
                .next()
                .expect("a block has a free port for each of at most 64 names"),
        };
        assignments.push(PortAssignment {
            variable: naming::variable(project, name),
            project: project.clone(),
            name: name.clone(),
            port,
        });
    }
    Ok(assignments)
}

/// What the record holds.
struct Recorded {
    block: u16,
    ports: BTreeMap<String, u16>,
}

/// The record at `path`, or `None` when it does not exist.
fn read(sys: &dyn Sys, path: &Path) -> Result<Option<Recorded>, StackError> {
    let bytes = match sys.read(path) {
        Ok(bytes) => bytes,
        Err(Error::NotFound { .. }) => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let unreadable = |reason: String| StackError::PortsFile {
        path: path.to_path_buf(),
        reason,
    };
    let document: DocumentMut = String::from_utf8_lossy(&bytes)
        .parse()
        .map_err(|error: toml_edit::TomlError| unreadable(error.to_string()))?;
    let number = |item: Option<&Item>, what: &str| {
        item.and_then(Item::as_integer)
            .and_then(|number| u16::try_from(number).ok())
            .ok_or_else(|| unreadable(format!("{what} is not a port")))
    };
    let block = number(document.get("block"), "`block`")?;
    let mut ports = BTreeMap::new();
    if let Some(table) = document.get("ports").and_then(Item::as_table) {
        for (key, item) in table {
            ports.insert(key.to_owned(), number(Some(item), key)?);
        }
    }
    Ok(Some(Recorded { block, ports }))
}

/// Writes the record beside `path` and renames it into place, unless it
/// already says the same.
fn write(
    sys: &dyn Sys,
    path: &Path,
    first: u16,
    assignments: &[PortAssignment],
) -> Result<(), StackError> {
    let mut document = DocumentMut::new();
    document["block"] = value(i64::from(first));
    let mut ports = Table::new();
    let mut sorted: Vec<&PortAssignment> = assignments.iter().collect();
    sorted.sort_by_key(|assignment| assignment.port);
    for assignment in sorted {
        let key = format!("{}:{}", assignment.project, assignment.name);
        ports[key.as_str()] = value(i64::from(assignment.port));
    }
    document["ports"] = Item::Table(ports);
    let text = document.to_string();
    if sys
        .read(path)
        .is_ok_and(|current| current == text.as_bytes())
    {
        return Ok(());
    }
    urepo_sys::replace(sys, path, text.as_bytes())?;
    Ok(())
}

/// The project and port that a record's key names.
fn split(key: &str) -> Option<(ProjectName, PortName)> {
    let (project, name) = key.rsplit_once(':')?;
    Some((project.parse().ok()?, name.parse().ok()?))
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
        let wanted = wanted(&[("hub", "api"), ("hub", "db"), ("portal", "web")]);
        let assignments = choose(&wanted, &BTreeMap::new(), 20_000).unwrap();
        assert_eq!(ports(&assignments), [20_000, 20_001, 20_002]);
    }

    #[test]
    fn a_name_keeps_its_port_when_a_name_is_added_before_it() {
        let before = wanted(&[("hub", "db"), ("portal", "web")]);
        let first = choose(&before, &BTreeMap::new(), 20_000).unwrap();
        let previous: BTreeMap<String, u16> = first
            .iter()
            .map(|a| (format!("{}:{}", a.project, a.name), a.port))
            .collect();
        let after = wanted(&[("hub", "api"), ("hub", "db"), ("portal", "web")]);
        let second = choose(&after, &previous, 20_000).unwrap();
        assert_eq!(ports(&second), [20_002, 20_000, 20_001]);
    }

    #[test]
    fn a_removed_name_gives_its_port_to_the_next_new_name() {
        let previous = BTreeMap::from([
            ("hub:old".to_owned(), 20_000),
            ("hub:db".to_owned(), 20_001),
        ]);
        let assignments =
            choose(&wanted(&[("hub", "db"), ("hub", "new")]), &previous, 20_000).unwrap();
        assert_eq!(ports(&assignments), [20_001, 20_000]);
    }

    #[test]
    fn a_recorded_port_outside_the_block_is_assigned_again() {
        let previous = BTreeMap::from([("hub:db".to_owned(), 30_000)]);
        let assignments = choose(&wanted(&[("hub", "db")]), &previous, 20_064).unwrap();
        assert_eq!(ports(&assignments), [20_064]);
    }

    #[test]
    fn sixty_five_names_are_an_error() {
        let names: Vec<String> = (0..65).map(|index| format!("p{index}")).collect();
        let pairs: Vec<(&str, &str)> = names.iter().map(|name| ("hub", name.as_str())).collect();
        let error = choose(&wanted(&pairs), &BTreeMap::new(), 20_000).unwrap_err();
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
        let assignments = choose(&wanted(&pairs), &BTreeMap::new(), 20_000).unwrap();
        assert_eq!(assignments.last().unwrap().port, 20_063);
    }

    #[test]
    fn two_names_that_export_one_variable_are_an_error() {
        let wanted = wanted(&[("hub/api", "db"), ("hub-api", "db")]);
        let error = choose(&wanted, &BTreeMap::new(), 20_000).unwrap_err();
        assert!(matches!(error, StackError::VariableCollision { .. }));
    }
}

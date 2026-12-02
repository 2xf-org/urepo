//! Contracts between projects that are released separately.

use serde::Serialize;

use crate::model::names::address::TaskAddress;
use crate::model::names::name::{ContractName, ProjectName};

/// A set of files that two or more projects must agree on while both are live.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Contract {
    /// The contract's name.
    pub name: ContractName,
    /// The globs of the files that define it, relative to the workspace root.
    pub paths: Vec<String>,
    /// The projects bound by it, at least two.
    pub binds: Vec<ProjectName>,
    /// The task whose trusted record declares a change compatible.
    pub check: Option<TaskAddress>,
}

impl Contract {
    /// The variable a contract's `check` task reads the peer's live commit
    /// from.
    pub const PEER_COMMIT: &'static str = "UREPO_PEER_COMMIT";
}

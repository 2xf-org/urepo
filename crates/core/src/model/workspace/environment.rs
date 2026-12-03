//! Environments: the links of the chain a release moves along.

use serde::Serialize;

use crate::model::names::name::EnvironmentName;

/// One link of the chain of environments.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Environment {
    /// The environment's name.
    pub name: EnvironmentName,
    /// The branch that feeds it, set only on the first environment.
    pub source: Option<String>,
    /// Whether every commit of the main branch that changes a project and
    /// passes its checks is released without a request.
    pub auto: bool,
    /// Whether people push to the source branch without a pull request, set
    /// only on the first environment. `urepo config check` then asks for no
    /// rule on the branch and notes who can change the release files.
    pub pushes: bool,
    /// The environment whose live commit the gate *after* compares with, or
    /// `None` for the first environment.
    pub after: Option<EnvironmentName>,
}

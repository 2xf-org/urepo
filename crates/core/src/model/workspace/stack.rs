//! The services of a project on one machine.

use std::path::PathBuf;

use serde::Serialize;

use crate::model::names::name::PortName;
use crate::model::relative_path;

/// A project's stack, with every default applied.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Stack {
    /// The compose file, relative to the project folder.
    #[serde(serialize_with = "relative_path::serialize")]
    pub compose: PathBuf,
    /// The compose profiles the project owns in a shared file.
    pub profiles: Vec<String>,
    /// The names of the ports the stack publishes.
    pub ports: Vec<PortName>,
}

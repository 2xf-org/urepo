//! The services of a project on one machine.

use std::path::PathBuf;

use serde::Serialize;

use crate::model::names::name::PortName;
use crate::model::relative_path;

/// A project's stack, with every default applied.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Stack {
    /// The compose files, relative to the project folder, in the order
    /// compose reads them.
    #[serde(serialize_with = "relative_path::serialize_all")]
    pub compose: Vec<PathBuf>,
    /// The compose profiles the project owns in a shared file.
    pub profiles: Vec<String>,
    /// The names of the ports the stack publishes.
    pub ports: Vec<PortName>,
    /// Whether starting the stack builds its images first.
    pub build: bool,
}

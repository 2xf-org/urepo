//! The Services extension point, and the seam between `service/` and the
//! folders that start a task.

use serde::{Deserialize, Serialize};
use urepo_sys::BoxFuture;

use crate::{ExtensionError, Project};

/// An extension that starts and stops local services, such as
/// `urepo-services-compose`.
pub trait Services: Send + Sync {
    /// The name of the extension, such as `compose`.
    fn name(&self) -> &str;
}

/// The host port of one name of `ports`, in one worktree.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Port {
    /// The name of the project.
    pub project: String,
    /// The name in `ports`, such as `db`.
    pub name: String,
    /// The port on the host.
    pub port: u16,
}

/// The ports of one worktree.
pub trait Ports: Send + Sync {
    /// The host port of each name in `ports` of each of `projects`, for
    /// this worktree. A worktree keeps its ports until it is gone.
    fn ports<'a>(
        &'a self,
        projects: &'a [Project],
    ) -> BoxFuture<'a, Result<Vec<Port>, ExtensionError>>;
}

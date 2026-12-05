//! Services: the ports of each worktree, as [`urepo_api::Ports`].
//!
//! This urepo claims no port yet. A repository whose projects name no port
//! has none, and one that names a port is refused when a run asks for it.

use urepo_api::{ExtensionError, Port, Ports, Project};
use urepo_sys::BoxFuture;

use crate::checkout::Checkout;

/// The ports of the worktree of `checkout`. Each folder opens its part
/// from what the command read, and a worktree that claims no port needs
/// nothing of it.
#[must_use]
pub fn open(_checkout: &Checkout<'_>) -> Unclaimed {
    Unclaimed
}

/// The ports of a worktree that claims none.
#[derive(Clone, Copy, Debug, Default)]
pub struct Unclaimed;

impl Ports for Unclaimed {
    fn ports<'a>(
        &'a self,
        projects: &'a [Project],
    ) -> BoxFuture<'a, Result<Vec<Port>, ExtensionError>> {
        Box::pin(async move {
            let named = projects.iter().find(|project| {
                project
                    .services
                    .as_ref()
                    .is_some_and(|services| !services.ports.is_empty())
            });
            match named {
                Some(project) => Err(ExtensionError::not_built(format!(
                    "ports in [project.{}.services]",
                    project.name
                ))),
                None => Ok(Vec::new()),
            }
        })
    }
}

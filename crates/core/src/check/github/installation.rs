//! The urepo app as installed on an organization.

use std::collections::BTreeMap;

/// One installation of a GitHub App.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installation {
    /// Which repositories of the account it reaches.
    pub access: RepositoryAccess,
    /// The permissions it holds, by name, as `write`, `read` or `admin`:
    /// `pull_requests`, `issues`, `deployments` and the rest.
    pub permissions: BTreeMap<String, String>,
}

/// The repositories an installation reaches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RepositoryAccess {
    /// Every repository of the account.
    All,
    /// The repositories chosen at installation.
    Selected {
        /// Whether this repository is among them.
        includes_repository: bool,
    },
}

impl Installation {
    /// Whether the installation holds `permission` at `write` or `admin`.
    #[must_use]
    pub fn can_write(&self, permission: &str) -> bool {
        self.permissions
            .get(permission)
            .is_some_and(|level| matches!(level.as_str(), "write" | "admin"))
    }
}

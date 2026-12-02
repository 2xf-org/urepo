//! An environment of GitHub's, which deployment records are written to.

/// A deployment environment of the repository, with what limits who may
/// deploy to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeploymentEnvironment {
    /// Its name, such as `prod` or `prod:hub`.
    pub name: String,
    /// Whether a rule limits the branches that may deploy to it.
    pub branch_policy: bool,
    /// Whether it requires reviewers before a job may deploy to it.
    pub reviewers: bool,
}

impl DeploymentEnvironment {
    /// Whether anything limits who may deploy to it.
    #[must_use]
    pub const fn restricts(&self) -> bool {
        self.branch_policy || self.reviewers
    }
}

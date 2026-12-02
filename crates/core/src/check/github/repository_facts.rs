//! What the conditions need to know about the repository itself.

/// The repository the token sees.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepositoryFacts {
    /// The login of the organization or account that owns it.
    pub owner: String,
    /// The branch it opens on.
    pub default_branch: String,
}

//! What a session reaches beyond the workspace's files.

use crate::stack::StackDriver;

/// The capabilities outside the core that a session holds for the folders below releases: the
/// program that runs stacks. GitHub's records, trusted records, release condition checks,
/// image checks, and pull request comments are traits of the modules above `session`, so the
/// commands that use them take them beside the session.
#[derive(Clone, Copy)]
pub struct Outside<'call> {
    /// What runs a stack's services.
    pub stacks: &'call dyn StackDriver,
}

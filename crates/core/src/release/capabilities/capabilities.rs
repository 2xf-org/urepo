//! What a release reaches beyond the workspace's files.

use crate::extension::Registry;
use crate::release::capabilities::github::GitHub;
use crate::release::capabilities::history::History;
use crate::release::capabilities::trusted::Trusted;

/// What a release reads beyond the workspace's files, which the command
/// builds and hands beside the session to every function of this folder that
/// evaluates gates. [`list`](crate::release::list) reads only the
/// records and takes GitHub alone, and [`ci_apply`](crate::release::ci_apply),
/// the only function that runs tasks, takes a
/// [`TaskRunner`](crate::release::TaskRunner) beside these.
#[derive(Clone, Copy)]
pub struct Capabilities<'call> {
    /// Deployment records, pull requests and the release workflow.
    pub github: &'call dyn GitHub,
    /// The repository's history.
    pub history: &'call dyn History,
    /// The trusted records of the store.
    pub trusted: &'call dyn Trusted,
}

/// The capabilities with the enabled extensions, which `use` names: what
/// the rules of this folder reach.
#[derive(Clone, Copy)]
pub(crate) struct Reach<'call> {
    /// Deployment records, pull requests and the release workflow.
    pub(crate) github: &'call dyn GitHub,
    /// The repository's history.
    pub(crate) history: &'call dyn History,
    /// The trusted records of the store.
    pub(crate) trusted: &'call dyn Trusted,
    /// The enabled extensions.
    pub(crate) registry: &'call Registry,
}

impl<'call> Reach<'call> {
    /// `capabilities` with `registry`.
    pub(crate) const fn new(capabilities: Capabilities<'call>, registry: &'call Registry) -> Self {
        Self {
            github: capabilities.github,
            history: capabilities.history,
            trusted: capabilities.trusted,
            registry,
        }
    }

    /// The capabilities without the registry.
    pub(crate) const fn capabilities(self) -> Capabilities<'call> {
        Capabilities {
            github: self.github,
            history: self.history,
            trusted: self.trusted,
        }
    }
}

//! What a release reaches beyond the workspace's files.

use urepo_sys::{Overlay, Sys};

use crate::error::Error;
use crate::extension::Registry;
use crate::graph::Graph;
use crate::model::Project;
use crate::release::capabilities::github::{GitHub, TOKEN_VARIABLES};
use crate::release::capabilities::history::History;
use crate::release::capabilities::trusted::Trusted;
use crate::session::Session;
use crate::tool::Toolbox;

/// What a release reads beyond the workspace's files, which the command
/// builds and hands beside the session to every release function but
/// [`list`](crate::release::list), which takes GitHub alone.
/// [`ci_apply`](crate::release::ci_apply) and [`plan`](crate::release::plan),
/// which run tasks, take a [`TaskRunner`](crate::release::TaskRunner) beside
/// these.
#[derive(Clone, Copy)]
pub struct Capabilities<'call> {
    /// Deployments and the release workflow.
    pub github: &'call dyn GitHub,
    /// The repository's history.
    pub history: &'call dyn History,
    /// The trusted records of the store.
    pub trusted: &'call dyn Trusted,
}

/// The capabilities with the extensions, which `use` names: what
/// the rules of this folder reach.
#[derive(Clone, Copy)]
pub(crate) struct Reach<'call> {
    /// Deployments and the release workflow.
    pub(crate) github: &'call dyn GitHub,
    /// The repository's history.
    pub(crate) history: &'call dyn History,
    /// The trusted records of the store.
    pub(crate) trusted: &'call dyn Trusted,
    /// The extensions.
    pub(crate) registry: &'call Registry,
    /// The tools of this machine, `None` when no project resolves a tool.
    pub(crate) toolbox: Option<&'call Toolbox>,
}

impl<'call> Reach<'call> {
    /// `capabilities` with `registry` and `toolbox`.
    pub(crate) const fn new(
        capabilities: Capabilities<'call>,
        registry: &'call Registry,
        toolbox: Option<&'call Toolbox>,
    ) -> Self {
        Self {
            github: capabilities.github,
            history: capabilities.history,
            trusted: capabilities.trusted,
            registry,
            toolbox,
        }
    }

    /// `capabilities` with the extensions of `session`, and its
    /// toolbox when a project of `graph` resolves a tool, so that a workspace
    /// without tools never needs one.
    ///
    /// # Errors
    ///
    /// When the registry or the toolbox cannot be built.
    pub(crate) fn of(
        capabilities: Capabilities<'call>,
        session: &'call Session<'_>,
        graph: &Graph,
    ) -> Result<Self, Error> {
        let tooled = graph
            .projects()
            .any(|project| !graph.workspace().tools_of(project).is_empty());
        let toolbox = if tooled {
            Some(session.toolbox()?)
        } else {
            None
        };
        Ok(Self::new(capabilities, session.registry()?, toolbox))
    }

    /// `sys` with the tools of `project` first on the `PATH` and without a
    /// GitHub token, for the commands and extensions of its release. A locked
    /// tool this machine lacks is installed first, as it is for a task.
    ///
    /// # Errors
    ///
    /// When a tool of the project is not locked, or cannot be downloaded,
    /// checked or unpacked.
    pub(crate) async fn tooled<'sys>(
        self,
        sys: &'sys dyn Sys,
        project: &Project,
    ) -> Result<Overlay<'sys>, Error> {
        let overlay = match self.toolbox {
            Some(toolbox) => {
                toolbox.install(sys, project).await?;
                toolbox.overlay(sys, project)?
            }
            None => Overlay::new(sys),
        };
        Ok(without_token(overlay))
    }
}

/// `overlay` without the variables of [`TOKEN_VARIABLES`], for the tasks and
/// commands of a release.
pub(crate) fn without_token(overlay: Overlay<'_>) -> Overlay<'_> {
    TOKEN_VARIABLES
        .into_iter()
        .fold(overlay, |overlay, name| overlay.without_variable(name))
}

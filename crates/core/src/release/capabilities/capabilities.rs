//! What a release reaches beyond the workspace's files.

use urepo_sys::{Overlay, Sys};

use crate::error::Error;
use crate::extension::Registry;
use crate::graph::Graph;
use crate::model::Project;
use crate::release::capabilities::forge::Forge;
use crate::release::capabilities::history::History;
use crate::release::capabilities::trusted::Trusted;
use crate::session::Session;
use crate::store::STORE_KEY_VARIABLES;
use crate::tool::Toolbox;

/// What a release reads beyond the workspace's files, which the command
/// builds and hands beside the session to every release function but
/// [`list`](crate::release::list), which takes the forge alone.
/// [`ci_apply`](crate::release::ci_apply) and [`plan`](crate::release::plan),
/// which run tasks, take a [`TaskRunner`](crate::release::TaskRunner) beside
/// these.
#[derive(Clone, Copy)]
pub struct Capabilities<'call> {
    /// The deployments and the requests.
    pub forge: &'call dyn Forge,
    /// The repository's history.
    pub history: &'call dyn History,
    /// The trusted records of the store.
    pub trusted: &'call dyn Trusted,
}

/// The capabilities with the extensions, which `use` names: what
/// the rules of this folder reach.
#[derive(Clone, Copy)]
pub(crate) struct Reach<'call> {
    /// The deployments and the requests.
    pub(crate) forge: &'call dyn Forge,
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
            forge: capabilities.forge,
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

    /// `sys` with the tools of `project` first on the `PATH` and without the
    /// credentials of the forge, for the commands and extensions of its release. A locked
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
        Ok(without_credentials(self.forge, overlay))
    }
}

/// `overlay` without the variables that hold the credentials of `forge` or
/// the store's own key, for the tasks and commands of a release.
pub(crate) fn without_credentials<'sys>(
    forge: &dyn Forge,
    overlay: Overlay<'sys>,
) -> Overlay<'sys> {
    forge
        .credentials()
        .iter()
        .chain(STORE_KEY_VARIABLES.iter())
        .fold(overlay, |overlay, name| overlay.without_variable(*name))
}

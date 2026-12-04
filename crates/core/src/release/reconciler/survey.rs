//! What the forge and the main branch say of one release now, which every
//! release command starts from.

use urepo_sys::Sys;

use crate::graph::Graph;
use crate::model::Commit;
use crate::release::capabilities::capabilities::Reach;
use crate::release::reconciler::desired::Desired;
use crate::release::release_error::ReleaseError;
use crate::release::subject::{self, Subject};

/// The live and the desired commit of a release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Survey {
    /// The commit live, from the deployments.
    pub(crate) live: Option<Commit>,
    /// What should be live.
    pub(crate) desired: Desired,
}

impl Survey {
    /// Reads the release of `subject`, with `main` the head of the main
    /// branch.
    pub(crate) async fn take(
        sys: &dyn Sys,
        graph: &Graph,
        reach: Reach<'_>,
        subject: &Subject<'_>,
        main: &Commit,
    ) -> Result<Self, ReleaseError> {
        let live = reach
            .forge
            .live_commit(sys, &subject.environment.name, &subject.project.name)
            .await?;
        let desired = Desired::read(sys, graph, reach, subject, main, live.as_ref()).await?;
        Ok(Self { live, desired })
    }

    /// The desired commit, when it is not live.
    pub(crate) fn pending(&self) -> Option<&Commit> {
        self.desired
            .commit()
            .filter(|desired| self.live.as_ref() != Some(*desired))
    }
}

/// The head of the main branch.
pub(crate) async fn main_head(
    sys: &dyn Sys,
    graph: &Graph,
    reach: Reach<'_>,
) -> Result<Commit, ReleaseError> {
    reach
        .forge
        .branch_head(sys, subject::main_branch(graph)?)
        .await
}

//! What the records and the main branch say of one release now: steps 1
//! and 2 of the reconciler, which every release command starts from.

use urepo_sys::Sys;

use crate::error::Error;
use crate::graph::Graph;
use crate::model::Commit;
use crate::release::capabilities::capabilities::Reach;
use crate::release::reconciler::desired::Desired;
use crate::release::reconciler::live::Live;
use crate::release::reconciler::rollout::Rollout;
use crate::release::subject::Subject;

/// The instances of a release, what is live on each, and what is desired.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Survey {
    /// The instances and their waves.
    pub(crate) rollout: Rollout,
    /// What is live on each instance, in the order of `rollout.instances`.
    pub(crate) lives: Vec<Live>,
    /// What the main branch asks for.
    pub(crate) desired: Desired,
}

impl Survey {
    /// Reads the release of `subject`, with `main` the head of the main
    /// branch.
    pub(crate) async fn take(
        sys: &dyn Sys,
        graph: &Graph,
        capabilities: Reach<'_>,
        subject: &Subject<'_>,
        main: &Commit,
    ) -> Result<Self, Error> {
        let rollout = Rollout::of(sys, graph, capabilities.registry, subject).await?;
        let mut lives = Vec::with_capacity(rollout.instances.len());
        for instance in &rollout.instances {
            let name = subject.record_name(instance.as_ref());
            lives.push(Live::read(sys, capabilities.github, &name).await?);
        }
        let desired = Desired::read(sys, graph, capabilities, subject, main, &lives).await?;
        Ok(Self {
            rollout,
            lives,
            desired,
        })
    }

    /// Whether some instance is not live on the desired commit.
    pub(crate) fn pending(&self) -> bool {
        self.desired.commit().is_some_and(|desired| {
            self.lives
                .iter()
                .any(|live| live.commit.as_ref() != Some(desired))
        })
    }
}

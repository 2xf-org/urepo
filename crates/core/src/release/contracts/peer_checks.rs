//! Which peer commits a contract's `check` must answer for, so that the gate
//! *contract* can find their trusted records.

use std::collections::BTreeSet;

use urepo_sys::Sys;

use crate::error::Error;
use crate::graph::Graph;
use crate::model::{Commit, TaskAddress};
use crate::release::capabilities::capabilities::Reach;
use crate::release::contracts::contract_hashes::ContractHashes;
use crate::release::reconciler::live::Live;
use crate::release::reconciler::rollout::Rollout;
use crate::release::subject::Subject;

/// A contract's `check` task run with `UREPO_PEER_COMMIT` set.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct PeerCheck {
    /// The check task.
    pub task: TaskAddress,
    /// The peer's live commit.
    pub peer: Commit,
}

/// The checks `head`, a commit of the main branch, needs: for each contract
/// that names a `check` task in the graph, each project it binds, and each
/// environment and instance where that project is live on a commit whose
/// contract hash differs from `head`'s, the check against that live commit.
/// A live commit is named once per check. Sorted.
///
/// # Errors
///
/// When GitHub or the history cannot be read, or a release table's
/// instances cannot be listed.
pub(crate) async fn peer_checks(
    sys: &dyn Sys,
    graph: &Graph,
    capabilities: Reach<'_>,
    head: &Commit,
) -> Result<Vec<PeerCheck>, Error> {
    let hashes = ContractHashes::default();
    let mut checks = BTreeSet::new();
    for contract in graph.workspace().contracts.values() {
        let Some(check) = &contract.check else {
            continue;
        };
        if graph.task(check).is_none() {
            continue;
        }
        let here = hashes.hash(sys, capabilities, contract, head).await?;
        for bound in &contract.binds {
            let Some(project) = graph.project(bound) else {
                continue;
            };
            for subject in Subject::of_project(graph, project) {
                let rollout = Rollout::of(sys, graph, capabilities.registry, &subject).await?;
                for instance in &rollout.instances {
                    let name = subject.record_name(instance.as_ref());
                    let Some(live) = Live::read(sys, capabilities.github, &name).await?.commit
                    else {
                        continue;
                    };
                    let peer = PeerCheck {
                        task: check.clone(),
                        peer: live,
                    };
                    if !checks.contains(&peer)
                        && hashes.hash(sys, capabilities, contract, &peer.peer).await? != here
                    {
                        checks.insert(peer);
                    }
                }
            }
        }
    }
    Ok(checks.into_iter().collect())
}

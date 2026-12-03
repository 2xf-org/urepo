//! The jobs that run a contract's `check` task against each peer commit it
//! must answer for, so that the gate *contract* can find their trusted
//! records.
//!
//! On the main branch, for each contract that names a `check`, each project
//! it binds, and each environment and instance where that project is live
//! on a commit whose contract hash differs from this commit's, the check
//! runs once with `UREPO_PEER_COMMIT` set to that live commit. Equal live
//! commits are checked once. A check already recorded for a peer commit is
//! current, as any task is, and gets no job.

use std::slice;

use urepo_sys::Sys;

use crate::ci::jobs::ci_jobs_view;
use crate::ci::jobs::job::{self, JobId, JobKind};
use crate::ci::jobs::peer_commit;
use crate::error::Error;
use crate::git;
use crate::graph::Graph;
use crate::model::TaskAddress;
use crate::release::{self, Reach, ReleaseError};
use crate::run::Scheduler;

/// Whether `task` is the `check` of some contract.
pub(crate) fn is_check(graph: &Graph, task: &TaskAddress) -> bool {
    graph
        .workspace()
        .contracts
        .values()
        .any(|contract| contract.check.as_ref() == Some(task))
}

/// The check jobs this commit of the main branch needs: one for each check
/// and peer commit [`release::peer_checks`] names whose key has no record.
///
/// # Errors
///
/// When git cannot name this commit, GitHub or the history cannot be read,
/// a key cannot be computed, or the store cannot be read.
pub(crate) async fn stale_checks(
    sys: &dyn Sys,
    scheduler: Scheduler<'_>,
    releases: Reach<'_>,
) -> Result<Vec<(JobId, Vec<TaskAddress>)>, Error> {
    let graph = scheduler.graph;
    let head = git::head(sys, &graph.workspace().folder)
        .await
        .map_err(ReleaseError::from_git_history)?;
    let mut jobs = Vec::new();
    for check in release::peer_checks(sys, graph, releases, &head).await? {
        let task = graph
            .task(&check.task)
            .expect("a peer check names a task of the graph");
        let with_peer = peer_commit::with_peer(sys, &check.peer);
        let keys =
            ci_jobs_view::resolve(&with_peer, scheduler, slice::from_ref(&check.task)).await?;
        if keys.get(&check.task).is_some_and(ci_jobs_view::is_stale) {
            let id = JobId {
                project: check.task.project.clone(),
                runner: job::runner_of(task).to_owned(),
                kind: JobKind::Check(check.clone()),
            };
            jobs.push((id, vec![check.task]));
        }
    }
    jobs.sort();
    jobs.dedup();
    Ok(jobs)
}

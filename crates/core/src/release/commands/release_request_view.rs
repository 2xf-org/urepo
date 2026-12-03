//! `urepo release request`: dispatching the release workflow, which is the
//! request.

use serde::Serialize;

use crate::error::{Error, Exits};
use crate::model::{Commit, DryRun, ReleaseAddress};
use crate::release::capabilities::capabilities::{Capabilities, Reach};
use crate::release::commands::release_plan_view;
use crate::release::reconciler::survey;
use crate::release::release_error::ReleaseError;
use crate::release::request::{ReleaseInputs, Waiver};
use crate::release::subject::{self, Subject};
use crate::session::Session;

/// The view of `urepo release request`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReleaseRequestView {
    /// The version of the view.
    pub v: u32,
    /// Whether the workflow was asked to run.
    pub dry_run: DryRun,
    /// What the release workflow was, or would be, asked to run with.
    pub inputs: ReleaseInputs,
    /// The name its run has.
    pub run_name: String,
}

/// Dispatches the release workflow on the main branch to request `address`
/// at `commit`, or by default at the commit live in the preceding
/// environment, waiving `waiver`'s gate.
///
/// # Errors
///
/// When the address names no release, the gate cannot be waived or no
/// reason is given, the commit is not on the main branch, there is no
/// target, or GitHub fails to answer.
pub async fn request(
    session: &Session<'_>,
    capabilities: Capabilities<'_>,
    address: &ReleaseAddress,
    commit: Option<&Commit>,
    waiver: Option<Waiver>,
    dry_run: DryRun,
) -> Result<ReleaseRequestView, Error> {
    let sys = session.sys();
    let graph = session.graph().await?;
    let reach = Reach::of(capabilities, session, graph)?;
    let subject = Subject::new(graph, address)?;
    if let Some(waiver) = &waiver {
        if !waiver.gate.waivable() {
            return Err(ReleaseError::Unwaivable { gate: waiver.gate }.into());
        }
        if waiver.reason.trim().is_empty() {
            return Err(ReleaseError::Override {
                reason: "a request that waives a gate gives a reason with --reason".to_owned(),
            }
            .into());
        }
    }
    let commit = match commit {
        Some(commit) => commit.clone(),
        None => {
            let main = survey::main_head(sys, graph, reach).await?;
            let live = reach
                .github
                .live_commit(sys, &subject.environment.name, &subject.project.name)
                .await?;
            release_plan_view::default_target(sys, graph, reach, &subject, &main, live.as_ref())
                .await?
        }
    };
    let branch = subject::main_branch(graph)?;
    let commit = reach
        .history
        .on_branch(sys, &commit, branch)
        .await?
        .ok_or_else(|| ReleaseError::NotOnBranch {
            commit,
            branch: branch.to_owned(),
        })?;
    let inputs = ReleaseInputs {
        address: address.clone(),
        commit,
        waiver,
    };
    if dry_run == DryRun::Off {
        reach.github.dispatch_release(sys, branch, &inputs).await?;
    }
    Ok(ReleaseRequestView {
        v: 1,
        dry_run,
        run_name: inputs.run_name(),
        inputs,
    })
}

impl Exits for ReleaseRequestView {}

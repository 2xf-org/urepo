//! `urepo release request`: asking GitHub to run the release workflow for a release, which then
//! runs `urepo ci request`.

use serde::Serialize;
use urepo_sys::Sys;

use crate::error::{Error, Exits};
use crate::graph::Graph;
use crate::model::DryRun;
use crate::model::{Commit, Gate, ReleaseAddress};
use crate::release::capabilities::capabilities::{Capabilities, Reach};
use crate::release::capabilities::github::ReleaseInputs;
use crate::release::commands::release_plan_view;
use crate::release::release_error::ReleaseError;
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
}

/// The gates a request waives, and why: `--override` and `--reason`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Waiver {
    /// The gates waived.
    pub gates: Vec<Gate>,
    /// Why, required when `gates` is not empty.
    pub reason: Option<String>,
}

/// Asks GitHub to run the release workflow for `address` at `commit`, or at
/// the plan's default target.
///
/// # Errors
///
/// When the address names no release, a gate cannot be waived or no reason
/// is given, the commit is not on the main branch, there is no target, or
/// GitHub fails to answer.
pub async fn request(
    session: &Session<'_>,
    capabilities: Capabilities<'_>,
    address: &ReleaseAddress,
    commit: Option<&Commit>,
    waiver: &Waiver,
    dry_run: DryRun,
) -> Result<ReleaseRequestView, Error> {
    let sys = session.sys();
    let graph = session.graph().await?;
    let capabilities = Reach::new(capabilities, session.registry()?);
    let subject = Subject::new(graph, address)?;
    check_waiver(&waiver.gates, waiver.reason.as_deref())?;
    let commit = match commit {
        Some(commit) => commit.clone(),
        None => release_plan_view::default_target_of(sys, graph, capabilities, &subject).await?,
    };
    check_on_main(sys, graph, capabilities, &commit).await?;
    let inputs = ReleaseInputs {
        project: address.project.clone(),
        environment: address.environment.clone(),
        commit,
        overrides: waiver.gates.clone(),
        reason: waiver.reason.clone(),
    };
    if dry_run == DryRun::Off {
        capabilities.github.dispatch_release(sys, &inputs).await?;
    }
    Ok(ReleaseRequestView {
        v: 1,
        dry_run,
        inputs,
    })
}

/// Refuses a waiver of *checks* or *approvals*, and one without a reason.
pub(super) fn check_waiver(overrides: &[Gate], reason: Option<&str>) -> Result<(), ReleaseError> {
    let (unwaivable, no_reason) = Gate::check_waiver(overrides, reason);
    if let Some(gate) = unwaivable.first() {
        return Err(ReleaseError::Unwaivable { gate: *gate });
    }
    if no_reason {
        return Err(ReleaseError::Override {
            reason: "a release that waives a gate gives a reason with --reason".to_owned(),
        });
    }
    Ok(())
}

/// Refuses a commit that is not on the main branch, which has no trusted
/// records and was approved by no one.
pub(super) async fn check_on_main(
    sys: &dyn Sys,
    graph: &Graph,
    capabilities: Reach<'_>,
    commit: &Commit,
) -> Result<(), ReleaseError> {
    let branch = subject::main_branch(graph)?;
    if capabilities
        .history
        .is_ancestor(sys, commit, branch)
        .await?
    {
        return Ok(());
    }
    Err(ReleaseError::NotOnBranch {
        commit: commit.clone(),
        branch: branch.to_owned(),
    })
}

impl Exits for ReleaseRequestView {}

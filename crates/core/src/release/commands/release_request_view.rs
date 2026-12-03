//! `urepo release request` and `urepo release approve`: asking GitHub to run the release workflow,
//! whose `request` job then records the request or the approval with `urepo ci request`.

use serde::Serialize;
use urepo_sys::Sys;

use crate::error::{Error, Exits};
use crate::graph::Graph;
use crate::model::DryRun;
use crate::model::{Commit, Gate, ProjectName, ReleaseAddress};
use crate::release::capabilities::capabilities::{Capabilities, Reach};
use crate::release::capabilities::github::ReleaseInputs;
use crate::release::commands::release_plan_view;
use crate::release::release_error::ReleaseError;
use crate::release::requests::read;
use crate::release::requests::record::Action;
use crate::release::subject::{self, Subject};
use crate::session::Session;

/// The view of `urepo release request` and `urepo release approve`.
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

/// Asks GitHub to run the release workflow to request `address` at `commit`,
/// or at the plan's default target, with the partners `with` at the same
/// commit.
///
/// # Errors
///
/// When an address names no release, a gate cannot be waived or no reason
/// is given, the commit is not on the main branch, there is no target, or
/// GitHub fails to answer.
pub async fn request(
    session: &Session<'_>,
    capabilities: Capabilities<'_>,
    address: &ReleaseAddress,
    with: &[ProjectName],
    commit: Option<&Commit>,
    waiver: &Waiver,
    dry_run: DryRun,
) -> Result<ReleaseRequestView, Error> {
    let sys = session.sys();
    let graph = session.graph().await?;
    let capabilities = Reach::of(capabilities, session, graph)?;
    let subject = Subject::new(graph, address)?;
    for partner in with {
        Subject::new(
            graph,
            &ReleaseAddress {
                project: partner.clone(),
                environment: address.environment.clone(),
            },
        )?;
    }
    check_waiver(&waiver.gates, waiver.reason.as_deref())?;
    let commit = match commit {
        Some(commit) => commit.clone(),
        None => release_plan_view::default_target_of(sys, graph, capabilities, &subject).await?,
    };
    check_on_main(sys, graph, capabilities, &commit).await?;
    let inputs = ReleaseInputs {
        action: Action::Request,
        project: address.project.clone(),
        with: with.to_vec(),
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

/// Asks GitHub to run the release workflow to approve the newest request for
/// `address`, and for each partner in `with`, which must be for the same
/// commit.
///
/// # Errors
///
/// When an address names no release, it has no request, the requests are for
/// different commits, or GitHub fails to answer.
pub async fn approve(
    session: &Session<'_>,
    capabilities: Capabilities<'_>,
    address: &ReleaseAddress,
    with: &[ProjectName],
    dry_run: DryRun,
) -> Result<ReleaseRequestView, Error> {
    let sys = session.sys();
    let graph = session.graph().await?;
    let capabilities = Reach::of(capabilities, session, graph)?;
    let main_branch = subject::main_branch(graph)?;
    let mut commits = Vec::with_capacity(with.len() + 1);
    for project in std::iter::once(&address.project).chain(with) {
        let member = ReleaseAddress {
            project: project.clone(),
            environment: address.environment.clone(),
        };
        let subject = Subject::new(graph, &member)?;
        let newest = read::newest(sys, capabilities.github, &subject, main_branch)
            .await?
            .ok_or_else(|| ReleaseError::Refused {
                reason: format!("{member} has no request to approve"),
            })?;
        commits.push(newest.record.commit);
    }
    let [commit, rest @ ..] = commits.as_slice() else {
        return Err(ReleaseError::Refused {
            reason: format!("{address} has no request to approve"),
        }
        .into());
    };
    if let Some(other) = rest.iter().find(|other| *other != commit) {
        return Err(ReleaseError::Refused {
            reason: format!(
                "the newest requests are for {commit} and {other}: approve them one by one"
            ),
        }
        .into());
    }
    let inputs = ReleaseInputs {
        action: Action::Approve,
        project: address.project.clone(),
        with: with.to_vec(),
        environment: address.environment.clone(),
        commit: commit.clone(),
        overrides: Vec::new(),
        reason: None,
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

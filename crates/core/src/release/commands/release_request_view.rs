//! `urepo release request`: asking the forge to record a request.

use serde::Serialize;

use crate::error::{Error, Exits};
use crate::model::{Commit, DryRun, ReleaseAddress};
use crate::release::capabilities::capabilities::{Capabilities, Reach};
use crate::release::commands::release_plan_view;
use crate::release::reconciler::survey;
use crate::release::release_error::ReleaseError;
use crate::release::request::{Ask, Scope, Waiver};
use crate::release::subject::{self, Subject};
use crate::session::Session;

/// The view of `urepo release request`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReleaseRequestView {
    /// The version of the view.
    pub v: u32,
    /// Whether the request was made.
    pub dry_run: DryRun,
    /// What was, or would be, asked for.
    pub request: Ask,
    /// The name the forge shows the request under.
    pub name: String,
}

/// Requests the releases of `scope` at `commit` on the main branch, waiving
/// `waiver`'s gate. Without `commit`, one release takes the commit live in
/// the preceding environment now, and `all@<environment>` leaves each
/// project to the commit live for it there when the request is made.
///
/// # Errors
///
/// When the scope names no release, the gate cannot be waived or no
/// reason is given, the commit is not on the main branch, there is no
/// target, or the forge fails to answer.
pub async fn request(
    session: &Session<'_>,
    capabilities: Capabilities<'_>,
    scope: &Scope,
    commit: Option<&Commit>,
    waiver: Option<Waiver>,
    dry_run: DryRun,
) -> Result<ReleaseRequestView, Error> {
    let sys = session.sys();
    let graph = session.graph().await?;
    let reach = Reach::of(capabilities, session, graph)?;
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
    let branch = subject::main_branch(graph)?;
    let commit = match (commit, &scope.project) {
        (Some(commit), _) => Some(commit.clone()),
        (None, None) => None,
        (None, Some(project)) => {
            let address = ReleaseAddress {
                project: project.clone(),
                environment: scope.environment.clone(),
            };
            let subject = Subject::new(graph, &address)?;
            let main = survey::main_head(sys, graph, reach).await?;
            let live = reach
                .forge
                .live_commit(sys, &subject.environment.name, &subject.project.name)
                .await?;
            let target = release_plan_view::default_target(
                sys,
                graph,
                reach,
                &subject,
                &main,
                live.as_ref(),
            )
            .await?;
            Some(target)
        }
    };
    let commit = match commit {
        Some(commit) => Some(
            reach
                .history
                .on_branch(sys, &commit, branch)
                .await?
                .ok_or_else(|| ReleaseError::NotOnBranch {
                    commit,
                    branch: branch.to_owned(),
                })?,
        ),
        None => None,
    };
    let ask = Ask {
        scope: scope.clone(),
        commit,
        waiver,
    };
    let name = reach.forge.request(sys, branch, &ask, dry_run).await?;
    Ok(ReleaseRequestView {
        v: 1,
        dry_run,
        request: ask,
        name,
    })
}

impl Exits for ReleaseRequestView {}

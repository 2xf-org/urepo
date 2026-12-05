//! The stateless release reconciler for one project in one environment.
//!
//! It holds no state between runs. Each run reads the request, the
//! deployments and the trusted records afresh, so a release that stopped
//! halfway is applied again by the next run, until a deployment records it.

use urepo_sys::{Overlay, Sys};

use crate::error::Error;
use crate::graph::Graph;
use crate::model::{DryRun, TaskAddress};
use crate::release::capabilities::capabilities::{self, Reach};
use crate::release::capabilities::forge::ReleaseState;
use crate::release::capabilities::task_runner::{TaskRunner, TasksOutcome};
use crate::release::commands::ci_apply_view::{ReleaseOutcome, ReleaseReport};
use crate::release::reconciler::desired::Desired;
use crate::release::reconciler::gates;
use crate::release::reconciler::hold::{self, Hold};
use crate::release::reconciler::survey::{self, Survey};
use crate::release::reconciler::table_commands::{self, Applied, Checkout, Placeholders};
use crate::release::release_error::ReleaseError;
use crate::release::subject::Subject;

/// Runs the reconciler for `subject`: reads what is live and desired,
/// evaluates the gates, and unless `dry_run` is on or something holds it,
/// runs `prepare` and `apply` in a checkout of the desired commit and records
/// the attempt as a deployment with the status *success* or *failure*. The
/// caller already holds the concurrency group `urepo-<environment>-<project>`.
///
/// When the tasks of `prepare` cannot be run at all (a configuration error, a
/// store that does not answer), the run ends with [`ReleaseError::Tasks`],
/// which exits 2 or 4 as its cause does, rather than reporting a failed
/// release.
pub(crate) async fn reconcile(
    sys: &dyn Sys,
    graph: &Graph,
    reach: Reach<'_>,
    tasks: &dyn TaskRunner,
    subject: &Subject<'_>,
    dry_run: DryRun,
) -> Result<ReleaseReport, Error> {
    let main = survey::main_head(sys, graph, reach).await?;
    let survey = Survey::take(sys, graph, reach, subject, &main).await?;
    let mut report = ReleaseReport {
        project: subject.project.name.clone(),
        environment: subject.environment.name.clone(),
        live: survey.live.clone(),
        desired: survey.desired.commit().cloned(),
        requested_by: survey
            .desired
            .request()
            .map(|request| request.actor.clone()),
        outcome: ReleaseOutcome::Live,
        reason: None,
        gates: Vec::new(),
        prepare: None,
        output: None,
    };
    if let Desired::Nothing { reason } = &survey.desired {
        report.outcome = ReleaseOutcome::Nothing;
        report.reason = Some(reason.clone());
        return Ok(report);
    }
    let Some(target) = survey.pending().cloned() else {
        return Ok(report);
    };
    let gated = gates::evaluate(sys, graph, reach, subject, &target).await?;
    report.gates.clone_from(&gated.gates);
    let hold = hold::held_by(sys, reach, subject, &survey.desired, &target, &gated).await?;
    if let Some(hold) = hold {
        report.outcome = ReleaseOutcome::Held;
        report.reason = Some(match &hold {
            Hold::Gate(gate) => format!("the gate {} holds it: {}", gate.gate, gate.reason),
            Hold::FailedAttempt(_) => hold.reason(),
        });
        return Ok(report);
    }
    if dry_run == DryRun::On {
        report.outcome = ReleaseOutcome::WouldApply;
        return Ok(report);
    }
    let prepare = addresses(graph, subject)?;
    let tooled = reach.tooled(sys, subject.project).await?;
    let checkout = Checkout::of(sys, graph, reach.history, &target).await?;
    let applied = async {
        if !prepare.is_empty() {
            let tokenless = capabilities::without_credentials(reach.forge, Overlay::new(sys));
            let prepared = tasks
                .run(&tokenless, &checkout.root, &prepare)
                .await
                .map_err(|error| ReleaseError::Tasks {
                    address: subject.address(),
                    source: Box::new(error),
                })?;
            let failed = matches!(prepared, TasksOutcome::Failed { .. });
            report.prepare = Some(prepared);
            if failed {
                return Ok(None);
            }
        }
        let placeholders = Placeholders {
            subject,
            commit: &target,
            from: survey.live.as_ref(),
        };
        let applied =
            table_commands::apply(&tooled, reach.registry, &placeholders, &checkout.root).await?;
        Ok::<_, Error>(Some(applied))
    }
    .await;
    checkout.close(sys, reach.history).await?;
    let state = match applied? {
        None => {
            report.outcome = ReleaseOutcome::Failed;
            report.reason = Some("a task of `prepare` failed".to_owned());
            ReleaseState::Failure
        }
        Some(Applied::Failed(output)) => {
            report.outcome = ReleaseOutcome::Failed;
            report.reason = Some("`apply` failed".to_owned());
            report.output = Some(output);
            ReleaseState::Failure
        }
        Some(Applied::Succeeded(output)) => {
            report.outcome = ReleaseOutcome::Applied;
            report.output = Some(output).filter(|output| !output.is_empty());
            ReleaseState::Success
        }
    };
    reach
        .forge
        .record_release(
            sys,
            &subject.environment.name,
            &subject.project.name,
            &target,
            survey.desired.request().map(|request| request.id),
            state,
        )
        .await?;
    Ok(report)
}

/// The tasks the release table's `prepare` names.
pub(crate) fn addresses(graph: &Graph, subject: &Subject<'_>) -> Result<Vec<TaskAddress>, Error> {
    let mut addresses = Vec::new();
    for reference in &subject.table.prepare {
        addresses.extend(graph.resolve(&subject.project.name, reference)?);
    }
    Ok(addresses)
}

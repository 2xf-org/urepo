//! The gate *after*: the target is live on every instance of the preceding environment, for at
//! least its `soak`.

use urepo_sys::{Sys, Timestamp};

use crate::error::Error;
use crate::graph::Graph;
use crate::model::{Commit, Gate};
use crate::release::capabilities::capabilities::Reach;
use crate::release::gates::gate_report::{self, GateReport, GateState};
use crate::release::reconciler::desired::Desired;
use crate::release::reconciler::live::Live;
use crate::release::reconciler::rollout::Rollout;
use crate::release::subject::Subject;

/// The gate *after*: the target is live on every instance of the preceding
/// environment, for at least `soak`.
pub(super) async fn evaluate(
    sys: &dyn Sys,
    graph: &Graph,
    capabilities: Reach<'_>,
    subject: &Subject<'_>,
    desired: &Desired,
    target: &Commit,
) -> Result<GateReport, Error> {
    let Some(before) = subject.preceding_release(graph) else {
        return Ok(GateReport::new(
            Gate::After,
            GateState::Absent,
            format!("{} follows no environment", subject.environment.name),
        ));
    };
    if let Some(report) = gate_report::waived(Gate::After, desired) {
        return Ok(report);
    }
    let before = match before {
        Ok(before) => before,
        Err(preceding) => {
            return Ok(GateReport::new(
                Gate::After,
                GateState::Held,
                format!(
                    "{} takes no part in {preceding}; set `after` in its release table to an \
                     environment it takes part in, or to `false` to follow none",
                    subject.project.name
                ),
            ));
        }
    };
    let preceding = &before.environment.name;
    let held = |reason: String| Ok(GateReport::new(Gate::After, GateState::Held, reason));
    let rollout = Rollout::of(sys, graph, capabilities.registry, &before).await?;
    let mut since: Option<Timestamp> = None;
    for instance in &rollout.instances {
        let live = Live::read(
            sys,
            capabilities.github,
            &before.record_name(instance.as_ref()),
        )
        .await?;
        if live.commit.as_ref() != Some(target) {
            return held(format!(
                "{target} is not live on every instance of {preceding}"
            ));
        }
        since = since.max(live.since);
    }
    let Some(soak) = subject.table.gates.soak else {
        return Ok(GateReport::new(
            Gate::After,
            GateState::Passed,
            format!("{target} is live in {preceding}"),
        ));
    };
    let since = since.unwrap_or_default();
    let elapsed = sys.wall().since_epoch().saturating_sub(since.since_epoch());
    if elapsed < soak.as_duration() {
        return held(format!(
            "{target} has been live in {preceding} since {since}, short of the soak of {soak}"
        ));
    }
    Ok(GateReport::new(
        Gate::After,
        GateState::Passed,
        format!("{target} has been live in {preceding} for at least {soak}"),
    ))
}

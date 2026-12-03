//! The gate *approvals*: enough people from `approvers` asked for or approved the request.

use std::collections::BTreeSet;

use urepo_sys::Sys;

use crate::model::{Commit, Gate};
use crate::release::capabilities::capabilities::Reach;
use crate::release::gates::gate_report::{self, GateReport, GateState};
use crate::release::gates::main_settings::MainSettings;
use crate::release::reconciler::desired::Desired;
use crate::release::release_error::ReleaseError;
use crate::release::subject::Subject;

/// The gate *approvals*: at least `approvals` people from `approvers` asked
/// for the request that set the target or approved it. Each run that
/// recorded one is traced to the account that dispatched it.
pub(super) async fn evaluate(
    sys: &dyn Sys,
    capabilities: Reach<'_>,
    subject: &Subject<'_>,
    desired: &Desired,
    target: &Commit,
    settings: Option<&MainSettings>,
) -> Result<GateReport, ReleaseError> {
    let held = |reason: String| Ok(GateReport::new(Gate::Approvals, GateState::Held, reason));
    if subject.environment.auto {
        return Ok(GateReport::new(
            Gate::Approvals,
            GateState::Absent,
            format!("{} is automatic", subject.environment.name),
        ));
    }
    let Some(settings) = settings else {
        return held(gate_report::no_table_on_main(subject));
    };
    if settings.approvals == 0 {
        return Ok(GateReport::new(
            Gate::Approvals,
            GateState::Absent,
            "no approvals are required",
        ));
    }
    let Desired::Requested(requested) = desired else {
        return held(format!("no request sets {target}"));
    };
    if requested.record.commit != *target {
        return held(format!(
            "the newest request is for {}, not {target}",
            requested.record.commit
        ));
    }
    let people = std::iter::once(&requested.record.actor).chain(&requested.approvals);
    let counted = counted_approvers(sys, capabilities, people, &settings.approvers).await?;
    let count = u32::try_from(counted.len()).unwrap_or(u32::MAX);
    let summary = format!(
        "the request of run {} has {count} of {} approvals",
        requested.record.run, settings.approvals
    );
    if count < settings.approvals {
        return held(summary);
    }
    Ok(GateReport::new(Gate::Approvals, GateState::Passed, summary))
}

/// The accounts among `people` that `approvers` names, as an account or
/// through a team, each once.
async fn counted_approvers(
    sys: &dyn Sys,
    capabilities: Reach<'_>,
    people: impl Iterator<Item = &String>,
    approvers: &[String],
) -> Result<BTreeSet<String>, ReleaseError> {
    let mut counted = BTreeSet::new();
    for person in people {
        let mut named = false;
        for approver in approvers {
            named = if approver.contains('/') {
                capabilities
                    .github
                    .team_member(sys, approver, person)
                    .await?
            } else {
                approver.eq_ignore_ascii_case(person)
            };
            if named {
                break;
            }
        }
        if named {
            counted.insert(person.to_ascii_lowercase());
        }
    }
    Ok(counted)
}

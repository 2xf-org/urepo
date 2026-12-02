//! The gate *approvals*: enough approving reviews of the release pull request's final commit
//! from `approvers`.

use std::collections::BTreeSet;

use urepo_sys::Sys;

use crate::model::{Commit, Gate};
use crate::release::capabilities::capabilities::Reach;
use crate::release::capabilities::github::PullRequest;
use crate::release::gates::gate_report::{self, GateReport, GateState};
use crate::release::gates::main_settings::MainSettings;
use crate::release::reconciler::desired::Desired;
use crate::release::release_error::ReleaseError;
use crate::release::subject::Subject;

/// The gate *approvals*: the pull request that set the target has enough
/// approving reviews of its final commit from `approvers`, not counting its
/// author or the author of that commit.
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
    let Desired::File { file, merged } = desired else {
        return held(format!("no release file sets {target}"));
    };
    if file.commit != *target {
        return held(format!(
            "the release file sets {}, not {target}",
            file.commit
        ));
    }
    let Some(request) = capabilities.github.pull_request(sys, merged).await? else {
        return held(format!(
            "{merged}, which set the release file, came from no pull request"
        ));
    };
    let counted = counted_approvers(sys, capabilities, &request, &settings.approvers).await?;
    let count = u32::try_from(counted.len()).unwrap_or(u32::MAX);
    let summary = format!(
        "pull request #{} has {count} of {} approvals",
        request.number, settings.approvals
    );
    if count < settings.approvals {
        return held(summary);
    }
    Ok(GateReport::new(Gate::Approvals, GateState::Passed, summary))
}

/// The reviewers whose approval counts: of the final commit, from an
/// account or a team in `approvers`, and neither the pull request's author
/// nor the final commit's.
async fn counted_approvers(
    sys: &dyn Sys,
    capabilities: Reach<'_>,
    request: &PullRequest,
    approvers: &[String],
) -> Result<BTreeSet<String>, ReleaseError> {
    let mut counted = BTreeSet::new();
    for approval in &request.approvals {
        let reviewer = approval.reviewer.as_str();
        if approval.commit != request.head
            || reviewer.eq_ignore_ascii_case(&request.author)
            || reviewer.eq_ignore_ascii_case(&request.head_author)
        {
            continue;
        }
        let mut named = false;
        for approver in approvers {
            named = if approver.contains('/') {
                capabilities
                    .github
                    .team_member(sys, approver, reviewer)
                    .await?
            } else {
                approver.eq_ignore_ascii_case(reviewer)
            };
            if named {
                break;
            }
        }
        if named {
            counted.insert(reviewer.to_ascii_lowercase());
        }
    }
    Ok(counted)
}

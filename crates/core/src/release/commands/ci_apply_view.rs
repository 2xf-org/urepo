//! `urepo ci apply <release>`: the reconciler for one pending release.

use std::fmt::{self, Display};

use serde::Serialize;

use crate::error::{Error, ExitStatus, Exits};
use crate::model::{Commit, DryRun, EnvironmentName, ProjectName, ReleaseAddress};
use crate::release::capabilities::capabilities::{Capabilities, Reach};
use crate::release::capabilities::task_runner::{TaskRunner, TasksOutcome};
use crate::release::reconciler::gates::GateReport;
use crate::release::reconciler::reconciler;
use crate::release::subject::Subject;
use crate::session::Session;

/// The view of `urepo ci apply <release>`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CiApplyView {
    /// The version of the view.
    pub v: u32,
    /// Whether anything was changed.
    pub dry_run: DryRun,
    /// What the reconciler did.
    pub release: ReleaseReport,
}

/// What the reconciler did with one project in one environment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReleaseReport {
    /// The project.
    pub project: ProjectName,
    /// The environment.
    pub environment: EnvironmentName,
    /// The commit live before this run.
    pub live: Option<Commit>,
    /// The desired commit, when there is one.
    pub desired: Option<Commit>,
    /// The account that requested the desired commit, when a request set it.
    pub requested_by: Option<String>,
    /// How the release ended.
    pub outcome: ReleaseOutcome,
    /// Why nothing is desired, what holds the release, or why it failed,
    /// when a sentence says more than the outcome.
    pub reason: Option<String>,
    /// Every gate, when they were evaluated.
    pub gates: Vec<GateReport>,
    /// How the tasks of `prepare` ended, when they ran.
    pub prepare: Option<TasksOutcome>,
    /// What `apply` wrote, when it ran and wrote anything.
    pub output: Option<String>,
}

/// How a release ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReleaseOutcome {
    /// Nothing is desired: no request, or no commit passes its checks.
    Nothing,
    /// The desired commit is live.
    Live,
    /// A gate or a failed attempt holds the release.
    Held,
    /// A dry run: the gates pass and the release would be applied.
    WouldApply,
    /// The release was applied and recorded.
    Applied,
    /// `prepare` or `apply` failed.
    Failed,
}

/// How the release ended, in a word or two.
impl Display for ReleaseOutcome {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Nothing => "nothing is desired",
            Self::Live => "live",
            Self::Held => "held",
            Self::WouldApply => "would apply",
            Self::Applied => "applied",
            Self::Failed => "failed",
        })
    }
}

/// Runs the reconciler for the release `address`, as `urepo ci apply` does
/// inside the concurrency group `urepo-<environment>-<project>`.
///
/// The desired commit, the live commit and the gates are computed here,
/// when the run already holds its group, and never taken from
/// [`ci_apply_list`](crate::release::ci_apply_list): a run that waited in the
/// queue would otherwise apply a plan made before the run ahead of it
/// changed what is live. A release that a gate holds by now is not a
/// failure.
///
/// # Errors
///
/// When the address names no release, or the forge, the history, the store or a
/// command fails to answer. A held or failed release is a state of the view,
/// not an error.
pub async fn ci_apply(
    session: &Session<'_>,
    capabilities: Capabilities<'_>,
    tasks: &dyn TaskRunner,
    address: &ReleaseAddress,
    dry_run: DryRun,
) -> Result<CiApplyView, Error> {
    let sys = session.sys();
    let graph = session.graph().await?;
    let reach = Reach::of(capabilities, session, graph)?;
    let subject = Subject::new(graph, address)?;
    let release = reconciler::reconcile(sys, graph, reach, tasks, &subject, dry_run).await?;
    Ok(CiApplyView {
        v: 1,
        dry_run,
        release,
    })
}

/// 1 when the release failed; 0 otherwise, a held release included.
impl Exits for CiApplyView {
    fn exit_status(&self) -> ExitStatus {
        match self.release.outcome {
            ReleaseOutcome::Failed => ExitStatus::TaskFailed,
            ReleaseOutcome::Nothing
            | ReleaseOutcome::Live
            | ReleaseOutcome::Held
            | ReleaseOutcome::WouldApply
            | ReleaseOutcome::Applied => ExitStatus::Success,
        }
    }
}

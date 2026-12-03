//! `urepo ci apply <release>`: the reconciler for one pending release.

use std::fmt::{self, Display};

use serde::Serialize;

use crate::error::{Error, ExitStatus, Exits};
use crate::model::DryRun;
use crate::model::{Commit, EnvironmentName, InstanceName, ProjectName, ReleaseAddress};
use crate::release::capabilities::capabilities::{Capabilities, Reach};
use crate::release::capabilities::task_runner::{TaskRunner, TasksOutcome};
use crate::release::gates::gate_report::GateReport;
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
    /// The desired commit, when there is one.
    pub desired: Option<Commit>,
    /// How the release ended.
    pub outcome: ReleaseOutcome,
    /// Why nothing is desired, or why the release stopped, when a sentence
    /// says more than the outcome.
    pub reason: Option<String>,
    /// Every gate, when they were evaluated.
    pub gates: Vec<GateReport>,
    /// Each instance, in the order of the rollout.
    pub instances: Vec<InstanceReport>,
    /// How the tasks of `prepare` ended, when they ran in the project's
    /// checkout.
    pub prepare: Option<TasksOutcome>,
    /// How the tasks of `before` ended, when they ran.
    pub before: Option<TasksOutcome>,
    /// How the tasks of `finally` ended, when they ran. In a joint release
    /// the lead's `before` and `finally` cover the tasks of every project.
    pub finally: Option<TasksOutcome>,
    /// In a joint release, the bound projects that move with this one, each
    /// with its own gates and instances.
    pub partners: Vec<ReleaseReport>,
}

/// How a release ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReleaseOutcome {
    /// Nothing is desired: no release file, or no commit passes its checks.
    Nothing,
    /// The desired commit is live on every instance.
    Live,
    /// A `current` command disagrees with the deployment records.
    Drift,
    /// A gate holds the release.
    Held,
    /// A dry run: the gates pass and the release would be applied.
    WouldApply,
    /// Every pending instance was applied.
    Applied,
    /// An instance, `prepare` or `before` failed, which ended the release.
    Failed,
}

/// How the release ended, in a word or two; a gate holding it is *held*.
impl Display for ReleaseOutcome {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Nothing => "nothing is desired",
            Self::Live => "live",
            Self::Drift => "drift",
            Self::Held => "held",
            Self::WouldApply => "would apply",
            Self::Applied => "applied",
            Self::Failed => "failed",
        })
    }
}

/// What happened to one instance.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct InstanceReport {
    /// The instance, `None` for the unnamed one.
    pub instance: Option<InstanceName>,
    /// The commit live on it before this run, from the deployment records.
    pub live: Option<Commit>,
    /// What this run did with it.
    #[serde(flatten)]
    pub outcome: InstanceOutcome,
}

/// What a run did with one instance.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum InstanceOutcome {
    /// Nothing: it was live on the desired commit already, or nothing is
    /// desired.
    Live,
    /// Its `current` command reports another commit than its records.
    Drift {
        /// What `current` reports.
        current: Option<Commit>,
    },
    /// A gate holds the release.
    Held,
    /// A dry run: it would be applied.
    WouldApply,
    /// It was applied and its record set to *success*.
    Applied,
    /// Its `apply` failed and its record was set to *failure*.
    Failed {
        /// What `apply` wrote, or why it did not run.
        output: String,
    },
    /// The release ended before its turn; its record was set to *failure*.
    NotStarted,
}

/// What happened to the instance, in a word or two; a failure's output is
/// the report's to show.
impl Display for InstanceOutcome {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Live => "live",
            Self::Drift { .. } => "drift",
            Self::Held => "held",
            Self::WouldApply => "would apply",
            Self::Applied => "applied",
            Self::Failed { .. } => "failed",
            Self::NotStarted => "not started",
        })
    }
}

/// Runs the reconciler for the release `address`, as `urepo ci apply` does
/// inside the concurrency group `urepo-<environment>-<project>`.
///
/// The desired commit, the live commits and the gates are computed here,
/// when the run already holds its group, and never taken from
/// [`ci_apply_list`](crate::release::ci_apply_list): a run that waited in the queue
/// would otherwise apply a plan made before the run ahead of it changed the
/// records. The TLA+ model found that trace (`docs/model/README.md`, "The
/// group and the gates").
///
/// # Errors
///
/// When the address names no release, the configuration on the main branch
/// is wrong, or GitHub, the history, the store or a command fails to answer.
/// A held or failed release is a state of the view, not an error.
pub async fn ci_apply(
    session: &Session<'_>,
    capabilities: Capabilities<'_>,
    tasks: &dyn TaskRunner,
    address: &ReleaseAddress,
    dry_run: DryRun,
) -> Result<CiApplyView, Error> {
    let sys = session.sys();
    let graph = session.graph().await?;
    let capabilities = Reach::of(capabilities, session, graph)?;
    let subject = Subject::new(graph, address)?;
    let release = reconciler::reconcile(sys, graph, capabilities, tasks, &subject, dry_run).await?;
    Ok(CiApplyView {
        v: 1,
        dry_run,
        release,
    })
}

/// 0 when the release is live, applied or would be, 1 when it failed, 3
/// when a gate or drift holds it.
impl Exits for CiApplyView {
    fn exit_status(&self) -> ExitStatus {
        match self.release.outcome {
            ReleaseOutcome::Nothing
            | ReleaseOutcome::Live
            | ReleaseOutcome::WouldApply
            | ReleaseOutcome::Applied => ExitStatus::Success,
            ReleaseOutcome::Failed => ExitStatus::TaskFailed,
            ReleaseOutcome::Held | ReleaseOutcome::Drift => ExitStatus::Held,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::release::capabilities::task_runner::TasksOutcome;
    use crate::release::gates::gate_report::GateState;

    #[test]
    fn a_release_held_by_a_gate_reads_held() {
        assert_eq!(ReleaseOutcome::Held.to_string(), "held");
        assert_eq!(InstanceOutcome::Held.to_string(), "held");
        assert_eq!(GateState::Held.to_string(), "holds");
    }

    #[test]
    fn a_failure_reads_failed_without_its_output() {
        let output = "boom".to_owned();
        assert_eq!(
            InstanceOutcome::Failed {
                output: output.clone()
            }
            .to_string(),
            "failed"
        );
        assert_eq!(TasksOutcome::Failed { output }.to_string(), "failed");
    }
}

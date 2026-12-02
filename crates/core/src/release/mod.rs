//! Releases: environments, the release file, the gates, the reconciler,
//! instances and rollout, and the commands that plan, request and apply
//! them.
//!
//! The core reaches GitHub, the repository's history, the store's trusted
//! records and the scheduler through the traits of this folder. Each public
//! function takes only those it uses: the first three travel together as
//! [`Capabilities`], and only `ci_apply` takes a [`TaskRunner`].
//!
//! Release reconciliation rules:
//!
//! - The main branch is the `source` of the first environment. Release
//!   files, and `approvals`, `approvers` and `window`, are read at its head.
//! - An automatic environment takes the newest commit of that branch that
//!   changes the project or a project it depends on and passes its checks,
//!   looking no further back than a commit live on every instance.
//! - *After* passes when the target is live on every instance of the
//!   preceding environment; `soak` counts from the latest of their records.
//! - An approver with a `/` is a team, `organization/team`. Neither the pull
//!   request's author nor the author of its final commit counts.
//! - An `{image:NAME}` without a trusted digest holds the gate *checks*.
//! - A drift that `current` reports holds the release, as a gate does.
//! - When a release fails, the records of instances it did not reach are
//!   set to *failure*.
//! - `rollout` must place every instance in a wave; `*` places the rest.
//!
//! `capabilities/` holds the traits a release reaches the world through (GitHub, git history,
//! trusted records, and the task runner) and the value types they carry, `gates/` evaluates the
//! release gates and reads main-branch settings, `reconciler/` runs the eight-step reconciliation
//! loop with desired commits, live records, rollouts, and table commands, `contracts/` handles
//! contract hashes, joint releases, and peer checks, and `commands/` implements the `urepo release`
//! and `urepo ci request`/`apply` entry functions and views.

mod capabilities;
mod commands;
mod contracts;
mod gates;
mod reconciler;
mod release_error;
mod subject;

// Entry functions.
pub use commands::ci_apply_list_view::ci_apply_list;
pub use commands::ci_apply_view::ci_apply;
pub use commands::ci_request_view::ci_request;
pub use commands::release_list_view::list;
pub use commands::release_plan_view::plan;
pub use commands::release_request_view::request;
pub use commands::release_status_view::status;

// Views.
pub use commands::ci_apply_list_view::CiApplyListView;
pub use commands::ci_apply_view::CiApplyView;
pub use commands::ci_request_view::CiRequestView;
pub use commands::release_list_view::ReleaseListView;
pub use commands::release_plan_view::ReleasePlanView;
pub use commands::release_request_view::ReleaseRequestView;
pub use commands::release_status_view::ReleaseStatusView;

// The types the views and the requests carry.
pub use capabilities::capabilities::Capabilities;
pub use capabilities::github::{
    Answer, Approval, DeploymentId, DeploymentRecord, DeploymentState, DispatchInputs, FileChange,
    PullRequest, ReleaseInputs,
};
pub use capabilities::release_tasks::ReleaseTasks;
pub use capabilities::task_runner::TasksOutcome;
pub use commands::ci_apply_view::{InstanceOutcome, ReleaseReport};
pub use commands::ci_request_view::{ReleaseRequest, RequestOverrides};
pub use commands::release_plan_view::{InstancePlan, JointMember, JointRelease};
pub use commands::release_request_view::Waiver;
pub use commands::release_status_view::{
    DisagreeingProject, Disagreement, ReleaseStatusRow, StatusGroup,
};
pub use contracts::joint_plan::JointPartner;
pub use gates::gate_report::{GateReport, GateState};
pub use reconciler::table_commands::PlanOutput;
pub use release_error::ReleaseError;

// Capability traits.
pub use capabilities::github::GitHub;
pub use commands::plan_format::PlanFormat;

// Exported for the suite, which tests these below the commands.
pub use capabilities::history::History;
pub use capabilities::task_runner::TaskRunner;
pub use capabilities::trusted::Trusted;
pub use commands::ci_apply_list_view::concurrency_group;
pub use commands::ci_apply_view::ReleaseOutcome;
pub use reconciler::live::live_commit;

pub(crate) use capabilities::capabilities::Reach;
pub(crate) use contracts::peer_checks::{PeerCheck, peer_checks};

//! Releases: environments, requests, the gates, the reconciler, and the
//! commands that plan, request and apply them.
//!
//! The core reaches the forge, the repository's history, the store's trusted
//! records and the scheduler through the traits of `capabilities/`. Each
//! public function takes only those it uses: the first three travel together
//! as [`Capabilities`], and only `ci_apply` and `plan` take a [`TaskRunner`].
//! An extension implements [`Forge`]: it holds the deployments and the
//! requests, in whatever form its service gives them.
//!
//! Release reconciliation rules:
//!
//! - The main branch is the `source` of the first environment.
//! - A request names one release or every release of an environment, and
//!   optionally a commit. A non-automatic environment takes the newest
//!   request for the release on the main branch, whatever became of it. A
//!   request without a commit takes the commit that was live in the
//!   preceding environment when the request was made.
//! - An automatic environment takes the newest commit of the main branch
//!   that changes the project or a project it depends on and passes its
//!   checks, looking no further back than the live commit.
//! - The live commit is the commit of the newest deployment of the project
//!   in the environment whose newest status is *success*. urepo writes one
//!   after each successful apply, and one with the status *failure* after
//!   each failed `prepare` or `apply`.
//! - A failed attempt holds the release of its commit until a newer request
//!   asks for that commit again, or another commit is desired.
//! - *Checks* passes when every cached task of the project and the projects
//!   it depends on has a trusted record for the target.
//! - *After* passes when the target is or was live in the preceding
//!   environment. A request may waive it, with a reason.
//!
//! `capabilities/` holds the traits a release reaches the world through and
//! the value types they carry, `reconciler/` the desired and live commits,
//! the gates, what holds a release, the release table's commands and the
//! apply loop, and `commands/` the `urepo release` and `urepo ci apply`
//! entry functions and views.

mod capabilities;
mod commands;
mod reconciler;
mod release_error;
mod request;
mod subject;

// Entry functions.
pub use commands::ci_apply_list_view::ci_apply_list;
pub use commands::ci_apply_view::ci_apply;
pub use commands::release_list_view::list;
pub use commands::release_plan_view::plan;
pub use commands::release_request_view::request;
pub use commands::release_status_view::status;

// Views.
pub use commands::ci_apply_list_view::CiApplyListView;
pub use commands::ci_apply_view::CiApplyView;
pub use commands::release_list_view::ReleaseListView;
pub use commands::release_plan_view::ReleasePlanView;
pub use commands::release_request_view::ReleaseRequestView;
pub use commands::release_status_view::ReleaseStatusView;

// The types the views and the requests carry.
pub use capabilities::capabilities::Capabilities;
pub use capabilities::forge::{Answer, PastRelease, ReleaseState};
pub use capabilities::release_tasks::ReleaseTasks;
pub use capabilities::task_runner::TasksOutcome;
pub use commands::ci_apply_list_view::{HeldRelease, PendingRelease};
pub use commands::ci_apply_view::{ReleaseOutcome, ReleaseReport};
pub use commands::release_status_view::ReleaseStatusRow;
pub use reconciler::gates::{GateReport, GateState};
pub use reconciler::hold::Hold;
pub use reconciler::table_commands::PlanOutput;
pub use release_error::ReleaseError;
pub use request::{Ask, Request, Scope, Waiver};

// Capability traits.
pub use capabilities::forge::Forge;
pub use capabilities::history::History;
pub use capabilities::task_runner::TaskRunner;
pub use capabilities::trusted::Trusted;

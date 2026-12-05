//! Continuous integration: the check workflow's `ci jobs` and `ci run`, and
//! the trusted records a release reads.
//!
//! Operational rules enforced here:
//!
//! - Continuous integration runs every task but those with `confirm` and
//!   local tasks without outputs, such as dependency installs, which still
//!   run before the tasks that wait for them. A task without `runner` runs on
//!   `ubuntu-latest`.
//! - Each task is keyed for the platform of its runner (see
//!   [`Task::ci_platform`](crate::model::Task::ci_platform)), so a laptop
//!   plans what each runner will find.
//! - "Stale" is a dry resolution against the local store and `trusted`,
//!   read in place without copying.
//! - The gate *checks* covers every cached task whose result is shared; it
//!   reads the commit's tree from a temporary `git worktree`.

mod ci_error;
mod ci_jobs_view;
mod ci_run_view;
mod ci_tasks;
mod trusted_records;

// Entry functions.
pub use ci_jobs_view::jobs;
pub use ci_run_view::run;

// Whether the caller is a job of GitHub Actions, whose log the command folds.
pub use crate::actions::running;

// Views.
pub use ci_jobs_view::CiJobsView;
pub use ci_run_view::CiRunView;

// The types the views and the requests carry.
pub use ci_jobs_view::Job;
pub use trusted_records::TrustedRecords;

// Exported for the suite, which tests these below the commands.
pub use ci_error::CiError;

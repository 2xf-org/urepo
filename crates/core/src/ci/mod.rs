//! Continuous integration: the check workflow's `ci jobs`, `ci run` and
//! `ci result`, the trusted records a release reads, and the two workflow
//! files.
//!
//! Operational rules enforced here:
//!
//! - A top-level project is one whose folder no other project's folder
//!   holds, the root project aside; the root project is top-level for its
//!   own tasks. A task without `runner` runs on `ubuntu-latest`, and a task
//!   with `confirm` is never part of a job.
//! - "Stale" is a dry resolution against the local store, the pull
//!   request's prefix and `trusted`, read in place without copying.
//! - Jobs leave a plan and one summary each under `v1/ci/<run>/<attempt>/`
//!   of the prefix the run's GitHub Actions event gives it, or of
//!   `.urepo/local/trail` when no remote store is in use; `ci result` reads
//!   them back and resolves
//!   again, and a planned job with no summary has failed.
//! - The gate *checks* covers every cached task whose result is shared; it
//!   reads the commit's tree from a temporary `git worktree`.
//! - The planner and the trusted lookups count a task as recorded when its
//!   key for any supported platform whose lock pins its tools has a record;
//!   a laptop's runs still ask for its own platform alone.
//! - On the main branch, a contract's `check` gets a job per peer live
//!   commit with another contract hash, run with `UREPO_PEER_COMMIT` set.
//!
//! `jobs/` holds planning and running the jobs of the check workflow and the jobs of a contract's
//! check, `result/` `urepo ci result` and its pull request comment, and the folder itself the trail of
//! a workflow run, the trusted records and the workflow files.

mod ci_error;
mod ci_store;
mod jobs;
mod result;
mod trusted_records;

// Entry functions.
pub use jobs::ci_jobs_view::jobs;
pub use jobs::ci_run_view::run;
pub use result::ci_result_view::result;

// Views.
pub use jobs::ci_jobs_view::CiJobsView;
pub use jobs::ci_run_view::CiRunView;
pub use result::ci_result_view::CiResultView;

// The types the views and the requests carry.
pub use trusted_records::TrustedRecords;

// Capability traits.
pub use result::pull_request_comment::PullRequestComment;

// Exported for the suite, which tests these below the commands.
pub use ci_error::CiError;
pub use result::ci_result_view::CheckFailure;

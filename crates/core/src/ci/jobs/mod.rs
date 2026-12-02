//! The jobs of the check workflow: planning them, running one, and the jobs of a contract's
//! check against its peer commits.

pub(super) mod ci_jobs_view;
pub(super) mod ci_run_view;
pub(super) mod contract_jobs;
pub(super) mod job;
pub(super) mod peer_commit;
pub(super) mod platforms;

//! Release records: the requests and approvals that dispatches of the release workflow write as
//! GitHub deployments, and how the reconciler reads them back and traces each to its run.

pub(crate) mod read;
pub(crate) mod record;

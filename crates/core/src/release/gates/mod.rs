//! The gates of a release and the settings they read from the main branch: checks, after,
//! window and approvals.

pub(super) mod after;
pub(super) mod approvals;
pub(super) mod checks;
pub(super) mod gate_report;
pub(super) mod main_settings;
pub(super) mod window;

//! The checks of `urepo config check` beyond file parsing: the graph, tools and
//! lock, and images. Every check reads only the workspace, never the network.
//!
//! `configuration/` holds the checks, and the folder root holds the view and
//! entry function.

mod check;
mod config_check_view;
mod configuration;

// Entry functions.
pub use config_check_view::workspace;

// Views.
pub use config_check_view::ConfigCheckView;

// The types the views and the requests carry.
pub use check::CheckStatus;
pub use config_check_view::ConfigCheckRequest;

// Capability traits.
pub use configuration::project_checks::ProjectChecks;
pub use configuration::project_checks::ProjectFindings;

// Exported for the suite, which tests these below the commands.
pub use check::{Check, CheckName};

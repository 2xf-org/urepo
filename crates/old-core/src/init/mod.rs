//! `urepo config init`: writing the root file and the `.urepo` folder, and
//! `urepo config workflows`: writing again the files an extension generates.

mod config_init_request;
mod config_init_view;
mod config_workflows_view;
mod file_to_write;
mod init_error;

// Entry functions.
pub use config_init_view::workspace;
pub use config_workflows_view::workflows;

// Views.
pub use config_init_view::ConfigInitView;
pub use config_workflows_view::ConfigWorkflowsView;

// The types the views and the requests carry.
pub use config_init_request::ConfigInitRequest;
pub use config_init_view::FileAction;
pub use config_workflows_view::{WorkflowAction, WorkflowEntry};
pub use file_to_write::FileToWrite;

// Exported for the suite, which tests these below the commands.
pub use init_error::InitError;

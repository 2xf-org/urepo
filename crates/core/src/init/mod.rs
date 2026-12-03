//! `urepo config init`: detecting extensions and writing the root file and the
//! `.urepo` folder.

mod config_init_request;
mod config_init_view;
mod file_to_write;
mod init_error;

// Entry functions.
pub use config_init_view::workspace;
pub use file_to_write::default_files;

// Views.
pub use config_init_view::ConfigInitView;

// The types the views and the requests carry.
pub use crate::actions::StoreCredentials;
pub use config_init_request::ConfigInitRequest;
pub use config_init_view::FileAction;
pub use file_to_write::FileToWrite;

// Exported for the suite, which tests these below the commands.
pub use init_error::InitError;

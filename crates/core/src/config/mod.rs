//! The configuration files as a person wrote them, and loading them.
//!
//! `files/` holds each file as written (the root file, project files, extension files, release
//! files and the lock), `tables/` the tables several files share, and the folder itself loading,
//! problems, the reader and the checks between files.

mod config_error;
mod config_show_view;
mod configuration;
mod cross_check;
mod files;
mod problem;
mod reader;
mod tables;

// Views.
pub use config_show_view::ConfigShowView;
pub use problem::ProblemView;

// The types the views and the requests carry.
pub use config_error::ConfigError;
pub use configuration::Configuration;
pub use files::extension_file::ExtensionFile;
pub use files::project_file::ProjectFile;
pub use files::root_file::RootFile;
pub use files::tool_file::{ToolFile, ToolPlatform};
pub use problem::{FileCheck, Problem, ProblemKind};
pub use tables::task_table::TaskTable;

// Exported for the suite, which tests these below the commands.
pub use files::lock_file::{Checksum, LockFile, LockedArchive, LockedUrepo, PlatformChecksum};
pub use files::project_file::TaskEntry;
pub use problem::FileProblems;

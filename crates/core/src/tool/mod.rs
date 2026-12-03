//! Tools: the catalog, the lock, installation, `tool run`, `tool shell`, and
//! the `urepo` script.
//!
//! `commands/` holds `urepo tool install`, `urepo tool list`, `urepo tool lock` and `urepo tool shell`,
//! each a function with its view; the folder itself holds the catalog, archives, the lock's writer,
//! the `urepo` pin and script, the toolbox and `urepo tool run`.

mod archive;
mod catalog;
mod command;
mod commands;
mod lock_store;
mod tool_error;
mod toolbox;
mod urepo_pin;
mod urepo_script;

// Entry functions.
pub use commands::tool_install_view::install;
pub use commands::tool_list_view::list;
pub use commands::tool_lock_view::lock;
pub use commands::tool_shell_view::shell;

// Views.
pub use commands::tool_install_view::ToolInstallView;
pub use commands::tool_list_view::ToolListView;
pub use commands::tool_lock_view::ToolLockView;
pub use commands::tool_shell_view::ToolShellView;

// The types the views and the requests carry.
pub use catalog::Catalog;
pub use commands::tool_install_view::InstallOutcome;
pub use commands::tool_lock_view::LockOutcome;
pub use commands::tool_shell_view::Shell;
pub use urepo_pin::{UrepoPin, UrepoPinOutcome};
pub use urepo_script::UREPO_SCRIPT;

// Exported for the suite, which tests these below the commands.
pub use tool_error::ToolError;
pub use toolbox::Toolbox;

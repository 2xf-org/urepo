//! Tools: the catalog, the lock, installation, `exec`, `tool shell`, `activate`, and
//! the switch to the `urepo` a workspace pins.
//!
//! `commands/` holds `urepo activate`, `urepo install`, `urepo tool list`, `urepo tool lock` and `urepo tool shell`,
//! each a function with its view; the folder itself holds the catalog, archives, the lock's writer,
//! the pinned `urepo`, the toolbox and `urepo exec`.

mod archive;
mod catalog;
mod command;
mod commands;
mod lock_store;
mod tool_error;
mod toolbox;
mod urepo_release;
mod vendor;

// Entry functions.
pub use commands::tool_activate_view::activate;
pub use commands::tool_install_view::install;
pub use commands::tool_list_view::list;
pub use commands::tool_lock_view::lock;
pub use commands::tool_shell_view::shell;

// Views.
pub use commands::tool_activate_view::ToolActivateView;
pub use commands::tool_install_view::ToolInstallView;
pub use commands::tool_list_view::ToolListView;
pub use commands::tool_lock_view::ToolLockView;
pub use commands::tool_shell_view::ToolShellView;

// The types the views and the requests carry.
pub use catalog::Catalog;
pub use commands::tool_activate_view::HookShell;
pub use commands::tool_install_view::InstallOutcome;
pub use commands::tool_lock_view::LockOutcome;
pub use commands::tool_shell_view::Shell;
pub use urepo_release::pinned_urepo;

// Exported for the suite, which tests these below the commands.
pub use tool_error::ToolError;
pub use toolbox::Toolbox;

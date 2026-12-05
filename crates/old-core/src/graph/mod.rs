//! The graph: discovery through extensions, the edges between projects, and
//! the task graph, merged into the resolved model.
//!
//! Graph resolution rules:
//!
//! - A folder is a project when its file has a `[project]` table or an
//!   extension detects it. A project file without `[project]` in a
//!   folder nothing detects is an error, since nothing would read it.
//! - The workspace root is a project when the root file holds any table of
//!   a project file or an extension detects it. Without a `[project]
//!   name`, it takes the workspace's name, and it owns every file that no
//!   nested project owns.
//! - Several extensions may detect one folder; the first of the registry
//!   names its origin. Two extensions that infer one task name for a project
//!   are an error, unless the project file defines the task.
//! - `task.<name> = false` for a task nothing infers is not an error.
//! - `^build` reaches every project the project depends on, directly or not.
//! - What git ignores comes from `.gitignore` files and the repository's
//!   exclude file, read through `Sys`, never from running git.
//!
//! `discovery/` holds the one walk and the questions to the extensions, `commands/` the
//! views of `project list` and `project show` and the rows of `task list`, and the folder itself
//! the `Graph`, its order and its error.

mod build;
mod commands;
mod discovery;
mod graph;
mod graph_error;
mod order;

// Views.
pub use commands::project_list_view::ProjectListView;
pub use commands::project_show_view::ProjectShowView;

// The types the views and the requests carry.
pub use commands::project_list_view::ProjectListEntry;
pub use commands::task_list_entry::TaskListEntry;
pub use graph::Graph;

// Exported for the suite, which tests these below the commands.
pub use discovery::walk::folders;
pub use graph_error::{GraphError, RootTask};

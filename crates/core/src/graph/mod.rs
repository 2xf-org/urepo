//! The graph: discovery through extensions and its cache, the edges between
//! projects, and the task graph, merged into the resolved model.
//!
//! Graph resolution rules:
//!
//! - A folder is a project when its file has a `[project]` table or an
//!   enabled extension detects it. A project file without `[project]` in a
//!   folder nothing detects is an error, since nothing would read it.
//! - The workspace root is a project when the root file holds any table of
//!   a project file or an enabled extension detects it. Without a `[project]
//!   name`, it takes the workspace's name, and it owns every file that no
//!   nested project owns.
//! - Several extensions may detect one folder. The first in the root file's
//!   `extensions` names its origin, and of two inferred tasks with one name
//!   the first extension's wins; an explicit task replaces both.
//! - `task.<name> = false` for a task nothing infers is not an error.
//! - `^build` reaches every project the project depends on, directly or not.
//! - What git ignores comes from `.gitignore` files and the repository's
//!   exclude file, read through `Sys`, never from running git.
//!
//! `discovery/` holds the walk, the questions to the extensions and their cache, `commands/` the
//! views of `config show`, `project list`, `project show` and `task graph` and the rows of `task
//! list`, and the folder itself the `Graph`, its order and its error.

mod build;
mod commands;
mod discovery;
mod graph;
mod graph_error;
mod order;

// Views.
pub use commands::config_show_view::ConfigShowView;
pub use commands::project_list_view::ProjectListView;
pub use commands::project_show_view::ProjectShowView;
pub use commands::task_graph_view::TaskGraphView;

// The types the views and the requests carry.
pub use commands::project_list_view::ProjectListEntry;
pub use commands::task_list_entry::TaskListEntry;
pub use graph::Graph;

// Exported for the suite, which tests these below the commands.
pub use graph_error::GraphError;

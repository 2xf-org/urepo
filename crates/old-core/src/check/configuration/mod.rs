//! The checks of the workspace's own configuration beyond its files: the graph, the tools,
//! the lock and the generated files.

pub(super) mod generated_check;
pub(super) mod graph_check;
pub(super) mod lock_check;

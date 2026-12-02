//! The checks of the workspace's own configuration beyond its files: the graph, the tools and
//! the lock, images, and the store.

pub(super) mod graph_check;
pub(super) mod image_check;
pub(super) mod lock_check;
pub(super) mod project_checks;
pub(super) mod store_check;

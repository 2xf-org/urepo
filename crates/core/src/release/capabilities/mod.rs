//! What a release reaches beyond the workspace's files: GitHub's records, the repository's
//! history, the store's trusted records and the scheduler, each through a trait.

pub(super) mod capabilities;
pub(super) mod github;
pub(super) mod history;
pub(super) mod release_tasks;
pub(super) mod task_runner;
pub(super) mod trusted;

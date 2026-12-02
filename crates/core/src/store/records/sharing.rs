//! Whether a result may enter the shared store.

use crate::model::Task;

/// Whether the result of a task may be written to the remote store.
///
/// A result that depends on something only this machine has must stay here:
/// the task says `local = true`, or it reads `secrets`, which are never
/// printed and never part of a result others can restore. The default keeps
/// the result private, so that a caller that forgets to decide shares
/// nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sharing {
    /// The result stays in the local store.
    #[default]
    Private,
    /// The result is written to the remote prefix `UREPO_STORE_WRITE` names, when
    /// there is one.
    Shared,
}

impl Sharing {
    /// What `task` allows: [`Private`](Self::Private) for a task with
    /// `local = true` or with `secrets`.
    #[must_use]
    pub fn of(task: &Task) -> Self {
        if task.local || !task.secrets.is_empty() {
            Self::Private
        } else {
            Self::Shared
        }
    }
}

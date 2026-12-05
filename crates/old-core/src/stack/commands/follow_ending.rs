//! How following the output of a stack ended.

use serde::Serialize;

/// Why `docker compose logs --follow`, or what the driver runs in its place,
/// stopped printing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum FollowEnding {
    /// Every service of the stack stopped, so there was nothing left to
    /// follow.
    Stopped,
    /// The driver refused to follow the stack.
    Failed {
        /// Why, with what the driver printed.
        reason: String,
    },
}

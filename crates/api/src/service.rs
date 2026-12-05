//! The Service primitive.

use serde::{Deserialize, Serialize};

/// Something that a project needs running on your machine, such as a
/// database.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Service {
    /// The name that the Compose file gives it, such as `db`.
    pub name: String,
}

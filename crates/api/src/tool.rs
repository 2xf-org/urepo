//! The Tool primitive.

use serde::{Deserialize, Serialize};

/// A program at an exact version, as `[tools]` pins it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Tool {
    /// The name of the program, such as `node`.
    pub name: String,
    /// The exact version, such as `24.18.0`.
    pub version: String,
}

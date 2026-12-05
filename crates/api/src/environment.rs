//! The Environment primitive.

use serde::{Deserialize, Serialize};

/// A place where builds run, such as `dev`, `qa`, or `prod`.
///
/// Its place in the order is its place in [`Config::environments`](crate::Config::environments).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Environment {
    /// The name, such as `qa`.
    pub name: String,
    /// Whether it takes each build that the environment before it runs, with
    /// no request. The first environment always does.
    pub auto: bool,
    /// The people who can approve a deploy to it, by their login on the
    /// forge, from `approve`. With none, a request needs no approval.
    pub approve: Vec<String>,
}

//! Every helper of the extensions' tests: asking an extension one question,
//! a caller of the simulated GitHub, recorded GitHub exchanges, a runner of
//! continuous integration, and the workspace that `urepo config check` reads.

pub(crate) mod check;
pub(crate) mod ci;
pub(crate) mod github;
pub(crate) mod github_sim;
pub(crate) mod questions;
pub(crate) mod replay;

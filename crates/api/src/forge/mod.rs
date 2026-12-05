//! The Forge extension point: where the checks run, in `check`, and where
//! the record of what each environment runs lives, in `deploy`. One forge
//! answers both sides.

mod check;
mod deploy;

pub use check::*;
pub use deploy::*;

/// An extension that knows one forge, such as `urepo-forge-github`. It
/// answers the questions of both sides.
pub trait Forge: ForgeChecks + ForgeDeploys {
    /// The name of the forge, such as `github`.
    fn name(&self) -> &str;
}

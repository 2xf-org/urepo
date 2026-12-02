//! Building the release capabilities shared by `urepo release`, `urepo ci`, and the
//! release pane of `urepo` / `urepo ui`.

use urepo_core::Error;
use urepo_core::ci::TrustedRecords;
use urepo_core::git::Repository;
use urepo_core::release::Capabilities;
use urepo_core::session::Session;
use urepo_ext::Github;

/// Owns the concrete implementations backing [`Capabilities`] for one command
/// or pane refresh, without eagerly constructing a scheduler or progress
/// observer.
pub(crate) struct ReleaseCapabilities<'session> {
    github: Github,
    history: Repository,
    trusted: TrustedRecords<'session>,
}

impl<'session> ReleaseCapabilities<'session> {
    /// Opens GitHub, git history, and trusted records for the workspace of
    /// `session`.
    ///
    /// # Errors
    ///
    /// When the graph cannot be resolved or trusted records cannot be prepared.
    pub(crate) async fn open(session: &Session<'session>) -> Result<Self, Error> {
        let root = &session.graph().await?.workspace().folder;
        Ok(Self {
            github: Github::new(root),
            history: Repository::new(root),
            trusted: TrustedRecords::new(session)?,
        })
    }

    /// Borrows the three release capabilities.
    #[must_use]
    pub(crate) fn borrow(&self) -> Capabilities<'_> {
        Capabilities {
            github: &self.github,
            history: &self.history,
            trusted: &self.trusted,
        }
    }
}

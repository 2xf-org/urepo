//! The comment `urepo ci result` keeps on a pull request.

use urepo_sys::Sys;

use crate::release::Answer;

/// Keeps one comment on a pull request. The `github` extension implements
/// it over GitHub's API, and the command passes it to
/// [`result`](crate::ci::result). A method that fails returns
/// [`ReleaseError::GitHub`](crate::release::ReleaseError::GitHub).
pub trait PullRequestComment: Send + Sync {
    /// Writes `body` as the one comment on `pull_request` that carries
    /// `marker`: the first call adds it, and every later call edits it.
    /// `marker` is letters, digits and hyphens.
    fn keep<'call>(
        &'call self,
        sys: &'call dyn Sys,
        pull_request: u64,
        marker: &'call str,
        body: &'call str,
    ) -> Answer<'call, ()>;
}

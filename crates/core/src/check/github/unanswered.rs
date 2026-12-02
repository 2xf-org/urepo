//! Why GitHub could not be asked.

use thiserror::Error;

/// Why a question to GitHub got no answer. A check that meets it reports
/// *not checked* with these words, never a pass.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum Unanswered {
    /// The caller has no token.
    #[error("there is no GitHub token; set GITHUB_TOKEN or GH_TOKEN")]
    NoToken,
    /// GitHub refused the token the permission this question needs.
    #[error("the token lacks the permission `{needs}`")]
    Denied {
        /// The permission, such as `administration: read`.
        needs: String,
    },
    /// The question failed for another reason.
    #[error("{reason}")]
    Failed {
        /// What failed.
        reason: String,
    },
}

//! The two prefixes of the remote store.

use std::fmt::{self, Display};

use urepo_sys::Sys;

use crate::actions::{self, StoreRole};
use crate::store::store_error::StoreError;

/// A prefix of the remote store: `trusted`, whose records are the only ones
/// a release may use, or `pr/<number>`, where the jobs of one pull request
/// share work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemotePrefix {
    /// `trusted`.
    Trusted,
    /// `pr/<number>`, for the pull request with this number.
    PullRequest(u64),
}

impl RemotePrefix {
    /// The prefix this job of GitHub Actions writes to, from the event that
    /// started it and `main_branch`, or `None` when it writes nothing. Every
    /// command reads it here.
    ///
    /// # Errors
    ///
    /// [`StoreError::Event`] when a pull request's event cannot be read.
    pub(crate) fn from_caller(
        sys: &dyn Sys,
        main_branch: &str,
    ) -> Result<Option<Self>, StoreError> {
        let role = actions::store_role(sys, main_branch).map_err(|error| StoreError::Event {
            reason: error.reason,
        })?;
        Ok(role.map(|role| match role {
            StoreRole::Trusted => Self::Trusted,
            StoreRole::PullRequest(number) => Self::PullRequest(number),
        }))
    }

    /// The remote prefixes a lookup reads, in order: the pull request's
    /// prefix first when this machine writes there, then `trusted`.
    pub(crate) fn read_order(write: Option<Self>) -> Vec<Self> {
        match write {
            Some(pull_request @ Self::PullRequest(_)) => vec![pull_request, Self::Trusted],
            Some(Self::Trusted) | None => vec![Self::Trusted],
        }
    }
}

impl Display for RemotePrefix {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Trusted => formatter.write_str("trusted"),
            Self::PullRequest(number) => write!(formatter, "pr/{number}"),
        }
    }
}

//! The two prefixes of the remote store.

use std::fmt::{self, Display};

use urepo_sys::Sys;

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
    /// The variable that names the prefix this machine writes to.
    pub const VARIABLE: &'static str = "UREPO_STORE_WRITE";

    /// The prefix the caller's [`RemotePrefix::VARIABLE`] names, or `None`
    /// when it is unset or empty. Every command reads it here.
    ///
    /// # Errors
    ///
    /// [`StoreError::RemoteSetting`] when it is set to anything but
    /// `trusted` or `pr/<number>`.
    pub(crate) fn from_caller(sys: &dyn Sys) -> Result<Option<Self>, StoreError> {
        let Some(value) = sys
            .variable(Self::VARIABLE)
            .filter(|value| !value.is_empty())
        else {
            return Ok(None);
        };
        match Self::parse(&value) {
            Some(prefix) => Ok(Some(prefix)),
            None => Err(StoreError::RemoteSetting {
                name: Self::VARIABLE.to_owned(),
                value,
                reason: "it is `trusted` or `pr/` and a pull request number".to_owned(),
            }),
        }
    }

    /// Reads `trusted` or `pr/<number>`, and `None` for anything else.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        if text == "trusted" {
            return Some(Self::Trusted);
        }
        let number = text.strip_prefix("pr/")?;
        if number.is_empty() || !number.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        number.parse().ok().map(Self::PullRequest)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_prefix_reads_back_what_it_prints() {
        for prefix in [RemotePrefix::Trusted, RemotePrefix::PullRequest(1042)] {
            assert_eq!(RemotePrefix::parse(&prefix.to_string()), Some(prefix));
        }
    }

    #[test]
    fn anything_but_the_two_prefixes_is_refused() {
        for text in [
            "", "main", "pr", "pr/", "pr/x", "pr/-1", "pr/1/2", "trusted/", "PR/1",
        ] {
            assert_eq!(RemotePrefix::parse(text), None, "{text}");
        }
    }
}

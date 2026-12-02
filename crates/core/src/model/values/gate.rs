//! The gates of a release.

use std::fmt::{self, Display};
use std::str::FromStr;

use crate::model::names::name::NameError;
use crate::model::text::text_serde;

/// A gate that a release passes before it is applied. The set is fixed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Gate {
    /// Every cached task of the project and of the projects it depends on
    /// has a trusted record for the target commit.
    Checks,
    /// The target commit is live in the preceding environment, for at least
    /// `soak` when that key is set.
    After,
    /// The current time is inside `window`.
    Window,
    /// The pull request that set the target commit has enough approving
    /// reviews from `approvers`.
    Approvals,
    /// Every project bound by a contract agrees on its hash.
    Contract,
}

impl Gate {
    /// All five release gates in evaluation order.
    pub const ALL: [Self; 5] = [
        Self::Checks,
        Self::After,
        Self::Window,
        Self::Approvals,
        Self::Contract,
    ];

    /// The gate as `override` writes it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Checks => "checks",
            Self::After => "after",
            Self::Window => "window",
            Self::Approvals => "approvals",
            Self::Contract => "contract",
        }
    }

    /// Whether a release file's `override` may waive the gate. Checks and
    /// approvals cannot be waived.
    #[must_use]
    pub const fn waivable(self) -> bool {
        matches!(self, Self::After | Self::Window | Self::Contract)
    }

    /// The rule of a waiver: the gates of `overrides` that cannot be
    /// waived, in order, and whether it lacks the reason that a waiver of
    /// any gate gives. A release file and `urepo release request` both check it.
    pub(crate) fn check_waiver(overrides: &[Self], reason: Option<&str>) -> (Vec<Self>, bool) {
        let unwaivable = overrides
            .iter()
            .copied()
            .filter(|gate| !gate.waivable())
            .collect();
        let no_reason =
            !overrides.is_empty() && reason.is_none_or(|reason| reason.trim().is_empty());
        (unwaivable, no_reason)
    }
}

impl FromStr for Gate {
    type Err = NameError;

    fn from_str(text: &str) -> Result<Self, NameError> {
        Self::ALL
            .into_iter()
            .find(|gate| gate.as_str() == text)
            .ok_or_else(|| {
                NameError::new(
                    text,
                    "gate",
                    "a gate is one of checks, after, window, approvals, contract",
                )
            })
    }
}

impl Display for Gate {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

text_serde!(Gate);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_checks_and_approvals_cannot_be_waived() {
        let fixed: Vec<Gate> = Gate::ALL
            .into_iter()
            .filter(|gate| !gate.waivable())
            .collect();
        assert_eq!(fixed, [Gate::Checks, Gate::Approvals]);
    }

    #[test]
    fn a_gate_reads_as_it_prints() {
        for gate in Gate::ALL {
            assert_eq!(gate.to_string().parse::<Gate>().unwrap(), gate);
        }
        assert!("soak".parse::<Gate>().is_err());
    }
}
